# CalculiX conduction and thermal stress

Version 3 cases use the CalculiX connector for steady heat, transient heat, and linear thermal stress. The case file supplies constant isotropic thermal properties, a conforming solid mesh, and boundary conditions for temperature, prescribed heat flux, convection, or insulation. Transient heat also needs density, specific heat and an initial temperature. A body heat source is specified as power per unit volume. A positive boundary heat flow enters the solid.

Thermal stress adds constant elastic and expansion properties. It can use a prescribed thermal load or a steady conduction step followed by small-displacement elasticity. The combined route solves heat transfer first, then transfers the resulting nodal temperatures into a separate linear static deck. A transient heat step followed by elasticity is outside this connector's current range.

The report records an energy residual, computed temperatures and the range of supplied material properties. For transient runs it also compares the saved final time with the requested one. A 600 K screen prompts a radiation review. The stress result adds a translational force balance. Requested point stresses on constrained nodes are refused, and comparisons with hand calculations use the expected values and tolerances in the case. Temperature values requested at a transient time need a saved increment.

Prescribed-temperature boundary power is the nodal thermal reaction after removal of applied sources and surface loads at the same nodes. For a transient solve, the constrained heat-capacity rows also contribute to the power needed to enforce the boundary temperature. CalculiX reports the conductive part of the nodal reaction. The connector integrates the product of the constrained and full interpolation functions at the element quadrature points to recover the missing storage term. The energy balance uses the end-of-increment heat input and the change in stored energy over the same saved interval. A requested heat rate can report either the inward or outward direction, cover a stated number of equal symmetry sectors, or be averaged over surface area.

The fixtures use quadratic hexahedra and include a radially heated sector, a convecting slab, prescribed heat flux, a volumetric source, one- and two-sided cooling, and restrained expansion. The input generator writes the predeclared analytic references, mesh and time-step requests, and seeded mistakes. To rerun this set with the built CLI:

```sh
python3 tools/phase12_thermal_cases.py --binary target/debug/isogaze --measurements /tmp/isogaze-thermal-measurements.json
```

A solver run and a fixed-model comparison are distinct from validation of a material or boundary condition in service. [Case model](case-model.md) · [CalculiX 2.23 manual](https://www.dhondt.de/ccx_2.23.pdf)
