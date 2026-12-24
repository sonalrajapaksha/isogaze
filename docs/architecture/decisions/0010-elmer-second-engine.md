# ADR 0010. Elmer as the second solver route

Phase 12 decision. The first comparison is steady conduction on the same mesh and boundary values as CalculiX. The planned connector uses the version 3 case and passes files between separately executed processes.

| Candidate | License | Build effort | Overlap with Phase 12 |
| --- | --- | --- | --- |
| Code_Aster | GPL | Waf with C, C++, Fortran, Python, and prerequisite versions such as MED and MUMPS. The documented container supplies the prerequisite stack | Structural dynamics, buckling, harmonic response, nonlinear displacement, plasticity, steady and transient heat, and thermal stress. Flow needs a separate CFD solver |
| Elmer | GPL for most physical solver modules and LGPL for the solver library | Serial CMake build with C, C++, Fortran and math libraries. The GUI and optional parallel libraries can be left out | Modal analysis, structural and thermal solves, and both laminar and buoyancy-driven flow. Linear buckling, harmonic response and plasticity formulations would each need separate connector and conformance work |
| SU2 | LGPL-2.1 | Meson and Ninja with a C++ compiler and optional MPI or scientific libraries | Compressible and incompressible CFD, steady and transient heat transfer and geometrically nonlinear elasticity. Structural modal, buckling, harmonic and metal plasticity coverage would need additional implementation or evidence |

Build effort is a comparison of the upstream build environments. Overlap describes available or potential physics. Each supported Isogaze combination needs its own evidence.

- [Code_Aster sources and prerequisite installation](https://gitlab.com/codeaster/src) · [License](https://code-aster.org/forum/d/21664-license)
- [Elmer official software documentation](https://docs.csc.fi/apps/elmer/) · [Elmer license policy](https://github.com/ElmerCSC/elmerfem/blob/devel/license_texts/ElmerLicensePolicy.md)
- [SU2 source and build instructions](https://github.com/su2code/SU2) · [SU2 theory](https://su2code.github.io/docs_v7/Theory/)

Select Elmer for the share of both solid and fluid physics one connector could cover and the available serial build. Pin Elmer 9.0 in the [local engine store](../../pipeline/engine-store.md) and keep the exact source and license files with each build. Independent thermal path agreement requires both Elmer and CalculiX to meet the same analytic case tolerance. Engine changes must invalidate the solve result even if the case and mesh are identical.

The [comparison fixture](../../../fixtures/phase12/engine-comparison/README.md) uses a shared two-element slab and a fixed 0.001 K tolerance on its four midplane temperatures.

The Linux Arm64 serial build passed the direct comparison. Both executables returned 350 K at all four midplane nodes.

The version 3 project connector also passed a [64 W conduction slab](../../../fixtures/phase12/engine-comparison/project-conduction/README.md) and a [steady duct](../../../fixtures/phase12/engine-comparison/project-duct/README.md) after changing the engine digest. The slab starts with CalculiX and the duct starts with OpenFOAM. Both use the same offline Elmer installation for the second solve. The duct compares an independently predicted pressure drop on four shared meshes. Integrated outlet flow remains a continuity check.
