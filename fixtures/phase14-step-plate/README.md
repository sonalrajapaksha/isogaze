# Perforated plate

Use the repository STEP input at fixtures/phase13/geometry/inch_plate/shape.step. The source thickness is half an inch. This is a smoke case. Require negative mean z displacement at x_max and a total vertical support reaction of 100 N within 0.1 N. These bounds check load direction and equilibrium only.

Run from the repository root with `isogaze geometry shell fixtures/phase13/geometry/inch_plate/shape.step fixtures/phase14-step-plate/case.json --skins face-3,face-5 --out plate.json`. CalculiX 2.23 gave 100 N at the root and −3.006526 µm at the loaded edge with 40 triangles.
