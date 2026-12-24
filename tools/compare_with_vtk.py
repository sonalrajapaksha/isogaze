#!/usr/bin/env python3
import argparse
import itertools
import json
import math
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

import numpy as np
import vtk
from vtk.util.numpy_support import numpy_to_vtk, vtk_to_numpy

import compare_curved_cells


TOL = 3e-6
STREAM_TOL = 2e-5
SHAPES = ("tetra", "hex", "wedge", "pyramid", "mixed", "skewed")
SIZES = (1e-6, 1.0, 1e3)
SHEAR = np.array([[1, .18, .07], [0, 1, .12], [0, 0, 1]])
CORNERS = np.array([[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0],
                    [0, 0, 1], [1, 0, 1], [1, 1, 1], [0, 1, 1]])
PIECES = {
    "hex": (vtk.VTK_HEXAHEDRON, [tuple(range(8))]),
    "tetra": (vtk.VTK_TETRA, [(0, 1, 2, 6), (0, 2, 3, 6), (0, 3, 7, 6),
                             (0, 7, 4, 6), (0, 4, 5, 6), (0, 5, 1, 6)]),
    "wedge": (vtk.VTK_WEDGE, [(0, 1, 2, 4, 5, 6), (0, 2, 3, 4, 6, 7)]),
    "pyramid": (vtk.VTK_PYRAMID, [(0, 1, 2, 3, 8), (4, 7, 6, 5, 8),
                                 (0, 4, 5, 1, 8), (1, 5, 6, 2, 8),
                                 (2, 6, 7, 3, 8), (3, 7, 4, 0, 8)]),
}
JACOBIAN = np.array([[2., -3., .5], [3., -1., 0.], [.25, 0., .5]])


def array(attributes, name, values):
    data = numpy_to_vtk(np.ascontiguousarray(values), deep=True)
    fixed_width = {np.dtype("int64"): vtk.vtkTypeInt64Array,
                   np.dtype("uint64"): vtk.vtkTypeUInt64Array}.get(values.dtype)
    if fixed_width is not None:
        explicit = fixed_width()
        explicit.DeepCopy(data)
        data = explicit
    data.SetName(name)
    attributes.AddArray(data)


def values(attributes, name):
    found = attributes.GetArray(name)
    if found is None:
        raise ValueError(f"array {name!r} is missing")
    return vtk_to_numpy(found)


def transform(point, shape, size):
    return size * ((SHEAR if shape == "skewed" else np.eye(3)) @ point)


def mesh(shape, size, n):
    grid = vtk.vtkUnstructuredGrid()
    points = vtk.vtkPoints()
    points.SetDataTypeToDouble()
    grid.SetPoints(points)
    ids = {}
    gates = []
    kinds = ("hex", "tetra", "wedge", "pyramid") if shape in {"mixed", "skewed"} else (shape,)
    for block, kind in enumerate(kinds):
        cell_type, pieces = PIECES[kind]
        for i, j, k in itertools.product(range(n), repeat=3):
            corners = (CORNERS + [i, j, k]) / n + [2 * block, 0, 0]
            corners = np.vstack([corners, corners.mean(axis=0)])
            for piece in pieces:
                conn = []
                for local in piece:
                    point = tuple(corners[local])
                    if point not in ids:
                        ids[point] = points.InsertNextPoint(transform(point, shape, size))
                    conn.append(ids[point])
                grid.InsertNextCell(cell_type, len(conn), conn)
                gates.append(1 if i < n / 2 else 0)
    xyz = vtk_to_numpy(points.GetData())
    x, y, z = (xyz / size).T
    pd, cd = grid.GetPointData(), grid.GetCellData()
    array(pd, "height", z)
    array(pd, "lateral", y)
    array(pd, "p", 1 + x + 2*y + 3*z)
    array(pd, "ones", np.ones(len(xyz)))
    array(pd, "point_constant", np.full(len(xyz), 2.))
    array(pd, "velocity", np.broadcast_to([size, 0., 0.], xyz.shape))
    array(pd, "affine", (xyz / size) @ JACOBIAN.T)
    array(pd, "displacement", xyz * [.25, -.25, .125])
    array(pd, "point_id", np.arange(len(xyz), dtype=np.int64) + 2**54)
    array(cd, "gate", np.array(gates, dtype=np.int32))
    array(cd, "ones", np.ones(len(gates)))
    array(cd, "p", np.array(gates, dtype=float))
    array(cd, "cell_id", np.arange(len(gates), dtype=np.uint64) + 2**54)
    return grid


def write_grid(grid, path, mode="ascii"):
    if mode.startswith("legacy"):
        writer = vtk.vtkUnstructuredGridWriter()
        if "42" in mode:
            writer.SetFileVersion(42)
        if "ascii" in mode:
            writer.SetFileTypeToASCII()
        else:
            writer.SetFileTypeToBinary()
    else:
        writer = vtk.vtkXMLUnstructuredGridWriter()
        if mode == "ascii":
            writer.SetDataModeToAscii()
            writer.SetCompressorTypeToNone()
        elif mode in {"binary", "inline_uncompressed"}:
            writer.SetDataModeToBinary()
            if mode == "inline_uncompressed":
                writer.SetCompressorTypeToNone()
        else:
            writer.SetDataModeToAppended()
            writer.SetEncodeAppendedData(mode in {"appended_base64", "base64_uncompressed"})
            if mode == "appended_lz4":
                writer.SetCompressorTypeToLZ4()
            elif mode in {"raw_uncompressed", "base64_uncompressed"}:
                writer.SetCompressorTypeToNone()
    writer.SetInputData(grid)
    writer.SetFileName(str(path))
    if writer.Write() != 1:
        raise ValueError(f"VTK could not write {path}")


def read_grid(content):
    reader = vtk.vtkXMLUnstructuredGridReader()
    reader.ReadFromInputStringOn()
    reader.SetInputString(content)
    reader.Update()
    if reader.GetErrorCode():
        raise ValueError(f"VTK could not load the serialized output ({reader.GetErrorCode()})")
    return reader.GetOutput()


def filter_vtk(name, data, configure=None):
    op = getattr(vtk, name)()
    op.SetInputData(data)
    if configure:
        configure(op)
    op.Update()
    return op.GetOutput()


