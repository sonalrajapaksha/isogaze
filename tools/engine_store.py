#!/usr/bin/env python3
import argparse
import hashlib
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import urllib.request
from pathlib import Path

RECIPES = Path(__file__).resolve().parents[1] / "engines"
CATALOG = json.loads((RECIPES / "catalog.json").read_text())


def store_path():
    home = Path.home()
    if sys.platform == "darwin":
        data = home / "Library/Application Support"
    elif os.name == "nt":
        data = Path(os.environ["LOCALAPPDATA"])
    else:
        data = Path(os.environ.get("XDG_DATA_HOME", home / ".local/share"))
    root = Path(os.environ.get("ISOGAZE_ENGINE_STORE", data / "isogaze/engines"))
    if not root.is_absolute():
        raise ValueError("ISOGAZE_ENGINE_STORE must be an absolute path")
    root = root.resolve()
    if any((parent / ".git").exists() for parent in (root, *root.parents)):
        raise ValueError("the engine store must be outside Git worktrees")
    return root


def digest(path):
    if path.is_symlink() or not path.is_file():
        raise ValueError(f"expected a regular file: {path}")
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def check(path, expected):
    if digest(path) != expected:
        raise ValueError(f"checksum changed: {path}")


def sources(root, manifest, fetch=False):
    source_root = root / "sources"
    if source_root.is_symlink():
        raise ValueError(f"symbolic link in engine store: {source_root}")
    if fetch:
        source_root.mkdir(parents=True, exist_ok=True)
    for name, (url, expected) in manifest["sources"].items():
        destination = source_root / name
        if fetch and not destination.exists() and not destination.is_symlink():
            with tempfile.TemporaryDirectory(dir=source_root) as temporary:
                downloaded = Path(temporary) / name
                with urllib.request.urlopen(url, timeout=60) as data, downloaded.open("xb") as out:
                    shutil.copyfileobj(data, out)
                check(downloaded, expected)
                try:
                    os.link(downloaded, destination)
                except FileExistsError:
                    pass
        check(destination, expected)
    return source_root


def file_index(directory):
    index = {}
    for path in sorted(directory.rglob("*")):
        if path.is_symlink():
            raise ValueError(f"symbolic link in engine installation: {path}")
        if not path.is_dir():
            index[path.relative_to(directory).as_posix()] = digest(path)
    return index


def verify_entry(root, key):
    if not re.fullmatch(r"[a-f0-9]{64}", key):
        raise ValueError("engine digest must contain 64 lowercase hex digits")
    entries = root / "entries"
    directory = entries / key
    if entries.is_symlink() or directory.is_symlink():
        raise ValueError(f"symbolic link in engine store: {directory}")
    receipt_path = directory / "receipt.json"
    check(receipt_path, key)
    receipt = json.loads(receipt_path.read_bytes())
    actual = file_index(directory)
    del actual["receipt.json"]
    if actual != receipt["files"]:
        raise ValueError(f"installed files changed: {directory}")
    sources(root, receipt)
    return receipt


def build_command(recipe, inputs, output, work, container, kept=None):
    if container is None:
        return ["bash", recipe, inputs, output]
    if not re.fullmatch(r"[a-zA-Z0-9./_:-]+@sha256:[a-f0-9]{64}", container):
        raise ValueError("the build image must be pinned by SHA-256 digest")
    if os.name != "posix":
        raise ValueError("container builds require a Unix host")
    arguments = [
        "docker", "run", "--rm", "--pull=never", "--network=none",
        "--cap-drop=ALL", "--security-opt=no-new-privileges",
        "--pids-limit=128", "--memory=1500m", "--cpus=2",
        "--user", f"{os.getuid()}:{os.getgid()}",
        "--env", "HOME=/tmp",
        "--env", "ISOGAZE_OPENFOAM_ABI_BASE",
        "--volume", f"{recipe}:/rebuild.sh:ro",
        "--volume", f"{inputs}:/sources:ro",
        "--volume", f"{output}:/install",
        "--volume", f"{work}:/diagnostics",
        *(["--volume", f"{kept}:/tmp/isogaze-build"] if kept else []),
        "--workdir", "/tmp", "--entrypoint", "/bin/bash",
        container, "-c", r"""
set -u
mkdir -p /tmp/isogaze-build || exit
cd /tmp/isogaze-build || exit
nice -n 10 bash /rebuild.sh /sources /install
status=$?
find . -maxdepth 1 -type f -name '*.log' -exec cp {} /diagnostics/ \;
exit "$status"
""",
    ]
    return arguments


def kept_directory(path, container):
    if container is None:
        raise ValueError("--keep-build needs --container")
    path.mkdir(parents=True, exist_ok=True)
    if any(path.iterdir()):
        print("This build continues in a used folder, so it is not a clean rebuild.", file=sys.stderr)
    return path.resolve()


