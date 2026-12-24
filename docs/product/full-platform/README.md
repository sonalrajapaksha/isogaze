# Full engineering platform plan

[Capability matrix](capability-matrix.md) · [Forecast](forecast.md) · [How Isogaze gets ahead](leads.md) · [Architecture](architecture.md) · [Physics build-out](physics.md) · [Evidence](evidence.md) · [ADR 0009](../../architecture/decisions/0009-full-engineering-platform.md) · [Phase plan](../../../plans/README.md)

Status: accepted by the owner on 24 December 2026. The targets are proposals until they are measured. The owner asked for a platform that covers what Ansys, Abaqus and ParaView do on all fronts and goes far beyond them. This plan says how. It describes work to be done. The [capability matrix](capability-matrix.md) says what exists today.

## The goal

One application in which an engineer, or an agent working for the engineer, takes a product from a requirement to a design that is analysed, checked, drawn and ready to make. It has to do three things:

1. **Match.** For every kind of analysis that engineers buy Ansys, Abaqus or ParaView for, Isogaze gives an answer that agrees with the reference tool, within a tolerance written down before the comparison.
2. **Exceed.** On ten measures that decide how well engineering goes, Isogaze is ahead by a margin that a user notices without a stopwatch. The [ten leads](leads.md) have numbers, a baseline and a way to fail.
3. **Prove both.** No one has to believe a claim. Each one links to a case that anyone can run again.

## Where Isogaze stands

| Area | Today | Distance to the goal |
| --- | --- | --- |
| Viewing results | Slices, clips, contours, streamlines, probes, charts, pictures and movies agree with VTK in 1,044 comparisons. Tested to 5 million cells on one Mac | Moderate. ParaView states more than 200 filters and runs on clusters |
| Structures | Linear static stress in one solid part with small displacements | Large |
| Fluids | Steady laminar flow with one inlet and one outlet | Large |
| Heat, vibration, contact, fatigue, impact, motion, electromagnetics | Results from other tools can be shown in some formats. Nothing can be solved | Complete |
| Geometry | STEP import and meshing of one part | Large. There is no modelling |
| Drawings, manufacture, parts lists | None | Complete |
| Trust | Every solve has a verification report, a provenance record and an approval history | A real lead already, on a narrow range |
| Agent | Typed tools, scopes, proposals and approvals | A real lead already, on a narrow range |

The solver sandbox shows how narrow the current range is. A solve gets one processor core, 256 MiB of memory by default and at most one hour. A mesh request can name 4,096 regions, and a STEP file can have 16 MiB. A small assembly already needs more.

## The strategy

### Three routes to every capability

Writing everything from scratch would repeat decades of work before the first useful result. Wrapping free solvers alone would copy their limits and could never be far ahead. So each capability takes the best of three routes, behind one contract.

| Route | What it is | When |
| --- | --- | --- |
| **A. Drive an open engine** | OpenFOAM, CalculiX, Code_Aster and others run as supervised processes | First, for breadth. These engines already contain most of the physics |
| **B. Bridge to the customer's own licence** | The same model runs in Abaqus or Ansys that the customer already pays for | For work the open engines cannot do yet, and to compare answers |
| **C. Own engine** | Isogaze's own solvers for graphics cards | Only where speed or robustness decides the outcome, and only after route A gives a reference answer |

An engineer describes the physical problem once. The route is a setting, and the results of two routes can be compared directly. This is what makes the rest possible: a second opinion, no lock-in, and replacing an engine without changing a project.

### One model of the whole product

Requirements, geometry, materials, loads, meshes, results, drawings and test data are linked in one graph. When a hole moves, Isogaze knows which results, drawings and claims are out of date. Existing suites pass files between products. Isogaze already has the graph for one pipeline. The plan extends it to the whole product.

### Evidence before breadth

