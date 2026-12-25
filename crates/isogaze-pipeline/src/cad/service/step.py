import re

import numpy
from OCP.BRep import BRep_Builder
from OCP.BRepTools import BRepTools
from OCP.IFSelect import IFSelect_RetDone
from OCP.Interface import Interface_Static
from OCP.Quantity import Quantity_Color
from OCP.STEPCAFControl import STEPCAFControl_Reader, STEPCAFControl_Writer
from OCP.STEPControl import STEPControl_AsIs, STEPControl_Reader
from OCP.TColStd import TColStd_SequenceOfAsciiString
from OCP.TCollection import TCollection_ExtendedString
from OCP.TDataStd import TDataStd_Name, TDataStd_Real
from OCP.TDF import TDF_Label, TDF_LabelSequence
from OCP.TDocStd import TDocStd_Document
from OCP.TopAbs import TopAbs_EDGE, TopAbs_FACE, TopAbs_SHELL, TopAbs_SOLID
from OCP.TopLoc import TopLoc_Location
from OCP.TopTools import TopTools_FormatVersion
from OCP.TopoDS import TopoDS_Shell
from OCP.XCAFApp import XCAFApp_Application
from OCP.XCAFDoc import (
    XCAFDoc_Area,
    XCAFDoc_ColorGen,
    XCAFDoc_ColorSurf,
    XCAFDoc_Dimension,
    XCAFDoc_DimTolTool,
    XCAFDoc_DocumentTool,
    XCAFDoc_GeomTolerance,
    XCAFDoc_ShapeTool,
    XCAFDoc_Volume,
)

import measure
from model import METRES, Model, explore, faces_of
from outcome import refuse
from units import likely

MAXIMUM_DEPTH = 64
UNITS = {
    "micrometre": 1e-6,
    "millimetre": 1e-3,
    "centimetre": 1e-2,
    "metre": 1.0,
    "inch": 0.0254,
    "foot": 0.3048,
}
UNREAD = {
    "DRAUGHTING_CALLOUT": "drawn notes and dimensions are not shown",
    "TESSELLATED_SOLID": "triangle geometry is not read as a body",
    "TESSELLATED_SHELL": "triangle geometry is not read as a body",
    "TRIANGULATED_FACE": "triangle geometry is not read as a body",
    "GEOMETRIC_CURVE_SET": "loose curves are not read",
    "KINEMATIC_PAIR": "joints between parts are not read",
    "DOCUMENT_FILE": "files that this file refers to are not opened",
    "SURFACE_TEXTURE_REPRESENTATION": "surface roughness is not read",
    "MATERIAL_DESIGNATION": "materials are not read, choose them in Isogaze",
    "DATUM": "datums are not read",
}


def new_document():
    application = XCAFApp_Application.GetApplication_s()
    document = TDocStd_Document(TCollection_ExtendedString("XmlXCAF"))
    application.NewDocument(TCollection_ExtendedString("MDTV-XCAF"), document)
    return document


def attribute_of(label, identifier, receiver):
    return label.IsAttribute(identifier) and label.FindAttribute(identifier, receiver)


def label_name(label):
    name = TDataStd_Name()
    if not attribute_of(label, TDataStd_Name.GetID_s(), name):
        return ""
    text = name.Get().ToExtString()
    return "".join(character for character in text if character.isprintable()).strip()[:256]


def label_colour(colours, label):
    colour = Quantity_Color()
    for kind in (XCAFDoc_ColorSurf, XCAFDoc_ColorGen):
        if colours.GetColor_s(label, kind, colour):
            return Quantity_Color.ColorToHex_s(colour).ToCString().lower()
    return None


def shape_colour(colours, shape):
    colour = Quantity_Color()
    for kind in (XCAFDoc_ColorSurf, XCAFDoc_ColorGen):
        if colours.GetColor(shape, kind, colour):
            return Quantity_Color.ColorToHex_s(colour).ToCString().lower()
    return None


