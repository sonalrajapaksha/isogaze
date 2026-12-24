# Architecture for the full platform

[Plan](README.md) · [Physics build-out](physics.md) · [System architecture](../../architecture/system.md) · [Connector contract](../../pipeline/connectors.md) · [Agent interface](../../agent/interface.md)

The current architecture has the right shape: a typed graph, supervised processes, records of origin, and one command layer for the desktop, the command line, Python and agents. This page says what has to be added.

## Layers

```mermaid
flowchart TD
  U[Engineer] --> W[Desktop, CLI, Python]
  G[Agent] --> T[Typed tools and scopes]
  W --> C[Command service]
  T --> C
  C --> PM[Product model: requirements, geometry, materials, cases, evidence]
  PM --> PL[Planner: which model answers this question]
  PL --> CM[Case model, free of any engine]
  CM --> A[Route A: open engines]
  CM --> B[Route B: customer's commercial solver]
  CM --> O[Route C: Isogaze engines]
  A --> R[One result model]
  B --> R
  O --> R
  R --> V[Checks, error ranges, second opinion]
  V --> PM
```

## 1. Product model

The project file becomes a graph of typed objects. Each object has an identity, a version and links to what it was made from.

| Object | Holds | Becomes out of date when |
| --- | --- | --- |
| Requirement | Quantity, limit, load case, safety factor, source, owner | Its source changes |
| Assumption | Statement, reason, effect if wrong, who confirmed it | The part of the model that it describes changes |
| Part and assembly | Model source, parameters, named faces, mates, tolerances | Parameters or a used part change |
| Material | Laws, fitted data, source, scatter, valid range | The data sheet or the fit changes |
| Case | Physics, steps, loads, constraints, contacts, requested outputs | Any input above changes |
| Mesh, solution | Result of a stage, engine and version | Its case or geometry changes |
| Claim | "This requirement is met", with margin and evidence | Any part of its evidence changes |
| Drawing, manufacturing file, parts list | Views, dimensions, operations | The part changes |
| Test | Set-up, sensors, raw data, uncertainty | Never. Measurements are not changed, only replaced by a new record |

The digests and stage reuse from Phase 07 already do this for geometry, mesh, case, solve and verify. The same method extends to the other objects. A change marks everything after it as out of date, and nothing out of date can support a claim.

Projects of schema 1 and 2 stay readable. The new graph is a new schema with a one-way, tested migration and a saved copy.

## 2. Case model free of any engine

The version 2 case document describes two templates. The general model describes physics in the words of an engineer. Version 2 cases convert to it without loss.

| Part | Content |
| --- | --- |
| Bodies | Parts or regions with material, element intent such as solid, shell or beam, and initial state |
| Interactions | Contact, bonding, bolts, joints, gaps, heat transfer between faces, interfaces between fluid and solid |
| Steps | Ordered: static, frequency, harmonic, transient, buckling, thermal, flow. Each starts from the state of an earlier step |
| Loads and constraints | On named regions, with units, time curves, coordinate system and load case |
| Outputs | The quantities that the requirements need, each with a wanted accuracy |
| Intent | What the analysis must decide. The planner and the checks use it |
| Engine settings | Optional overrides for one engine. They are recorded and shown, and they lower portability |

Rules:

- Units are part of each value. Conversion happens once, at the edge.
- An engine declares which parts of the model it supports. A case outside that set is refused before anything starts, with the reason and the routes that could run it.
- Nothing is dropped silently. If a connector approximates something, such as a rigid bolt head, the approximation becomes an assumption in the product model.
- Size limits follow the machine. Phase 12 raised the mesh request from 16 KiB to 1 MiB and from 64 to 4,096 regions.

### Bringing existing work in

Engineers have years of Abaqus and Ansys models. Import turns an input file into a case, with a report that lists each keyword as translated, approximated or not supported. The original file is kept. A model with an unsupported keyword can be viewed and bridged, but not solved elsewhere until a person has decided about it.

The order is: Abaqus input files, Ansys archive files (`.cdb`), Nastran bulk data, Fluent meshes and cases. The aim is the most used keywords first, measured on a collection of real files from the pilot engineers.

## 3. Engine layer

The connector contract stays: discovery, input, supervised run, progress, results and origin. Four things are added.

**Capability declaration.** Each engine version lists the capabilities it supports with their evidence level. The interface, the planner and the agent read the same registry. An unproven capability is visible and marked. An agent cannot use it for a claim.

**Real resources.** A solve can use all cores, more memory and several days, inside a budget that the engineer sets. Checkpoints allow stopping and continuing. The estimate of memory and time is shown before the start and compared afterwards.

**Native engines on each system.** Docker is a good start and a poor end: it costs memory, it is hard to install on company computers, and it hides graphics cards on a Mac. Supported engines get signed native builds for macOS, Linux and Windows, made from pinned sources by our own build. Docker stays as a fallback.

**Engine store.** Isogaze keeps the exact source, build recipe, licence and test results of each engine version. A project names the engine by digest. Years later the same engine can be built and run again. This is the answer to losing an upstream project.

### Bridges to commercial solvers

A bridge writes the native input file, starts the solver that the customer has installed with their own licence, watches it, and reads the result. Isogaze never contains vendor code. Three points need care:

- Reading `.odb` and `.rst` files needs vendor libraries or an export step on the licensed computer. Isogaze uses these under the licence of the customer.
- Before release, a lawyer checks the terms of each vendor for automated use, agents and publishing comparisons.
- A bridge is a full route with the same checks. A result from a famous solver is not trusted more.

