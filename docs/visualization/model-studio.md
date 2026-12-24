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

The regions of a draft belong to its part and cannot be named here.

## Decide on repairs

**Repairs** lists each proposed change by kind. Select a change to highlight its faces and edges. Accept or refuse one change, or all changes of one kind.

**Apply accepted** makes a repaired shape with the geometry service. A change without a decision is not made. Each applied change shows its volume and area before and after. The repaired shape is not saved until you select **Save repaired shape**, which writes a new STEP file beside the source. The source file never changes. **Back to the shape as read** drops the repaired shape.

The size below which a feature counts as small follows from the size of the largest body. The studio has no field for it.

## Follow a draft

**Agent** shows the drafts of the open project. Enter a request and select **Start draft**. Isogaze does not start an agent by itself. A connected agent finds the draft and continues it with the `part_edit` tool.

A draft is a folder `<project file name>.drafts/<draft>/`. The studio reads it every second. Each iteration shows its change, reason and result. Select two iterations to compare their shapes side by side with one camera. **Stop draft** writes a `stop` file, and no iteration is added after it.

Only an iteration that has its own `geometry.json` and `view.json` has a shape to show. The studio does not draw a shape for the others.

Approval of a finished draft goes through the [proposal review](../agent/proposals.md). A draft never changes the design.

## Change parameters

**Parameters** shows each parameter of the last iteration with its unit and range. A changed value appears in a table with the value before and after. Enter a reason and select **Add to draft** to record it as the next iteration. The table is the only preview: the studio does not build the new shape.

## Draw a sketch

**Sketch** draws lines, rectangles, circles and arcs on a grid of 1 mm.

1. Select the plane: XY, XZ, YZ or a region of the draft that is one flat face.
2. Select a tool and click in the drawing.
3. Select a line, a circle or two points, and set a size or add a constraint.
4. Select **Extrude**, **Cut** or **Revolve** and enter the depth or the angle.
5. Enter a reason and select **Add to draft**.

The studio says in how many directions the points can still move, which constraints repeat others, and which constraint contradicts the others. It does not save a sketch with an open outline, a contradiction, or a revolved outline that crosses the vertical axis of the sketch.

A saved sketch is not built by the studio. The drawing shows the outline and not a solid.

### Limits of a sketch

- At most 400 points.
- Constraints: fixed, horizontal, vertical, joined points and distance. Tangent, parallel, equal and angle constraints are not supported.
- Outlines that cross themselves are not detected.
- The diameter of a circle is a value and not a constraint.
