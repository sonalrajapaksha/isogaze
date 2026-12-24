# Oil pipe pressure study

The original mesh series fails its order check. The reference is 27.84 Pa, with 1% relative tolerance. The order goal is 2 with a tolerance of 0.5. The reference, solver settings and limits are unchanged.

The product connector rerun used the same exported OpenFOAM meshes. The outlet is the zero pressure datum. The final column compares axial velocities in the first and last sections by matching the radius of each cell centre.

| Outer edges | Layers | Triangles per section | Inlet area (m²) | Pressure drop (Pa) | Absolute pressure error (Pa) | Maximum axial change (m/s) |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 20 | 8 | 86 | 7.72542486e-5 | 27.83870467 | 0.00129533 | 0.00129201 |
| 40 | 16 | 314 | 7.82172325e-5 | 27.80506581 | 0.03493419 | 0.00032330 |
| 56 | 23 | 604 | 7.83751333e-5 | 27.82084000 | 0.01916000 | 0.00016130 |

The coarse pressure happens to agree best even though the profile changes most and the inlet area is 1.64% small. The exact section area is 7.85398163e-5 m². At fixed mean velocity a smaller hydraulic radius raises the developed pressure gradient. The shape error and the discrete velocity error can therefore cancel. The radial and axial spacings both change in the original series. A separate same-section trial isolates axial spacing.

## Controlled axial trial

Only the number of extrusion layers changed in the following two reruns. The same section counts, inlet area and original pressure reference were checked.

| Circumference | 8 layers (Pa) | 16 layers (Pa) | Change (Pa) |
|---|---:|---:|---:|
| 20 edges, 86 triangles | 27.83870467 | 27.88915307 | +0.05044840 |
| 40 edges, 314 triangles | 27.78956361 | 27.80506581 | +0.01550220 |

The 20-edge case moves from 0.00130 Pa below the exact pressure to 0.04915 Pa above it when only the axial spacing changes. At 16 layers, changing the section from 20 to 40 edges lowers the prediction by 0.08409 Pa. Together these opposing shifts account for the 0.03364 Pa fall between the first two study levels. The coarse agreement is cancellation. The section area and the mesh-based inlet velocity both change with the transverse triangulation. The axial layer count explains a separate, independently measured part of the error. These runs leave the section and wall-gradient errors coupled. The order study remains failed at level 1.
