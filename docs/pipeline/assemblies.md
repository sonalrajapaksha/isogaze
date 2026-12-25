# Assemblies, contact, bolts and joints

[Case model](case-model.md) · [Named regions and contacts](regions.md) · [Capability registry](capabilities.md) · [Add an analysis](add-an-analysis.md)

Bodies of an assembly can be meshed separately. Their meshes do not have to match. The `interactions` of a version 3 case say how the bodies hold each other. They need `static` steps.

## Contact

```json
{
  "kind": "contact", "name": "seat",
  "bodies": ["block", "plate"], "surfaces": ["block_bottom", "plate_top"],
  "behaviour": "friction", "friction_coefficient": 0.2, "sliding": "large"
}
```

| Field | Meaning |
| --- | --- |
| `bodies`, `surfaces` | The two bodies and one boundary region of each, in the same order. One body and one surface describe a surface that touches itself |
| `behaviour` | `bonded` never opens or slides. `frictionless` presses only. `friction` also needs `friction_coefficient` |
| `sliding` | `small` is the default. Use `large` when a surface slides by more than a small part of an element |
| `clearance_m` | Replaces the measured distance between the surfaces. Zero means that they just touch. A negative value is an interference, as in a press fit. Without it, the shapes of the meshes decide |
| `may_stay_open` | Says that this pair does not have to touch. Without it, a pair that carries no force is reported |

A surface that only takes part in a contact, bolt or joint needs no condition of its own.

## Bolts

```json
{"kind": "bolt", "name": "m10", "model": "detailed", "bodies": ["shank_head", "shank_nut"], "preload_n": 20000}
```

A `detailed` bolt is a solid. Its shank is split into two bodies that share the mesh at the cut, and the preload acts there. A `simple` bolt is a bar between two `surfaces`, normally the two seats, with a `material` and a `stress_area_m2`.

Isogaze tightens every bolt before the first step of the case. Then it keeps the length of the bolt, so the bolt force can grow or fall with the load, as in a real joint. `bolt_force` reports the force at the cut.

## Joints

```json
{"kind": "joint", "name": "pin", "joint": "hinge", "bodies": ["arm", "clevis"], "surfaces": ["bore", "eye"], "point_m": [0, 0, 0], "axis": [0, 0, 1]}
```

`rigid_link` keeps the two surfaces in place to each other. `hinge` lets them turn about an axis through `point_m`. `slider` lets them move along `axis` and nothing else.

## Outputs

| Quantity | Meaning |
| --- | --- |
| `contact_force` | The force that the second body exerts on the first one through the named `contact` |
| `contact_pressure` | Pressure at a point or on a region of a contact surface |
| `bolt_force` | Tension at the cut of the named `bolt` |