def input_array(op, name, association=0):
    op.SetInputArrayToProcess(0, 0, 0, association, name)


def cutter(data, normal, origin):
    plane = vtk.vtkPlane()
    plane.SetNormal(normal)
    plane.SetOrigin(origin)
    return filter_vtk("vtkCutter", data, lambda op: (
        op.SetCutFunction(plane), op.SetOutputPointsPrecision(vtk.vtkAlgorithm.DOUBLE_PRECISION)))


def contour(data, name, level):
    return filter_vtk("vtkContourFilter", data, lambda op: (
        input_array(op, name), op.SetValue(0, level),
        op.SetOutputPointsPrecision(vtk.vtkAlgorithm.DOUBLE_PRECISION)))


def integral(data):
    return filter_vtk("vtkIntegrateAttributes", data)


def measure(data, name):
    if not data.GetNumberOfCells():
        return 0.
    if name == "Volume":
        sizes = filter_vtk("vtkCellSizeFilter", data)
        return np.abs(values(sizes.GetCellData(), name)).sum()
    return values(integral(data).GetCellData(), name)[0]


def geometry(data):
    cells = [tuple(data.GetCell(i).GetPointIds().GetId(j)
                   for j in range(data.GetCell(i).GetNumberOfPoints()))
             for i in range(data.GetNumberOfCells())]
    return cells, [data.GetCellType(i) for i in range(len(cells))]


def used_bounds(data):
    if not data.GetNumberOfCells():
        raise ValueError("a geometric result expected to have cells is empty")
    cells, _ = geometry(data)
    pts = vtk_to_numpy(data.GetPoints().GetData())[np.unique(list(itertools.chain.from_iterable(cells)))]
    return np.stack([pts.min(axis=0), pts.max(axis=0)], axis=1).ravel()


def cli(binary, *args):
    return subprocess.run([binary, *map(str, args)], capture_output=True, timeout=30)


def command(binary, *args):
    result = cli(binary, *args)
    if result.returncode:
        raise ValueError(f"isogaze {args[0]} exited {result.returncode}: "
                         f"{result.stderr.decode(errors='replace').strip()}")
    return result.stdout


def new_project(binary, source, project, nodes, probe, **settings):
    filters = project.with_suffix(".filters")
    filters.write_text(json.dumps({"nodes": nodes}))
    opts = {"slice_field": "p", "slice_normal": "0,0,1", "slice_offset": probe[2],
            "contour_field": "height", "contour_value": .37, "threshold_field": "gate",
            "threshold_min": 1, "threshold_max": 1, "history_field": "p",
            "probe": ",".join(map(str, probe)), **settings}
    argv = [item for key, value in opts.items() for item in ("--" + key.replace("_", "-"), value)]
    command(binary, "save-project", source, "--out", project, "--filters", filters, *argv)
    return project


def node(index, kind, upstream=1, **options):
    return {"id": index, "input": upstream, "kind": kind, **options}


def node_grid(binary, project, index):
    return read_grid(command(binary, "execute", project, "--node-vtu", index))


class Checks:
    def __init__(self):
        self.failures = 0
        self.count = 0

    def check(self, label, error, limit=TOL):
        self.count += 1
        passed = math.isfinite(error) and error <= limit
        self.failures += not passed
        print(f"{label:<43} err={error:10.3g} limit={limit:.3g}{'' if passed else ' FAIL'}")

    def test(self, label, operation, limit=TOL):
        try:
            self.check(label, operation(), limit)
        except (ValueError, OSError, KeyError, subprocess.TimeoutExpired) as error:
            self.failures += 1
            self.count += 1
            print(f"{label:<43} FAIL {error}")


def error(actual, expected, scale=1):
    a, b = np.asarray(actual), np.asarray(expected)
    if a.shape != b.shape or not np.isfinite(a).all() or not np.isfinite(b).all():
        return math.inf
    return float(np.max(np.abs(a - b), initial=0)) / scale


def agreement(a, b, exact, scale=1):
    return max(error(a, exact, scale), error(b, exact, scale), error(a, b, scale))


def reader_error(binary, grid, directory, sizes, modes):
    largest = 0
    for mode in modes:
        source = directory / ("échantillon source.vtk" if mode.startswith("legacy") else "échantillon source.vtu")
        output = directory / "converted.vtu"
        write_grid(grid, source, mode)
        command(binary, "convert", source, output)
        decoded = read_grid(output.read_bytes())
        largest = max(largest, equivalent_grid(grid, decoded, sizes, mode))
        output.unlink()
    return largest


def equivalent_grid(grid, decoded, size, mode):
    expected_points = np.asarray([grid.GetPoint(i) for i in range(grid.GetNumberOfPoints())])
    actual_points = vtk_to_numpy(decoded.GetPoints().GetData())
    largest = error(actual_points, expected_points, size)
    original_cells, original_types = geometry(grid)
    actual_cells, actual_types = geometry(decoded)
    if mode == "vti" or mode == "vtr":
        original_cells = [tuple(cell[i] for i in (0, 1, 3, 2, 4, 5, 7, 6)) for cell in original_cells]
        original_types = [vtk.VTK_HEXAHEDRON if t == vtk.VTK_VOXEL else t for t in original_types]
    if (original_cells, original_types) != (actual_cells, actual_types):
        raise ValueError(f"{mode} connectivity or cell types changed")
    for original, read in ((grid.GetPointData(), decoded.GetPointData()),
                           (grid.GetCellData(), decoded.GetCellData())):
        names = {original.GetArrayName(i) for i in range(original.GetNumberOfArrays())}
        actual_names = {read.GetArrayName(i) for i in range(read.GetNumberOfArrays())}
        if names != actual_names:
            raise ValueError(f"{mode} changed the field names: {names ^ actual_names}")
        for name in sorted(names):
            a, b = (values(attributes, name) for attributes in (original, read))
            if a.dtype != b.dtype or a.shape != b.shape:
                raise ValueError(f"{mode} changed the data type or shape of {name}: {a.dtype}{a.shape} -> {b.dtype}{b.shape}")
            if (a.dtype.kind in "iu" or "ascii" not in mode) and not np.array_equal(a, b):
                raise ValueError(f"{mode} changed values of {name}")
            largest = max(largest, error(a, b, max(np.abs(a).max(initial=1), 1)))
    return largest


