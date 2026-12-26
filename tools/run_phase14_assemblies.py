#!/usr/bin/env python3
import argparse
import hashlib
import json
import math
import os
import subprocess
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PROGRAM = Path(os.environ.get("ISOGAZE", ROOT / "target" / "debug" / "isogaze"))
MOST_SOLIDS, MOST_FACES = 12, 150
MATERIALS = {
    "steel": (2.1e11, 0.3),
    "aluminium": (7e10, 0.33),
    "cast_iron": (1.1e11, 0.26),
    "polymer": (2.4e9, 0.38),
}
BOLT = {"name": "bolt_steel", "elastic": {"young_modulus_pa": 2.1e11, "poisson_ratio": 0.3}, "origin": {"strength_pa": 6.4e8}}
WALL_S = 300
TEMPLATE = ROOT / "fixtures/phase12/engine-comparison/project-conduction"
MEMORY_TRIES = 6
TURNS = 3
FULL_MEMORY_GB = 4
MEMORY_PAUSE_S = 5
STAGES = (("mesh", "mesh"), ("case", "case"), ("solve", "solver"))
ENGINE_FAULTS = (
    "external tool unavailable:",
    "external tool resource limit exceeded: Docker ",
    "bytes of memory but Docker has",
    "container creation failed",
    "Cannot connect to the Docker daemon",
    "error during connect",
    "error waiting for container",
)


class HostFull(Exception):
    pass


class LimitTooSmall(Exception):
    pass


class EngineUnavailable(Exception):
    pass


class Stopped(Exception):
    def __init__(self, stage, reason):
        super().__init__(reason)
        self.stage = stage


def program(stage, *words):
    done = patiently(*words)
    if done.returncode:
        require_engine(done.stderr)
        raise Stopped(stage, (done.stderr.strip() or done.stdout.strip())[-600:])
    return done


def public(corpus):
    manifest = json.loads((ROOT / "fixtures/geometry-corpus/manifest.json").read_text())
    chosen = [
        entry
        for entry in manifest["files"]
        if entry["kind"] == "assembly" and 2 <= entry["solid_count"] <= MOST_SOLIDS and entry["face_count"] <= MOST_FACES
    ]
    return [(entry["id"], corpus / entry["filename"], None) for entry in sorted(chosen, key=lambda entry: entry["id"])]


def generated(folder):
    return [(path.name, path / "shape.step", json.loads((path / "plan.json").read_text())) for path in sorted(folder.glob("assembly-*"))]


def dot(a, b):
    return sum(x * y for x, y in zip(a, b))


def is_flat(face, normal):
    return face["surface"]["type"] == "plane" and dot(face["normal"], normal) > 0.999


def chosen_face(geometry, body, wanted):
    faces = [face for face in geometry["faces"] if face["body"] == body]
    if wanted["radius"] is not None:
        fitting = [face for face in faces if abs(face["surface"].get("radius_m", 0) * 1e3 - wanted["radius"]) < 1e-3]
        return max(fitting, key=lambda face: face["area_m2"], default=None)
    fitting = [face for face in faces if is_flat(face, wanted["normal"])]
    if wanted["centre"] is not None:
        centre = [value * 1e-3 for value in wanted["centre"]]
        return min(fitting, key=lambda face: math.dist(face["centre_m"], centre), default=None)
    return max(fitting, key=lambda face: dot(face["centre_m"], wanted["normal"]), default=None)


def boundary(name, geometry, face):
    body = next(body for body in geometry["bodies"] if body["id"] == face["body"])
    place = {
        "area_m2": face["area_m2"],
        "centre_m": face["centre_m"],
        "body": {"volume_m3": body["volume_m3"], "centre_m": body["centre_m"]},
    }
    return {"name": name, "select": {"by": "faces", "faces": [place]}}


def simple_loads(geometry, draft):
    seats = [
        (place["area_m2"], place["centre_m"], selection["name"].split("-seat-")[0])
        for selection in draft["boundaries"]
        for place in selection["select"]["faces"]
    ]
    free = [face for face in geometry["faces"] if (face["area_m2"], face["centre_m"], face["body"]) not in seats]
    largest = max(geometry["bodies"], key=lambda body: body["volume_m3"] or 0)["id"]
    low = [face for face in free if face["body"] == largest and is_flat(face, [0, 0, -1])]
    high = [face for face in free if is_flat(face, [0, 0, 1])]
    if not low or not high:
        raise Stopped("case", "the rule for loads found no free flat face that looks down or up")
    foot = min(low, key=lambda face: face["centre_m"][2])
    head = max(high, key=lambda face: face["centre_m"][2])
    return (
        [boundary("foot", geometry, foot), boundary("head", geometry, head)],
        [
            {"region": "foot", "condition": "fixed", "axes": ["x", "y", "z"]},
            {"region": "head", "condition": "surface_force", "force_n": [0, 0, -100]},
        ],
    )


