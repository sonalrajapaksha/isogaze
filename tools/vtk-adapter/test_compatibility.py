import ctypes as c
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest

import vtkmodules
from vtkmodules.vtkIONetCDF import vtkNetCDFCFReader


ISOGAZE = pathlib.Path(sys.argv.pop(1)).resolve()
ENV = dict(os.environ, ISOGAZE_VTK_PYTHON=sys.executable)


def library(name):
    root = pathlib.Path(vtkmodules.__file__).parent
    candidates = [*root.glob(f"libvtk{name}*"), *root.glob(f".dylibs/libvtk{name}*")]
    return c.CDLL(str(candidates[0]))


def call(lib, prefix, name, *args):
    status = getattr(lib, prefix + name)(*args)
    if status:
        raise RuntimeError(f"{name} returned {status}")


def write_cgns(path):
    lib = library("cgns")
    file_id, base, zone = c.c_int(), c.c_int(), c.c_int()
    invoke = lambda name, *args: call(lib, "vtkcgns_cg_", name, *args)
    invoke("open", os.fsencode(path), 1, c.byref(file_id))
    try:
        invoke("base_write", file_id, b"Base", 3, 3, c.byref(base))
        invoke("zone_write", file_id, base, b"Tet", (c.c_int64 * 3)(4, 1, 0), 3, c.byref(zone))
        for name, values in (
            (b"CoordinateX", (0, 1, 0, 0)),
            (b"CoordinateY", (0, 0, 1, 0)),
            (b"CoordinateZ", (0, 0, 0, 1)),
        ):
            invoke("coord_write", file_id, base, zone, 4, name, (c.c_double * 4)(*values), c.byref(c.c_int()))
        invoke("section_write", file_id, base, zone, b"Volume", 10, c.c_int64(1), c.c_int64(1), 0, (c.c_int64 * 4)(1, 2, 3, 4), c.byref(c.c_int()))
    finally:
        invoke("close", file_id)


def write_netcdf(path):
    lib = library("netcdf")
    invoke = lambda name, *args: call(lib, "vtknetcdf_nc_", name, *args)
    file_id = c.c_int()
    coordinates = []
    dimensions = []
    invoke("create", os.fsencode(path), 0, c.byref(file_id))
    try:
        for name, axis in ((b"z", b"Z"), (b"y", b"Y"), (b"x", b"X")):
            dimension, variable = c.c_int(), c.c_int()
            invoke("def_dim", file_id, name, c.c_size_t(2), c.byref(dimension))
            invoke("def_var", file_id, name, 6, 1, c.byref(dimension), c.byref(variable))
            invoke("put_att_text", file_id, variable, b"axis", c.c_size_t(1), axis)
            coordinates.append(variable)
            dimensions.append(dimension.value)
        field = c.c_int()
        invoke("def_var", file_id, b"pressure", 6, 3, (c.c_int * 3)(*dimensions), c.byref(field))
        invoke("enddef", file_id)
        for variable in coordinates:
            invoke("put_var_double", file_id, variable, (c.c_double * 2)(0, 1))
        invoke("put_var_double", file_id, field, (c.c_double * 8)(*range(8)))
    finally:
        invoke("close", file_id)


def write_ensight(path):
    path.write_text("FORMAT\ntype: ensight gold\nGEOMETRY\nmodel: triangle.geo\n")
    path.with_name("triangle.geo").write_text(
        "Geometry\nGenerated triangle\nnode id assign\nelement id assign\n"
        "part\n1\nTriangle\ncoordinates\n3\n0\n1\n0\n0\n0\n1\n0\n0\n0\ntria3\n1\n1 2 3\n"
    )


TEXT = {
    "tec": (
        'TITLE="Triangle"\nVARIABLES="X","Y","Z","Pressure"\n'
        'ZONE T="mesh", N=3, E=1, F=FEPOINT, ET=TRIANGLE\n'
        "0 0 0 1\n1 0 0 2\n0 1 0 3\n1 2 3\n"
    ),
    "xdmf": """<Xdmf Version="2.0"><Domain><Grid Name="triangle" GridType="Uniform">
<Topology TopologyType="Triangle" NumberOfElements="1"><DataItem Format="XML" DataType="Int" Dimensions="1 3">0 1 2</DataItem></Topology>
<Geometry GeometryType="XYZ"><DataItem Format="XML" Dimensions="3 3">0 0 0 1 0 0 0 1 0</DataItem></Geometry></Grid></Domain></Xdmf>""",
    "p3d": "2 2 2\n0 1 0 1 0 1 0 1\n0 0 1 1 0 0 1 1\n0 0 0 0 1 1 1 1\n",
    "cas": """(0 "generated tetra")
(2 3)
(10 (0 1 4 0 3))
(10 (1 1 4 1 3)(0 0 0 1 0 0 0 1 0 0 0 1))
(12 (0 1 1 0))
(12 (1 1 1 1 2))
(13 (0 1 4 0))
(13 (2 1 4 3 3)(1 3 2 1 0 1 2 4 1 0 2 3 4 1 0 3 1 4 1 0))
(45 (1 fluid fluid)())
(45 (2 wall wall)())
""",
}


def run(*args):
    process = subprocess.run([ISOGAZE, *args], capture_output=True, text=True, env=ENV)
    if process.returncode:
        raise AssertionError(process.stderr)
    return json.loads(process.stdout)


class Compatibility(unittest.TestCase):
    def test_supervised_readers(self):
        with tempfile.TemporaryDirectory() as parent:
            parent = pathlib.Path(parent)
            for extension, point_count, volume in (
                ("tec", 3, False), ("xdmf", 3, False), ("case", 3, False),
                ("xmf", 3, False), ("p3d", 8, True), ("cas", 4, True), ("cgns", 4, True), ("nc", 27, True),
            ):
                with self.subTest(extension=extension):
                    path = parent / f"input.{extension}"
                    if extension in TEXT or extension == "xmf":
                        path.write_text(TEXT["xdmf" if extension == "xmf" else extension])
                    else:
                        {"case": write_ensight, "cgns": write_cgns, "nc": write_netcdf}[extension](path)
                    inspected = run("inspect", path)
                    self.assertEqual(inspected["default_block"], "0")
                    validated = run("validate", path)
                    self.assertEqual(validated["point_count"], point_count)
                    if extension == "nc":
                        reader = vtkNetCDFCFReader()
                        reader.SetFileName(str(path))
                        reader.Update()
                        data = reader.GetOutputDataObject(0)
                        bounds = data.GetBounds()
                        self.assertEqual(validated["cell_count"], 8)
                        for actual, expected in zip(sum(validated["bounds"], []), bounds):
                            self.assertAlmostEqual(actual, expected, places=14)
                        self.assertEqual(validated["fields"][0]["tuples"], 8)
                    else:
                        self.assertEqual(validated["cell_count"], 1)
                        self.assertEqual(validated["bounds"], [[0, 1], [0, 1], [0, int(volume)]])


if __name__ == "__main__":
    unittest.main()
