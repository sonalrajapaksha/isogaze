# Linked charts, time and comparison

[Master §6](../archive/paraview-alternative-master-spec.md) · VIS-03, VIS-04

Charts support line, scatter, bar, histogram, and time/XY/probe series. Use titled axes with units and scientific scales, inspectable values and sources, tooltip precision, multiple axes with explicit scaling, and legends that carry selection identity. The virtual table keeps typed sorting and stable row identity. Brushing propagates stable IDs/time and selection group to linked views with origin information so feedback loops cannot reissue the same edit. Display decimation preserves extrema and remains independent of raw export.

Time controls show actual physical coordinates where known. Explicitly choose index or physical seek and nearest sample or interpolation when supported. Indicate requested versus displayed time while decoding. Prefetch near current direction within a frame lease; cancel obsolete requests, update only the newest, and preserve the last valid frame. Playback can skip display-only frames and exact animation export must process every requested frame. Keep animation, playback and dataset time distinct.

Comparison uses matched physical time or explicit mapping, declared units and frames and verified association/topology. Unequal topology supports side-by-side inspection; an exact difference requires compatibility or a validated interpolation method in P1. Linked views track camera, planes, time and selection independently. Test irregular spacing, out-of-range mapping, ambiguous matches, topology changes, raw export equality and linked brushing during sort and paging. Extend in P1 with richer chart families, dashboard panels, parameter grids, keyframes and render queues.

## Field charts

Open **Plot > Field charts** and choose a line profile, histogram, scatter
plot, time history or mean bars. Select up to eight series fields with
compatible units. A scatter plot uses one association for both axes.
Vector fields are shown by magnitude. A line profile samples a straight
segment, using solid-cell interpolation, and leaves a gap when a sample
falls outside the mesh. Time history keeps a physical point fixed or uses
the same cell index in each frame. Histogram bins have equal widths,
including the upper boundary in the last bin. Mean bars average finite
tuples without area or volume weighting.

The **Use pick** controls take positions or a cell from the 3D view. Hover
over the chart to inspect raw values. Click on a sample with a position to
mark it in the viewport, or a time sample to seek to that frame. Log axes
require positive plotted values. CSV exports the raw samples, including
position and time when available. SVG and PNG export the plotted series,
title, and axes through the staged export path.

## Moving particles

Open **Temporal flow** in the viewport for a loaded time series, choose a
three-component velocity field, and select **Release from inlet**. The
existing time bar controls playback and seeking. Massless particles follow
one release. Pathlines show where that release has traveled. Streaklines
connect particles released at successive times from each original seed.
The viewport interpolates between accepted trajectory points and drops a
particle after its last valid sample.


On a steady dataset, run **Streamlines**, then use **Play particles** or
**Pause particles** in the viewport. The slider shows signed integration
time in seconds. Playback starts at the seeds and follows the stored
streamlines by interpolating between accepted positions. Particles
disappear when their individual traces end.

For animation frames, `SteadyParticleTrack::geometry_at` takes signed
integration time and `trace_geometry_at` takes physical series time.
Both return ordinary VTK vertex or polyline datasets that can be attached
to a render snapshot with `with_temporal_flow`.

Open **Charts** to see a default line profile below the 3D view. The
profile follows the longest extent through the mesh center and prefers
the point speed field when present. **Chart settings**, **Navigate chart**,
and **Export chart** open controls beside the plot.

Use **Zoom in**, **Zoom out**, the four **Pan** buttons, and **Reset chart
view** in **Navigate chart**. Drag the plot to pan with a pointer. The chart
retains the full data for export while you navigate. Focus the buttons with
Tab and activate them with Enter or Space. The previous and next sample
buttons provide the same value readout as pointer inspection. Choose
**Mark chart sample in 3D** for a spatial point or **Seek to chart sample**
for a history. A pick in the viewport highlights the spatially nearest
plotted sample when the chart contains positions. For a history with equal
positions, the displayed physical time breaks the tie.
