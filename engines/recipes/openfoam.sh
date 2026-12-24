#!/usr/bin/env bash
set -o pipefail
set -e
sources=$1
output=$2
jobs=${ISOGAZE_BUILD_JOBS:-2}
export LC_ALL=C
tar --no-same-owner -xf "$sources/OpenFOAM-v2412.tgz"
cd OpenFOAM-v2412
case $(uname -s) in
    Darwin) compiler=Clang ;;
    Linux) compiler=Gcc ;;
    *) printf '%s\n' 'OpenFOAM requires a Linux or macOS compiler for this recipe'; exit 2 ;;
esac
set +e
source etc/bashrc "WM_COMPILER=$compiler" WM_MPLIB=dummy 'WM_COMPILE_CONTROL=~openmp'
set -e
test "$WM_PROJECT_VERSION" = v2412
export WM_NCOMPPROCS=$jobs
wmake -build-info
(cd wmake/src && make)
wmakeLnIncludeAll -update src
sed '/^wmake \$targetType atmosphericModels/q' src/Allwmake > src/IsogazeAllwmake
bash -e src/IsogazeAllwmake -j "$jobs" > ../openfoam-libraries.log 2>&1
apps=(
    solvers/incompressible/simpleFoam
    solvers/heatTransfer/buoyantBoussinesqSimpleFoam
    utilities/mesh/generation/blockMesh
    utilities/mesh/manipulation/checkMesh
    utilities/miscellaneous/foamDictionary
    utilities/miscellaneous/foamListTimes
    utilities/postProcessing/dataConversion/foamToVTK
)
mkdir -p "$output/bin" "$output/lib" "$output/licenses"
for app in "${apps[@]}"; do
    wmake -j "$jobs" "applications/$app" >> ../openfoam-apps.log 2>&1
    cp "$FOAM_APPBIN/${app##*/}" "$output/bin/"
    "${FOAM_APPBIN}/${app##*/}" -help > "$output/${app##*/}.log" 2>&1
done
python3 - "$FOAM_LIBBIN" "$output/lib" <<'PY'
from pathlib import Path
import shutil
import sys

source, output = map(Path, sys.argv[1:])
for path in source.rglob("*"):
    if path.is_file() and path.suffix in (".so", ".dylib"):
        destination = output / path.relative_to(source)
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(path, destination)
PY
cp -RL etc "$output/etc"
cp COPYING "$output/licenses/OpenFOAM-GPL.txt"