def placement(location):
    matrix = location.Transformation()
    return {
        "rotation": [[matrix.Value(row, column) for column in (1, 2, 3)] for row in (1, 2, 3)],
        "translation_m": [matrix.Value(row, 4) * METRES for row in (1, 2, 3)],
    }


def length_unit(reader, text):
    lengths, angles, solid_angles = (TColStd_SequenceOfAsciiString() for _ in range(3))
    reader.ChangeReader().FileUnits(lengths, angles, solid_angles)
    names = {
        lengths.Value(index).ToCString().lower() for index in range(1, lengths.Length() + 1)
    }
    if len(names) != 1:
        refuse(
            ". ".join(
                filter(
                    None,
                    (
                        "the file does not name a length unit. State the unit, or save the file again with one",
                        likely(text),
                    ),
                )
            )
            if not names
            else f"the file mixes the length units {', '.join(sorted(names))}"
        )
    name = names.pop().replace("meter", "metre")
    return (name, UNITS[name]) if name in UNITS else refuse(f"the length unit {name} is not known")


def without_time(path):
    text = path.read_bytes()
    path.write_bytes(re.sub(rb"'\d{4}-\d\d-\d\dT[^']*'", b"'1970-01-01T00:00:00'", text, count=1))


def without_checks(path):
    path.write_bytes(re.sub(rb"(?m)^([01]{2})1([01]{4})$", rb"\g<1>0\2", path.read_bytes()))


def read(path, name, digest, form="step", stated=False):
    text = path.read_bytes().decode("latin-1")
    Interface_Static.SetCVal_s("xstep.cascade.unit", "MM")
    document = new_document()
    reader = STEPCAFControl_Reader()
    for mode in ("Name", "Color", "Layer", "Props", "GDT", "Mat"):
        getattr(reader, f"Set{mode}Mode")(True)
    if reader.ReadFile(str(path)) != IFSelect_RetDone:
        refuse("OpenCASCADE cannot read this STEP file. It may be cut off or damaged")
    unit, metres = length_unit(reader, text)
    if not reader.Transfer(document):
        refuse("the STEP file has no shape that can be read")
    schema = re.search(r"FILE_SCHEMA\s*\(\s*\(\s*'([^']{1,128})", text)
    model = Model(
        {
            "name": name,
            "sha256": digest,
            "shape_sha256": digest,
            "unit_stated": stated,
            "format": form,
            "unit": unit,
            "metres_per_unit": metres,
            "schema": schema and schema.group(1).strip(),
            "kernel": "OpenCASCADE 7.9.3",
        }
    )
    shapes = XCAFDoc_DocumentTool.ShapeTool_s(document.Main())
    colours = XCAFDoc_DocumentTool.ColorTool_s(document.Main())
    roots = TDF_LabelSequence()
    shapes.GetFreeShapes(roots)
    definitions = {}
    for index in range(1, roots.Length() + 1):
        walk(model, colours, definitions, roots.Value(index), None, TopLoc_Location(), 0)
    if not model.bodies:
        refuse("the STEP file has no solid and no surface")
    read_tolerances(model, document, definitions, text)
    record_unread(model, text, definitions)
    return model


def one_shell(pieces):
    shell, builder = TopoDS_Shell(), BRep_Builder()
    builder.MakeShell(shell)
    for piece in pieces:
        for face in faces_of(piece):
            builder.Add(shell, face)
    return shell


