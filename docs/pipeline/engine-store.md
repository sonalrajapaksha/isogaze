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

## Offline rebuild evidence

The [verified build manifest](../../engines/verified-builds.json) records executable and receipt digests.

On macOS Arm64, the CalculiX build ran with networking denied by `sandbox-exec`. It read the cached archives and produced receipt `92c97ce942e44cf96f985e44c6713c241c57757e9e32a9ea1990da7e946fc11b` and executable SHA-256 `4e41da72051714f07995c8258fa74afe1907a62df636bdb202891f4f747c64ab`. The 425 displacement rows in upstream `beam8p` had a maximum scaled error of 2.54 × 10⁻⁷ against the upstream reference. All ten eigenvalue rows in `beam8f` matched the reference at its printed precision.

On Linux Arm64, the build completed in a network-disabled container based on `dolfinx/dev-env@sha256:26cba2e85b7899e2938ff67fcc725a61a1c08ecb7d64455a223ea002f8de4436`. Receipt `59111c7f0b7a40519f506c76c90320ad6202783bbdc51f83ea2ad22dc2fafc20` verified against executable SHA-256 `6741e00ddb5bfbc58f561b496c7db1a42be65340d504721e608a6584f99a2758`. Both upstream beam jobs finished and wrote their result files. This earlier recipe checked completion before the numeric comparison was added.

The fTetWild mesher at commit `8118f810` built from its cached archives in the same network-disabled container in 11 minutes on two cores on 26 December 2026. Receipt `95211dbce9b3da4a10625fcbe1842b2f943770e0999960b96ccce546f708a6c7` verified. Its smoke test meshes a unit cube and compares the volume with 1.

The OpenFOAM and Elmer offline builds and the project reroute are recorded below.

## Select a local build

Set the project pipeline entry's `engine_sha256` to the verified receipt digest. A different digest invalidates the solve stage. A missing or changed installed build is refused. Remove the digest to use the pinned Docker route. For a standalone case, pass `--engine-sha256 <installed-digest>` to `isogaze solve`.

Native execution applies the configured solver grant through the existing filesystem and process supervisor. The grant sets the threading limits of the verified programs and their numerical libraries. Linux also restricts process affinity to the granted core count. On macOS the core grant uses these verified engine and library thread limits. The OpenFOAM connector runs serially. The verified program and its runtime files are copied into private read-only runtime staging. Case input is generated into private staging. The supervisor monitors wall time, memory, output size and cancellation. Native checkpoint and resume are unavailable.

On case-insensitive macOS filesystems, set `TMPDIR` to a case-sensitive build volume before rebuilding OpenFOAM. The source includes headers whose names differ from system headers only by case.

Use `rebuild <release> --container <image@sha256:digest>` to run a Linux build through a pinned local toolchain with networking disabled. An optional OpenFOAM bootstrap rebuilds the selected executables against the pinned OpenCFD image's prebuilt release libraries. Set `ISOGAZE_OPENFOAM_ABI_BASE=/usr/lib/openfoam/openfoam2412` and use the image from the solver ADR. The bootstrap keeps the release library dependency closure with the rebuilt programs and records the base image. It is a source rebuild of the selected programs, with the base providing the libraries.

Add `--keep-build <folder>` to a container build to keep its build output. After a small change of the recipe, the next build with the same folder compiles only what changed. Start with an empty folder for a package that others will use, because only that is a clean rebuild. The tool prints a line when the folder was used before.

## Project reroute evidence

On macOS Arm64, `isogaze solve fixtures/phase06/cantilever.json --engine-sha256 92c97ce942e44cf96f985e44c6713c241c57757e9e32a9ea1990da7e946fc11b` passed through the native supervisor. The structured case reported a tip displacement of −0.000740593 m.

A version 2 cantilever project then passed with the same stored engine and again after removing `engine_sha256` to select the pinned CalculiX Docker image. Both routes reported 0.000742379916666666 m for the project tip displacement magnitude. This migration changed the execution route for CalculiX. The cross-engine Elmer comparison has its own fixture.

The macOS OpenFOAM build passed source extraction and reached compilation of the core OpenFOAM library on a case-sensitive scratch volume. The full selected tool bundle has no macOS receipt yet.