def quadratic_mesh(size, curved, names=None):
    if names is None:
        names = ("QuadraticEdge", "QuadraticTriangle", "QuadraticQuad",
                 "QuadraticTetra", "QuadraticHexahedron", "QuadraticWedge",
                 "QuadraticPyramid", "BiQuadraticQuad", "TriQuadraticHexahedron")
    grid = vtk.vtkUnstructuredGrid()
    points = vtk.vtkPoints()
    points.SetDataTypeToDouble()
    grid.SetPoints(points)
    scalar = []
    for block, name in enumerate(names):
        cell = getattr(vtk, "vtk" + name)()
        local = np.asarray(cell.GetParametricCoords()).reshape(-1, 3)
        physical = local.copy()
        if name == "QuadraticPyramid":
            physical[4, :2] = .5
            physical[9:, :2] = (physical[:4, :2] + .5) / 2
        x, y, z = physical.T.copy()
        scalar.extend(1 + x*x + 2*y*y + 3*z*z + x*y)
        if curved:
            physical[:, 2] = z * (1 + .14*x) + .13*x*x
        indices = [points.InsertNextPoint(size * (xyz + [block*2, 0, 0])) for xyz in physical]
        grid.InsertNextCell(cell.GetCellType(), len(indices), indices)
    array(grid.GetPointData(), "quadratic", np.asarray(scalar))
    array(grid.GetCellData(), "material", np.arange(len(names), dtype=np.int32) + 8)
    return grid


def quadratic_readers(stat, binary, directory):
    modes = ("ascii", "binary", "appended_raw", "appended_base64", "appended_lz4",
             "inline_uncompressed", "raw_uncompressed", "base64_uncompressed",
             "legacy_ascii", "legacy_binary", "legacy42_ascii", "legacy42_binary")
    for size, curved in itertools.product(SIZES, (False, True)):
        grid = quadratic_mesh(size, curved)
        for mode in modes:
            stat.test(f"VTK quadratic {size:g} {curved} {mode}",
                      lambda: reader_error(binary, grid, directory, size, (mode,)), 1e-7)
    adapter = os.environ.get("ISOGAZE_VTK_PYTHON")
    if not adapter:
        print("Exodus quadratic SKIP (set ISOGAZE_VTK_PYTHON)")
        return
    for name in ("QuadraticTetra", "QuadraticHexahedron", "QuadraticWedge"):
        def exodus_round_trip():
            grid = quadratic_mesh(1, True, (name,))
            source, output = directory / f"{name}.e", directory / f"{name}.vtu"
            writer = vtk.vtkIOSSWriter()
            writer.SetInputDataObject(grid)
            writer.SetFileName(str(source))
            if writer.Write() != 1:
                raise ValueError(f"VTK could not write {source}")
            requests = [
                {"version": 1, "id": 1, "op": "open", "path": str(source)},
                {"version": 1, "id": 2, "op": "save_data", "node": 1, "path": str(output)},
            ]
            process = subprocess.run(
                [binary, "script"], input="".join(json.dumps(req) + "\n" for req in requests),
                text=True, capture_output=True, timeout=30)
            replies = [json.loads(line) for line in process.stdout.splitlines()]
            if process.returncode or len(replies) != 2 or any("error" in reply for reply in replies):
                raise ValueError(f"Exodus open/export failed: {replies}, {process.stderr}")
            decoded = read_grid(output.read_bytes())
            original = grid.GetCell(0)
            if decoded.GetNumberOfCells() != 1 or decoded.GetCellType(0) != original.GetCellType():
                raise ValueError("Exodus changed the number or type of cells")
            actual = decoded.GetCell(0)
            original_points = vtk_to_numpy(original.GetPoints().GetData())
            actual_points = vtk_to_numpy(actual.GetPoints().GetData())
            original_field = values(grid.GetPointData(), "quadratic")[list(geometry(grid)[0][0])]
            actual_field = values(decoded.GetPointData(), "quadratic")[list(geometry(decoded)[0][0])]
            return max(error(actual_points, original_points), error(actual_field, original_field),
                       error(values(decoded.GetCellData(), "material"), [8]))

        stat.test(f"Exodus quadratic {name}", exodus_round_trip, 1e-7)


def other_readers(stat, binary, directory):
    image = vtk.vtkImageData()
    image.SetDimensions(3, 3, 3)
    image.SetOrigin(-1, -2, -3)
    image.SetSpacing(.25, .5, .75)
    rect = vtk.vtkRectilinearGrid()
    rect.SetDimensions(3, 3, 3)
    for axis, coords in zip("XYZ", ([-1., 0., 2.], [-1., .6, 3.], [0., .7, 1.3])):
        getattr(rect, f"Set{axis}Coordinates")(numpy_to_vtk(np.asarray(coords), deep=True))
    structured = vtk.vtkStructuredGrid()
    structured.SetDimensions(3, 3, 3)
    xyz = np.asarray([image.GetPoint(i) for i in range(image.GetNumberOfPoints())])
    points = vtk.vtkPoints()
    points.SetData(numpy_to_vtk(xyz @ SHEAR.T, deep=True))
    structured.SetPoints(points)
    poly = filter_vtk("vtkTriangleFilter",
                      filter_vtk("vtkDataSetSurfaceFilter", mesh("hex", 1, 2)))
    for extension, dataset, writer in (
        ("vti", image, vtk.vtkXMLImageDataWriter),
        ("vtr", rect, vtk.vtkXMLRectilinearGridWriter),
        ("vts", structured, vtk.vtkXMLStructuredGridWriter),
        ("vtp", poly, vtk.vtkXMLPolyDataWriter),
    ):
        array(dataset.GetPointData(), "a vector", np.asarray([
            dataset.GetPoint(i) for i in range(dataset.GetNumberOfPoints())]))
        array(dataset.GetCellData(), "identifiant", np.arange(dataset.GetNumberOfCells(), dtype=np.int32))
        def round_trip():
            source = directory / f"reader.{extension}"
            output = directory / f"reader-{extension}.vtu"
            vtk_writer = writer()
            vtk_writer.SetInputData(dataset)
            vtk_writer.SetFileName(str(source))
            vtk_writer.SetDataModeToAppended()
            if vtk_writer.Write() != 1:
                raise ValueError(f"VTK could not write {source}")
            command(binary, "convert", source, output)
            return equivalent_grid(dataset, read_grid(output.read_bytes()), 1, extension)
        stat.test(f"reader {extension} (VTK appended)", round_trip)


