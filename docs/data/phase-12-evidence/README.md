# Phase 12 solver resource measurements

The 8 GiB macOS Arm64 machine was shared with other Phase 12 work. The measurements used pinned local solver images and did not include downloads.

## B03

The full physical field-stream rerun needed more than 16 GiB solely for the fixture. The workspace had 23,994,687,488 bytes free at preflight and the handoff required 8 GiB to remain free. Even the smallest valid fixture would have needed 25,769,803,777 bytes including that headroom. The physical B03 gate remains unmeasured on this run. [Disk preflight](b03-disk-preflight.json)

The sparse range probe read 134,217,728 selected bytes from a 17,609,365,913-byte logical input in 60.687 ms p95 and matched the expected checksum in all ten trials. The refusal-and-recovery probe admitted the next request in every trial. [Larger sparse range](sparse_range.csv) · [Admission recovery](b03_resilience.csv)

## B09

The release Phase 04 probes ran ten trials each with two additional CPU burners, using the existing 300 ms supervisor grace period. The isolated unresponsive process escalated on all ten trials. The tree probe counted three process IDs and zero survivors on every trial.

| Probe | Stop p95 | Peak RSS |
| --- | ---: | ---: |
| [Unresponsive worker](b09_unresponsive.csv) | 303.961 ms | 15,794,176 bytes |
| [Worker tree cleanup](b09_tree_cleanup.csv) | 303.525 ms | 6,160,384 bytes |
| [Precancelled sparse read](cancel.csv) | 0.003 ms | 6,160,384 bytes |

The dormant read numbers measure a token that was already cancelled. The earlier desktop pixel-based attempts did not yield timing samples. [Desktop timing attempts](b09-native-ack-attempts.json)

The desktop app-clock probe used the real multiblock browser in a debug macOS window, a 314,573,190-byte ASCII leaf, and two additional CPU burners. It timestamped the frame that received pointer release and the transition to the cancelling state. Over ten active reads, acknowledgement measured 1.737 ms median and 5.186 ms p95. The app observed the job stop in 16.364 ms median and 96.773 ms p95. Every trial retained the prior revision. These timings start inside the app and cover its cancellation handling. [App-clock samples](b09-app-clock.csv) · [Probe source](../../../crates/isogaze-desktop/examples/phase12_cancel_acknowledgement.rs)

The active-reader probe cancelled a 192 MiB file after at least one quarter of the read, preserved the prior result and closed its file in all ten trials. Its request-to-return p95 was 1.132 ms, and peak RSS was 60,178,432 bytes. [Active read cancellation](read_cancel_active.csv)

## OpenFOAM restart state

The pinned Arm64 OpenFOAM 2412 container solved the duct to iteration 900. A second run wrote iteration 300, then a separate engine process started from the stored pressure, velocity, face flux and time index. All 14,276 reported field components met the predeclared absolute plus relative tolerance. The largest difference used 0.000424% of its allowed tolerance. This is a direct engine check of the restart state. [Component comparison](openfoam-direct-restart.json)

## CalculiX restart state

The pinned amd64 CalculiX 2.23 container ran two restrained thermal expansion steps. The separate restart used an overlay checkpoint written at the end of step one, and its final 48 nodal stress components matched the uninterrupted run to the solver's printed precision. This direct engine check used absolute and relative tolerances of 0.0001 Pa and 0.000001. [Stress component comparison](calculix-direct-restart.json)

The Docker integration test used 2 cores, 512 MiB of solver memory, 128 MiB of staging and a 3,601 s limit. Isogaze cancelled and saved iteration 700 in 1,166 ms. Uninterrupted and resumed pressure drops both printed 0.323424221 Pa and each reported field component met its tolerance. The uninterrupted engine took 21,141 ms and reached 17,727,488 bytes of peak memory. The resumed engine took 13,173 ms and reached 18,038,784 bytes. The same test run verified that an infeasible host memory grant was refused with a reason.

## Estimates and desktop grants

A standalone CalculiX run without history explicitly reported an unavailable estimate. The next run used that result to estimate 4,535 ms and 21,553,152 bytes. It then measured 1,892 ms including connector work, with a solver peak of 21,192,704 bytes. [Estimate and result](solver-estimates.json)

The stored macOS Arm64 CalculiX engine also completed the two-deck thermal stress case with a 2-core, 256 MiB solver-memory, 128 MiB staging and 3,601 s grant. Its repeat used the first solve to estimate 3,125 ms and 18,252,208 bytes. It measured 2,090 ms including connector work and 19,218,864 bytes of solver peak memory. Both native runs reported −201.592 MPa. [Native grant and estimate](native-calculix-grant.json)

In a separate macOS window, the desktop exposed all four resource settings through accessibility. Saving a two-core grant wrote `solve_resources.cores = 2` to the temporary project's manifest. The test window was then closed.

## CalculiX thermal analyses

