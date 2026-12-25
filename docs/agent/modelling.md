# Modelling a part with an agent

An agent can design a part from a request in words. It builds a shape, looks at it, solves it, reads why it fails and changes the shape. At the end it makes one proposal. Only an engineer can approve it.

The rules for parts, load cases and judged quantities are in [parametric parts](../pipeline/parametric-parts.md).

## Set up a project

1. Install the geometry packages. See [the geometry service](../pipeline/geometry.md).
2. Make an empty project.

   ```sh
   isogaze part new bracket/project.json --name "Wall bracket"
   ```

3. Connect the agent. See [the agent interface](interface.md).

   ```sh
   isogaze agent serve --project bracket/project.json
   ```

The new project lets the agent use the part tools, propose requirements and read jobs. It gives the agent 4 GiB of memory, 2 GiB of disk and 10 minutes for each call. Change `agent_scope` in the project file to give it less.

## Tools

| Tool | Work |
| --- | --- |
| `product_propose` | Propose a requirement. The engineer confirms it later |
| `part_start` | Start a draft with the request in words. For an empty project, it also takes the load case. Answers with the requirements and a short modelling guide |
| `part_edit` | Change the part and build it. With `solve`, also mesh and solve it. Answers with a job, whose result is in `job_status` |
| `part_look` | A picture of the shape or of its stress, with up to six views |
| `part_read` | The source, all iterations with reason, mass and margin, and the budget that is left |
| `part_finish` | One proposal from an iteration that meets every requirement |

`part_edit` takes a `reason` and any of these changes: `part`, `source`, `parameters`, `values`, `features`, `remove`, `regions`, `sketch` and `undo`. A change with a wrong name, a missing feature or a value outside its range is refused and uses no iteration. They apply in the order undo or part, remove, source, parameters, values, features, regions, sketch.

