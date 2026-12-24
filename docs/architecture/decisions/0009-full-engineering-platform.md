# ADR 0009. Full engineering platform

Status: Accepted by the owner on 24 December 2026, including Isogaze solvers under the rule below. Amends [ADR 0002](0002-local-agentic-simulation-platform.md).

## Context

ADR 0002 limits Isogaze to one CFD and one linear FEA problem class in Workstation 1.0, wraps open solvers and rules out writing solvers. The owner now wants one easy, agentic application that covers what Ansys, Abaqus and ParaView do on all fronts, covers the rest of the mechanical engineering process, and goes far beyond the current tools.

Wrapping open engines gives breadth. It cannot give a large lead in speed or robustness, and it leaves the product exposed when an engine ends. Siemens removed OpenRadioss on 1 October 2026.

## Decision

- Widen the product to the [full engineering platform](../../product/full-platform/README.md), as a new tier P3 after P1.
- Reach each capability by one of three routes behind one contract: an open engine, a bridge to a commercial solver that the customer licenses, or an Isogaze engine.
- Allow Isogaze engines. One may start only when another route already gives a reference answer for the same cases, and when a measured need for speed or robustness is recorded.
- Count a capability by its [evidence level](../../product/full-platform/evidence.md#capability-levels). A claim to match or exceed another tool needs level 4 or 5.
- Keep a verified copy of the source and build of every engine that a core capability depends on.
- Do not write a geometry kernel. Use OpenCASCADE.

## What stays

Local first, the agent scopes and approvals, the verification report on every result, manual use with agents disabled, supervised processes, and the responsibility of the engineer. Workstation 1.0 keeps its scope and its gates.

## Alternatives

| Alternative | Why not |
| --- | --- |
| Stay narrow and finish Workstation 1.0 only | The lowest risk, and still the first release. It does not reach the goal of the owner |
| Wrap open engines only | Copies their limits. No lead in speed, and no control when an engine ends |
| Write all solvers | Repeats decades of work before the first useful result |
| Build on a commercial solver | Cannot run without its licence, and the vendor competes with the product |

## Consequences

The master specification gets the requirements of tier P3, and Phases 12 to 21 join the plan. Cost and verification effort rise sharply. Engines add licence duties, which need legal review before distribution. The main new risk is breadth without proof, which the evidence levels and the stop rules in each phase are meant to prevent.

## Confirmation criteria

Phase 12 raises ten different capabilities to level 2 and records the effort for each. Keep this decision if that rate, applied to the [capability matrix](../../product/full-platform/capability-matrix.md), gives a forecast that the owner accepts. Otherwise reduce the matrix by industry, not by lowering the evidence.
