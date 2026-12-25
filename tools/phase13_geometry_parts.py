import hashlib
import json
import re
import sys
from pathlib import Path

sys.path[:0] = ["/service", "/engine/site", "/engine/pure.zip"]
from build123d import (
    Align,
    Axis,
    Box,
    BuildPart,
    BuildSketch,
    Color,
    Compound,
    Cylinder,
    GeomType,
    Hole,
    Location,
    Locations,
    Mode,
    Plane,
    Polygon,
    Pos,
    Rectangle,
    Rot,
    Shell,
    Solid,
    export_step,
    extrude,
    fillet,
)
from OCP.BRep import BRep_Builder
from OCP.BRepBuilderAPI import (
    BRepBuilderAPI_MakeFace,
    BRepBuilderAPI_MakePolygon,
    BRepBuilderAPI_MakeSolid,
    BRepBuilderAPI_Sewing,
)
from OCP.gp import gp_Pnt
from OCP.Interface import Interface_Static
from OCP.Quantity import Quantity_Color
from OCP.STEPCAFControl import STEPCAFControl_Writer
from OCP.STEPControl import STEPControl_AsIs
from OCP.TCollection import TCollection_ExtendedString
from OCP.TDataStd import TDataStd_Name
from OCP.TopAbs import TopAbs_SHELL
from OCP.TopoDS import TopoDS, TopoDS_Shell
from OCP.XCAFDimTolObjects import (
    XCAFDimTolObjects_DimensionObject,
    XCAFDimTolObjects_DimensionType_Size_Diameter,
    XCAFDimTolObjects_GeomToleranceObject,
    XCAFDimTolObjects_GeomToleranceType_Flatness,
)
from OCP.XCAFDoc import (
    XCAFDoc_Area,
    XCAFDoc_ColorSurf,
    XCAFDoc_Dimension,
    XCAFDoc_DocumentTool,
    XCAFDoc_GeomTolerance,
    XCAFDoc_Volume,
)

import measure
import model
import repair
import step

WORK = Path("/work")
CENTRED = (Align.CENTER, Align.CENTER, Align.MIN)
LENGTH, WIDTH, HEIGHT = 40, 30, 20
INCH = 25.4


def settle(path, change=lambda text: text):
    text = path.read_text(encoding="latin-1")
    text = re.sub(r"'\d{4}-\d\d-\d\dT[^']*'", "'2026-12-25T00:00:00'", text)
    path.write_text(change(text), encoding="latin-1")


def save(name, shape, label):
    path = WORK / f"{name}.step"
    path.parent.mkdir(parents=True, exist_ok=True)
    shape.label = label
    export_step(shape, str(path))
    settle(path)
    return path


def bracket():
    with BuildPart() as built:
        with BuildSketch(Plane.XY):
            Rectangle(80, 60)
        extrude(amount=8)
        with BuildSketch(Plane.XZ.offset(-30)):
            with Locations((0, 34)):
                Rectangle(80, 68)
        extrude(amount=8)
        corner = [
            edge
            for edge in built.edges().filter_by(Axis.X)
            if abs(edge.center().Y - 22) < 0.01 and abs(edge.center().Z - 8) < 0.01
        ]
        fillet(corner, 6)
        with Locations((-28, -15, 8), (28, -15, 8)):
            Hole(4.5)
        with Locations(Plane((0, 30, 45), z_dir=(0, 1, 0))):
            Hole(12)
    built.part.color = Color(0.27, 0.51, 0.71)
    return built.part


def assembly():
    with BuildPart() as plate:
        Box(60, 40, 10, align=CENTRED)
        Hole(5)
    with BuildPart() as bolt:
        Cylinder(5, 30, align=CENTRED)
        with Locations((0, 0, 30)):
            Cylinder(9, 6, align=CENTRED)
    plate.part.label, plate.part.color = "Plate", Color(0.6, 0.6, 0.62)
    bolt.part.label, bolt.part.color = "Bolt", Color(0.85, 0.55, 0.2)
    bolt.part.location = Location((0, 0, -20))
    return Compound(children=[plate.part, bolt.part])


def without_unit(text):
    text, contexts = re.subn(
        r"=\s*\(\s*GEOMETRIC_REPRESENTATION_CONTEXT\(3\).*?;",
        "= GEOMETRIC_REPRESENTATION_CONTEXT ('string1', 'string2', 3);",
        text,
        flags=re.S,
    )
    text, units = re.subn(
        r"#\d+ = (?:\( (?:LENGTH_UNIT|NAMED_UNIT)|UNCERTAINTY_MEASURE_WITH_UNIT).*?;\n",
        "",
        text,
        flags=re.S,
    )
    assert contexts and units
    return text


