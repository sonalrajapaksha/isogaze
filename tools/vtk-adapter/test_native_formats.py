import json
import pathlib
import subprocess
import sys
import tempfile
import unittest

import vtk


ISOGAZE = pathlib.Path(sys.argv.pop(1)).resolve()


def run(*args):
    finished = subprocess.run([ISOGAZE, *args], check=True, capture_output=True, text=True)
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
    def test_vtk_writers_and_readers(self):
        mesh = triangle()
        with tempfile.TemporaryDirectory() as tmp:
            tmp = pathlib.Path(tmp)
            for extension, factory, reader_factory, binary in (
                ("stl", vtk.vtkSTLWriter, vtk.vtkSTLReader, False),
                ("stl", vtk.vtkSTLWriter, vtk.vtkSTLReader, True),
                ("ply", vtk.vtkPLYWriter, vtk.vtkPLYReader, False),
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
            vtu = tmp / "output.vtu"
            run("convert", tmp / "input.obj", vtu)
            reader = vtk.vtkXMLUnstructuredGridReader()
            reader.SetFileName(str(vtu))
            reader.Update()
            self.assertEqual(reader.GetOutput().GetCellType(0), 5)
            self.assertEqual(reader.GetOutput().GetBounds(), (0, 1, 0, 1, 0, 0))


if __name__ == "__main__":
    unittest.main()
