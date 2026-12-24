# Solve resources

The default solve grant is 1 CPU core, 256 MiB of solver memory, 64 MiB of staging space, and 120 seconds of wall time. The Docker client has a separate 256 MiB admission allowance. A grant is a maximum. OpenFOAM's existing duct connector runs the solver in serial, so granting extra cores does not make that solver parallel.

Use `isogaze solve case.json --cores 2 --memory-bytes 536870912 --disk-bytes 134217728 --wall-time 3601` to override the grant. `isogaze solve --project` also accepts the grant from the project, with per-flag overrides. `isogaze run project.isogaze.json` uses the project settings. Add the following keys inside the existing `pipeline` object or edit them under **Set up → Project & Run → Solve Resources** in the desktop.

```json
{
  "wall_time_s": 3601,
  "solve_resources": {
    "cores": 2,
    "memory_bytes": 536870912,
    "disk_bytes": 134217728
  }
}
```

Admission accounts for live host resources, the connector, and temporary space. A project run also reserves space for its stage store. Docker's CPU and RAM allocation can be smaller than the computer's, and Docker must have room for the grant as well. Gmsh retains its existing CPU, memory, and staging defaults. Existing project files continue to load without the new fields.

Agent solves take their CPU, memory, disk, and time ceilings from `agent_scope.budget`. `cores` defaults to 1 in an existing scope, and the Docker client allowance is included in the scope's memory ceiling. The agent takes the smaller of the scope and the host and divides it among the allowed concurrent processes. For memory, the host is the free memory and the memory of Docker, whichever is smaller. The Docker client allowance comes off each memory share. A scope above the host is reduced to it and not refused. If a share is too small for the default grant of one solve, the solve gets the default grant, or what the budget has if that is less. Another solve is then refused until the first one ends. The agent can request a shorter wall time. The agent solve tool has no inputs for CPU, memory, or disk grants.

A standalone solve can take `--estimate-from prior-result.json`. A successful, comparable result supplies observed solver peak memory and combined solver and connector wall time as an estimate. Matching checks include the case, mesh, pinned Docker image or stored engine digest, platform, operating system, cores, memory, and staging grant. It is a prior observation and can differ on another machine or under different load. Missing or unmatched history produces an explicit no-basis message before launch. The result summary gives actual solver and connector wall time, solver peak memory if the engine environment reports it, and the highest sampled staging size. Polling can miss storage spikes between observations. The current result readers retain their independent file size and index bounds.

## Stopping and continuing

For the OpenFOAM simpleFoam route, add `--checkpoint <new-directory>` to enable bounded intermediate time folders. When the run times out or receives Ctrl+C, Isogaze tries to preserve the latest complete intermediate time. An early stop may leave no completed checkpoint. Continue with `isogaze solve <case.json> --resume <checkpoint-directory>` using the same case and mesh. You can add `--checkpoint <another-new-directory>` to preserve further progress if the continuation is interrupted. The result identifies the preceding run, its last complete iteration and the continuation run, and records the checkpoint manifest digest. The resumed solver reads the saved fields at the preceding iteration and advances them through the configured end of the case.

The check `flow.output-settled` needs pressure samples from the last quarter of the iterations. A checkpoint from that quarter therefore also holds the samples up to its iteration under `postProcessing`, and Isogaze joins them to the samples of the continued run. A checkpoint from that quarter without them is refused, which includes checkpoints from before this rule. Natural convection uses another OpenFOAM solver, and `--checkpoint` and `--resume` are refused for it.

The comparison tolerance for the Docker duct continuation test is `1e-7 + 1e-4 × abs(uninterrupted value)` for the reported pressure drop and each saved field component. The existing one-step CalculiX static case has no intermediate completed analysis step for an engine restart. [OpenFOAM time write controls](https://www.openfoam.com/documentation/user-guide/6-solving/6.1-time-and-data-inputoutput-control) · [CalculiX restart keyword](https://web.mit.edu/calculix_v2.7/CalculiX/ccx_2.7/doc/ccx/node235.html)

CalculiX continuation uses the engine's restart file when the connector writes a deck with more than one analysis step. Isogaze asks CalculiX for overlay checkpoints and accepts the stored step number only when that step precedes the end of the deck. Resuming uses the same generated model, the saved restart state and the remaining steps. This route preserves the engine state at a step boundary. CalculiX writes only the remaining steps to the results of a continued run. The checkpoint therefore also holds `beam.frd` and `beam.sta` of the finished steps, and Isogaze joins them to the new files before it reads the result. Each step of the case then has its values and checks, as in a run without a stop. A checkpoint without the results of each finished step is refused, which includes checkpoints from before this rule. Only a deck whose steps are all static can be continued. A harmonic case is refused before it starts, because its later steps need the modes file of the first one. A single-step run has no supported intermediate restart point.

A test stops a strip with three load steps and large displacement in the second step, continues it, stops it again in the third step and continues it once more. Displacement, stress, the number of increments and each check agree with a run without a stop, within the same tolerance.

[Phase 12 measurements](../data/phase-12-evidence/README.md)
