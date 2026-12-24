# Capability matrix

[Plan](README.md) · [Leads](leads.md) · [Physics build-out](physics.md) · [Evidence](evidence.md) · [Sources](#sources)

This is the list of what "all fronts" means. Each row is a kind of work, not a menu entry. The state is from 24 December 2026.

## How to read it

- **Reference** names the tool to match. "Both" means Ansys and Abaqus.
- **Now** is the [capability level](evidence.md#capability-levels). 0 is absent, 1 runs, 2 is verified, 3 is validated with experiments, 4 matches the reference tool, 5 is ahead of it. `V` means that Isogaze can show results of this kind but cannot produce them. A level holds only for the range that was tested, which is often narrow.
- **First route** and **second route** are the planned sources of an answer. "Bridge" means the commercial solver of the customer. "Own engine" is Isogaze's.
- **Phase** is the phase that has to bring the row to level 2 or more.
- **†** marks a statement about a tool that was not found on the pages read for this plan. It comes from general knowledge of the tool. Phase 12 confirms or corrects each one before work depends on it.

## Summary

| State today | Rows |
| --- | ---: |
| Verified within a tested range (level 2) | 6 |
| Runs, with less proof (level 1) | 10 |
| Can be shown, not solved (`V`) | 2 |
| Absent (level 0) | 89 |
| **Total** | **107** |

No row is at level 3, 4 or 5. The levels of today are a first judgement from the existing tests. Work package 12A audits them against the rules, and some may fall. The agreement of the viewer with VTK covers the operators and meshes in `tools/compare_with_vtk.py`. It does not cover ParaView as a whole.

The matrix is the unit of planning. A row can be split when its parts need different evidence. A row can only be removed by a decision record.

## Structures: analysis types

| Capability | Reference | Now | First route | Second route | Phase |
| --- | --- | :---: | --- | --- | :---: |
| Linear static, one part | Both | 2 | CalculiX | Code_Aster | 14 |
| Linear static, assemblies | Both | 0 | CalculiX | Code_Aster | 14 |
| Large displacement and rotation | Both | 0 | CalculiX | Code_Aster | 14 |
| Natural frequencies and mode shapes | Both | `V` | CalculiX | Code_Aster | 12 |
| Prestressed modes, rotating parts, cyclic symmetry | Both | 0 | CalculiX | Code_Aster | 14 |
| Harmonic response | Both | 0 | CalculiX | Code_Aster | 14 |
| Transient response, modal and direct | Both | 0 | CalculiX | Code_Aster | 14 |
| Random vibration | Both | 0 | Isogaze, from modes | Code_Aster | 14 |
| Response spectrum and seismic | Both | 0 | Code_Aster | Isogaze, from modes | 14 |
| Linear buckling | Both | 0 | CalculiX | Code_Aster | 14 |
| Post-buckling and collapse | Both | 0 | Code_Aster | CalculiX | 14 |
| Limit load and shakedown | Ansys | 0 | Code_Aster | Bridge | 14 |
| Explicit dynamics: drop, crash, blast | Both | 0 | OpenCourant | CalculiX | 17 |
| Sub-models and superelements | Both | 0 | CalculiX | Code_Aster | 14 |
| Bolt preload, joints and connectors | Both | 0 | CalculiX | Code_Aster | 14 |
| Welds, adhesives and gaskets | Both | 0 | Code_Aster | Bridge | 14 |

## Structures: contact, elements and materials

| Capability | Reference | Now | First route | Second route | Phase |
| --- | --- | :---: | --- | --- | :---: |
| Bonded and frictionless contact | Both | 0 | CalculiX | Code_Aster | 14 |
| Friction, large sliding, self contact | Both | 0 | CalculiX | Own engine | 14 |
| Solid elements, linear and quadratic | Both | 2 | CalculiX | Code_Aster | 14 |
| Shells, beams, trusses and membranes | Both | `V` | CalculiX | Code_Aster | 14 |
| Layered composites and their failure | Both | 0 | CalculiX | Code_Aster | 14 |
| Elastic, orthotropic and temperature dependent | Both | 0 | CalculiX | Code_Aster | 14 |
| Metal plasticity and cyclic hardening | Both | 0 | CalculiX | Code_Aster | 14 |
| Rate dependence and creep | Both | 0 | CalculiX | Code_Aster | 14 |
| Rubber, foam and viscoelasticity | Both | 0 | CalculiX | Code_Aster | 14 |
| Damage and failure of ductile metals | Both | 0 | Code_Aster | OpenCourant | 14 |
| Concrete, soil and porous media | Abaqus | 0 | Code_Aster | MFront laws | 14 |
| Shape memory, piezoelectric and other coupled materials | Abaqus | 0 | MFront laws† | Bridge | 17 |
| User material laws | Both | 0 | MFront | CalculiX | 14 |

## Durability and fracture

| Capability | Reference | Now | First route | Second route | Phase |
| --- | --- | :---: | --- | --- | :---: |
| Stress-life and strain-life fatigue | Ansys | 0 | Isogaze | Code_Aster | 14 |
| Multiaxial, weld and vibration fatigue | Ansys | 0 | Isogaze | Code_Aster | 14 |
| Cracks: stress intensity and energy release | Both | 0 | Code_Aster | CalculiX | 14 |
| Crack growth | Both† | 0 | Code_Aster† | CalculiX | 17 |
| Cohesive failure and delamination | Both | 0 | Code_Aster† | Bridge | 17 |
| Wear | Both† | 0 | Isogaze, with contact | Bridge | 17 |

## Heat

| Capability | Reference | Now | First route | Second route | Phase |
| --- | --- | :---: | --- | --- | :---: |
| Conduction, steady and transient | Both | 0 | CalculiX | Code_Aster | 15 |
| Surface radiation and phase change | Both | 0 | OpenFOAM | CalculiX (radiation only) | 15 |
| Thermal stress, one way and two way | Both | 0 | CalculiX | Code_Aster | 14 |
| Fluid and solid together | Ansys | 0 | OpenFOAM | SU2 | 15 |
| Electronics cooling, with fans and boards | Ansys | 0 | OpenFOAM | SU2 (CHT only) | 15 |

## Fluids

| Capability | Reference | Now | First route | Second route | Phase |
| --- | --- | :---: | --- | --- | :---: |
| Laminar flow in ducts | Ansys | 2 | OpenFOAM | SU2 | 15 |
| Laminar flow, general inlets and outlets | Ansys | 0 | OpenFOAM | SU2 | 15 |
| Steady turbulence (RANS) | Ansys | 0 | OpenFOAM | SU2 | 15 |
| Laminar to turbulent transition | Ansys | 0 | SU2 | OpenFOAM | 15 |
| Transient turbulence (DES, LES) | Ansys | 0 | OpenFOAM | SU2 | 15 |
| Compressible, up to supersonic | Ansys | 0 | SU2 | OpenFOAM | 15 |
| Hypersonic and real gas | Ansys | 0 | SU2 | OpenFOAM† | 17 |
| Natural convection | Ansys | 0 | OpenFOAM | SU2 | 15 |
| Rotating machinery | Ansys | 0 | OpenFOAM | SU2 | 15 |
| Free surfaces | Ansys | 0 | OpenFOAM | Own engine | 15 |
| Boiling, cavitation and bubbly flow | Ansys | 0 | OpenFOAM | Bridge | 17 |
| Particles, sprays and erosion | Ansys† | 0 | OpenFOAM | Chrono† | 17 |
| Combustion and reactions | Ansys | 0 | OpenFOAM | Bridge | 17 |
| Porous media and filters | Ansys | 0 | OpenFOAM | Bridge | 15 |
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
| STEP import, one part | All | 2 | OpenCASCADE | Not needed | 13 |
| STEP assemblies with names, colours and tolerances | Ansys | 0 | OpenCASCADE | CAD connector | 13 |
| Repair and simplification | Ansys | 0 | OpenCASCADE | Mesh wrapping | 13 |
| Parametric parts and direct editing | Ansys | 0 | build123d | OpenCASCADE | 13 |
| Fluid volume extraction | Ansys | 0 | OpenCASCADE | Mesh wrapping | 13 |
| Tetrahedra, shells and beams from CAD | Both | 1 | Gmsh | Netgen | 13 |
| Swept and structured hexahedra | Both | 1 | Gmsh | Isogaze | 13 |
| Boundary layers and flow meshes | Ansys | 0 | snappyHexMesh | Gmsh (2D; limited 3D) | 13 |
| Dirty geometry and scans | Ansys | 0 | Mesh wrapping | snappyHexMesh | 13 |
| Meshes that adapt to the solution | Both | 0 | Gmsh with Mmg | OpenFOAM | 13 |

## Results and data

| Capability | Reference | Now | First route | Second route | Phase |
| --- | --- | :---: | --- | --- | :---: |
| Slices, clips, contours, streamlines, probes, charts | ParaView | 2 | Isogaze | VTK, to compare | 16 |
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
| Hand calculations and design codes | Neither | 0 | Isogaze | Not needed | 14 |
| Drawings, tolerances and tolerance chains | CAD systems† | 0 | OpenCASCADE, Isogaze | CAD connector | 20 |
| CNC, 3D printing and sheet metal output | CAM systems† | 0 | Isogaze, open slicers | CAM connector | 20 |
| Parts lists, versions and release | PLM systems† | 0 | Isogaze | PLM connector | 20 |
| Reports with evidence | All | 1 | Isogaze | Not needed | 16 |
| Verification report on every result | None by default† | 2 | Isogaze | Not needed | 12 |
| Agent with scopes, approvals and record | Partly | 1 | Isogaze | Not needed | 12 |

## Known weak points of the open engines

These decide where a bridge or an own engine is needed. Each is a hypothesis until Phase 14 or 15 measures it.

| Area | Concern | How it is settled |
| --- | --- | --- |
| Contact with friction and large sliding | Slow or failing convergence on real assemblies | A set of 50 assemblies, with the share that converges without help |
| Shells and beams in CalculiX | The solver expands them internally into 3D solid elements (`C3D8`/`C3D20` with knot constraints), which affects thin parts and offsets | NAFEMS shell cases and thin-wall buckling, compared with Code_Aster |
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
| CalculiX, GPL 2 | [Overview for version 2.24](https://dhondt.de/ov_calcu.htm), [home page](https://www.dhondt.de/), [CrunchiX 2.24 manual](https://www.dhondt.de/ccx_2.24.pdf) (`*BUCKLE`, `*STATIC, RIKS`, `*PRE-TENSION SECTION`, `*RADIATE`, `*CRACK PROPAGATION`, shell/beam expansion) |
| Code_Aster, GPL | [Product page](https://code-aster.org/en/product/main), [versions](https://code-aster.org/en/product/processus-dev), [documentation](https://code-aster.org/V2/doc/default/en/index.php) (`CALC_MODES`, `MODE_ITER_CYCL`, `DYNA_VIBRA`, `CRIT_STAB`, `STAT_NON_LINE`/`PILOTAGE`, `MACR_ELEM_STAT`, `DEFI_CONTACT`, `DEFI_COMPOSITE`, `ELAS_ORTH`, `ELAS_HYPER`, `CALC_G`, `CALC_FATIGUE`) |
| OpenFOAM, GPL 3 | [Standard solvers](https://www.openfoam.com/documentation/user-guide/a-reference/a.1-standard-solvers), [guide](https://doc.openfoam.com/2606/) (`radiationProperties`, `solidificationMeltingSource`, `kOmegaSSTLM`, `DarcyForchheimer`, `dynamicRefineFvMesh`) |
| SU2, LGPL 2.1 | [Guide to version 8](https://su2code.github.io/docs_v7/Guide-to-v8/), [buoyancy cavity tutorial](https://su2code.github.io/tutorials_files/incompressible_flow/Inc_Laminar_Cavity/), [tutorials](https://su2code.github.io/) (CHT, Langtry-Menter transition; no built-in fan curves or Darcy porous zones) |
| OpenCourant, AGPL | [Announcement](https://opencourant.org/news/announcing-opencourant/), [report on the end of OpenRadioss](https://www.phoronix.com/news/Siemens-Ends-OpenRadioss), [OpenRadioss `/FAIL/JOHNSON` reference](https://2022.help.altair.com/2022.2/hwsolvers/rad/topics/solvers/rad/fail_johnson_starter_r.htm) |
| Palace, Apache 2.0 | [Documentation](https://awslabs.github.io/palace/stable/) |
| Elmer, GPL and LGPL | [Repository](https://github.com/ElmerCSC/elmerfem) |
| Chrono, BSD 3-Clause | [Home page](https://projectchrono.org/) |
| MBDyn, GPL | [Home page](https://www.mbdyn.org/) |
| preCICE, LGPL 3 | [Adapters](https://precice.org/docs/adapters/overview/) |
| Gmsh, GPL 2 or later. Netgen, LGPL 2.1 | [Gmsh](https://gmsh.info/), [Gmsh reference manual](https://gmsh.info/doc/texinfo/gmsh.html) (`Transfinite`, `Extrude`/`Recombine`, 2D `BoundaryLayer` field, Mmg adaptation), [Netgen](https://github.com/ngsolve/netgen) |
| OpenCASCADE, LGPL 2.1 with an exception. build123d, Apache 2.0 | [OpenCASCADE](https://occt3d.com/open-cascade-technology/index.html), [build123d](https://github.com/gumyr/build123d) |
| Dakota, LGPL. OpenMDAO, Apache 2.0 | [Dakota](https://dakota.sandia.gov/), [OpenMDAO](https://openmdao.github.io/) |
| MFront, GPL or CeCILL-A | [TFEL and MFront](https://thelfer.github.io/tfel/web/index.html) |

Vendor pages are marketing texts. They show that a capability is offered, not how well it works.
