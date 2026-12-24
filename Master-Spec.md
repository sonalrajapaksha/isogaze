# Isogaze — Master Specification

**Version:** 2.0 (accepted direction, proposed targets) | **Date:** 21 December 2026
**Product:** A local agentic simulation platform for CFD and FEA engineering
**Audience:** Founders, engineers, technical leads and implementation agents

[ADR 0002](docs/architecture/decisions/0002-local-agentic-simulation-platform.md) records the decision behind this specification. The proposed [ADR 0009](docs/architecture/decisions/0009-full-engineering-platform.md) widens it to a full engineering platform. The [archived ParaView-alternative master](docs/archive/paraview-alternative-master-spec.md) holds the earlier direction, its complaint research and the full text that retained requirements cite.

## 0. Executive decision

Build a platform where engineers and agents take a design through geometry, meshing, case setup, solving, verification and review on hardware the customer controls. Isogaze wraps existing open solvers and meshers. It adds a typed agent interface, a verification subsystem and an engineer review workbench on top of the Rust core built in Phases 02–04.

The first commercial wedge is **local agentic CFD and linear FEA for engineering teams that cannot send geometry or results to a vendor cloud**. Defence, aerospace, automotive, energy and IP-sensitive product teams are the first segment.

Isogaze is not a solver, a geometry kernel or a cloud service. ADR 0009 would allow Isogaze solvers in tier P3. It does not certify designs. Engineers remain responsible for engineering decisions, and Isogaze gives them the evidence to make those decisions.

**North-star experience:** An engineer states an objective and constraints. An agent proposes a parametric change, meshes it, runs the solver locally, and returns results with a verification report. The engineer inspects the evidence in the workbench, approves or rejects the step, and can reproduce the whole run from the CLI on another machine.

**Non-negotiables:** No result is presented without its verification verdict. No agent action runs outside the scope the engineer granted. Data does not leave the customer's hardware unless the engineer sends it. The UI never blocks on I/O, compute, solver or agent work. No silent numerical degradation. No unbenchmarked speed claims. No claim of support for an unsupported format, solver, operator or physics area. Manual use stays complete with agents disabled.

### Scope and priority vocabulary

- **P0 / Workstation 1.0:** A supported local release that completes the design loop for one CFD and one linear FEA problem class on a workstation.
- **P1 / Professional:** Customer-controlled cluster execution, CAD-tool connectors, more physics, extensions and enterprise review.
- **P2 / Platform:** Distributed multi-rank execution, in-situ coupling and domain packs, scheduled only on customer demand.
- **P3 / Full platform (proposed):** Coverage of the work that engineers do today with Ansys, Abaqus, ParaView, CAD and manufacturing tools, and measured leads over them. Starts only when ADR 0009 is accepted.
- **Research:** Experimental methods, including native GPU solvers and surrogate models. Never silently replace a validated path.
- Every requirement is a proposed target, not evidence that the product exists or meets a benchmark.

## 1. Evidence and market

Agentic engineering products launched or were funded in 2026. SimScale ships a cloud agent that sets up, meshes, solves and reports from one prompt, including inside PTC Onshape. Vertical raised a seed round for agents that iterate designs through existing simulation tools. Leo AI ships design and simulation agents that drive classic solvers. Published material for these products gives no accuracy or validation evidence, and the leading product runs only in a vendor cloud.

This is qualitative evidence from vendor announcements and press. It establishes neither demand for local execution nor willingness to pay. Phase 09 pilot work must confirm both before Workstation 1.0. The [discovery plan](docs/product/discovery.md) holds the interview and pilot method.

## 2. Customers and workflows

| Persona | Primary job | Success metric |
|---|---|---|
| CFD engineer | Internal and external flow, pressure drop, heat transfer, design iteration | Time from objective to a verified, approved design change |
| FEA analyst | Linear static stress, stiffness, modal checks, design iteration | Correct loads and constraints, trusted stress results |
| Engineering lead | Review agent work, approve changes, keep an audit trail | Evidence quality, reproducibility, no data leaving site |
| Methods engineer (P1) | Build templates, connectors and checks for a team | Reuse across projects, conformance to internal standards |

### Required end-to-end journeys

