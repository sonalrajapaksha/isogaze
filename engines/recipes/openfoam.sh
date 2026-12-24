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
    Darwin)
        compiler=Clang
        if [[ -e copying ]]; then
            printf '%s\n' 'OpenFOAM requires a case-sensitive build directory. Point TMPDIR to a case-sensitive volume.'
            exit 2
        fi
        ;;
    Linux) compiler=Gcc ;;
    *) printf '%s\n' 'OpenFOAM requires a Linux or macOS compiler for this recipe'; exit 2 ;;
esac
set +e
source etc/bashrc "WM_COMPILER=$compiler" WM_MPLIB=dummy 'WM_COMPILE_CONTROL=~openmp'
set -e
test "$WM_PROJECT_VERSION" = v2412
export WM_NCOMPPROCS=$jobs
if [[ -n ${ISOGAZE_OPENFOAM_ABI_BASE:-} ]]; then
    test "$(uname -s)" = Linux
    set +e
    source "$ISOGAZE_OPENFOAM_ABI_BASE/etc/bashrc"
    set -e
    test "$WM_PROJECT_VERSION" = v2412
    export FOAM_APPBIN="$PWD/isogaze-bin"
    mkdir -p "$FOAM_APPBIN"
else
    wmake -build-info
    (cd wmake/src && make)
    wmakeLnIncludeAll -update src
    if [[ $(uname -s) == Linux ]]; then
        bash -e src/Allwmake -j "$jobs" > ../openfoam-libraries.log 2>&1
    else
        sed '/^wmake \$targetType atmosphericModels/q' src/Allwmake > src/IsogazeAllwmake
        bash -e src/IsogazeAllwmake -j "$jobs" > ../openfoam-libraries.log 2>&1
    fi
fi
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
runtime_libraries() {
    if [[ -n ${ISOGAZE_OPENFOAM_ABI_BASE:-} ]]; then
        printf '%s\n' "$FOAM_LIBBIN/libfieldFunctionObjects.so"
        ldd "$FOAM_LIBBIN/libfieldFunctionObjects.so" "$output/bin/"* |
            awk -v root="$FOAM_LIBBIN/" 'index($3, root) == 1 { print $3 }' |
            sort -u
    else
        find "$FOAM_LIBBIN" \( -name '*.so' -o -name '*.dylib' -o -name '*.so.*' \) -print
    fi
}
while IFS= read -r library; do
    name=${library#"$FOAM_LIBBIN/"}
    mkdir -p "$output/lib/$(dirname "$name")"
    cp -L "$library" "$output/lib/$name"
done < <(runtime_libraries)
cp -RL etc "$output/etc"
cp COPYING "$output/licenses/OpenFOAM-GPL.txt"
