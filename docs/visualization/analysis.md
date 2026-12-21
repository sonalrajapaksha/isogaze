# Linked charts, time and comparison

[Master §6](../archive/paraview-alternative-master-spec.md) · VIS-03, VIS-04

Charts support line, scatter, bar, histogram, and time/XY/probe series. Use titled axes with units and scientific scales, inspectable values and sources, tooltip precision, multiple axes with explicit scaling, and legends that carry selection identity. The virtual table keeps typed sorting and stable row identity. Brushing propagates stable IDs/time and selection group to linked views with origin information so feedback loops cannot reissue the same edit. Display decimation preserves extrema and remains independent of raw export.

Time controls show actual physical coordinates where known. Explicitly choose index or physical seek and nearest sample or interpolation when supported. Indicate requested versus displayed time while decoding. Prefetch near current direction within a frame lease; cancel obsolete requests, update only the newest, and preserve the last valid frame. Playback can skip display-only frames and exact animation export must process every requested frame. Keep animation, playback and dataset time distinct.

Comparison uses matched physical time or explicit mapping, declared units and frames and verified association/topology. Unequal topology supports side-by-side inspection; an exact difference requires compatibility or a validated interpolation method in P1. Linked views track camera, planes, time and selection independently. Test irregular spacing, out-of-range mapping, ambiguous matches, topology changes, raw export equality and linked brushing during sort and paging. Extend in P1 with richer chart families, dashboard panels, parameter grids, keyframes and render queues.