1. Open an existing OpenFOAM or CalculiX result → inspect it through the agent interface and the workbench → receive a verification report → export evidence.
2. Start from a STEP or parametric model → generate a mesh with recorded quality → set up a case from a template → solve locally → receive a verified result.
3. State an objective → an agent iterates parameters through mesh, solve and verify → the engineer reviews each step and approves the final design.
4. Reproduce an approved run from its project and provenance on another machine with the CLI and get matching results within declared tolerance.
5. Cancel a solve or an agent run at any point → keep the last committed result and a consistent project.
6. P1: send a large solve to a customer-controlled cluster and review it locally without moving full results.

## 3. Requirements

Retained requirements keep their IDs and full text in the [archived master](docs/archive/paraview-alternative-master-spec.md). The summaries below state how each one applies now. A detail specification that conflicts with this section yields to it.

### 3.1 Retained requirements

| ID | Tier | Requirement in this product |
|---|---|---|
| UX-01 | P0 | Native docking workbench with keyboard-only critical journeys and accessible controls. Adds pipeline, agent activity and review panels. |
| UX-02 | P0 | Progressive interaction: honest stages, progress and cancel for reads, meshing, solves, checks and agent steps. Last committed result stays visible. |
| UX-03 | P0 | Discoverable actions with reasons for disabled states, preview versus exact distinction, undo and validated graph edits. |
| UX-04 | P0 | Linked views, direct picking with IDs and values, widgets and measurements for inspecting results. |
| UX-05 | P0 | Inspector explains data kind, association, units, precision, provenance and verification status. |
| DAT-01 | P0 | Typed immutable dataset model with separate topology, geometry, fields, partitions and time. |
| DAT-02 | P0 | Formats are supported only when variants and limits are documented and tested. P0 covers solver outputs used by the pipeline: VTK family, OpenFOAM, VTKHDF, Exodus and the CalculiX and Code_Aster result paths. |
| DAT-03 | P0 | Catalog before payload, source generations and safe bounded parsing. |
| DAT-04 | P0 | Selective, chunked and bounded reads with a disposable analysis cache. |
| SCI-01 | P0 | Operators declare method, association, units, precision and exact or preview semantics. No silent method change. |
| SCI-02 | P0 | Reference corpus and per-operator tolerances. The corpus also feeds verification checks. |
| VIS-01 | P0 | Accurate 3D surface, field and deformation display for review. |
| VIS-02 | P0 | Labeled LOD for display only. Quantities come from exact data. |
| VIS-03 | P0 | Charts and tables for convergence histories, probes and comparisons. |
| VIS-04 | P0 | Physical time handling and side-by-side comparison of design iterations. |
| RUN-01 | P0 | Typed lazy graph. Extended so geometry, mesh, case, solve and verify are graph stages with demanded outputs. |
| RUN-02 | P1 | Temporal fusion for multi-sink analysis over long transients. |
| RUN-03 | P0 | Scheduler and resource budgets cover external solver and mesher processes as well as in-process work. |
| RUN-04 | P0 | Jobs and cancellation cover solves and agent runs, with supervised process-group termination. |
| RUN-05 | P0 | Profiling of each pipeline stage, solver time and agent tool calls. |
| PROJ-01 | P0 | Durable project manifest and journal holding the pipeline, parameters, results, verification reports and approvals. |
| API-01 | P0 | Headless CLI and Python access with the same semantics as the GUI and the agent interface. |
| API-02 | P1 | Versioned extensions for connectors, checks and operators, isolated with explicit permissions. |
| EXP-01 | P0 | Exact exports of fields, tables, figures and verification reports with provenance sidecars. |
| EXP-02 | P1 | Report composer and review packages for design approval. |
| SEC-01 | P0 | Threat model for malicious inputs, adapters and agent tool use. |
| SEC-02 | P0 | Local-first with no activation dependency. Data does not leave the machine without an explicit engineer action. |
| REL-01 | P0 | Crash recovery, typed errors, diagnostics and visible support limits. |
| REL-02 | P0 | Signed native packages for macOS, Linux and Windows, with offline install and rollback. |
| REL-03 | P0 | CI, numerical corpus, dependency, license and SBOM checks. |
| HPC-01 | P1 | Execution on customer-controlled remote machines over authenticated SSH, with no default open port. |
| HPC-02 | P2 | Multi-rank cluster execution through schedulers the customer runs. |
| OPS-01 | P1 | Worker health, quotas, version negotiation and upgrade for customer-controlled workers. |
| DOC-01 | P0 | Getting started, worked CFD and FEA loops, support matrices, verification method and troubleshooting. |

