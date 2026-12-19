# Phase 04 resource evidence

Run `cargo test -p isogaze-core --test phase04_resources` to reproduce the resource primitive checks. These functional tests are separate from the benchmark probes below.

The tests cover reservation refusal and release, projection extent overflow, key-separated bounded cache eviction, cancellation of a blocked producer, and cancellation of a child process and a descendant in its process group. The macOS no-fork adapter mode also checks process creation denial; detached descendants outside that mode, graceful shutdown, RSS enforcement and device work remain open. The cache's keys must include source identity, generation, schema, reader version, partition, method and precision, and callers must reserve its memory as part of their budget. The budget accounts for declared reservations, not measured process RSS, external allocations, or available disk space. All consumers must cooperate with the budget; only the admitted PVD entry point and the bounded range primitive use it, and graph execution does not.

| Measure | Status and missing evidence |
| --- | --- |
| B01 | Partial: 1 GiB ASCII metadata scan measured below; bounds, chunking and composite comparisons remain pending. |
| B02 | Partial: nested synthetic hierarchies at 900, 30k and 160k leaves measured below; indexed page latency and matched indexing comparison remain pending. |
| B03 | Partial: admission refusal, bounded range streaming and process RSS measured below; physically stored data larger than twice RAM, GPU/shared-memory accounting, spill and allocation failure remain pending. |
| B04 | Pending: 72-partition OpenFOAM archive, selected fields and times, source visit/byte counters and topology reuse. |
| B09 | Partial functional evidence: one direct child is killed and reaped and a blocked producer observes cancellation. Pending: repeated acknowledgement latency, chunked reader stop time, hierarchical selection/cancel, prior output preservation under load, shared dependencies and child process trees. |

The projection function describes fixed-size physical chunks; it does not perform I/O or prove that a format supports projection. No physically stored RAM-scale scientific data access or end-to-end performance is claimed. Adapter protocols, status reporting, sandboxing and broader reader integration remain open. No independent review was available in this worker assignment.

## 2026-12-20 flat PVD smoke run

Reproduce with `cargo run --release -p isogaze-core --example phase04_bench -- 17179869185 10`. Raw observations are in [flat-pvd-m2.csv](phase-04-evidence/flat-pvd-m2.csv). The harness generates a flat PVD collection with repeated references to one sparse, excluded 17,179,869,185-byte logical file and selects a 2,000-byte real ASCII frame. It measures manifest scan, admission and full selected frame decode together, checks time, point count and one opened frame, then measures cancellation through worker join after an adapter reports readiness. Each group has 10 trials; the file is generated once per group and subsequent reads are warm or mixed cache. It exits on errors; all 40 recorded trials returned `ok`. The byte counters count reads delivered to the application, not physical disk I/O. The 128 MiB reservation is an estimate, not an RSS measurement or allocator limit.

Machine: Apple M2, 8 CPUs, 8 GiB RAM, macOS 26.2, Rust 1.96.0, APFS on local storage. Load average around the run was 2.72/3.90/3.54; other work was active, power mode and cold cache were uncontrolled. Selected fixture SHA-256: `6da9d13e2cc7bfcb15476cf3cc5f90c8c84c220bce5813ac239f1d6d2f01cf99`.

| Work | Median | Range | Scope |
| --- | ---: | ---: | --- |
| 900 flat entries | 1.515 ms | 0.539–3.819 ms | Full scan and selected-frame decode |
| 30,000 flat entries | 15.049 ms | 14.690–18.269 ms | Full scan and selected-frame decode |
| 160,000 flat entries | 78.779 ms | 75.991–97.666 ms | Full scan and selected-frame decode |
| Direct adapter cancel to join | 7.988 ms | 4.087–8.393 ms | Cooperative supervisor polling and process-group kill |

These smoke observations do not pass B01–B04 or B09. They do not measure indexed hierarchy or page expansion, actual decoding of RAM-scale data, peak RSS, physical I/O, a real OpenFOAM archive, interactive cancellation acknowledgement, native chunk cancellation or output preservation. The sparse file is excluded and is not decoded. The numbers do not compare implementations; the limiting cost was not profiled. Process groups terminate descendants that remain in the group, not descendants that detach; non-Unix platforms explicitly report unsupported supervision.

## 2026-12-20 process-isolated catalog and range probes

