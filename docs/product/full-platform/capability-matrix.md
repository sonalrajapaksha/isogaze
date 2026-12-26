# Capability matrix

[Plan](README.md) · [Leads](leads.md) · [Physics build-out](physics.md) · [Evidence](evidence.md) · [Audit sources](capability-sources.md) · [Sources](#sources)

This is the list of what "all fronts" means. Each row is a kind of work, not a menu entry. The structure and durability grades were checked on 26 December 2026. Other sections retain their previous dates.

## How to read it

- **Reference** names the tool to match. "Both" means Ansys and Abaqus.
- **Now** is the [capability level](evidence.md#capability-levels). 0 is absent, 1 runs, 2 is verified, 3 is validated with experiments, 4 matches the reference tool, 5 is ahead of it. `V` means that Isogaze can show results of this kind but cannot produce them. A level holds only for the range that was tested, which is often narrow.
- **First route** and **second route** are the planned sources of an answer. "Bridge" means the commercial solver of the customer. "Own engine" is Isogaze's.
- **Phase** is the phase that has to bring the row to level 2 or more.
- **†** marks a statement about a tool that was not found on the pages read for this plan. It comes from general knowledge of the tool. Phase 12 confirms or corrects each one before work depends on it.

## Summary

| State today | Rows |
| --- | ---: |
| Verified within a tested range (level 2) | 28 |
| Runs, with less proof (level 1) | 18 |
| Can be shown, not solved (`V`) | 0 |
| Absent (level 0) | 61 |
| **Total** | **107** |

No row is at level 3, 4 or 5. Work package 12A checked the first levels against the rules on 24 December 2026. The [audit](#audit-of-the-first-levels) says what changed. The agreement of the viewer with VTK covers the operators and meshes in `tools/compare_with_vtk.py`. It does not cover ParaView as a whole.

The matrix is the unit of planning. A row can be split when its parts need different evidence. A row can only be removed by a decision record.

## Audit of the first levels

This historical table records the December 24 audit. The current grades for structures appear below. Six rows were at level 2 by judgement. A row is now at level 2 only if the [registry](../../pipeline/capabilities.md) computes that level from stored cases. One of the six stays.

| Row | Before | At the audit | Reason |
| --- | :---: | :---: | --- |
| Linear static, one part | 2 | 2 | Only for the mean deflection of clamped rectangular beams with a force across the free end, on quadratic tetrahedra: length to height 6 to 40, width to height 0.5 to 4, Poisson ratio 0.1 to 0.45. Five cases agree with three-dimensional elasticity within 0.3%. A beam with length to height 5 fails its mesh study and lies outside the range |
| Solid elements, linear and quadratic | 2 | 1 | Only quadratic tetrahedra have stored cases, and only for the deflection of a beam. Linear elements have none, and neither has stress |
| Laminar flow in ducts | 2 | 1 | The pressure drop of six pipes on swept prisms is within its tolerance, but both mesh studies on swept prisms fail to show second order, a square duct is 1.2% off against a tolerance of 1%, and pipes on tetrahedra cannot be told from bends |
| STEP import, one part | 2 | 1 | Two parts are read in the tests. There are no reference cases with a tolerance and no seeded mistakes |
| Slices, clips, contours, streamlines, probes, charts | 2 | 1 | The results agree with VTK on many meshes, but there are no stored cases in the registry and no seeded mistakes |
| Verification report on every result | 2 | 1 | B16 tests every check with a clean case and a seeded defect. The registry has no cases for it |

The last three rows work as before. The registry has no way yet to hold evidence for work without a solver, so their proof is not counted.

What the two solver capabilities do not show:

- The deflection of the beam is proven. The stress at the clamped edge is not, because it has no finite exact value there.
- Brackets, holes, several loads and every other solid are at level 1. So are bends and ducts with a changing section.
- Version 1 cases with wedge or linear brick meshes have no stored cases and are at level 1.
- No held-out case has run yet. The coordinator of Phase 12 runs them at the end.

### Rows raised by the registry

On the evening of 24 December 2026 the registry computed level 2 for nine more rows. All of them come from stored version 3 cases. The level holds for one type of quantity and for the shapes, loads and supports of the cases, and not for the whole row.

| Row | At the audit | Proven quantity | Not proven |
| --- | :---: | --- | --- |
| Large displacement and rotation | 2 | Displacement of clamped blocks | Stress, other shapes |
| Natural frequencies and mode shapes | 2 | Frequencies of blocks and round bars | Mode shapes |
| Harmonic response | 2 | Response amplitude of blocks | Stress, other shapes |
| Linear buckling | 2 | Buckling factor of columns, a tube and a plate | Shells and assemblies |
| Metal plasticity and cyclic hardening | 2 | Stress with isotropic hardening | Cyclic loads, kinematic hardening, plastic strain (four cases) |
| Conduction, steady and transient | 2 | Temperature in both, and heat flow in steady conduction | Heat flux |
| Thermal stress, one way and two way | 2 | Stress, one way | Two way, displacement (three cases) |
| Natural convection | 2 | Mean Nusselt number of square air cavities at Rayleigh numbers of 1000 to 1,000,000 | Tall slots, water |
| Laminar flow, general inlets and outlets | 2 | Pressure drop in straight rectangular ducts with a developed inlet | Round pipes on a wedge mesh, whose only case fails on its reference. Annuli, moving walls and crosses each pass one case |
| Linear static, assemblies | 2 | Displacement of blocks and beams of two bonded materials, with meshes that do not match. Added on 26 December 2026 | Stress (one case), curved bonds |
| Bonded and frictionless contact | 2 | Contact pressure and displacement of pressed blocks, press fits and rollers. Added on 26 December 2026 | Meshes of tetrahedra, more than two parts |
| Friction, large sliding, self contact | 2 | Contact force of sliding blocks, a belt, a shaft in a press fit and a slit that closes. Added on 26 December 2026 | Contact pressure and displacement, meshes of tetrahedra |
| Bolt preload, joints and connectors | 2 | Bolt force of simple and solid bolts, also in later steps and in an opened joint. Added on 26 December 2026 | Forces and movements of joints (one case each for the hinge, the slider and the rigid link), meshes of tetrahedra |

The range of a capability is shared by all its cases, so it admits some combinations that no case resembles. The registry page describes this [known limit](../../pipeline/capabilities.md#known-limit-one-range-for-all-shapes).

## Structures: analysis types

| Capability | Reference | Now | First route | Second route | Phase |
| --- | --- | :---: | --- | --- | :---: |
| Linear static, one part | Both | 2 | CalculiX | Code_Aster | 14 |
| Linear static, assemblies | Both | 2 | CalculiX | Code_Aster | 14 |
| Large displacement and rotation | Both | 2 | CalculiX | Code_Aster | 14 |
| Natural frequencies and mode shapes | Both | 2 | CalculiX | Code_Aster | 12 |
| Prestressed modes, rotating parts, cyclic symmetry | Both | 2 | CalculiX | Code_Aster† | 14 |
| Harmonic response | Both† | 2 | CalculiX | Code_Aster | 14 |
| Transient response, modal and direct | Both | 2 | CalculiX | Code_Aster | 14 |
| Random vibration | Both | 2 | Isogaze, from modes | Code_Aster | 14 |
| Response spectrum and seismic | Both | 2 | Code_Aster | Isogaze, from modes | 14 |
| Linear buckling | Both† | 2 | CalculiX | Code_Aster | 14 |
| Post-buckling and collapse | Both† | 1 | Code_Aster | CalculiX† | 14 |
| Limit load and shakedown | Ansys† | 2 | Code_Aster | Bridge | 14 |
| Explicit dynamics: drop, crash, blast | Both | 0 | OpenCourant | CalculiX | 17 |
| Sub-models and superelements | Both† | 0 | CalculiX | Code_Aster | 14 |
| Bolt preload, joints and connectors | Both† | 2 | CalculiX | Code_Aster | 14 |
| Welds, adhesives and gaskets | Both | 2 | Code_Aster | Bridge | 14 |

## Structures: contact, elements and materials

| Capability | Reference | Now | First route | Second route | Phase |
| --- | --- | :---: | --- | --- | :---: |
| Bonded and frictionless contact | Both | 2 | CalculiX | Code_Aster | 14 |
| Friction, large sliding, self contact | Both | 2 | CalculiX | Own engine | 14 |
| Solid elements, linear and quadratic | Both | 2 | CalculiX | Code_Aster | 14 |
| Shells, beams, trusses and membranes | Both | 2 | CalculiX | Code_Aster | 14 |
| Layered composites and their failure | Both | 1 | CalculiX | Code_Aster | 14 |
| Elastic, orthotropic and temperature dependent | Both | 2 | CalculiX | Code_Aster | 14 |
| Metal plasticity and cyclic hardening | Both | 2 | CalculiX | Code_Aster | 14 |
| Rate dependence and creep | Both† | 1 | CalculiX | Code_Aster | 14 |
| Rubber, foam and viscoelasticity | Both | 1 | CalculiX | Code_Aster | 14 |
| Damage and failure of ductile metals | Both | 2 | Code_Aster | OpenCourant | 14 |
| Concrete, soil and porous media | Abaqus | 2 | Code_Aster | MFront laws | 14 |
| Shape memory, piezoelectric and other coupled materials | Abaqus | 0 | MFront laws† | Bridge | 17 |
| User material laws | Both | 0 | MFront | CalculiX | 14 |

## Durability and fracture

| Capability | Reference | Now | First route | Second route | Phase |
| --- | --- | :---: | --- | --- | :---: |
| Stress-life and strain-life fatigue | Ansys | 2 | Isogaze | Code_Aster | 14 |
| Multiaxial, weld and vibration fatigue | Ansys† | 2 | Isogaze | Code_Aster | 14 |
| Cracks: stress intensity and energy release | Both | 2 | Code_Aster | CalculiX† | 14 |
| Crack growth | Both† | 0 | Code_Aster† | CalculiX | 17 |
| Cohesive failure and delamination | Both | 0 | Code_Aster† | Bridge | 17 |
| Wear | Both† | 0 | Isogaze, with contact | Bridge | 17 |


### Structure and durability evidence limits

The grades above apply only to the quantities listed below. Read the levels with `isogaze capability list --cases fixtures/capabilities`. Run `python3 tools/check_specs.py --registry-cli target/debug/isogaze` after building the CLI to check the claims against that list. A shared claim requires every listed ID to reach its grade. Beam-to-solid joints (`section-solid-joints`) remain at level 1. They do not establish sub-models or superelements.

| Matrix row | Registry IDs | Tested range and exclusions |
| --- | --- | --- |
| Linear static, one part | `linear-static-solid` | Mean tip deflection of clamped beams. Excludes clamp stress. |
| Linear static, assemblies | `linear-static-assembly` | Displacement across bonded parts. Excludes general assembly stress. |
| Large displacement and rotation | `large-displacement` | Displacement of clamped blocks. Other shapes and stress remain open. |
| Natural frequencies and mode shapes | `natural-frequencies` | Frequencies of blocks and bars. Shape correlation remains open. |
| Prestressed modes, rotating parts, cyclic symmetry | `prestressed-modes` | Frequency of loaded strips, rotating blades and a torsion sector. Excludes general cyclic assemblies. |
| Harmonic response | `harmonic-response` | Displacement amplitude on bars and blocks. Excludes harmonic stress. |
| Transient response, modal and direct | `transient-response` | Peak axial displacement of step-loaded bars. One direct case. The other four use modes. |
| Random vibration | `random-vibration` | Bar displacement under white base noise. Excludes general cross spectra. |
| Response spectrum and seismic | `response-spectrum` | Bar displacement with SRSS or CQC. Excludes seismic qualification. |
| Linear buckling | `linear-buckling` | Buckling factors of columns, a tube and a plate. Excludes assemblies. |
| Post-buckling and collapse | `imperfect-collapse` | First load peak of shallow two-bar arches. The mesh study is incomplete. |
| Limit load and shakedown | `limit-pressure` | Plane strain cylinders under internal pressure. Bore stress converges. Plate collapse remains open. |
| Bolt preload, joints and connectors | `bolted-joints` | Bolt force under preload and subsequent loads. Individual connector examples lack five references each. |
| Welds, adhesives and gaskets | `joint-traction` | Section-mean traction checks for welds, adhesive bonds and gaskets. Excludes residual welding stress, progressive debonding and contact leakage. |
| Bonded and frictionless contact | `bonded-frictionless-contact` | Pressure and displacement in two-part tests. Excludes arbitrary assemblies. |
| Friction, large sliding, self contact | `friction-contact` | Contact force for sliding blocks, shaft withdrawal, belt wrap and slit closure. Excludes local slip fields. |
| Solid elements, linear and quadratic | `solid-elements` | Solid patch and beam displacement on both orders. Excludes stresses at singular supports. |
| Shells, beams, trusses and membranes | `reduced-sections` | Axial extension and selected beam and shell deflections. Excludes general stresses and section-to-solid transfer. |
| Layered composites and their failure | `layered-composites` | Cross-ply axial extension. Graded traction passes on the refined mesh. Progressive failure remains open. |
| Elastic, orthotropic and temperature dependent | `orthotropic-thermal-elasticity` | Displacement in oriented solids and bars with tabulated stiffness. Excludes general temperature histories. |
| Metal plasticity and cyclic hardening | `metal-plasticity` | Stress in monotonic loading. Cyclic hardening misses its unload reference. |
| Rate dependence and creep | `creep-and-rate-dependence` | Linear viscous Norton bar only. The other creep cases lack a passing study. |
| Rubber, foam and viscoelasticity | `rubber-foam-viscoelastic` | Selected rubber stretches only. Foam and relaxation have failing cases. |
| Damage and failure of ductile metals | `ductile-growth` | Endpoint void index in monotone tension. Excludes damage evolution and element deletion. |
| Concrete, soil and porous media | `concrete-strength` `soil-strength` `porous-strength` | Elastic concrete onset, drained friction and prescribed pore pressure. Excludes cracking after onset, plastic flow and pore transport. |
| User material laws | `user-material-laws` | Parser refusals only. No user law has completed a reference solve. |
| Stress-life and strain-life fatigue | `fatigue-life` | Uniaxial stress-life and two rounded rims. General strain histories remain open. |
| Multiaxial, weld and vibration fatigue | `fatigue-advanced` | Weld class stress-range life only. Excludes general multiaxial and vibration fatigue. |
| Cracks: stress intensity and energy release | `crack-opening` | Opening-mode intensity for centre, edge and compact specimens. Energy checks lack a separate convergence study. |

## Heat

| Capability | Reference | Now | First route | Second route | Phase |
| --- | --- | :---: | --- | --- | :---: |
| Conduction, steady and transient | Both | 2 | CalculiX | Code_Aster | 15 |
| Surface radiation and phase change | Both† | 0 | OpenFOAM | CalculiX (radiation only) | 15 |
| Thermal stress, one way and two way | Both | 2 | CalculiX | Code_Aster | 14 |
| Fluid and solid together | Ansys | 0 | OpenFOAM | SU2 | 15 |
| Electronics cooling, with fans and boards | Ansys | 0 | OpenFOAM | SU2 (CHT only) | 15 |

## Fluids

| Capability | Reference | Now | First route | Second route | Phase |
| --- | --- | :---: | --- | --- | :---: |
| Laminar flow in ducts | Ansys | 1 | OpenFOAM | SU2 | 15 |
| Laminar flow, general inlets and outlets | Ansys | 2 | OpenFOAM | SU2 | 15 |
| Steady turbulence (RANS) | Ansys | 0 | OpenFOAM | SU2 | 15 |
| Laminar to turbulent transition | Ansys | 0 | SU2 | OpenFOAM | 15 |
| Transient turbulence (DES, LES) | Ansys | 0 | OpenFOAM | SU2 | 15 |
| Compressible, up to supersonic | Ansys | 0 | SU2 | OpenFOAM | 15 |
| Hypersonic and real gas | Ansys | 0 | SU2 | OpenFOAM† | 17 |
| Natural convection | Ansys† | 2 | OpenFOAM | SU2 | 15 |
| Rotating machinery | Ansys | 0 | OpenFOAM | SU2 | 15 |
| Free surfaces | Ansys | 0 | OpenFOAM | Own engine | 15 |
| Boiling, cavitation and bubbly flow | Ansys | 0 | OpenFOAM | Bridge | 17 |
| Particles, sprays and erosion | Ansys† | 0 | OpenFOAM | Chrono† | 17 |
| Combustion and reactions | Ansys | 0 | OpenFOAM | Bridge | 17 |
| Porous media and filters | Ansys† | 0 | OpenFOAM | Bridge | 15 |
| Non-Newtonian flow and polymers | Ansys† | 0 | OpenFOAM† | Bridge | 17 |
| Moving and overlapping meshes | Ansys† | 0 | OpenFOAM | SU2† | 17 |
| Noise from flow | Ansys | 0 | OpenFOAM† | SU2† | 17 |

## Coupled physics, motion and electromagnetics

| Capability | Reference | Now | First route | Second route | Phase |
| --- | --- | :---: | --- | --- | :---: |
| Fluid and structure, one way and two way | Both | 0 | preCICE, OpenFOAM, CalculiX | preCICE, SU2, Code_Aster | 17 |
| Acoustics and vibroacoustics | Both | 0 | Elmer† | Code_Aster† | 17 |
| Mechanisms with rigid parts | Ansys | 0 | Chrono | MBDyn | 17 |
| Mechanisms with flexible parts | Ansys | 0 | Chrono | MBDyn | 17 |
| Granular material | Both | 0 | Chrono | Bridge | 17 |
| Electrostatics and current flow | Both† | 0 | Palace | Elmer | 17 |
| Magnetics, motors and induction heating | Ansys | 0 | Elmer† | CalculiX | 17 |
| Radio frequency and antennas | Ansys | 0 | Palace | Bridge | 17 |
| Batteries: heat and swelling | Both | 0 | OpenFOAM, CalculiX | Bridge | 17 |
| Control systems and system models (FMI) | Ansys | 0 | Isogaze | Chrono† | 17 |

## Manufacturing processes

| Capability | Reference | Now | First route | Second route | Phase |
| --- | --- | :---: | --- | --- | :---: |
| Welding and additive manufacture: distortion | Ansys | 0 | Code_Aster | CalculiX† | 17 |
| Metal forming | Both† | 0 | OpenCourant† | Bridge | 17 |
| Casting and moulding | Neither, special tools† | 0 | OpenFOAM† | Bridge | 17 |

## Geometry and meshing

| Capability | Reference | Now | First route | Second route | Phase |
| --- | --- | :---: | --- | --- | :---: |
| STEP import, one part | All | 1 | OpenCASCADE | Not needed | 13 |
| STEP assemblies with names, colours and tolerances | Ansys† | 0 | OpenCASCADE | CAD connector | 13 |
| Repair and simplification | Ansys | 0 | OpenCASCADE | Mesh wrapping | 13 |
| Parametric parts and direct editing | Ansys† | 0 | build123d | OpenCASCADE | 13 |
| Fluid volume extraction | Ansys | 0 | OpenCASCADE | Mesh wrapping | 13 |
| Tetrahedra, shells and beams from CAD | Both | 1 | Gmsh | Netgen | 13 |
| Swept and structured hexahedra | Both† | 1 | Gmsh | Isogaze | 13 |
| Boundary layers and flow meshes | Ansys | 0 | snappyHexMesh | Gmsh† | 13 |
| Dirty geometry and scans | Ansys | 0 | Mesh wrapping | snappyHexMesh | 13 |
| Meshes that adapt to the solution | Both† | 0 | Gmsh with Mmg | OpenFOAM | 13 |

## Results and data

| Capability | Reference | Now | First route | Second route | Phase |
| --- | --- | :---: | --- | --- | :---: |
| Slices, clips, contours, streamlines, probes, charts | ParaView | 1 | Isogaze | VTK, to compare | 16 |
| Tensor views, principal stress paths, linearised stress | All† | 0 | Isogaze | VTK, to compare | 16 |
| Vortices, forces, turbulence and wall quantities | ParaView† | 1 | Isogaze | VTK, to compare | 16 |
| Volume drawing and movies | ParaView | 1 | Isogaze | VTK, to compare | 16 |
| Ray tracing | ParaView | 0 | Isogaze | VTK, to compare | 16 |
| Quantitative comparison of runs | ParaView† | 1 | Isogaze | VTK, to compare | 16 |
| All common result formats, in full | ParaView | 1 | Isogaze | VTK adapter | 16 |
| Ansys and Abaqus result files | Ansys, Abaqus | 0 | Vendor readers with licence | Exchange formats | 16 |
| Billions of cells, on a cluster | ParaView | 0 | Isogaze workers | VTK workers | 18 |
| Analysis while the solver runs | ParaView | 0 | Isogaze | Catalyst | 18 |
| Scripts, macros and extensions | All | 1 | Isogaze | Not needed | 16 |

## Design and scale

| Capability | Reference | Now | First route | Second route | Phase |
| --- | --- | :---: | --- | --- | :---: |
| Parameter studies and sensitivities | Ansys | 1 | Isogaze | Dakota | 19 |
| Shape and topology optimisation | Both | 0 | Isogaze, CalculiX | OpenFOAM, SU2 | 19 |
| Robust design and reliability | Ansys | 0 | Dakota | Isogaze | 19 |
| Fast learned models with error limits | Ansys | 0 | Isogaze | Dakota | 19 |
| Fitting models to tests | Ansys | 0 | Dakota | Isogaze | 19 |
| Many cores and computers | All | 0 | Engines with MPI | Isogaze scheduler | 18 |
| Graphics card solving | Ansys | 0 | Own engine | SU2, Palace | 18 |

## Data, release and assurance

| Capability | Reference | Now | First route | Second route | Phase |
| --- | --- | :---: | --- | --- | :---: |
| Material database with sources | Ansys | 0 | Isogaze | Customer data | 12 |
| Standard parts: bolts, bearings, profiles | None in one place† | 0 | Isogaze | Supplier data | 20 |
| Hand calculations and design codes | Neither† | 0 | Isogaze | Not needed | 14 |
| Drawings, tolerances and tolerance chains | CAD systems† | 0 | OpenCASCADE, Isogaze | CAD connector | 20 |
| CNC, 3D printing and sheet metal output | CAM systems† | 0 | Isogaze, open slicers | CAM connector | 20 |
| Parts lists, versions and release | PLM systems† | 0 | Isogaze | PLM connector | 20 |
| Reports with evidence | All | 1 | Isogaze | Not needed | 16 |
| Verification report on every result | None by default† | 1 | Isogaze | Not needed | 12 |
| Agent with scopes, approvals and record | Partly | 1 | Isogaze | Not needed | 12 |

## Known weak points of the open engines

These decide where a bridge or an own engine is needed. Each is a hypothesis until Phase 14 or 15 measures it.

| Area | Concern | How it is settled |
| --- | --- | --- |
| Contact with friction and large sliding | Slow or failing convergence on real assemblies | A set of 50 assemblies, with the share that converges without help |
| Shells and beams in CalculiX | The solver treats them through solid elements†, which affects thin parts and offsets | NAFEMS shell cases and thin-wall buckling, compared with Code_Aster |
| Automatic boundary layer meshes | Layers collapse at corners | Coverage and wall spacing on the shared CAD set |
| Explicit dynamics | One fork, very young, after the end of OpenRadioss | Build from source, run its own tests, then decide |
| Radio frequency | Palace is at version 0.20 | Published antenna and filter cases |
| Special processes | No complete open engine for casting, moulding or forming† | Bridge first |

## Sources

Read on 24 December 2026. The pages on random response, OpenCourant and the end of OpenRadioss were seen in search results and not read in full.

| Subject | Pages |
| --- | --- |
| Abaqus | [Standard](https://www.3ds.com/products/simulia/abaqus/standard), [Explicit](https://www.3ds.com/products/simulia/abaqus/explicit), [Multiphysics](https://www.3ds.com/products/simulia/abaqus/multiphysics), [random response](https://ceae-server.colorado.edu/v2016/books/usb/pt03ch06s03at16.html) |
| Ansys | [Mechanical](https://ansys.synopsys.com/products/structures/ansys-mechanical), [Fluent](https://ansys.synopsys.com/products/fluids/ansys-fluent), [Motion](https://ansys.synopsys.com/products/structures/ansys-motion), [Electronics](https://ansys.synopsys.com/products/electronics), [optiSLang](https://ansys.synopsys.com/products/connect/ansys-optislang), [Additive](https://ansys.synopsys.com/products/additive), [Materials](https://ansys.synopsys.com/products/materials) |
| ParaView | [Features](https://www.paraview.org/features/), [parallel use](https://docs.paraview.org/en/latest/ReferenceManual/parallelDataVisualization.html), [6.1.0 notes](https://www.kitware.com/paraview-6-1-0-release-notes/) |
| CalculiX, GPL 2 | [Overview for version 2.24](https://dhondt.de/ov_calcu.htm), [home page](https://www.dhondt.de/) |
| Code_Aster, GPL | [Product page](https://code-aster.org/en/product/main), [versions](https://code-aster.org/en/product/processus-dev), [DocAster U4 manuals](capability-sources.md) |
| OpenFOAM, GPL 3 | [Standard solvers](https://www.openfoam.com/documentation/user-guide/a-reference/a.1-standard-solvers), [guide](https://doc.openfoam.com/2606/), [API class references](capability-sources.md) |
| SU2, LGPL 2.1 | [Guide to version 8](https://su2code.github.io/docs_v7/Guide-to-v8/), [buoyancy cavity tutorial](https://su2code.github.io/tutorials/Inc_Laminar_Cavity/), [static CHT tutorial](https://su2code.github.io/tutorials/Static_CHT/), [tutorials](https://su2code.github.io/tutorials/home/) |
| OpenCourant, AGPL | [Announcement](https://opencourant.org/news/announcing-opencourant/), [report on the end of OpenRadioss](https://www.phoronix.com/news/Siemens-Ends-OpenRadioss), [OpenRadioss `/FAIL/JOHNSON` reference](https://2022.help.altair.com/2022.2/hwsolvers/rad/topics/solvers/rad/fail_johnson_starter_r.htm) |
| Palace, Apache 2.0 | [Documentation](https://awslabs.github.io/palace/stable/) |
| Elmer, GPL and LGPL | [Repository](https://github.com/ElmerCSC/elmerfem) |
| Chrono, BSD 3-Clause | [Home page](https://projectchrono.org/) |
| MBDyn, GPL | [Home page](https://www.mbdyn.org/) |
| preCICE, LGPL 3 | [Adapters](https://precice.org/docs/adapters/overview/) |
| Gmsh, GPL 2 or later. Netgen, LGPL 2.1 | [Gmsh](https://gmsh.info/), [Gmsh reference manual](https://gmsh.info/doc/texinfo/gmsh.html), [Netgen](https://github.com/ngsolve/netgen) |
| OpenCASCADE, LGPL 2.1 with an exception. build123d, Apache 2.0 | [OpenCASCADE](https://occt3d.com/open-cascade-technology/index.html), [build123d](https://github.com/gumyr/build123d) |
| Dakota, LGPL. OpenMDAO, Apache 2.0 | [Dakota](https://dakota.sandia.gov/), [OpenMDAO](https://openmdao.github.io/) |
| MFront, GPL or CeCILL-A | [TFEL and MFront](https://thelfer.github.io/tfel/web/index.html) |

Vendor pages are marketing texts. They show that a capability is offered, not how well it works.
