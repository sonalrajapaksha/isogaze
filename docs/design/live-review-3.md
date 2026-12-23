# Live review 3

[Proposal session integration](proposal-session-merge.md)

## Release camera measurements

The native WGPU runner loads the same source and sends the same 240 camera inputs on all three builds. It starts after 240 warm-up frames and alternates 15-frame left, up, right and down runs. The logical window is 1280 × 800. The timing starts before `DesktopApp::ui` and includes the software raster and texture submission to egui. It excludes GPU presentation. The baseline uses a temporary source archive of `a830d7f` with the benchmark example added. The reference application source is untouched. The stage 2 control uses a separate archive of `523e825`. Runner source and raw logs are in the handoff under `reviews/live-review-3/`.

| Fixture | a830d7f release p50 / p95 / max | Stage 2 release p50 / p95 / max | Tuned release p50 / p95 / max | Tuned release frames over 33 ms | Tuned release sharpen time |
| --- | --- | --- | --- | --- | --- |
| OpenFOAM channel | 4.27 / 5.82 / 7.18 ms | 4.80 / 6.16 / 38.64 ms | 0.93 / 4.34 / 5.60 ms | 0 / 240 | 102 ms |
| 180 × 180 quads, 64,800 triangles | 6.98 / 8.68 / 11.63 ms | 8.63 / 9.39 / 31.42 ms | 3.32 / 7.22 / 11.96 ms | 0 / 240 | 106 ms |
| 707 × 707 quads, 999,698 triangles | 61.11 / 75.07 / 116.11 ms | 68.12 / 78.81 / 111.08 ms | 7.59 / 8.01 / 30.07 ms | 0 / 240 | 120 ms |

Sharpen time runs from the start of the final camera input until the UI next reports the full backing raster after rendering. The motion buffer starts at the old pixel budget and reduces density from the previous draw cost if the draw exceeds 12 ms. The full image returns after an 80 ms movement pause plus scheduling and rendering time. An unchanged camera, theme, scene and raster size reuse the last upload. Picking still uses the full allowed raster and exact source values.

Camera frames project each referenced mesh vertex once and reuse the projected coordinates across triangles, lines and points. Empty pixel-center bounds reject triangles before rasterization. During motion, closed faces can be culled from outside the mesh bounds and subpixel surface edges can be deferred. Open surfaces and explicit wireframe stay double-sided. The renderer uses a single thread because the desktop has no raster thread pool. Picking tests compare source IDs per pixel and check that culled back faces leave the visible cube unchanged.

The tuned CPU work meets the 20 ms B07 figure at p95 for these samples. An earlier tuned release run recorded a 36.71 ms motion frame and 8.95 ms p95 on the million-triangle fixture. In the final repeat, sharpening itself peaked at 39.30 ms in that fixture. Native GPU presentation was outside the timer. The stage 2 million-triangle figure of 554 ms p95 measured the debug build.

Release peak RSS on the three final runs was 161.2, 168.0 and 334.0 MiB. The equivalent baseline release runs measured 110.7, 125.3 and 366.4 MiB. The full backing raster still raises peak RSS on the channel and the 180 × 180 mesh.

## Visual changes

- The folded bay has one arrow. The close-all control is available again when the bay expands. Active tabs scroll into view when their selection or available width changes. Wheel scrolling over the tab bar and the Panels menu stay available.
- The tab strip no longer reserves a separate scrollbar row. The viewport controls sit directly below its tab.
- Plot summaries name the sample mean, time-weighted mean, integral and committed slice measurements. Exact plot details retain the source attributes, raw measurements, quality key and complete graph signature. The sample table displays a count, fits all four channel rows, and explains how to access further rows on longer histories.
- Scientific tables use a consistent header weight and align time headers to the decimal column. Verification evidence uses Value and Unit. The historical result reason starts with a capital.
- The Pipeline controls share one row. Review screenshots and mockup pairs are updated in `design-screenshots/live/`.

Local Agent Review timestamps still require a direct desktop dependency with platform time zone support. `Cargo.lock` already includes `jiff 1.1.1` through `rmcp`, with `jiff-core` and `jiff-static` at the same version. UTC remains visible and the original submission timestamp remains available on hover.

The desktop suite passed 91 library tests and the gallery test. Formatting, host and Windows-target Clippy, and the spec checks also passed. The proposals logic merge awaits the coordinator's final commit.