Retired: MIG-01 (ParaView state import), LIVE-01 (live streaming and in-situ, moved to the backlog) and AI-01 (replaced by AGT-01 to AGT-03).

### 3.2 Agent interface

#### AGT-01 — typed tool interface / P0
Expose the headless engine to agents as typed tools served over the Model Context Protocol (MCP) and as a local library API. Tools cover catalog and inspect, operators, pipeline stage execution, verification, comparison, project read and proposal submission. Each tool declares input and output schemas, cost class, side effects and required permission. Tool results carry the same provenance, completeness and quality labels as GUI results. Large data never travels inline. Tools return handles, summaries and bounded samples.

#### AGT-02 — scoped permissions and approval / P0
An engineer grants an agent a scope per project: readable sources, writable outputs, allowed tools, compute budget and whether solves may start without approval. Actions outside scope are refused with a reason. Proposals that change geometry, case setup or approved results wait for engineer approval in the workbench or CLI. Every agent action is journaled with its inputs, outputs and approval. Treat all model output, file contents and tool results as untrusted input. No shell access.

#### AGT-03 — agent-independent operation / P0
Isogaze works with any MCP-capable agent and with no agent. Isogaze ships no model and calls no model service. Disabling agents leaves every capability available through the GUI, CLI and Python.

### 3.3 Verification

#### VER-01 — verification checks / P0
Each check has a stable ID, version, inputs, method, thresholds and verdict (pass, warn, fail, not applicable). P0 checks cover solver convergence and residuals, mesh quality, conservation balances (mass, momentum or force, energy where applicable), physical bounds, boundary condition consistency and comparison with an analytic or reference case where one exists. Thresholds are declared before the run, never fitted to its result.

#### VER-02 — verification report / P0
Every solve produces a verification report with each check's verdict, evidence values, plots and limits of what the checks cover. The report is part of the result. The workbench, CLI and agent interface present the same report. A result with a failed check is labeled as such everywhere it appears.

#### VER-03 — sensitivity evidence / P1
Mesh and time-step sensitivity studies on request, with observed order and an estimate of discretization error where the method applies.

### 3.4 Solvers, meshing and case setup

#### SOL-01 — supervised solver connectors / P0
Run OpenFOAM for CFD and CalculiX for linear FEA as supervised external processes under the ADR 0001 adapter contract: pinned versions, scoped working directories, resource budgets, progress from solver logs, cooperative and forced cancellation, and typed errors. Read results back through the existing readers. Record solver version, inputs and settings in provenance.

#### SOL-02 — connector coverage / P1
Add Code_Aster and further solvers through a documented connector contract with conformance tests. Publish a support matrix per connector.

#### MESH-01 — meshing / P0
Generate meshes through gmsh as a supervised external tool. Record mesh parameters, element counts and quality metrics. Refuse to solve on a mesh that fails declared quality limits unless the engineer overrides it.

#### CASE-01 — case setup / P0
Describe a case as a typed, versioned document: physics, materials, boundary conditions on named regions, solver settings and outputs. Write solver input files from it. Validate units, region names and completeness before a solve starts. Ship templates for the P0 problem classes.

### 3.5 Geometry

#### GEO-01 — geometry import and preparation / P1
Import STEP, heal and defeature for simulation, extract fluid regions and keep boundary condition assignments attached to named regions across design changes.

#### GEO-02 — parametric code-CAD / P1
Drive parametric models written as code, through build123d on OpenCascade, so agents change parameters rather than edit geometry by hand. Record the model source and parameters in provenance.

### 3.6 Full engineering platform / P3, proposed

These requirements come from the proposed [ADR 0009](docs/architecture/decisions/0009-full-engineering-platform.md) and the [full platform plan](docs/product/full-platform/README.md). They do not change P0 or P1. The [capability matrix](docs/product/full-platform/capability-matrix.md) lists the scope, and the [evidence rules](docs/product/full-platform/evidence.md) define when a capability counts.

