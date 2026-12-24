import hashlib
import json
import os
import sys
from pathlib import Path

sys.path.insert(0, "/input")
from outcome import ALTERED_PACKAGES, refuse

ENGINE = Path("/engine")
INPUT = Path("/input")
WORK = Path("/work")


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
        with found[name].open("rb") as stream:
            if hashlib.file_digest(stream, "sha256").hexdigest() != expected[name]:
                refuse(f"the geometry package file {name} was changed", ALTERED_PACKAGES)


def write(name, value):
    (WORK / name).write_text(json.dumps(value, allow_nan=False, separators=(",", ":")))


def main():
    job = json.loads((INPUT / "job.json").read_text())
    verify_packages(json.loads((INPUT / "packages.json").read_text()))
    sys.path[1:1] = ["/engine/site", "/engine/pure.zip"]
    import measure
    import repair
    import step

    source = job["source"]
    model = step.read(INPUT / "geometry.step", source["name"], source["sha256"])
    limits = repair.limits(model, job["limits"])
    findings, changes = repair.examine(model, limits)
    if job["operation"] == "apply":
        changes = repair.apply(model, changes, job["decisions"], limits)
        findings = repair.examine(model, limits)[0]
        step.write(model, WORK / "shape.step")
        with (WORK / "shape.step").open("rb") as stream:
            model.source["shape_sha256"] = hashlib.file_digest(stream, "sha256").hexdigest()
    write("geometry.json", measure.document(model, findings, changes))
    write("view.json", measure.view(model))


main()
