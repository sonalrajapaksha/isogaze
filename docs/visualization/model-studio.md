# Model studio

The Model work area shows the shape of a part or an assembly, and the drafts that an agent and an engineer make of it. The tree of parts is on the left, the view is in the middle, and the panels are on the right.

## Open a shape

Select **Open shape** and choose a STEP file or a `geometry.json` file. You can also give the file on the command line.

The [geometry service](../pipeline/geometry.md) reads a STEP file in a container. If Docker or the geometry packages are missing, the studio says what to install. **Cancel** stops the work. A `geometry.json` file needs its `view.json` in the same folder, and the studio refuses a view that comes from another source.

## Look at a shape

| Action | Mouse | Keyboard, when the view has the focus |
| --- | --- | --- |
| Turn | Drag | Arrow keys |
| Move | Drag with Shift, or with the middle or right button | |
| Zoom to the pointer | Scroll or pinch | `+` and `-` |
| Fit | | `F` |
| Clear the selection | Click beside the shape | `Escape` |

Click a face or an edge to pick it. Hold Shift to pick more than one. An edge or a face behind another face cannot be picked.

**Properties** shows the measures of the selection in the unit of the source file. For two flat faces it shows the distance if they are parallel, or else the angle.

The view is made of triangles. The measures come from the geometry document and not from the triangles.

## Name a region

Pick one or more faces, enter a name and select **Save name**. The names are stored beside the shape in `<shape name>.regions.json`, a [region document](../pipeline/regions.md) with the recorded properties of all faces.

When the shape changes, the studio finds the regions again. If one is lost or ambiguous, none is used and **Properties** lists what has to be done. For each of them, pick the faces and select **Assign picked faces**, or select **Remove region**. Then enter your name and a reason and select **Save assignments**. The studio never chooses the faces for you.

