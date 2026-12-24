# Engineer’s visualization guide

Use this checkout’s fixtures for each example. Run commands from the repository root with `isogaze` on PATH. The desktop examples use the same input data.

## Open mesh data and solver results

```sh
out=$(mktemp -d)
isogaze inspect fixtures/frd/tetra-ascii.frd
isogaze validate fixtures/frd/tetra-binary.frd --time 2
isogaze convert fixtures/phase-02/f-cube.vtu "$out/cube-copy.vtu"
```

The file info lists two CalculiX steps. Open the FRD file in the desktop, move to frame 2 and choose **STRESS von Mises**. Choose **DISP** and **Magnitude** to see the size of the displacement. The solver records step time without a unit. Use the [reader and writer list](../data/formats.md) to choose a format that carries your fields and cell types.

## Save a solved case’s view

Open the solved case’s `project.json`, choose **Results**, and add **Streamlines** and **Clip**. Choose **File → Save** or press **Cmd+S** on macOS (**Ctrl+S** elsewhere). Open the same project again to see the saved filters, visible layers, colors, and camera on the solved result. Saving the view preserves the solver inputs and verification, and a new result runs the same filters. Check the model tree if a filter needs a field the new result lacks.

Isogaze asks before losing view edits and offers an autosaved version after an interruption. If Isogaze cannot reopen a source from a project, such as a multiblock leaf or a format read through the VTK adapter, **Save** is unavailable and Isogaze asks before discarding filters.

## Inspect, color and cut a model

Open `fixtures/phase-02/f-cube.vtu` and choose **Results**.

| Feature | Try it on the cube |
| --- | --- |
| Camera, picking and representations | Orbit the cube, change **Surface + Edges** to **Wireframe**, then return to **Surface + Edges** and select **Pick**. Click a face to read the cell number and pressure. |
| Color map and range | Color by **Pressure**. Set a custom range of 100 to 170 and set four steps. Toggle **Reverse** and check the legend. Enable logarithmic scale while the bounds stay positive. Edit a color point, set the missing-data color to gray and export the map as JSON. |
| Slice | Choose **Slice**, select **Z**, enter offset 0.5 and run. The slice has area 1 and carries the pressure and vector fields. |
| Contour and clipping | With the slice selected, add **Contour** at pressure 135. Select the source before adding **Clip**. A plane at X = 0.5 keeps half the volume. |
| Threshold, surface and probe | Add **Threshold** on cell pressure from 130 to 140 and run. The cube’s only cell remains. Add **Surface** to that output and use a **Probe** at (0.5, 0.5, 0.5) on the original cube for pressure 135. |

For an exact repeatable result, save this chain in `filters.json` in the current directory.

```json
{"nodes":[
  {"id":7,"input":1,"kind":"slice","normal":[0,0,1],"offset":0.5},
  {"id":8,"input":7,"kind":"contour","field":"pressure","value":135},
  {"id":9,"input":1,"kind":"clip","shape":{"type":"plane","normal":[1,0,0],"offset":0.5},"side":"inside"},
  {"id":10,"input":9,"kind":"calculator","name":"scaled","association":"point","formula":"pressure / 100"},
  {"id":11,"input":10,"kind":"derivative","field":"scaled","association":"point","quantity":"gradient"},
  {"id":12,"input":11,"kind":"convert","to":"cell"},
  {"id":13,"input":12,"kind":"integrate"},
  {"id":14,"input":1,"kind":"warp","by":{"type":"scalar","field":"pressure","direction":[0,0,1]},"scale":0.001}
]}
```

```sh
isogaze save-project "$PWD/fixtures/phase-02/f-cube.vtu" \
  --filters filters.json --out "$out/cube.isogaze.json"
isogaze execute "$out/cube.isogaze.json"
isogaze execute "$out/cube.isogaze.json" --node-vtu 8 > "$out/contour.vtu"
isogaze export "$out/cube.isogaze.json" \
  --slice-csv "$out/slice.csv" --figure-png "$out/history.png"
```

When a project has multiple non-empty slices, select the slice in the desktop outline
or give its node ID to the exporter. Use `--slice-node 9` with `--slice-csv` on the
command line, `slice_node=9` in Python's `Session.export_slice_csv`, or
`"slice_node": 9` in the agent's `export_result` request.

The calculator creates `scaled`, the gradient is (0.1, 0.2, 0.4), and conversion adds a cell value. Integration reports volume 0.5 before the separate warp. The warp shifts the source by pressure times 0.001 along Z. Its original outline and scale are visible in the desktop. For a contour of a cell field, add **Cell data to point data** before contouring. Failed branches have a reason in the model tree, and other branches can still run.

