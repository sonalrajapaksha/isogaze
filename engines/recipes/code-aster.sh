#!/usr/bin/env bash
set -euo pipefail
sources=$1
output=$2
test "$(uname -m)" = x86_64
tar xjf "$sources"/micromamba-*.tar.bz2 bin/micromamba
export MAMBA_ROOT_PREFIX="$PWD/cache"
bin/micromamba create --offline --no-pyc -y -p "$PWD/runtime" -f "$sources/explicit.txt"
mkdir -p "$output/bin" "$output/licenses"
cp -L runtime/bin/python3.12 "$output/bin/aster"
mkdir -p "$output/lib" "$output/share"
tar -C runtime/lib --exclude=__pycache__ --hard-dereference -chf - python3.12 | tar -C "$output/lib" -xf -
cp -L runtime/lib/*.so* "$output/lib/"
cp runtime/lib/elem.1 "$output/lib/"
cp -RL runtime/share/aster "$output/share/"
for package in cache/pkgs/*/info/licenses; do
    if test -d "$package"; then
        cp -RL "$package" "$output/licenses/$(basename "$(dirname "$(dirname "$package")")")"
    fi
done
cp /usr/share/common-licenses/GPL-3 "$output/licenses/"
cat > "$output/bin/aster-env" <<'ENV'
export RUNASTER_ROOT=/engine
export ASTER_LIBDIR=/engine/lib
export ASTER_SITEPACKAGESDIR=/engine/lib/python3.12/site-packages
export ASTER_DATADIR=/engine/share/aster
export ASTER_LOCALEDIR=/engine/share/locale/aster
export ASTER_ELEMENTSDIR=/engine/lib
export LD_LIBRARY_PATH=/engine/lib
export PYTHONHOME=/engine
export PYTHONDONTWRITEBYTECODE=1
export OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1
ENV
sed "s|/engine|$output|g" "$output/bin/aster-env" > environment
source environment
"$output/bin/aster" -P -B -c 'from code_aster.Commands import DEBUT, FIN; DEBUT(); FIN()' > "$output/smoke.log" 2>&1
grep -F 'ARRET NORMAL' "$output/smoke.log"