def vtk_probe(grid, point):
    points = vtk.vtkPoints()
    points.SetDataTypeToDouble()
    points.InsertNextPoint(point)
    sample = vtk.vtkPolyData()
    sample.SetPoints(points)
    return filter_vtk("vtkProbeFilter", sample, lambda op: op.SetSourceData(grid)).GetPointData()


def vtk_stream(grid, point, size):
    return filter_vtk("vtkStreamTracer", grid, lambda op: (
        input_array(op, "velocity"), op.SetStartPosition(point), op.SetIntegratorTypeToRungeKutta45(),
        op.SetIntegrationDirectionToForward(), op.SetMaximumPropagation(.2 * size),
        op.SetIntegrationStepUnit(vtk.vtkStreamTracer.LENGTH_UNIT),
        op.SetMinimumIntegrationStep(.001 * size), op.SetInitialIntegrationStep(.03 * size),
        op.SetMaximumIntegrationStep(.03 * size),
        op.SetTerminalSpeed(1e-10), op.SetComputeVorticity(False)))


def point_line_error(data, point, size):
    if data.GetNumberOfPoints() < 2 or data.GetNumberOfCells() != 1:
        raise ValueError("expected one traced polyline with at least two points")
    xyz = vtk_to_numpy(data.GetPoints().GetData())
    finish = point + [size * .2, 0, 0]
    return max(error(xyz[0], point, size), error(xyz[-1], finish, size),
               error(xyz[:, 1:], np.broadcast_to(point[1:], xyz[:, 1:].shape), size),
               abs(measure(data, "Length") / size - .2))


def vtk_clip(grid, kind, parameters, side="inside"):
    if kind == "box":
        low, high = parameters
        bounds = [value for pair in zip(low, high) for value in pair]
        op = vtk.vtkBoxClipDataSet()
        op.SetInputData(grid)
        op.GenerateClippedOutputOn()
        op.SetBoxClip(*bounds)
        op.Update()
        return op.GetOutput() if side == "inside" else op.GetClippedOutput()
    if kind == "plane":
        implicit = vtk.vtkPlane()
        implicit.SetNormal(0, 0, 1)
        implicit.SetOrigin(0, 0, parameters)
    else:
        center, radius = parameters
        implicit = vtk.vtkSphere()
        implicit.SetCenter(center)
        implicit.SetRadius(radius)
    return filter_vtk("vtkClipDataSet", grid, lambda op: (
        op.SetClipFunction(implicit), op.SetInsideOut(side == "inside"),
        op.SetOutputPointsPrecision(vtk.vtkAlgorithm.DOUBLE_PRECISION)))



def whole_cell_error(original, retained, expected_clip, size):
    sizes = filter_vtk("vtkCellSizeFilter", expected_clip)
    volumes = np.abs(values(sizes.GetCellData(), "Volume"))
    expected = set(values(sizes.GetCellData(), "cell_id")[volumes > size**3 * 1e-12])
    actual = values(retained.GetCellData(), "cell_id")
    if set(actual) != expected or len(actual) != len(expected):
        raise ValueError(f"whole-cell selection differs: {len(set(actual)-expected)} extra, "
                         f"{len(expected-set(actual))} missing")
    assert retained.GetNumberOfCells() == len(actual)
    indices = {number: i for i, number in enumerate(values(original.GetCellData(), "cell_id"))}
    cells, kinds = geometry(retained)
    baseline_cells, baseline_kinds = geometry(original)
    points = vtk_to_numpy(original.GetPoints().GetData())
    retained_points = vtk_to_numpy(retained.GetPoints().GetData())
    peak = 0.
    for i, number in enumerate(actual):
        ref = indices[number]
        if kinds[i] != baseline_kinds[ref]:
            raise ValueError("a whole cell changed its VTK cell type")
        peak = max(peak, error(retained_points[list(cells[i])],
                               points[list(baseline_cells[ref])], size))
    return peak

def derivatives(data):
    return filter_vtk("vtkGradientFilter", data, lambda op: (
        op.SetInputScalars(0, "affine"), op.SetComputeDivergence(True),
        op.SetComputeVorticity(True), op.SetComputeQCriterion(True))).GetPointData()


def derivative_error(grid, reference, quantity, size):
    gradient = JACOBIAN / size
    expected = {
        "gradient": gradient.flatten(),
        "divergence": np.trace(gradient),
        "vorticity": [gradient[2, 1] - gradient[1, 2], gradient[0, 2] - gradient[2, 0],
                      gradient[1, 0] - gradient[0, 1]],
        "q_criterion": -.5 * np.trace(gradient @ gradient),
    }[quantity]
    name = {"gradient": "Gradients", "divergence": "Divergence", "vorticity": "Vorticity",
            "q_criterion": "Q-criterion"}[quantity]
    a = values(grid.GetPointData(), f"affine_{quantity}")
    b = values(reference, name)
    exact = np.broadcast_to(expected, a.shape)
    return agreement(a, b, exact, np.max(np.abs(expected)))


def check_geometry(stat, stem, actual, reference, dimension, exact, size, bounds=None):
    def compare():
        result = actual()
        vtk_result = reference()
        gap = agreement(measure(result, dimension), measure(vtk_result, dimension),
                        exact * size ** {"Length": 1, "Area": 2, "Volume": 3}[dimension],
                        size ** {"Length": 1, "Area": 2, "Volume": 3}[dimension])
        if bounds is not None:
            return max(gap, agreement(used_bounds(result), used_bounds(vtk_result), bounds, size))
        return max(gap, error(used_bounds(result), used_bounds(vtk_result), size))
    stat.test(stem, compare)


def surface_area(shape):
    basis = SHEAR if shape == "skewed" else np.eye(3)
    return 2 * sum(np.linalg.norm(np.cross(basis[:, i], basis[:, j]))
                   for i, j in ((0, 1), (0, 2), (1, 2)))


