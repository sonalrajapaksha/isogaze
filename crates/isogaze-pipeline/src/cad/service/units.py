import math
import re
from statistics import median

from outcome import refuse

MILLIMETRES = {
    "micrometre": 1e-3,
    "millimetre": 1.0,
    "centimetre": 10.0,
    "metre": 1000.0,
    "inch": 25.4,
    "foot": 304.8,
}
CONTEXT = re.compile(
    r"=\s*GEOMETRIC_REPRESENTATION_CONTEXT\s*\(\s*('(?:[^']|'')*')\s*,\s*('(?:[^']|'')*')\s*,\s*(\d+)\s*\)\s*;"
)
ROUND = re.compile(
    r"(?:CIRCLE|CYLINDRICAL_SURFACE)\s*\(\s*'(?:[^']|'')*'\s*,\s*#\d+\s*,\s*([-+.\dEe]+)\s*\)"
)
LIKELY = ("millimetre", "inch", "metre")
USUAL_DIAMETER_MM = 8.0


def likely(text):
    diameters = [2 * float(radius) for radius in ROUND.findall(text)]
    if not diameters or min(diameters) <= 0:
        return None
    middle = {unit: median(diameters) * MILLIMETRES[unit] for unit in LIKELY}
    order = sorted(LIKELY, key=lambda unit: abs(math.log(middle[unit] / USUAL_DIAMETER_MM)))
    sizes = [f"{middle[unit]:.3g} mm in {unit}" for unit in order]
    return (
        f"The likely unit is {order[0]}, because the middle one of its round diameters is then "
        f"{sizes[0]}. It would be {sizes[1]} and {sizes[2]}. Check one known dimension first"
    )


def state(path, unit):
    text = path.read_bytes().decode("latin-1")
    if re.search(r"\bLENGTH_UNIT\s*\(", text):
        refuse("the file names its own length unit, so no other unit can be stated for it")
    contexts = len(CONTEXT.findall(text))
    if not contexts or "GLOBAL_UNIT_ASSIGNED_CONTEXT" in text:
        refuse("a unit cannot be added to this file. Save it again in a CAD program with a unit")
    first = 1 + max(int(number) for number in re.findall(r"#(\d+)\s*=", text))
    millimetre, size, measure, length, angle, solid_angle = (f"#{first + n}" for n in range(6))
    units = "\n".join(
        (
            f"{millimetre}=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));",
            f"{size}=DIMENSIONAL_EXPONENTS(1.,0.,0.,0.,0.,0.,0.);",
            f"{measure}=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE({MILLIMETRES[unit]!r}),{millimetre});",
            f"{length}=(CONVERSION_BASED_UNIT('{unit.upper()}',{measure})LENGTH_UNIT()NAMED_UNIT({size}));",
            f"{angle}=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));",
            f"{solid_angle}=(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT());",
        )
    )
    used = millimetre if unit == "millimetre" else length

    def with_units(context):
        name, kind, dimensions = context.groups()
        return (
            f"=(GEOMETRIC_REPRESENTATION_CONTEXT({dimensions})"
            f"GLOBAL_UNIT_ASSIGNED_CONTEXT(({used},{angle},{solid_angle}))"
            f"REPRESENTATION_CONTEXT({name},{kind}));"
        )

    text = CONTEXT.sub(with_units, text)
    head, end, tail = text.rpartition("ENDSEC;")
    path.write_bytes(f"{head}{units}\n{end}{tail}".encode("latin-1"))
