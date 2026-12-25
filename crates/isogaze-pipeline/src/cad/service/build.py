import ast
import json
import os
import sys
import traceback
import types
from os.path import realpath
from pathlib import Path

clustering = types.ModuleType("sklearn.cluster")
clustering.DBSCAN = None
sys.modules["sklearn.cluster"] = clustering

import build123d
import numpy

import measure
from outcome import Refusal, refuse

SOURCE = "part.py"
WORK = Path("/work")
ALLOWED = {
    "__future__",
    "build123d",
    "collections",
    "copy",
    "dataclasses",
    "enum",
    "functools",
    "itertools",
    "math",
    "numpy",
    "typing",
}
READABLE = ("/engine/", "/input/", "/usr/lib/python3", "/usr/local/lib/", "/dolfinx-env/")
FORBIDDEN = {
    "subprocess.Popen": "starts another program",
    "os.system": "starts another program",
    "os.exec": "starts another program",
    "os.posix_spawn": "starts another program",
    "os.fork": "starts another process",
    "os.forkpty": "starts another process",
    "os.kill": "stops a process",
    "os.link": "makes a link",
    "os.symlink": "makes a link",
    "os.rename": "renames a file",
    "ctypes.dlopen": "loads a library",
}
WRITABLE = {"/work/built.json", "/work/refusal.json"}
MAXIMUM_NAME = 200
MAXIMUM_REGIONS = 20_000


class Forbidden(BaseException):
    pass


def guard(event, arguments):
    if event.startswith("socket."):
        raise Forbidden("the source opens a network connection, which is not allowed")
    if event in FORBIDDEN:
        raise Forbidden(f"the source {FORBIDDEN[event]}, which is not allowed")
    if event == "open":
        path, mode, flags = arguments
        if type(path) is not str or not path.startswith("/"):
            raise Forbidden("the source opens a file without its full path, which is not allowed")
        place = realpath(path)
        writes = not isinstance(flags, int) or flags & (os.O_WRONLY | os.O_RDWR | os.O_CREAT)
        if not (place in WRITABLE if writes else place.startswith(READABLE)):
            raise Forbidden(f"the source opens the file {path[:200]}, which is not allowed")


def source_line(error):
    lines = [
        frame.lineno
        for frame in traceback.extract_tb(error.__traceback__)
        if frame.filename == SOURCE
    ]
    return f"line {lines[-1]}: " if lines else ""


def check_imports(tree):
    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            names = [item.name for item in node.names]
        elif isinstance(node, ast.ImportFrom):
            names = [node.module or "."]
        else:
            continue
        for name in names:
            if name.split(".")[0] not in ALLOWED:
                refuse(
                    f"line {node.lineno}: the source imports {name}, which is not allowed. "
                    f"It may import {', '.join(sorted(ALLOWED - {'__future__'}))}"
                )


def parsed(text):
    try:
        tree = ast.parse(text, SOURCE)
        code = compile(tree, SOURCE, "exec")
    except (SyntaxError, ValueError, RecursionError) as error:
        line = getattr(error, "lineno", None)
        refuse(f"{f'line {line}: ' if line else ''}{getattr(error, 'msg', None) or error}")
    check_imports(tree)
    return code


def reason(error):
    if type(error) is Forbidden:
        return str(error)
    if isinstance(error, MemoryError):
        return "the source used too much memory"
    try:
        return f"{type(error).__name__}: {str(error)[:2000]}"
    except BaseException:
        return "the source raised an error without a readable message"


def built_shape(space):
    part = space.get("part")
    if isinstance(part, build123d.BuildPart):
        part = part.part
    if not isinstance(part, build123d.Shape) or not part:
        refuse("the source must set part to a build123d Part, Solid or Compound")
    if not part.solids():
        refuse("part has no solid")
    return part


def region_faces(space):
    regions = space.get("regions", {})
    if not isinstance(regions, dict) or len(regions) > MAXIMUM_REGIONS:
        refuse(f"regions must be a dict with at most {MAXIMUM_REGIONS} names")
    found = {}
    for name, faces in regions.items():
        if not isinstance(name, str) or not 0 < len(name) <= MAXIMUM_NAME or not name.isprintable():
            refuse(f"a region name must be printable text of 1 to {MAXIMUM_NAME} characters")
        faces = [faces] if isinstance(faces, build123d.Face) else list(faces)
        if not faces or not all(isinstance(face, build123d.Face) for face in faces):
            refuse(f"region {name} must be a face or a list of faces of part")
        found[str.__str__(name)] = [measure.fingerprint(face.wrapped) for face in faces]
    return found


def run(job):
    code = parsed(Path("/input", SOURCE).read_text(encoding="utf-8"))
    space = {"__name__": "part", "parameters": job["parameters"]}
    sys.addaudithook(guard)
    try:
        exec(code, space)
        part = built_shape(space)
        regions = json.dumps(region_faces(space))
        written = build123d.export_step(part, str(WORK / "built.step"))
    except Refusal:
        raise
    except BaseException as error:
        refuse(f"{source_line(error)}{reason(error)}")
    if not written:
        refuse("OpenCASCADE could not write the part")
    (WORK / "built.json").write_text(regions)
