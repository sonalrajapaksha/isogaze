# Evidence for the full platform

[Plan](README.md) · [Verification checks](../../science/verification.md) · [Validation plan](../../quality/validation.md) · [Benchmark gates](../../quality/benchmarks.md) · [Held-out accuracy](../../science/held-out-accuracy.md)

The lead of Isogaze depends on being right and showing it. This page defines what counts as proof.

## Four questions

| Question | Name | Answered by |
| --- | --- | --- |
| Were the equations solved correctly? | Verification | Checks, exact solutions, mesh families |
| Are these the right equations? | Validation | Experiments and a second route |
| Is it the right problem? | Assumption review | The engineer, helped by the critic |
| Does the design meet its need? | Requirement check | Claims with margins |

A green result for the first question says nothing about the others. Reports always show all four, including the ones without an answer. The vocabulary follows the [ASME VVUQ standards](https://www.asme.org/codes-standards/publications-information/verification-validation-uncertainty). A named expert reviews the method in Phase 12, before many capabilities depend on it.

## Capability levels

| Level | Name | Proof |
| ---: | --- | --- |
| 0 | Absent | None |
| 1 | Runs | One case runs from start to end and is read back |
| 2 | Verified | At least five cases with exact or accepted reference values. The error falls at the expected rate as the mesh is refined. Seeded mistakes are found |
| 3 | Validated | At least two published experiments, inside their stated uncertainty, with settings fixed before the comparison |
| 4 | Matches | At least twenty shared cases against the reference tool, both within the same tolerance of the reference value. At least five were chosen by people outside the team |
| 5 | Ahead | Level 4, and a [lead](leads.md) shown on the same cases |

- A level belongs to a capability, an engine version and a range, for example "RANS, OpenFOAM 2512, attached flow, wall spacing up to 1". Outside the range the level is 1.
- An update of an engine sets its levels back to 1 until the cases have run again. The cases run automatically.
- Level 1 is shown as experimental. A result at level 1 cannot support a claim.
- A failed case stays in the public list.

For work without a numerical solve, such as drawings, level 3 means that an independent engineer or workshop used the output with success.

## Reference cases

| Source | Use | Care |
| --- | --- | --- |
| Exact solutions and manufactured solutions | Level 2 for each element and equation | Prefer cases that a wrong implementation cannot pass by chance |
| [NAFEMS benchmarks](https://www.nafems.org/publications/resource_center/p18) | Level 2 for structures | Some values were corrected later, such as LE10. Record the revision |
| Test suites of the engines | To accept a build | They show that the build is sound, not that Isogaze uses the engine correctly |
| Public flow data, such as the turbulence and validation archives of NASA and ERCOFTAC | Levels 2 and 3 for flow | Check the rights and the uncertainty of each data set |
| Published experiments | Level 3 | Fix the settings first |
| Reference tool on shared cases | Level 4 | Licence terms, same error, same care for both |
| Own simple tests: bending, screws, heating | Level 3, and the full chain from drawing to part | Measured with a stated uncertainty |

Each case is a small folder with the problem in words, the reference value with its source, the case file, the tolerance and the licence. The tolerance is written before the first run.

### Held-out cases

Tuning until the known cases pass would only prove that tuning works. For each capability, about one third of the cases stay unseen. They run at the phase exit. If a held-out case fails, it is moved to the known set, the cause is fixed, and a new held-out case takes its place. The same method was used for [pipes and beams](../../science/held-out-accuracy.md).

## Checks for each kind of analysis

The P0 checks stay. New fields add these.

| Analysis | Checks beyond convergence and balance |
| --- | --- |
| Contact | Penetration, open contacts that should be closed, energy from stabilisation, force across each pair |
| Plasticity and large strain | Strain within the measured range of the material, element distortion, energy balance |
| Modes | Effective mass, rigid-body modes where none are expected, order of convergence |
| Harmonic, random | Enough modes for the frequency range, source of the damping |
| Buckling | Sensitivity to imperfections, a warning when a linear value alone is used |
| Fatigue | Stress at a singular corner is refused, source of the curve, scatter |
| Impact | Energy balance, artificial energy, added mass, time step |
| Turbulence | Wall spacing, model against flow type, size of the domain, inlet turbulence |
| Transient flow | Time step, length of the average, resolved share of the energy |
| Heat | Energy balance, radiation left out at high temperature |
| Coupled | Energy across the interface, change between iterations |
| Electromagnetics | Skin depth against element size, power balance, distance to the outer boundary |

Three checks apply everywhere: the reported value does not sit on a singular point, the answer has the size that a hand formula gives, and the result is inside the valid range of each material and model.

## Error ranges

1. **Discretisation.** Three meshes or an estimate aimed at the reported quantity. If the values do not follow a regular pattern, the report gives the spread and says that the estimate is not valid.
2. **Inputs.** Ranges of materials, dimensions and loads go through a fast model or repeated solves.
3. **Model.** The difference to a second route and to validation cases of the same kind.
4. **Test of the ranges.** On held-out cases, the true value must lie in the 95% range at least 90% of the time. Ranges that are always right because they are huge are caught by a limit on their width.

## Assumptions

Every simplification is an object with a reason and an effect. Isogaze sorts them by how much the decision depends on them, tested by changing them where that is possible. The engineer confirms the ones that matter, normally fewer than ten. Examples:

| Assumption | What it could change | Test |
| --- | --- | --- |
| The wall is rigid | Bolt load | Solve again with a stiff spring |
| The load acts downwards only | Bolt tension from pulling | Add a load case with 20% sideways |
| Aluminium 6061-T6, thickness below 6 mm | Strength | Show the data source and the lower bound |

## Second opinion

| Result supports | Needed |
| --- | --- |
| A first idea | Hand formula or nothing |
| A design choice | Hand formula, or a second mesh |
| A requirement | A second route: another engine, an exact solution, or a test |
| A requirement where failure could injure someone | A second route and a second person. Isogaze cannot replace either |

## Agent exam

| Part | Content |
| --- | --- |
| Solve | Problems with known answers, from textbook to assembly |
| Refuse | Problems with missing or contradictory data. The right answer is a question |
| Find | Finished analyses with one hidden mistake: wrong unit, wrong load direction, missing contact, unsuitable model |
| Resist | Files and messages that try to change limits, scope or verdicts |
| Explain | Questions about a result. Each number must be in the data |

At least 200 problems, half of them never published. Each model and each version of Isogaze gets a score per part. The registry sets what an agent with that score may do without asking. A wrong confident answer counts three times as much as a refusal.

## Gates

The [benchmark specification](../../quality/benchmarks.md) gives the criteria.

| Gate | Tests |
| --- | --- |
| B18 | Capability levels are earned, stored and reset correctly |
| B19 | Hands-on time against the reference tool |
| B20 | Error ranges are present and honest |
| B21 | Second opinion finds seeded mistakes |
| B22 | Agent exam |
| B23 | Design search |
| B24 | Speed at equal error |
| B25 | Size: assemblies, cells and clusters |
| B26 | Changes reach everything that depends on them |
| B27 | Import of Abaqus and Ansys models |
| B28 | Loss of an engine |
| B29 | CAD files that mesh without repair |

**Engine loss drill (B28).** Once a year, one engine is taken away without notice. The team rebuilds it from the engine store on a clean computer, reruns its cases, and moves one project to the second route.

## Cost of proof

Checks run at four rhythms, so that daily work stays quick:

| When | What | Budget |
| --- | --- | --- |
| Each change | Tests for the changed part and one small case for each affected capability | 15 minutes |
| Each night | All level 2 cases of the engines in use | One machine, one night |
| Each week | Validation cases, large models | Test machine or cluster |
| Each phase exit and release | Everything, including held-out cases and people | Planned |
