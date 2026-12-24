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