def check_mesh(stat, binary, directory, shape, size, n, existing_only):
    tag = f"{shape}/{size:g}"
    grid = mesh(shape, size, n)
    blocks = 4 if shape in {"mixed", "skewed"} else 1
    probe = transform(np.array([.21, .34, .37]), shape, size)
    source = directory / "champ d'essai échelle.vtu"
    write_grid(grid, source)
    lo, hi = np.array([.35, .25, .21]) * size, np.array([.8, .73, .78]) * size
    center, radius = np.array([.55, .56, .5]) * size, .30 * size
    deriv = ("gradient", "divergence", "vorticity", "q_criterion")
    base_nodes = [
        node(7, "contour", 3, field="lateral", value=.37),
        node(8, "streamlines", field="velocity", association="point",
             seeds={"point": probe.tolist()},
             options={"direction": "forward", "max_time": .2, "max_step": .03}),
    ]
    more_nodes = [
        node(9, "clip", shape={"type": "plane", "normal": [0, 0, 1], "offset": probe[2]},
             side="inside"),
        node(10, "clip", shape={"type": "box", "low": lo.tolist(), "high": hi.tolist()},
             side="inside"),
        node(11, "clip", shape={"type": "sphere", "center": center.tolist(), "radius": radius},
             side="inside"),
        *[node(i, "derivative", field="affine", association="point", quantity=q)
          for i, q in enumerate(deriv, 12)],
        node(16, "convert", to="cell"), node(17, "convert", to="point"),
        node(18, "integrate"), node(19, "integrate", 3), node(20, "integrate", 7),
        node(21, "warp", by={"type": "vector", "field": "displacement"}, scale=.5),
        node(22, "slice", field="p", normal=[1, 0, 0], offset=.6 * size),
        node(23, "integrate", 22),
    ]
    clip_specs = (
        ("plane", probe[2], {"normal": [0, 0, 1], "offset": probe[2]}, .37 * blocks),
        ("box", (lo, hi), {"low": lo.tolist(), "high": hi.tolist()}, np.prod((hi - lo) / size)),
        ("sphere", (center, radius), {"center": center.tolist(), "radius": radius}, 4/3 * math.pi * .30**3),
    )
    clip_variants = {}
    for i, (kind, parameters, config, enclosed) in enumerate(clip_specs):
        for j, (side, whole) in enumerate((("outside", False), ("inside", True), ("outside", True))):
            index = 30 + i * 3 + j
            more_nodes.append(node(index, "clip", shape={"type": kind, **config},
                                   side=side, whole_cells=whole))
            clip_variants[index] = (kind, parameters, enclosed, side, whole)
    stat.test(f"{tag} readers (five VTK encodings)", lambda: reader_error(
        binary, grid, directory, size, ("ascii", "binary", "appended", "legacy", "legacy_ascii")))
    project = new_project(binary, source, directory / "analysis.json",
                          base_nodes, probe)
    core = lambda i: node_grid(binary, project, i)
    slice_ref = cutter(grid, (0, 0, 1), probe)
    check_geometry(stat, f"{tag} surface", lambda: core(2),
                   lambda: filter_vtk("vtkDataSetSurfaceFilter", grid), "Area",
                   blocks * surface_area(shape), size, grid.GetBounds())
    check_geometry(stat, f"{tag} slice", lambda: core(3), lambda: slice_ref,
                   "Area", blocks, size)
    check_geometry(stat, f"{tag} contour", lambda: core(4), lambda: contour(grid, "height", .37),
                   "Area", blocks, size)
    check_geometry(stat, f"{tag} threshold", lambda: core(5),
                   lambda: filter_vtk("vtkThreshold", grid, lambda op: (
                       input_array(op, "gate", 1), op.SetLowerThreshold(1), op.SetUpperThreshold(1))),
                   "Volume", .5 * blocks, size)
    section_ref = contour(slice_ref, "lateral", .37)
    check_geometry(stat, f"{tag} contour of slice", lambda: core(7), lambda: section_ref,
                   "Length", blocks, size)
    def probe_error():
        reference = vtk_probe(grid, probe)
        if values(reference, "vtkValidPointMask")[0] != 1:
            raise ValueError("reference probe missed the mesh")
        summary = json.loads(command(binary, "execute", project))
        found = {field["name"]: field["values"] for field in summary["outputs"]["probe"]["fields"]}
        point = probe / size
        expected = {"height": [point[2]], "lateral": [point[1]], "ones": [1.],
                    "affine": JACOBIAN @ point, "velocity": [size, 0., 0.], "gate": [1.]}
        return max(agreement(np.ravel(found[key]), np.ravel(values(reference, key)), exact,
                             size if key == "velocity" else 1.)
                   for key, exact in expected.items())
    stat.test(f"{tag} probe", probe_error)
    stat.test(f"{tag} streamlines", lambda: max(point_line_error(core(8), probe, size),
              point_line_error(vtk_stream(grid, probe, size), probe, size)), STREAM_TOL)
    if existing_only:
        return
    advanced = {filter_spec["id"]: filter_spec for filter_spec in base_nodes + more_nodes}
    def project_for(index):
        filters = []
        upstream = index
        while upstream in advanced:
            spec = advanced[upstream]
            filters.insert(0, spec)
            upstream = spec["input"]
        path = directory / f"advanced-{index}.json"
        return new_project(binary, source, path, filters, probe)

    def core_advanced(index):
        return node_grid(binary, project_for(index), index)

    def measures_for(index):
        summary = json.loads(command(binary, "execute", project_for(index)))["outputs"]
        return next(entry["measures"] for entry in summary["filters"] if entry["id"] == index)

    check_geometry(stat, f"{tag} plane clip", lambda: core_advanced(9),
                   lambda: vtk_clip(grid, "plane", probe[2]), "Volume", .37 * blocks, size)
    check_geometry(stat, f"{tag} box clip", lambda: core_advanced(10),
                   lambda: vtk_clip(grid, "box", (lo, hi)), "Volume", np.prod((hi - lo) / size), size)
    stat.test(f"{tag} sphere clip (faceted)", lambda: agreement(
        measure(core_advanced(11), "Volume"), measure(vtk_clip(grid, "sphere", (center, radius)), "Volume"),
        4/3 * math.pi * radius**3, size**3), 1.5 / n**2)
    for index, (kind, parameters, enclosed, side, whole) in clip_variants.items():
        reference = vtk_clip(grid, kind, parameters, side)
        if whole:
            stat.test(f"{tag} whole {side} {kind}", lambda: whole_cell_error(
                grid, core_advanced(index), reference, size))
        elif kind == "sphere":
            stat.test(f"{tag} outside sphere (faceted)", lambda: agreement(
                measure(core_advanced(index), "Volume"), measure(reference, "Volume"),
                (blocks - enclosed) * size**3, size**3), 1.5 / n**2)
        else:
            check_geometry(stat, f"{tag} outside {kind}", lambda: core_advanced(index),
                           lambda: reference, "Volume", blocks - enclosed, size)
    reference_derivatives = derivatives(grid)
    for i, quantity in enumerate(deriv, 12):
        stat.test(f"{tag} {quantity}", lambda: derivative_error(
            core_advanced(i), reference_derivatives, quantity, size))
    stat.test(f"{tag} point to cell (constant)", lambda: agreement(
        values(core_advanced(16).GetCellData(), "point_constant"),
        values(filter_vtk("vtkPointDataToCellData", grid).GetCellData(), "point_constant"),
        np.full(grid.GetNumberOfCells(), 2.)))
    stat.test(f"{tag} cell to point", lambda: error(
        values(core_advanced(17).GetPointData(), "gate"),
        values(filter_vtk("vtkCellDataToPointData", grid).GetPointData(), "gate")))
    perpendicular = cutter(grid, (1, 0, 0), (.6 * size, 0, 0))
    for name, index, vtk_data, dimension, z in (
        ("volume", 18, grid, 3, .5), ("area", 19, slice_ref, 2, .37),
        ("length", 20, section_ref, 1, .37),
    ):
        def integrals():
            scale = size ** dimension
            vtk_integral = integral(vtk_data)
            found = measures_for(index)
            y = (.37 - (.12 * z if shape == "skewed" else 0.)) if name == "length" else .5
            expected_p = sum(1 + transform(np.array([2*b + .5, y, z]), shape, 1) @ [1, 2, 3]
                             for b in range(blocks))
            return max(agreement(found[name][0],
                                 values(vtk_integral.GetCellData(), name.title())[0], blocks*scale, scale),
                       agreement(found["integral of point ones"][0],
                                 values(vtk_integral.GetPointData(), "ones")[0], blocks*scale, scale),
                       agreement(found["integral of point p"][0],
                                 values(vtk_integral.GetPointData(), "p")[0], expected_p*scale, scale))
        stat.test(f"{tag} {name} integral", integrals)
    stat.test(f"{tag} surface flow", lambda: agreement(
        measures_for(23)["flow of point velocity"][0],
        values(integral(perpendicular).GetPointData(), "velocity")[0, 0], size**3, size**3))
    def warp_error():
        warped = filter_vtk("vtkWarpVector", grid, lambda op: (
            input_array(op, "displacement"), op.SetScaleFactor(.5),
            op.SetOutputPointsPrecision(vtk.vtkAlgorithm.DOUBLE_PRECISION)))
        xyz = vtk_to_numpy(grid.GetPoints().GetData())
        expected = xyz * [1.125, .875, 1.0625]
        return agreement(vtk_to_numpy(core_advanced(21).GetPoints().GetData()),
                         vtk_to_numpy(warped.GetPoints().GetData()), expected, size)
    stat.test(f"{tag} warp", warp_error)


