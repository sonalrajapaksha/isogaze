import hashlib
import json
import os
import signal
import sys
import time
import traceback
from pathlib import Path

sys.path.insert(0, "/input")
from outcome import ALTERED_PACKAGES, REFUSED, Refusal, refuse

ENGINE = Path("/engine")
INPUT = Path("/input")
WORK = Path("/work")
MAXIMUM_REGION_BYTES = 32 * 1024 * 1024
SAME_PLACE = 1e-5
SAME_AREA = 1e-6
SAME_DIRECTION = 1 - 1e-6


def checksum(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def verify_packages(expected):
    found = {}
    for directory, folders, files in os.walk(ENGINE):
        for name in files + folders:
            path = Path(directory, name)
            if path.is_symlink():
                refuse(f"the geometry package file {path} is a link", ALTERED_PACKAGES)
        for name in files:
            path = Path(directory, name)
            found[path.relative_to(ENGINE).as_posix()] = path
    for name in sorted(expected.keys() | found.keys()):
        if name not in found:
            refuse(f"the geometry package file {name} is missing", ALTERED_PACKAGES)
        if name not in expected:
            refuse(f"{name} was added to the geometry packages", ALTERED_PACKAGES)
        if checksum(found[name]) != expected[name]:
            refuse(f"the geometry package file {name} was changed", ALTERED_PACKAGES)


def write(name, value):
    (WORK / name).write_text(json.dumps(value, allow_nan=False, separators=(",", ":")))


def parent_of(process):
    fields = Path(f"/proc/{process}/stat").read_text().rpartition(")")[2].split()
    return int(fields[1])


def stop_leftovers():
    keep = {1, os.getpid()}
    process = os.getpid()
    while process > 1:
        process = parent_of(process)
        keep.add(process)
    for entry in Path("/proc").iterdir():
        if entry.name.isdigit() and int(entry.name) not in keep:
            try:
                os.kill(int(entry.name), signal.SIGKILL)
            except (ProcessLookupError, PermissionError):
                continue


def run_source(job):
    import build

    child = os.fork()
    if child == 0:
        status = 1
        try:
            build.run(job)
            status = 0
        except SystemExit as stop:
            status = stop.code
        except BaseException:
            traceback.print_exc()
        finally:
            os._exit(status)
    deadline = time.monotonic() + job["source_seconds"]
    while True:
        ended, status = os.waitpid(child, os.WNOHANG)
        if ended:
            break
        if time.monotonic() > deadline:
            os.kill(child, signal.SIGKILL)
            os.waitpid(child, 0)
            refuse(f"the source ran longer than {job['source_seconds']:.0f} s and was stopped")
        time.sleep(0.02)
    stop_leftovers()
    status = os.waitstatus_to_exitcode(status)
    if status == -signal.SIGKILL:
        refuse("the source used too much memory and was stopped")
    if status == REFUSED:
        sys.exit(REFUSED)
    if status:
        refuse(f"the process that runs the source stopped with status {status}")


def match_regions(model, path):
    import measure

    if path.stat().st_size > MAXIMUM_REGION_BYTES:
        refuse("the regions of the source take too much space")
    known = [
        (name, measure.fingerprint(face))
        for body in model.bodies
        for name, face in body.faces.items()
    ]
    regions = {}
    for region, faces in json.loads(path.read_text()).items():
        names = []
        for wanted in faces:
            same = [
                name
                for name, face in known
                if abs(face["area"] - wanted["area"]) <= SAME_AREA * wanted["area"]
                and measure.distance(face["centre"], wanted["centre"]) <= SAME_PLACE
                and measure.dot(face["normal"], wanted["normal"]) >= SAME_DIRECTION
            ]
            if len(same) != 1:
                reason = "is not a face of part" if not same else "fits more than one face of part"
                refuse(f"a face of region {region} {reason}")
            names.append(same[0])
        regions[region] = list(dict.fromkeys(names))
    return regions


def prepare(model, given, job, limits):
    import repair
    import step

    before = [repair.measures(body) for body in model.bodies]
    changes = repair.examine(model, limits, review=False)[1]
    for change in changes:
        change["state"] = "accepted" if change["kind"] in job["repairs"] else "refused"
    refused = None
    if any(change["state"] == "accepted" for change in changes):
        decisions = {change["id"]: dict(change) for change in changes}
        try:
            repair.apply(model, changes, decisions, limits, True)
            step.write(model, WORK / "shape.step")
            repair.check_written(model, WORK / "shape.step")
            model.source["shape_sha256"] = checksum(WORK / "shape.step")
        except Refusal as refusal:
            refused = refusal.message
            source = job["source"]
            model = step.read(given, source["name"], source["sha256"])
            changes = repair.examine(model, limits, review=False)[1]
    prepared = {
        "volume_m3": sum(volume or 0.0 for volume, _ in before) * repair.METRES**3,
        "area_m2": sum(area for _, area in before) * repair.METRES**2,
        "refused": refused,
    }
    write("prepared.json", prepared)
    return model, changes


def main():
    job = json.loads((INPUT / "job.json").read_text())
    verify_packages(json.loads((INPUT / "packages.json").read_text()))
    building = job["operation"] == "build"
    sys.path[1:1] = ["/engine/site", "/engine/pure.zip"]
    if building:
        run_source(job)
    import measure
    import repair
    import step

    source = job["source"]
    shape = WORK / "shape.step"
    if building:
        (WORK / "built.step").replace(shape)
        step.without_time(shape)
        model = step.read(shape, source["name"], source["sha256"], "build123d")
        model.source["shape_sha256"] = checksum(shape)
    else:
        given = INPUT / "geometry.step"
        if job["stated_unit"]:
            import units

            shape.write_bytes(given.read_bytes())
            units.state(shape, job["stated_unit"])
            given = shape
        model = step.read(
            given, source["name"], source["sha256"], stated=bool(job["stated_unit"])
        )
        if job["stated_unit"]:
            model.source["shape_sha256"] = checksum(shape)
    limits = repair.limits(model, job["limits"])
    if job["operation"] == "prepare":
        findings = []
        model, changes = prepare(model, given, job, limits)
    else:
        findings, changes = repair.examine(model, limits)
    if building:
        changes = []
        write("regions.json", match_regions(model, WORK / "built.json"))
    if job["operation"] == "apply":
        changes = repair.apply(model, changes, job["decisions"], limits, job["skip_impossible"])
        findings = repair.examine(model, limits)[0]
        step.write(model, shape)
        repair.check_written(model, shape)
        model.source["shape_sha256"] = checksum(shape)
    write("geometry.json", measure.document(model, findings, changes))
    bodies = [] if job["operation"] == "prepare" else model.bodies
    write("view.json", measure.view(model, bodies))
    if job["solids"]:
        (WORK / "solids").mkdir()
        write("solids.json", step.write_solids(model, WORK / "solids"))


main()
