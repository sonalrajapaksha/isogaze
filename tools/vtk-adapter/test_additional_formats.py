import base64
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest

import vtk


CLI = Path(sys.argv.pop(1)).resolve()
ENV = dict(os.environ, ISOGAZE_VTK_PYTHON=sys.executable)


def call(*args):
    result = subprocess.run([CLI, *args], capture_output=True, text=True, env=ENV)
    if result.returncode:
        raise AssertionError(result.stderr)
    return json.loads(result.stdout)


def triangle():
    points = vtk.vtkPoints()
    for point in ((0, 0, 0), (1, 0, 0), (0, 1, 0)):
        points.InsertNextPoint(*point)
    cells = vtk.vtkCellArray()
    cells.InsertNextCell(3)
    for index in range(3):
        cells.InsertCellPoint(index)
    data = vtk.vtkPolyData()
    data.SetPoints(points)
    data.SetPolys(cells)
    return data


def image(dimensions):
    data = vtk.vtkImageData()
    data.SetDimensions(*dimensions)
    data.AllocateScalars(vtk.VTK_UNSIGNED_CHAR, 3)
    for index in range(data.GetNumberOfPoints()):
        data.GetPointData().GetScalars().SetTuple3(index, index * 8, 100, 200)
    return data


def write(path, factory, data, setter="SetFileName"):
    writer = getattr(vtk, factory)()
    writer.SetInputData(data)
    getattr(writer, setter)(str(path))
    writer.Write()
    if not path.is_file():
        raise AssertionError(f"{factory} did not write {path}")


def raw_image(path):
    pixels = bytes(range(12))
    if path.suffix == ".nrrd":
        path.write_bytes(b"NRRD0005\ntype: uchar\ndimension: 4\nsizes: 1 2 2 2\nkinds: list domain domain domain\nencoding: raw\n\n" + pixels[:8])
    elif path.suffix == ".tga":
        path.write_bytes(struct.pack("<BBBHHBHHHHBB", 0, 0, 2, 0, 0, 0, 0, 0, 2, 2, 24, 32) + pixels)
    else:
        header = bytearray(1024)
        struct.pack_into("<10i", header, 0, 2, 2, 2, 0, 0, 0, 0, 2, 2, 2)
        struct.pack_into("<6f", header, 40, 2, 2, 2, 90, 90, 90)
        struct.pack_into("<3i", header, 64, 1, 2, 3)
        header[208:216] = b"MAP DA\x00\x00"
        path.write_bytes(header + pixels[:8])


def gltf(path):
    data = struct.pack("<9f3H", 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 1, 2)
    path.write_text(json.dumps({
        "asset": {"version": "2.0"},
        "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "buffers": [{"byteLength": len(data), "uri": "data:application/octet-stream;base64," + base64.b64encode(data).decode()}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 36}, {"buffer": 0, "byteOffset": 36, "byteLength": 6}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]},
            {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"},
        ],
    }))


class AdditionalFormats(unittest.TestCase):
    def test_raster_readers(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            for extension, writer, depth in (
                ("png", "PNG", 1), ("jpg", "JPEG", 1), ("bmp", "BMP", 1),
                ("tiff", "TIFF", 1), ("ppm", "PNM", 1), ("mha", "MetaImage", 2),
                ("nii", "NIFTIImage", 2), ("nrrd", None, 2), ("mrc", None, 2),
                ("tga", None, 1),
            ):
                with self.subTest(extension=extension):
                    path = root / f"image.{extension}"
                    if writer:
                        write(path, f"vtk{writer}Writer", image((2, 2, depth)))
                    else:
                        raw_image(path)
                    report = call("validate", path)
                    self.assertEqual(report["point_count"], 4 * depth)
                    self.assertEqual(report["cell_count"], 1)
                    self.assertTrue(report["fields"])

    def test_geometry_readers(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            for extension, writer, setter in (
                ("byu", "vtkBYUWriter", "SetGeometryFileName"),
                ("facet", "vtkFacetWriter", "SetFileName"),
                ("mni", "vtkMNIObjectWriter", "SetFileName"),
            ):
                with self.subTest(extension=extension):
                    path = root / f"mesh.{extension}"
                    write(path, writer, triangle(), setter)
                    report = call("validate", path)
                    self.assertEqual(report["point_count"], 3)
                    self.assertEqual(report["cell_count"], 1)
            for extension, contents, cell_count in (
                ("xyz", "0 0 0\n1 0 0\n0 1 0\n", 3),
                ("ucd", "3 1 0 0 0\n1 0 0 0\n2 1 0 0\n3 0 1 0\n1 1 tri 1 2 3\n", 1),
                ("geojson", '{"type":"FeatureCollection","features":[{"type":"Feature","geometry":{"type":"Polygon","coordinates":[[[0,0],[1,0],[0,1],[0,0]]]},"properties":{}}]}', 1),
                ("gltf", None, 1),
            ):
                with self.subTest(extension=extension):
                    path = root / f"mesh.{extension}"
                    if contents is None:
                        gltf(path)
                    else:
                        path.write_text(contents)
                    report = call("validate", path)
                    self.assertEqual(report["point_count"], 3)
                    self.assertEqual(report["cell_count"], cell_count)
            data = vtk.vtkPartitionedDataSet()
            data.SetPartition(0, triangle())
            assembly = vtk.vtkPartitionedDataSetCollection()
            assembly.SetPartition(0, 0, triangle())
            for extension, writer, dataset in (
                ("vtpd", "vtkXMLPartitionedDataSetWriter", data),
                ("vtpc", "vtkXMLPartitionedDataSetCollectionWriter", assembly),
            ):
                with self.subTest(extension=extension):
                    path = root / f"mesh.{extension}"
                    write(path, writer, dataset)
                    report = call("validate", path)
                    self.assertEqual(report["point_count"], 3)
                    self.assertEqual(report["cell_count"], 1)


if __name__ == "__main__":
    unittest.main()
