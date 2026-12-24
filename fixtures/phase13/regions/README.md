# Region, contact and fluid fixtures

These shapes were made for the tests with the pinned gmsh image. They are not real products. The geometry service wrote each `.geometry.json` from the STEP file beside it. `cantilever.geometry.json` describes [`fixtures/phase07/mesh/cantilever.step`](../../phase07/mesh/README.md).

| File | Shape | Known values |
| --- | --- | --- |
| `blocks.step` | Four blocks around the first one | Body 2 touches it over 100 mm², body 3 has a gap of 0.2 mm, body 4 overlaps it by 0.1 mm and 20 mm³ |
| `housing.step` | Pipe with an inner radius of 10 mm and a length of 100 mm | Fluid volume of π × 10⁻⁵ m³ |
| `leaking-housing.step` | The same pipe with a side hole of 1 mm radius | Leak at x 11 mm, y 0, z 60 mm |
| `longer-cantilever.step` | The Phase 07 cantilever, 1.1 m long instead of 1.0 m | Tip deflection of an Euler–Bernoulli beam |
