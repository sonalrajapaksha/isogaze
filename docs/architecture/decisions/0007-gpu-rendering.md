# ADR 0007. Drawing with the graphics card

Accepted for the ParaView parity work on 24 December 2026 from tests and measurements on an Apple M2 with 8 GB of memory.

## Decision

The crate `isogaze-render` draws the 3D view with `wgpu` 30.0.2. The same version is already in the tree through `eframe`, so the desktop shares its device. The crate has no window. The desktop and the command line use the same code, and a picture from the command line needs no display.

The software path stays. It draws the same scene on the processor, takes over when no device is usable or a device is lost, and gives the tests a second answer. The view and the command line name the path in use.

| Subject | Choice | Reason and limit |
| --- | --- | --- |
| Overlapping see-through surfaces | Depth peeling with 8 layers, 4 while the camera moves | The order is correct for each pixel, also where surfaces cross. Layers after the eighth are left out. Weighted blending needs one pass, but its colors depend on the depth range |
| Volume | Values on a regular grid of at most 240 samples a side, drawn by ray marching between the peeled layers | It works for every solid cell that the app opens. It is an approximation, and the view states the grid size |
| Corners and shadows on the card | Occlusion from the depth of the picture, and a 2048 × 2048 shadow map with a light that moves for each sample | Fast and close to the traced picture. Occlusion does not know what is outside the picture. See-through surfaces neither cast nor receive shadows |
| Still picture | A path on the processor with a bounding-volume tree | Exact shadows and occlusion for the triangles in the view, no need for ray-tracing hardware. Up to 64 layers |
| Huge models | Outer faces only, prepared and copied to the card by a worker thread | The window goes on with the old picture. Copies go in parts of 8 MB, and the worker waits for each part, because one long copy also delays the frames of the window |
| Turning a huge model | A simpler model of at most 400,000 triangles, made by joining the corners inside each box of a grid, when a full frame needs more than 30 ms | Fast to make and right for any surface. Thin walls closer than one box can join. It is never picked or saved |
| Curved faces | Flat triangles along the true shape, 8, 4 or 2 parts for each edge, chosen once for the whole picture | No tessellation shader, which `wgpu` does not offer. Pictures, movies, picks and ray tracing share the triangles |
| Pictures larger than 1536 pixels | Tiles with one shared projection | Screen-space occlusion would leave seams, so such a picture is ray traced when occlusion is on |

## Measured frame times

`cargo run --release -p isogaze-render --example frame_times -- <solid|shell> <millions>` makes a curved block of hexahedra or a curved sheet of quadrilaterals. It draws at 1920 × 1080 with one sample, turns the camera 60 times, and waits for the card after each frame. The time includes the wait and excludes the window. Measured once on 24 December 2026 on an Apple M2 with 8 GB, while other builds used the computer.

| Model | Triangles drawn | Prepare once | First frame | Surface, median and slowest | Surface and edges, median | Processor, surface | Most memory |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1.0 million hexahedra | 120,000 | 157 ms | 13 ms | 1.1 and 3.1 ms | 1.4 ms | 7 ms | 0.4 GB |
| 5.0 million hexahedra | 350,892 | 1,907 ms | 24 ms | 2.2 and 6.9 ms | 2.9 ms | 12 ms | 1.9 GB |
| 1.0 million quadrilaterals | 2,000,000 | 220 ms | 112 ms | 9.7 and 11.1 ms | 10.2 ms | 67 ms | 0.7 GB |
| 5.0 million quadrilaterals | 9,999,392 | 1,371 ms | 1,046 ms | 45.7 and 52.7 ms | 45.8 ms | 208 ms | 3.2 GB |

The number of outer triangles sets the frame time, not the number of cells. The 5 million cell sheet runs at about 22 frames a second, which is below the 60 that a smooth view needs. A worker does "prepare once" and the upload, so the window does not wait for them. The table was measured before that change. The window was then held for the sum of both columns.

With the worker, the example measured these longest holds of the drawing thread on the same computer:

| Model | Longest hold during preparation and upload | First full frame after it |
| --- | ---: | ---: |
| 1.0 million hexahedra | 2.7 ms | 3 to 33 ms for all four models |
| 5.0 million hexahedra | 6 ms | |
| 1.0 million quadrilaterals | 4 to 9 ms | |
| 5.0 million quadrilaterals | 50 to 99 ms | |

The last model is above the aim of 50 ms and below 100 ms. A frame of its simpler model takes about 11 ms.

In the release window, opening an ASCII file with 1.0 million cells showed the picture 2.6 to 3.0 seconds after the start of the app, and added no gap of 50 ms or more between frames in three warm runs. The start of the app has two gaps of 200 to 430 ms, also without a model. A first run after a build was slower: 4.3 seconds, with one gap of 128 ms while the model opened.

Binary files with 5.0 million cells, with other builds running and the computer deep in swap: with raised memory limits, the full picture came after 19 seconds for hexahedra and 14 seconds for quadrilaterals, with a peak footprint of 1.4 and 2.8 GB. The quadrilaterals then had one gap of 333 ms, which is above the aim of 100 ms. With the limit that the app chose itself, the quadrilaterals were shown as the simpler model after 7.5 seconds with a peak of 0.8 GB, and the hexahedra were refused because 0.85 GB was needed and 0.58 GB was allowed.

## Dependencies

All were already in `Cargo.lock`. `isogaze-render` now names them directly.

| Crate | License | Use |
| --- | --- | --- |
| `wgpu` | MIT or Apache-2.0 | Metal, Vulkan and Direct3D 12 from one source |
| `bytemuck` | Zlib, Apache-2.0 or MIT | Checked views of plain data for upload |
| `pollster` | Apache-2.0 or MIT | Waits for the device without an async runtime |
| `png` | MIT or Apache-2.0 | Picture files |
| `weezl` | MIT or Apache-2.0 | LZW compression for GIF |
| `skrifa` | MIT or Apache-2.0 | Outlines of letters in exported pictures |
| `epaint_default_fonts` | MIT or Apache-2.0, fonts under OFL-1.1 and Ubuntu-font-1.0 | The Hack font that the desktop already carries |

Pictures use only the Hack font from that crate. Hack is under MIT and the Bitstream Vera license.

`ffmpeg` is not a dependency. MP4 export runs the program when the user has installed it. It is a separate process that receives pixels and is neither linked nor bundled.

## Consequences

- The tests compare both paths and skip with a message on a computer without a device. They ran on Metal only. Vulkan and Direct3D 12 are untested.
- Prepared triangles take 74 bytes each in memory and a similar amount on the card. A scene that does not fit in one buffer of the card goes to the software path.
- ParaView draws in parallel on many computers, compresses levels of detail and has path-traced materials. This decision covers none of these.
