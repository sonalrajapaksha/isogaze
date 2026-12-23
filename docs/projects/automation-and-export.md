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

## Pictures and videos

Use `--log-scale` with a field whose values are positive and vary. A
constant field, values at or below zero, or invalid range bounds stop the
export before it writes the output file.

In the desktop, use **Appearance > Save picture or video**. From the command line, use `isogaze picture` and `isogaze movie`. These need no window. The dataset can be a result file or a project. A project is drawn with its filters.

```sh
isogaze picture result.vtu --out view.png --size 3840x2160 --field speed_m_s --background clear
isogaze picture result.vtu --out inside.png --volume 160 --background dark
isogaze picture project.json --out still.png --traced --samples 128
isogaze movie result.vtu --out turn.gif --orbit --frames 72 --fps 24
isogaze movie series.pvd --out steps --time-steps
isogaze movie result.vtu --out flow.mp4 --particles velocity_m_s
```

A picture is a PNG file with at most 7680 × 4320 pixels. The background can be one color or transparent. The legend, the axes, the volume note and a note on a preview are part of the picture unless they are switched off.

| Video | Shows |
| --- | --- |
| Turn around | The camera makes one full turn |
| Time steps | Each time step once, with the filters of the project or of the desktop view. The color range covers all steps |
| Moving particles | Particles without mass that start at the inlet, with a tail that shows the last 6 % of the time shown. A longer tail means a faster particle. One time step repeats without a jump, with six releases at equal distances in time. Several time steps give one release that follows the changing flow |

A name that ends in `.gif` gives an animated GIF with at most 256 colors a frame. A name that ends in `.mp4` gives H.264 video. It needs `ffmpeg` on the computer and an even width and height. A name without an ending gives a folder with `frame_00001.png` and so on. When `ffmpeg` is missing or does not start, the command says so and writes nothing.

An existing file is refused unless `--overwrite` or **Replace it if it exists** is given. The result is made beside the destination and moved when it is complete, so a cancelled or failed export leaves the old file. In a folder, only the frames with the same names are replaced. Frames from a longer earlier video stay.

Limits:

- The view centers each time step on its own mesh. A mesh that moves as a whole looks still.
- Particles use the 9 × 9 grid at the inlet. Other seeds are for streamlines in the desktop.
- For moving particles, a solid model that is not see-through is drawn at 20 % opacity.
- A GIF holds times in hundredths of a second, so its speed can differ slightly from the chosen one.
- There is no camera path other than one turn.