def quadratic_flow(stat, binary, root, sizes):
    shapes = (vtk.vtkQuadraticTetra, vtk.vtkQuadraticHexahedron, vtk.vtkQuadraticWedge,
              vtk.vtkQuadraticPyramid, vtk.vtkTriQuadraticHexahedron)
    vtk_inverse_errors = {}
    for factory, size, bend in itertools.product(shapes, sizes, (0., .4)):
        cell = factory()
        tag = f"{cell.GetCellType()}/{size:g}/bend={bend:g}"
        local = np.asarray(cell.GetParametricCoords()).reshape(-1, 3)
        physical = local.copy()
        if cell.GetCellType() == vtk.VTK_QUADRATIC_PYRAMID:
            physical[:, :2] = ((1 - local[:, 2:]) * local[:, :2] + .5 * local[:, 2:])
        physical[:, 2] += bend * local[:, 2] ** 2
        points = vtk.vtkPoints()
        points.SetData(numpy_to_vtk(physical * size, deep=True))
        grid = vtk.vtkUnstructuredGrid()
        grid.SetPoints(points)
        grid.InsertNextCell(cell.GetCellType(), len(local), tuple(range(len(local))))
        array(grid.GetPointData(), "p", local[:, 2] ** 2)
        array(grid.GetPointData(), "velocity", np.broadcast_to([size, 0., 0.], physical.shape))
        z = .25
        point = np.array([.22, .25, z + bend * z ** 2]) * size
        source = root / f"quadratic-{cell.GetCellType()}-{size:g}-{bend:g}.vtu"
        write_grid(grid, source)
        project = source.with_suffix(".json")
        filters = source.with_suffix(".filters")
        filters.write_text(json.dumps({
            "removed": [2, 3, 4, 5],
            "nodes": [node(7, "streamlines", field="velocity", association="point",
                           seeds={"point": point.tolist()},
                           options={"direction": "forward", "max_time": .2, "max_step": .03})],
        }))
        command(binary, "save-project", source, "--out", project, "--filters", filters,
                "--history-field", "p", "--probe", ",".join(map(str, point)))

        reference = vtk_probe(grid, point)
        if values(reference, "vtkValidPointMask")[0] != 1:
            raise ValueError(f"VTK probe missed the curved cell {tag}")
        inverse_error = error(values(reference, "p"), [z ** 2])
        kind = cell.GetCellType()
        vtk_inverse_errors[kind] = max(vtk_inverse_errors.get(kind, 0), inverse_error)

        def probe_error():
            summary = json.loads(command(binary, "execute", project))
            found = {f["name"]: f["values"] for f in summary["outputs"]["probe"]["fields"]}
            at = [.22, .25, z]
            if kind == vtk.VTK_QUADRATIC_PYRAMID:
                at[:2] = [(coordinate - .5 * z) / (1 - z) for coordinate in at[:2]]
            weights = [0.] * len(local)
            cell.InterpolateFunctions(at, weights)
            vtk_at_exact_location = np.dot(weights, local[:, 2] ** 2)
            return max(error(found["p"], [z ** 2]),
                       error([vtk_at_exact_location], [z ** 2]),
                       error(physical.T @ weights * size, point, size))

        stat.test(f"{tag} quadratic probe at known location", probe_error)
        stat.test(f"{tag} quadratic streamline", lambda: max(
            point_line_error(node_grid(binary, project, 7), point, size),
            point_line_error(vtk_stream(grid, point, size), point, size)), STREAM_TOL)
    print("VTK ProbeFilter inverse location error in p (diagnostic, by VTK type): "
          + ", ".join(f"{kind} {e:.6g}" for kind, e in vtk_inverse_errors.items()))


