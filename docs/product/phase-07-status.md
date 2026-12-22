# Phase 07 status

[Phase 07 plan](../../plans/07-meshing-and-cases.md) · [Connectors](../pipeline/connectors.md) · [gmsh ADR](../architecture/decisions/0006-gmsh-version-and-distribution.md) · [Phase 06 status](phase-06-status.md)

## 07A

07A adds the gmsh connector, a mesh model with named regions, mesh quality metrics, OpenFOAM and CalculiX exports, and `isogaze mesh`. The [connector spec](../pipeline/connectors.md#mesh-request) defines the request and the accepted geometry. The evidence comes from macOS arm64 with Docker Desktop.

### Reference meshes

| Measure | Pipe for OpenFOAM | Cantilever for CalculiX |
| --- | ---: | ---: |
| Maximum element size | 0.0012 m | 0.02 m |
| Points | 5,095 | 2,293 |
| Elements | 22,329 four-node tetrahedra | 1,002 C3D10 |
| Boundary faces | inlet 149, outlet 149, wall 5,308 | root 14, tip 14, sides 824 |

`checkMesh` in the OpenFOAM 2412 image reports "Mesh OK" for the pipe, with three patches and one cell zone. Its minimum volume of 9.037 × 10⁻¹¹ m³, non-orthogonality of 67.84°, skewness of 0.8115 and aspect ratio of 7.769 match the connector within 10⁻⁴ relative.

CalculiX 2.23 solves the cantilever export without warnings. The tip moves 0.74222 mm under 100 N, against 0.74405 mm from beam theory, a 0.25% difference. The root reaction is 100.0 N. A 1 MPa pressure on the exported tip surface gives an axial reaction of 1,600 N.

### Cantilever element quality

Distortion is equiangle skew against 60°, as in the [verification spec](../science/verification.md).

| Metric | Minimum | 5% | Median | 95% | 99% | Maximum |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Distortion | 0.048 | 0.158 | 0.406 | 0.557 | 0.558 | 0.558 |
| Scaled Jacobian | 0.236 | 0.375 | 0.526 | 0.796 | 0.821 | 0.970 |
| Aspect ratio | 1.077 | 1.380 | 1.715 | 2.234 | 2.239 | 2.242 |

148 of 1,002 elements are above 0.5 and none is above 0.75, so the mesh passes `fea.mesh-quality` with the [tetrahedral limit](../science/verification.md#mesh-quality). The scaled Jacobian and aspect ratio are inside their limits of 0.2 and 20.

A sweep of 48 gmsh combinations used four sizes from 0.02 m to 0.01 m, two surface algorithms, two volume algorithms, and no extra optimizer, Netgen or relocation. The maximum distortion ranged from 0.558 to 0.777, so some of those settings would fail 0.75.

### Capacity

The container limit is 256 MiB.

| Pipe tetrahedra | Container peak | Mesher time |
| ---: | ---: | ---: |
| 22,329 | 46 MiB | Not recorded |
| 72,115 | 69 MiB | Not recorded |
| 168,955 | 120 MiB | 4.8 s |
| 294,005 | 186 MiB | 9.2 s |

A maximum size of 0.0003 m exceeds the limit and returns a container memory budget error. Two runs of the pipe request gave the same mesh digest.

### Refusals and supervision

Tests cover commands hidden in `.geo` files, geometry outside the request directory, ambiguous and empty selections, surfaces and volumes without a region, unsupported versions, and exports for the wrong solver. Cancellation stopped the mesher 0.93 s after the request and left no staging files. A run without a container runtime reports gmsh as unavailable.

### Limits and open points

- Hybrid meshes, boundary layers and local size control are not supported.
- [07C](#07c) adds `mesh_generate` and the graph stages.

## 07B

07B adds the version 2 case document, one template per P0 problem class, solver input generation for exported meshes, and `isogaze case write`. The [connector spec](../pipeline/connectors.md#version-2) defines the document and the mesh files it accepts. Both case versions share one path for input generation, result reading and verification.

### Reference runs

The runs used the pinned OpenFOAM 2412 and CalculiX 2.23 images on macOS arm64 with Docker Desktop, with the shipped templates and the `leastSquares` gradient scheme. The tests generate the tetrahedral meshes, because the gmsh connector was not available. [Integration](#integration) has the current pipe results.

| Case | Mesh | Measured | Analytic | Relative error | Tolerance |
| --- | --- | ---: | ---: | ---: | ---: |
| Full 3D pipe, pressure drop | 23,328 tetrahedra | 0.0190507 Pa | 0.0192000 Pa | 0.78% | 8% |
| Same pipe along z, renamed regions | 6,912 tetrahedra | 0.0194211 Pa | 0.0192000 Pa | 1.15% | 8% |
| Cantilever, tip displacement | 960 C3D10 | 0.741262 mm | 0.744048 mm | 0.37% | 3% |
| Same beam along z, renamed regions, load along +y | 960 C3D10 | 0.741262 mm | 0.744048 mm | 0.37% | 3% |

| Check | 23,328-cell pipe, overall pass | Cantilever, overall pass |
| --- | --- | --- |
| Convergence | Pass. Initial residuals Ux 3.9 × 10⁻⁹, Uy 1.8 × 10⁻⁸, Uz 3.1 × 10⁻⁸ and p 1.5 × 10⁻⁹. No equation is exempt | Pass. Equilibrium residual 1.3 × 10⁻⁶ N, computed by Isogaze, against 0.001 N |
| Mesh quality | Pass. Non-orthogonality 34.7°, skewness 0.469, aspect ratio 2.56 | Pass. Scaled Jacobian 0.468, aspect ratio 1.89, distortion 0.467 |
| Conservation | Pass. 1.5628 × 10⁻⁴ kg/s in and out, zero net at the logged precision | Pass. Net force 0.0024 N for a 100 N load |
| Physical bounds | Pass. Peak speed 0.003964 m/s against 0.0044 m/s | Pass. Displacement to length ratio 0.00074 against 0.01 |
| Boundary consistency | Pass. Three patches | Pass. 25 loaded and 25 fixed nodes, no free rigid motion |
| Reference comparison | Pass | Pass |

The version 1 reference results are unchanged at 0.323424 Pa and −0.740593 mm.

### Equilibrium residual

[`fea.convergence@2`](../science/verification.md#convergence) computes the residual that version 1 expected from the solver. The limit is 0.001 N at the 100 N reference load. [Version 3](../science/verification.md#limits-that-follow-the-load) scales it with the load. All values are in newtons.

| Run | Residual norm | Rounding bound | Largest component | Free degrees of freedom | Convergence | Net force | Force balance |
| --- | ---: | ---: | ---: | ---: | --- | ---: | --- |
| Version 1 beam, direct | 8.0 × 10⁻⁹ | 1.1 × 10⁻⁵ | 2.4 × 10⁻⁹ | 1,080 | Pass | 0.0010 | Pass |
| Version 2 beam, direct | 1.3 × 10⁻⁶ | 2.0 × 10⁻⁶ | 3.3 × 10⁻⁷ | 6,000 | Pass | 0.0024 | Pass |
| Version 1 beam, iterative | 0.224 | 1.1 × 10⁻⁵ | 0.030 | 1,080 | Fail | 0.091 | Fail |
| Version 2 beam, iterative | 0.315 | 2.0 × 10⁻⁶ | 0.022 | 6,000 | Fail | 0.124 | Fail |
| Synthetic, 0.05 N moved between two free nodes | 0.0707 | | | | Fail | unchanged | Pass |

Both direct residuals are below their rounding bound, so they show only that the true residual is at or below that level. The iterative runs use a path compiled only for tests. The case document still rejects that solver.

### Refusals

`case_document` covers document validation and region matching. `generated_input` covers mesh parsing, injected directives, the gmsh node order, a body without supports, mismatched references and the consistent load. On that test's flat tip face each corner node carries less than 10⁻⁹ N, and the total is 100 N within 10⁻⁸ N. `phase07_case_cli` runs the command for both templates and for a version 1 case.

### Limits and open points

- The iterative CalculiX solver fails `fea.force-balance` and `fea.convergence`, so the document accepts only `direct`.
- [07C](#07c) connects version 2 cases to `isogaze solve`, MCP `solve_run` and the graph stages, and adds `case_write`.

## Integration

07A and 07B are merged on `phase07/integration`. The live tests in `external_mesh` run STEP, gmsh mesh, version 2 case, solve and verification report in one pass. The pipe uses the template with a length of 0.1 m and 200 iterations. The cantilever uses the template as shipped.

### Reference results

| Case | Mesh | Measured | Analytic | Relative error | Tolerance | Report |
| --- | --- | ---: | ---: | ---: | ---: | --- |
| STEP pipe, swept, 56 edges per turn | gmsh, 13,892 prisms | 0.063981 Pa | 0.064000 Pa | −0.03% | 4% | Pass |
| STEP pipe, tetrahedra at 0.8 mm | gmsh, 67,430 tetrahedra | 0.063013 Pa | 0.064000 Pa | −1.54% | 4% | Pass |
| STEP cantilever, tip displacement | gmsh, C3D10 | 0.742380 mm | 0.744048 mm | −0.22% | 1.5% | Pass |
| Generated pipe | 23,328 tetrahedra | 0.018825 Pa | 0.019200 Pa | −1.95% | 4% | Pass |
| Generated pipe along z, renamed regions | 6,912 tetrahedra | 0.018493 Pa | 0.019200 Pa | −3.68% | 4% | Pass |
| Generated cantilever, both orientations | 960 C3D10 | 0.741262 mm | 0.744048 mm | −0.37% | 1.5% | Pass |

Tetrahedral flow meshes are solved on their median dual. [Accuracy](../science/held-out-accuracy.md) gives the method, the refinement tables, the held-out cases, the supported range and the reason for each tolerance.

The version 1 reference pressure drop is unchanged at 0.323424 Pa and the tip displacement at −0.740593 mm.

### Limits met

| Limit | What it stops |
| --- | --- |
| 256 MiB container memory | Dual meshes above about 40,000 cells. 198,197 tetrahedra used 211 MiB. A graded mesh with 53,977 dual cells was killed |
| 64 MiB staging | Reached near 200,000 tetrahedra until the connector stopped storing the mesh twice. The limit did not change |
| 64 MiB result file | About 80,000 tetrahedra, until the file [stored each solved cell once](../pipeline/connectors.md#result-file). The limit did not change |
| 120 s default wall time | Default tetrahedral meshes above Re 400 need 600 iterations and 250 to 330 s on a busy Mac. Set a longer wall time for them |

### Gradient scheme

These measurements led to the choice of `pointCellsLeastSquares`. They were made on the tetrahedra themselves, before the median dual, so the errors in the table no longer describe the connector.

External meshes use `pointCellsLeastSquares`. The version 1 wedge keeps `Gauss linear`. The wall shear column compares the viscous force from the near-wall cell velocities with the exact force. In developed flow the pressure force must balance it, so the last column should be 1.

| Mesh | Cells | Scheme | Pressure drop error | Wall shear error | Pressure force / wall shear |
| --- | ---: | --- | ---: | ---: | ---: |
| gmsh | 9,959 | `leastSquares` | +17.3% | +15.1% | 1.00 |
| gmsh | 22,329 | `leastSquares` | +20.0% | +15.4% | 1.03 |
| gmsh | 72,115 | `leastSquares` | +18.7% | Not computed | Not computed |
| gmsh | 9,959 | `pointCellsLeastSquares` | +0.4% | +3.4% | 0.96 |
| gmsh | 22,329 | `pointCellsLeastSquares` | −1.0% | +2.2% | 0.96 |
| gmsh | 72,115 | `pointCellsLeastSquares` | −1.8% | +1.4% | 0.97 |
| Generated | 6,912 | `leastSquares` | +1.2% | +16.6% | 0.86 |
| Generated | 23,328 | `leastSquares` | −0.8% | +15.6% | 0.85 |
| Generated | 55,296 | `leastSquares` | −1.7% | +15.0% | 0.85 |
| Generated | 6,912 | `pointCellsLeastSquares` | −6.1% | +1.4% | 0.92 |
| Generated | 23,328 | `pointCellsLeastSquares` | −6.9% | +1.3% | 0.92 |
| Generated | 55,296 | `pointCellsLeastSquares` | −6.9% | +1.4% | 0.92 |

The runs used 150 to 400 iterations. The two 55,296-cell runs stopped at 200 with `Uz` residuals of 4.5 × 10⁻⁴ and 1.5 × 10⁻⁴, above the 10⁻⁵ limit, so their values are approximate.

The table shows why `leastSquares` looked accurate on the generated mesh. It overestimates the wall shear by about 15% on both kinds of mesh. On gmsh meshes the pressure drop balances that shear, so it is too high as well. On the generated meshes the pressure drop falls about 15% short of the shear, and the two errors cancel. The 0.78% agreement was a coincidence.

The pressure gradient term is responsible. On the 9,959-cell mesh, changing only `grad(p)` to `pointCellsLeastSquares` moved the error from +17.3% to −3.6%. Keeping only `grad(p)` on `leastSquares` gave +22.6%. Moving the interior points of the 6,912-cell generated mesh by up to 0.25 mm changed the `leastSquares` error only from +1.2% to +1.5%, so irregular points alone do not cause the difference between the meshes. Why the pressure force and the shear differ on the generated meshes is not established.

Two limits follow. The new scheme does not converge to the analytic pressure drop. Its error drifts from +0.4% to −1.8% on gmsh meshes and is near −6.9% on the two finer generated ones, close to the 8% tolerance. A pass shows agreement within that tolerance, not convergence with refinement.

The 07A report said the new scheme costs about eight times as much per iteration. That run shared the processor with other work. With only one heavy job running, 200 iterations on 9,959 cells took 12.2 s, against 4.9 s with `leastSquares`, about 2.5 times as long. Each figure is one run.

### gmsh on amd64

The amd64 variant of the pinned image ran under emulation on arm64. All 18 gmsh tests passed, including `checkMesh` on the swept and tetrahedral pipes, the CalculiX solve and cancellation. The run used a temporary local change that selects the platform, because the connector always uses the host architecture. OpenFOAM itself ran on arm64. No amd64 host and no amd64 OpenFOAM run is recorded here.

The two architectures give different meshes for the same request, and both meet the limits.

| Measure | arm64 | amd64 |
| --- | ---: | ---: |
| Swept pipe prisms | 13,892 | 13,846 |
| Pipe tetrahedra at 0.8 mm | 67,430 | 67,526 |
| Cantilever minimum scaled Jacobian, limit 0.2 | Pass | 0.274 |
| Cantilever maximum distortion, limit 0.75 | Pass | 0.568 |

The first amd64 cantilever had a sliver with a scaled Jacobian of 0.013. The mesher now uses MeshAdapt surfaces and two Netgen passes, which removes it.

### Open points

- The [live CI job](../delivery/ci.md#live-external-tools) passed on a native amd64 host for pull request 9. The held-out cases have not run there.

## 07C

07C adds `isogaze run`, stage reuse, `isogaze accept-mesh`, version 2 cases in `isogaze solve` and MCP `solve_run`, the MCP tools `mesh_generate` and `case_write`, and a wall time setting. [Connectors](../pipeline/connectors.md#run-a-project) · [Graph](../runtime/graph.md#pipeline-stage-reuse) · [Agent tools](../agent/interface.md#mesh-and-case-jobs)

### Exit statement

| Exit statement of Phase 07 | Result | Evidence |
| --- | --- | --- |
| STEP → mesh → case → solve → verify run locally | Met | `isogaze run` completes all five stages from a STEP file, with a passing report for both templates |
| From one project | Met | One manifest with a `pipeline` entry per problem. The report is stored in that manifest |
| For both P0 problem classes | Met | Laminar pipe with OpenFOAM and cantilever with CalculiX, on macOS arm64 |
| With B15 recorded | Recorded. **One of 24 runs misses the overhead target** | [B15](#b15) |
| Stage reuse shown on a parameter change | Met | [Stage reuse](#stage-reuse) |

### Stage reuse

`phase07_pipeline` puts a wrapper before `docker` and records each container that is created. The table is from the cantilever test. The pipe test covers a first run, an unchanged run, and an inlet velocity change, which runs Case, Solve and Verify with one OpenFOAM container.

| Step | Stages that ran | Containers created |
| --- | --- | --- |
| First run | All | gmsh, CalculiX |
| Unchanged | None | None |
| Young's modulus | Case, Solve, Verify | CalculiX |
| Load | Case, Solve, Verify | CalculiX |
| Verification tolerance | Verify | None |
| Mesh size | Mesh, Case, Solve, Verify | gmsh, CalculiX |
| Wall time limit | None | None |
| Stored solution edited | Solve, Verify | CalculiX |
| Stored report deleted | Verify | None |
| Solver fails, twice | Case, then Solve fails. The second attempt runs Solve again | CalculiX each time |
| Geometry file | All | gmsh, CalculiX |
| Stage store deleted | All | gmsh, CalculiX |

### Mesh quality refusal

A cantilever mesh with a maximum size of 1 m has a scaled Jacobian of 0.101 against the limit of 0.2. `isogaze run` stops before Solve with exit code 7 and creates no solver container. After an override at a terminal, the solve runs, `fea.mesh-quality` and the report still read `fail`, and the report shows the engineer, reason, time, failed value and mesh digest.

Tests also cover a run of `accept-mesh` without a terminal, a wrong confirmation, a second poor mesh, override fields in the project, mesh request and case, a state directory inside a writable root, and MCP. `solve_run` refuses the mesh even when a valid override exists.

### Agent tools

The MCP results of `mesh_generate`, `case_write` and `solve_run` match the CLI for both templates. The exported meshes and the generated input are identical byte for byte. B17 has 32 more refusals for the two new tools. All are journaled, and every project file is unchanged afterwards. In one run, cancelling a mesh job took 0.12 s and left no container or output.

### B15

The overhead may be at most 2 s, or 10% of the solver time if that is larger. In the final measurement, 23 of the 24 runs that started a container met it. **The target is missed by one run**, the first of the series, at 2.17 s.

#### Final measurement

Release build of `f7c2436` with the merged default meshes, on the machine described below. Nothing else of this project was running, and the load average was 2.9 to 5.2. Six trials, no run left out, every report passed.

| Template and run | Mesher, median | Solver, median | Overhead, median | Largest overhead | Within target |
| --- | ---: | ---: | ---: | ---: | ---: |
| Pipe, full | 5.96 s | 14.71 s | 1.73 s | 2.17 s | 5 of 6 |
| Pipe, parameter change | 0.00 s | 14.18 s | 1.37 s | 1.46 s | 6 of 6 |
| Pipe, unchanged | 0.00 s | 0.00 s | 0.61 s | 0.65 s | 6 of 6 |
| Cantilever, full | 0.33 s | 0.38 s | 0.70 s | 0.74 s | 6 of 6 |
| Cantilever, parameter change | 0.00 s | 0.38 s | 0.45 s | 0.46 s | 6 of 6 |
| Cantilever, unchanged | 0.00 s | 0.00 s | 0.05 s | 0.06 s | 6 of 6 |

The pipe is the 13,892-prism sweep with 200 iterations. The other five full pipe runs took 1.71 to 1.84 s. The cause of the slower first run was not isolated.

#### First measurement

These runs came before the overhead work and the final meshes. Only 13 of the 24 runs that started a container met the target.

| Template and run | Mesher, median | Solver, median | Overhead, median | Overhead, range | Within target |
| --- | ---: | ---: | ---: | ---: | ---: |
| Pipe, full | 1.14 s | 10.46 s | 2.25 s | 1.82 to 3.66 s | 2 of 6 |
| Pipe, parameter change | 0.00 s | 13.31 s | 2.41 s | 1.15 to 4.70 s | 2 of 6 |
| Pipe, unchanged | 0.00 s | 0.00 s | 0.27 s | 0.14 to 0.66 s | 6 of 6 |
| Cantilever, full | 0.42 s | 0.46 s | 1.72 s | 1.19 to 3.34 s | 4 of 6 |
| Cantilever, parameter change | 0.00 s | 0.44 s | 0.81 s | 0.72 to 2.03 s | 5 of 6 |
| Cantilever, unchanged | 0.00 s | 0.00 s | 0.07 s | 0.06 to 0.12 s | 6 of 6 |

The table combines two sets of three trials, with no run left out. A full run starts from STEP with an empty store. The parameter change is the inlet velocity or Young's modulus, and runs only Case, Solve and Verify. The pipe uses a length of 0.1 m and 200 iterations. Every report passed.

Overhead is the wall time of the `isogaze run` process minus the mesher and solver times measured by the connectors. It includes starting and removing containers.

- **Machine.** Apple M2, 8 GB, macOS 26.2, Docker 29.8.0 with 4 processors and 3 GB, release build. The shared lock was held, but other programs kept the load average between 8 and 17. The pipe solver itself varied from 9.2 to 24.2 s. The effect of this load on the overhead was not isolated.
- **Container cost.** Creating, starting and removing a container that only runs `true` took a median of about 0.55 s for gmsh, 0.55 s for CalculiX and 0.33 s for OpenFOAM. That is about 0.9 to 1.1 s of each full run.

#### Where the overhead goes

A temporary build recorded the wall time, CPU time and hashed bytes of each step, and the start and end of each step inside the containers. The values are medians of full runs before any change: four for the default pipe, five for the cantilever and two for each other size. Load averages were 7 to 27, and other sizes ran 10 solver iterations.

| Step, in ms | Cantilever | Pipe 9,959 cells | Pipe 22,329 | Pipe 42,483 | Pipe 80,285 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Inspect two images | 121 | 95 | 127 | 107 | 91 |
| Create two containers | 130 | 105 | 146 | 99 | 81 |
| Start and stop them | 411 | 282 | 464 | 298 | 230 |
| Remove them | 108 | 86 | 116 | 137 | 102 |
| Load the solver environment and check its version | 157 | 149 | 149 | 99 | 66 |
| Copy the solver input in the container | 32 | 18 | 27 | 26 | 31 |
| Read patch types from the result | None | 78 | 113 | 183 | 430 |
| Convert the result to VTU | None | 122 | 187 | 315 | 691 |
| Hash the stored stages | 9 | 22 | 60 | 92 | 149 |
| Read the gmsh mesh | 4 | 21 | 41 | 76 | 114 |
| Prepare the case, including its mesh digest | 5 | 14 | 30 | 57 | 84 |
| Read the result | 6 | 8 | 21 | 34 | 75 |
| Save stage records and the project | 53 | 59 | 66 | 55 | 60 |
| Whole overhead | 1,226 | 1,189 | 2,156 | 1,810 | 2,495 |

The first four rows do not depend on the mesh. The host reads, hashes and writes most data at 80,285 cells, where the stored stages hold 27 MB.

#### Waste removed

- The run script started `foamDictionary` six times, and each start parsed a whole field file to read one patch type. It now passes only the `boundaryField` block. In one container with 80,285 cells this took about 37 ms instead of 250 ms, with identical output.
- `foamToVTK` wrote boundary files that nothing reads. It now skips them. `internal.vtu` is byte for byte the same.
- A full run saved the stage record 11 times, and 4 of those saves repeated the record already on disk. It now saves 7 times. Each save is still synced and atomic.

The checks and evidence in the reports were identical before and after for all five meshes.

#### Before and after

The two release builds ran in turn on the same machine, so both met the same load. All runs are full runs.

| Mesh | Runs of each | Load average | Before, median | After, median | Before within target | After within target |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Cantilever | 5 | 5 | 1.39 s | 1.18 s | 5 | 4 |
| Pipe, 9,959 cells | 4 | 5 to 6 | 2.31 s | 2.18 s | 1 | 2 |
| Pipe, 22,329 cells | 5 | 4 to 5 | 1.74 s | 1.54 s | 4 | 5 |
| Pipe, 42,483 cells | 4 | 5 to 6 | 1.67 s | 1.62 s | 4 | 4 |
| Pipe, 80,285 cells | 5 | 5 to 9 | 3.10 s | 3.41 s | 0 | 0 |

The spread between runs is larger than the time saved. One pipe size ranged from 1.1 to 3.7 s. At 80,285 cells the total did not improve in this sample, although reading the patch types fell from 430 to 57 ms in the recorded steps. These runs therefore show less work, and do not show that the target is met.

The pipe runs used 10 or 20 iterations, so the 2 s limit applied to them. With 200 iterations, one run at 80,285 cells had 3.0 s of overhead against a limit of 10.3 s, at a load average of 32.

`measure_b15.py` also ran during load averages from 5 to 37. Before the change, 5 of 6 pipe runs and 4 of 6 cantilever runs that started a container met the target. After it, 4 of 6 pipe runs did. The cantilever run after the change did not get the lock and has no result.

#### What sets the floor

Inspecting, creating, starting and removing a container that only runs `true` took 0.46 s for gmsh, 0.38 s for OpenFOAM and 0.40 s for CalculiX, at a load average of 32 to 36. A full run needs two containers, so Docker alone sets a floor of about 0.85 s. The OpenFOAM environment adds about 0.07 s, and the conversion to ASCII VTU adds about 0.4 s at 80,285 cells.

The largest remaining host cost that grows with the mesh is hashing, at about 180 MB/s and 45 MB for a full run at 80,285 cells. A digest that uses the processor instructions would need a new dependency. Rewriting the existing code gained only 15%, so it is unchanged.

Run the measurement again with `cargo build --release -p isogaze --locked` and `python3 tools/measure_b15.py target/release/isogaze`. It exits with 1 when a run misses the target.

### B09 after the merge

Run alone on `f7c2436`, with 20 trials each for the isolated worker and the solver. All targets were met.

| Job | Acknowledgement p95 | Stop p95 | Longest stop |
| --- | ---: | ---: | ---: |
| Native | 0.23 ms | Not reported | 8.3 ms |
| Isolated worker | 0.68 ms | 2.02 s | 2.02 s |
| Solver container | 1.60 ms | 71 ms | 75 ms |

### Review fixes

An independent review of Phase 07 found ten defects. Nine are fixed here. The accuracy work fixed the tenth: the declared radius and length of a flow reference are now checked against the mesh facets, not within 10%.

| Defect | Change |
| --- | --- |
| A small mesh file could expand into terabytes | One [entry budget](../pipeline/connectors.md#exported-mesh-input) per mesh, checked before allocation |
| A zero result passed for a very small load | [Limits follow the load](../science/verification.md#limits-that-follow-the-load) |
| An unfinished run left the old pass as the current report | The run [marks the project first](../projects/persistence.md#stage-store) |
| Docker and VTK tests could skip unnoticed | [`ISOGAZE_REQUIRE_TEST_TOOLS`](../quality/validation.md#tests-that-need-docker-or-vtk) |
| Repeated elements were accepted | [Refused](../pipeline/connectors.md#exported-mesh-input) |
| A failed verdict exited with 0 | `isogaze run` and `isogaze solve` [exit with 7](../pipeline/connectors.md#run-a-project) |
| A removed residual field was ignored | Refused by name |
| An interrupted first run blocked the store | The next run [recovers it](../projects/persistence.md#stage-store) |
| Changed stage code reused old output | Each stage has a [revision](../runtime/graph.md#pipeline-stage-reuse) |

The review of the pull request found two more cases that could pass by mistake. Neither changes a stored result, because every run checks the case and the mesh first, so no stage revision changed.

| Defect | Change |
| --- | --- |
| A body that touched a supported one at a single node or edge counted as supported | [Only a shared face joins elements](../pipeline/connectors.md#supported-bodies), and a loose body is refused |
| The developed-flow formula judged a flow behind a uniform inlet, so the verdict depended on the mesh | [Refused](../science/verification.md#analytic-reference-comparison) in version 2 cases |

### Accuracy checks

The accuracy work is merged at `caf17c7`. Swept prism meshes now work through `isogaze run`, `mesh_generate`, `case_write` and `solve_run`. The stage revisions are 3 for `Mesh`, 5 for `Case`, 4 for `Solve` and 9 for `Verify`, so stored stages from earlier builds run again.

- A flow result without a reference [warns](../science/verification.md#accuracy-range) unless accuracy has been measured for the same kind of flow and mesh.
- That covers only round sections. A beam without a reference also [warns](../science/verification.md#accuracy-range-of-a-beam) unless it is like the beams that were measured.
- The beam reference applies only [where simple beam theory is valid](../science/verification.md#where-the-beam-reference-is-valid) for the declared tolerance, and warns elsewhere.
- A review of the median dual found cases where it gave a wrong result or refused a valid mesh. Two ducts that share one wall node no longer exchange flow, and folded or misoriented tetrahedra are refused again. [Limits of the median dual](../pipeline/connectors.md#limits-of-the-median-dual) · [Test meshes](../../fixtures/phase07/dual/README.md)

### Carried forward

- The workbench report panel goes to 08B.
- Windows filesystem confinement and process-tree supervision need their own work package before Phase 09. [Work packages](../../plans/work-packages.md)

### Limits and open points

- B15 misses its target in one of 24 runs, by 0.17 s. Large unswept meshes were not part of the final measurement.
- An agent with a shell under the engineer's account can record an override. [Trust limits](../security/threat-model.md#mesh-quality-overrides)
- The stage store keeps one result per stage and holds no history.
- `isogaze run` has no MCP tool and shows no live progress.
- Unswept flow at Re 1500 is 2.5% off at the finest mesh that fits the limits.
- The bend is one case with a discretisation uncertainty of about 4%. Junctions and changes of section have no evidence.
