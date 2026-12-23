import json
import pathlib
import subprocess
import sys
import tempfile
import unittest

import vtk


ISOGAZE = pathlib.Path(sys.argv.pop(1)).resolve()


def run(*args):
    finished = subprocess.run([ISOGAZE, *args], capture_output=True, text=True)
    if finished.returncode:
        raise AssertionError(f"{args!r} failed with {finished.returncode}: {finished.stderr}")
    return json.loads(finished.stdout) if finished.stdout else None


def triangle():
    points = vtk.vtkPoints()
    for point in ((0, 0, 0), (1, 0, 0), (0, 1, 0)):
        points.InsertNextPoint(*point)
    faces = vtk.vtkCellArray()
    faces.InsertNextCell(3)
    for index in range(3):
        faces.InsertCellPoint(index)
    mesh = vtk.vtkPolyData()
    mesh.SetPoints(points)
    mesh.SetPolys(faces)
    return mesh


class NativeFormats(unittest.TestCase):
    def test_xml_variants(self):
        poly = triangle()
        unstructured = vtk.vtkUnstructuredGrid()
        unstructured.SetPoints(poly.GetPoints())
        unstructured.InsertNextCell(vtk.VTK_TRIANGLE, 3, (0, 1, 2))
        image = vtk.vtkImageData()
        image.SetExtent(3, 4, 1, 2, 0, 1)
        image.SetOrigin(-3, -1, 0)
        rectilinear = vtk.vtkRectilinearGrid()
        rectilinear.SetDimensions(2, 2, 2)
        coordinates = vtk.vtkDoubleArray()
        coordinates.InsertNextValue(0)
        coordinates.InsertNextValue(1)
        rectilinear.SetXCoordinates(coordinates)
        rectilinear.SetYCoordinates(coordinates)
        rectilinear.SetZCoordinates(coordinates)
        structured = vtk.vtkStructuredGrid()
        structured.SetDimensions(2, 2, 2)
        points = vtk.vtkPoints()
        for z in range(2):
            for y in range(2):
                for x in range(2):
                    points.InsertNextPoint(x, y, z)
        structured.SetPoints(points)
        with tempfile.TemporaryDirectory() as tmp:
            tmp = pathlib.Path(tmp)
            for extension, kind, data, point_count, z_bounds in (
                ("vtu", "UnstructuredGrid", unstructured, 3, [0, 0]),
                ("vtp", "PolyData", poly, 3, [0, 0]),
                ("vti", "ImageData", image, 8, [0, 1]),
                ("vtr", "RectilinearGrid", rectilinear, 8, [0, 1]),
                ("vts", "StructuredGrid", structured, 8, [0, 1]),
            ):
                values = vtk.vtkUnsignedLongLongArray()
                values.SetName("integer")
                for index in range(point_count):
                    values.InsertNextValue(2**63 + index)
                data.GetPointData().AddArray(values)
                factory = getattr(vtk, f"vtkXML{kind}Writer")
                for mode, compression, raw, wide in (
                    ("Ascii", False, False, False),
                    ("Binary", False, False, False),
                    ("Binary", True, False, True),
                    ("Appended", True, False, False),
                    ("Appended", True, True, True),
                    ("Appended", False, True, False),
                ):
                    with self.subTest(extension=extension, mode=mode, compression=compression, raw=raw, wide=wide):
                        path = tmp / f"data.{extension}"
                        writer = factory()
                        writer.SetInputData(data)
                        writer.SetFileName(str(path))
                        getattr(writer, f"SetDataModeTo{mode}")()
                        writer.SetEncodeAppendedData(not raw)
                        if not compression:
                            writer.SetCompressorTypeToNone()
                        if wide:
                            writer.SetHeaderTypeToUInt64()
                            writer.SetByteOrderToBigEndian()
                        self.assertEqual(writer.Write(), 1)
                        report = run("validate", path)
                        self.assertEqual(report["point_count"], point_count)
                        self.assertEqual(report["cell_count"], 1)
                        self.assertEqual(report["bounds"], [[0, 1], [0, 1], z_bounds])
                        output = tmp / "converted.vtu"
                        run("convert", path, output)
                        reader = vtk.vtkXMLUnstructuredGridReader()
                        reader.SetFileName(str(output))
                        reader.Update()
                        array = reader.GetOutput().GetPointData().GetArray("integer")
                        self.assertEqual(array.GetValue(point_count - 1), 2**63 + point_count - 1)
                parallel = getattr(vtk, f"vtkXMLP{kind}Writer")()
                path = tmp / f"data.p{extension}"
                parallel.SetFileName(str(path))
                parallel.SetInputData(data)
                parallel.SetNumberOfPieces(1)
                parallel.SetStartPiece(0)
                parallel.SetEndPiece(0)
                self.assertEqual(parallel.Write(), 1)
                report = run("validate", path)
                self.assertEqual(report["point_count"], point_count)
                self.assertEqual(report["cell_count"], 1)
                self.assertEqual(report["bounds"], [[0, 1], [0, 1], z_bounds])

    def test_legacy_vtk(self):
        poly = triangle()
        unstructured = vtk.vtkUnstructuredGrid()
        unstructured.SetPoints(poly.GetPoints())
        unstructured.InsertNextCell(vtk.VTK_TRIANGLE, 3, (0, 1, 2))
        with tempfile.TemporaryDirectory() as tmp:
            path = pathlib.Path(tmp) / "mesh.vtk"
            for factory, data in ((vtk.vtkPolyDataWriter, poly), (vtk.vtkUnstructuredGridWriter, unstructured)):
                for version in (42, 51):
                    for binary in (False, True):
                        with self.subTest(factory=factory, version=version, binary=binary):
                            writer = factory()
                            writer.SetFileName(str(path))
                            writer.SetInputData(data)
                            writer.SetFileVersion(version)
                            if binary:
                                writer.SetFileTypeToBinary()
                            else:
                                writer.SetFileTypeToASCII()
                            self.assertEqual(writer.Write(), 1)
                            report = run("validate", path)
                            self.assertEqual(report["point_count"], 3)
                            self.assertEqual(report["cell_count"], 1)
                            self.assertEqual(report["bounds"], [[0, 1], [0, 1], [0, 0]])

    def test_vtk_writers_and_readers(self):
        mesh = triangle()
        with tempfile.TemporaryDirectory() as tmp:
            tmp = pathlib.Path(tmp)
            for extension, factory, reader_factory, binary in (
                ("stl", vtk.vtkSTLWriter, vtk.vtkSTLReader, False),
                ("stl", vtk.vtkSTLWriter, vtk.vtkSTLReader, True),
                ("ply", vtk.vtkPLYWriter, vtk.vtkPLYReader, False),
                ("ply", vtk.vtkPLYWriter, vtk.vtkPLYReader, True),
                ("obj", vtk.vtkOBJWriter, None, False),
            ):
                with self.subTest(extension=extension, binary=binary):
                    path = tmp / f"input.{extension}"
                    writer = factory()
                    writer.SetInputData(mesh)
                    writer.SetFileName(str(path))
                    if extension in ("stl", "ply"):
                        if binary:
                            writer.SetFileTypeToBinary()
                        else:
                            writer.SetFileTypeToASCII()
                    self.assertEqual(writer.Write(), 1)
                    report = run("validate", path)
                    self.assertEqual(report["point_count"], 3)
                    self.assertEqual(report["cell_count"], 1)
                    self.assertEqual(report["bounds"], [[0, 1], [0, 1], [0, 0]])
                    if reader_factory is not None:
                        output = tmp / f"output.{extension}"
                        run("convert", path, output)
                        reader = reader_factory()
                        reader.SetFileName(str(output))
                        reader.Update()
                        result = reader.GetOutput()
                        self.assertEqual(result.GetNumberOfPoints(), 3)
                        self.assertEqual(result.GetNumberOfCells(), 1)
                        self.assertEqual(result.GetBounds(), (0, 1, 0, 1, 0, 0))
            for extension, factory in (
                ("vtu", vtk.vtkXMLUnstructuredGridReader),
                ("vtp", vtk.vtkXMLPolyDataReader),
            ):
                destination = tmp / f"output.{extension}"
                run("convert", tmp / "input.obj", destination)
                reader = factory()
                reader.SetFileName(str(destination))
                reader.Update()
                self.assertEqual(reader.GetOutput().GetCellType(0), 5)
                self.assertEqual(reader.GetOutput().GetBounds(), (0, 1, 0, 1, 0, 0))


if __name__ == "__main__":
    unittest.main()
