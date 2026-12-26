# Sizes and refinement

Call `GeometryDocument::plan_size` with a target spacing in metres, measured contact widths in metres and a cell ceiling. It uses the smallest of the target, one third of each width, one eighth of each body diagonal and twice its volume divided by surface area. Each body has its own bulk spacing. If the estimate exceeds the budget, the planner raises the smallest spacings first. Compare target_m with size_m on each body and curved face to see where resolution was lost. Gmsh uses 24 segments per turn locally on curved surfaces. For each curved face the plan adds one layer of the excess tetrahedra at that local size over the bulk estimate. The volume-to-area rule approximates thickness for wide thin plates. It can miss local webs. Estimated tetrahedra equal volume divided by the volume of a regular tetrahedron of that edge size, rounded up. Check the actual count and source digest with `SizePlan::check_result` before export. A size target is a spatial resolution, with no guarantee on stress accuracy.

Pass the STEP path relative to the geometry root to `tetra_request` and use `MeshJob::new` and the supervised Gmsh connector. Closed solids and their faces supply volume and boundary names. Each body in a multi-solid product is selected by its measured bounds. Check the digest of the actual meshed shape against `source.shape_sha256` after applying repairs. The CAD face selector checks area within one part per million and centre of mass within the selection tolerance. It requires exactly one match. Bounds that contain several solids remain ambiguous and stop volume selection. A rectangular axis-aligned solid also supports `sweep_block` for quadratic hexes or `flow_sweep` for an OpenFOAM prism request across opposite ends. The latter has uniform axial layers.

For rectangular stock `reduce_block` constructs a centreline with rectangular section or a midsurface with thickness at a 10:1 aspect ratio. Ambiguous stock is refused. These are inspection meshes. Calling `require_solver` refuses both until the engine has the corresponding elements.

For small cracks `GeometryView::wrap_seams` snaps tessellated vertices to a grid and requires two oppositely directed uses per edge. Corresponding triangles move by at most the maximum vertex displacement by convex interpolation. The reported bound adds the source tessellation deviation. Inspect intersections and approve the changed surface before use. Large gaps and collapsed triangles need repair.

## Static refinement

Compare two successful solves on the same design with identical supports, material and loads. Use `GeometryDocument::refine_static` with the finer plan, the coarse and fine static evidence, a fractional target and the remaining cell allowance. The indicator is the change in maximum displacement divided by its fine magnitude. It assumes comparable peak locations. The next global edge size scales with the square root of target over indicator, constrained to 50–90% of the last size. Check at least three levels independently for rate. A peak on two planar regions at a unique concave straight edge returns the edge ID and stops peak-driven refinement. A singular point stress cannot justify a shape edit. Evaluate compliance or displacement away from that edge.

The independent CalculiX study in `tools/mesher/static_study.py` halves in-plane spacing on a quarter plate with a circular hole and a re-entrant L. It compares work under distributed traction. A single solid layer through thickness and a symmetry condition on the bottom are common to every level. The study measures in-plane convergence only.

For near-wall flow, call `MeshJob::with_wall_spacing` before staging a sweep. The requested transverse spacing must be smaller than the bulk edge length. The section uses all perimeter curves with a Gmsh boundary layer field, growth factor 1.2 and total requested width capped at the lesser of five first spacings and one bulk edge. The extrusion carries those triangles along the duct. Inspect the resulting first interior distances and quality before accepting. The uniform sweep remains the default for existing requests.

### Reading static evidence

A maximum at an edge tagged concave and shared by exactly two planes is a potential elastic singularity when the nodal coordinates lie on the line within modelling tolerance. The CAD edge ID identifies the location for inspection. A fillet has a finite radius and needs its own curvature-resolved comparison. Constraint and force membership describe the boundary conditions at a peak. A unique shape cause requires review of the load path.

### CalculiX 2.23 results

Run `python3 tools/mesher/static_study.py` with the pinned local CalculiX image. Both plates have thickness 0.1 m, elastic modulus 210000 Pa and Poisson ratio 0.3. The quarter plate occupies the unit square outside a radius 0.25 m hole at the origin, with symmetry on both coordinate planes. The L occupies a 2 m square with its upper right metre square removed. Its left end is held in plane. Both carry 1 Pa in the positive x direction on the lower half metre of the right end.

