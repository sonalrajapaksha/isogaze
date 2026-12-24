import ast
import json
import os
import resource
import sys
import traceback
import types
from pathlib import Path

clustering = types.ModuleType("sklearn.cluster")
clustering.DBSCAN = None
sys.modules["sklearn.cluster"] = clustering

import build123d
import numpy

import measure
from outcome import refuse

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
    "ctypes.dlopen": "loads a library",
}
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
        writes = isinstance(flags, int) and flags & (os.O_WRONLY | os.O_RDWR | os.O_CREAT)
        if writes or not str(path).startswith(READABLE):
            raise Forbidden(f"the source opens the file {str(path)[:200]}, which is not allowed")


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


def execute(text, parameters):
    try:
        tree = ast.parse(text, SOURCE)
        code = compile(tree, SOURCE, "exec")
    except (SyntaxError, ValueError, RecursionError) as error:
        line = getattr(error, "lineno", None)
        refuse(f"{f'line {line}: ' if line else ''}{getattr(error, 'msg', None) or error}")
    check_imports(tree)
    space = {"__name__": "part", "parameters": parameters}
    resource.setrlimit(resource.RLIMIT_NPROC, (1, 1))
    guarding = [True]
    sys.addaudithook(lambda event, arguments: guarding[0] and guard(event, arguments))
    problem = None
    try:
        exec(code, space)
    except Forbidden as error:
        problem = f"{source_line(error)}{error}"
    except MemoryError as error:
        problem = f"{source_line(error)}the source used too much memory"
    except BaseException as error:
        problem = f"{source_line(error)}{type(error).__name__}: {str(error)[:2000]}"
    guarding[0] = False
    if problem:
        refuse(problem)
    return space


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
        found[name] = [measure.fingerprint(face.wrapped) for face in faces]
    return found


def run(job):
    space = execute(Path("/input", SOURCE).read_text(encoding="utf-8"), job["parameters"])
    part = built_shape(space)
    regions = region_faces(space)
    if not build123d.export_step(part, str(WORK / "built.step")):
        refuse("OpenCASCADE could not write the part")
    (WORK / "built.json").write_text(json.dumps(regions))