On Linux Arm64, the network-disabled OpenFOAM bootstrap built the selected programs from the cached 2412 release archive using the pinned base image's release libraries. Receipt `cba85efc15099090b64817ac1fa597d3f6503f3d5b59871e72f4b170a3fd0741` verified. The rebuilt `blockMesh`, `checkMesh` and `simpleFoam` completed the Phase 06 pipe case in the isolated container. The pressure drop was 0.323424 Pa versus 0.320000 Pa, a 1.07% relative difference against the fixed 8% tolerance. The inlet and outlet flows balanced at the printed precision. This bootstrap evidence covers recompiling the programs with cached release libraries. The refined 120 × 32 pipe on the pinned Docker route passed a 3% reference with 1.16% error. The full library rebuild remains open.

The serial Linux Arm64 Elmer build succeeded in the network-disabled toolchain container. Receipt `ee241e8ca39cf09c01b01eeaa36ca5e5dc29d68e56b35438ca595ad3062cfee8` includes the heat and result-output modules and solver version smoke result. The [standalone conduction comparison](../../fixtures/phase12/engine-comparison/README.md) gave 350 K at all four midplane nodes for Elmer and CalculiX. The [conduction project](../../fixtures/phase12/engine-comparison/project-conduction/project.json) passed both routes on the same 1,304 quadratic tetrahedra.

## B28 rebuild drill

The following elapsed times use the recipe-copy and receipt timestamps from the local installed entries. They include the successful build, smoke tests and store publication. The upstream source hosts were unavailable to each build because its sandbox or container denied networking. Unsuccessful attempts are outside the timings.

| Engine and route | Cached inputs | Elapsed | Evidence and remaining qualification |
| --- | --- | --- | --- |
| CalculiX 2.23, macOS Arm64 | CalculiX 2.23, SPOOLES 2.2 and ARPACK-NG archives | 3 min 59 s | The static displacements and eigenvalues matched the upstream references. The cantilever project passed on this build and on the pinned CalculiX Docker image. |
| CalculiX 2.23, Linux Arm64 | The same archives and the pinned Linux toolchain image | 3 min 52 s | Both upstream beam jobs wrote result files. Numeric comparison in that original recipe run is unverified. |
| OpenFOAM 2412, Linux Arm64 bootstrap | The OpenFOAM release source archive and the pinned OpenCFD image with release libraries | 3 min 31 s | The selected programs were rebuilt and passed the pipe case. A rebuild of the library set from source remains open. |
| Elmer 9.0, Linux Arm64 | The Elmer 9.0 source archive and the pinned Linux toolchain image | 1 min 57 s | The serial solver and selected thermal modules built. Elmer and CalculiX each returned 350 K at all four slab midplane nodes. The second build below exercised project migration. |


The second offline Elmer build used the same stored sources and toolchain, adding FlowSolve to the heat and output modules. The recipe and receipt timestamps place it between 20:42 and 20:46 NZDT on 24 December. Its digest is `d64e41b23ae5ca3aa5194f176b0eaec3d15f53079397baa3e1b95babeb982353`. Copy the project directory to a writable location and run `isogaze run project.json --out calculix.json`. Set only `pipeline.engine_sha256` to that digest and run again with `--out elmer.json`. Geometry, mesh and case were reused. The solve and verification stages ran again. CalculiX returned 64.000001 W and Elmer returned 63.99999995 W against 64 W. Both passed the prescribed reaction and global balance checks.

The [duct project](../../fixtures/phase12/engine-comparison/project-duct/project.json) changes only the engine digest from OpenFOAM to Elmer. Copy the folder and run the commands above with separate output names. The original uniform-inlet calculation gave a 17% pressure discrepancy and prescribed its own outlet flux by continuity. That result is withdrawn as migration evidence. The replacement tests the computed pressure loss against 0.14227077 Pa from the no-slip square-duct series at a fixed 5% tolerance. On 25,502 tetrahedra OpenFOAM returned 0.14054838 Pa (1.21% error) and Elmer returned 0.13733949 Pa (3.47% error). The 0.00320889 Pa difference is within the combined absolute error of 0.00665366 Pa. Both project routes meet B28 on this quantity. The [refinement record](../../fixtures/phase12/engine-comparison/project-duct/refinement.json) includes failed meshes and the unconstrained-outlet diagnostic. The [conduction measurements](../../fixtures/phase12/engine-comparison/project-conduction/comparison.json) include the individual heat and balance checks.

The fluid route accepts one uniform or fully developed inlet, one opposite pressure outlet and linear tetrahedra with stationary, slip or tangentially moving walls. Elmer applies the requested outlet traction. For a fully developed axis-aligned duct, the transverse outlet velocities vanish and the axial velocity remains free. The prescribed nodal inlet profile is zero at no-slip edges and integrates to the requested mean. The reference pressure loss for fully developed rectangular flow is tested separately on the OpenFOAM route.