| Divisions | Quarter plate work (J) | L work (J) |
| ---: | ---: | ---: |
| 8 | 5.55155685e-7 | 3.99518675e-7 |
| 16 | 5.58886958e-7 | 4.01626547e-7 |
| 32 | 5.60038061e-7 | 4.02350685e-7 |
| 64 | 5.60346513e-7 | 4.02602704e-7 |

The base-two log of successive absolute work-change ratios gives 1.70 then 1.90 for the plate and 1.54 then 1.52 for the L. Linear bricks approach second order in work for smooth solutions. The L has a re-entrant edge at x = y = 1 m. The clamp ends and the traction discontinuity also limit regularity. These values measure changes between meshes. They do not establish an exact continuum error or a universal convergence exponent for corners. The study uses independent generated decks and measures work, while the pipeline decision checks local mesh sizes, changes and estimated remaining errors.

## Locating a failed tetrahedron

`MeshResult::worst_tetrahedron()` reports the zero-based index and four-corner centre of the cell with the lowest pipeline scaled Jacobian. Aspect ratio and distortion refer to this cell. The maxima for the complete mesh may lie elsewhere. Use `MeshJob::refine_worst` with the same request, source digest and capacity for a conservative eightfold increase. The Gmsh ball halves the bulk size near the cell and blends back over two bulk lengths. Stage and run again and measure the result against all original limits. A retry can move the defect or leave it unchanged.

On public vis-part-047 the independent linear benchmark reproduced 0.00001655 at 7,933 tetrahedra. Frontal-Delaunay and Delaunay surface generation, HXT volume generation and node relocation retained the same minimum. Sampling curve 225 with a distance field down to one five-hundredth of the bounding diagonal produced 0.00001724 at 13,418 cells. The offending cell touched two CAD vertices, an edge and a surface. The shortest CAD edge measured 0.325 micrometres on a 55.2 mm diagonal. The part still fails and requires a review of the source features. The independent benchmark uses an unnormalised determinant and an inradius aspect ratio. The pipeline uses a regular-tetrahedron normalisation, edge-length ratio and quadratic mapping check.

## Flat cells in thin walls

A thin wall has almost no nodes inside, so Gmsh leaves flat cells in it at every mesh size. If a quadratic solid mesh has a cell with a scaled Jacobian below 0.2 or an angle skew above 0.75, Gmsh optimises the cells once more with Netgen, unless the job has quality limits of its own. After that `gmsh/relocate.py` moves nodes. It stops when every cell is 1.3 times better than both limits or nothing improves, after at most 25 sweeps. A node inside a solid may move in every direction, a node inside a flat face only within that face, and a node on a straight edge only along that edge. Nodes on corners, curved edges and round faces stay. A move counts only if the worst cell around the node gets better, so no cell can turn over. The limit of 0.2 is unchanged, and a mesh that already meets it is not touched.

The repair runs only when the finished quadratic mesh misses the limits of its job. A job without limits of its own uses the two values above. A job with `solid_quality`, such as one from the B29 runner, moves nodes only until its own limits are met with the same margin, and it does not judge the angle skew. B29 asks for 0.05, so its meshes keep flatter cells than the 0.2 of a solver job. Do not read a B29 pass as a mesh that a solver job accepts.

Time of the repair for the B29 limits, on one core of the project computer on 25 December 2026:

| Part | Cells | Aimed at 0.2 | Aimed at the limit of the job |
| --- | ---: | ---: | ---: |
| Part 107 | 21,270 | 2.6 s | 0.17 s |
| Part 111 | 66,070 | 18.9 s | 0.27 s |

Measured on 25 December 2026 with the pinned image and one core. These numbers are from the first version, which moved no nodes on straight edges and did not look at the angles:

| Shape | Size, divisions per turn | Cells | Below 0.2 before | After |
| --- | --- | ---: | ---: | ---: |
| Bracket with a 4 mm plate | 4.4 mm, 16 | 8,166 | 211 | 0 |
| The same | 3.3 mm, 24 | 17,353 | 429 | 0 |
| The same | 4.4 mm, 24 | 12,185 | 275 | 13 |
| Enclosure with 2 mm walls | 3 mm, 16 | 74,328 | 1,172 | 15 |
| Pump casing with round walls | 3.5 mm, 16 | 40,961 | 684 | 261 |

A version that also moved nodes along cylinders left more bad cells in the pump, 407 instead of 340, and made quadratic cells near zero on two shapes. It was removed.

### Straight edges at a cusp