## Follow flow and compare time samples

```sh
isogaze history fixtures/phase-03/openfoam-channel/channel.pvd \
  --field p --point 2,0.5,0.5
```

The response reports pressure 116, 121, 128 and 114 at physical times 0, 0.25, 0.75 and 1.5. Open the channel series in the desktop. Choose **Streamlines** to trace from the inlet, then play the particles along the lines. Choose **Temporal flow** and release particles from the inlet for pathlines or streaklines that use the series.

In **Charts**, choose a pressure history and use a picked position. Select the sample at 0.75 to seek to that frame. Switch to a histogram to see the pressure distribution. For a profile, use two picked positions. Use a scatter plot to compare two fields of the same association, or mean bars for unweighted frame means. Export raw values as CSV and chart figures as SVG or PNG. The [chart reference](analysis.md) explains which results can be compared across time and where samples are missing.

## Export a view or animation

These examples save a transparent-background surface, a sampled volume and a
ray-traced still. Volume sampling is approximate and its grid size is
reported with the picture. Use **Appearance** in the desktop to compare
opacity, smooth normals, occlusion and shadows on the same cube.

```sh
isogaze picture fixtures/phase-02/f-cube.vtu --out "$out/surface.png" \
  --size 128x96 --field pressure --background clear
isogaze picture fixtures/phase-02/f-cube.vtu --out "$out/volume.png" \
  --size 128x96 --field pressure --volume 16 --background dark
isogaze picture fixtures/phase-02/f-cube.vtu --out "$out/traced.png" \
  --size 128x96 --traced --samples 4
isogaze movie fixtures/phase-02/f-cube.vtu --out "$out/turn.gif" \
  --orbit --frames 6 --fps 6 --size 128x96
isogaze movie fixtures/phase-03/openfoam-channel/channel.pvd \
  --out "$out/steps" --time-steps --size 128x96
```

The GIF has six frames. The image sequence has four frames, one for each
stored channel time. The [export reference](../projects/automation-and-export.md)
also covers MP4.

## Automate a cut

Use the [local Python package](../platform/scripting.md) to open the same cube and read the four pressure tuples on its slice.

```python
from isogaze import Session

with Session() as session:
    source = session.open("fixtures/phase-02/f-cube.vtu")
    section = source.filter("slice", normal=[0, 0, 1], offset=0.5)
    pressure = section.array("pressure", association="point")
    assert len(pressure) == 4
    section.save_data("section.vtp")
    section.save_picture("section.png")
```

For the desktop equivalent, search for **Open Macros** in the command palette, start recording, open the cube and run a slice. Stop recording and use **Save macro**, **Replay macro**, or **Export Python**. Replay needs the original source path. A macro holds at most 128 steps with at most 64 filters each. When a step does not fit or cannot be replayed, the recording stops and the Macros panel gives the reason.

## Process separate mesh pieces

Follow the [partition example](../platform/compute.md#running-a-partition-plan) with two pieces that have UInt64 `global_point_id` point fields. Use **whole-cell plane clip** and **integrate** in the local chain. Put gradient or streamlines in the joined chain when the calculation needs adjacent cells. Compare the reported measures with a run on the same mesh in one piece. Native workers run without a remote host, and a plan can compose their pictures by depth.

For two triangles meeting at an edge, use point IDs `1, 2, 3` in the first piece and `2, 4, 3` in the second. With unit-square coordinates and a whole-cell plane clip at X = 0.5, both triangles reach the retained side. Run the following on plans for the two pieces and the same mesh in one piece. Both reports should give area 1 and the two PNGs should match.

```sh
isogaze partition two.json > two-report.json
isogaze partition one.json > one-report.json
cmp two-report.json one-report.json
cmp two.png one.png
```

## Run an approved local reader

For a trusted reader and matching [manifest](../platform/extensions.md#explicit-local-plugins) named `vtk-copy`, use a private test registry. The example reader copies a VTU unchanged, so the result has eight points and one cell.

```sh
export ISOGAZE_PLUGIN_ROOT="$out/registry"
isogaze plugin install "$out/plugin.json"
isogaze plugin enable vtk-copy
isogaze plugin run vtk-copy "$out/cube-copy.vtu" "$out/plugin-result.vtu"
isogaze plugin disable vtk-copy
isogaze validate "$out/plugin-result.vtu"
```

Opening a source or project leaves plugins idle. Install and enable a known executable before invoking it explicitly.