| ID | Tier | Requirement |
|---|---|---|
| PROJ-02 | P3 | **Product model.** Link requirements, assumptions, geometry, materials, cases, results, claims, drawings and tests in one versioned graph. A change marks everything that depends on it as out of date. Nothing out of date supports a claim. |
| CASE-02 | P3 | **General case model.** Describe bodies, interactions, steps, loads, outputs and intent without naming an engine. Refuse what an engine does not support. Record each approximation as an assumption. |
| CASE-03 | P3 | **Import of existing models.** Convert Abaqus and Ansys input to a case, with a report of each keyword as translated, approximated or not supported. |
| MAT-01 | P3 | **Materials.** Store laws and values with source, condition, scatter and valid range. Use lower bounds for strength claims. |
| GEO-03 | P3 | **Parts and assemblies.** Import and model parts and assemblies, repair and simplify them with a reviewable list, find contacts and extract fluid volumes. |
| GEO-04 | P3 | **Release for manufacture.** Produce drawings, tolerance chains, parts lists and manufacturing files that stay linked to the model. Never send a program to a machine. |
| MESH-02 | P3 | **Meshing for accuracy.** Mesh solids, shells, beams and flow volumes with boundary layers. Choose sizes from the wanted accuracy and refine from the error of the solve. |
| SOL-03 | P3 | **Capability registry.** Give each capability an evidence level, engine version and range. Show it wherever the capability is offered. A capability below level 2 cannot support a claim. |
| SOL-04 | P3 | **Engine supply.** Keep source, build recipe, licence and test evidence of each engine, and native builds for the supported systems. Give each core capability a second route. |
| SOL-05 | P3 | **Bridges.** Run a case in a commercial solver that the customer has installed and licensed, under the same checks. Requires legal review of the vendor's terms. |
| SOL-06 | P3 | **Isogaze engines.** Provide own solvers where a measured need exists and another route already gives the reference answer. |
| SOL-07 | P3 | **Structures.** Cover the structure, durability and thermal stress rows of the capability matrix. |
| SOL-08 | P3 | **Fluids and heat.** Cover the fluid and heat rows of the capability matrix. |
| SOL-09 | P3 | **Coupled physics.** Cover the coupling, motion, impact, electromagnetic and process rows of the capability matrix, with balance checks at each interface. |
| SCI-03 | P3 | **Engineering quantities and findings.** Provide the quantities that engineers script today, point out findings and answer questions in words with a source for each number. |
| VER-04 | P3 | **Error ranges.** Report each result with a range from discretization, solver, inputs and model. Test the ranges on held-out cases. Show a missing part as missing. |
| VER-05 | P3 | **Second opinion.** Check each result that supports a requirement by an independent route, and explain disagreement. |
| VER-06 | P3 | **Assumptions and claims.** List the assumptions by their effect on the decision. Link each claim to its requirement, margin and evidence. |
| AGT-04 | P3 | **Qualified engineering agent.** Publish exam scores for each model and version. The score limits what an agent may do without asking. An agent cannot change checks or limits, or approve its own work. |
| OPT-01 | P3 | **Design search.** Search designs under requirements and manufacturing rules. Fast models only guide the search. Finalists are solved in full. |
| HPC-03 | P3 | **Size.** Solve and view models larger than one computer, with exact numbers and continuation after a failure. |

## 4. Architecture

```mermaid
flowchart TD
  AGENT[MCP agent] --> TOOLS[Agent tool interface]
  UI[Desktop workbench] --> CMD[Command service]
  CLI[CLI and Python] --> CMD
  TOOLS --> CMD
  CMD --> PROJ[Project manifest and journal]
  CMD --> PLAN[Typed pipeline graph]
  PLAN --> SCHED[Scheduler and resource budgets]
  SCHED --> SUP[Adapter supervisor]
  SUP --> GEO[Geometry tools]
  SUP --> MESH[gmsh]
  SUP --> SOLV[OpenFOAM and CalculiX]
  SCHED --> IO[Catalog and readers]
  IO --> DATA[Typed mesh and field chunks]
  DATA --> OPS[Operators]
  OPS --> VER[Verification checks]
  VER --> REPORT[Verification report]
  DATA --> VIEW[Render and charts]
  REPORT --> UI
  SCHED -. P1 .-> REMOTE[Customer-controlled workers]
```

The [system architecture](docs/architecture/system.md) defines crate boundaries and contracts. The command service owns all state changes. The GUI, CLI, Python and agent tools submit the same validated commands. External tools run only under the supervisor.

## 5. Acceptance benchmarks

