# Physics build-out

[Plan](README.md) · [Capability matrix](capability-matrix.md) · [Architecture](architecture.md) · [Evidence](evidence.md)

This page goes through each field: what to build, in which order, what usually goes wrong, and what proves it. Every capability follows the same path.

## The path of one capability

1. Write the problem and at least five reference cases, with tolerances. Hide a third.
2. Extend the case model. Refuse what is not covered.
3. Connect the first engine. Read all results back with units.
4. Add the checks and seed the typical mistakes.
5. Do the mesh and time-step study. Choose defaults from it, and never from the held-out cases.
6. Connect the second route, or record why there is none.
7. Build the screen and the agent knowledge. An engineer who did not build it tries it.
8. Run the held-out cases. Publish the level and the range.

The first capability on this path is natural frequencies. It needs a new step type and new results, but no contact and no nonlinearity, and its exact answers are well known.

## Structures

Order: modes → assemblies with bonded contact → bolts and friction → plasticity and large displacement → shells and beams → buckling → vibration → thermal stress → fatigue → fracture → composites and rubber.

| Block | Build | What usually goes wrong | Proof |
| --- | --- | --- | --- |
| **Modes** | Frequency step, mode shapes, effective mass, prestress | Hidden rigid-body modes, wrong mass units, too coarse for higher modes | Beams, plates and the NAFEMS vibration cases |
| **Assemblies** | Contact found from geometry, bonded by default only when confirmed, several materials | Parts that do not touch, contact found twice, over-constrained edges | Patch test through an interface, press fit, stacked blocks |
| **Bolts** | Preload, contact under the head, simple and detailed bolt models | Preload lost in the next step, bolt load read at the wrong section | Joint diagram, published bolted joints, VDI 2230 worked examples if their terms allow it |
| **Friction and sliding** | Surface contact, automatic step control, stabilisation with a reported energy | Divergence, chatter, stabilisation that carries the load | Hertz contact, sliding block, belt friction, 50 real assemblies |
| **Plasticity** | True stress curves, isotropic and cyclic hardening, unloading | Engineering curve used as true curve, values beyond the last measured point | Thick cylinder, necking bar, cyclic tests |
| **Shells and beams** | Mid-surfaces, thickness, offsets, connection to solids | Wrong offset, locking, stress on the wrong side | NAFEMS shell cases, pinched cylinder, twisted beam |
| **Buckling** | Linear value, then nonlinear path with imperfections | Linear value used alone for a thin shell | Euler column, cylinder in compression with measured knock-down |
| **Vibration** | Harmonic, random, spectrum and transient response | Damping guessed, too few modes | One-mass solutions, published shaker tests |
| **Thermal stress** | Temperature from any thermal solve, mapped with conservation | Wrong reference temperature | Bimetal strip, constrained bar |
| **Fatigue** | Stress and strain life, mean stress, multiaxial, welds, vibration | Peak at a singular corner, surface finish ignored | Published specimens with scatter, weld classes |
| **Fracture** | Crack in a part, stress intensity, energy release, growth | Mesh at the tip, contact of crack faces | Compact tension specimen, edge crack |
| **Composites** | Layers, draping input, first and progressive failure | Layer angle in the wrong system | Laminate theory, open-hole tests |
| **Rubber** | Fits with a stability check, nearly incompressible elements | A fit that is unstable outside the data | Uniaxial, biaxial and shear tests, a seal |

**Getting past convergence.** This is where engineers lose days, so it gets its own subsystem. When a nonlinear solve stops, Isogaze shows the place of the largest remaining force, the contact that changes state, and the element that is about to fold. It then tries repairs in a fixed order, each with a recorded reason: smaller first step, contact settled before the load, better mesh at that place, dynamic start. A repair that changes the physics needs approval. The goal is that 95% of the 50 assemblies solve without help.

**Hand calculations.** Beams, plates, bolts, welds, shafts, bearings, springs, pressure vessels and columns get a calculator with sources and shown steps. They are the first estimate, the check on every solve, and a finished answer when the margin is large. A design code is added only with a licence for its text and a review by someone who works with it.

## Fluids and heat

Order: general laminar flow → boundary layer meshes → steady turbulence → heat in fluids and solids → natural convection → rotating parts → compressible flow → transient turbulence → free surfaces.

| Block | Build | What usually goes wrong | Proof |
| --- | --- | --- | --- |
| **Flow volumes** | Fluid region from an assembly, openings, leaks | A small gap floods the whole model | Shared set of enclosures and housings |
| **Boundary layers** | Wall spacing from the flow, checked after the solve | Layers collapse at corners, spacing between the two wall methods | Flat plate friction |
| **Turbulence** | k-omega SST first, wall functions and resolved walls, transition later | Wrong inlet values, domain too small, steady solver on unsteady flow | Flat plate, backward step, airfoil, pipe friction |
| **Heat** | Conduction with flow, fans, thin layers, radiation | Contact resistance forgotten, steady state not reached | Heated pipe, finned sink, measured enclosure |
| **Rotation** | Rotating frame, then moving mesh | Interface not conserving mass | Published fan and pump curves |
| **Compressible** | SU2 and OpenFOAM | Shock on a coarse mesh, reflecting outlet | Nozzle, wedge, transonic airfoil |
| **Transient** | Averages with an uncertainty, enough time | Average taken during start-up | Cylinder, mixing layer, cavity |
| **Free surface** | Volume of fluid | Time step, false currents from surface tension | Dam break, sloshing tank |
| **Later** | Boiling, cavitation, particles, combustion, noise | Models tuned to one experiment | At level 3 only within the tested range |

