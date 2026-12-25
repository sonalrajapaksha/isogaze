import math
import pathlib
import subprocess
import tempfile

IMAGE = "ale10tech/calculix-core@sha256:cb7a2dfb40482a322f6ebc38750a2e03c9487933149c7385de0efdda86eef370"


def solve(shape, n):
    nodes = {}
    elements = []
    loads = {}
    fixed = set()
    symmetry = set()

    def point(i, j, k):
        x, y = i / n, j / n
        if shape == "hole":
            angle = math.pi * y / 2
            c, s = math.cos(angle), math.sin(angle)
            radius = 0.25 + x * (1 / max(c, s) - 0.25)
            x, y = radius * c, radius * s
        return x, y, 0.1 * k

    def node(i, j, k):
        key = i, j, k
        index = nodes.setdefault(key, len(nodes) + 1)
        if shape == "hole":
            if j == n:
                fixed.add((index, 1))
            if j == 0:
                fixed.add((index, 2))
        elif i == 0:
            fixed.add((index, 1))
            fixed.add((index, 2))
        if k == 0:
            symmetry.add(index)
        return index

    width = n if shape == "hole" else 2 * n
    for i in range(width):
        for j in range(width):
            if shape == "ell" and i >= n and j >= n:
                continue
            cell = [node(i + u, j + v, k) for k in range(2)
                    for u, v in [(0, 0), (1, 0), (1, 1), (0, 1)]]
            elements.append(cell)
            if i == width - 1 and j < n // 2:
                length = math.dist(point(i + 1, j, 0), point(i + 1, j + 1, 0))
                for idx in (1, 2, 5, 6):
                    key = cell[idx]
                    loads[key] = loads.get(key, 0) + 0.1 * length / 4

    lines = ["*HEADING", shape, "*NODE"]
    for key, index in nodes.items():
        lines.append(f"{index}," + ",".join(f"{v:.12g}" for v in point(*key)))
    lines.append("*ELEMENT,TYPE=C3D8,ELSET=plate")
    for index, cell in enumerate(elements, 1):
        lines.append(",".join(map(str, [index] + cell)))
    lines.extend(["*MATERIAL,NAME=steel", "*ELASTIC", "210000,0.3",
                  "*SOLID SECTION,ELSET=plate,MATERIAL=steel", "*BOUNDARY"])
    lines.extend(f"{i},{axis},{axis}" for i, axis in sorted(fixed))
    lines.extend(f"{i},3,3" for i in sorted(symmetry))
    lines.append("*NSET,NSET=endface")
    lines.extend(str(i) for i in sorted(loads))
    lines.extend(["*STEP", "*STATIC", "*CLOAD"])
    lines.extend(f"{i},1,{force:.12g}" for i, force in loads.items())
    lines.extend(["*NODE PRINT,NSET=endface", "U", "*END STEP"])
    with tempfile.TemporaryDirectory() as directory:
        root = pathlib.Path(directory)
        (root / "study.inp").write_text("\n".join(lines) + "\n")
        subprocess.run(["docker", "run", "--pull=never", "--platform=linux/amd64", "--rm", "--network=none",
                        "--memory=900m", "--cpus=1", "--pids-limit=128", "--read-only",
                        "--tmpfs", "/tmp:size=64m", "-v", f"{root}:/work", "-w", "/work",
                        "--entrypoint", "ccx", IMAGE, "-i", "study"], check=True, timeout=30,
                       stdout=subprocess.DEVNULL)
        values = (root / "study.dat").read_text().strip().splitlines()[1:]
        displacement = {int(row[0]): float(row[1]) for row in map(str.split, values) if len(row)==4 and row[0].isdigit()}
        return sum(force * displacement[i] for i, force in loads.items())


if __name__ == "__main__":
    for case in ("hole", "ell"):
        results = []
        for divisions in (8, 16, 32, 64):
            results.append(solve(case, divisions))
            print(case, divisions, results[-1], flush=True)
        errors = [abs(b - a) for a, b in zip(results, results[1:])]
        print(case, errors, [math.log2(a / b) for a, b in zip(errors, errors[1:])])
