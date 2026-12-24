#!/usr/bin/env python3
import json
import math
from pathlib import Path
import sys
from xml.etree import ElementTree

root = Path(sys.argv[1])
[elmer_result] = list((root / "elmer" / "mesh").glob("slab*.vtu"))
vtu = ElementTree.parse(elmer_result)
positions = list(map(float, vtu.find(".//Points/DataArray").text.split()))
[field] = [
    data for data in vtu.findall(".//PointData/DataArray")
    if data.get("Name", "").casefold() == "temperature"
]
elmer = [
    value for x, value in zip(positions[::3], map(float, field.text.split()))
    if math.isclose(x, 0.5, abs_tol=1e-8)
]
ccx = []
for line in (root / "calculix/slab.dat").read_text().splitlines():
    columns = line.split()
    if len(columns) == 2 and columns[0] in {"5", "6", "7", "8"}:
        ccx.append(float(columns[1]))
tolerance_k = 0.001
if not all(len(values) == 4 and all(abs(value - 350) <= tolerance_k for value in values)
           for values in (ccx, elmer)):
    sys.exit(f"Expected four midplane nodal temperatures within {tolerance_k} K of 350 K")
print(json.dumps({
    "reference_k": 350,
    "absolute_tolerance_k": tolerance_k,
    "calculix_k": ccx,
    "elmer_k": elmer,
}))
