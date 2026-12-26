# Reduced static sections

Use a version 3 body with a section. Dimensions are in metres. The shell offset is the signed distance of the mesh reference surface from the middle, divided by thickness. Positive follows the right-hand normal of the mesh connectivity. A fully fixed selection restrains rotations on shells and beams. Partial supports restrain translations only.

| kind | inputs | element |
| --- | --- | --- |
| shell | thickness_m, optional offset from −0.5 to 0.5 | S3 or S4 |
| membrane | thickness_m | M3D3 or M3D4 |
| beam | size_m as two dimensions, direction as the first cross-section axis | B31 |
| truss | area_m2 | T3D2 |

Use GeometryDocument::mid_surface with opposing STEP faces or reduce_block with a size plan. Pass the mesh, parsed case and named zero-based node lists to Docker::solve_reduced with a staging directory, solve limits and cancellation token. ReducedMesh::static_deck exposes the same input for inspection. Use a point, edge or face node list. Each surface_force is a total force in newtons distributed equally among the selected nodes. This describes equal nodal forces and does not integrate a uniform traction on unequal tributary areas.

The result uses original node order and zero-based element indices. Integration point numbers retain CalculiX numbering. CalculiX expands shells and beams internally. Integration stresses are raw global tensor values in the solver order. A Gauss point is inside the section. Do not label it as an outer fibre. Nodal forces include applied forces. Use unloaded restrained nodes to inspect reactions.

Known limit: one small-displacement elastic static step. The reduced route is a Rust API and has no stored capability evidence yet. The ordinary volume route refuses a section to prevent an accidental solid solve.

## STEP command

Run `isogaze geometry shell part.step case.json` to list the source face ids and normals. Repeat with `--skins 'outer,inner' --out result.json` using the two ids from that source. Separate additional pairs with a semicolon. The first face defines the positive direction. Use `x_min`, `x_max` and the corresponding y and z names for the extreme node sets of the mid-surface in metres. A constant coordinate has no selectable extremes. This command uses the CAD display triangulation, which can be very coarse even on a large plane. Check refinement before using a peak stress.

## Axial references

Run `isogaze capability check reduced-sections`. The patch inputs use zero lateral contraction and a straight axis. For each of the four section types, five rectangles vary in length, section, stiffness and load. The target is the mean axial displacement, PL/(EA), to 0.02%. Compare the reaction at the fixed end with the total force to 0.1%. The original two, four and eight segment trials are saved as exact-strain-study.json. Uniform strain can give the exact answer at each resolution. In that event the order is undefined and this series cannot demonstrate convergence. Seeded mistakes change the section thickness, align the beam axis with its length and move the reference surface outside the wall.

The first run gave identical printed values on all three meshes for uniform strain and pure couples. The six original trial plans are retained as exact-strain-study.json for reproduction. They are patch tests. The transverse-force cantilevers measure order using successive displacement differences on 8, 16 and 32 elements. Their reference is the slender beam displacement PL³/(3EI) with a 2% bound and a minimum observed order of 1.5. The order check uses differences because shear deformation persists even when the mesh is fine.

A moment uses the three rotational degrees of freedom on a shell or beam. The specified total is divided equally across the selected nodes. A prescribed displacement uses metres with an empty component left unconstrained.

An axial force increasing linearly with position gives a nonuniform strain field. The graded cases integrate q(x) = 2Px/L² at the midpoint of each segment and put half the segment load on each end. Each transverse row gets half for a quadrilateral. The analytical displacement is the integral of xq(x)/(EA), or 2PL/(3EA). The 8, 16 and 32 segment meshes must show order 1.5 or higher and meet a final 0.2% bound. The root includes the end share of the distributed load.

## Laminate reference

Use laminate_response with bottom-to-top plies, membrane forces per metre and moments per metre of width. The input order is x, y, xy with engineering shear. Angles run in degrees from the positive plate x direction toward positive y as viewed from the positive normal. Curvature contributes z times curvature to strain. The mid-plane is z = 0. Each local plane stress stiffness is contracted with the engineering strain transform on the right and its transpose on the left. Integrating that matrix with weights 1, z and z² gives A, B and D. The solution retains both values at each interface.

Supply tensile and compressive strengths as positive magnitudes. Tsai-Wu needs the measured interaction coefficient divided by the square root of F11 F22. The plane stress Hashin matrix compression calculation assumes transverse and longitudinal shear strengths are equal. The proportional first failure multiplier is the earliest unit crossing across all reported criteria. This elastic calculation ends at first failure. It cannot follow damage redistribution.

