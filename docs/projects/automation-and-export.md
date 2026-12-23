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

In the desktop, use **File > Save picture or video**. From the command line, use `isogaze picture` and `isogaze movie`. These need no window. The dataset can be a result file or a project. A project is drawn with its filters.

```sh
isogaze picture result.vtu --out view.png --size 3840x2160 --field speed_m_s --background clear
isogaze picture result.vtu --out inside.png --volume 160 --background dark
isogaze picture project.json --out still.png --traced --samples 128
isogaze movie result.vtu --out turn.gif --orbit --size 960x540
isogaze movie series.pvd --out steps --time-steps
isogaze movie result.vtu --out flow.mp4 --particles velocity_m_s
```

A picture is a PNG with at most 7680 × 4320 pixels. CLI pictures and
videos default to 1920 × 1080. Desktop exports default to the current 3D
view's pixel dimensions. MP4 rounds odd view dimensions up to the next
even pixel. Exports fit and center the model at the chosen camera angle.
An orbit holds the same zoom through the turn. Every frame uses at least
four subpixel samples to smooth model and feature edges.

The default CLI and Python background is the desktop's light neutral
gray. Use `--background dark` for the dark theme's gray, or choose white,
black, or a custom hex color. Transparent PNG pictures and PNG sequences
keep their alpha channel. MP4 has no alpha channel, so a transparent MP4 is
refused before anything is written. `--component` accepts only a component
that the field has, and `--range` takes the minimum first. A picture that a
script saves names the SHA-256 of its source, the shown field and the
association in the PNG text entries `Isogaze-Source-SHA256`, `Isogaze-Field`
and `Isogaze-Association`. An entry without a value is left out. The legend shows the field, known unit, scale,
and values. Legend, axes, volume notes, and preview notes can be hidden.

| Video | Shows |
| --- | --- |
| Turn around | The camera makes one full turn, in 5 seconds at 30 frames per second by default |
| Time steps | Each time step once, with the filters of the project or of the desktop view. The color range covers all steps |
| Moving particles | Particles without mass travel from the inlet. Color gives speed in m/s using the active map, on a fixed range across the animation. Trails fade with age. The defaults are 5 seconds and 30 frames per second. Steady flow repeats one period of staggered releases. A time series traces one release through the changing flow |

A name that ends in `.gif` gives an animated GIF with at most 256 colors a frame. A name that ends in `.mp4` gives H.264 video with tagged BT.709 color. It needs `ffmpeg` on the computer and an even width and height. A name without an ending gives a folder with `frame_00001.png` and so on. When `ffmpeg` is missing or does not start, the command says so and writes nothing.

An existing file is refused unless `--overwrite` or **Replace it if it exists** is given. The result is made beside the destination and moved when it is complete, so a cancelled or failed export leaves the old file. In a folder, only the frames with the same names are replaced. Frames from a longer earlier video stay.

Limits:

- The view centers each time step on its own mesh. A mesh that moves as a whole looks still.
- The movie seeds a 9 × 9 inlet grid and skips nearly coincident particle
  heads. The same integration sets the position of each head and its
  trailing path. Each particle has the same radius, scaled to the model.
- Particle movies use a neutral shell with feature edges. An opaque solid
  shell starts at 13% opacity. A manually set opacity is retained.
- GIF stores delays in hundredths of a second. The exporter distributes
  rounding across frames, up to an effective 50 frames per second.
- There is no camera path other than one turn.
