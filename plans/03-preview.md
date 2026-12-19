# Phase 03 — Developer preview

Requires Phase 02. Use [workspace design](../docs/design/workspace.md), [job states](../docs/runtime/jobs.md) and [viewport](../docs/visualization/viewport.md).

1. Implement the desktop shell, basic docking, opening, a virtualized catalog, typed outline, inspector, job drawer and keyboard navigation. Bind UI commands to real graph state.
2. Display pressure/velocity from OpenFOAM-derived VTK, catalog/search/selection and physical time controls. Render the exact/preview distinction and stale-state behavior.
3. Support slice/contour/threshold/probe, simple plot, exact CSV/figure, minimal save/reopen and headless parity for the same recipe.
4. Build and distribute a clearly scoped developer preview across supported OS. Collect fixture, accessibility and pilot feedback.

Exit with a real open → slice → plot → export sequence, verified outputs and a preview subset of B02/B09/B12, documented commands and limits. Disable unsupported options explicitly and roll back preview packages by withdrawing the candidate.
