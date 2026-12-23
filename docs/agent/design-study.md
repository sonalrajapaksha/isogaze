# Design study

[Design proposals](proposals.md) · [Connectors](../pipeline/connectors.md) · [Benchmarks](../quality/benchmarks.md) · [Phase 08 status](../product/phase-08-status.md)

Each P0 template has a study with a starting design and three planned changes. `studies/agent.py` is the external agent. It talks to `isogaze agent serve` over MCP and never decides a proposal. You decide each one in your own terminal.

The agent follows a written plan, `plan.json`. It is not a language model. Its rationales quote the value measured in the previous step. Any MCP client with the same three tools can take its place.

## Run a study

You need macOS or Linux, Docker with the [pinned images](../pipeline/connectors.md), Python 3 and Rust. Run these commands from the repository root. Replace `pipe` with `cantilever` for the other study.

1. Build Isogaze and put it on the path of both terminals.

   ```sh
   cargo build --release --locked -p isogaze
   export PATH="$PWD/target/release:$PATH"
   ```

2. Create a working copy outside the repository.

   ```sh
   mkdir -p ~/isogaze-studies
   python3 studies/prepare.py pipe ~/isogaze-studies/pipe
   ```

3. Start the agent. It runs the starting design, reads the report and submits the first proposal.

   ```sh
   python3 studies/agent.py pipe ~/isogaze-studies/pipe/project.json
   ```

4. In a second terminal, read the proposal and decide. The agent prints the ID.

   ```sh
   isogaze proposal show ~/isogaze-studies/pipe/project.json p-0001
   isogaze proposal approve ~/isogaze-studies/pipe/project.json p-0001 --engineer "Your name" --reason "Your reason"
   ```

   The command shows each change and asks for a code. To decline, use `reject`, which needs `--reason`.

5. Repeat step 4 for each proposal. The agent runs each approved design, and stops if the report does not pass.

If you reject a proposal, the agent stops with exit code 3. Start it again to continue from the last finished step. It then submits the same change again, so edit `plan.json` first if you want another one. You can also stop the agent at any time and start it again.

Results are in `results/`. `step-N.json` is the full result and `step-N.run.json` lists the stages that ran. `project.json.agent.jsonl` is the journal.