def planned(geometry, plan):
    names = {part["id"]: part["name"] for part in geometry["parts"]}
    found = [names[body["part"]] for body in geometry["bodies"]]
    wanted = [part["name"] for part in plan["parts"]]
    is_same = [name == part or found.count(name) > 1 for name, part in zip(found, wanted)]
    if len(found) != len(wanted) or not all(is_same):
        raise Stopped("reading", f"the parts are {found}, not {wanted}")
    bodies = {part: body["id"] for part, body in zip(wanted, geometry["bodies"])}
    boundaries = []
    for region in plan["regions"]:
        face = chosen_face(geometry, bodies[region["part"]], region)
        if face is None:
            raise Stopped("reading", f"no face for {region}")
        boundaries.append(boundary(region["name"], geometry, face))
    bolts = [
        {
            "kind": "bolt",
            "name": bolt["name"],
            "model": "simple",
            "bodies": [bodies[name] for name in bolt["bodies"]],
            "surfaces": bolt["surfaces"],
            "material": "bolt_steel",
            "stress_area_m2": bolt["stress_area_mm2"] * 1e-6,
            "preload_n": bolt["preload_n"],
        }
        for bolt in plan["bolts"]
    ]
    materials = {bodies[part["name"]]: part["material"] for part in plan["parts"]}
    return boundaries, plan["conditions"], bolts, materials


def sizes(geometry, draft):
    low = [min(body["bounds"]["minimum_m"][axis] for body in geometry["bodies"]) for axis in range(3)]
    high = [max(body["bounds"]["maximum_m"][axis] for body in geometry["bodies"]) for axis in range(3)]
    extent = math.dist(low, high)
    of_body = {
        body["id"]: min(max((body["volume_m3"] or 0) ** (1 / 3) / 3, extent / 60), extent / 8)
        for body in geometry["bodies"]
    }
    found = dict(of_body)
    for interaction in draft["interactions"]:
        smaller = min(of_body[body] for body in interaction["bodies"])
        for name in interaction["surfaces"]:
            found[name] = min(found.get(name, smaller), smaller)
    for name, size in draft["region_sizes_m"].items():
        bounded = max(size, extent / 60)
        found[name] = min(found.get(name, bounded), bounded)
    return found


def solve(name, shape, plan, folder, memory_gb, in_parts):
    folder.mkdir(parents=True)
    (folder / "shape.step").write_bytes(shape.read_bytes())
    program("reading", "geometry", "read", folder / "shape.step", "--out", folder / "read")
    record = next((folder / "read").glob("*.json"), None)
    if record is None:
        raise Stopped("reading", "no geometry record")
    geometry = json.loads(record.read_text())
    report = program("contact search", "regions", "contacts", record, "--cad", folder / "shape.step")
    (folder / "contacts.json").write_text(report.stdout)
    words = ["regions", "draft-contacts", record, "--contacts", folder / "contacts.json"]
    if plan:
        words += ["--model", "contact", "--friction", plan["friction"]]
    draft = json.loads(program("contact search", *words).stdout)
    if plan:
        boundaries, conditions, bolts, materials = planned(geometry, plan)
    else:
        boundaries, conditions = simple_loads(geometry, draft)
        bolts, materials = [], {body["id"]: "steel" for body in geometry["bodies"]}
    if plan and "interference_m" in plan:
        for interaction in draft["interactions"]:
            interaction["clearance_m"] = -plan["interference_m"]
    size = sizes(geometry, draft)
    mesh = {
        "version": 1,
        "geometry": "shape.step",
        "solver": "calculix",
        "maximum_size_m": max(size.values()),
        "region_sizes_m": size,
        "boundaries": draft["boundaries"] + boundaries,
        "volumes": draft["volumes"],
    }
    used = sorted(set(materials.values()))
    case = {
        "version": 3,
        "intent": plan["family"] if plan else name,
        "materials": [
            {"name": known, "elastic": {"young_modulus_pa": MATERIALS[known][0], "poisson_ratio": MATERIALS[known][1]}} for known in used
        ]
        + ([BOLT] if bolts else []),
        "bodies": [{"name": body, "regions": [body], "material": known} for body, known in materials.items()],
        "interactions": draft["interactions"] + bolts,
        "steps": [{"name": "load", "analysis": "static", "displacement": "small", "conditions": conditions}],
    }
    (folder / "mesh.json").write_text(json.dumps(mesh, indent=1))
    (folder / "case.json").write_text(json.dumps(case, indent=1))
    if in_parts:
        return solve_in_parts(folder, memory_gb)
    template = json.loads((TEMPLATE / "project.json").read_text())
    template["name"] = name
    template["pipeline"] = {
        "version": 1,
        "mesh": "mesh.json",
        "case": "case.json",
        "wall_time_s": WALL_S,
        "solve_resources": {"cores": 2, "memory_bytes": int(memory_gb * 1024**3), "disk_bytes": 1024**3},
    }
    (folder / "cube.vtu").write_bytes((TEMPLATE / "cube.vtu").read_bytes())
    (folder / "project.json").write_text(json.dumps(template, indent=1))
    for _ in range(MEMORY_TRIES):
        done = subprocess.run(
            [str(PROGRAM), "run", str(folder / "project.json"), "--out", str(folder / "result.json")],
            capture_output=True, text=True,
        )
        if not (done.returncode and is_host_full(done.stderr)):
            break
        time.sleep(MEMORY_PAUSE_S)
    (folder / "solve.log").write_text(done.stdout + done.stderr)
    if not (folder / "result.json").exists():
        finished = {path.name for path in folder.glob("*/*") if path.is_dir()}
        require_engine(done.stderr)
        require_enough(done.stderr, memory_gb)
        if is_host_full(done.stderr):
            raise HostFull(done.stderr.strip()[-300:])
        stage = next((words for name, words in STAGES if name not in finished), "solver")
        raise Stopped(stage, done.stderr.strip()[-900:])
    return json.loads((folder / "result.json").read_text())


