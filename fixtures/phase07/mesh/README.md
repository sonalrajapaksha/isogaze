# Phase 07 mesh fixtures

Isogaze generated both STEP files with `tools/generate_phase07_geometry.py` in the pinned gmsh image. They contain no third-party geometry.

| File | Solid | Request |
| --- | --- | --- |
| `pipe.step` | Cylinder along x, radius 0.005 m, length 0.1 m | `pipe.json`, tetrahedra for OpenFOAM |
| `cantilever.step` | Box along x, 1 × 0.04 × 0.04 m | `cantilever.json`, C3D10 for CalculiX |

Run `python3 tools/generate_phase07_geometry.py --check` to rebuild the files and compare them with the committed copies. The script sets a fixed STEP timestamp and removes trailing spaces. `SHA256SUMS` holds the digests.