The agent starts `isogaze run` itself, because no MCP tool runs a stored pipeline. Its MCP scope holds `proposal_submit`, `proposal_status` and `verify_report`, with no writable root. The script has the rights of your account, so the limits in [What approval protects against](proposals.md#what-approval-protects-against) apply. `placeholder.vtu` is there because a saved project needs a source dataset. The study does not use it.

## Steps and expected time

Times are single debug-build runs on an Apple M2 with 8 GB while other work shared the machine. They exclude your review.

| Pipe | Change | Pressure drop | Against theory | Time |
| --- | --- | ---: | ---: | ---: |
| Start | 5 mm radius, 100 mm long, 0.002 m/s | 0.0640 Pa | −0.030% | 32 s |
| 1 | Mean velocity 0.02 m/s | 0.639 Pa | −0.115% | 25 s |
| 2 | Radius 6 mm at the same flow | 0.309 Pa | −0.130% | 20 s |
| 3 | Length 80 mm | 0.247 Pa, limit 0.25 Pa | −0.162% | 14 s |

| Cantilever | Change | Tip deflection | Against theory | Time |
| --- | --- | ---: | ---: | ---: |
| Start | 1 m long, 40 × 40 mm, 100 N | 0.742 mm | −0.227% | 2 s |
| 1 | Height 50 mm | 0.380 mm | −0.157% | 2 s |
| 2 | Width 30 mm | 0.508 mm | −0.084% | 4 s |
| 3 | Length 0.9 m | 0.370 mm, limit 0.4 mm | −0.068% | 4 s |

The measured values come from automated test decisions, not from an engineer. Every report passes with the limits and solver settings of the templates.

An earlier pipe test failed its report for two reasons. It stopped after 20 iterations, with residuals between 2.5e-4 and 1.6e-3 against a limit of 1e-5. Its tetrahedra of 1.6 mm were also too coarse and gave −5.0% against a limit of 4%, which matches the −5.09% [recorded for that mesh size](../science/held-out-accuracy.md#reference-pipe-new-settings). The study uses the swept mesh with 56 edges around the pipe and the 400 iterations of the template. Each run may take 600 s of wall time for the mesher and for the solver.

## Reproduce the approved run on a second machine

1. On the first machine, pack the approved design, its result and its mesh.

   ```sh
   cd ~/isogaze-studies/pipe
   tar -czf ../pipe-approved.tar.gz project.json placeholder.vtu design results/step-3.json project.json.stages/mesh/export
   git -C <repository> rev-parse HEAD
   ```

2. On the second machine, check out the same commit, build Isogaze as above and pull the pinned images. Unpack the archive and move the approved files aside, so that the run cannot reuse them.

   ```sh
   mkdir -p ~/isogaze-studies/pipe-second
   cd ~/isogaze-studies/pipe-second
   tar -xzf ../pipe-approved.tar.gz
   mkdir approved
   mv results/step-3.json approved/result.json
   mv project.json.stages/mesh/export approved/mesh
   rm -r project.json.stages
   ```

3. Run the whole pipeline and compare it with the approved result.

   ```sh
   isogaze run project.json --out second.json
   python3 <repository>/tools/compare_results.py approved/result.json second.json
   ```

4. If the comparison says that the meshes differ, solve the approved mesh and compare again. The mesh is `approved/mesh/constant/polyMesh` for the pipe and `approved/mesh/mesh.inp` for the cantilever.

   ```sh
   isogaze solve design/case.json --mesh approved/mesh/constant/polyMesh --wall-time 600 --out second-solve.json
   python3 <repository>/tools/compare_results.py approved/result.json second-solve.json
   ```

| Exit code | Meaning |
| ---: | --- |
| 0 | Reproduced at the array level |
| 3 | The meshes differ and the quantities agree. B14 stays open |
| 1 | Not reproduced |

Keep the output of every comparison, including one that fails. The file digests always differ, because a result records its own run times. The comparison prints them to identify the files.

### What can differ on amd64 Linux

| Part | Arm Mac | amd64 Linux | Expected effect |
| --- | --- | --- | --- |
| gmsh | arm64 image | amd64 image | A different mesh. [Recorded before](../product/phase-07-status.md#gmsh-on-amd64), also for swept pipes. Step 3 then gives exit code 3 at best |
| OpenFOAM | arm64 image | amd64 image | Other instructions round differently. On the same mesh the arrays should agree within the tolerance, but this has not been measured |
| CalculiX | amd64 image, emulated | The same amd64 image, native | The same program. On the same mesh only the emulation of arithmetic can differ |

On amd64, step 4 is therefore the array comparison that B14 needs. It reproduces the case, solve and verify stages, and step 3 shows that the mesh stage gives an equivalent design result. Record both. A second Arm Mac should pass at step 3.

## Tolerance for B14

This section was committed before any study result was measured or compared.

Two results are compared in one of two ways. The mesh decides which.

| Level | Applies when | Must agree |
| --- | --- | --- |
| Arrays | Point count, cell count and connectivity are equal | Coordinates within 1e-9 of the largest coordinate. Each field within 2e-5 of its largest magnitude |
| Quantities | The meshes differ | Pressure drop, tip displacement and root reaction within 0.5% |

Both levels also need the same case document, solver, solver version and image digest, the same field names, associations and component counts, the same checks, quantities and units in the report, and the same verdict for each check.

Only the array level meets B14. Agreement at the quantity level is recorded as that and leaves B14 open.

- **2e-5 for fields.** CalculiX prints six significant digits, so one unit in the last digit is up to 1e-5 of a value. The limit is two units. It is 750 times tighter than the strictest reference tolerance of the two studies, 1.5%.
- **0.5% for quantities.** The recorded error of these meshes against theory or the three-dimensional solution is below 0.2% for each study shape. Two meshes can miss in opposite directions, which gives 0.4%. [Held-out accuracy](../science/held-out-accuracy.md)
- **Root stress is shown but not compared.** The stress at a fixed end depends on the local mesh.
