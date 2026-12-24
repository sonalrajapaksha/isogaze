import itertools
import json

import numpy as np
import vtk
from vtk.util.numpy_support import vtk_to_numpy


KINDS = {
    "tetra10": (vtk.VTK_QUADRATIC_TETRA, vtk.vtkQuadraticTetra, "tetra"),
    "hex20": (vtk.VTK_QUADRATIC_HEXAHEDRON, vtk.vtkQuadraticHexahedron, "hex"),
    "wedge15": (vtk.VTK_QUADRATIC_WEDGE, vtk.vtkQuadraticWedge, "wedge"),
    "pyramid13": (vtk.VTK_QUADRATIC_PYRAMID, vtk.vtkQuadraticPyramid, "pyramid"),
    "hex27": (vtk.VTK_TRIQUADRATIC_HEXAHEDRON, vtk.vtkTriQuadraticHexahedron, "hex"),
}
BEND = (.2, .15)
STEPS_PER_SIDE = 2
EXACT = 1e-6
CUT = 5e-3
VTK_CUT = 1e-2
VTK_PROBE = 5e-3
SMALLEST_FOR_VTK_GRADIENT = 1e-3


def bent(xyz):
    x, y, z = np.moveaxis(np.asarray(xyz, dtype=float), -1, 0)
    return np.stack([x + BEND[0] * y * y, y + BEND[1] * z * z, z], axis=-1)


def second_degree(xyz):
    x, y, z = np.moveaxis(np.asarray(xyz, dtype=float), -1, 0)
    return 1 + x - 2*y + z + x*x - 3*x*y + y*z + 2*z*z


def slopes(xyz):
    x, y, z = np.moveaxis(np.asarray(xyz, dtype=float), -1, 0)
    return np.stack([1 + 2*x - 3*y, -2 - 3*x + z, 1 + y + 4*z], axis=-1)


def curved_mesh(lib, name, size, place):
    cell_type, cell_class, straight = KINDS[name]
    parametric = np.array(cell_class().GetParametricCoords()).reshape(-1, 3)
    linear = {"tetra": vtk.vtkTetra, "hex": vtk.vtkHexahedron, "wedge": vtk.vtkWedge,
              "pyramid": vtk.vtkPyramid}[straight]()
    corner_count = linear.GetNumberOfPoints()
    weights = np.zeros((len(parametric), corner_count))
    row = [0.] * corner_count
    for node, at in enumerate(parametric):
        linear.InterpolateFunctions(at, row)
        weights[node] = row
    ids, reference = {}, []
    grid = vtk.vtkUnstructuredGrid()
    for origin in itertools.product(range(STEPS_PER_SIDE), repeat=3):
        corners = (lib.CORNERS + origin) / STEPS_PER_SIDE
        corners = np.vstack([corners, corners.mean(axis=0)])
        for piece in lib.PIECES[straight][1]:
            connection = []
            for point in weights @ corners[list(piece)]:
                key = tuple(np.round(point * 4 * STEPS_PER_SIDE).astype(int))
                if key not in ids:
                    ids[key] = len(reference)
                    reference.append(point)
                connection.append(ids[key])
            grid.InsertNextCell(cell_type, len(connection), connection)
    xyz = place(np.array(reference))
    points = vtk.vtkPoints()
    points.SetDataTypeToDouble()
    points.SetData(lib.numpy_to_vtk(size * xyz, deep=True))
    grid.SetPoints(points)
    data = grid.GetPointData()
    lib.array(data, "height", xyz[:, 2])
    lib.array(data, "p", second_degree(xyz))
    lib.array(data, "plane", 3 + xyz @ [2, -1, .5])
    lib.array(data, "affine", second_degree(xyz))
    lib.array(grid.GetCellData(), "gate", np.ones(grid.GetNumberOfCells(), dtype=np.int32))
    lib.array(grid.GetCellData(), "cell_id", np.arange(grid.GetNumberOfCells(), dtype=np.uint64) + 2**54)
    return grid, xyz


def gradient_of(lib, grid, field):
    output = lib.filter_vtk("vtkGradientFilter", grid, lambda op: op.SetInputScalars(0, field))
    return lib.values(output.GetPointData(), "Gradients")


