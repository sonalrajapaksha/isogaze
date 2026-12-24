#!/usr/bin/env python3
from pathlib import Path
import sys

root = Path(sys.argv[1])
elmer = root / "elmer"
calculix = root / "calculix"
mesh = elmer / "mesh"
mesh.mkdir(parents=True)
calculix.mkdir()

nodes = [
    (0.5 * x, y, z)
    for x in range(3)
    for y, z in [(0, 0), (1, 0), (1, 1), (0, 1)]
]
cells = [(1, 5, 6, 2, 4, 8, 7, 3), (5, 9, 10, 6, 8, 12, 11, 7)]
mesh.joinpath("mesh.header").write_text("12 2 2\n2\n404 2\n808 2\n")
mesh.joinpath("mesh.nodes").write_text(
    "".join(f"{index} -1 {x} {y} {z}\n" for index, (x, y, z) in enumerate(nodes, 1))
)
mesh.joinpath("mesh.elements").write_text(
    "".join(f"{index} 1 808 {' '.join(map(str, cell))}\n" for index, cell in enumerate(cells, 1))
)
mesh.joinpath("mesh.boundary").write_text("1 1 1 0 404 1 4 3 2\n2 2 2 0 404 9 10 11 12\n")
elmer.joinpath("ELMERSOLVER_STARTINFO").write_text("case.sif\n1\n")
elmer.joinpath("case.sif").write_text('''Header
  Check Keywords Warn
  Mesh DB "." "mesh"
End

Simulation
  Coordinate System = Cartesian 3D
  Simulation Type = Steady
  Steady State Max Iterations = 1
  Output Intervals = 1
End

Body 1
  Equation = 1
  Material = 1
End

Material 1
  Heat Conductivity = Real 1
End

Equation 1
  Active Solvers(2) = 1 2
End

Solver 1
  Equation = Heat Equation
  Procedure = "HeatSolve" "HeatSolver"
  Variable = Temperature
  Linear System Solver = Iterative
  Linear System Iterative Method = BiCGStab
  Linear System Max Iterations = 100
  Linear System Convergence Tolerance = 1.0e-12
  Linear System Preconditioning = ILU0
End

Solver 2
  Exec Solver = After Simulation
  Equation = Result Output
  Procedure = "ResultOutputSolve" "ResultOutputSolver"
  Output File Name = "slab"
  Vtu Format = Logical True
  Binary Output = Logical False
  Save Geometry Ids = Logical False
End

Boundary Condition 1
  Target Boundaries(1) = 1
  Temperature = Real 300
End

Boundary Condition 2
  Target Boundaries(1) = 2
  Temperature = Real 400
End
''')
calculix.joinpath("slab.inp").write_text(
    "*NODE,NSET=NALL\n"
    + "".join(f"{index},{x},{y},{z}\n" for index, (x, y, z) in enumerate(nodes, 1))
    + "*ELEMENT,TYPE=C3D8,ELSET=VOLUME\n"
    + "".join(f"{index},{','.join(map(str, cell))}\n" for index, cell in enumerate(cells, 1))
    + '''*MATERIAL,NAME=SOLID
*CONDUCTIVITY
1.0
*SOLID SECTION,ELSET=VOLUME,MATERIAL=SOLID
*NSET,NSET=COLD
1,2,3,4
*NSET,NSET=HOT
9,10,11,12
*NSET,NSET=MIDDLE
5,6,7,8
*STEP
*HEAT TRANSFER,STEADY STATE
1.0,1.0
*BOUNDARY
COLD,11,11,300
HOT,11,11,400
*NODE PRINT,NSET=MIDDLE
NT
*END STEP
'''
)