Where an arc runs smoothly into a line, the angle between them is zero. A quadratic cell with exact curved edges has a value near zero in that corner, for every mesh size. When an attempt fails for a job with `solid_quality`, `straighten_edges` makes the edges of such cells straight, if the cell then meets the limit. The surface of the mesh moves there. `MeshResult.straight_edges` gives the number of edges and the largest move, and the B29 report lists them as a simplification. A solver job gets them only after the local repair, and only for at most one edge in 100 cells. The answer to a draft solve then has `straight_edges` under `mesh`.

Measured on 25 December 2026 for the B29 limits. The time covers the whole mesh step on one core.

| Part | Accepted after | Edges | Largest move | Time | Time with both attempts first |
| --- | --- | ---: | ---: | ---: | ---: |
| Part 105 | first attempt | 40 | 9.4 micrometres | 1.4 s | 2.7 s |
| Part 108 | first attempt | 10 | 24 micrometres | 4.7 s | 8.1 s |
| Part 116 | second attempt | 4 | 36 micrometres | 28.9 s | 31.6 s |

Without straight edges, the lowest value of parts 105 and 108 stays at 0.0004.

On part 109 the step does not help, because the part has an edge of 9 micrometres.

### Curved cells and the second attempt

A quadratic cell beside a round hole can fail although its corners are good, because its curved edge cuts deep into it. `mesh.py` measures the finished quadratic mesh with the rule of the pipeline, which is the corner Jacobian times the curvature ratio, and the angle limit. It acts only when that fails.

