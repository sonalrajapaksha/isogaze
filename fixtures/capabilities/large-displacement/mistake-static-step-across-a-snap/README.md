# Seeded mistake: `mistake-static-step-across-a-snap`

- **Capability:** `large-displacement`
- **Mistake:** A steel arch of 40 degrees with clamped ends (radius 0.5 m, thickness 2 mm) gets a pressure of 1 MPa in a static step. The arch snaps through before the full load, and no static path leads there.
- **Expected:** The solve stops. The message names the reached share of the load, the place of the largest force without balance, the smaller first step that was tried, and a start with inertia as the last way out.
