# Stage 2 production review

[Live review 3 release benchmarks and visual changes](live-review-3.md)

The implementation starts at `a830d7f` from `sonalrajapaksha/phase08-proposals`. The [baseline](stage-2-baseline.md) records the merged actions, shortcuts and accessible names. The original three-column, bottom inspector and compact layouts remain available. The Workstation preset uses the original pane identifiers. The merged desktop source exposes no saved dock file loader, so opening a serialized layout from an old release requires an actual saved sample and an entry point to accept it.

## Visual comparison

The real desktop capture runner uses the WGPU workbench and the normal loading, review and keyboard routes. The reference uses a synthetic elbow. The real fixtures use the four-frame OpenFOAM channel, the 50,000-leaf hierarchy, and CalculiX cantilever projects. The historical cantilever copy changes the mesh size after solving so the stored result exercises the merged currency check. There are 52 native captures and 52 approved mockup comparisons in `design-screenshots/live/`. Each pair places the mockup on the left and the production capture on the right. The 13 sheets collect both themes at both sizes. All 16 review captures pass the pixel check for unpainted background. Supplemental captures show empty, project-less and static workspaces, as well as the locked-project notice and the unsaved-work dialog in both themes.

| Screen | Differences and disposition |
| --- | --- |
| Workspace | The channel geometry, field range and four frame times come from the real dataset. The source has no field unit, so the legend states that. The orientation triad uses the original camera model and labels its axes. The default workspace uses a single console row. Both themes measured a 2090 × 1285 physical-pixel viewport inside a 2560 × 1600 capture, or 65.57% of the window. The real workbench adds named dock tabs and retains the edit menu. The calibrated probe, legend and time rail use the same tick and marker primitives. |
| Catalog | The default capture keeps the catalog beside the view. The compact capture gives the catalog the tab body. The hierarchy is first because the real input is a multiblock file. It shows 50,000 indexed leaves and uses virtualized rows. The field table uses the source arrays and their real association and precision. |
| Pipeline | The execution pane uses real node IDs, graph revisions and textual state badges. Filters are in the Add filter menu and ordering operations belong to the selected node. The committed revision stays visible and the signature is available in its tooltip. |
| Inspector | Data & Probe opens on the quantitative view. Parameters remain a separate in-pane tab and continue to edit the selected graph node. The underlying source records metadata and exact picks separately. |
| Plot | The line uses the four real samples and the actual picked coordinate, so there is no elbow spline. The transport stays available for linked seeking. The exact samples and committed slice retain their scientific values and source generation. In the compact dock, the slice is below the fold of the vertical scroll area. |
| Analysis | Workflow inputs stay independent because they dispatch distinct CLI-equivalent settings. The reference's single strings for normal, contour, threshold and probe are split into editable fields. Analysis uses the wide dock area in the Workstation preset. |
| Tasks | The real fixture can complete in less than a second, so the capture shows completed open and commit jobs. Running jobs expose cancel when they are active. Queue time, worker time and decoded bytes remain visible when available. |
| Commands | The palette uses a live search query and the real command registry. The visible shortcuts use the host modifier. The native close affordance and original modal focus route remain available. |
| Open | The sample has real discovered fixtures instead of the mockup's missing path. Discovered fixtures use a bounded list, and the complete recent paths and recovery controls remain available. |
| Pipeline Status | The live stale cause comes from the stage store. The stage table shows the revision, reuse result, elapsed time and reason together. Selecting a stage exposes its stored signature and complete reason. The baseline has no structured before/after mesh evidence of the sort used by the synthetic mockup. |
| Verification Report | A single currency banner precedes the check table. The wide layout places the selected check’s evidence beside the check list. Compact mode puts it below the list. The table pairs recorded measurements and limits by versioned check definition and unit. It uses counts where no single measure and limit represents the check. The historical cantilever shows convergence, mesh, force balance, physical bounds and reference pairs without showing a current PASS. The numeric display preserves the exact comparison and copy and focus expose the complete stored values and original quantities. Provenance starts in a collapsed details area. |
| Iteration Comparison | The baseline and candidate are copies of the same solved cantilever with one mesh input changed in the historical copy. The two input paths show their suffixes when unfocused. The input table uses the same readable parameter names as Agent Review. The result table shows the historical column in a separate tone, with text status and the complete explanation on focus. The merged result rules suppress differences for historical evidence. |
| Agent Review | The accessible approval and rejection actions are the merged actions. The live proposal has one change in metres. The proposal table shows the complete before and after values, the unit and the agent rationale. Wide layouts keep the decision beside a scrolling change list. Compact mode places the decision after the changes. The submitted timestamp is displayed in UTC with the full exact timestamp on hover. |