The Linux Arm64 OpenFOAM receipt also ran the [120 × 32 pipe](../../fixtures/phase12/engine-comparison/pipe-refined.json) through the verified project runtime. The pressure loss was 0.32371317 Pa against 0.32000000 Pa at the 3% limit. The duct project now pins the OpenFOAM bootstrap receipt before switching to Elmer. Both program trees are verified on copy and mounted read-only at `/engine` in the pinned image. The input and writable solver directories retain their existing quotas. The release image still supplies the operating system and toolchain dependencies.

## Overnight Linux library rebuild

The Linux source recipe runs the full OpenFOAM 2412 `src/Allwmake` library list and builds the selected solver and inspection programs. The pinned Arm64 image provides the compiler. Disable the bootstrap environment before launching the full route.

```sh
unset ISOGAZE_OPENFOAM_ABI_BASE
nice -n 10 python3 tools/engine_store.py rebuild openfoam-2412 --container opencfd/openfoam-dev@sha256:2b206bc51fd428996d0ebbe67d751cc8f7e8d86aa431a62e6b409a40a5f38483
```

The build container denies networking, limits the job to two cores and runs the recipe at niceness 10. The host preflight at 21:49 NZDT on 24 December showed 14.96 GiB available after cleaning this worktree’s debug output. The build needs at least 23 GiB free to allow 8 GiB for scratch space and retain 15 GiB. The 23:00 guard checks free space again. A full Linux library receipt is pending. The macOS bundle and Windows execution remain untested.

## Code_Aster on Apple silicon

The source lock for Code_Aster 18.2.1 names every conda-forge package in installation order. The download includes 70 packages and micromamba 2.10.0. The solver package reports GPL-3.0-only AND CECILL-C AND Apache-2.0 AND LGPL-3.0-only. The recipe uses the pinned CalculiX image as a Linux x86-64 host under emulation. The upstream Linux installation guide describes a 6 GB Singularity image. The conda-forge package and its MFront, MGIS and MEDCoupling dependencies lack Linux arm64 builds. The catalogue records compressed download bytes and SHA-256 digests. The unpacked runtime needs about 1.2 GB and each solve takes a private copy.

```sh
python3 tools/engine_store.py fetch code-aster-18.2.1
python3 tools/engine_store.py rebuild code-aster-18.2.1
python3 tools/engine_store.py verify <digest>
```

The offline smoke test on this Mac finished with receipt `04149a69569b82a91d04b07b0ab28ee132e7c6b1444df504056312c193f5af79`. The local run under emulation took 26.7 seconds for one linear static element, including extraction of nodal fields. MFront and MGIS are dependencies. Compiling new laws needs a separate compiler toolchain.

### Comparing a version 3 solid case

Run `isogaze capability compare linear-static-solid axial-cube-aster <digest>` with the digest from the local store. The comparison checks that both routes see the same case hash and the same quantities. Each output includes both values, units, the absolute difference and the allowed difference from the reference tolerance. Both sets of solver checks must pass as well. Comparison leaves the evidence files alone.

The fixed Code_Aster command file reads the generated solid mesh and numeric data. The static route supports isotropic linear elasticity. It uses the same nodal distribution as the CalculiX route, including pressure loads. The returned reactions plus applied forces give the internal nodal forces used in the shared force and moment checks. Stress recovery can differ at boundaries. The prescribed cube uses symmetry planes, a 1000 N load and a 200 GPa material. Its exact extension is 5 nm. This case checks uniform axial tension only.

Static, frequency and buckling decks identify nodes and material groups by position. The requested number of modes must be present and each displacement field must have one entry for every node. Mode shapes are scaled to unit peak displacement. The frequency route uses the assembled mass matrix and the free directions to obtain the moving mass for each axis. Buckling with a rigid end coupling requires the CalculiX route.

### Code_Aster resource grant

The pinned catalogue declares a Code_Aster capability-run minimum of 1500 MiB RAM and 384 MiB scratch disk. The supervisor refused the standard 64 MiB scratch budget because the solver created 126 MiB of permanent and 84 MiB of temporary JEVEUX storage for one element. A trial with shorter records under 256 MiB of memory stopped with exit status 137 before the first solve. The emulated one-element static step reached 1144 MiB of virtual memory according to its solver log. Its CPU and wall-time limits, isolated folder, private read-only snapshot, network denial and host capacity checks still apply. A case using explicit grants below either minimum gets a resource error naming both minimum values. The trusted catalogue sets these values at build time. The case and agent have no fields for editing them.

### Reproduction limits on the shared Mac

