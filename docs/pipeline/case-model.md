# General case model (version 3)

[Connectors](connectors.md) · [Add an analysis](add-an-analysis.md) · [Capability registry](capabilities.md) · [Architecture](../product/full-platform/architecture.md#2-case-model-free-of-any-engine)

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
| `interactions` | `bonded` joins two or more bodies that share the mesh at their common face. Bodies that no bond joins are refused, because contact is not supported yet |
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
| `steady_flow` | `laminar-flow-general` |
| `natural_convection` | `natural-convection` |

## Conditions

A condition acts on a boundary `region`, or on a `body` for `uniform_temperature` and `heat_source`. Every boundary region of the mesh needs a condition in at least one step, so a forgotten region is an error. A region can have several conditions if they do not contradict each other.

| Step | Conditions |
| --- | --- |
| `static` | `fixed`, `displacement` (a number or `null` for each axis), `surface_force` (total force), `pressure`, `uniform_temperature`, `free` |
| `frequency` | `fixed`, `free`. `rigid_body_modes` says how many are expected, normally none |
| `buckling` | `fixed`, `surface_force`, `pressure`, `free` |
| `harmonic` | `surface_force`, `pressure`, `free`. The supports come from the frequency step |
| `steady_heat`, `transient_heat` | `temperature`, `heat_flux` (into the body), `convection`, `heat_source`, `adiabatic`. In a transient step, `history` multiplies the value over time |
| `steady_flow` | `velocity_inlet`, `pressure_outlet`, `no_slip_wall`, `slip_wall` |
| `natural_convection` | One wall condition and one heat condition for each region |

## Outputs

`natural_frequency`, `buckling_factor`, `displacement`, `stress`, `plastic_strain`, `reaction_force`, `response_amplitude`, `resonance_frequency`, `temperature`, `heat_flow`, `volume_flow`, `pressure_drop`, `nusselt_number`.

A value of a field is taken at a `point_m`, which must be a mesh point, or on a `region` with the statistic `mean`, `minimum` or `maximum`. A mesh point is required because a value between points would be an interpolation that the reader cannot see.

The evidence holds each value under the name of its output, so a reference case addresses it as `outputs/tip_displacement/value`.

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

`divisions` counts the elements along x and y. Each layer along z is a volume region of its own, and all elements along z have the same height. A face without a name is free of any condition. `lines` names lines of mesh nodes inside a block, for a pinned support or a force on a line: `{"name": "start", "along": "y", "at": [0, 0.5]}` runs along y at the start of x and half of the height. `at` holds fractions of the other two sizes. A line can carry `fixed`, `displacement` and `surface_force`, but nothing that needs an area. `hexahedron8` uses incompatible modes, and `hexahedron20` uses reduced integration. `cylinder_sector` has `inner_radius_m`, `outer_radius_m`, `angle_deg` up to 180 and `length_m`, with `divisions` along the radius and the angle and the faces `inner`, `outer`, `start_angle`, `end_angle`, `bottom` and `top`. `solid_cylinder` is a round bar along z with `radius_m`, `length_m`, `core_divisions` across the square core, `rim_divisions` from the core to the surface and the faces `side`, `bottom` and `top`. `pipe_wedge` is the axisymmetric pipe mesh of version 1.

## Conversion

`isogaze case convert old.json --out new.json` writes the version 3 form. A version 1 case also needs `--mesh-out`, because its mesh becomes a file. The reference formula becomes the `expected` value of an output. `crates/isogaze-pipeline/tests/general_case.rs` proves that the solver input is the same byte for byte.

## Natural frequencies

`modes` counts every mode from the lowest one, also free motions of the whole body. `rigid_body_modes` declares how many free motions are intended, and a different number fails the check. `covers_up_to_hz` states up to which frequency no mode may be missing. The step needs quadratic elements, because linear ones are too stiff in bending. A mode shape has no size, so the result shows each shape scaled to a largest movement of 1.

## Limits

- A `static` step for a linear body holds one load case.
- Prestress in frequency and buckling steps, contact, shells and beams are not supported.
- Steps with small and large displacement cannot be mixed.