def patiently(*words):
    for _ in range(MEMORY_TRIES):
        done = subprocess.run([str(PROGRAM), *map(str, words)], capture_output=True, text=True)
        if not (done.returncode and is_host_full(done.stderr)):
            break
        time.sleep(MEMORY_PAUSE_S)
    else:
        raise HostFull(done.stderr.strip()[-300:])
    return done


def solve_in_parts(folder, memory_gb):
    made = patiently("mesh", folder / "mesh.json", "--memory-bytes", int(memory_gb * 1024**3), "--wall-time", WALL_S, "--out", folder / "made.json", "--export", folder / "made")
    require_enough(made.stderr, memory_gb)
    if made.returncode:
        require_engine(made.stderr)
        raise Stopped("mesh", made.stderr.strip()[-900:])
    memory = int(memory_gb * 1024**3)
    done = patiently(
        "solve", folder / "case.json", "--mesh", folder / "made" / "mesh.inp", "--cores", 2,
        "--memory-bytes", memory, "--disk-bytes", 1024**3, "--wall-time", WALL_S, "--out", folder / "result.json",
    )
    (folder / "solve.log").write_text(done.stdout + done.stderr)
    require_enough(done.stderr, memory_gb)
    if not (folder / "result.json").exists():
        require_engine(done.stderr)
        early = [("case", "invalid case"), ("mesh", "fails its quality limits")]
        stage = next((stage for stage, sign in early if sign in done.stderr), "solver")
        raise Stopped(stage, done.stderr.strip()[-900:])
    return json.loads((folder / "result.json").read_text())


def require_enough(message, memory_gb):
    if memory_gb < FULL_MEMORY_GB and "container memory: the program needs more" in message:
        raise LimitTooSmall(f"it needs more than the {memory_gb} GB of this run")


def require_engine(message):
    if any(sign in message for sign in ENGINE_FAULTS):
        raise EngineUnavailable(message.strip()[-300:])


def is_host_full(message):
    return any(
        sign in message
        for sign in (
            "but the host has",
            "staging bytes but ",
            "bytes of decode memory but only",
            "bytes of staging disk but only",
            "not enough free memory at the moment",
        )
    )


def found(result, verdict):
    checks = result["verification_report"]["checks"]
    return [f"{check['id']}: {check['reason']}" for check in checks if check["verdict"] == verdict]


def failing(result):
    failed = found(result, "fail")
    if not failed and result["verification_verdict"] not in ("pass", "warn"):
        failed = [f"verdict: {result['verification_verdict']}"]
    return failed


def measured(name, shape, plan, folder, memory_gb, in_parts):
    started = time.monotonic()
    entry = {"name": name, "family": plan["family"] if plan else "public", "memory_gb": memory_gb, "in_parts": in_parts}
    try:
        result = solve(name, shape, plan, folder, memory_gb, in_parts)
        checks = failing(result)
        entry.update(solved=not checks, stage="checks" if checks else "done", reason="; ".join(checks))
        entry["warnings"] = found(result, "warn")
        entry["repairs"] = [record["repair"] for record in result["provenance"].get("repairs", [])]
    except Stopped as stop:
        entry.update(solved=False, stage=stop.stage, reason=str(stop))
    case = folder / "case.json"
    kinds = json.loads(case.read_text())["interactions"] if case.exists() else []
    entry["has_contact"] = any(kind["kind"] == "contact" and kind["behaviour"] != "bonded" for kind in kinds)
    entry["seconds"] = round(time.monotonic() - started, 1)
    return entry