def polygon(*corners):
    outline = BRepBuilderAPI_MakePolygon()
    for corner in corners:
        outline.Add(gp_Pnt(*corner))
    outline.Close()
    return BRepBuilderAPI_MakeFace(outline.Wire()).Face()


def block(raised=0.0):
    x, y, z = LENGTH, WIDTH, HEIGHT
    top = z + raised
    return [
        polygon((0, 0, 0), (0, y, 0), (x, y, 0), (x, 0, 0)),
        polygon((0, 0, top), (x, 0, top), (x, y, top), (0, y, top)),
        polygon((0, 0, 0), (x, 0, 0), (x, 0, z), (0, 0, z)),
        polygon((0, y, 0), (0, y, z), (x, y, z), (x, y, 0)),
        polygon((0, 0, 0), (0, 0, z), (0, y, z), (0, y, 0)),
        polygon((x, 0, 0), (x, y, 0), (x, y, z), (x, 0, z)),
    ]


def loose(faces):
    shell, builder = TopoDS_Shell(), BRep_Builder()
    builder.MakeShell(shell)
    for face in faces:
        builder.Add(shell, face)
    return Shell(shell)


def closed(faces):
    sewing = BRepBuilderAPI_Sewing(1e-4)
    for face in faces:
        sewing.Add(face)
    sewing.Perform()
    shell = next(model.explore(sewing.SewedShape(), TopAbs_SHELL))
    return Solid(BRepBuilderAPI_MakeSolid(TopoDS.Shell_s(shell)).Solid())


def faults():
    x, y, z = LENGTH, WIDTH, HEIGHT
    save("faults/open_shell", Shell(loose([f.wrapped for f in Box(x, y, z).faces()[:5]]).wrapped), "Open box")
    save("faults/gap", loose(block(0.03)), "Box with gap")
    save(
        "faults/duplicate",
        loose([*block(), polygon((0, 0, z), (x, 0, z), (x, y, z), (0, y, z))]),
        "Duplicate",
    )
    strip = 0.01
    faces = block()
    faces[1] = polygon((0, 0, z), (x, 0, z), (x, y - strip, z), (0, y - strip, z))
    faces.append(polygon((0, y - strip, z), (x, y - strip, z), (x, y, z), (0, y, z)))
    one_sliver = closed(faces)
    settle(save("faults/no_unit", one_sliver, "No unit"), without_unit)
    save("faults/sliver", one_sliver, "Sliver")
    faces[1] = polygon((0, strip / 2, z), (x, strip / 2, z), (x, y - strip, z), (0, y - strip, z))
    faces.append(polygon((0, 0, z), (x, 0, z), (x, strip / 2, z), (0, strip / 2, z)))
    two_slivers = closed(faces)
    save("faults/two_slivers", two_slivers, "Two slivers")
    apart = [
        two_slivers,
        Pos(100, 0, 0) * one_sliver,
        Pos(200, 0, 0) * Rot(0, 0, 90) * one_sliver,
    ]
    short = 0.02
    faces = block()
    faces[1] = polygon((0, 0, z), (short, 0, z), (x, 0, z), (x, y, z), (0, y, z))
    faces[2] = polygon((0, 0, 0), (x, 0, 0), (x, 0, z), (short, 0, z), (0, 0, z))
    save("faults/small_edge", closed(faces), "Small edge")
    outline = [(0, 0), (40, 0), (40, 30), (20, -10), (0, 30)]
    walls = [
        polygon((*start, 0), (*end, 0), (*end, 20), (*start, 20))
        for start, end in zip(outline, outline[1:] + outline[:1])
    ]
    save("faults/self_intersection", loose(walls), "Bow tie")
    save("faults/twice", Compound(children=[Box(20, 20, 20), Box(20, 20, 20)]), "Twice")
    save("faults/mixed", Compound(children=apart), "Mixed")
    with BuildPart() as built:
        Box(100, 60, 20)
        Hole(0.4)
        with Locations((30, 0, 10)):
            Hole(0.4, depth=5)
        fillet(built.edges().filter_by(Axis.Z), 0.5)
        with Locations((-30, 0, 0)):
            Box(12, 40, 19.8, mode=Mode.SUBTRACT)
    save("faults/features", built.part, "Small features")
    corner = [(0, 0), (6, 0), (6, 2), (2, 2), (2, 8), (0, 8)]
    with BuildPart() as plate:
        Box(80, 50, 10)
        with BuildSketch(Plane.XY.offset(5)):
            with Locations((-20, 0)):
                Polygon(*corner)
        extrude(amount=-0.5, mode=Mode.SUBTRACT)
        with BuildSketch(Plane.XY.offset(5)):
            with Locations((20, 0)):
                Polygon(*corner)
        extrude(amount=0.5)
    save("faults/details", plate.part, "Engraved and raised")


