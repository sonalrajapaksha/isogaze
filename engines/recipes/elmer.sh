#!/usr/bin/env bash
set -euo pipefail
sources=$1
output=$2
jobs=${ISOGAZE_BUILD_JOBS:-2}
cmake=${CMAKE:-cmake}
export LC_ALL=C
tar --no-same-owner -xf "$sources/elmer-9.0.tgz"
"$cmake" -S elmerfem-release-9.0 -B build -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_POLICY_VERSION_MINIMUM=3.5 -DCMAKE_C_STANDARD=11 \
    '-DCMAKE_C_FLAGS=-Wno-error=implicit-function-declaration -Wno-error=incompatible-pointer-types' \
    -DCMAKE_INSTALL_PREFIX="$output" -DCMAKE_Fortran_FLAGS=-fallow-argument-mismatch \
    -DCMAKE_Fortran_FLAGS_RELEASE=-O1 \
    -DWITH_MPI=OFF -DWITH_OpenMP=OFF -DWITH_ELMERGUI=OFF \
    -DWITH_Mumps=OFF -DWITH_Hypre=OFF -DWITH_Trilinos=OFF > elmer.log 2>&1
"$cmake" --build build --parallel "$jobs" --target Solver_TGT HeatSolve FlowSolve ResultOutputSolve >> elmer.log 2>&1
mkdir -p "$output/bin" "$output/lib/elmersolver" "$output/share/elmersolver/lib" "$output/licenses"
find build/fem/src -maxdepth 1 -type f -name ElmerSolver -exec cp '{}' "$output/bin/ElmerSolver" \;
find build \( -type f -o -type l \) \( -name 'lib*.so' -o -name 'lib*.so.*' -o -name 'lib*.dylib' \) \
    -exec cp -L '{}' "$output/lib/elmersolver/" \;
for module in HeatSolve FlowSolve ResultOutputSolve; do
    find build/fem/src/modules -type f \( -name "$module.so" -o -name "$module.dylib" \) \
        -exec cp '{}' "$output/share/elmersolver/lib/" \;
done
cp elmerfem-release-9.0/fem/src/{SOLVER.KEYWORDS,elements.def} "$output/share/elmersolver/lib/"
cp elmerfem-release-9.0/fem/LICENSES "$output/licenses/Elmer-LICENSES"
cp elmerfem-release-9.0/license_texts/{GPL-2.txt,LGPL-2.1.txt,ElmerLicensePolicy.txt} "$output/licenses/"
ELMER_HOME="$output" LD_LIBRARY_PATH="$output/lib/elmersolver" DYLD_LIBRARY_PATH="$output/lib/elmersolver" \
    "$output/bin/ElmerSolver" -v > "$output/version.log" 2>&1
grep -Fq '9.0' "$output/version.log"
