# CLI, Python, exact exports and reports

[Master §§9–10](../archive/paraview-alternative-master-spec.md) · API-01, EXP-01, EXP-02

The CLI supports inspect, validate, convert, execute, benchmark and export. Accept declarative graphs/projects and route to the same planner and kernels as the GUI. JSON mode has no human progress text on stdout; send diagnostics to stderr. Document stable exit categories for success, invalid input, unsupported capability, cancelled job, runtime and I/O failures. Integrate signal cancellation. P0 Python offers build/execute/inspect/export with the same semantic rules and optional installation. P1 adds typed exchange, event subscriptions, sweeps, reusable pipelines and reporting.

| Output | Acceptance |
| --- | --- |
| Simulation and extracts | VTK-family or applicable surfaces and columns. Verify selected time/ROI/arrays, topology, counts, values, precision and association. List actual lossy semantics before export to a weaker format. |
| Tables | CSV/Parquet with documented null, numeric and unit rules; full requested samples independently of chart decimation. |
| Figures | PNG/TIFF requested resolution, DPI metadata, background and color settings. Charts and annotations PDF/SVG when true vector; identify embedded 3D raster output. |
| Animation | Enumerate exact requested frames/times and write an image sequence. Optional video encoding only through documented supported/licensed codecs. |

Export writes staged output and validates it before commit. Agree on overwrite and multi-file completion semantics before running. Cancellation and error leave previous destinations valid. Export provenance includes source identity, software/operation version, parameters, precision, backend, requested and effective quality, resolution, frames/units, timestamp and warnings. Verify checksums and expected output metadata. P1 adds publication layouts, captions, reusable reports, remote exports, snapshots and glTF with explicit loss. P2 adds a web viewer for supported scenes or authenticated rendered sessions.
