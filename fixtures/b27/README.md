# Benchmark B27 — Abaqus and Ansys structure model import

This directory holds the 40 visible real structure models for Benchmark B27 (from a 60-model collection split deterministically with fixed seed `20261427` with selection timing unverified; the hidden 20 models are stored outside the repository in `phase14-handoff/held-out/b27/`).

## Sources and licenses

| Source | Format | Count (visible / held-out) | License | Archive SHA-256 |
| --- | --- | --- | --- | --- |
| CalculiX 2.23 official test suite (`https://www.dhondt.de/ccx_2.23.test.tar.bz2`) | Abaqus/CalculiX `.inp` | 32 / 16 | GPL-2.0-or-later | `be2259fd9a7b990d6c1dd08357d6e7...` (full hash in `manifest.json`) |
| Ansys `pymapdl-reader` (`https://github.com/ansys/pymapdl-reader/archive/refs/heads/main.tar.gz`) | Ansys `.cdb` | 8 / 4 | MIT | `ee4a376ae5a342cb568b1c80e87e497210f33dd44119fef721d9ddb0a120d612` |

Total size across all 60 models is 8.42 MB (3.05 MB visible, 5.37 MB held-out), well below the 200 MB limit. Every individual file size and SHA-256 is recorded in `manifest.json`.

## Visible comparison

Run this from the repository root with a rebuilt CLI and a working CalculiX installation.

```sh
isogaze import fixtures/b27/models --units mm-n-s --solve
```

The range and comparison requirements are in [scope.md](scope.md). The scan found 983 cards in 40 files. A second scan checked all command names and source lines, including the commands sharing a single line in the CDB archives. See [command-inventory.json](command-inventory.json) for the list and [visible-report.json](visible-report.json) for the per-file decisions. All keyword records have a disposition. This counts records available for review, so a file with an unresolved command still contributes to the inventory. To inspect a particular rejected model, run the import on that file without `--solve`.

One model out of the 40 fit the declared range. All ten frequencies of the selectively mass-scaled cantilever matched the independently published CalculiX test result. The maximum relative error was 3.57 × 10⁻⁷. The comparison uses the cycles per second column. This is an interoperability test against the same underlying solver. It gives no evidence of solver agreement on shell, contact or nonlinear models.

The numerical comparison and the engineering verdict are separate. The solver completed this case, but the effective moving mass check failed. The case uses selective mass scaling. The first-axis moving mass was 1.003575 × 10⁻⁴ kg and the unscaled support-adjusted mass was 9.10 × 10⁻⁵ kg. The span ratio of eight is also outside the established capability range. See the original [reference metadata and numerical values](models/ccx_beamfsms.reference.json). The tolerance was fixed before solving and the failed verification stands.