A direct two-deck trial transferred all 785 nodal temperatures from the steady heat result into the linear static solve. The axial stress at every node was −201.592 MPa, within the preset 0.5% tolerance of −201.600 MPa. The first full CLI trial identified an incomplete initial temperature field, incorrect heat-source accounting at fixed-temperature nodes, and a solver setup that selected nonlinear mechanics. The connector now assigns temperatures to complete element connectivity, accounts for constrained loads once, and uses separate heat and linear static decks. [Transfer measurements](calculix-sequential-transfer.json) · [First trial](thermal-first-trial.json)

The original builder suite ran in the pinned CalculiX 2.23 image with 2 cores, 256 MiB of solver memory, 128 MiB of staging and a 30 s wall-time grant. Every builder reference verified within its original tolerance. This historical suite predates consolidation and the independent registry run. The measured orders are slopes of the reported quantities as the mesh or time step was refined. [Historical builder measurements](thermal-measurements.json)

| Capability | Known cases passed | Spatial order | Time-step order | Engine time | Maximum solver peak |
| --- | ---: | ---: | ---: | ---: | ---: |
| Steady conduction | 5/5 | 3.283 | — | 0.365–1.551 s | 43,237,376 bytes |
| Transient conduction | 6/6 | 1.796 | 0.924 | 8.389–20.718 s | 23,375,872 bytes |
| Thermal stress | 6/6 | 2.111 | — | 0.817–5.999 s | 194,424,832 bytes |

The transient spatial fit used successive differences at one time step size, since comparing directly against the continuous-time reference also includes time error. The separate time-step study held the mesh fixed. A preceding 512 MiB request was refused by live host admission while other work was active. [Admission refusal](thermal-admission-refusal.json)

`isogaze capability check` separately ran all 15 examiner references, their three mesh studies and nine examiner mistakes before changes to the connector or examiner models. It also ran the seven retained builder references, their two mesh studies and nine replacement builder mistakes. Every retained builder reference and every replacement builder mistake passed, with no expected results supplied in the mistake inputs.

| Suite | Steady references and mistakes | Transient references and mistakes | Thermal stress references and mistakes |
| --- | --- | --- | --- |
| Initial examiner run | 0/5 and 2/3 | 3/5 and 2/3 | 1/5 and 3/3 |
| Consolidated builder run | 1/1 and 3/3 | 3/3 and 3/3 | 3/3 and 3/3 |

The initial examiner run flagged excessive mesh aspect ratios in the composite wall and radial cylinder, refinement affected by time error in the transient steel slab, mismatched heat-flow and displacement signs, and independent quantities absent from their case outputs. It also identified a connector defect in the reported heat rate on prescribed-temperature nodes that receive a distributed source or film load. The independent reference files and tolerances were preserved for this run. [Steady examiner evidence](thermal-registry/examiner-steady-conduction.json) · [Transient examiner evidence](thermal-registry/examiner-transient-conduction.json) · [Stress examiner evidence](thermal-registry/examiner-thermal-stress.json)

Targeted CLI reruns passed the titanium fin, heated slab, hollow sphere, and concrete wall. The corrected rates were 9.62828 W for the fin, 31.99998 W outward from the heated slab face, and 314.14969 W outward for the equivalent whole sphere. The first concrete wall rerun used the reported nodal conduction rate alone and measured 2,247.01248 W/m². Two further fixed-temperature transient cases failed the energy check even when their reported temperatures met the original tolerances. [First corrected heat rates](thermal-registry/corrected-heat-rates.json)

The constrained heat-capacity rows explain the discrepancy. From 30 s to 1,800 s, the concrete wall stored 16,961.984 J. The measured end-of-increment power supplied 16,497.001 J, and the constrained rows added 464.990 J. The difference from the stored heat was about 0.007 J. The same projection includes the capacity of adjacent free nodes in the fixed-face heat rate. The energy tolerance stayed at 2%. [Concrete integration comparison](thermal-registry/concrete-power-integration.json)

## Consolidated thermal registry

The public registry suite ran `isogaze capability check` with a 120 s wall-time grant per solve. The independent cases ran alongside the retained builder cases. All 20 known references and all four three-mesh studies passed. All 18 seeded mistakes triggered their named independent checks or a refusal. The examiner supplied the steady cylinder and steel slab studies. The builder supplied the cold-face mesh and time-step studies and the interior stress probe at 45 degrees. These counts cover the public set. The registry computes each grade separately for the selected engine and range.

| Capability | References | Seeded mistakes | Spatial studies |
| --- | ---: | ---: | --- |
| [Steady conduction](../../../fixtures/capabilities/steady-conduction/evidence.json) | 6/6 | 6/6 | Hollow cylinder |
| [Transient conduction](../../../fixtures/capabilities/transient-conduction/evidence.json) | 7/7 | 6/6 | Steel slab and cold faces |
| [Thermal stress](../../../fixtures/capabilities/thermal-stress/evidence.json) | 7/7 | 6/6 | Radially heated sector |

The steel wall and titanium cylinder had previously met their temperature tolerances but failed the energy check. Both passed after including the consistent heat-capacity rows. The corrected concrete wall returned 2,249.82 W/m² against the original 2,238.51 W/m² reference. [Transient measurements before the correction](thermal-registry/transient-before-capacity-correction.json)
