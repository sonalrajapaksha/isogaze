# The set of 50 assemblies

This set measures how many typical assemblies the program solves without help.
The rules on this page were written on 2026-12-25, before the first solve of any assembly in the set.

## What is in the set

| Part | Count | Source |
| --- | ---: | --- |
| Public assemblies | 11 | Every visible assembly of `fixtures/geometry-corpus` with 2 to 12 solids and at most 150 faces, by the numbers in its manifest |
| Generated, visible | 22 | `tools/generate_phase14_assemblies.py --seed 1401 --count 22` |
| Generated, hidden | 17 | The same command with a secret seed and `--count 17`. Only the coordinator makes and runs it |

The generator takes eight families in turn: flange, bracket on a plate, clevis with a pin, press fit, bearing seat, clamp, stacked plates and snap fit.
The seed chooses every size, material, load and number of bolts.
It writes one STEP file and one `plan.json` for each assembly.
The plan names the held faces, the loads and the bolts, as an engineer would.
It does not name the contacts, because the program must find them.

## What the runner does

`tools/run_phase14_assemblies.py` uses only commands that a user has:

1. It reads the STEP file and lets the program propose the contacts.
2. It accepts every proposal. In a generated assembly it chooses contact with a friction coefficient of 0.15, because no part is glued. In a public assembly it keeps the model that the program proposes.
3. It takes the surfaces and contacts from the program, and adds the supports, loads and bolts of the plan.
4. It writes a project with the mesh request and the case, and calls `isogaze run` once. Each body gets its own mesh.

A public assembly has no plan. Every part is steel. The runner holds the lowest flat face of the largest body, and it puts 100 N, straight down, on the highest flat face that looks up. It leaves out faces that belong to a contact, because a support or a load there would act on a covered face.

The mesh size follows one rule for all assemblies. Each body gets a third of the cube root of its volume, between 1/60 and 1/8 of the size of the assembly. The two surfaces of a contact get the smaller size of their bodies. A curved contact surface gets the size that the program suggests for it, if that is smaller, but never less than 1/60 of the size of the assembly.

Each solve may use 300 s, 4 GB of memory, 1 GB of disk and 2 cores. `--memory-gb` gives it less on a busy computer, which only makes the test harder. `--in-parts` calls `isogaze mesh` and `isogaze solve` instead of `isogaze run`, which needs less than half of the memory. The program then cannot repair a stop with a better mesh, so this also makes the test harder. When the computer itself has too little free memory or disk, the runner goes on with the next assembly and comes back later, three times in all. After that, and when a solve needs more than a limit below 4 GB, the assembly stays not measured. The runner lists it, and it needs a run on a computer with more memory. An assembly also stays not measured when Docker, a solver image or an installed engine is unavailable, because that says nothing about the program. The same holds when its STEP file is missing, and the runner goes on with the others. The memory limit also holds for the mesher. `--only` runs some assemblies by name. `report.json` keeps the last result of each one, with its memory limit and whether it ran in parts, so the set can run in small batches with different limits.

## When an assembly counts as solved

All of these must hold:

- No person changed anything between the STEP file and the result. Repairs of the program itself are allowed, because they are part of the product.
- The solver finished every step with the full load.
- No check of the report has the verdict `fail`. A warning does not count against the assembly, and `report.json` lists it.

Every other end counts as not solved, also when the program refuses with a good reason. The report names the stage where it stopped: reading, contact search, mesh, case, solver or checks.

## The numbers to report

- The share of all assemblies that are solved. The target is 95%.
- The share for contact alone. It counts the assemblies that reached the solver with at least one contact that is not bonded. Below 80%, the plan starts an own contact engine early.

An assembly never leaves the set because it fails. A change of a rule needs a reason on this page.

## Results of the visible part so far

State on 2026-12-26, on a Mac with 8 GB that other work shared. Most runs had 0.4 GB of memory. 21 of the 33 visible assemblies are measured.

| Group | Solved | Measured | Not measured |
| --- | ---: | ---: | --- |
| Generated, without bolts and pins | 10 | 10 | None |
| Generated, with bolts or a pin | 0 | 3 | 9. The mesh or the solver needs more memory, or the run is still to come |
| Public | 0 | 8 | 3. The mesher needs more memory |
| All | 10 | 21 | 12 |

For contact alone, all 10 assemblies that reached the solver solved. Nine of them carry a warning that the contact pressure is not resolved. The forces between the parts can still be used, the pressure cannot.

The share of all assemblies is far below the target of 95%. No failure so far comes from the solver:

| Assembly | Why it is not solved |
| --- | --- |
| `assembly-06`, `assembly-14`, `assembly-22` clamps | The mesh is below the quality limits, so Isogaze refuses to solve it. The poor elements are on the steps of the spotfaces, which are 0.2 mm high |
| `vis-assembly-004` | The mesher stops, because its surface meshes cut each other |
| `vis-assembly-021` | The mesher cannot mesh the cone at the bottom of a drill hole |
| `vis-assembly-018`, `vis-assembly-020`, `vis-assembly-extra-005`, `vis-assembly-extra-008` | Parts are drawn into each other, by up to half of the volume of the smaller part. No two faces meet there. Isogaze refuses this and says what to change in the CAD |
| `vis-assembly-034` | Three of its six bodies are open surfaces. Isogaze refuses to leave them out silently |
| `vis-assembly-extra-009` | The rule for loads of this page finds no free flat face, because the legs cover a part of the only one |

The last six cannot solve without a decision by a person, so the public part cannot reach 95% as it is. They still count.

## Changes of the rules

- 2026-12-26, after the first press fit: the runner uses the element size that `draft-contacts` suggests for a curved contact surface. The program did not suggest one before. With 11 elements around the seat, the solver found contact on a fifth of the surface and a pressure ten times too high, and every check passed. The program now warns about such a pressure too.
- 2026-12-26, after the first clamp: the runner finds the bodies by their order, not by their name alone. The two halves of a clamp have the same shape, so the STEP file stores one product with one name for both. The program had read both bodies correctly.

## Resuming a measurement

After a refusal, an unavailable engine or an interruption, repeat the command with `--resume`. The runner reuses a result only if the binary, runner source, geometry and plan are the same. Reports without fingerprints need a new run.

`--resume` accepts a higher `--memory-gb` or another `--in-parts` setting than before:

| Earlier result | `--resume` skips it when |
| --- | --- |
| Solved | Its memory limit was at most 4 GB, or at most the limit of this run. Less memory and `--in-parts` only make the test harder |
| Not solved | Its memory limit was at least the limit of this run, and it did not run in parts unless this run does too. Otherwise an easier test could still solve it |

The runner never removes the result of an assembly that it does not run again. A result from another binary, other inputs or another part of the set, or whose STEP file is missing, stays in `report.json`, and the runner lists it as kept but not counted. When an assembly runs again, with or without `--resume`, its earlier result is marked `stale` and does not count. It stays in the file until a new result replaces it. The solve count uses the full requested corpus as its denominator, including unmeasured jobs and jobs outside an `--only` filter. The contact count covers only cases that reached the solver.

## Testing the runner

```sh
python3 -m unittest discover -s tools
```

`tools/test_run_phase14_assemblies.py` replaces the program with a stub, so it needs no Docker and no build. It covers resumed runs, mixed memory limits, unavailable engines, missing STEP files and interruptions. Run it after each change of the runner.
