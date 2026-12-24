#!/usr/bin/env bash
set -euo pipefail
sources=$1
output=$2
jobs=${ISOGAZE_BUILD_JOBS:-2}
cmake=${CMAKE:-cmake}
export LC_ALL=C
tar --no-same-owner -xf "$sources/elmer-9.0.tgz"
"$cmake" -S elmerfem-release-9.0 -B build -DCMAKE_BUILD_TYPE=Release -DCMAKE_POLICY_VERSION_MINIMUM=3.5 \
    -DCMAKE_INSTALL_PREFIX="$PWD/runtime" -DCMAKE_Fortran_FLAGS=-fallow-argument-mismatch \
    -DWITH_MPI=OFF -DWITH_OpenMP=OFF -DWITH_ELMERGUI=OFF -DWITH_UMFPACK=OFF \
    -DWITH_Mumps=OFF -DWITH_Hypre=OFF -DWITH_Trilinos=OFF > elmer.log 2>&1
"$cmake" --build build --parallel "$jobs" >> elmer.log 2>&1
"$cmake" --install build >> elmer.log 2>&1
ELMER_HOME="$PWD/runtime" LD_LIBRARY_PATH="$PWD/runtime/lib/elmersolver" \
    "$PWD/runtime/bin/ElmerSolver" -v > "$output/version.log" 2>&1
grep -Fq '9.0' "$output/version.log"
python3 - "$PWD/runtime" "$output" <<'PY'
from pathlib import Path
import shutil
import sys

source, output = map(Path, sys.argv[1:])
for name in ("bin", "lib", "share"):
    path = source / name
    if path.is_dir():
        shutil.copytree(path, output / name)
PY
mkdir -p "$output/licenses"
cp elmerfem-release-9.0/fem/LICENSES "$output/licenses/Elmer-LICENSES"
cp elmerfem-release-9.0/license_texts/{GPL-2.txt,LGPL-2.1.txt,ElmerLicensePolicy.txt} "$output/licenses/"