The patch checks use single-axis tension and compression in both directions, pure shear, and a 2 mm homogeneous plate under unit bending moment per width. The exact surface stresses are ±1.5 MPa and the centre stress is zero. Require absolute error below 10⁻⁶ Pa there and 10⁻⁹ on the proportional load factor.

## Cut motion

Use transfer_cut with parent face triangles carrying nodal translations in the same Cartesian frame as the local cut nodes. Select one side of the cut. A node must project inside a triangle within the supplied distance in metres. The returned displacements use barycentric interpolation, which reproduces affine fields including small rigid rotations. A second admissible projection must agree within 1 nm. The test imposes a 0.001 rad rotation around z, checks the two in-plane components at (0.25, 0.5) m and seeds a missed triangle, an excessive gap and a discontinuity. This is one-way kinematic transfer. Recheck the local result with a larger cut before interpreting a stress concentration.

## Imperfection and first peak

Supply the mode translations in mesh order to imperfect_nodes. Their largest Euclidean length sets the normalisation. The signed amplitude in metres selects the side of the imperfection. Supply equilibrated samples in increasing end shortening to collapse_peak. The first sampled local maximum must have both an ascending and a descending neighbour. The two neighbour reactions describe resolution around the peak. Their values give no bound on an unsampled maximum. A monotone trace and a repeated shortening are seeded errors. The reference trace has forces of 0, 10, 19, 20, 18 and 22 N at 0.1 mm intervals. The first peak is 20 N at 0.3 mm even though a later force is larger. The caller must provide the nonlinear equilibrium history.

## Eccentric solid patch

SolidPatch uses a reference point with three translations and three independent rotations. Supply three non-collinear solid nodes and zero-based identifiers. Each emitted CalculiX equation eliminates one solid translation using the reference translation plus the small rotation crossed with the arm. Apply the equations only once per dependent degree of freedom. This imposes a rigid patch. It can over-stiffen a flexible wall. The master needs true rotational degrees of freedom, such as an independent rigid reference node. CalculiX expands a shell or beam before solving, so the raw equations alone do not qualify an expanded-element joint.

Integrate the interface forces about the same reference point. For the triangular patch at the origin, unit x and unit y, place the master 100 mm above the origin. Apply (3,4,0), (0,0,10), (1,0,0) N. Expect (4,4,10) N and (0.4,−10.4,−1) N m. Require an absolute virtual work difference below 10⁻¹² J. A repeated master and slave id must fail.

## Linear tetrahedral patch diagnostic

Use solid_patch_check with the six prescribed engineering strains ordered xx, yy, zz, xy, xz, yz. A unit tetrahedron of volume 1/6 m³ at E = 1 GPa and ν = 0 has 1000/12 J under each normal strain of 0.001 and 1000/24 J under each engineering shear of 0.001. Require strain error below 10⁻¹² and energy error below 10⁻⁹ J. The nearly incompressible example cancels two normal strains and seeds a volumetric error of 0.0001. The volumetric share must exceed 95% for that seed. This diagnoses sensitivity to volume constraints. A locking benchmark also needs the displacement from an actual solve.

## Layered case

A version 3 shell body accepts a bottom-to-top `plies` array. The sum of thickness_m must equal the wall thickness within one part per billion. Each layer supplies angle_deg, e1_pa, e2_pa, g12_pa, nu12, xt_pa, xc_pa, yt_pa, yc_pa, shear_pa and interaction. Use positive strengths and supply the normalized Tsai-Wu interaction. Cross-ply references take zero Poisson ratio and a common shear modulus. The CalculiX deck inserts shared midside nodes on each quadrilateral before applying S8R composite sections. Regions include the midside when both edge ends are selected. The solver reports the original corners. The local x axis at zero degrees follows global x in the xy plane. The out-of-plane model assumes E3 = E2, G13 = G23 = G12, ν13 = ν12 and ν23 = 0. Treat the analytical plate result as a separate cross-check.

## Static condensation

CondensedPart::reduce accepts a symmetric stiffness matrix in N/m and an applied load vector in N. List the retained interface degrees of freedom in the order used by the adjoining part. Interior degrees of freedom must have positive pivots with that interface fixed. Elimination operates on both the stiffness and the right-hand side, so an internal force survives assembly. Use recover with solved interface displacements to recover all translations in the original order. This dense static check is limited to 512 degrees of freedom. Two 2 N/m springs in series with a 4 N midpoint force must return 1 N/m stiffness and a 2 N share of the load at each end.

