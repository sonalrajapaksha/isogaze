# Solver, mesher and case setup connectors

[Master §3.4–3.5](../../Master-Spec.md) · [ADR 0001](../architecture/decisions/0001-rust-core-and-isolated-adapters.md) · [Jobs](../runtime/jobs.md) · [Phase 04 VTK adapter](../data/phase-04-vtk-adapter.md)

This spec covers SOL-01, SOL-02, MESH-01, CASE-01, GEO-01 and GEO-02. Isogaze drives external tools. It does not reimplement solvers, meshers or geometry kernels.

## Connector contract

A connector wraps one external tool family and provides:

1. **Discovery.** Locate the executable, report its version and refuse unpinned or untested versions with an `Unsupported` error.
2. **Input writing.** Turn a typed case or mesh request into the tool's input files inside a scoped working directory.
3. **Supervised run.** Start the tool under the Phase 04 supervisor (`resources::supervise_filesystem_process`) with readable case and runtime paths, private writable staging, and network denied. The run gets process-group containment, a memory and wall-time budget, cancellation with a grace period and escalation, and sampled footprint.
4. **Progress.** Parse logs into typed progress events (iteration, residuals, time step) without trusting log text as commands.
5. **Result reading.** Read outputs through the existing readers or a converter into the canonical model.
6. **Provenance.** Record tool version, inputs, settings, environment and exit status.

Connectors live in the `isogaze-pipeline` crate, one module per tool family. Each has conformance tests against pinned tool versions, and a fixture test that runs without the tool installed and checks that the tool is reported unavailable.

## P0 connectors

| Connector | Tool | Scope | Results |
| --- | --- | --- | --- |
| CFD solver | OpenFOAM (pinned release) | Incompressible steady and transient flow, heat transfer for the P0 templates | `foamToVTK` output or the existing OpenFOAM reader path |
| FEA solver | CalculiX | Linear static and modal analysis | `.frd` result reader or a converter to VTU |
| Mesher | gmsh | Tetrahedral and hybrid volume meshes from STEP or gmsh geometry; OpenFOAM and CalculiX mesh export | Mesh plus quality metrics |

## Case document

A case document is a versioned, typed file in the project. It names the problem class, physics, materials with units, boundary conditions on named regions, solver settings, requested outputs and verification thresholds. It is validated before any process starts: units are consistent, every region exists in the mesh, every required setting is present. Templates cover the P0 problem classes. The connector writes solver input from the document. Engineers do not edit generated solver files by hand. A manual override is recorded as such in provenance.

## Pipeline stages

The typed graph gains stage operations: `Geometry`, `Mesh`, `Case`, `Solve`, `Verify`. Each declares inputs, outputs and cost, so the planner reruns only stages whose inputs changed and reuses earlier mesh or solve results when they are still valid.

## Geometry (P1)

GEO-01 imports STEP through OpenCascade, heals and defeatures it, extracts fluid regions, and maps named regions forward across design changes so boundary conditions stay attached. GEO-02 runs build123d parametric models as supervised Python processes. Agents edit parameters, and the model source and parameter values go into provenance. Neither feature writes a geometry kernel.

## Support matrix

Publish a matrix per connector: tool versions, problem classes, element and cell types, boundary conditions, platforms and known limits. A combination outside the matrix fails with `Unsupported` before any process starts.