A capability counts when it has proof, not when it runs. Each one has a [level from 0 to 5](evidence.md#capability-levels). A menu full of unproven solvers would be worse than what engineers have now, because an agent would use them with confidence.

## Order of work

```mermaid
flowchart LR
  P12[12 Engine and evidence foundation] --> P13[13 Geometry and meshing]
  P13 --> P14[14 Structures]
  P13 --> P15[15 Fluids and heat]
  P12 --> P16[16 Results beyond ParaView]
  P14 --> P17[17 Coupled physics, motion, impact, electromagnetics]
  P15 --> P17
  P14 --> P18[18 Own engines and scale]
  P15 --> P18
  P14 --> P19[19 Design search and uncertainty]
  P15 --> P19
  P13 --> P20[20 Drawings, manufacture, release]
  P14 --> P20
  P17 --> P21[21 Assurance and ecosystem]
  P18 --> P21
  P19 --> P21
  P20 --> P21
```

| Phase | What an engineer can do afterwards |
| --- | --- |
| [12](../../../plans/12-engine-foundation.md) | Run any supported engine at real size, and see for every capability how well it is proven |
| [13](../../../plans/13-geometry-and-meshing.md) | Model parts and assemblies, or import them, and get a good mesh without repair work |
| [14](../../../plans/14-structures.md) | Do the daily work of an Abaqus or Ansys Mechanical user: contact, plasticity, vibration, buckling, fatigue |
| [15](../../../plans/15-fluids-and-heat.md) | Do the daily work of a Fluent user: turbulence, heat transfer, compressible and multiphase flow |
| [16](../../../plans/16-results-beyond-paraview.md) | Do everything in Isogaze that they opened ParaView for, and ask questions about the result in words |
| [17](../../../plans/17-coupled-physics.md) | Couple flow, heat, structure, motion, impact and electromagnetics |
| [18](../../../plans/18-own-engines-and-scale.md) | Solve in minutes on a graphics card what took a night, and send large models to a cluster |
| [19](../../../plans/19-design-search.md) | Give a goal and receive the best designs with their margins and uncertainty |
| [20](../../../plans/20-design-to-manufacture.md) | Release drawings, parts lists, manufacturing files and a report that all agree with the model |
| [21](../../../plans/21-assurance-and-ecosystem.md) | Use Isogaze in regulated work, extend it and rely on it for years |

Phases 14, 15 and 16 can run in parallel. Phases 09, 10 and 11 keep their place: the pilot and the installers of Phase 09 start now, because breadth without users would be guesswork. Phase 13 widens the geometry work of Phase 10. The connector conformance work of Phase 11 moves to Phase 12.

### One product goes through first

At the end of each phase, the same three products go through the whole chain that exists at that point. They show gaps between the parts that no single test shows.

| Product | Why this one |
| --- | --- |
| Machined wall bracket, 50 kg, four M6 bolts | Contact, bolts, fatigue, drawing, machining |
| Electronics enclosure with a fan | Assembly, turbulent flow, heat transfer, sheet metal, 3D printing |
| Small centrifugal pump | Rotating flow, vibration, bearings, coupled loads, tolerance chain |

## What makes this hard

| Risk | Why it is real | Answer |
| --- | --- | --- |
| **The size of the goal** | Ansys and Abaqus have grown over decades. Code can be written quickly with agents, but trust cannot | Count proven capabilities, not features. Stop a phase that does not reach its level |
| **An engine disappears** | Siemens ended OpenRadioss on 1 October 2026 and its repository was removed. [A community fork](https://opencourant.org/news/announcing-opencourant/) continues it | Keep a verified copy of the source and build of every engine. Two routes for each core capability. The [engine loss drill](evidence.md#gates) tests this |
| **Open engines are weak in places** | Contact convergence, automatic boundary layer meshes and robust recovery are where commercial tools earn their price | Measure it early in Phases 14 and 15. Use the bridge until route C or an upstream fix closes the gap |
| **An agent is confidently wrong** | A plausible answer to the wrong question looks right | Fixed checks decide, a second route compares, assumptions are visible, and an engineer signs |
| **Incumbents move too** | Synopsys announced [long-horizon engineering agents](https://news.synopsys.com/2026-09-28-Synopsys-Powers-Autonomous-Engineering-with-a-Broad-Portfolio-of-Long-Horizon-Agents-and-Autopilot-Platform) for its Ansys products in September 2026 | Lead on proof, openness and local use, which their business model makes hard to copy |
| **Licences** | OpenFOAM, CalculiX and Code_Aster are GPL, and OpenCourant is AGPL | Keep engines as separate processes. Legal review before any engine ships inside an Isogaze installer |
| **Comparisons with commercial tools** | Their licence terms can restrict publishing benchmark results | Legal review first. Use published benchmarks and experiments wherever they exist |
| **Tests cost computer time** | The proof of a few hundred cases needs machines that a laptop cannot replace | A budget for a test machine or cluster is a decision for the owner in Phase 12 |

## What this plan does not promise

- No date for the whole goal. The work has never been measured at this breadth. Phase 12 measures how long it takes to raise ten different capabilities to level 2, and that rate gives the first honest forecast.
- No claim that every one of thousands of vendor features will exist. The matrix lists the capabilities. Within one, the reference cases decide what is covered.
- No certification. Isogaze gives the evidence, and the engineer stays responsible.

## First steps

These are small, and each one is useful if the plan stops after it.

1. Build the capability registry, and fill it with what exists today (12A).
2. Raise the solver limits to the size of the machine, with the memory admission that the viewer already uses (12B).
3. Describe the general case model and express the two existing templates in it (12C).
4. Add modal analysis with CalculiX as the first new capability. It is small, it has exact answers, and it exercises every part of the chain (12D). Add the engine store, materials, requirements and claims beside it (12E).
5. Run the ten-capability measurement and publish the forecast (12F).

## Decisions for the owner

The owner accepted the wider scope and Isogaze solvers on 24 December 2026, and judges the phases for now.

| Open decision | Recommendation | Needed by |
| --- | --- | --- |
| Renting a machine with an NVIDIA card | Yes, by the hour, with a monthly limit. An 8 GB laptop cannot produce the evidence | Phase 12 |
| Access to one commercial solver for comparison, with legal review | Yes. Without it, no capability can reach level 4 against that tool, and published references carry the plan to level 3 | Phase 14 |
| Two or three outside engineers | Needed for level 4 and for B19, because the judges of a lead may not be on the team | Phase 14 |
| Which industry comes first when phases compete | Product and machine design, because the three products fit it | Phase 14 |