## Mixed attachment reference

The end-block runner reads two bonded bodies from a version 3 case. Attach the rectangular beam to a matching brick face. For a tensile force P applied uniformly on the four free corners at zero Poisson ratio, the exact translation is P times the sum of each length divided by its own axial rigidity EA. The end-block fixture sums the axial nodal forces on the four dependent nodes. It reports the mean integration stress separately. The first 1 kN trial returned 990 N when assessed from the first brick stress, outside the 0.1% tolerance, while tip motion matched the two-bar compliance. The direct nodal balance checks the force at the interface. The stress discrepancy still needs an expanded-element check. A positive tensile force gives negative support reaction. The tolerances for extension, cut force and equilibrium are 0.1%. Compare the translations using the printed input nodes. The midsides and internal nodes generated by CalculiX have separate identifiers.

The eccentric connection test comparing constraint equations found a 1% cut error for a width-to-depth ratio of ten. Directly summing the tied forces gave 990.0001 N for the same 1000 N load. Smaller section aspect ratios also showed the discrepancy. The next check uses a solid end-face rigid body and the beam endpoint as the translation reference. Keep both original 0.1% bounds.

## Two-bar limit point

The shallow arch has two elastic pin-jointed links and a symmetric initial crown offset in metres. Fix both feet and prescribe increasing downward crown movement. The nonlinear deck requests every displacement and reaction pair and refuses a history that ends on the rising branch. For half-span a, initial imperfect height h, current height z and axial rigidity EA, the elastic link force balance gives P = 2EAz(1/L − 1/L₀), with L² = a² + z². Its stationary height satisfies L³ = a²L₀. The 4% error budget is specific to the small initial slope and includes the strain-measure difference between a Hookean link and the finite-strain solver. The reference does not cover a cylinder or an arbitrary post-buckling path.

For an even mesh use `isogaze geometry shell part.step case.json --skins face-3,face-5 --size-m 0.003 --out shell.json`. A named side face in the STEP document now selects its mid-surface border. The axis-based region names still work. The even mesh uses the reviewed source digest and the same geometry service budget. Each paired skin must meet the single-thickness check. Select separate bodies for walls of different thickness.

Generate a local displacement boundary with CutTransfer::boundary_records. Give the cut indices in the order of the projected coordinates, starting at zero. Use it once before the local static step. For a condensed part call assemble on the receiving stiffness matrix and load vector before prescribing boundary values. Use the same displacement order when recovering interior values. The routine rejects repeated or missing degrees of freedom before changing any entries.

For the same patch a rigid-body MPC at a beam node was refused by CalculiX during internal expansion. Multipoint equations did solve, but summing both master and dependent-node forces counted the transferred load twice. The 1 kN case returned 1990.0001 N and 9.52381 µm. Report the master reaction, the dependent sum and the first cell stress separately to keep the discrepancy visible.

The four dependent solid corners and the beam master represent the same transfer. Compare the signed master result with P. The 1 kN case gives 1 kN at the master and 9.52381 µm of tip motion. Adding the slave forces counts transferred work twice. Only the axial beam-to-block patch has solver evidence. A shell edge or a bending moment requires a separate test.


## Stored limits and incomplete checks

The section and solid-order references reached Level 2. The beam-to-brick interface has five axial force and motion comparisons and three seeded refusals. The uniform stress patch is exact across divisions, leaving the order unmeasured. Its RIGID constraint trial failed during beam expansion. A bending connection and shell-to-brick patch still need verification.

For the layered model, only the five uniform ply references and the single-axis edge study passed. A refined cross-ply fixture exceeded its bound. The graded extension failed equilibrium and convergence. First-ply checks have analytical patch coverage only. Do not use this range to certify failure load.

The two-link arch solver reproduced all six individual peak references. The refinement trial under displacement control gave apparent order 0.534. The reported failure is retained. Neither a measured cylinder imperfection nor a plate collapse history has been qualified.

The affine tetrahedral check, cut motion transfer, static condensation, and recovery are API-level checks. A global-to-local paired solve, a condensed system coupled through an ordinary case and full quadratic locking evidence remain open. The solid brick registry covers patch and bending cases only. The available STEP checks validate load balance and motion under refinement. Additional curved shell benchmarks and face stress recovery remain unverified.