Run `python3 tools/phase04_gate_bench.py > results.csv`. The harness generates and deletes its own data, builds the release probe, verifies results, and uses macOS `/usr/bin/time -l` to collect the peak RSS of each probe process. Raw output is [gate-probes-m2.csv](phase-04-evidence/gate-probes-m2.csv). On the same Apple M2 and 8 GiB machine described above, load average after the run was 2.44/4.17/4.57. Each group ran 10 times; fixture creation preceded the trials, caches were warm or mixed, power conditions were not controlled, and no comparable baseline or profiler run was collected.

The B01 subset cataloged a 1,073,742,269-byte ASCII VTU with 178,956,970 coincident points and no cells. Its SHA-256 was `e6c5e9748687b2ae46ad38d4d693cba982cd93675318af06c2db27aa2c30f58b`. It took a median 893.363 ms, range 799.749–990.857 ms, with peak RSS 1,507,328–1,556,480 bytes. The catalog skips numeric text and does not compute bounds, so this does not satisfy the metadata-and-bounds gate or demonstrate exact load or preview.

The B03 subset read the last 64 MiB of a 17,179,869,185-byte sparse logical file, checking both written endpoint bytes and all intervening bytes. A 65,536-byte buffer reservation was held during each read and released afterward. The median was 7.929 ms, range 6.316–15.225 ms, and process peak RSS was 1,622,016 bytes in each trial. The sparse file contains holes rather than physically stored data, and the callback accumulates only a checksum; this is selected range access, not a scientific format reader, a full larger-than-RAM scan, physical-storage throughput, or proof of the B03 host/GPU limit. The reservation strictly bounds this buffer's requested capacity, not allocator overhead, callback allocations, RSS or other work.

For the B09 subset, a callback requested cancellation after ten 65,536-byte chunks, then the stream returned a cancellation error and released its reservation. The same-thread cancellation-to-return measurement was 1–2 microseconds in 10 trials, with peak RSS 1,622,016 bytes. It does not measure user-facing acknowledgement, asynchronous request delivery, blocking I/O cancellation, a native scientific reader, a destination commit, shared work or device drain.

On macOS the optional `supervise_adapter_no_fork` profile denies process creation, so a single-process adapter cannot fork a detached descendant; a test verifies that `fork` fails. It uses the deprecated system `sandbox-exec` and an otherwise permissive profile, and it does not provide general sandboxing, support adapters that require subprocesses, or contain pre-existing external processes. Process RSS is measured by the probe harness but is not enforced by this primitive; this macOS host rejects setting a virtual-memory `ulimit -v`. The following section measures hierarchy selection and cancellation using the coordinated format revision.

## 2026-12-20 nested multiblock probe

`python3 tools/phase04_hierarchy_bench.py > results.csv` reproduces these measurements with the format lane pinned at `943ca1f` and the cancellation integration in this branch. Raw samples are [hierarchy-m2.csv](phase-04-evidence/hierarchy-m2.csv). The harness builds a release probe, generates two-level VTM manifests containing 900, 30,000 and 160,000 leaves, and verifies all catalog counts and the final leaf path. Every unselected leaf refers to a nonexistent file; the selected leaf refers to the Phase 02 cube and its eight points are checked. This verifies those unselected payloads are not required for selection, but does not measure physical I/O or visit counters. Ten runs per operation use warm or mixed cache, no baseline, and the same Apple M2/8 GiB host; load averages after the run were 5.58/4.47/4.57 and power state was uncontrolled.

| Operation | Entries | Median | Range |
| --- | ---: | ---: | ---: |
| Manifest discovery | 900 | 1.415 ms | 0.603–2.173 ms |
| Manifest discovery | 30,000 | 15.659 ms | 15.189–24.927 ms |
| Manifest discovery | 160,000 | 92.549 ms | 89.932–98.938 ms |
| Select and decode last leaf | 900 | 0.166 ms | 0.117–0.199 ms |
| Select and decode last leaf | 30,000 | 0.165 ms | 0.132–0.206 ms |
| Select and decode last leaf | 160,000 | 1.205 ms | 1.118–2.366 ms |
| Cancel 160,000-leaf discovery to thread join | 160,000 | 0.118 ms | 0.103–0.130 ms |

The 160,000-leaf manifest was 6,386,704 bytes with SHA-256 `f8c9f3b71bb23faeb6eb73b0b5ce2c60d015d6bab9d414edb0bdb363a6669786`. Cancellation is sent one millisecond after the worker starts; the harness checks a cancelled error but does not instrument the exact entry reached. The current catalog scans the entire manifest and selection scans its in-memory leaf list; it does not implement indexed browsing or UI page expansion. These are B02 and B09 subsets, not passes for their published gates, and they do not establish viewport responsiveness, a matched indexing gain, full native read cancellation, or prior-output preservation. Selection timing covers one tiny local VTU rather than large scientific payloads.

