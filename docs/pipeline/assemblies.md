# Assemblies, contact, bolts and joints

[Case model](case-model.md) · [Named regions and contacts](regions.md) · [Capability registry](capabilities.md) · [Add an analysis](add-an-analysis.md) · [The set of 50 assemblies](assembly-set.md)

Bodies of an assembly can be meshed separately. Their meshes do not have to match. Each body needs its own volume region in the mesh request, and `joins_bodies` stays `false`. A volume region with two separate bodies is refused, and so is a flow mesh of separate pieces. A `bonded` interaction joins bodies that share faces in the mesh. If they share none, the case is refused and the message names a contact with the behaviour `bonded` as the way out. The `interactions` of a version 3 case say how the bodies hold each other. They need `static` steps.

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
| `sliding` | `small` is the default. Use `large` when a surface slides by more than a small part of an element. The steps then need `"displacement": "large"` |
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

## What Isogaze does for you

- It writes every contact as surface to surface with a penalty stiffness of 30 E/h, where h is the size of an element on the finer surface. Bonded surfaces use 100 E/h. A surface with friction sticks with a shear stiffness of 1.5 E/h, so it gives by about mu p h/(1.5 E) before it slides. For steel with a friction of 0.15, a pressure of 20 MPa and elements of 4 mm, this is 0.04 µm. With 15 E/h, a press fit of a shaft in a ring did not converge: its contact points changed between sticking and sliding for more than 60 tries. With 1.5 E/h each load step took 10 tries.
- Friction needs some distance before it points exactly against the slide. In `block-sliding-askew`, the direction was wrong by 0.5 degrees after 25 µm, and the force across was 1.2% too small. With 15 E/h it was 1.0% too small. After 75 µm both gave 0.11%. On 2026-12-26 the slide of this case therefore changed from 25 to 75 µm. Its tolerance of 1% stayed. With 100 E/h, the contact pressure of a roller between meshes that do not match was up to 90 % too high in single nodes. With 30 E/h, its peak is within 1 % of Hertz. With 10 E/h, two blocks pressed together get 1.9 % too short instead of 0.6 %. The contact gives way by p h/(30 E) under a pressure p. This error shrinks in proportion to the size of the elements, more slowly than the other errors of quadratic elements.
- The surface with the finer mesh carries the contact points. If both are equal, the first one does.
- A bond closes a gap of up to a quarter of an element. The solver input moves the nodes of one surface onto the other. A wider gap is refused.
- `clearance_m` moves one contact surface as a whole along its normals, until its smallest distance to the other one has this value. It may move by half an element at most. The setting of the solver for this purpose is not used. On a press fit with arcs that do not match, it made the contact force 4.7% to 20% too low, and the moved surface gives 0.05%.
- With large sliding, the last 0.2 % of every prescribed movement gets a load increment of its own. CalculiX keeps the contact points where they were at the start of each increment. A block that slid 1 mm in its last increment left an unbalanced moment of 1 mm times the contact force. A final hold without movement removes this moment too, but it also lets the friction relax, by 9 % in the same test.
- Distances between curved surfaces of quadratic elements follow the curve and not its flat facets.
- A part that only contact holds gets very soft springs along the axes that nothing else holds. Without them, the equations have no solution before the contact closes. The report says how much force they carry.
- A surface that touches itself is split into two halves that look at each other, so that the report can name the force between them.

## The checks

| Check | Finds |
| --- | --- |
| `contact.pair-forces` | A part whose loads, supports, contacts and bolts do not balance within 1% of the largest force |
| `contact.stabilisation` | A part that hangs free. The soft springs carry more than 0.5% of the other forces on this part along one axis |
| `contact.open-pairs` | A contact that never carries a pressure, although it should close |
| `contact.penetration` | Surfaces that lie inside each other by more than 5% of an element after the solve, or by more than 2% before the load without a `clearance_m` |
| `contact.missing-pair` | Parts that pass through each other without any interaction between them |
| `contact.small-sliding` | Slip of more than half an element in a contact that assumes small sliding |
| `contact.pressure-resolution` | A contact pressure that differs by more than 10% from the contact force when it is added up over the surface. A seat that closes around a part has no such force. There, the pressure may differ by 25% from the normal stress of the material below it. This is a warning, because the force and the movement can still be right |
| `bolt.preload` | A bolt whose force after the tightening differs from its preload by more than 0.1% |
| `bolt.low-preload` | A preload below 5% of the strength of the bolt. Engineers normally use more than half. This is a warning, because a bolt can be tight by hand only |
| `bolt.strength` | A mean bolt stress above the strength of its material, or a bolt that the load makes loose |