def share(entries):
    return f"{sum(entry['solved'] for entry in entries)} of {len(entries)}"


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def is_settled(entry, memory_gb, in_parts):
    if "memory_gb" not in entry or "in_parts" not in entry:
        return False
    if entry["solved"]:
        return entry["memory_gb"] <= max(memory_gb, FULL_MEMORY_GB)
    return entry["memory_gb"] >= memory_gb and (in_parts or not entry["in_parts"])


def next_try(work, name):
    prefix = f"{name}-try-"
    seen = [int(suffix) for path in work.glob(f"{prefix}*") if (suffix := path.name.removeprefix(prefix)).isdigit()]
    return work / f"{prefix}{max(seen, default=0) + 1}"


def main():
    parser = argparse.ArgumentParser(description="Count the assemblies that solve without help")
    parser.add_argument("work", type=Path)
    parser.add_argument("--corpus", type=Path)
    parser.add_argument("--generated", type=Path)
    parser.add_argument("--only")
    parser.add_argument("--resume", action="store_true", help="Skip results that the same binary and inputs already settled")
    parser.add_argument("--memory-gb", type=float, default=FULL_MEMORY_GB)
    parser.add_argument("--in-parts", action="store_true")
    arguments = parser.parse_args()
    work = arguments.work.resolve()
    work.mkdir(parents=True, exist_ok=True)
    jobs = (public(arguments.corpus) if arguments.corpus else []) + (generated(arguments.generated) if arguments.generated else [])
    report = work / "report.json"
    known = {entry["name"]: entry for entry in json.loads(report.read_text())} if report.exists() else {}
    wanted = [job for job in jobs if not arguments.only or job[0] in arguments.only.split(",")]
    if len({job[0] for job in jobs}) != len(jobs):
        parser.error("Assembly names must be unique across the measurement set")
    versions = [digest(PROGRAM), digest(Path(__file__))]
    identities = {
        name: hashlib.sha256(json.dumps([versions, digest(shape), plan], sort_keys=True).encode()).hexdigest()
        for name, shape, plan in jobs
        if shape.is_file()
    }

    def current(name):
        entry = known.get(name)
        is_same = name in identities and entry and entry.get("inputs") == identities[name]
        return entry if is_same and not entry.get("stale") and is_settled(entry, arguments.memory_gb, arguments.in_parts) else None

    for name, shape, _ in wanted:
        if name not in identities:
            print(f"{name} is not measured, its STEP file is missing: {shape}", flush=True)
    wanted = [job for job in wanted if job[0] in identities]
    if arguments.resume:
        wanted = [job for job in wanted if not current(job[0])]
    for name, _, _ in wanted:
        if name in known and known[name].get("inputs") == identities[name]:
            known[name]["stale"] = True
    waiting = [(*job, 1) for job in wanted]

    def save():
        pending = report.with_suffix(".tmp")
        pending.write_text(json.dumps(list(known.values()), indent=1))
        pending.replace(report)

    if waiting:
        save()
    while waiting:
        name, shape, plan, turn = waiting.pop(0)
        try:
            entry = measured(name, shape, plan, next_try(work, name), arguments.memory_gb, arguments.in_parts)
        except LimitTooSmall as refusal:
            print(f"{name} is not measured: {refusal}", flush=True)
            continue
        except EngineUnavailable as fault:
            print(f"{name} is not measured, the engine is unavailable: {fault}", flush=True)
            continue
        except HostFull as refusal:
            print(f"{name} is not measured in turn {turn}, the computer is full: {refusal}", flush=True)
            if turn < TURNS:
                waiting.append((name, shape, plan, turn + 1))
            continue
        entry["inputs"] = identities[name]
        known[name] = entry
        print(json.dumps(entry), flush=True)
        save()
    entries = [entry for name, _, _ in jobs if (entry := current(name))]
    contact = [entry for entry in entries if entry["has_contact"] and entry["stage"] in ("solver", "checks", "done")]
    missing = [name for name, _, _ in jobs if not current(name)]
    kept = [name for name in known if not current(name)]
    print("not measured yet:", ", ".join(missing) or "none")
    print("kept in the report but not counted:", ", ".join(kept) or "none")
    print("solved without help:", sum(entry["solved"] for entry in entries), "of", len(jobs))
    print("contact alone:", share(contact))


if __name__ == "__main__":
    main()
