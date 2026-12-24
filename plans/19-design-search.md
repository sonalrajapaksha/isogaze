# Phase 19 — Design search and uncertainty

Requires Phases 14 and 15. Gains from Phase 18 but does not wait for it. Use the [leads](../docs/product/full-platform/leads.md) and the [evidence rules](../docs/product/full-platform/evidence.md#error-ranges).

1. Give each reported number an error range from mesh, solver and inputs, by default.
2. Plan the cheapest set of models that can settle a requirement.
3. Search parameters with several goals and limits. Reuse earlier solves as starting points.
4. Add fast learned models with an error limit that can refuse. Solve all finalists in full.
5. Add topology and shape optimisation, and turn the result into an editable part.
6. Add robust design and reliability with Dakota as the second route.
7. Fit uncertain inputs to test data, and judge the fit on tests that were not used.

Exit with B20 and B23. For all three products the search finds a design that an independent engineer prefers to their own from the same working time.