### Isogaze engines

An own engine starts only under [ADR 0009](../../architecture/decisions/0009-full-engineering-platform.md): another route already gives the reference answer, and a measured need exists. The order of candidates:

| Engine | Why | Method | First proof |
| --- | --- | --- | --- |
| **Implicit solids on the graphics card** | Contact and plasticity are the most common hard problem, and the open engines are slow at it | Higher-order elements without a stored matrix, Newton iterations, multigrid, contact through an augmented method. Study [Ratel and libCEED](https://www.theoj.org/joss-papers/joss.08388/10.21105.joss.08388.pdf) before writing anything | The structure cases of Phase 14 at equal error |
| **Fast design models** | A design search needs answers in seconds | Reduced models from earlier solves, with an error estimate that can refuse to answer | Held-out designs of Phase 19 |
| **Flow on the graphics card** | Only if SU2 and OpenFOAM on cards stay too slow | Lattice or finite volume, decided by a prototype | The flow cases of Phase 15 at equal error |
| **Explicit dynamics on the graphics card** | The method suits a card well, and the open choice is one young fork | Explicit elements with general contact | The impact cases of Phase 17 |

The code stays portable. The renderer already uses `wgpu` on all systems, but it has weak support for 64-bit numbers on Apple cards. A solver needs those or a careful mix of precisions. A prototype decides between `wgpu` with refinement in the processor, and separate CUDA and Metal back ends. It is the first task, because the wrong choice is expensive.

## 4. Coupling

Separate engines are coupled in three steps of rising difficulty:

1. **One way.** The result of one solve is mapped onto the mesh of the next. Mapping must conserve force, heat or mass, and the difference is reported. This covers most daily work, such as thermal stress and wind load.
2. **Two way.** [preCICE](https://precice.org/docs/adapters/overview/) exchanges data between running engines. It has maintained adapters for OpenFOAM, CalculiX and Code_Aster.
3. **In one engine.** Where the coupling is so strong that separate solves fail, one engine solves everything, or the case is refused.

Isogaze chooses the weakest coupling that is good enough, and checks it: the exchanged energy at the interface must balance.

## 5. Meshing

One question decides the design: *which mesh gives this quantity to this accuracy?* The engineer names the accuracy, not the element size.

- A geometry service prepares the part: finds thin walls, small features, gaps and contacts, and proposes a removal list that can be reviewed.
- Several meshers sit behind one contract: Gmsh and Netgen for solids, a structured mesher for simple shapes, `snappyHexMesh` for flow.
- Size comes from curvature, thickness, contacts and known boundary layer height, then from the error of the last solve.
- For broken geometry, a wrapping method builds a closed surface with a declared deviation.
- Named regions survive a change of shape. A region that cannot be found again stops the run and is never guessed.

## 6. Results at any size

The viewer keeps one result model for all engines. It grows in three directions:

- **Out of memory.** Chunks on disk with several levels of detail. The picture uses the level that the screen can show, and numbers always use exact data.
- **Out of the machine.** Workers next to the data run filters and send only pictures, extracts and numbers. The partition plan of [ADR 0008](../../architecture/decisions/0008-partitioned-execution.md) is the start.
- **While solving.** The engine passes chunks to the viewer, so a bad run can be stopped early.

## 7. Agent

The agent becomes an engineer's assistant for the whole job. The control stays with fixed code and people.

| Role | Does | Cannot do |
| --- | --- | --- |
| Planner | Breaks a goal into questions, chooses models, estimates cost | Start work outside the granted budget |
| Builder | Creates geometry, cases and meshes through typed tools | Run a shell or write raw engine input |
| Critic | Looks for wrong loads, missing effects, unfair simplification. Runs with a fresh context and does not see the reasoning of the builder | Approve anything |
| Checker | Is not a model. It is the fixed verification code | Be persuaded |
| Reporter | Explains results with links to evidence | State a number that is not in the data |

Isogaze ships no model. The interface works with any model, including one that runs on the customer's own computers. The [agent exam](evidence.md#agent-exam) shows which models are good enough for which work.

**Knowledge.** The agent needs engineering know-how that is written down, reviewed and versioned: how to choose an element, when small displacement is allowed, what to do when contact does not converge. These are short documents with a test each. They are not hidden in a prompt.

**Repair.** For each common failure there is a recipe with a cause, a test and an allowed change. "Reduce the first step" is allowed. "Raise the limit until it passes" is not possible.

## 8. Everything can be undone and repeated

- Each action of a person or an agent is one command with an undo or a clear statement that it has none.
- Each long job can be stopped, continued and moved to another computer.
- Each claim can be reproduced with one command from the project and the engine store.

## Code organisation

| Crate | State | Responsibility |
| --- | --- | --- |
| `isogaze-model` | New | Product graph, versions, what is out of date |
| `isogaze-case` | New, from `isogaze-pipeline` | General case model, units, import and conversion |
| `isogaze-engines` | New, from `isogaze-pipeline` | Registry, connectors, bridges, engine store |
| `isogaze-geometry` | New | Geometry service in a separate process |
| `isogaze-mesh` | New, from `isogaze-pipeline` | Meshing contract and size fields |
| `isogaze-materials` | New | Material laws, sources and fits |
| `isogaze-solve` | New, Phase 18 | Isogaze engines |
| `isogaze-verify` | Grows | Checks, error ranges, second opinion, claims |
| `isogaze-pipeline`, `-agent`, `-cli`, `-desktop`, `-core`, `-render` | Stay | As today |

A new crate is made when its first user exists, not before.
