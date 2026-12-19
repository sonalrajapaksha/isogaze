# Phase 01 local ParaView baseline

[Phase plan](../../plans/01-discovery.md) · [Benchmark gates](../quality/benchmarks.md) · [Local evidence log](phase-01-evidence.md)

The Gemini Neon baseline worker ran ParaView 6.2.1 ARM64 with VTK 9.7.2 on the 8 GiB Apple M2 development machine. It ran five alternating warm-cache trials per condition against deterministic synthetic fixtures, with no fixture or analytical validation errors across 40 timed and 10 separate profile trials. Full measurements and fixture manifests are in the worker's local commit `4c7db93`. The fixture self-check also passed independently.

| Workload | Local result and interpretation |
| --- | --- |
| C01/C02 multiblock ingest | At 36,000 total cells, median full headless load rose from **27.9 ms** for one block to **1,412.5 ms** for 9,000 blocks. The 9,000-block full-load range was 1,387–2,230 ms. Selecting one block from that hierarchy still took **878.7 ms** median. File count and logical bytes also grew. The trial exercises reader/catalog overhead and leaves graphical tree interaction unmeasured. |
| C05 decomposed OpenFOAM | For 72 partitions, 50 time steps and only 4,608 total cells, default full timing was **32.6 ms** median and a scoped pressure-only path was **23.8 ms**. Metadata dropped from **14.6 ms** to **5.0 ms**. The scoped path excluded velocity from its output, so keep that output difference explicit. |
| C06 temporal analysis | Two sinks triggered **200** reader executions. A temporal cache reduced this to **101** and raised median peak RSS by **114.3 MiB**. Total medians of **171.5 ms** and **168.9 ms** had overlapping ranges, so the warm-cache test showed no measurable total time difference. |

Use the multiblock workload as a candidate for a matched native catalog benchmark. Current evidence establishes a headless synthetic baseline. Full-size benchmarks, a cold-cache test, interactive GUI measurements, a reference workstation run, and a direct Isogaze comparison remain open.

The harness, worker report and raw JSON are stored under `isogaze-discovery` in this repository's Git common directory. These scratch files are specific to the original Mac. A fresh clone contains this report. To rerun on the original machine with the verified local ParaView cache:

```sh
phase01_dir="$(git rev-parse --path-format=absolute --git-common-dir)/isogaze-discovery"
python3 "$phase01_dir/paraview_baseline.py" --self-check
python3 "$phase01_dir/paraview_baseline.py" --runs 5 --profile --suite all --json /tmp/isogaze-baseline-recheck.json
```
