# Region, contact and fluid fixtures

These shapes were made for the tests with the pinned gmsh image. They are not real products. The geometry service wrote each `.geometry.json` from the STEP file beside it. `cantilever.geometry.json` describes [`fixtures/phase07/mesh/cantilever.step`](../../phase07/mesh/README.md).

| File | Shape | Known values |
| --- | --- | --- |
| `blocks.step` | Four blocks around the first one | Body 2 touches it over 100 mm², body 3 has a gap of 0.2 mm, body 4 overlaps it by 0.1 mm and 20 mm³ |
| `housing.step` | Pipe with an inner radius of 10 mm and a length of 100 mm | Fluid volume of π × 10⁻⁵ m³ |
| `leaking-housing.step` | The same pipe with a side hole of 1 mm radius | Leak at x 11 mm, y 0, z 60 mm |
| `longer-cantilever.step` | The Phase 07 cantilever, 1.1 m long instead of 1.0 m | Tip deflection of an Euler–Bernoulli beam |

## Wide changes

`wide-changes.sha256` holds the checksums of 90 design changes. They were frozen and committed before the first match ran on them. The files are not in the repository.

| Family | Changes | Truth |
| --- | --- | --- |
| Enclosure and pump, 25 each | Sizes, moved, resized, added and removed holes, a rib or a groove that splits a face, the same undone, a turned part, and pairs of these | Each region is selected by the dimensions of the construction, on its own in both shapes |
| Two imported parts, 20 each | A groove, a drilled hole that is added, moved or removed, a groove that is undone, and a turned part | The record of the geometry kernel, which says what each cut made of each face |

The seed 1305 chose the two imported parts, `vis-part-086-2bea5891` and `vis-part-108-cf03b7f2`, from all visible parts of the corpus with one solid and 40 to 110 faces. It also chose every change and the 30 changes that were set aside without a run. A region that vanished has an empty truth.

One kind of change was left out on purpose: an equal hole removed in one place and added in another. Without feature history no method can tell it from a moved hole. See [the limits](../../../docs/pipeline/regions.md#what-the-shape-cannot-show).

```sh
python3 tools/generate_region_changes.py <corpus-visible> <made>
cargo run -p isogaze-pipeline --example region_truth -- <made>
python3 tools/freeze_region_changes.py <made> <visible> <held-out> <checksums>
```