def rebuild(root, name, manifest, original_recipe, container=None, keep_build=None):
    kept = kept_directory(keep_build, container) if keep_build else None
    originals = sources(root, manifest)
    entries = root / "entries"
    if entries.is_symlink():
        raise ValueError(f"symbolic link in engine store: {entries}")
    entries.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory(prefix="isogaze-engine-") as temporary,
          tempfile.TemporaryDirectory(prefix=".install-", dir=entries) as install):
        work = Path(temporary)
        inputs = work / "sources"
        output = Path(install) / "engine"
        build = work / "build"
        for directory in (inputs, output, build):
            directory.mkdir()
        for filename, (_, expected) in manifest["sources"].items():
            copy = inputs / filename
            shutil.copyfile(originals / filename, copy)
            check(copy, expected)
        if "explicit_lock" in manifest:
            lock = inputs / "explicit.txt"
            lock.write_text("@EXPLICIT\n" + "".join(
                f"file:///sources/{filename}#{manifest['sources'][filename][1]}\n"
                for filename in manifest["explicit_lock"]
            ))
        recipe = output / "build.sh"
        shutil.copyfile(original_recipe, recipe)
        build_log = output / "build.log"
        build_environment = os.environ.copy()
        abi_base = manifest.get("openfoam_abi_base")
        if abi_base is not None:
            build_environment["ISOGAZE_OPENFOAM_ABI_BASE"] = abi_base
        with build_log.open("wb") as log:
            command = build_command(recipe, inputs, output, build, container, kept)
            result = subprocess.run(command, cwd=build, env=build_environment, stdout=log, stderr=subprocess.STDOUT)
        if result.returncode:
            print(build_log.read_text(errors="replace")[-8000:], file=sys.stderr)
            for diagnostic in sorted(build.glob("*.log")):
                content = diagnostic.read_text(errors="replace")
                errors = [
                    line for line in content.splitlines()
                    if re.search(r"(?:fatal |cmake )?error:", line, re.IGNORECASE)
                ]
                print(f"{diagnostic.name}\n" + "\n".join(errors[:12]), file=sys.stderr)
                print(content[-2500:], file=sys.stderr)
            raise ValueError(f"build of {name} exited with status {result.returncode}")
        machine = platform.machine().lower()
        if container is not None:
            machine = subprocess.check_output(
                ["docker", "image", "inspect", "--format", "{{.Architecture}}", container],
                text=True,
            ).strip()
        runtime_platform = {"amd64": "x86_64", "arm64": "aarch64"}.get(machine, machine)
        index = file_index(output)
        if not any(path.startswith("licenses/") for path in index):
            raise ValueError("engine recipe installed no license texts")
        if not any(path.endswith(".log") and path != "build.log" for path in index):
            raise ValueError("engine recipe installed no test results")
        for program in manifest["programs"]:
            if f"bin/{program}" not in index:
                raise ValueError(f"engine recipe did not install {program}")
        os_name = ("linux" if container is not None else
                   {"Darwin": "macos"}.get(platform.system(), platform.system().lower()))
        receipt = {
            "format": 1,
            "name": name,
            "solver": manifest["solver"],
            "version": manifest["version"],
            "platform": f"{os_name}-{runtime_platform}",
            "sources": manifest["sources"],
            "files": index,
            "build_container": container,
            "openfoam_abi_base": build_environment.get("ISOGAZE_OPENFOAM_ABI_BASE"),
        }
        if "explicit_lock" in manifest:
            receipt["explicit_lock"] = manifest["explicit_lock"]
        record = output / "receipt.json"
        record.write_text(json.dumps(receipt, indent=2, sort_keys=True) + "\n")
        key = digest(record)
        try:
            output.rename(entries / key)
        except OSError:
            if not (entries / key).is_dir():
                raise
        verify_entry(root, key)
        return key


def main():
    parser = argparse.ArgumentParser(description="Manage the local Isogaze engine store")
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("list")
    commands.add_parser("fetch").add_argument("release", choices=CATALOG)
    rebuild_parser = commands.add_parser("rebuild")
    rebuild_parser.add_argument("release_or_digest")
    rebuild_parser.add_argument("--container")
    rebuild_parser.add_argument("--keep-build", type=Path)
    commands.add_parser("verify").add_argument("release_or_digest")
    args = parser.parse_args()
    root = store_path()
    if args.command == "list":
        print(json.dumps({
            "store": str(root),
            "releases": sorted(CATALOG),
            "installed": sorted(path.parent.name for path in (root / "entries").glob("*/receipt.json")
                                if re.fullmatch(r"[a-f0-9]{64}", path.parent.name)),
        }, indent=2))
    elif args.command == "verify":
        key = args.release_or_digest
        if key in CATALOG:
            sources(root, CATALOG[key])
            print(f"Verified sources for {key}")
        else:
            print(json.dumps(verify_entry(root, key), indent=2))
    elif args.command == "fetch":
        sources(root, CATALOG[args.release], fetch=True)
        print(f"Verified sources for {args.release}")
    else:
        key = args.release_or_digest
        if key in CATALOG:
            manifest = CATALOG[key]
            recipe = RECIPES / manifest["recipe"]
        else:
            manifest = verify_entry(root, key)
            manifest["programs"] = [
                path.removeprefix("bin/")
                for path in manifest["files"]
                if path.startswith("bin/")
            ]
            recipe = root / "entries" / key / "build.sh"
        container = args.container or manifest.get("build_container")
        print(rebuild(root, manifest.get("name", key), manifest, recipe, container, args.keep_build))


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        sys.exit(f"Engine store: {error}")
