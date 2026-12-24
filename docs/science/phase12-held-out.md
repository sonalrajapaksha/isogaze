# Hidden problems of Phase 12

[Evidence rules](../product/full-platform/evidence.md#held-out-cases) · [Capabilities](../pipeline/capabilities.md) · [Earlier check of pipes and beams](held-out-accuracy.md)

Each of the ten capabilities was tested with three problems that the authors of the connectors had not seen. An examiner wrote them, and the coordinator ran them on 24 December 2026.

## Final state

All 30 pass on the final hidden set. The results are in the `evidence.json` of each capability with `set: held_out`.

| Capability | Passed | Largest error |
| --- | --- | ---: |
| `linear-buckling` | 3 of 3 | 0.76% |
| `natural-frequencies` | 3 of 3 | 0.44% |
| `harmonic-response` | 3 of 3 | 0.69% |
| `large-displacement` | 3 of 3 | 0.34% |
| `metal-plasticity` | 3 of 3 | 1.25% |
| `steady-conduction` | 3 of 3 | 0.02% |
| `transient-conduction` | 3 of 3 | 0.12% |
| `thermal-stress` | 3 of 3 | 1.98% |
| `laminar-flow-general` | 3 of 3 | 1.73% |
| `natural-convection` | 3 of 3 | 0.02% |

## First runs

**On their first run, 25 of the first 30 problems passed.** The final state is therefore the result after repairs, and not a measure of how often a new problem succeeds.

| Problem | First result | Cause | What followed |
| --- | --- | --- | --- |
| Two transverse beams, `harmonic-response` | −4.0% and −3.1%, limit 3% | The clamp stopped the contraction of the root, which the formula allows. Near resonance the 0.44% higher frequency gives about −4% | New beams away from resonance |
| Bimetallic strip, `thermal-stress` | +3.6% deflection, +65% stress | The strip was 4.8 times as wide as thick, so the beam formula did not hold | New narrow strip |
| Square duct, `laminar-flow-general` | −7.5% | 8 × 8 cells, and no warning | New duct, and the check `flow.mesh-resolution` |
| Heated cavity, Rayleigh 100,000, `natural-convection` | +5.3% | 24 × 24 cells, and no warning. It also repeated a known problem | New cavity, and the same check |

Two replacements also failed on their first run:

- **The new beams** were within 0.11%, but `frequency.effective-mass` rejected them. The check was wrong for supports along lines. It now compares the exact mass.
- **The new cavity at Rayleigh 2,000** was 7.8% low and no check failed. Its reference was confirmed by a second calculation. The connector rounded temperatures near 300 K to 32 bits, which is half of the temperature drop to the first cell. After the repair the case was 1.0% low and `flow.output-settled` refused it, because 2,400 steps were too few. With 5,000 steps it is 0.02% low. It is now a known case, and a cavity at Rayleigh 5,000 took its place and passed its only run.

The [retired problems](../../fixtures/phase12/retired-held-out) are kept as they were run.

## Limits of this test

- Three problems for each capability is a small sample. It finds errors in the method and says little about how often they occur.
- The examiner is an AI agent and not an independent engineer. The references are formulas or separate calculations, not experiments.
- The step count of the Rayleigh 2,000 cavity was changed after its result was known.
- The inputs of the current hidden set stay outside this repository, so that they remain unseen. A phase that changes these connectors needs new ones.

## Known cases that still fail

These stay in the known set, and `capability show` lists them.

| Case | Reason |
| --- | --- |
| `circular-pipe-water` | The reference assumes developed flow, while the inlet is uniform |
| `tall-vertical-slot-air-conduction-regime` | The reference ignores the ends of the slot |
| `tall-vertical-slot-water-pr7` | The same, and the solution does not settle |