def convergence(stat, binary, directory, divisions):
    center, radius = [.55, .56, .5], .30
    exact = 4/3 * math.pi * radius**3
    errors = []
    for n in divisions:
        grid = mesh("hex", 1, n)
        source = directory / f"sphere-{n}.vtu"
        write_grid(grid, source)
        project = new_project(binary, source, source.with_suffix(".json"), [
            node(7, "clip", shape={"type": "sphere", "center": center, "radius": radius}, side="inside"),
        ], [.21, .34, .37])
        a = measure(node_grid(binary, project, 7), "Volume")
        b = measure(vtk_clip(grid, "sphere", (center, radius)), "Volume")
        step = [abs(a - exact), abs(b - exact)]
        print(f"sphere convergence h=1/{n:<3} Isogaze={step[0]:.6g} VTK={step[1]:.6g}"
              f" difference={abs(a-b):.6g} volumes={a:.9g},{b:.9g}")
        errors.append(step)
    previous, last = np.asarray(errors[:-1]), np.asarray(errors[1:])
    stat.check("sphere refinement per solver (ratio)", np.max(last / previous), .75)
    stat.check("sphere final relative volume error", max(errors[-1]) / exact, .08)



def pyramid_average(stat, binary, directory):
    gaps = []
    for n in (2, 4, 8):
        grid = mesh("pyramid", 1, n)
        source = directory / f"pyramid-averages-{n}.vtu"
        write_grid(grid, source)
        project = new_project(binary, source, source.with_suffix(".json"),
                              [node(7, "convert", to="cell")], [.21, .34, .37])
        a = values(node_grid(binary, project, 7).GetCellData(), "height")
        b = values(filter_vtk("vtkPointDataToCellData", grid).GetCellData(), "height")
        xyz = vtk_to_numpy(grid.GetPoints().GetData())
        ids, _ = geometry(grid)
        layers = xyz[np.asarray(ids), 2]
        mean = layers[:, :4].mean(axis=1)
        exact_volume_average = (3 * mean + layers[:, 4]) / 4
        error_vtk = error(b, layers.mean(axis=1))
        stat.check(f"pyramid affine averages h=1/{n}", max(error(a, exact_volume_average), error_vtk))
        gaps.append(error(a, b))
        print(f"pyramid averages h=1/{n} volume mean vs vertex mean gap={gaps[-1]:.6g}")
    stat.check("pyramid average gap halves on refinement",
               error(np.array(gaps[1:]) / gaps[:-1], np.full(2, .5)))

def refuse(binary, args, expected, output=None):
    result = cli(binary, *args)
    message = result.stderr.decode(errors="replace").strip()
    clean = (0 < result.returncode < 128 and expected.lower() in message.lower()
             and "panicked at" not in message.lower() and not result.stdout)
    if output and (output.exists() or list(output.parent.glob(f".{output.name}*"))):
        raise ValueError(f"created output or staging file after failure: {output}")
    if not clean:
        raise ValueError(f"expected nonzero and {expected!r}, got {result.returncode}: "
                         f"{message or result.stdout[:160]!r}")
    print(f"  error {result.returncode}: {message.splitlines()[0]}")
    return 0.