def walk(model, colours, definitions, label, parent, above, depth):
    if depth > MAXIMUM_DEPTH:
        refuse(f"the assembly is nested deeper than {MAXIMUM_DEPTH} levels")
    definition = TDF_Label()
    if not XCAFDoc_ShapeTool.GetReferredShape_s(label, definition):
        definition = label
    local = XCAFDoc_ShapeTool.GetLocation_s(label)
    location = above.Multiplied(local)
    title = label_name(definition) or label_name(label) or "Unnamed part"
    colour = label_colour(colours, label) or label_colour(colours, definition)
    part = model.add_part(title, parent, colour, placement(local))
    if XCAFDoc_ShapeTool.IsAssembly_s(definition):
        components = TDF_LabelSequence()
        XCAFDoc_ShapeTool.GetComponents_s(definition, components, False)
        for index in range(1, components.Length() + 1):
            walk(
                model, colours, definitions, components.Value(index), part, location, depth + 1
            )
        return
    shape = XCAFDoc_ShapeTool.GetShape_s(definition)
    solids = list(explore(shape, TopAbs_SOLID))
    shells = list(explore(shape, TopAbs_SHELL, TopAbs_SOLID))
    loose = list(explore(shape, TopAbs_FACE, TopAbs_SHELL))
    curves = sum(1 for _ in explore(shape, TopAbs_EDGE, TopAbs_FACE))
    if curves:
        model.not_read.append(
            {"entity": "loose curve", "count": curves, "meaning": f"{title}: loose curves are not read"}
        )
    added = []
    surfaces = [one_shell(shells + loose)] if len(shells + loose) > 1 else shells + loose
    for item in solids + surfaces:
        body = model.add_body(part, item.Moved(location), item in solids)
        added.append(body)
        own = shape_colour(colours, item)
        if own and model.parts[-1]["colour"] is None:
            model.parts[-1]["colour"] = own
        for name, original in zip(body.faces, faces_of(item)):
            shade = shape_colour(colours, original)
            if shade:
                body.colours[name] = shade
    key = definition.EntryDumpToString() if hasattr(definition, "EntryDumpToString") else str(definition.Tag())
    definitions.setdefault(key, []).append((shape, location, added))
    declared = {}
    for name, kind in (("volume", XCAFDoc_Volume), ("area", XCAFDoc_Area)):
        attribute = TDataStd_Real()
        if attribute_of(definition, kind.GetID_s(), attribute):
            declared[name] = attribute.Get()
    if declared:
        model.declared.append((title, declared, added))


def lower_limits_are_negative(text):
    measures = dict(
        re.findall(r"#(\d+)\s*=\s*[^;]*?MEASURE_WITH_UNIT\s*\((?:\s*[A-Z_]+\s*\()?\s*([-+.\dE]+)", text)
    )
    lower = re.findall(r"TOLERANCE_VALUE\s*\(\s*#(\d+)", text)
    return all(name in measures and float(measures[name]) <= 0 for name in lower)


def read_tolerances(model, document, definitions, text):
    tool = XCAFDoc_DocumentTool.DimTolTool_s(document.Main())

    def targets(label):
        first, second = TDF_LabelSequence(), TDF_LabelSequence()
        XCAFDoc_DimTolTool.GetRefShapeLabel_s(label, first, second)
        found = []
        for sequence in (first, second):
            for index in range(1, sequence.Length() + 1):
                shape = XCAFDoc_ShapeTool.GetShape_s(sequence.Value(index))
                for face in faces_of(shape):
                    for uses in definitions.values():
                        for _, location, bodies in uses:
                            placed = face.Moved(location)
                            for body in bodies:
                                name = model.identifier(body, placed)
                                if name:
                                    found.append(name)
        return list(dict.fromkeys(found))

    labels = TDF_LabelSequence()
    tool.GetGeomToleranceLabels(labels)
    for index in range(1, labels.Length() + 1):
        if labels.Value(index).IsAttribute(XCAFDoc_GeomTolerance.GetID_s()):
            item = XCAFDoc_GeomTolerance.Set_s(labels.Value(index)).GetObject()
            model.tolerances.append(
                {
                    "kind": item.GetType().name.rsplit("_", 1)[-1].lower(),
                    "value_m": item.GetValue() * METRES,
                    "lower_m": None,
                    "upper_m": None,
                    "faces": targets(labels.Value(index)),
                }
            )
    labels = TDF_LabelSequence()
    tool.GetDimensionLabels(labels)
    angular = unclear = 0
    signed = lower_limits_are_negative(text)
    for index in range(1, labels.Length() + 1):
        if not labels.Value(index).IsAttribute(XCAFDoc_Dimension.GetID_s()):
            continue
        item = XCAFDoc_Dimension.Set_s(labels.Value(index)).GetObject()
        kind = item.GetType().name.split("DimensionType_", 1)[-1].lower()
        if "angular" in kind:
            angular += 1
            continue
        lower = upper = None
        if item.IsDimWithPlusMinusTolerance():
            if signed:
                lower = -abs(item.GetLowerTolValue()) * METRES
                upper = item.GetUpperTolValue() * METRES
            else:
                unclear += 1
        model.tolerances.append(
            {
                "kind": kind,
                "value_m": item.GetValue() * METRES,
                "lower_m": lower,
                "upper_m": upper,
                "faces": targets(labels.Value(index)),
            }
        )
    if unclear:
        model.not_read.append(
            {
                "entity": "plus_minus_tolerance",
                "count": unclear,
                "meaning": "the file has a lower limit above the nominal size, "
                "and OpenCASCADE loses its sign. Read the limits in the CAD file",
            }
        )
    if angular:
        model.not_read.append(
            {"entity": "angular dimension", "count": angular, "meaning": "angles are not read"}
        )