## 2026-12-20 metadata and exact bounds

`python3 tools/phase04_gate_bench.py --only bounds --trials 10` generated a format-valid ASCII VTU containing 178,956,970 coincident points and no cells, then cataloged it and decoded its point coordinates into exact bounds without retaining the point array. The file was 1,073,742,269 bytes and a separate generation on the same volume reported 1,082,658,816 allocated bytes (`st_blocks * 512`), so this was physically allocated rather than sparse. The SHA-256 was `e6c5e9748687b2ae46ad38d4d693cba982cd93675318af06c2db27aa2c30f58b`. Each probe checked point count and all six bounds; [bounds-m2.csv](phase-04-evidence/bounds-m2.csv) contains all ten samples and per-process peak RSS.

The median was 6.402 s, range 6.079–16.109 s, with peak RSS at most 1,523,712 bytes. Nearest-rank p95 for these ten samples is 16.109 s, above the B01 target of 2 s. Desktop compilation overlapped this run and load reached 12.21, so this is a contention-affected observation on an Apple M2/8 GiB machine, not a controlled reference-machine release verdict. Cache and power state were uncontrolled. This measures ASCII metadata and bounds together, not exact load, preview, HDF chunking, compression or composite cases. The bounds reader supports plain ASCII Float32 and Float64 point arrays and rejects markup inside point data; it validates the catalog in one pass and reads points in a second pass.

During this work `df -k .` reported 14,519,772 KiB available before fixture creation and 12,167,108 KiB after desktop compilation; host RAM reported by `sysctl -n hw.memsize` was 8,589,934,592 bytes. A physically stored source exceeding twice RAM would require more than 17,179,869,184 bytes before working space, exceeding the measured free capacity. The earlier 17 GiB logical-source range probe used a sparse file and does not establish physically stored RAM-scale operation.

## 2026-12-20 desktop multiblock subset

The catalog pane now provides a local VTM browser with asynchronous hierarchy loading, virtualized visible rows, background selected-leaf reads, cancellation and a retained last-completed result. Its result is a browser summary and is not yet installed as the main analysis or rendering source. A core integration test starts a 160,000-leaf read, requests cancellation, and checks that the previous publication remains intact; a desktop test checks that a failed selection leaves the previous result intact. The timing of the cancellation test does not prove the precise read position when the request arrived.

`python3 tools/phase04_desktop_bench.py` creates the same two-level manifests and runs the actual browser widget in a headless egui context using a debug build. [desktop-browser-m2.csv](phase-04-evidence/desktop-browser-m2.csv) records ten selections per size; unselected leaf files are absent and the selected cube is checked. For 900 / 30,000 / 160,000 entries, median selection-request plus first widget frame was 0.425 / 0.439 / 0.529 ms, with respective ranges 0.375–4.297 / 0.387–4.314 / 0.425–2.721 ms. Median request to published leaf was 1.669 / 2.956 / 4.271 ms, with respective ranges 1.542–5.363 / 2.906–5.572 / 4.012–5.579 ms. The benchmark invokes the selection action programmatically; it does not send native pointer events, measure display presentation, interactively scroll to a leaf, test the full desktop renderer, or establish indexed browsing/page expansion. The run used uncontrolled cache and power conditions, and load averages near it were 14.20/9.17/6.48. These results are partial B02 evidence and do not establish a release-gate pass.

Resource containment remains platform-specific: the range primitive bounds its own reserved buffer but not total process RSS; macOS rejected a virtual-memory `ulimit -v` on this host. The macOS optional no-fork profile prevents an adapter from creating detached descendants, but ordinary Unix process groups do not contain descendants that create a new session, and Linux cgroup or Windows job-object enforcement has not been implemented or measured here.

The extended hierarchy harness also runs ten cancellation attempts through discovery, selected-read and revision-guarded publication. Each attempt begins with a previously committed cube, requests cancellation one millisecond after starting the worker, and asserts the old revision and data remain unchanged. Cancellation-to-worker-join median was 0.103 ms, range 0.080–0.125 ms; samples are in [hierarchy-publication-m2.csv](phase-04-evidence/hierarchy-publication-m2.csv). The exact read position is not instrumented, and this synthetic local case does not cover late commit races, destination files, shared work or device drain.

The native `cargo run --locked -p isogaze-desktop -- --smoke` test also passed, including its existing workflow and export cancellation checks. The new multiblock browser was not driven through native pointer events: the computer-use interface did not expose the standalone binary as a selectable macOS app. Its headless widget and model tests are the available browser-specific verification.
