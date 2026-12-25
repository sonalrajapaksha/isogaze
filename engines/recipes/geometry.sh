#!/usr/bin/env bash
set -euo pipefail
sources=$1
install=$2
work=$PWD/unpacked
mkdir -p "$work" "$install/lib/site" "$install/licenses"
for wheel in "$sources"/*.whl; do
  python3 -I -m zipfile -e "$wheel" "$work"
done
rm -rf "$work/threejs_materials/pbr_properties"
find "$work" -type d \( -name tests -o -name test_data \) -prune -exec rm -rf {} +
for notice in "$work"/*.dist-info; do
  package=$(basename "$notice" .dist-info)
  mkdir -p "$install/licenses/$package"
  cp "$notice/METADATA" "$install/licenses/$package/"
  find "$notice" -type f \( -iname '*licen*' -o -iname '*copying*' -o -iname '*notice*' \) \
    -exec cp {} "$install/licenses/$package/" \;
done
python3 -I - "$work" "$install/lib" <<'PYTHON'
import py_compile
import shutil
import sys
import zipfile
from pathlib import Path

work, lib = map(Path, sys.argv[1:])
for source in sorted(work.rglob("*.py")):
    try:
        py_compile.compile(
            str(source),
            cfile=str(source.with_suffix(".pyc")),
            dfile=source.relative_to(work).as_posix(),
            doraise=True,
            invalidation_mode=py_compile.PycInvalidationMode.UNCHECKED_HASH,
        )
    except py_compile.PyCompileError:
        continue
on_disk = {"build123d", "cadquery_ocp_novtk.libs", "scikit_learn.libs"}
on_disk |= {path.relative_to(work).parts[0] for path in work.rglob("*.so")}
with zipfile.ZipFile(lib / "pure.zip", "w", zipfile.ZIP_DEFLATED) as archive:
    for path in sorted(work.rglob("*")):
        name = path.relative_to(work)
        if not path.is_file():
            continue
        if path.suffix == ".py" and path.with_suffix(".pyc").is_file():
            continue
        if name.parts[0] in on_disk:
            target = lib / "site" / name
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, target)
        else:
            entry = zipfile.ZipInfo(name.as_posix(), (1980, 1, 1, 0, 0, 0))
            entry.compress_type = zipfile.ZIP_DEFLATED
            archive.writestr(entry, path.read_bytes())
PYTHON
python3 -I - "$install/lib" > "$install/smoke.log" <<'PYTHON'
import sys

sys.path[:0] = [sys.argv[1] + "/site", sys.argv[1] + "/pure.zip"]
import build123d

part = build123d.Box(10, 20, 30) - build123d.Cylinder(2, 30)
print(build123d.__version__)
print(f"{part.volume:.6f}")
PYTHON
grep -qx 5623.008882 "$install/smoke.log"