Each seeded mistake for `contact.open-pairs`, `contact.stabilisation`, `bolt.strength` and `bolt.low-preload` also exists in a form in which all forces balance, so that only this check can find it. `slide-with-a-stop` and `too-little-friction-with-a-stop` add the missing support to two of the mistakes. In them no check may fail.

## What usually goes wrong

| Mistake | What you see | What to do |
| --- | --- | --- |
| No contact between two parts | The case is refused, because nothing holds the part. If the part has a support of its own, `contact.missing-pair` fails | Add the contact |
| The load pulls the parts apart | `contact.open-pairs` and `contact.stabilisation` fail | Turn the load around, or add the bolt |
| Too few elements along a curve | `contact.pressure-resolution` warns. On a press fit with 8 and 6 elements around a quarter, the movement was right within 1% and the mean pressure 84% too high | Use smaller elements on both surfaces. 24 and 18 elements gave the pressure within 1% |
| Large elements around a bore with a press fit | `contact.pressure-resolution` warns. Between their nodes the elements miss the circle by a few micrometres. If this takes more pressure to flatten than the fit has, the parts touch only in patches | `draft-contacts` suggests a size for each curved contact surface that gives 24 elements around. Use it in `region_sizes_m` of the mesh request. The contact pressure itself needs about four times as many |
| Nothing stops the slide | `contact.stabilisation` fails | Add friction, a stop or a support |
| The parts overlap in the CAD model | `contact.penetration` fails | Give the interference in `clearance_m`, or move the part |
| Friction in percent | The case is refused | Write 0.2 and not 20 |
| Preload in kilonewtons | `bolt.low-preload` warns, also when the joint stays closed | Write the preload in newtons |
| Preload too small for the load | `contact.open-pairs` fails, because the joint opens | Use more preload or a larger bolt |
| The solver stops | A message with the place and the cause | See [When a nonlinear solve stops](convergence.md) |

## Known limits

- `contact.stabilisation` does not report a part that hangs free when the force that pushes it is very small beside the other forces on this part. A block that is pressed down with 900 N is reported from a sideways push of 0.12 N, which is 0.013%. The check has this floor because the solver leaves small forces along each axis also in a correct result. Such a part moves very little in the result, but nothing holds it.
- The contact pressure exists only on the surface with the finer mesh. An output on the other surface is refused, and the message names the right one.
- A penalty contact lets the surfaces lie inside each other a little. In the reference cases this changes a displacement by less than 0.2%.
- A simple bolt, a hinge and a slider work with small displacement only. The program refuses them with large displacement. A rigid link and a detailed bolt work with both.
- A simple bolt spreads its force evenly over the nodes of its seats. The stress in the seat itself is not reliable. Use a detailed bolt for that.
- The program gives no force for a joint, so `contact.pair-forces` leaves out the parts of a joint.
- `bolt.strength` uses the mean tension only. It does not judge bending, the thread or fatigue.
- Friction has one coefficient. It does not depend on speed, pressure or direction.
- A case has a level above 1 only if every part is a block, a cylinder about the z axis or an eighth of a sphere. For all other parts no number describes the shape yet.

## How many elements a seat needs

An edge of a quadratic element with the length s follows a circle of radius r with an error of about 0.0235 r (s/2r)⁴. The parts press these waves flat, which takes a pressure of about E times the error divided by s. With few elements this is as much as the pressure of the fit itself, and the parts touch only in patches.

A steel shaft of 31 mm in an aluminium ring with 9.5 µm of interference was solved with tetrahedra. Lamé gives a pressing force of about 31 kN.

| Elements around the seat | Force along the axis | Pressing force from the stress in the parts | Pressing force from the contact pressure |
| ---: | --- | --- | --- |
| 11 | Exact | Not measured | 325 kN |
| 24 | Exact | 27 kN | 64 kN |

So the suggestion of 24 elements is enough for the forces between the parts. It is not enough for the contact pressure, and `contact.pressure-resolution` warns. For the pressure, use 18 to 24 elements for each quarter of the circle, best with a swept mesh of hexahedra. The press fits of the reference cases have that many and match Lamé within 1%.
