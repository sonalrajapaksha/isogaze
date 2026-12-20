# Interaction states and accessibility

[Master §3](../archive/paraview-alternative-master-spec.md) · UX-01 through UX-05

## Preview, commit and jobs

- Start at an empty workspace or restorable project. During import, expose indexing, reading, decode, compute, upload and render as stages. Show metadata and bounds as soon as available with an explicit quality label.
- Cheap edits such as camera and palette apply immediately. Computational edits enter Draft, explain impact, and use a debounced preview or explicit Run. Committed output stays visible with a stale label while work is pending.
- Cancel acknowledges independently of actual job termination. Keep the last committed result while queued or obsolete work drains. Publish only the latest matching revision. Report which results are unavailable after failure and how to recover.
- Filter discovery matches names, synonyms and analyst intent. Show allowed input kind, field association and components, cost class, method and a valid conversion when available. Validate graph cycles and port types before committing any edits.
- View tools include numeric plane/box/sphere/line inputs, snapping, camera modes, axes/scale/legend, measurements and annotations. Picking reports cell/point/block identity, coordinates, source or result field and interpolation method.

## Accessibility acceptance

All critical journeys must have keyboard routes with visible focus, discoverable shortcuts, names/roles/state exposed to platform assistive technology, and selection indications independent of hue. Restore focus to the initiating control after dialogs. In virtual lists keep focus recoverable across rows being recycled. Announce important state changes without narrating each progress update. Provide a table/inspector path for exact data behind a 3D or chart interaction. Check zoom and text scaling, focus contrast, color maps, dialogs, command palette, shortcut conflicts and platform screen-reader behavior.

Before preview sign-off, demonstrate keyboard open → field select → slice → probe → export using real data. Before P0 use the [B10 pilot and accessibility gate](../quality/benchmarks.md), including cancel, recovery, relink and device-fallback flows. Preserve a recording or written reproduction with OS, assistive technology and build version.