The axial cube produced 5.0e−9 m in the isolated Code_Aster smoke solve and approximately 5.0e−9 m in the CalculiX capability run. The full stored comparison on 26 December 2026 stopped at host admission twice. The command requested 1,841,299,456 bytes, and the two available budgets were 612,591,206 and 615,078,297 bytes. These are separate measurements. The comparison has no passing verdict. Standalone frequency and buckling smoke runs exercised the deck and extraction only. The modal and buckling comparisons also require the stored engine grant.

The fixed nonlinear route rejects history transfer between steps. Modal superposition retains real and imaginary components in the harmonic route. Analyses outside this solid connector have no verified Code_Aster comparison. The source lock includes MFront 5.1 and MGIS 3.1. The receipt contains the shared libraries but lacks a C++ compiler for building a user law in the offline runtime. The connector has no loading path for user-supplied shared objects.

### Resuming a comparison batch

Build the release CLI once and run `python3 tools/compare_aster.py <receipt-sha256> /tmp/isogaze-comparisons` from the checkout on a quiet machine. The script discovers each reference directory ending in `-aster` in the capability fixtures. It runs a single stored comparison at a time and waits 60 seconds after a host capacity refusal. The same command resumes after interruption. Each result file includes the receipt, case and executable fingerprint, command status, diagnostics and comparison output. An unsuccessful comparison is retried on the next invocation. A changed executable, case, mesh, reference or receipt invalidates an earlier success. The script records other failures and continues, then returns nonzero if any comparison failed. No script option changes admission or solver limits.

For a development executable add `--binary target/debug/isogaze`. Use a separate results directory per checkout and keep it outside the fixtures. A direct bounded container result checks the generated deck and the extraction script only. The stored route additionally checks the receipt, staging, resource admission, result interpretation and reference verdict.

### Direct deck checks on one quadratic brick

The following measurements come from isolated Linux amd64 containers with no network, a read-only engine mount, a private working directory, two CPUs, a 1500 MiB memory ceiling, a 100 second CPU allowance and a 135 second command timeout. The trial used the unit guided brick with 200 GPa Young modulus and 0.3 Poisson ratio. The loaded end received consistent nodal forces. Each trial used its own solver output and log. These direct checks do not confer a stored-comparison verdict.

| Deck | Observed result | Check |
| --- | --- | --- |
| Static | 5.0000e-9 m | Unit area at 1000 N gives F/E |
| Modes | 1115.800, 1115.800, 1124.893, 1393.693 Hz | Four eigenvectors and free mass extracted at 7850 kg/m³ |
| Buckling | 44897024.08 first positive multiplier | Geometric stiffness assembled from a compressive preload. The guided cube has no slender-column reference |
| Monotonic plastic | 0.026500 m extension, 0.025000 equivalent plastic strain | 300 MPa traction, 250 MPa initial yield and 2 GPa plastic slope |
| Finite extension | 0.0004996255 m | 100 MPa nominal traction and Green strain. GROT_GDEP refused the quadratic hexahedron. GREEN_LAGRANGE accepted it |
| Harmonic | 4.51712e-9 m in phase at 100 Hz on the loaded corner | Four retained modes, 2% damping, three response points. This checks complex extraction only |

For harmonic response the fixed script keeps the modal load out of the eigenproblem, contracts the element mass with each eigenvector, then sums complex modal displacements at the requested frequencies. It also solves the full static load for the existing missing-mode check. Supports are homogeneous. The nonlinear connector admits a single fixed-support force ramp, uniform time stations within the requested bounds, and either an isothermal isotropic hardening curve at small strain or a finite elastic step. It rejects follower pressure, a release step, and mixed large-strain plasticity. The plasticity check reads the first internal variable of VMIS_ISOT_TRAC. The response reader shares the existing force and moment checks.

### CalculiX half of the stored comparison cases

These six small version 3 inputs ran through the supervised capability checker. Each passed its own reference and checks. The Code_Aster smoke decks above use a separate single element. Leave the second value and verdict to the stored CLI.

| Case | CalculiX | Reference | Unit |
| --- | ---: | ---: | --- |
| axial-sweep-aster | 5.54315396e-05 | 5.60917e-05 | m |
| finite-extension-aster | 0.002 | 0.002 | m |
| short-mesh-column-aster | 1.94858544 | 1.943078 | 1 |
| axial-cube-aster | 5e-09 | 5e-09 | m |
| guided-yield-aster | 0.0265 | 0.0265 | m |
| guided-block-aster | 1261.89436 | 1261.88616 | Hz |