Isogaze also follows each named region from the last shape that was built, or from the iteration that `undo` names. [How a region is found](../pipeline/regions.md#how-a-region-is-found) The result has a `region_state` for each region: `kept`, `split`, `new` or `assigned`. If the expression of a region gives other faces than the ones that Isogaze follows, or if these are lost, the iteration stops before the mesh and names each region with the reason. To accept the new faces, give the region again in `regions` of the next change. The result then lists it in `regions_assigned` with the old faces, the new faces and the reason of the change. The first iteration has no shape to compare with.

Loads and supports stay at the places of the load case. If a shape has no face there, the error also says what became of the old face, for example how far it moved.

The result of an iteration holds the size, the volume, the mass, the shortest edge, the regions and the features. For a part with a sketch the answer also says in how many directions its points can still move, and which constraints repeat others. For a solved shape it adds each requirement with value, limit and margin, the requirement with the smallest margin, and `worst`. `worst` says where the highest stress is, which features meet there, and what lowers it. This text comes from fixed rules on the shape and the stress. It is a hint and not a proof.

A negative margin means that the requirement is not met. `meets_requirements` is true only when all of these hold:

- The shape was solved. The mass of an unsolved shape is judged, but the shape is not ready.
- Every margin is at least 0, and every check of the result passed.
- The highest stress is not on or beside a sharp corner.
- A mesh study reports why it stopped in `mesh.check`. If it missed the requested accuracy, `not_ready` explains why. You can still compare that solved mesh with another iteration.

## How a proposal checks the mesh

`part_edit` with `solve: true` uses `accuracy: 0.05` if you omit it or send null. A smaller positive number requests tighter agreement. A larger number is refused. Each automatic study checks displacement and every judged result, including stress outside the support zone. Read `mesh.check.largest_requirement_change` to see the largest relative change.

`part_finish` checks the recorded evidence. There are two ways to qualify.

- The automatic study reached the requested accuracy on distinct meshes.
- Two solved iterations of the same part have different cell counts, pass the solver and design checks, and agree on every requirement. Keep the source, parameters, features, sketch and regions identical. The draft locks the load case. Each requirement must have the same identity, quantity, unit and limits. Divide the absolute difference by the magnitude of the value on the locally finer mesh. Two zeros agree. A nonzero value compared with a reference of zero fails. The selected iteration sets the tolerance, 5% by default.

Both routes require a measured coarse-to-fine size ratio of at least 1.3 at every judged peak and at the maximum displacement. Cell counts and requested spacing alone cannot establish this. Read `mesh.local.sites` for coordinates and sizes in mm. For tetrahedra the size is the regular edge length for the average corner volume of the cells touching the node. The size for the displacement is the mean size of all cells, weighted by their strain energy, because the whole part decides how far a point moves. Smaller cells only at the point that moves most do not count. A region mean or resultant uses cells touching that region. Compare each mesh at its own peak. The same mesh must be finer everywhere checked.

`mesh.check.comparison` reports `ratios`, fractional `change` and estimated `remaining_error`. Both the change and estimate must fit the target. With order one the fine estimate is Δ/(r−1), where Δ is the fractional change and r is the measured ratio. Multiply by r for a selected coarse mesh. A ratio of one or below gives no fine estimate. Missing local evidence from older solves requires a fresh solve.

The study makes its finer meshes by itself. It keeps your `mesh_size_mm` and makes the cells smaller near each judged peak and where the part stores the most strain energy. See [Refined places](../pipeline/sizes-and-refinement.md#refined-places). `mesh.refined_places` counts them. If the reason says that the memory leaves no room, start with a larger `mesh_size_mm` or fewer `edges_per_turn`. The memory for a solve depends on what else runs on the computer. A finer mesh that violates a requirement still blocks a coarser passing one. Agreement measures sensitivity to the mesh. It cannot discover a missing load.

## Engineer decision

Only an engineer at an interactive terminal can lift or restore the project check. The terminal shows the project, action, name and reason, then asks the engineer to type a confirmation code.

```sh
isogaze part mesh-check project.json waive --engineer "A. Engineer" --reason "Separate bench test of the actual assembly"
isogaze part mesh-check project.json require --engineer "A. Engineer" --reason "Return to normal review"
```

Keep `project.json.mesh-review.json` beside the project. A missing decision requires a check. An unreadable decision blocks the change. When the decision changes, the next edit or finish stops the draft. Start another draft. `part_read` reports the decision and the default accuracy. Agent tools cannot change the decision.

With a waiver, a solve can use one mesh. The proposal names the waiver, engineer, date and reason on its first line. The load case, quality limits, safety factors, requirements and approval still apply.

The same functions work from the command line with JSON files: `isogaze part start`, `edit`, `read`, `look` and `finish`.

## What an agent cannot do

- Change a requirement, a limit or a safety factor. The draft stops when one of them changes in the project.
- Change a load, a support, a material or the place where they act after the start.
- Use another load case than the one of the project. A project with a shape gives its own. If the engineer wrote a case before there is a shape, `part_start` must give the same case and say where the loads and supports act. The proposal then leaves the case alone.
- Change the budget, or an earlier iteration.
- Change the design. `part_finish` only writes a proposal.
- Finish with a shape that does not meet every requirement, or that was not solved.
- Finish with a shape that failed on a finer mesh in another iteration. The same is true when a finer solve of this shape was asked for and did not finish. An iteration that reached its `accuracy` clears an unfinished one, but not a failed one.
- Reach files, the network or other programs from the source of a part. The [geometry service](../pipeline/geometry.md#build-a-part-from-source) refuses it, and its container has no way out.

An agent can propose a requirement that is easier than the request. It stays "proposed" until an engineer confirms it, and it counts as a requirement of the draft. Read the requirements before you approve a proposal.

## Stop a draft

Press **Stop** in the studio, or make a file named `stop` in the folder of the draft. A running solve ends within a second. The draft then takes no more changes.
