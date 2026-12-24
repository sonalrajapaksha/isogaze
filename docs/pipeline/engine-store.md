# Local engine store

The engine catalog pins exact release archives, build inputs and checksums. Download the release into the local engine store once, then rebuild using the cached files. Engine source, license texts, build and test logs, and executables stay in the local data folder.

```sh
python3 tools/engine_store.py list
python3 tools/engine_store.py fetch calculix-2.23
python3 tools/engine_store.py verify calculix-2.23
python3 tools/engine_store.py rebuild calculix-2.23
python3 tools/engine_store.py verify <installed-digest>
python3 tools/engine_store.py rebuild <installed-digest>
```

Use Python 3.11 or later. The default store is under `~/Library/Application Support/isogaze/engines` on macOS, `${XDG_DATA_HOME:-~/.local/share}/isogaze/engines` on Linux, and `%LOCALAPPDATA%\isogaze\engines` on Windows. Set `ISOGAZE_ENGINE_STORE` to an absolute path outside Git to use another location. Give write access only to the engineer who manages these local installations.

Each completed build creates `entries/<digest>/receipt.json`. The directory name is the receipt's SHA-256. The receipt pins the program and runtime files, the exact recipe, the license files and the results of the recipe's build smoke tests. Verification refuses changed, missing, additional and symbolic-link files. Fetch refuses to replace a changed download. For recovery, move the changed file out of the store so its original remains available for inspection, then fetch again.

Rebuilding by release uses the repository recipe. Rebuilding by receipt uses the archived copy of the recipe. Both rebuild commands read the cached sources and never fetch them. A different compiler or runtime, or timing recorded in a smoke log, can change the receipt digest. The receipt identifies one build. Retain old receipts and builds for projects that refer to them. The smoke tests cover executable startup and selected examples. Capability verification uses its own reference cases.

## Build environments

| Engine | Dependencies | Scope |
| --- | --- | --- |
| CalculiX 2.23 | Bash, Python, Make, Perl, C compiler, gfortran and CMake | SPOOLES and ARPACK-NG from pinned sources. Accelerate on macOS. BLAS and LAPACK on Linux |
| OpenFOAM 2412 | Bash, Python, Make, flex, Clang on macOS or GCC on Linux, zlib headers | Serial build using dummy MPI. Builds the solver libraries and the selected mesh, solver, and result tools |
| Elmer 9.0 | Bash, Python, CMake, C, C++ and Fortran compilers, BLAS and LAPACK | Serial command line without ElmerGUI, MPI or optional parallel solvers |

On Linux the native build can run in a local container. Mount the checkout read-only at `/repo` and the populated store read-write at `/store`. Use `--network=none`, `--pull=never`, `--cap-drop=ALL`, `--security-opt=no-new-privileges` and limits for CPU, memory and processes. Set `ISOGAZE_ENGINE_STORE=/store` and run the same Python command. The build environment needs to have its compiler and system libraries installed already. The local store contains solver sources and recipes. Keep compatible build toolchains separately.

### Windows build recipes

These recipes are untested. Use an MSYS2 MinGW-w64 shell with the corresponding GCC, gfortran, CMake, Python, BLAS, LAPACK and Make packages for CalculiX. Use the pinned source archives and the same SPOOLES and ARPACK build steps. Preserve the MinGW DLLs needed by the binary alongside it. For OpenFOAM, use the release's `wmake/rules/win64Mingw` cross-build configuration on Linux and the two-pass Pstream dependency order in `src/Allwmake`. The upstream release describes its Windows support as runtime only. Run the build smoke tests on a Windows test host before recording a Windows receipt. Isogaze currently requires supported process and filesystem confinement to launch native solvers.