def record_unread(model, text, definitions):
    counts = {}
    for keyword in re.findall(r"#\d+\s*=\s*\(?\s*([A-Z0-9_]+)\s*\(", text):
        counts[keyword] = counts.get(keyword, 0) + 1
    for keyword, meaning in UNREAD.items():
        if counts.get(keyword):
            model.not_read.append(
                {"entity": keyword.lower(), "count": counts[keyword], "meaning": meaning}
            )
    declared = counts.get("MANIFOLD_SOLID_BREP", 0) + counts.get("BREP_WITH_VOIDS", 0)
    solids = sum(
        sum(1 for _ in explore(uses[0][0], TopAbs_SOLID)) for uses in definitions.values()
    )
    if solids < declared:
        model.not_read.append(
            {
                "entity": "manifold_solid_brep",
                "count": declared - solids,
                "meaning": "these solids are in the file but could not be read as solids",
            }
        )


def reread(path):
    reader = STEPControl_Reader()
    if reader.ReadFile(str(path)) != IFSelect_RetDone or not reader.TransferRoots():
        refuse("OpenCASCADE could not read the changed shape again")
    return [reader.Shape(index) for index in range(1, reader.NbShapes() + 1)]


def write_solids(model, folder):
    known, files = {}, []
    for body in model.bodies:
        if not body.solid:
            continue
        own = body.shape.Located(TopLoc_Location())
        if hash(own) not in known:
            known[hash(own)] = len(files)
            path = folder / f"{len(files)}.brep"
            if not BRepTools.Write_s(own, str(path), False, False, TopTools_FormatVersion.TopTools_FormatVersion_CURRENT):
                refuse(f"OpenCASCADE could not write {body.id}")
            without_checks(path)
            numpy.savez(folder / f"{len(files)}.npz", **measure.skin(own))
            files.append([])
        names = {hash(face): name for name, face in body.faces.items()}
        files[known[hash(own)]].append(
            {
                "body": body.id,
                "placement": placement(body.shape.Location()),
                "faces": [names[hash(face)] for face in faces_of(body.shape)],
            }
        )
    return files


def write(model, path):
    document = new_document()
    shapes = XCAFDoc_DocumentTool.ShapeTool_s(document.Main())
    colours = XCAFDoc_DocumentTool.ColorTool_s(document.Main())
    parts = {part["id"]: part for part in model.parts}
    for body in model.bodies:
        label = shapes.AddShape(body.shape, False)
        part = parts[body.part]
        TDataStd_Name.Set_s(label, TCollection_ExtendedString(part["name"], True))
        if part["colour"]:
            colour = Quantity_Color()
            Quantity_Color.ColorFromHex_s(part["colour"], colour)
            colours.SetColor(label, colour, XCAFDoc_ColorSurf)
    Interface_Static.SetCVal_s("write.step.unit", "MM")
    writer = STEPCAFControl_Writer()
    writer.SetNameMode(True)
    writer.SetColorMode(True)
    if not writer.Transfer(document, STEPControl_AsIs) or writer.Write(str(path)) != IFSelect_RetDone:
        refuse("OpenCASCADE could not write the changed shape")
    without_time(path)
