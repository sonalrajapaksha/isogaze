import json
from code_aster.Commands import (
    AFFE_CHAR_MECA,
    AFFE_MATERIAU,
    AFFE_MODELE,
    ASSEMBLAGE,
    ASSE_MATRICE,
    CALC_MATR_ELEM,
    CALC_MODES,
    CO,
    CALC_CHAMP,
    DEBUT,
    DEFI_MATERIAU,
    FIN,
    LIRE_MAILLAGE,
    MECA_STATIQUE,
)
from code_aster.Cata.Syntax import _F

with open("/input/model.json", encoding="ascii") as source:
    data = json.load(source)

DEBUT()
mesh = LIRE_MAILLAGE(FORMAT="ASTER", UNITE=20)
model = AFFE_MODELE(MAILLAGE=mesh, AFFE=_F(TOUT="OUI", PHENOMENE="MECANIQUE", MODELISATION="3D"))
assignments = []
for index, (young, poisson, density) in enumerate(data["materials"]):
    properties = {"E": young, "NU": poisson}
    if density is not None:
        properties["RHO"] = density
    material = DEFI_MATERIAU(ELAS=_F(**properties))
    assignments.append(_F(GROUP_MA="B" + str(index), MATER=material))
field = AFFE_MATERIAU(MAILLAGE=mesh, AFFE=assignments)
constraints = []
forces = []
for node, values in data["held"].items():
    axes = {axis: value for axis, value in zip(("DX", "DY", "DZ"), values) if value is not None}
    if axes:
        constraints.append(_F(GROUP_NO="G" + node, **axes))
for node, vector in data["loads"].items():
    forces.append(_F(GROUP_NO="G" + node, FX=vector[0], FY=vector[1], FZ=vector[2]))
options = {}
if constraints:
    options["DDL_IMPO"] = constraints
if forces:
    options["FORCE_NODALE"] = forces
load = AFFE_CHAR_MECA(MODELE=model, **options) if options else None

def extract(result, name, components, order=1):
    values, (nodes, axes) = result.getField(name, order).getValuesWithDescription(components)
    rows = [[None] * len(components) for _ in range(mesh.getNumberOfNodes())]
    for node, axis, value in zip(nodes, axes, values, strict=True):
        rows[node][components.index(axis)] = value
    return rows

vector = ["DX", "DY", "DZ"]
if data["modes"]:
    matrices = [_F(MATRICE=CO("stiffness"), OPTION="RIGI_MECA")]
    if not data["buckling"]:
        matrices.append(_F(MATRICE=CO("mass"), OPTION="MASS_MECA"))
    ASSEMBLAGE(
        MODELE=model, CHAM_MATER=field, CHARGE=load,
        NUME_DDL=CO("numbering"), MATR_ASSE=matrices,
    )

if data["modes"] and not data["buckling"]:
    import numpy as np
    modes = CALC_MODES(
        MATR_RIGI=stiffness, MATR_MASS=mass, OPTION="PLUS_PETITE",
        CALC_FREQ=_F(NMAX_FREQ=data["modes"]), VERI_MODE=_F(STURM="NON"),
    )
    values, rows, columns, size = mass.getValuesWithDescription()
    free = np.zeros((size, 3))
    for dof in range(size):
        node, axis = numbering.getNodeAndComponentFromDOF(dof)
        if axis in vector and data["held"].get(str(node), [None] * 3)[vector.index(axis)] is None:
            free[dof, vector.index(axis)] = 1
    total = (values[:, None] * free[rows] * free[columns]).sum(axis=0)
    parameters = modes.getParameters()
    effective = [parameters["MASS_EFFE_" + axis] for axis in vector]
    shapes = [extract(modes, "DEPL", vector, order) for order in modes.getIndexes()]
    fields = [parameters["FREQ"], list(zip(*effective, strict=True)), total.tolist(), shapes]
else:
    result = MECA_STATIQUE(MODELE=model, CHAM_MATER=field, EXCIT=_F(CHARGE=load))
    result = CALC_CHAMP(reuse=result, RESULTAT=result, FORCE=("REAC_NODA",), CONTRAINTE=("SIGM_NOEU",))
    stress = ["SIXX", "SIYY", "SIZZ", "SIXY", "SIYZ", "SIXZ"]
    displacement = extract(result, "DEPL", vector)
    stresses = extract(result, "SIGM_NOEU", stress)
    if data["buckling"]:
        sigma = result.getField("SIEF_ELGA", 1)
        element = CALC_MATR_ELEM(OPTION="RIGI_GEOM", MODELE=model, SIEF_ELGA=sigma)
        geometric = ASSE_MATRICE(MATR_ELEM=element, NUME_DDL=numbering)
        modes = CALC_MODES(
            TYPE_RESU="MODE_FLAMB", MATR_RIGI=stiffness, MATR_RIGI_GEOM=geometric,
            OPTION="PLUS_PETITE", CALC_CHAR_CRIT=_F(NMAX_CHAR_CRIT=data["modes"]),
            VERI_MODE=_F(STURM="NON"),
        )
        shapes = [extract(modes, "DEPL", vector, order) for order in modes.getIndexes()]
        fields = [modes.getParameters()["CHAR_CRIT"], shapes, displacement, stresses]
    else:
        fields = [displacement, stresses, extract(result, "REAC_NODA", vector)]
with open("fields.json", "x", encoding="ascii") as output:
    json.dump(fields, output, allow_nan=False)
FIN()
