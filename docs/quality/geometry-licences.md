# STEP source review

The review used the README and licence files at the exact revisions in the manifest. Each visible row gives the original path, revision, licence, raw URL and SHA-256. Attribution for downloaded files stays with upstream authors. The bundled sample contains only public-domain NIST repository files.

| Source | Decision and evidence |
|---|---|
| FreeCAD/FreeCAD-library | Keep. The [library README](https://github.com/FreeCAD/FreeCAD-library#license) expressly covers every part under CC BY 3.0 and requires attribution to each author. Fetch only. |
| prusa3d/Original-Prusa-SL1 | Keep. The [README](https://github.com/prusa3d/Original-Prusa-SL1) identifies the STEP and STL designs as the project deliverable. The project LICENSE is GPL v2. |
| prusa3d/Original-Prusa-MINI | Keep. The [design repository](https://github.com/prusa3d/Original-Prusa-MINI) supplies printed and mechanical parts under GPL v3. |
| prusa3d/Original-Prusa-i3 | Keep. The [mechanical part repository](https://github.com/prusa3d/Original-Prusa-i3) carries GPL v2. |
| VoronDesign/Voron-0 | Keep. The [printer design](https://github.com/VoronDesign/Voron-0) distributes its CAD under GPL v3. |
| VoronDesign/Voron-Tap | Keep. The [probe hardware project](https://github.com/VoronDesign/Voron-Tap) distributes the mechanical and PCB designs under GPL v3. |
| usnistgov/engineering-design-models | Keep. The [repository objective](https://github.com/usnistgov/engineering-design-models#objective) explicitly states the CAD collection is public domain and describes automated meshing as an intended use. |
| FreeCAD/FreeCAD | Remove 3. The software licence gives no clear provenance for imported test data. |
| kovacsv/occt-import-js | Remove 23. No specific grant located for third-party translator fixtures. |
| stepcode/stepcode | Remove 12. COPYING describes the software collective work and generated code. No clear model grant located for the contributed examples. |
| mikedh/trimesh | Remove 5. Could not establish origin and rights for individual imported test models from the software licence. |
| usnistgov/AR-PMI | Remove 4. The demo credits an external dataset without a clear grant for the assembly files. |
| gumyr/build123d | Remove 2. The Apache project licence does not resolve the origin of documentation assets. |
| Open-Cascade-SAS/OCCT | Remove 2. The library licence and exception do not establish the provenance of demonstration geometry. |

The review removed 51 of the original 270 by source alone. The original assignment remained fixed. A separate intake of 42 upstream files restored the minimum counts. Its independent seed 20261226 was set before inspection by a CAD kernel. Candidates were drawn from pinned source trees, screened for duplicate SHA-256 and STEP entity counts, and assigned before running the worker. New assemblies require at least two solid definitions and assembly occurrences. A new single part requires one solid definition and zero occurrences. The original split classified by assembly relationships, so repeated placements can share a single solid definition. Counts describe STEP structure and do not certify successful import.
