# Local scripting and macros

Install the Python package with `python -m pip install ./python` and put the
`isogaze` executable on PATH, or pass its path to `Session`. The package
works in scripts and notebooks and uses only Python's standard library.
If NumPy is installed, array reads return NumPy arrays in the source numeric
type. Floating-point nonfinite values travel as JSON nulls and become NaN in
NumPy.

```python
from isogaze import Session

with Session() as session:
    source = session.open("fixtures/phase-02/f-cube.vtu")
    boundary = source.filter(
        "threshold", field="pressure", minimum=0, maximum=1000,
    ).filter("surface")
    print(boundary.describe())
    xyz = boundary.array("points")
    pressure = boundary.array("pressure", association="point")
    boundary.save_data("boundary.vtp")
    boundary.save_picture("boundary.png")
    boundary.save_movie("boundary-orbit.mp4")
```

`save_picture` uses the shared anti-aliased renderer and fits the selected
chain output. `save_movie` uses the same export settings as the CLI. It
orbits the selected result by default. Pass `velocity="velocity_m_s"` to
trace particles through that result. For a time series, use the CLI
`movie --time-steps` or `movie --particles` directly on the series.
Both Python methods default to 1920 × 1080 with the light neutral-gray
background. Pass `background="dark"`, `"white"`, `"black"`, or
`"transparent"` for other backgrounds. MP4 requires FFmpeg.

Opening another source invalidates chains from the previous source.
`session.run_project(path)` runs a saved analysis workflow.
`session.run_project(path, solver=True)` explicitly invokes the existing
solver pipeline, including its normal authorization and project checks.
`session.read_report(path)` reads a persisted verification report from a
project. A probe returns sample values in `describe()` and has no geometry
arrays.

In the desktop, open **File → Macros** or search for **Open Macros** in the
command palette. Select **Start recording**, open supported datasets and
commit graph changes or select stored result frames, then select **Stop recording**. The recording saves
committed source and filter snapshots. It includes filter parameters and
input links. Enter a macro file path and use **Save macro** or **Replay macro**,
or enter a Python script path and use **Export Python**. Macro replay requires
the original dataset paths and uses exact graph execution.

## Stdio protocol version 1

`isogaze script` reads UTF-8 JSON, one request per line, and flushes one reply
per request. It opens no network listener. Each request has integer `version`
and `id` plus an `op` string. Replies echo `version` and `id` and contain
`result` or `error`. A malformed request can have a null reply ID. A request
over 256 KiB terminates the session after an error.

| Operation | Arguments |
| --- | --- |
| `hello` | Returns version and the scalar array page limit. |
| `filter_schema` | Returns the graph operation JSON Schema from the running executable. |
| `open` | `path`, optional PVD `frame` (default 0). Returns source description and session generation. Source node ID is 1. |
| `apply` | Current `generation` and `filters`, up to 64 saved filter definitions. Each definition includes `id` (7 or higher), `input` (source or preceding filter ID), `kind` and filter parameters. Returns result descriptions. |
| `describe` | `node` ID. Returns geometry counts, bounds, field schemas and applicable measures or probe values. |
| `array` | `node`, `array`, optional field `association` (`point` or `cell`). Geometry arrays are `points`, `cell_types`, `offsets` and `connectivity`. Optional tuple `offset` and `limit` select a page. Fields are flat interleaved values. |
| `save_data` | `node` and `path`. Extension selects the native writer. |
| `save_picture` | `node`, PNG `path`, `width`, `height` (up to 7680 × 4320), and optional `background`. The software renderer uses an automatically fitted camera with subpixel sampling. |
| `run_project` | `path`, optional boolean `solver` for explicit solver execution. |
| `read_report` | Project `path` containing a persisted verification report. |
| `close` | Ends the session, as does closing standard input. |

There is one active source and one result graph per process. A failed open or
evaluation preserves the previous state. The scalar array page limit is
500,000 values. Use `end` as the next tuple offset until it equals `length`.

Use `session.filter_schema()` for the exact filter parameter schema supported
by the running executable. The `source` operation is reserved for `open`.
A calculator, derivative and integral can form one chain.

```python
result = (
    source.filter("calculator", name="twice_pressure",
                  association="point", formula="pressure * 2")
    .filter("derivative", field="twice_pressure",
            association="point", quantity="gradient")
    .filter("integrate")
)
print(result.describe()["measures"])
```

The same graph operation schema covers `clip`, `convert`, `warp`,
`streamlines`, and the earlier surface, slice, contour, threshold and probe
filters. Macro replay retains filter parameters and parent links. Desktop
replay also restores the recorded frame and layer visibility, and the Python
export replays the graph on the recorded source frame.
