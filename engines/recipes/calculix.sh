#!/usr/bin/env bash
set -euo pipefail
sources=$1
output=$2
jobs=${ISOGAZE_BUILD_JOBS:-2}
export LC_ALL=C
export ZERO_AR_DATE=1
make_cmd=${MAKE:-make}
cc=${CC:-gcc}
fc=${FC:-gfortran}
cmake=${CMAKE:-cmake}
case $(uname -s) in
    Darwin) blas='-framework Accelerate'; lapack=/System/Library/Frameworks/Accelerate.framework ;;
    Linux|MINGW*|MSYS*) blas='-llapack -lblas'; lapack='' ;;
    *) exit 2 ;;
esac
mkdir -p "$output/bin" "$output/licenses" SPOOLES.2.2
tar --no-same-owner -xf "$sources/ccx_2.23.src.tar.bz2"
tar --no-same-owner -xf "$sources/ccx_2.23.test.tar.bz2"
tar --no-same-owner -xf "$sources/arpack-ng-3.9.1.tar.gz"
tar --no-same-owner -xf "$sources/spooles.2.2.tgz" -C SPOOLES.2.2
python3 - "$cc" <<'PY'
from pathlib import Path
import re
import sys
p = Path("SPOOLES.2.2/Make.inc")
p.write_text(re.sub(r"^  CC = .+$", "  CC = " + sys.argv[1], p.read_text(), flags=re.M).replace("  CFLAGS = $(OPTLEVEL)", "  CFLAGS = -O2 -std=gnu89 -Wno-int-conversion -w"))
p = Path('SPOOLES.2.2/Tree/src/makeGlobalLib')
p.write_text(p.read_text().replace('drawTree.c', 'draw.c'))
p = Path("CalculiX/ccx_2.23/src/readnewmesh.c")
p.write_text(p.read_text().replace("return NULL;", "return;", 1))
p = Path('CalculiX/ccx_2.23/src/Makefile')
p.write_text(p.read_text().replace('./date.pl; ', '').replace('-fopenmp', '-static-libgfortran -static-libgcc').replace(' $(LIBS)\n', '\n', 1))
PY
"$make_cmd" -C SPOOLES.2.2 lib CC="$cc" CFLAGS='-O2 -std=gnu89 -Wno-int-conversion -w' > spooles.log 2>&1
ranlib SPOOLES.2.2/spooles.a
"$cmake" -S arpack-ng-3.9.1 -B arpack-build -DCMAKE_Fortran_COMPILER="$fc" \
    -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=OFF -DEXAMPLES=OFF -DBUILD_TESTING=OFF \
    ${lapack:+-DBLA_VENDOR=Apple} > arpack.log 2>&1
"$cmake" --build arpack-build --parallel "$jobs" >> arpack.log 2>&1
"$make_cmd" -C CalculiX/ccx_2.23/src -j "$jobs" CC="$cc" FC="$fc" \
    CFLAGS='-O2 -std=gnu11 -Wno-incompatible-pointer-types -Wno-implicit-function-declaration -I ../../../SPOOLES.2.2 -DARCH="Linux" -DSPOOLES -DARPACK -DMATRIXSTORAGE -DNETWORKOUT' \
    FFLAGS='-O2 -cpp -fallow-argument-mismatch' \
    LIBS="../../../SPOOLES.2.2/spooles.a ../../../arpack-build/libarpack.a $blas -lpthread -lm" > calculix.log 2>&1
cp CalculiX/ccx_2.23/src/ccx_2.23 "$output/bin/ccx"
cp CalculiX/ccx_2.23/src/gpl-2.0.txt "$output/licenses/CalculiX-GPL-2.0.txt"
cp arpack-ng-3.9.1/COPYING "$output/licenses/ARPACK-COPYING"
cp "$sources/spooles.2.2.html" "$output/licenses/SPOOLES-notice.html"
if [[ $(uname -s) = Darwin ]]; then
    mkdir -p "$output/lib"
    quadmath=$("$fc" -print-file-name=libquadmath.dylib)
    install_name=$(otool -D "$quadmath" | tail -1)
    cp -L "$quadmath" "$output/lib/libquadmath.0.dylib"
    install_name_tool -change "$install_name" '@loader_path/../lib/libquadmath.0.dylib' "$output/bin/ccx"
    codesign --force --sign - "$output/bin/ccx"
    runtime_notices=$(python3 - "$quadmath" <<'PYTHON'
from pathlib import Path
import sys
print(next(parent for parent in Path(sys.argv[1]).resolve().parents if (parent / "COPYING.RUNTIME").is_file()))
PYTHON
    )
    for file in COPYING COPYING.LIB COPYING.RUNTIME; do
        cp "$runtime_notices/$file" "$output/licenses/GCC-$file"
    done
fi
cd CalculiX/ccx_2.23/test
for case in beam8p beam8f; do
    OMP_NUM_THREADS=1 "$output/bin/ccx" -i "$case" > "$output/$case.log"
    grep -Fq 'Job finished' "$output/$case.log"
    test -s "$case.frd"
done
python3 - "$output" <<'PYTHON'
import math
import sys
from pathlib import Path


def values(file, columns, section):
    text = file.read_text().split(section, 1)[1]
    rows = []
    for line in text.splitlines():
        terms = line.split()
        if len(terms) == columns + 1 and terms[0].isdigit():
            rows.append((int(terms[0]), [float(x) for x in terms[1:]]))
        elif rows:
            break
    return rows


out = Path(sys.argv[1])
for name, columns, section in (
    ("beam8p", 3, "displacements (vx,vy,vz)"),
    ("beam8f", 4, "E I G E N V A L U E"),
):
    expected = values(Path(name + ".dat.ref"), columns, section)
    measured = values(Path(name + ".dat"), columns, section)
    if not expected or [row for row, _ in expected] != [row for row, _ in measured]:
        sys.exit(f"{name} result rows differ from the upstream reference")
    max_value = max(abs(value) for _, row in expected for value in row)
    absolute_floor = max_value * 1e-10
    max_scaled_error = max(
        abs(a - b) / max(abs(b), absolute_floor / 1e-5)
        for (_, found), (_, wanted) in zip(measured, expected)
        for a, b in zip(found, wanted)
    )
    if not math.isfinite(max_scaled_error) or max_scaled_error > 1e-5:
        sys.exit(f"{name} exceeds the upstream reference tolerance: {max_scaled_error}")
    with (out / f"{name}.log").open("a") as log:
        print(f"Upstream reference passed for {len(expected)} rows. Maximum scaled error {max_scaled_error:g}.", file=log)
PYTHON