def check(lib, stat, binary, directory, name, size):
    for style, place in (("straight", lambda xyz: xyz), ("bent", bent)):
        tag = f"{name}/{style}/{size:g}"
        folder = directory / f"{name}-{style}-{size:g}"
        folder.mkdir()
        grid, xyz = curved_mesh(lib, name, size, place)
        source = folder / "curved.vtu"
        lib.write_grid(grid, source)
        local = np.array([.21, .34, .37])
        probe = size * place(local)
        field = "p" if style == "straight" and name != "pyramid13" else "plane"
        project = lib.new_project(binary, source, folder / "curved.json", [
            lib.node(7, "integrate"),
            lib.node(8, "derivative", field=field, association="point", quantity="gradient"),
            lib.node(9, "clip", shape={"type": "plane", "normal": [1, 0, 0], "offset": .5 * size},
                     side="inside"),
            lib.node(10, "integrate", 2),
        ], probe)
        outputs = json.loads(lib.command(binary, "execute", project))["outputs"]
        measures = {entry["id"]: entry["measures"] for entry in outputs["filters"]}

        stat.test(f"{tag} readers", lambda: lib.reader_error(
            binary, grid, folder, size, ("ascii", "appended", "legacy")))

        found = {entry["name"]: entry["values"][0] for entry in outputs["probe"]["fields"]}
        exact_probe = {"plane": 3 + (probe / size) @ [2, -1, .5]}
        if field == "p":
            exact_probe["p"] = second_degree(probe / size)
        stat.test(f"{tag} probe (exact value)", lambda: max(
            lib.error(found[key], value) for key, value in exact_probe.items()), EXACT)

        def vtk_probe_error():
            reference = lib.vtk_probe(grid, probe)
            if lib.values(reference, "vtkValidPointMask")[0] != 1:
                raise ValueError("reference probe missed the mesh")
            return max(lib.error(found[key], lib.values(reference, key)[0]) for key in ("plane", "p"))
        stat.test(f"{tag} probe (VTK)", vtk_probe_error, VTK_PROBE)

        def gradient_error(reference, keep=slice(None)):
            found = lib.values(lib.node_grid(binary, project, 8).GetPointData(), f"{field}_gradient")
            return lib.error((found * size)[keep], reference()[keep])
        exact_slopes = slopes(xyz) if field == "p" else np.broadcast_to([2, -1, .5], xyz.shape)
        stat.test(f"{tag} gradient (exact value)", lambda: gradient_error(lambda: exact_slopes), EXACT)
        if size >= SMALLEST_FOR_VTK_GRADIENT:
            tips = np.zeros(len(xyz), dtype=bool)
            if name == "pyramid13":
                tips[[grid.GetCell(cell).GetPointId(4) for cell in range(grid.GetNumberOfCells())]] = True
            stat.test(f"{tag} gradient (VTK)", lambda: gradient_error(
                lambda: gradient_of(lib, grid, field) * size, ~tips), 1e-5)

        stat.test(f"{tag} volume (exact value)", lambda: lib.error(
            measures[7]["volume"][0], size**3, size**3), EXACT)

        area = size**2
        vtk_slice = lib.cutter(grid, (0, 0, 1), probe)
        stat.test(f"{tag} slice area (exact value)", lambda: lib.error(
            outputs["slice"]["area"], area, area), CUT)
        stat.test(f"{tag} slice area (VTK)", lambda: lib.error(
            outputs["slice"]["area"], lib.measure(vtk_slice, "Area"), area), VTK_CUT)

        kept = .5 - (BEND[0] / 3 if style == "bent" else 0)
        stat.test(f"{tag} clip volume (exact value)", lambda: lib.error(
            measures[9]["volume"][0], kept * size**3, size**3), CUT)
        implicit = vtk.vtkPlane()
        implicit.SetNormal(1, 0, 0)
        implicit.SetOrigin(.5 * size, 0, 0)
        clipped = lib.filter_vtk("vtkClipDataSet", grid, lambda op: (
            op.SetClipFunction(implicit), op.SetInsideOut(True),
            op.SetOutputPointsPrecision(vtk.vtkAlgorithm.DOUBLE_PRECISION)))
        stat.test(f"{tag} clip volume (VTK)", lambda: lib.error(
            measures[9]["volume"][0], lib.measure(clipped, "Volume"), size**3), VTK_CUT)

        surface = lib.filter_vtk("vtkDataSetSurfaceFilter", grid, lambda op: op.SetNonlinearSubdivisionLevel(4))
        stat.test(f"{tag} surface area (VTK, 16 parts)", lambda: lib.error(
            measures[10]["area"][0], lib.measure(surface, "Area"), size**2), CUT)


def refuse_turned(lib, stat, binary, directory, name):
    grid, xyz = curved_mesh(lib, name, 1., lambda xyz: xyz)
    cell = grid.GetCell(0)
    corner_count = {"tetra": 4, "hex": 8, "wedge": 6, "pyramid": 5}[KINDS[name][2]]
    first, second, middle = (cell.GetPointId(i) for i in (0, 1, corner_count))
    grid.GetPoints().SetPoint(middle, *(xyz[first] + 1.4 * (xyz[second] - xyz[first])))
    source = directory / f"turned-{name}.vtu"
    lib.write_grid(grid, source)
    project = lib.new_project(binary, source, source.with_suffix(".json"),
                              [lib.node(7, "integrate")], [.21, .34, .37])
    stat.test(f"{name} turned inside out", lambda: lib.refuse(
        binary, ["execute", project, "--node-vtu", 7], "inside out"))


def check_all(lib, stat, binary, directory, sizes):
    for name, size in itertools.product(KINDS, sizes):
        check(lib, stat, binary, directory, name, size)
    for name in KINDS:
        refuse_turned(lib, stat, binary, directory, name)
