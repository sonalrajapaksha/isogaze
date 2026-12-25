#!/usr/bin/env bash
set -euo pipefail
sources=$1
output=$2
jobs=${ISOGAZE_BUILD_JOBS:-2}
export LC_ALL=C
mkdir -p "$output/bin" "$output/licenses" build
unpack() {
  mkdir -p "$2"
  tar --no-same-owner --strip-components=1 -xf "$sources/$1.tar.gz" -C "$2"
}
unpack ftetwild source
for part in cli11 fmt spdlog libigl json geogram eigen predicates; do
  unpack "$part" "parts/$part"
done
for part in amgcl libMeshb rply; do
  unpack "$part" "parts/geogram/src/lib/geogram/third_party/$part"
done
case $(uname -m) in
  aarch64) platform=Linux64-gcc-aarch64 ;;
  x86_64) platform=Linux64-gcc ;;
  *) exit 2 ;;
esac
python3 -I - "$platform" <<'PYTHON'
import sys
from pathlib import Path


def replace(name, old, new):
    path = Path(name)
    text = path.read_text()
    if text.count(old) != 1:
        sys.exit(f"{name} is not the expected source")
    path.write_text(text.replace(old, new))


replace("source/cmake/FloatTetwildDependencies.cmake", '"Linux64-gcc"', f'"{sys.argv[1]}"')
replace("source/CMakeLists.txt", "add_subdirectory(tests)", "")
replace(
    "source/CMakeLists.txt",
    "add_library(${PROJECT_NAME} src/Logger.cpp)",
    "add_library(${PROJECT_NAME} src/Logger.cpp)\ntarget_compile_options(${PROJECT_NAME} PUBLIC -fsigned-char)",
)
replace(
    "source/src/TriangleInsertion.cpp",
    "#include <oneapi/tbb.h>\n#include <oneapi/tbb/parallel_for.h>\n\n#ifdef FLOAT_TETWILD_USE_TBB\n",
    "#ifdef FLOAT_TETWILD_USE_TBB\n#include <oneapi/tbb.h>\n#include <oneapi/tbb/parallel_for.h>\n",
)
replace(
    "parts/libigl/cmake/recipes/external/eigen.cmake",
    "include(FetchContent)\n",
    "include(FetchContent)\ncmake_policy(SET CMP0169 OLD)\n",
)
PYTHON
parts=$PWD/parts
cmake -G Ninja -S source -B build -DCMAKE_BUILD_TYPE=Release \
  -DFLOAT_TETWILD_ENABLE_TBB=OFF -DBUILD_TESTING=OFF -DGEOGRAM_WITH_TETGEN=OFF \
  -DGEOGRAM_WITH_TRIANGLE=OFF -DCMAKE_POLICY_VERSION_MINIMUM=3.5 \
  -DFETCHCONTENT_FULLY_DISCONNECTED=ON \
  -DFETCHCONTENT_SOURCE_DIR_CLI11="$parts/cli11" -DFETCHCONTENT_SOURCE_DIR_FMT="$parts/fmt" \
  -DFETCHCONTENT_SOURCE_DIR_SPDLOG="$parts/spdlog" -DFETCHCONTENT_SOURCE_DIR_LIBIGL="$parts/libigl" \
  -DFETCHCONTENT_SOURCE_DIR_JSON="$parts/json" -DFETCHCONTENT_SOURCE_DIR_GEOGRAM="$parts/geogram" \
  -DFETCHCONTENT_SOURCE_DIR_EIGEN="$parts/eigen" \
  -DFETCHCONTENT_SOURCE_DIR_PREDICATES="$parts/predicates" > configure.log 2>&1
ninja -C build -j "$jobs" FloatTetwild_bin > compile.log 2>&1
cp build/FloatTetwild_bin "$output/bin/"
strip "$output/bin/FloatTetwild_bin"
cp source/LICENSE* "$output/licenses/"
for part in cli11 fmt spdlog json geogram eigen predicates; do
  mkdir -p "$output/licenses/$part"
  find "$parts/$part" -maxdepth 1 -type f \( -iname '*licen*' -o -iname 'copying*' \) \
    -exec cp {} "$output/licenses/$part/" \;
done
mkdir -p "$output/licenses/libigl"
cp "$parts/libigl/LICENSE.MPL2" "$output/licenses/libigl/"
python3 -I - > cube.off <<'PYTHON'
corners = [(x, y, z) for x in (0, 1) for y in (0, 1) for z in (0, 1)]
sides = [(0, 1, 3, 2), (4, 6, 7, 5), (0, 4, 5, 1), (2, 3, 7, 6), (0, 2, 6, 4), (1, 5, 7, 3)]
print("OFF\n8 12 0")
for corner in corners:
    print(*corner)
for a, b, c, d in sides:
    print(3, a, b, c)
    print(3, a, c, d)
PYTHON
"$output/bin/FloatTetwild_bin" -i cube.off -o cube.msh --no-binary --no-color --level 6 \
  -a 0.2 -e 0.001 > "$output/cube.log" 2>&1
python3 -I - >> "$output/cube.log" <<'PYTHON'
from pathlib import Path

lines = Path("cube.msh").read_text().split("\n")
at = lines.index("$Nodes")
count = int(lines[at + 1])
points = [tuple(map(float, line.split()[1:4])) for line in lines[at + 2 : at + 2 + count]]
at = lines.index("$Elements")
count = int(lines[at + 1])
volume = 0
for line in lines[at + 2 : at + 2 + count]:
    o, a, b, c = (points[int(node) - 1] for node in line.split()[-4:])
    u, v, w = ([p[i] - o[i] for i in range(3)] for p in (a, b, c))
    volume += abs(
        u[0] * (v[1] * w[2] - v[2] * w[1])
        - u[1] * (v[0] * w[2] - v[2] * w[0])
        + u[2] * (v[0] * w[1] - v[1] * w[0])
    ) / 6
if not count or abs(volume - 1) > 0.01:
    raise SystemExit(f"the unit cube has volume {volume} in {count} cells")
print(f"The unit cube has volume {volume:.6f} in {count} cells.")
PYTHON
