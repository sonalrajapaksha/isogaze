# Phase 07 mesh fixtures

Isogaze generated both STEP files with `tools/generate_phase07_geometry.py` in the pinned gmsh image. They contain no third-party geometry.

| File | Solid | Request |
| --- | --- | --- |
| `pipe.step` | Cylinder along x, radius 0.005 m, length 0.1 m | `pipe-swept.json`, swept prisms for OpenFOAM. Use this for any straight pipe |
| | | `pipe.json`, tetrahedra for OpenFOAM, which the connector solves on their median dual |
| `cantilever.step` | Box along x, 1 × 0.04 × 0.04 m | `cantilever.json`, C3D10 for CalculiX |

Run `python3 tools/generate_phase07_geometry.py --check` to rebuild the files and compare them with the committed copies. The script sets a fixed STEP timestamp and removes trailing spaces. `SHA256SUMS` holds the digests.

## Change of the tetrahedral pipe request

`pipe.json` had a maximum size of 1.2 mm until the connector started to solve tetrahedral meshes on their median dual. With the new method that mesh gives −3.23% at Re 20, outside the 3% limit of `step_pipe_meshed_by_gmsh_passes_every_check`. The limit did not change. The request now uses 0.8 mm, which gives −1.5%.

The 1.2 mm mesh gave −0.8% with the old method because two errors cancelled: convection errors raised the drop and errors in the face-normal gradient lowered it. The same mesh and method gave +5% at Re 200 and +26% at Re 1500. The new method has a second-order error of one sign at Re 20: −4.8%, −3.1%, −1.5% and −0.9% at 1.6, 1.2, 0.8 and 0.6 mm. Eight cells across a diameter are too few for it. See `docs/science/held-out-accuracy.md`.
