# B29 release experiments

The [attempts](geometry-profile.csv) use the original 30 seconds, 512 MiB and the same quality, area and volume thresholds. Each batch used one worker. The first eight visible part timeouts in file order with a measured mesh stage and under ten seconds in service import were selected before the experiments. The eight deliberately emphasize difficult parts.

| File | 1D | 2D | 3D | Netgen | Move corners | Order | Elastic | Straighten |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| vis-part-041-05e6dd2d.step | 1.90 | 0.94 | 0.57 | 3.99 | 0.81 | 1.42 | 8.10 | 0.76 |
| vis-part-042-13204370.step | 1.74 | 1.48 | 3.99 | 5.67 | 2.23 | 2.20 | 0.00 | 1.57 |
| vis-part-043-1b251185.step | 2.03 | 2.59 | 2.17 | 4.33 | 4.72 | 2.45 | 0.00 | 1.05 |
| vis-part-044-22beb4f4.step | 2.03 | 2.26 | 2.56 | 6.66 | 5.78 | 3.61 | 0.00 | 0.85 |
| vis-part-046-2fb2879e.step | 1.89 | 0.98 | 1.59 | 7.52 | 7.68 | 2.76 | 0.00 | 1.62 |
| vis-part-047-351e6a6b.step | 1.29 | 2.26 | 1.23 | 5.58 | 3.25 | 3.28 | 0.00 | 1.20 |
| vis-part-049-3d6d83d6.step | 0.99 | 1.27 | 1.02 | 4.38 | 3.39 | 1.61 | 7.50 | 0.46 |
| vis-part-050-42cd6e2e.step | 0.66 | 0.51 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 |

Times are seconds summed across completed calls. Zero means no completion marker. Timed out calls are censored. The Rust progress callback captured Gmsh stage timings and a monotonic clock measured explicit optimization and order changes. Repeated methods count each invocation. Netgen used 38.1 seconds versus 13.1 for tetrahedron generation. A release binary with timing enabled timed out on all eight. Three isolated launches of the cached Gmsh image with an empty command took 0.46, 0.36 and 0.31 seconds. The one-core grant precludes extra meshing threads. Separate workers retain their own memory and cancellation boundaries.

## Results by attempt

| Trial | Files | Pass | Timeouts | Quality refusal |
|---|---:|---:|---:|---:|
| Original release | 8 | 0 | 8 | 0 |
| Resource sizing | 8 | 0 | 6 | 2 |
| Linear optimization | 8 | 0 | 3 | 3 |
| Revised optimization | 8 | 0 | 3 | 4 |
| All original timeouts | 77 | 5 | 34 | 21 |
| Two seam retries | 2 | 0 | 0 | 0 |

The initial sizing target takes the smaller of 800 cells per second and 20 KiB per cell after reserving 64 MiB for import. That gives 22,937 planned cells in this grant. Actual cells and container memory remain independently checked. The unchanged hard cell cap includes any refinement. Mesh sizing entries identify changes per body.

The linear trial moved the corner repair before order elevation and tried HXT for large volumes. The next trial used the native optimizer on solid-quality jobs. A fallback without periodic pairing left one periodic refusal and hit memory on the other case. The later trial retained the size floor to bound the retry.

Across the 77 original timeouts, five passed and 34 still hit the deadline. Assembly 013 bodies 7–9 and 14–16 and assemblies 018 and 020 bodies 7–9 each retained tetrahedra. Each source volume was 2.35619e-6 m³. Relaxation changed 4.146 mm to 19.94–35.22 mm, leaving 54–69 cells in these bodies. The mesh captured only 44–58% of their volume. These solids were coarsened, and each remained present.