The regions of a draft belong to its part. See [Change a draft by hand](#change-a-draft-by-hand).

## Work on the design of the project

**Design** shows the shape that the open project uses, with its regions, its contacts and its fluid volume. The functions behind it are described in [Regions, contacts and fluid volumes](../pipeline/regions.md#for-the-desktop).

### Regions

Each region of the project has one state. Select a region to see its faces.

| State | Meaning |
| --- | --- |
| Kept | The same faces as before |
| Moved | The same faces, but at least one centre moved by more than 1 µm |
| Kept, now on more faces | The faces were split |
| Needs you | More than one answer is possible. The card shows the reason, and selecting it shows the candidates |
| Lost | No face fits. The card shows the reason |

For each region that needs you or is lost, pick the faces and select **Assign picked faces**. When all of them are assigned, enter a reason and select **Propose assignment**. The assignment counts only after an engineer confirms it. **Review and decide** opens the entry in **Review**, **Requirements**.

In a draft, **Properties** lists the regions that stopped the shown iteration, with their reason and candidates. **Assign picked faces** makes a preview, which you add to the draft as any other change. It compares with the last iteration that was built without an error.

### Contacts

**Find contacts** looks for parts that touch, nearly touch or overlap. Each pair shows its kind, gap, area and state. An area with "about" is not exact. Select a pair to see its faces while the rest fades. The studio cannot accept or refuse a contact. **Review and decide** opens it in **Review**, **Requirements**, where an engineer confirms or withdraws it.

### Fluid volume

1. Pick the flat face around an opening, or all edges of its rim.
2. Select **Inlet** or **Outlet**, enter a name and select **Add opening**. At least one of each is necessary.
3. Select **Extract**.

A closed volume is shown inside the faded part and saved in a new folder `fluid-<number>` beside the project. When the space is not closed, no volume is saved. The view points at each leak and gives the width that it has at least. Close the leak in the design, or name it as an opening.

## Decide on repairs

**Repairs** lists each proposed change by kind. Select a change to highlight its faces and edges. Accept or refuse one change, or all changes of one kind.

**Apply accepted** makes a repaired shape with the geometry service. A change without a decision is not made. Each applied change shows its volume and area before and after. The repaired shape is not saved until you select **Save repaired shape**, which writes a new STEP file beside the source. The source file never changes. **Back to the shape as read** drops the repaired shape.

The size below which a feature counts as small follows from the size of the largest body. The studio has no field for it.

## Follow a draft

**Agent** shows the drafts of the open project. Enter a request and select **Start draft**. Isogaze does not start an agent by itself. A connected agent finds the draft and continues it with the `part_edit` tool.

A draft is a folder `<project file name>.drafts/<draft>/`. The studio reads it every second. Each iteration shows its change, reason and result. Without an open design, the newest iteration appears in the view. Compare an iteration with another one, or with the design that the draft started from, side by side with one camera. **Stop draft** writes a `stop` file, and no iteration is added after it.

Only an iteration that has its own `geometry.json` and `view.json` has a shape to show. The studio does not draw a shape for the others. "Margin found, but the result is not reliable yet" means that the numbers meet the requirement but a check of the solution failed or the worst place is a sharp corner.

When a draft is finished, its proposal waits in the [proposal review](../agent/proposals.md). An engineer approves or refuses it there. A draft never changes the design by itself. The comparison uses the iteration named in the saved proposal. If the studio cannot identify it, it disables the comparison.

## Change a draft by hand

The engineer and the agent edit the same draft. Each change of the engineer is built first and shown beside the iteration it starts from, with the volume and the area before and after. Enter a reason and select **Add to draft** to make it the next iteration, or select **Discard**. A change that cannot be built cannot be added. If the draft advances during preview, discard the preview and repeat the edit on the latest iteration. Iterations that failed without a shape do not count, so an edit can still follow the last shape before them. Once saving starts, wait for its result before discarding.

| Change | Where |
| --- | --- |
| Values of parameters, inside their ranges | **Parameters** |
| Move a flat face outwards or inwards | Pick the face in a draft, then **Move face** |
| Another diameter for a round hole | Pick the inner face, then **Change hole** |
| Name faces as a region of the draft | Pick the faces, then **Preview region** |
| A sketch that is extruded, revolved or cut | **Sketch** |

A moved face or a resized hole is located by surface type, centre and area. A region on one unique plane uses its plane and normal. Other selections use the centre and area of each face. The build rejects missing or ambiguous matches. If an edit changes the area, you may need to pick the face again.

A hole can be changed when it is a full round hole with flat ends that are square to its axis. The studio refuses other holes. A shape from a STEP file cannot be edited by hand, because it has no part source.

## Draw a sketch

**Sketch** draws lines, rectangles, circles and arcs on a grid of 1 mm.

1. Select the plane: XY, XZ, YZ or a region of the draft that is one flat face.
2. Select a tool and click in the drawing.
3. Select a line, a circle or two points, and set a size or add a constraint.
4. Select **Extrude**, **Cut** or **Revolve** and enter the depth or the angle.
5. Select **Preview**, then enter a reason and select **Add to draft**.

The studio says in how many directions the points can still move, which constraints repeat others, and which constraint contradicts the others. It does not save a sketch with an open outline, a contradiction, or a revolved outline that crosses the vertical axis of the sketch.

A part has one sketch. A new sketch takes the place of the earlier one.

### Limits of a sketch

- At most 400 points.
- Constraints: fixed, horizontal, vertical, joined points and distance. Tangent, parallel, equal and angle constraints are not supported.
- Outlines that cross themselves are not detected.
- The diameter of a circle is a value and not a constraint.

## Missing shapes and names

The view says why it is empty: the shape has no faces, all parts are hidden, or the iteration was refused, with the reason that was recorded. If a shape could not be loaded, for example because Docker was not running, select **Try again**. A part that the modelling kernel did not name appears as "Unnamed part".

An iteration names each region that was not simply kept: split, assigned again or new. A region that is lost or ambiguous stops the iteration, and its card shows the reason.

## Dependency

The desktop uses `tempfile` (MIT or Apache-2.0) for the working folder of a preview build. The pipeline already depends on it. The folder is removed when the build ends or is cancelled.
