import hashlib
import subprocess
from pathlib import Path

ENVELOPE_PROGRAM = Path("/engine/FloatTetwild_bin")
ENVELOPE = 1e-3
ENVELOPE_TO_THICKNESS = 0.1
WELD = 1e-7
STOP_ENERGY = 20
CELLS_PER_DIAGONAL = 10
SIDES = np.array([[1, 2, 3], [0, 3, 2], [0, 1, 3], [0, 2, 1]])


def welded(points, triangles):
    grid = np.round(points / WELD).astype(np.int64)
    _, first, owner = np.unique(grid, axis=0, return_index=True, return_inverse=True)
    triangles = owner.reshape(-1)[triangles]
    a, b, c = triangles.T
    return points[first], triangles[(a != b) & (b != c) & (c != a)]


def write_surface(path, points, triangles):
    with open(path, "w", encoding="ascii") as file:
        file.write(f"OFF\n{len(points)} {len(triangles)} 0\n")
        np.savetxt(file, points, "%.15g")
        np.savetxt(file, np.column_stack([np.full(len(triangles), 3), triangles]), "%d")


def read_cells(path):
    lines = Path(path).read_text(encoding="ascii").split("\n")
    at = lines.index("$Nodes")
    count = int(lines[at + 1])
    points = np.array([line.split()[1:4] for line in lines[at + 2 : at + 2 + count]], float)
    at = lines.index("$Elements")
    count = int(lines[at + 1])
    cells = np.array([line.split()[-4:] for line in lines[at + 2 : at + 2 + count]], int) - 1
    return points.reshape(-1, 3), cells.reshape(-1, 4)


def oriented(points, cells):
    a, b, c, d = points[cells].transpose(1, 0, 2)
    turned = np.einsum("ij,ij->i", np.cross(b - a, c - a), d - a) < 0
    cells = cells.copy()
    cells[turned] = cells[turned][:, [0, 2, 1, 3]]
    return cells


def outer_sides(cells):
    sides = cells[:, SIDES].reshape(-1, 3)
    _, first, count = np.unique(np.sort(sides, axis=1), axis=0, return_index=True, return_counts=True)
    return sides[first[count == 1]]


def mesh_in_envelope(input, work, digest):
    with open(f"{input}/job.json", encoding="utf-8") as file:
        job = json.load(file)
    if hashlib.sha256(ENVELOPE_PROGRAM.read_bytes()).hexdigest() != digest:
        stop(UNSUPPORTED_VERSION, "the envelope mesher was changed after its installation")
    skin = np.load(f"{input}/skin.npz", allow_pickle=False)
    diagonal = float(np.linalg.norm(np.ptp(skin["points_m"], axis=0)))
    thickness = float(skin["volume_m3"] / skin["area_m2"]) / diagonal
    envelope = min(ENVELOPE, ENVELOPE_TO_THICKNESS * thickness)
    size = max(job["maximum_size_m"] / diagonal, 1 / CELLS_PER_DIAGONAL)
    write_surface(f"{work}/surface.off", *welded(skin["points_m"] / diagonal, skin["triangles"]))
    started = time.monotonic()
    command = [
        ENVELOPE_PROGRAM, "-i", f"{work}/surface.off", "-o", f"{work}/cells.msh",
        "--no-binary", "--no-color", "--skip-simplify", "--level", "6",
        "-a", repr(size), "-e", repr(envelope), "--stop-energy", str(STOP_ENERGY),
    ]
    run = subprocess.run([str(part) for part in command], stdout=subprocess.DEVNULL)
    if run.returncode:
        stop(DISTORTED, f"the envelope mesher stopped with status {run.returncode}")
    points, cells = read_cells(f"{work}/cells.msh")
    print(f"isogaze_mesh_stage envelope {round((time.monotonic() - started) * 1000)} {len(cells)}", flush=True)
    if not len(cells):
        stop(DISTORTED, "the envelope mesher found no volume")
    if job["cell_limit"] is not None and len(cells) > job["cell_limit"]:
        stop(INVALID_REQUEST, f"{len(cells)} tetrahedra exceed the allowance of {job['cell_limit']}")
    points *= diagonal
    cells = oriented(points, cells)
    faces = outer_sides(cells)
    limits = job["solid_quality"]
    reach = min(REPAIR_REACH, REPAIR_REACH_TO_THICKNESS * thickness) * diagonal
    started = time.monotonic()
    repair = Repair(
        points, cells, faces, np.zeros(len(faces), dtype=int), within_solid_limits(limits), REPAIR_GOAL, reach
    )
    poor = np.flatnonzero(solid_score(points[cells], limits) < REPAIR_GOAL).tolist()
    points, cells, faces, labels = repair.run(poor, CELL_VISITS).result()
    print(f"isogaze_mesh_stage repair {round((time.monotonic() - started) * 1000)} {len(cells)}", flush=True)
    if solid_score(points[cells], limits).min() < 1:
        stop(DISTORTED, "the repair left cells outside the quality limits")
    points, cells = with_middles(points, np.zeros((0, 10), dtype=int), cells, faces, labels, None)
    one = np.ones(len(cells), dtype=int)
    write_mesh(f"{work}/mesh.msh", points, cells, one, np.zeros((0, 6), dtype=int), np.zeros(0, dtype=int))
    print(f"isogaze_envelope {envelope * diagonal:.6g} {repair.moved:.6g}", flush=True)
