from build123d import *
import math

with BuildPart() as plate:
    Box(parameters["length"], 40, 10)
    Hole(parameters["hole"] / 2)
plate.part.label = "Plate"
pin = Pos(0, 0, 20) * Cylinder(5, 10)
pin.label = "Pin"
part = Compound(label="Set", children=[plate.part, pin])
bore = plate.faces().filter_by(GeomType.CYLINDER)[0]
top = plate.faces().sort_by(Axis.Z)[-1]
regions = {"bore": bore, "from:plate/hole": [bore], "upper sides": [top, bore]}