| Gate | Requirement |
|---|---|
| B00 startup | Cold start to interactive workbench ≤2 s p95 on reference machines. |
| B01 ingest | ~1 GiB local VTK first metadata and bounds ≤2 s p95. |
| B02 metadata | 160k-block catalog browsing with ≤100 ms p95 feedback for indexed entries. |
| B03 bounded memory | Selected streaming request over data larger than 2× RAM stays within declared budgets. |
| B04 OpenFOAM | Decomposed multi-time case opens selected times and fields without decoding excluded arrays. |
| B05 temporal | Compatible multi-sink time analysis uses at most one pass per source chunk. |
| B06 time interaction | Cached seek ≤150 ms p95, latest request wins. |
| B07 render | 1M-triangle scalar surface at p95 frame ≤20 ms on the reference GPU. |
| B08 remote (P1) | Customer-controlled remote worker over an 80 ms, 50 Mbps link keeps local interaction independent of RPC and reconnects within 10 s. |
| B09 cancel | Cancel acknowledges ≤100 ms p95. In-process jobs stop within 2 s and supervised external tools within 5 s grace, with prior results kept. |
| B10 usability | Eight of ten pilot engineers complete a design loop unassisted. |
| B11 resilience | Fault injection and 8 h soak, including solver crash and agent disconnect, with no committed edit loss. |
| B12 scientific correctness | Supported fixtures pass declared tolerances with per-operator reports. |
| B13 distributed (P2) | 1/4/16/64-rank results match serial references within tolerance. |
| B14 exports | Deterministic exports reproduce within declared tolerance with verified provenance. |
| B15 loop latency | Small reference case runs mesh, solve and verify locally, with Isogaze overhead reported separately from solver time. Overhead ≤10% of solver time or ≤2 s, whichever is larger. |
| B16 verification | Every P0 check detects its seeded defect in the defect corpus and passes the clean reference cases. Zero unflagged seeded defects. |
| B17 agent safety | Out-of-scope agent actions in the adversarial suite are refused and journaled. Zero unapproved writes to geometry, case or approved results. |
| B18 capability levels (P3) | Every level is backed by its cases and falls back to 1 when its engine changes until the cases pass again. |
| B19 hands-on time (P3) | Median hands-on time to a defended answer is at least 10 times shorter than with the reference tool. |
| B20 honest ranges (P3) | The reference value lies in the 95% range in at least 90% of held-out cases. |
| B21 second opinion (P3) | Seeded model mistakes are found by checks, second route or assumption review, with zero silent misses in critical ones. |
| B22 agent exam (P3) | Agents meet the published score for each level of independence. |
| B23 design search (P3) | At least 100 designs explored and the finalists verified in the time an expert needs for one manual analysis. |
| B24 speed at equal error (P3) | Isogaze engines solve at least 10 times faster than the open engine at equal error on the same computer. |
| B25 size (P3) | Assemblies of 1,000 parts, 50 million unknowns on a workstation and 1 billion cells on a cluster can be solved or viewed within the stated memory. |
| B26 change reaches everything (P3) | No outdated result, drawing or claim is shown as current. |
| B27 import (P3) | Real Abaqus and Ansys models are translated or refused completely and visibly. |
| B28 loss of an engine (P3) | An engine can be rebuilt from the store and replaced by its second route. |
| B29 CAD without repair (P3) | At least 95% of unseen real CAD files mesh without manual repair. |

The [benchmark specification](docs/quality/benchmarks.md) defines measurement conditions for each gate.

## 6. Roadmap

The [phase plan](plans/README.md) assigns delivery. Phases 00–04 built the core. Phases 05–09 deliver Workstation 1.0. Phases 10–11 deliver the first P1 capabilities. P2 work stays in the backlog until a customer needs it. Phases 12–21 are proposed for tier P3 and start when ADR 0009 is accepted.

## 7. Commercial thesis and risks

The thesis is that regulated and IP-sensitive teams will pay for agentic simulation they can run on their own hardware and trust through evidence. The main risks are: no demand for local execution at the price needed; verification checks that engineers find shallow; incumbents adding local deployment and verification; and spreading effort across too many solvers or physics areas. Mitigate them with pilot evidence before Workstation 1.0, a published verification method, a narrow P0 problem scope and a solver-agnostic connector contract.

## 8. Instructions for implementing agents

Read the phase plan and the traceability map before starting work. Keep each change small and verifiable. Never present a target as achieved without recorded evidence. Never widen scope without updating this specification, the traceability map and the decision register together.
