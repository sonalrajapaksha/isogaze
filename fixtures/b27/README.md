# Benchmark B27 — Abaqus and Ansys structure model import

This directory holds the 40 visible real structure models for Benchmark B27 (from a 60-model collection split deterministically with fixed seed `20261427` with selection timing unverified; the hidden 20 models are stored outside the repository in `phase14-handoff/held-out/b27/`).

## Sources and licenses

| Source | Format | Count (visible / held-out) | License | Archive SHA-256 |
| --- | --- | --- | --- | --- |
| CalculiX 2.23 official test suite (`https://www.dhondt.de/ccx_2.23.test.tar.bz2`) | Abaqus/CalculiX `.inp` | 32 / 16 | GPL-2.0-or-later | `be2259fd9a7b990d6c1dd08357d6e7...` (full hash in `manifest.json`) |
| Ansys `pymapdl-reader` (`https://github.com/ansys/pymapdl-reader/archive/refs/heads/main.tar.gz`) | Ansys `.cdb` | 8 / 4 | MIT | `ee4a376ae5a342cb568b1c80e87e497210f33dd44119fef721d9ddb0a120d612` |

Total size across all 60 models is 8.42 MB (3.05 MB visible, 5.37 MB held-out), well below the 200 MB limit. Every individual file size and SHA-256 is recorded in `manifest.json`.