def unusual(stat, binary, directory, old_binary):
    grid = mesh("hex", 1., 2)
    source = directory / "débit avec espaces.vtu"
    write_grid(grid, source)
    project = new_project(binary, source, directory / "projet débit.json", [], [.21, .34, .37])
    stat.test("CLI spaces and accents", lambda: error(
        json.loads(command(binary, "execute", project))["outputs"]["surface"]["area"], 6.))
    empty = directory / "empty.vtu"
    empty.touch()
    damaged = directory / "damaged.vtu"
    damaged.write_text('<VTKFile type="UnstructuredGrid"><UnstructuredGrid><Piece')
    stat.test("CLI empty file", lambda: refuse(binary, ["validate", empty], "VTK"))
    stat.test("CLI damaged file", lambda: refuse(binary, ["validate", damaged], "XML"))
    bad_field = new_project(binary, source, directory / "bad name.json", [], [.21, .34, .37],
                            contour_field="not_a_field")
    absent = directory / "absent.csv"
    stat.test("CLI absent field", lambda: refuse(binary, ["execute", bad_field, "--node-vtu", 4],
              "not_a_field"))
    for token in ("NaN", "inf"):
        stat.test(f"CLI nonfinite argument {token}", lambda: refuse(
            binary, ["save-project", source, "--out", directory / "nonfinite.json",
                     "--slice-offset", token], "finite", directory / "nonfinite.json"))
    for token, nonfinite in (("NaN", math.nan), ("infinity", math.inf)):
        invalid = mesh("hex", 1., 2)
        invalid.GetPoints().SetPoint(0, nonfinite, 0., 0.)
        invalid_path = directory / f"coordinates-{token}.vtu"
        write_grid(invalid, invalid_path)
        stat.test(f"CLI nonfinite vertex {token}", lambda: refuse(
            binary, ["validate", invalid_path], "finite"))
    noisy = mesh("hex", 1., 2)
    signal = np.arange(noisy.GetNumberOfCells(), dtype=float)
    signal[:2] = [math.nan, math.inf]
    array(noisy.GetCellData(), "nonfinite_gate", signal)
    noisy_path = directory / "nonfinite field.vtu"
    write_grid(noisy, noisy_path)
    noisy_project = new_project(binary, noisy_path, directory / "nonfinite field.json", [], [.21, .34, .37],
                                threshold_field="nonfinite_gate", threshold_min=0, threshold_max=20)
    stat.test("CLI threshold reports skipped nonfinite", lambda: error(
        json.loads(command(binary, "execute", noisy_project))["outputs"]["threshold"]["skipped_non_finite"], 2))
    bad_graph = directory / "removed.json"
    bad_graph.write_text(json.dumps({"nodes": [node(7, "surface", 99)]}))
    stat.test("CLI removed dependency", lambda: refuse(
        binary, ["save-project", source, "--out", directory / "removed output.json", "--filters",
                 bad_graph], "99", directory / "removed output.json"))
    empty_result = new_project(binary, source, directory / "empty contour.json", [], [.21, .34, .37],
                               contour_value=20)
    stat.test("CLI empty contour is represented", lambda: error(
        node_grid(binary, empty_result, 4).GetNumberOfCells(), 0))
    downstream = new_project(binary, source, directory / "empty upstream.json",
                             [node(7, "probe", 4, point=[.21, .34, .37])], [.21, .34, .37], contour_value=20)
    stat.test("CLI probe refuses empty input", lambda: refuse(
        binary, ["execute", downstream, "--node-vtu", 7], "mesh has none"))
    existing = directory / "already there.csv"
    existing.write_bytes(b"preserve these bytes")
    def existing_output():
        refuse(binary, ["export", project, "--history-csv", existing], "exist")
        if existing.read_bytes() != b"preserve these bytes" or list(directory.glob(f".{existing.name}*")):
            raise ValueError("the existing file or its directory changed")
        return 0.
    stat.test("CLI existing output", existing_output)
    read_only = directory / "read only"
    read_only.mkdir(mode=0o555)
    try:
        destination = read_only / "history.csv"
        stat.test("CLI read-only folder", lambda: refuse(
            binary, ["export", project, "--history-csv", destination], "permission", destination))
    finally:
        read_only.chmod(0o755)
    if old_binary is None:
        print("CLI origin/main compatibility SKIP (pass --main-isogaze)")
    else:
        def compatibility():
            old_project = directory / "origin main project.json"
            command(old_binary, "save-project", source, "--out", old_project,
                    "--slice-field", "p", "--contour-field", "height", "--contour-value", .37,
                    "--threshold-field", "gate", "--history-field", "p", "--probe", ".21,.34,.37")
            old = json.loads(command(old_binary, "execute", old_project))["outputs"]
            current = json.loads(command(binary, "execute", old_project))["outputs"]
            keys = ("surface", "slice", "contour", "threshold", "probe")
            return 0. if all(old[key] == current[key] for key in keys) else math.inf
        stat.test("CLI origin/main project", compatibility)
    source.unlink()
    stat.test("CLI deleted source", lambda: refuse(binary, ["export", project, "--history-csv", absent],
              "débit", absent))


def main():
    parser = argparse.ArgumentParser(description="Compare Isogaze filters and readers with VTK and analytic values.")
    parser.add_argument("--isogaze", type=Path, default=Path("target/release/isogaze"))
    parser.add_argument("--main-isogaze", type=Path)
    parser.add_argument("--quick", action="store_true", help="Run the unit-size hex and skewed meshes only")
    parser.add_argument("--existing-only", action="store_true", help="Skip extended operators and convergence")
    parser.add_argument("--curved-only", action="store_true", help="Run the cells with curved edges only")
    parser.add_argument("--quadratic-only", action="store_true", help="Run only the curved format comparisons")
    args = parser.parse_args()
    binary = args.isogaze.resolve()
    old = args.main_isogaze.resolve() if args.main_isogaze else None
    start = time.monotonic()
    stat = Checks()
    print(f"VTK {vtk.vtkVersion.GetVTKVersion()} | Isogaze {binary}", flush=True)
    if hasattr(vtk, "vtkSMPTools"):
        vtk.vtkSMPTools.Initialize(2)
    with tempfile.TemporaryDirectory(prefix="compare-isogaze-vtk-") as temp:
        root = Path(temp)
        quadratic_readers(stat, binary, root)
        if args.quadratic_only:
            print(f"{stat.count} comparisons, {stat.failures} failures in {time.monotonic() - start:.1f} s")
            return 1 if stat.failures else 0
        fixtures = itertools.product(("hex", "skewed") if args.quick else SHAPES,
                                     (1.,) if args.quick else SIZES)
        for shape, size in () if args.curved_only else fixtures:
            directory = root / f"{shape}-{size:g}"
            directory.mkdir()
            try:
                check_mesh(stat, binary, directory, shape, size, 4, args.existing_only)
            except (ValueError, OSError, KeyError, subprocess.TimeoutExpired) as issue:
                stat.failures += 1
                print(f"{shape}/{size:g} suite FAIL {issue}")
        if not (args.existing_only or args.curved_only):
            try:
                convergence(stat, binary, root, (6, 12, 24))
                pyramid_average(stat, binary, root)
            except (ValueError, OSError, KeyError, subprocess.TimeoutExpired) as issue:
                stat.failures += 1
                print(f"convergence suite FAIL {issue}")
        if not args.existing_only:
            try:
                compare_curved_cells.check_all(sys.modules[__name__], stat, binary, root,
                                               (1.,) if args.quick else SIZES)
                quadratic_flow(stat, binary, root, (1.,) if args.quick else SIZES)
            except (ValueError, OSError, KeyError, subprocess.TimeoutExpired) as issue:
                stat.failures += 1
                print(f"curved cell suite FAIL {issue}")
        if args.curved_only:
            print(f"{stat.count} comparisons, {stat.failures} failures in {time.monotonic() - start:.1f} s")
            return 1 if stat.failures else 0
        other_readers(stat, binary, root)
        try:
            unusual(stat, binary, root, old)
        except (ValueError, OSError, KeyError, subprocess.TimeoutExpired) as issue:
            stat.failures += 1
            print(f"CLI suite FAIL {issue}")
    print(f"{stat.count} comparisons, {stat.failures} failures in {time.monotonic() - start:.1f} s")
    return 1 if stat.failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
