# Perforated plate

Use the repository STEP input at fixtures/phase13/geometry/inch_plate/shape.step. The source thickness is half an inch. This is a smoke case. Require negative mean z displacement at x_max and a total vertical support reaction of 100 N within 0.1 N. These bounds check load direction and equilibrium only.

Run from the repository root with `isogaze geometry shell fixtures/phase13/geometry/inch_plate/shape.step fixtures/phase14-step-plate/case.json --skins face-3,face-5 --out plate.json`. CalculiX 2.23 gave 100 N at the root and −3.006526 µm at the loaded edge with 40 triangles.

With the even-skin option, a 6 mm size produced 714 triangles and a 100.0000068 N support reaction. The mean free-edge vertical displacement was −16.917465 µm. At 3 mm the 1844 triangles gave 100.0000084 N and −17.228757 µm. The relative change was 1.81%. This is a numerical sensitivity check. The initial 40 display triangles gave −3.006526 µm, so set the size explicitly before comparing displacements.

At 1.5 mm the same run produced 5383 triangles, 2807 nodes, a 100.0000086 N vertical reaction and −17.340401 µm mean free-edge motion. The last refinement changed that motion by 0.64%. This case checks the path from the original STEP file and support balance. No experimental value was used.
