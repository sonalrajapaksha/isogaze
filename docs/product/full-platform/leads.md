# How Isogaze gets ahead

[Plan](README.md) · [Capability matrix](capability-matrix.md) · [Evidence](evidence.md)

Matching a tool feature by feature only makes a cheaper copy. Isogaze has to be so much better at the whole job that going back feels wrong. This page names ten leads. Each has a baseline, a target and a condition that proves it false.

All targets are proposals. No lead has been measured yet. "Reference tool" means Ansys, Abaqus or ParaView, used by an engineer who knows it well, on the same task and comparable hardware.

## The ten leads

| # | Lead | Target | It has failed if |
| --- | --- | --- | --- |
| 1 | **Time.** Hands-on time from a question to an answer that can be defended | 10 times less than with the reference tool | Experienced engineers are not at least 3 times faster on the shared tasks |
| 2 | **Honest accuracy.** Each reported number has an error range | Every number, by default, and the true value lies in the 95% range in at least 90% of held-out cases | The ranges are missing, or are so wide that engineers ignore them |
| 3 | **A second opinion.** Important results are checked by an independent route | 100% of results that support a requirement | Two routes share a mistake in the model and nobody is told |
| 4 | **Design search.** Verified designs explored in the time of one manual analysis | 100, with the finalists solved in full | The best design is not better than what an expert finds in the same day |
| 5 | **Speed.** Solve time at equal error on the same computer | 10 times faster than the open engine, and at least equal to the best commercial GPU solver | The gain disappears when the error is held equal |
| 6 | **One living model.** A change updates everything that depends on it | No outdated result, drawing or claim is ever shown as current | One silent case in the seeded test |
| 7 | **Nothing to repair.** Models that mesh and solve without manual repair | 95% of the shared set of real CAD files and assemblies | Below the reference tool on the same set |
| 8 | **Answers, not pictures.** Questions about a result asked in plain words | 95% correct on the exam, with a link to the evidence, and no invented values | Any answer without a source in the data |
| 9 | **Repeatable for years.** An approved result can be reproduced on another computer | 100% within the declared tolerance, after five years | An engine or a file can no longer be read or run |
| 10 | **It learns from tests.** Measured data improves the next prediction | Prediction error falls with each test campaign, shown on parts it has not seen | The fit improves only on the data used for fitting |

## Why this can work

Current suites grew by buying and joining products. Each has its own model, its own files and its own screen. The engineer carries the knowledge between them: what was assumed, which mesh is good enough, which result is out of date. Most of the time goes into this, not into solving.

Isogaze starts from the opposite end. The model of the whole product is the centre, and solvers are parts that can be exchanged. That gives four mechanisms that are hard to add to an existing suite.

### 1. The engineer describes the problem, not the simulation

Today, an engineer translates "this holds a 50 kg cabinet" into elements, contact pairs, increments and stabilisation. In Isogaze the engineer confirms the physical statement. The software plans the simulation, says what it assumed and shows why.

```mermaid
flowchart LR
  R[Requirement] --> Q[Question with a limit]
  Q --> M[Models that can answer it]
  M --> C[Cheapest check first]
  C --> S[Full solve where it matters]
  S --> E[Error range and second route]
  E --> A[Answer with margin and evidence]
  A --> R
```

The plan starts with the cheapest model that can settle the question. A hand formula may show a margin of 20, and then a full solve adds nothing. If the margin is close to the limit, Isogaze spends computer time there, and only there. Reference tools refine what they are told to refine. Isogaze refines until the *decision* is safe.

### 2. Every number knows how wrong it can be

A result is reported as `212 MPa ± 9 MPa, limit 276 MPa, safety factor 1.30 ± 0.06`. The range combines four parts:

| Part | Source | Method |
| --- | --- | --- |
| Mesh and time step | The solve itself | Families of meshes, and error estimates aimed at the reported quantity |
| Solver | Iteration and tolerance | Balance checks that already exist |
| Input | Material scatter, tolerances, load range | Sampling through a fast model |
| Model | The physics that was left out | Difference to the second route and to tests |

The fourth part cannot always be given a number. Then the report says so in words. A missing part is shown as missing, never as zero.

### 3. Independent answers are normal

The case model does not belong to one engine. The same bracket runs in CalculiX and Code_Aster, and against a hand formula where one fits. Agreement raises confidence. Disagreement starts an investigation: Isogaze changes one difference at a time, such as the element, the contact method or the constraint, until it finds the cause.

Two engines can still make the same mistake if the load itself is wrong. The [assumption list](evidence.md#assumptions) covers that part, and it needs a person.

### 4. The agent works all night, and fixed checks stay in charge

The agent plans, builds, runs and compares. It does not decide whether a result passes. It cannot change a limit after it sees the result, and it cannot approve its own work. This allows a long unattended run: by the morning there are verified candidates, a list of what failed and why, and the few questions that need a person.

## Speed

A lead of ten needs more than faster code. Five effects multiply, and each is measured on its own:

1. **Solve less.** Use symmetry, sub-models and the cheapest sufficient model.
2. **Refine only what matters.** Meshes adapt to the reported quantity.
3. **Start closer.** A new design starts from the solution of its neighbour. A learned model may propose the start. The solver still has to converge to the same limit, so a bad guess costs time and never accuracy.
4. **Use the graphics card.** Isogaze engines avoid storing the large matrix, which is the usual limit on a card.
5. **Never repeat.** Stages with unchanged inputs are reused. This already works for one pipeline.

Ansys sells a GPU solver for Fluent and [reports large gains over processors](https://www.ansys.com/blog/unleashing-the-full-power-of-gpus-for-ansys-fluent-part-2). For flow on graphics cards, the honest target of Isogaze is therefore to be equal, and to win on the other four effects. For contact, plasticity and vibration of solids, the lead on the card is still to be tested. The first experiment in Phase 18 decides.

## Ahead in each field

| Against | Match first | Then go beyond |
| --- | --- | --- |
| **Abaqus** | Contact, material models, stable nonlinear solves | When a solve diverges, Isogaze finds the cause, shows it on the model, and tests the repair. Material curves arrive with source, scatter and fitted range |
| **Ansys** | Breadth, coupled physics, connection to CAD | One model in place of many products. Any engine. No separate licence for each physics or core |
| **ParaView** | Filters, formats, huge data | Ask in words. Compare designs directly. Every view keeps its units, error range and source. Findings appear without asking: the highest stress, the recirculation zone, the odd element |
| **CAD systems** | Parametric parts, assemblies, drawings | Geometry knows its loads and limits. A dimension shows which requirement it serves and how much margin it has left |
| **Vendor agents** | Set-up and running from a prompt | Runs on the customer's own computers with any model, and shows checks that the agent cannot influence |

## Rules for claims

- A lead may be stated in public only with a link to its measurement, the date, the versions and the hardware.
- The people who judge time and quality must not be on the team.
- The tasks are fixed before the first run. Results against Isogaze are published too.
- A comparison holds the *error* equal, not the mesh.
- If a lead fails its condition, the plan changes. The wording does not.
