# General case model (version 3)

[Connectors](connectors.md) · [Add an analysis](add-an-analysis.md) · [Capability registry](capabilities.md) · [Dynamics, fatigue and hand calculations](dynamics-fatigue-handcalc.md) · [Architecture](../product/full-platform/architecture.md#2-case-model-free-of-any-engine)

A version 3 case describes physics in the words of an engineer. It names no engine, except in the optional `engine` settings. The types are in `crates/isogaze-pipeline/src/case/general/`.

```json
{
  "version": 3,
  "intent": "Find the lowest frequencies of a clamped beam.",
  "materials": [
    {"name": "steel", "density_kg_m3": 7850, "elastic": {"young_modulus_pa": 2.1e11, "poisson_ratio": 0.3}}
  ],
  "bodies": [{"name": "beam", "regions": ["beam"], "material": "steel"}],
  "steps": [
    {
      "name": "modes",
      "analysis": "frequency",
      "modes": 4,
      "conditions": [
        {"region": "root", "condition": "fixed", "axes": ["x", "y", "z"]},
        {"region": "sides", "condition": "free"}
      ]
    }
  ],
  "outputs": [
    {
      "name": "first", "quantity": "natural_frequency", "mode": 1, "relative_accuracy": 0.02,
      "expected": {"value": 32.8, "relative_tolerance": 0.02, "source": "Euler-Bernoulli beam"}
    }
  ]
}
```

A document has at most 1 MiB and each list at most 4,096 entries, with at most 64 steps. An unknown field, a missing unit and a duplicate name are errors that name the field. The unit is the end of the field name, and all units are SI.

## Parts

| Part | Content |
| --- | --- |
| `intent` | What the analysis must decide, in one or two sentences. Required |
| `materials` | `density_kg_m3`, `elastic`, `plastic`, `thermal`, `expansion`, `fluid`. An analysis that needs a missing property is refused. `origin` names the record that the values came from, with its valid range |
| `bodies` | Volume regions of the mesh with a material. `initial_temperature_k` is for a transient heat step |
| `interactions` | `bonded` joins two or more bodies that share the mesh at their common face. `contact`, `bolt` and `joint` join bodies that are meshed separately, see [assemblies](assemblies.md). A body that nothing joins is refused |
| `steps` | Run in order. Each step after the first one names the step before it in `after` and starts from its state |
| `outputs` | Requested values with a wanted `relative_accuracy`. `expected` is a hand calculation, and the report compares the result with it |
| `engine` | Optional settings: `calculix.equation_solver`, or `open_foam` with iterations, correctors and relaxation |

Plastic curves hold true stress against plastic strain and start at zero plastic strain.

## Steps and capabilities

The steps and materials decide the capability. A sequence that is not in this table is refused.

| Steps | Capability |
| --- | --- |
| One `static` step with `"displacement": "small"` | `linear-static-solid` |
| `static` steps with `"displacement": "large"` | `large-displacement` |
| `static` steps with a plastic material | `metal-plasticity` |
| `frequency` | `natural-frequencies` |
| `buckling` | `linear-buckling` |
| `frequency`, then `harmonic` | `harmonic-response` |
| `steady_heat` | `steady-conduction` |
| `transient_heat` | `transient-conduction` |
| `steady_heat` or `transient_heat`, then a small `static` step, or one `static` step with a `uniform_temperature` | `thermal-stress` |
| `static` steps, and all contacts are `bonded`. One small, linear step | `linear-static-assembly` |
| `static` steps with a frictionless contact, or a bonded one in a nonlinear case | `bonded-frictionless-contact` |
| `static` steps with friction, large sliding or self contact | `friction-contact` |
| `static` steps with a `bolt` or a `joint` | `bolted-joints` |
| `steady_flow` | `laminar-flow-general` |
| `natural_convection` | `natural-convection` |

## Conditions

A condition acts on a boundary `region`, or on a `body` for `uniform_temperature` and `heat_source`. Every boundary region of the mesh needs a condition in at least one step, so a forgotten region is an error. A region can have several conditions if they do not contradict each other.

| Step | Conditions |
| --- | --- |
| `static` | `fixed`, `displacement` (a number or `null` for each axis), `surface_force` (total force), `moment`, `pressure`, `uniform_temperature`, `free` |
| `frequency` | `fixed`, `free`. `rigid_body_modes` says how many are expected, normally none |
| `buckling` | `fixed`, `uniform_displacement`, `surface_force`, `moment`, `pressure`, `free` |
| `harmonic` | `surface_force`, `moment`, `pressure`, `free`. The supports come from the frequency step |
| `steady_heat`, `transient_heat` | `temperature`, `heat_flux` (into the body), `convection`, `heat_source`, `adiabatic`. In a transient step, `history` multiplies the value over time |
| `steady_flow` | `velocity_inlet`, `pressure_outlet`, `no_slip_wall`, `slip_wall`, `moving_wall`, `rotating_wall` |
| `natural_convection` | One wall condition and one heat condition for each region |

`moment` with `vector_n_m` acts about the centroid of the face. It becomes a traction that grows linearly with the distance from the centroid, so its net force is zero and the face can still deform. For bending this is the exact stress distribution of beam theory, and for torsion it is exact on a round face.

Steady flow accepts `{"region":"wall","moving_wall":{"velocity_m_s":[0.1,0,0]}}` or `{"region":"wall","rotating_wall":{"origin_m":[0,0,0],"axis":[0,0,1],"rad_s":2}}`. Wall motion must be tangent to each face. A closed volume can be driven by wall motion. With openings, give each inlet and outlet its own condition.

Buckling steps refuse applied moments. To model a clamp that slides along the load axis, fix its transverse axes and give the same region `{"condition":"uniform_displacement","axes":["z"]}` for the free axis. The selected axes have equal displacement across all nodes of the region. One region can use this condition, and its tied degrees of freedom must be free of fixed conditions. The fixed supports must already restrain rigid-body motion.

## Outputs

`natural_frequency`, `buckling_factor`, `displacement`, `stress`, `plastic_strain`, `reaction_force`, `contact_force`, `contact_pressure`, `bolt_force`, `response_amplitude`, `resonance_frequency`, `temperature`, `heat_flow`, `volume_flow`, `pressure_drop`, `nusselt_number`.

A value of a field is taken at a `point_m`, which must be a mesh point, or on a `region` with the statistic `mean`, `minimum` or `maximum`. A mesh point is required because a value between points would be an interpolation that the reader cannot see.

The evidence holds each value under the name of its output, so a reference case addresses it as `outputs/tip_displacement/value`.

A `heat_flow` output reports power into the domain by default. Set `direction` to `outward` for power leaving the domain. Set `per_area` to `true` for mean heat flux in W/m², or use `symmetry_copies` to scale integrated power to the number of identical sectors represented. A transient `heat_flow` can specify `time_s` at a saved increment. A symmetry multiplier does not change the mean flux.

## Meshes

A case takes one of these with `--mesh`:

- a CalculiX mesh file with ten-node tetrahedra or an OpenFOAM `polyMesh` folder, as in version 2
- a built mesh, a JSON file that needs no mesher

```json
{
  "version": 1,
  "block": {
    "origin_m": [0, 0, 0], "size_m": [1, 0.04, 0.04],
    "divisions": [20, 2], "layers": [{"name": "beam", "divisions": 2}],
    "element": "hexahedron20",
    "faces": {"x_min": "root", "x_max": "tip"}
  }
}
```

Both shapes take a `grading` of three numbers between 1 and 6, or between -1 and -6. A positive number makes the elements smaller towards the low end of that direction, a negative one towards the high end. 1 keeps equal sizes.

A mesh file can hold several `parts`, which do not share nodes. Each one has a `mesh` with a `block` or a `cylinder_sector`, a list of `turns` (`about` an axis by `angle_deg`) and a `move_m`. The turns come first. Volume regions need a name of their own. Faces of several parts with the same name form one region. See [assemblies](assemblies.md).

```json
{"version": 1, "parts": [
  {"mesh": {"version": 1, "block": {"...": "..."}}},
  {"mesh": {"version": 1, "cylinder_sector": {"...": "..."}}, "turns": [{"about": "x", "angle_deg": 90}], "move_m": [0, 0, 0.04]}
]}
```

`divisions` counts the elements along x and y. Each layer along z is a volume region of its own, and all elements along z have the same height. A face without a name is free of any condition. `lines` names lines of mesh nodes inside a block, for a pinned support or a force on a line: `{"name": "start", "along": "y", "at": [0, 0.5]}` runs along y at the start of x and half of the height. `at` holds fractions of the other two sizes. A line can carry `fixed`, `displacement` and `surface_force`, but nothing that needs an area. `hexahedron8` uses incompatible modes, and `hexahedron20` uses reduced integration. `cylinder_sector` has `inner_radius_m`, `outer_radius_m`, `angle_deg` up to 180 and `length_m`, with `divisions` along the radius and the angle and the faces `inner`, `outer`, `start_angle`, `end_angle`, `bottom` and `top`. `solid_cylinder` is a round bar along z with `radius_m`, `length_m`, `core_divisions` across the core, a square with sides that bend slightly outwards so that no corner of an element opens too far, `rim_divisions` from the core to the surface and the faces `side`, `bottom` and `top`. `hollow_sphere` is a positive-octant (one-eighth) three-block cubed-sphere mesh with `inner_radius_m`, `outer_radius_m`, `angular_divisions`, radial `layers`, and faces `inner`, `outer`, `x_symmetry`, `y_symmetry` and `z_symmetry`. `pipe_wedge` is the axisymmetric pipe mesh of version 1.

The built-in `annulus` uses `inner_radius_m`, `outer_radius_m`, `length_m` and `divisions` in radial, angular and axial order. Its `fluid` volume has `inner`, `outer`, `inlet` at z = 0 and `outlet` at z = length_m. The end region names also work with wall conditions.

## Conversion

`isogaze case convert old.json --out new.json` writes the version 3 form. A version 1 case also needs `--mesh-out`, because its mesh becomes a file. The reference formula becomes the `expected` value of an output. `crates/isogaze-pipeline/tests/general_case.rs` proves that the solver input is the same byte for byte.

## Natural frequencies

`modes` counts every mode from the lowest one, also free motions of the whole body. `rigid_body_modes` declares how many free motions are intended, and a different number fails the check. `covers_up_to_hz` states up to which frequency no mode may be missing. The step needs quadratic elements, because linear ones are too stiff in bending. A mode shape has no size, so the result shows each shape scaled to a largest movement of 1.

The check `frequency.effective-mass` compares the moving mass of the solver with the mass that the mesh, the density and the supports give. For each axis, Isogaze integrates the mass that moves when all nodes that are free along it move together. It uses the same integration points as CalculiX, so the two values agree to the printed digits. The moving mass can be larger than the mass of the body when only a line of nodes is held, because a corner node of a quadratic element has a negative share of the mass. The difference may be 0.1 % of the mass of the body.

## Balance of a static step

The report adds up the loads and the reactions of every static step. `statics.force-balance` compares their forces, and `statics.moment-balance` their moments about the middle of the supports. The moments may differ by 1 %. A step whose forces are close to zero, such as a release, is measured against the largest force of all steps. The moments of a symmetric load cancel, so their sum says nothing about their size. The moments are therefore measured against at least half of the sum of the moments of all loads, each without its sign. An arch under even pressure failed the check before this, with a remainder of 0.02 % of the bending moment in it. A step without any load, such as a prescribed movement between two supports, uses the support forces in the same way. For a load that bends the part to one side, such as a force at the end of a cantilever, the scale is the same as before. `nonlinear.force-balance` and `nonlinear.moment-balance` do the same at the end of each nonlinear step, on the deformed shape for large displacement. Only the moment shows when a solver stops too early in a slender part, because the forces can balance there while the part is still far from equilibrium. A step that couples temperature with stress has no moment balance. A body that expands freely has no forces at all, so the check would only compare rounding errors.

## Large displacement and plasticity

`static` steps with `"displacement": "large"`, or with a `plastic` material, are solved in increments. `increments` sets the `first`, `smallest` and `largest` part of the load and the `limit` on their number. Without it they are 0.1, 0.0001, 0.2 and 200. `largest` is at most 0.5, because a single increment does not show whether the path matters. If the solver cannot reach the full load, the solve fails and there is no result. The solver accepts an increment when the remaining forces are below 0.01 % of the mean force. Its own default is 0.5 %, which is too loose for slender parts. When the solver stops, Isogaze says where and why, and it tries [safe repairs](convergence.md) first. `dynamic_start_s` lets a step begin with inertia, for a part that jumps from one shape to another.

- **Steps.** Each step lists all its conditions. A region that is not held again is released. The report checks the balance at the end of every step. The result file shows the end of the last one, and an output can name an earlier `step`.
- **Release.** CalculiX removes a support at once. For a plastic material, Isogaze first moves the prescribed displacements back by 0.1 %. The material is then elastic again, and the solver starts the release with the elastic stiffness. Without this, the release does not converge. If the material yields again in the other direction during the release, the path matters. Use several steps with a displacement then.
- **Direction of loads.** `surface_force` keeps its direction. `pressure` follows the surface.
- **Moment with large displacement.** Refused. Isogaze wrote the moment as a pressure that turns with the face. For a slender strip bent to a quarter circle, CalculiX then either stopped or accepted a state in which the support carried less than half of the moment. A stricter tolerance or a rigid end face needed more than 90 seconds.
- **Single rows of elements.** A row of quadratic hexahedra with one element across its section is refused in these steps. With reduced integration, such a row can deform without resistance and does not converge. With full integration, it converged to a deflection that was up to 6 % too small in the reference cases. Use at least two elements across the section in one direction.
- **Hardening curve.** The stress must not fall along the curve, so softening is refused. Beyond its last point the solver keeps the stress constant. `plasticity.curve-range` fails when the strain gets there. A curve of one point means a constant yield stress and has no range.

| Check | Fails when |
| --- | --- |
| `nonlinear.force-balance` | The loads on the deformed shape and the reactions differ by more than 0.5 % of the largest force, at the end of any step |
| `nonlinear.moment-balance` | The moments of the loads and of the reactions about the middle of the supports differ by more than 1 %. In a very slender part, the solver can accept a state that is not in equilibrium |
| `nonlinear.element-distortion` | The deformed elements break the limits of the mesh check |
| `nonlinear.mesh-resolution` | The middle of an element edge moves more than 3 % of the edge length away from the line between its ends |
| `large-displacement.small-strain` | The von Mises stress is above 2 % of Young's modulus, where a linear elastic law no longer holds |
| `plasticity.curve-range` | The plastic strain passes the last point of the curve or the range of the material record |
| `plasticity.small-theory` | With `"displacement": "small"`, the displacement is above 10 % of the size or the plastic strain above 5 % |

There is no check of the energy balance yet.

## Harmonic response

A `frequency` step gives the modes and the supports, and the `harmonic` step adds up the response of the modes. `points` is the number of frequencies between each pair of neighbouring natural frequencies, with both included, so every resonance in the range is computed exactly. A `response_amplitude` with `frequency_hz` is computed at that frequency. Without it, it is the largest amplitude in the range. `resonance_frequency` is the computed frequency with the largest amplitude, so its accuracy depends on `points`.

`"base_acceleration": {"vector_m_s2": [0, 0, 9.81]}` on the harmonic step shakes all supports together. The displacements are then relative to the supports.

| Check | Fails when |
| --- | --- |
| `frequency.effective-mass` | The mass or the density is wrong, as for natural frequencies |
| `harmonic.modes-cover-range` | The highest mode is below 1.5 times the highest frequency of the range |
| `harmonic.missing-modes` | The part of the load that the computed modes miss is above 2 % of a requested response. A static step with the same load gives the exact sum of all modes at zero frequency. A response below a thousandth of the largest response of the body counts as that thousandth, because the direction hardly moves and its printed value is rounding noise |
| `harmonic.mesh-resolution` | A mode that matters bends too much within one element |
| `harmonic.damping-source` | Never fails. It warns when the case gives no source for the damping |
| `harmonic.small-amplitude` | The amplitude is above 10 % of the size |

Free motions, a phase as an output, and a different damping for each mode are not supported.

## Limits

- A `static` step for a linear body holds one load case.
- Prestress in frequency and buckling steps, shells and beams are not supported.
- Steps with small and large displacement cannot be mixed.

See [reduced static sections](reduced-sections.md) for the optional body section, its CAD mesh and the expanded integration points.

### Mode I crack opening

A version 3 small-displacement static case can request `"quantity": "mode_i"`. Use one homogeneous isotropic body with a straight crack front parallel to z and a crack growing in positive x. Name the two separate free surfaces `upper_face` and `lower_face`. Set `tip_m` to a shared front node and `distance_m` to the distance r behind it. Each face must have its own node at x = tip_x − r and x = tip_x − 2r, at the tip's y and z. Select the middle of the thickness, away from a free edge. Check that the face normals and the load open the crack along y.

The output returns stress intensity in Pa sqrt(m) with `release_rate` set to false. With true it returns energy per new crack area in J/m². Set `plane_strain` to true for constrained thickness or false for plane stress. The displacement correlation follows the Irwin solution. For each opening δ, compute K(r) = E′ δ sqrt(2π/r) / 8. E′ = E/(1 − ν²) in plane strain and E′ = E in plane stress. Extrapolate 2K(r) − K(2r) and use G = K²/E′. The two estimates must agree within ten percent of the closer estimate. The route refuses closed faces, tangential jumps above five percent of opening and shared nodes behind the tip. Refine and compare several sampling distances before using a value. This method assumes a small yielding zone and straight, aligned faces. It does not model crack advance or contact.

### Cylinder pressure limits

For a quarter cylinder centred on z, request `"quantity": "cylinder_strength"`, name its curved `bore` and `outside` regions, and set `shakedown` to a Boolean. Use a single isotropic material with one yield point at zero plastic strain. Constrain the end planes axially and hold only the two symmetry planes radially. Apply a positive internal pressure from zero. Use the actual service pressure so the stress field and reactions check the case separately from the capacity calculation.

With a and b the inner and outer radii, ideal plastic radial equilibrium gives the monotone limit 2Y ln(b/a)/sqrt(3) in Pa. The cyclic estimate uses the smaller of that limit and twice the Lamé first-yield pressure Y(b²−a²)/sqrt(3b⁴+(1−2ν)²a⁴). Y is the uniaxial yield stress. This compares a single repeated pressure range with a constant residual stress model. It cannot establish shakedown under several independent loads. The connector refuses hardening curves, reversed surfaces, pressure above the requested limit, external loading or restrained radial expansion. Use an incremental model for a real cyclic history. The case uses the exact geometry of a concentric homogeneous cylinder. Engineers must check for local wall loss and openings separately.

### Ductile void growth

Use `"quantity": "void_growth"` with a point or region, and set `critical_radius_ratio` to the measured final void radius divided by its initial radius. A ratio of 1.2 means a 20 percent increase. Specify one homogeneous plastic metal in one small-displacement step. Keep the load proportional and monotonic. Recovering changing stress triaxiality requires intermediate plastic increments.

The postprocessor evaluates the Rice–Tracey approximation for a dilute spherical void. Using the final true stress and equivalent plastic strain at each node, it computes 0.283 exp(1.5 T) times equivalent plastic strain divided by the natural log of the limiting radius ratio. T is mean tensile stress divided by von Mises stress. A result of one reaches the input growth threshold. Results are dimensionless and do not reduce stiffness. This diagnostic covers proportional tensile paths only. Use a calibrated failure model for shear, unloading, localization or loss of stiffness. Nodes that yield in compression or with T above three trigger refusal. The uniform tension coupons check the formula and its field extraction. Their critical ratios are examples, without physical calibration.

### Section-average joint checks

In a small-displacement elastic case, request `joint_utilization` and give the planar surface name in `face`. Model the actual load path and effective area of the section. A weld needs the throat area, an adhesive needs the bonded overlap and a gasket needs its compressed seating area. Isogaze integrates nodal stress on the face and resolves the average traction into signed opening N and shear magnitude S. Supply a `law` with one of the following combinations.

| joint | case fields in pascals | ratio |
| --- | --- | --- |
| `weld` | `allowable_pa` | sqrt(N² + 3 S²) / allowable |
| `adhesive` | `peel_strength_pa`, `shear_strength_pa` | sqrt((max(N,0)/peel)² + (S/shear)²) |
| `gasket` | `minimum_pa`, `maximum_pa` | larger of minimum/pressure and pressure/maximum |

The quantity is dimensionless. A value above one exceeds a supplied limit. Evaluate gasket seating only in compression, with shear below one percent of the pressure. Check preload and opening separately. These checks average over a single plane. They cannot locate a weld toe concentration, a growing debond or a local leak. Use a qualified physical test or design procedure to set each strength. The coupon references cover homogeneous stress.
A small-displacement elastic body may specify its [solid element order](solid-elements.md).

### Scope of the solid verification cases

The centre-crack checks exercise a symmetric plate. The symmetry boundary at the crack mouth would constrain an edge crack. The load acts across the end face, so it cannot represent the bearing loads at the two pin holes in a compact tension specimen. Both geometries still need their own load and support fixtures and reference solutions. The release-rate set checks five energies. The intensity mesh study measures the stress intensity alone.

The cylinder solution assumes concentric pressure surfaces and radial equilibrium. The wrong-surface case demonstrates the refusal when these fail. A perforated plate under tension needs a different stress field and a residual stress calculation for cyclic loads. The pressure study measures convergence of the bore stress. The closed-form load limits are independent of mesh size.

The joint checks are uniform traction patches. The void-growth checks load a single material in proportional tension. Both give constant stress in the ideal patch, so these cases provide no independent convergence order. The compression case rejects the tensile growth law. Concrete cracking, soil compaction and pore-pressure transport require additional material state or flow unknowns. Neither the tensile index nor the joint output supplies them.

### Elastic onset checks

Use `continuum_index` at a mesh point on an isotropic elastic body under a single small-displacement static load. Stress is in pascals, with tension positive. The output is dimensionless. A value of one describes the first intersection with the selected envelope. Above one, assess the response with an inelastic model. The solver retains the elastic stress field for this screening calculation.

- `{"criterion":"concrete","tension_pa":3000000,"compression_pa":30000000}` applies separate Rankine limits to the largest and smallest principal stresses. Use positive compressive strength greater than tensile strength. The range covers tensile onset and compression screening in plain concrete. It excludes stiffness degradation, confinement enhancement and cyclic opening.
- `{"criterion":"soil","cohesion_pa":1000000,"friction_deg":25}` uses the elastic Mohr circle and a drained Coulomb line. With compression-positive principal stresses p1 ≥ p3 the index is (p1−p3) / (2c cos φ + (p1+p3) sin φ). Enter cohesion of at least 1 Pa and a friction angle from 0 through 75 degrees. The effective least compression must be nonnegative within recovery roundoff.
- `{"criterion":"porous","cohesion_pa":1000000,"friction_deg":25,"biot":0.8,"pore_pressure_pa":1000000}` subtracts the product of the Biot coefficient and a uniform imposed pore pressure from each total principal compression. Use a coefficient between zero and one, with nonnegative pressure and prescribed total loads. The check covers uniform pore pressure at equilibrium. A change in drainage needs a separate flow solution.

The parser returns an unsupported analysis for `concrete_damage`, `soil_plasticity`, `pore_flow` or `mfront` materials. The Code_Aster receipt has only the two launcher scripts under bin. Its MFront interface and official material library lack a user compiler and approved external library staging. Select an existing checked material instead of supplying a library path. The same refusal applies to `perforated_plate_limit`. A cylinder admits an axisymmetric radial stress field. A plate with a hole needs a different mechanism and residual stress admissibility check before a collapse or shakedown value can be reported.