## Behavior and regression evidence

The desktop suite passed 90 library tests and the gallery accessibility test. The pipeline and verification suites passed, with 17 held-out pipeline tests ignored by default. Formatting, host and Windows-target Clippy with warnings denied, and `tools/check_specs.py` passed. The desktop tests cover project opening and locks, cancellation, exact workflow export, the command palette and Open focus routes, explicit AccessKit names, keyboard proposal decisions, full report evidence, and the current-only verdict rule. The native smoke run completed the original WGPU, keyboard focus, cancel, save, reopen and exact export flow. The real capture matrix also exercises the normal project, dataset and pane routes. A dedicated report test exercises 24 evidence values, a long reason and magnitudes from `1e-12` through `1e11` in both palettes. The layout regression is checked with an intentionally overlapping fixture. VoiceOver and Narrator still require human verification.

## Raster test method

At 560 × 400 a test records the legacy optional cell ID at each raster write and compares its result against the compact index resolved through the original primitives at every pixel. It includes pressure and velocity fixtures, point representation, glyphs and source IDs above the 32-bit range. The production path reuses the raster allocation, measures full-resolution drawing and reduces pixel density during expensive camera movement. This density is distinct from the graph's scientific sampling quality.

The native example measures time spent in the application UI during WGPU runs and reports the physical viewport and raster dimensions. The memory number from `time -l` is peak RSS including graphics and project data. B00's private-memory criteria and B07's full render/presentation budget require separate measurements.

### Measurements

Native WGPU captures on the Apple M2 at a logical 1280 × 800, with 240 sampled application UI frames per run. The OpenFOAM baseline and production rows use the median of three runs. The larger baseline rows have one run each. Values below reflect the sharpened renderer build used for the second capture.

| Dataset | Baseline p50 / p95 | Sharp p50 / p95 | Peak RSS baseline → sharp |
| --- | --- | --- | --- |
| OpenFOAM channel | 3.20 / 4.02 ms | 1.34 / 1.56 ms | 135.3 → 183.5 MiB |
| 180 × 180 quads | 2.80 / 3.18 ms | 1.18 / 1.82 ms | 162.0 → 180.7 MiB |
| 707 × 707 quads, 999,698 triangles | 2.75 / 3.33 ms | 1.13 / 1.66 ms | 379.3 → 369.3 MiB |

The last mesh keeps the 560 × 400 raster cap. The channel and 180 × 180 mesh consumed more peak RSS with the physical-pixel raster, so loaded memory parity did not hold. The median empty-workbench physical footprint was 33.5 MiB at baseline and 32.7 MiB on this build, below the 150 MiB B00 limit. Both captures opened an absent source to suppress the automatic demo and measure a workbench with no dataset.

A separate native run drove the camera for 240 sampled frames. Application UI p50 / p95 was 55.74 / 64.08 ms for the channel, 80.36 / 96.94 ms for the 180 × 180 mesh, and 482.22 / 553.74 ms for the million-triangle mesh. The million-triangle run exceeds the B07 moving-camera budget before GPU presentation. The frozen baseline capture runner did not drive the camera. These figures therefore establish a missed target in this build, with before-and-after motion parity still unmeasured.