def written(name, writer, document, change=lambda text: text):
    path = WORK / f"{name}.step"
    path.parent.mkdir(parents=True, exist_ok=True)
    writer.Transfer(document, STEPControl_AsIs)
    writer.Write(str(path))
    settle(path, change)


def false_size():
    document = step.new_document()
    shapes = XCAFDoc_DocumentTool.ShapeTool_s(document.Main())
    label = shapes.AddShape(Box(LENGTH, WIDTH, HEIGHT).wrapped, False)
    TDataStd_Name.Set_s(label, TCollection_ExtendedString("False size"))
    XCAFDoc_Volume.Set_s(label, 999.0)
    XCAFDoc_Area.Set_s(label, 5200.0)
    writer = STEPCAFControl_Writer()
    writer.SetPropsMode(True)
    written("faults/size_lie", writer, document)


def inch_plate():
    with BuildPart() as built:
        Box(4 * INCH, 2 * INCH, 0.5 * INCH)
        Hole(0.25 * INCH)
    plate = built.part.solids()[0]
    document = step.new_document()
    shapes = XCAFDoc_DocumentTool.ShapeTool_s(document.Main())
    tolerances = XCAFDoc_DocumentTool.DimTolTool_s(document.Main())
    label = shapes.AddShape(plate.wrapped, False)
    TDataStd_Name.Set_s(label, TCollection_ExtendedString("Inch plate"))
    top = shapes.AddSubShape(label, plate.faces().sort_by(Axis.Z)[-1].wrapped)
    hole = shapes.AddSubShape(label, plate.faces().filter_by(GeomType.CYLINDER)[0].wrapped)
    colour = Quantity_Color()
    Quantity_Color.ColorFromHex_s("#cc3311", colour)
    XCAFDoc_DocumentTool.ColorTool_s(document.Main()).SetColor(top, colour, XCAFDoc_ColorSurf)
    flatness = tolerances.AddGeomTolerance()
    tolerances.SetGeomTolerance(top, flatness)
    record = XCAFDimTolObjects_GeomToleranceObject()
    record.SetType(XCAFDimTolObjects_GeomToleranceType_Flatness)
    record.SetValue(0.002)
    XCAFDoc_GeomTolerance.Set_s(flatness).SetObject(record)
    diameter = tolerances.AddDimension()
    tolerances.SetDimension(hole, diameter)
    record = XCAFDimTolObjects_DimensionObject()
    record.SetType(XCAFDimTolObjects_DimensionType_Size_Diameter)
    record.SetValue(0.5)
    record.SetLowerTolValue(-0.001)
    record.SetUpperTolValue(0.002)
    XCAFDoc_Dimension.Set_s(diameter).SetObject(record)
    STEPCAFControl_Writer()
    Interface_Static.SetIVal_s("write.step.schema", 5)
    Interface_Static.SetCVal_s("write.step.unit", "INCH")
    writer = STEPCAFControl_Writer()
    for mode in ("Name", "Color", "DimTol"):
        getattr(writer, f"Set{mode}Mode")(True)
    written(
        "inch_plate/shape",
        writer,
        document,
        lambda text: text.replace("MEASURE_WITH_UNIT(1.E-03,", "MEASURE_WITH_UNIT(-1.E-03,"),
    )


def describe(path):
    read = step.read(path, path.name, hashlib.sha256(path.read_bytes()).hexdigest())
    asked = dict.fromkeys(repair.DEFAULTS)
    asked.update(maximum_volume_change=0.01, maximum_area_change=0.01)
    found = repair.examine(read, repair.limits(read, asked))
    document = measure.document(read, *found)
    path.with_name("geometry.json").write_text(json.dumps(document, indent=1) + "\n")
    path.with_name("view.json").write_text(
        json.dumps(measure.view(read), separators=(",", ":")) + "\n"
    )


def main():
    describe(save("bracket/shape", bracket(), "Bracket"))
    describe(save("assembly/shape", assembly(), "Plate with bolt"))
    faults()
    false_size()
    text = (WORK / "bracket/shape.step").read_text(encoding="latin-1")
    (WORK / "faults/wrong_unit.step").write_text(
        text.replace("SI_UNIT(.MILLI.,.METRE.)", "SI_UNIT($,.METRE.)"), encoding="latin-1"
    )
    (WORK / "faults/cut_off.step").write_text(text[: len(text) // 2], encoding="latin-1")
    inch_plate()


main()
