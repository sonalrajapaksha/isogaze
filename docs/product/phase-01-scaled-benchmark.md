# Phase 01 expanded local benchmark

[Local closeout](phase-01-closeout.md) · [ParaView baseline](phase-01-paraview.md)

The matched headless test now covers up to 36,000 blocks. Every collection contains exactly 36,000 hexahedral cells. Increasing the block count also increases the file count and decreases the selected block's size. Both readers selected block zero from the same input and were checked for block identity, point and cell counts, spatial bounds and pressure range. All comparisons passed.

Five alternating warm-cache trials per reader and tier, after warm-up, on the 8 GiB Apple M2 MacBook Air with macOS 26.2. ParaView 6.2.1 used the scoped assembly selector. The Rust prototype supported the flat, raw uncompressed input and opened one VTU payload. Timings include catalog processing and selected output materialization, with process startup excluded.

| Collection blocks | Cells in selected block | ParaView median [range] | Rust prototype median [range] |
| --- | ---: | ---: | ---: |
| 1 | 36,000 | 31.9 ms [28.3–45.7] | 1.5 ms [1.3–2.0] |
| 900 | 40 | 102.5 ms [100.8–104.9] | 0.5 ms [0.5–0.6] |
| 9,000 | 4 | 1.55 s [1.50–1.62] | 5.4 ms [4.9–5.9] |
| 36,000 | 1 | 6.17 s [5.89–7.84] | 19.6 ms [18.9–20.1] |

The largest fixture had 36,001 files and 42.7 MB of logical data. Median peak process RSS was 428.7 MiB for ParaView and 15.4 MiB for the scratch reader. In the separate profile runs, the scratch time was concentrated in the manifest scan. ParaView spent substantial time in both catalog/assembly work and the selected pipeline update. The single-block decode medians were close, at 2.0 ms and 1.5 ms, respectively. The result supports prioritizing selective reads and a lightweight catalog. Whole-application speed, graphical selection latency, cold storage and reference-hardware results remain unmeasured.

This expanded run includes a repeat of the [earlier 9,000-block result](phase-01-closeout.md#matched-selective-reading). ParaView’s 9,000-block median was about 67% higher in this run. The source of the variation was not isolated. The harness, raw results, reference application and scratch source are available on the original Mac. A fresh clone contains this report.

```sh
phase01_dir="$(git rev-parse --path-format=absolute --git-common-dir)/isogaze-discovery"
python3 "$phase01_dir/paraview_matched_scaled.py" --self-check
python3 "$phase01_dir/paraview_matched_scaled.py" --suite matched --runs 5 --profile \
  --json "$phase01_dir/matched-fblocks-36000-rerun.json"
```