1. It spreads the curvature into the neighbour cells with the `HighOrderElastic` step of Gmsh. Nodes on the surface stay. This step needs much memory, so a mesh with more than 40,000 cells skips it.
2. If the mesh still fails, `gmsh/curved.py` moves the nodes of the poor cells on the finished quadratic mesh. A node inside the solid may move in every direction, a node on a face only along that face, and a node on a curve only along that curve. Each moved surface node is projected back onto its own face or curve, so the shape of the part does not change. Corner nodes move first and take half of the step to their middle nodes. Then the middle nodes move alone, by at most a fifth of the edge length away from the middle, because the solver input allows a quarter. A move counts only if the worst cell around the node gets better by the rule of the pipeline. CAD vertices stay. A job with `solid_quality` skips this step.
   A solver job tries the [local repair](#local-repair-of-the-connections) before these steps, because it is faster.
3. If the mesh still fails, it starts again with the other surface method and repeats the repair and the earlier steps. The first attempt uses Frontal-Delaunay and the second MeshAdapt. The table below was measured when the order was the other way round.

A job with limits of its own gets straight edges at a cusp after each attempt, as described above. The second attempt cannot open an angle of zero, so it starts only when the straight edges are not enough.

Measured with 16 divisions per turn. Every shape passes at the last step.

| Shape | Size | First mesh, lowest value | After the elastic step | Frontal-Delaunay with the elastic step |
| --- | --- | ---: | ---: | ---: |
| Bracket with a rib | 4.4 mm | 0.187 | 0.201 | not needed, 0.234 |
| Bracket with a rounded joint | 4.4 mm | 0.114 | 0.168 | 0.206 |
| Bracket with a flat arm | 5 mm | 0.148 | 0.225 | not needed, 0.252 |
| Bracket with a deep rib | 5 mm | 0.105 | 0.196 | 0.232 |

A mesh that meets the limits at first is written as Gmsh made it.

With angles and straight edges in the repair, two assemblies at 6 mm and 12 divisions per turn improved but still failed. The enclosure went from 80 bad cells to 52, and the pump from 111 to 57. Such shapes need a simpler detail or thicker walls.

Two more ideas did not help on a pump with a pipe and a shaft bore, which kept 5 bad cells of 19,170 at 5 mm:

- The `HighOrder` step of Gmsh after the elastic step changed none of the bad cells, with thresholds of 0.3 to 0.5.
- A repair goal of 1.8 instead of 1.3 took 40 s instead of 3 s and left the same 5 cells.

The cells that remain touch round faces, whose nodes do not move in this first repair. Step 2 above was added for them. It repairs these meshes, which failed before, at the unchanged limit of 0.2. The time is for one core.

| Shape | Size, divisions per turn | Cells | Below a limit before | After | Lowest value | Time |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Bracket, first shape | 5 mm, 10 | 8,578 | 11 | 0 | 0.2205 | 0.3 s |
| Bracket, thicker arm | 5 mm, 10 | 13,335 | 19 | 0 | 0.2202 | 0.4 s |
| Enclosure | 8.2 mm, 12 | 13,060 | 7 | 0 | above 0.2 | 0.3 s |
| Pump | 5 mm, 12 | 20,380 | 6 | 0 | above 0.2 | 0.3 s |
| Pump, longer hub | 7.5 mm, 8 | 9,526 | 12 | 0 | 0.2064 | 0.6 s |

In all these meshes most bad cells had good corners and failed only because a curved edge cut into them. The step does not repair a mesh whose cells are much longer than a wall is thick. The enclosure at 9.5 mm with 3 mm walls keeps about 300 flat cells.

### Local repair of the connections

The steps above only move nodes. Some cells stay bad for every position of their nodes, for example a flat cell on a face that is narrower than the cell size. `gmsh/repair.py` changes how the cells are connected. It takes the worst cells first and tries these changes on each one: merge two nodes, remove an edge, swap a face, move a node, and split an edge. A node on a CAD curve moves only along that curve, a node on a face only along the face, and a CAD corner stays. It accepts a change only if the worst cell in the changed group gets better, so no cell can turn over. It stops when every cell is 5% better than the limits. When no change helps a cell, it first improves the cells around it and then tries again, up to three times. After that it splits the longest edge of the cell, even if the cells get worse for the moment. A long triangle on a narrow strip needs two such splits before it gets better. At most 60 of these splits are allowed in one mesh, and the final check of all cells is the same.

The repair remembers each surface point that it removes or moves, and the middle of each surface edge that it replaces. After every change, each of these points must be close to the new surface. A new triangle takes the name of the old face that its centre is closest to, so a tiny face cannot spread over its neighbours. A node where three or more edges meet can slide along one of them under the same rule. In the finer mesh of the enclosure, the last 4 bad cells of 36,632 were at such nodes, and with this rule none is left. They are at a knife edge, where a rounding runs into a face without an angle, so the solid has no thickness at its end. The repair does not solve every knife edge: in a plate of 3 x 94 x 50 mm with one such rounding, 47 to 62 cells stay outside the limits for elements of 2 mm and 4 mm, and the mesh is refused. The knife edge must then be removed from the geometry. The largest allowed distance is the smaller of the two in the table. The repair ends after 200 visits plus 4 for each poor cell, and not after a time, so a busy computer gives the same mesh. The mesh must then meet the limits of its job.

| Job | Share of the diagonal | Share of volume divided by area |
| --- | ---: | ---: |
| With `solid_quality`, such as B29 | 0.003 | 0.2 |
| Solver job | 0.0001 | 0.01 |

Nodes that two bodies share stay where they are. The log line `isogaze_repaired_cells` gives the number of changes and the largest distance of such a point to the new surface. `MeshResult.repaired_cells` has both numbers. The B29 report lists them as a simplification, and the answer to a draft solve has them under `mesh`.

Measured on 26 December 2026 on the first Gmsh mesh of 29 public parts that failed the B29 limits, with 3,394 to 130,005 cells. The repair removed all bad cells in 26 of them and needed 0.1 to 2.8 s of processor time. Parts 055, 056 and 074 kept a few. An earlier version did not check the middles of the edges and could cut off a piece of a sharp edge without noticing it.

When a corner moves, the middle nodes of its edges are computed again. A version before 26 December kept them, which bent the edges by half of the move and made good cells fail.

### Steps that are much smaller than the elements

A step of 0.2 mm has edges of 0.2 mm. Every cell at such an edge needs short other edges as well, because an angle below 15° fails the skew limit. A solver job therefore works in this order. Each step runs only if the mesh still misses the limits.

1. Repair the first mesh as described above, unless more than 3% of its cells are bad. In every measured case above 2% this repair failed.
2. Make small elements around the narrow faces that touch bad cells, with at least 12 edges per turn, and repair again. The width of a face is twice its area divided by the length of its edges. If its shortest edge is smaller, that edge counts, but at least half of the average width. The elements are three times as long as the face is wide, for two layers. After that they grow by 1.2 mm for each mm of distance. A short edge on a wide face gets small elements in the same way.
   The same step runs when more than 1% of the edges had to be straightened, even if no face is narrow, because more edges per turn make the curved edges flatter.
3. Do it once more with elements twice as long as the width at the faces that still have bad cells, and with at least 16 edges per turn.
4. Try the other surface method, and move nodes if at most 10% of the cells are bad.
5. Refuse the job, and name the width and the place of the narrowest face.

If three times the width is below 2% of the element size, the job is refused at once. A step of 0.04 mm around a 5 mm hole needed 146,000 cells and kept 1,300 bad ones. After an error in the tetrahedra step Gmsh makes no more meshes in the same process, so the mesher then starts a new process and begins with step 2.

B29 accepts much flatter cells. Its second attempt uses only the width of the faces, without the shortest edges. It takes the element sizes of the first mesh as a size field and makes only the narrow places smaller. A smaller limit for all elements would also refine every small rounding of the part: in part 099, two faces 0.01 mm wide then led to 336,190 cells instead of 178,408. The attempt is skipped when more than 1,500 elements would lie along the edges of the narrow faces, or more than a fortieth of the cells that the solid may have. Each of these elements brings 40 to 250 cells.

The straight edges of a cone that meet in its tip can make Gmsh fail with "Impossible to mesh periodic surface", because it splits them again and again. The mesher then fixes the number of elements on these edges, so that they are as long as those on the rim. It also limits the repeated splitting to three rounds.

Measured on 26 December 2026 with one core on a busy computer. All shapes are assemblies of public parts with loose bodies.

| Assembly | Detail | Before | Result | Cells | Time | Peak memory |
| --- | --- | --- | --- | ---: | ---: | ---: |
| Bracket on a plate | spotfaces 0.2 mm deep | failed after 179 s | meshed | 24,306 | 3.6 s | below 330 MB |
| Flange | spotfaces 0.2 mm deep | stopped after 300 s | meshed | 96,606 | 12.5 s | 329 MB |
| Clamp | spotfaces 0.2 mm deep | outside the limits after 18 s | meshed | 25,902 | 9.8 s | 121 MB |
| Assembly 021 | cone of a drill hole | failed after 85 s | meshed | 76,782 | 37.7 s | below 330 MB |
| Assembly extra-006 | pin in a sleeve | above 419 MB | meshed | 16,147 | 2.7 s | 95 MB |
| Assembly 014 | 94 narrow places | above 419 MB | meshed | 176,788 | 31.0 s | 476 MB |
| Assembly 004 | step 0.04 mm wide | failed after 1.5 s | refused with the place | | 2.6 s | |
| Assembly 005 | step 0.04 mm wide | above 419 MB | refused with the place | | 2.6 s | |

Most of the cells are at the steps. Remove a step from the geometry if it does not matter for the result.

### Surface meshes that do not fit the plan

The plan of the B29 runner estimates cells and sizes from volumes and round faces. For 410 solids the real number of cells was 1.7 times the estimate in the middle, and up to 8.8 times. Some plans also gave a round face too few elements, so the solid lost up to 4.4% of its volume. The job therefore names the number of cells to aim at, which is twice the first target, shared between the solids of the file. Each solid may have at least 10,000 cells, or half of the cell budget divided by the number of solids if that is more, also when the plan expects only a few. The mesher checks the surface mesh before it fills the solid:

- If the volume inside the surface differs from the CAD volume by more than 1.5%, it asks for 24 edges per turn and makes the smallest element 2, 4 and 8 times smaller, until the volume is right. The last trial uses 36 edges per turn. With more than 5,000 triangles it stops early when a trial removes less than a tenth of the error, because then the size is probably not the cause. For a smaller surface it runs all trials, which take a few hundredths of a second.
- If the volume is right but the surface has too many triangles, it raises the element size just enough. It expects 2.5 cells for each triangle. The real number was 1.1 to 3.3 for 90% of these solids. If the larger size changes the volume by more than 1.5%, it tries half and a quarter of that size.
- If the plan has no rule for round faces and the surface has more than twice the expected triangles, it stops Gmsh from spreading the short edges of small holes over the whole face, and meshes the surface again with the planned sizes.

If no trial has the right volume, the mesher keeps the last trial if it is better than the plan, and otherwise the planned sizes. The limit of 2% that judges the finished mesh is unchanged.

Measured on 26 December 2026 with one core on a busy computer, in processor time and with 15,000 cells to aim at, except the second row with 5,000:

| Solid | Volume error before | After | Time before | After |
| --- | ---: | ---: | ---: | ---: |
| Assembly 012, body 1 | 0.32% | 0.22% | 21.2 s | 5.1 s |
| Assembly 012, body 2 | 3.91% | 0.50% | 12.2 s | 7.3 s |
| Assembly 029, body 7 | 4.43% | 1.35% | 0.6 s | 0.8 s |
| Part 167, body 78 | 4.51% | 1.06% | 0.3 s | 0.5 s |

Body 1 of part 175 is a plate with about 100 small holes. With spread edges it got 222,144 cells in 7.7 s. Without them it got 20,127 cells in 1.0 s, for a plan of 14,709. All 108 solids of that file then took 10.3 s instead of 26.1 s.

### Solids go to Gmsh as BREP

The CAD service hands each solid of a B29 run to Gmsh in the BREP format of OpenCASCADE. Until 26 December 2026 it wrote a second STEP file. A STEP file is translated and healed again when it is read. That took time and memory, and it changed some solids. The format has no unit, so the job is always in millimetres and Gmsh scales it to metres. Users still give STEP files, and a request for a solver mesh does not accept BREP.

| Solid | Read as STEP | Read as BREP | What the second STEP pass had changed |
| --- | ---: | ---: | --- |
| Part 058 | 0.16 s | 0.06 s | an extra edge 1.3 micrometres long that Gmsh could not mesh |
| Part 160 | 2.66 s | 0.35 s | nothing, but Gmsh used 74 MB more |
| Part 161 | 0.54 s | 0.08 s | four extra edges and an open loop |
| Assembly 036, body 1 | 0.61 s | 0.04 s | the volume, by 3.3% |

The local repair reads cells, points and surface triangles only where it works. Before it starts, a B29 job releases the copy of the mesh that Gmsh holds. For part 160 with 147,919 cells the peak of the repair fell from 605 MB to 466 MB, and the mesh now fits into 512 MB.

### Envelope mesh

Gmsh needs a mesh of every CAD face first, and some files have faces that it cannot mesh. The B29 runner then uses [fTetWild](https://github.com/wildmeshing/fTetWild) at commit `8118f810`. It starts from the triangles of the solid and may move the surface within an envelope, so it needs no valid mesh of each face. The envelope is 0.001 of the diagonal, and at most 0.1 of volume divided by area. The local repair then finishes the cells. All edges are straight. While Gmsh has not meshed all faces once, it may use 40% of the remaining time. After that it may use all of it, because the volume and the repair are fast and usually work.

Gmsh fails on some surfaces with an error such as "PLC Error: A segment and a facet intersect at point", and then refuses all further work in that process. The mesher starts a new process and tries once more without the edge swaps on narrow faces and without the fit of the surface, because both can cause such an error. The new process also uses 12 edges per turn and allows elements down to an eighth of the planned size, because the plan can be too coarse for a thin hole, whose sides then touch. In part 051 a hole 0.4 mm wide had this problem with elements of 2.9 mm. The envelope mesher follows only after that.

This mesh has no named faces, so a solver job cannot use it. The B29 report lists the envelope and the largest move as a simplification, and it measures volume and area on the mesh against the original.

The [engine catalog](../../engines/catalog.json) pins the 12 source archives by official address and SHA-256. fTetWild and Eigen are under MPL 2.0. The recipe does not compile TetGen or Triangle, whose terms are stricter. Isogaze runs the program as a separate process in the container and does not distribute it. Redistribution would need its own licence review.

### Refined places

`MeshRequest.refined_places` lists up to 2,500 places. Each has a position, a reach and a cell size in metres. Inside the reach Gmsh uses that size, and outside the size grows by 0.3 for each unit of distance until it meets the usual size. This gives a smooth change and no jump. Many places together cover a whole edge or face. A place can only make cells smaller. A swept volume refuses them.

The draft solve uses this to make a mesh that is finer where the results are decided. `refined_places.rs` reads the coarse result and chooses cells in two groups:

- Cells whose nodes carry almost the judged stress. The study takes 85% of the peak or more, and moves nearer to the peak if these cells would use too much of the room.
- Cells with the largest product of strain energy and size, because they decide the displacement.

If the direct solver has no room for a mesh that is 1.3 times finer, the study solves the finer mesh with the [iterative solver](connectors.md), which needs about 12 kB for a cell instead of 25 kB. This works only for a linear static step of solid bodies. It is slower, so the study uses it only when the direct solver has no room. The first mesh of a study is solved in the same order: if the direct solver runs out of memory, the iterative solver gets the same mesh. Then all finer meshes use the iterative solver too.

The room comes from the peak memory of the coarse solve and the memory that the next solve may use. If the first mesh uses less than about 40% of the room, the study first adapts it to the result and only then compares it with a finer one. The smallest measured ratio must still reach 1.3. When the room does not allow this, the study stops and says so.

The [B29 geometry corpus](../quality/geometry-corpus.md) records the independent checks and their limits.

A draft uses nine tenths of its time limit to mesh and solve. The last tenth is for storing the result. When a finer mesh does not finish in that time, the draft keeps the result of the coarser mesh and says why in `mesh.check`. Before 26 December 2026 both clocks ended together, so the program lost a coarser result that it had already solved.

### Operating limits

A STEP case still needs the caller to construct, stage and run the job and check the returned mesh. There is no automatic command-line loop that edits a STEP file. The general solver accepts neither shell nor beam decks through this path. Curved wall skeletons, multi-section beams, branched sweeps and arbitrary hole filling remain unsupported. Changing the sizing of a small curved patch can grow neighbouring elements beyond the one-layer planning estimate. A cell ceiling must therefore be checked again before publishing each trial. A preflight estimate cannot replace the runtime memory and wall-time supervisor.

### Corrected faults of the B29 path

Phase 14 corrected three faults that only the B29 runner reached:

- After it coarsened a curved face of a single solid, the plan raised its target to as many as 90,000 cells without the memory and time bound of the first plan. The plan now keeps the first bound.
- Two repair steps stopped after 0.5 s on the clock, so a busy computer could give another verdict for the same file. Each step now stops after 400 node visits.
- These two steps scored a cell more leniently than the acceptance check, by a factor of √2. They now use the limit of the check.

### Local mesh trials on public parts

The solid connector visits up to 32 low inverse-condition tetrahedra and considers only interior vertices. A candidate must improve the minimum signed corner score across every incident tetrahedron. The pass skips meshes over 150,000 cells and stars larger than 128 tetrahedra. Every surface vertex stays fixed. The quadratic mesh still passes through the original post-generation checks. On a local retry the mesher regenerates the selected solid with the frontal algorithm after Delaunay meshing and keeps the other solid interiors.

In the pinned container the independent first-order scaled Jacobian on vis-part-045 rose from 0.04391938 to 0.05074380 at 5,696 cells after 24 moves. On vis-part-050 the minimum rose from 0.00361247 to 0.00406789 and on vis-part-047 it remained 0.00001655. These are three public experiments under the same first-order sizing. They cannot establish a corpus pass rate. The last two parts still fail. At a sliver the service can propose removing its face. If direct defeaturing fails, it tries merging adjacent faces on the same underlying surface while protecting edges away from the proposal. The source stays in place. Volume and area gates still apply to accepted changes.

## Running an accuracy study in a project

Add an `accuracy` entry to the existing `pipeline` object in the project manifest and run `isogaze run project.json --out result.json`. For example, `{"relative_target":0.02,"max_cells":150000,"max_solves":3}` requests at most three solves and a relative change no greater than 2%. An optional sibling field `accuracy_geometry` names a geometry document relative to the project directory. The shape digest must match the meshed source. The optional document identifies the re-entrant CAD edge at the peak.

The CLI emits one accuracy decision per completed solve. The first solve sets the baseline. The next request reduces the maximum spacing by one quarter. Each comparison measures the cells touching the displacement maximum and each judged peak at their own locations on the two meshes. A mean or resultant uses its region. Cantilevers include the tip probe and root stress peak. Each local spacing is the edge of a regular tetrahedron with the same average corner volume as the incident cells. A midside node includes every tetrahedron using it.

Every measured ratio r = previous spacing / current spacing must reach 1.3. The comparison stores the ratios, relative changes and estimates of remaining relative error. First-order Richardson extrapolation gives Δ/(r−1) on the finer mesh, where Δ is the absolute difference divided by the magnitude of the fine value. This assumes consistent first-order convergence. Two equal zeros have zero change. A zero reference with a different result fails. Ratios at or below one have no estimate. Both the change and estimate must meet the target for each output. Every solve must pass its own existing admission checks and any failed verification stops the study. Multiplying the last cell count by 64/27 screens a uniform three-dimensional refinement before the next attempt. The actual count is checked before starting the solver. Wall time is shared across iterations. A budget stop reports an unmet accuracy target and the last available solution. A named re-entrant corner stops the loop independently of the global indicator.

## Section sweeps and wall inspection

`FaceView::extrude_section` starts from a planar triangulation. It keeps every loop in that triangulation, including bores and islands. The four requested physical names identify the start, end, all exposed lateral walls and solid volume. An edge incident to two triangles becomes an internal quadrilateral. A free edge produces one wall quadrilateral per layer. The section orientation is adjusted to the connector's wedge convention. `GeometryDocument::sweep_section` additionally checks the shape digest, end areas and normals, adjacent faces, side-wall direction and the volume of the parent solid. Curved sections follow the document tessellation. Inspect the chord deviation against the engineering allowance.

For a bend, pass explicit pairs of outer and inner face IDs to `GeometryDocument::mid_surface`. Pairs must belong to a single body and have a common gauge. Plane pairs use half the projected separation. Circular bends use half the difference of the outside and inside radii along the local radial direction. The outer skin supplies element connectivity. Midpoints that coincide to the body tolerance share a vertex. A disconnected patch or unresolved joint refuses the operation. Each triangle records both source faces. Matching arbitrary lofts and extracting variable wall thickness remain open. The shell connector refuses a solver request on this inspection mesh.

## Charging for a repair

`GeometryView::wrap_openings` also removes coincident triangles and closes simple, planar, consistently oriented loops with a fan. The largest distance from a fan centre to a rim vertex bounds every new triangle's distance to the original rim. The returned bound includes this radius, the maximum measured weld shift and source tessellation error. The budget includes new triangles. Review both the number of caps and duplicate triangles before accepting the repaired topology. Crossing noncoincident skins, tangled rims and gaps beyond the declared bound need further geometry work.

## Finite section limits

An explicit sweep keeps the section triangulation from the CAD view, so a small axial layer height cannot improve a coarse arc in the inlet profile. Export wall faces to a common patch only when the same condition applies on the outside and the bore. An assembly containing two concentric cap planes with nonunique ownership needs a separate region definition. Run the existing mesh checks on exported elements before a solve.

The local retry estimate uses the nearest point in the bounds of each old cell. It counts the old cells outside a radius of three bulk spacings once. Inside the central ball it charges eight cells per existing cell. In the transition zone it uses the inverse cube of the linear spacing fraction selected by the Gmsh field. The actual result remains subject to the full cell limit.

## Overlapping skins

`GeometryView::outer_skin` first applies the opening and duplicate-facet checks. It samples the absolute solid-angle winding at Cartesian cell centres. An integer winding greater than zero counts as filled. The extracted grid faces omit internal walls where two consistently oriented closed skins overlap. Oppositely oriented nested shells can represent a void. The implementation rejects a half-integer sample, non-manifold edge or excessive work. The cell and triangle counts must fit the supplied budget and the sampler and distance checks each have a twenty-million-pair limit. The result is a stepped inspection surface. Choose a spacing below the feature width and review the topology.

The reported upper bound takes the larger directed nearest-vertex distance plus the source triangle diameter in each direction, then adds the deviation from sewing. Triangle inequality makes that estimate conservative. A buried source face contributes to this limit, so the bound can reject a deep overlap even for small grid spacing.

The first targeted CLI test `requested_accuracy` ran both edited project cases through Gmsh and CalculiX. At unchanged 5% requested displacement change, 150,000 cells and three solves, the 8 mm to 6 mm transition measured 0.18567% on the perforated plate and 0.19882% on the L. Each project used two solves and stopped within target. These test jobs did not attach a CAD edge document. The separate concave-edge test assigns the corner ID and checks the refusal, independently of these displacement decisions.

The current CLI regression has a two-solve allowance. The 8 mm and 6 mm runs gave the following measured comparisons. The third solve exceeded container memory on the perforated plate in the earlier three-solve test. Both two-solve decisions report an unmet goal because the measured ratio at the tip falls short of 1.3.

| Plate | Quantity | Measured ratio | Change | Estimated remaining error |
| --- | --- | ---: | ---: | ---: |
| Circular hole | Maximum displacement | 1.3188 | 0.136% | 0.426% |
| Circular hole | Mean tip displacement in z | 1.2440 | 0.134% | 0.548% |
| Re-entrant | Maximum displacement | 1.3842 | 0.160% | 0.415% |
| Re-entrant | Mean tip displacement in z | 1.2382 | 0.161% | 0.678% |
