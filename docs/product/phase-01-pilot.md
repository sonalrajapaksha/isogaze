# Phase 01 pilot session

[Discovery criteria](discovery.md) · [Local evidence](phase-01-evidence.md)

This is the local intake and comparison protocol. Enrollment and data permission are pending. Use anonymized participant IDs in the repository. Store any permission records and contact details separately.

## Intake

For each of 10–15 CFD/FEA participants, ask for one recent task they actually performed. Capture the solver and viewer versions, formats, block and timestep counts, source storage and hardware, action that stalled, workaround, frequency, and the exact result they needed, their acceptable wait, and what would prevent them from switching tools. Ask whether they would evaluate a prototype. Record sample limitations such as underrepresented domains, formats or team sizes.

Record independent answers for participation, dataset inspection, local fixture retention, and publication of anonymized timings. Record each permission separately. Obtain explicit approval before retaining or disclosing a participant's data. A workflow can be represented by a synthetic equivalent if the original cannot be shared. Flag any missing characteristics that could change the result.

## Comparison

1. Select the strongest witnessed problem. For a multiblock candidate, record the exact block, arrays and expected cell counts and field bounds. Preserve a matching full-read case.
2. Run the current viewer with its applicable tuned features and the Isogaze prototype on the same machine, input, workload and cache policy. Separate start-up, catalog feedback, reader realization and output validation.
3. Record raw alternating runs, failures, memory and wall time. Confirm that both outputs satisfy the same analytical checks. Report the environment and limits even when the prototype is slower.
4. Ask participants whether the result resolves the original problem and whether they will take part in a later evaluation.

A meaningful improvement on a witnessed workflow and consenting pilots are separate Phase 01 exit criteria. The existing synthetic baseline informs what to test.
