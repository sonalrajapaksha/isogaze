# Phase 15 — Fluids and heat

Requires Phase 13. Runs in parallel with Phase 14. Use the [physics build-out](../docs/product/full-platform/physics.md#fluids-and-heat).

1. Solve laminar flow in any closed volume with several inlets, outlets and fans.
2. Add steady turbulence with checked wall spacing.
3. Add heat in fluids and solids together, natural convection and radiation.
4. Connect SU2 as the second route, and use it for compressible flow.
5. Add rotating frames, then moving meshes, for fans and pumps.
6. Add transient turbulence with averages that carry an uncertainty.
7. Add free surfaces and porous media.
8. Choose the model from the flow numbers. Say where the model is weak, and refuse where none fits.

Exit with every flow and heat row of this phase at level 2, and turbulence, heat transfer and rotating flow at level 3. The enclosure and the pump agree with published or measured data within the declared uncertainty, and B19 and B21 pass for flow. Level 4 against Fluent follows when a licence for comparison exists. Stop adding models if the flat plate, backward step and airfoil are not inside their tolerances.