**The right model for the flow.** Isogaze estimates the Reynolds, Mach, Rayleigh and Biot numbers from the case. It proposes the model, and says where the model is known to be weak, for example separated flow with a steady turbulence model. It also says when no available model is good enough.

**Outlets and leaks.** The solve stops early when a monitored value cannot settle, instead of using all iterations. The report shows whether the flow is steady.

## Coupled physics, motion and impact

| Block | Build | Proof |
| --- | --- | --- |
| Thermal and pressure loads on structures | One way, conserving map between meshes | Heated plate, wing load, exact mapping of linear fields |
| Fluid and structure, two way | preCICE with OpenFOAM and CalculiX | Published flexible flap benchmark |
| Mechanisms | Chrono: joints, motors, springs, contact, friction. Loads go to the structure solve | Slider crank, four-bar linkage, gear pair |
| Flexible parts in mechanisms | Reduced models from the modes of the part | Rotating beam |
| Impact | OpenCourant after its own test suite passes from a clean build | Taylor bar, tube crushing, measured drop test |
| Acoustics | Elmer or Code_Aster, after a test of both | Plane wave tube, vibrating plate |
| Magnetics and motors | Elmer. Losses go to the thermal model | Published TEAM problems |
| Radio frequency | Palace | Patch antenna, cavity filter |
| Batteries | Heat and swelling first. Cell chemistry only through published models | Measured cell heating |
| Welding and additive manufacture | Code_Aster, thermal then mechanical | Measured distortion |

Fields without a good open engine go through the bridge. The matrix shows it, and Isogaze does not pretend otherwise.

## Materials

The best solver gives a wrong answer with a wrong material, so this starts in Phase 12. See [Materials library and provenance](../../pipeline/materials.md).

- Each value has a source, a condition such as heat treatment, thickness and temperature, a scatter and a rank: measured by the customer, standard, supplier sheet, estimate.
- Only data that may be redistributed ships with Isogaze. Other sources are linked or entered by the customer.
- Fits of curves show the points, the error and the valid range. Use outside the range raises a warning in the report.
- MFront gives one law to several engines. Its site lists interfaces for Code_Aster, CalculiX, Abaqus and Ansys. This keeps a second opinion fair.
- For strength claims the default is a lower bound, never a typical value.

## Results

ParaView parity is measured against the filters that the pilot engineers use, not against a count.

| Block | Build |
| --- | --- |
| Engineering quantities | Principal and signed stress, linearised stress through a wall, forces through any cut, bolt loads, wall shear, heat transfer, pressure loss between sections, lift and drag, swirl and vortex cores |
| Formats | All VTK types including polyhedra and arbitrary order, full Exodus, CGNS and EnSight, Fluent and LS-DYNA results |
| Views | Tensors, surface flow lines, volume drawing on unstructured meshes, many views side by side |
| Comparison | Two or more designs on different meshes, difference with mapping error, all metrics in one table |
| Questions in words | "Where does it fail first, and why?" The agent answers with a picture, a number and its error range, through typed tools |
| Findings | Peaks, singular points, recirculation, modes near an excitation, odd elements. Each can be confirmed or dismissed |
| Scripts | Import of common ParaView Python steps, with a list of what was not translated |

## Design search

1. **Goal.** Requirements become limits, and one or more quantities become objectives.
2. **Freedom.** The engineer marks what may change. Manufacturing rules limit it.
3. **Search.** Cheap models cover the space, and full solves go where they are most useful.
4. **Shape.** Topology optimisation gives a proposal. It is turned into a parametric part that a workshop can make, because a rough lump is not a design.
5. **Finalists.** Each gets full solves, error ranges and a second opinion.
6. **Choice.** The engineer sees trade-offs such as mass against life, and why each candidate was dropped.

A learned model never supports a claim. It decides where to look. It must also say when a design is unlike anything it was trained on.

## From design to part

| Block | Build | Proof |
| --- | --- | --- |
| Drawings | Views, sections, dimensions, ISO and ASME tolerances, notes. Linked to the model | A workshop makes the part from the drawing without a question |
| Tolerance chains | Worst case and statistical, along the assembly | Exact cases, one measured assembly |
| Manufacturing checks | Tool access, wall thickness, radii, overhangs, bends | Review by a machinist and a printing service |
| Files | STEP AP242, 3MF, DXF. G-code through established open tools, always simulated first | Parts made on real machines |
| Cost | Material, machine time and set-ups, with a range | Compared with real quotes |
| Release | Parts list, versions, approvals, change notes | The three products of the plan |
| Tests | Test plan from the claims, import of measurements, comparison with prediction | Loaded bracket, heated enclosure |

Isogaze never sends a program to a machine. A person does that.
