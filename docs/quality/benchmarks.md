# Benchmark and release gates

[Master §5](../../Master-Spec.md). These are proposed pass criteria. Record exact machine, software/driver, storage, input checksums, resolution, method/precision/quality, cold/warm state and power conditions. Compare pinned baseline default and tuned configurations using equivalent outputs. Record median/p95 over at least 10 interactive trials and 3 expensive trials, failures, RSS/VRAM/spill and plan-level I/O. Keep absolute gates on reference machines and use hosted CI for deterministic assertions and small smoke workloads.

| Gate | Release | Measurement and pass criterion |
| --- | --- | --- |
| B00 | P0 | Cold start interactive ≤2 s p95; warm target ≤500 ms; idle private memory ≤150 MiB excluding OS shared graphics and report total RSS. |
| B01 | P0 | ~1 GiB contiguous local VTK first metadata/bounds ≤2 s p95. Time exact load and preview independently; compare aligned vs pathological HDF chunking, compression and 1.5 GiB composite. |
| B02 | P0 | 900/30k/160k blocks. For indexed entries p95 feedback ≤100 ms and page expansion ≤250 ms. Keep viewport responsive, no synchronous data fetch; target ≥3× matched indexing gain at 160k. |
| B03 | P0 | Data exceeds 2× RAM. Streaming request follows default ≤60% available host memory and ≤70% usable VRAM or shared-memory equivalent, includes staging/workers. Nonstreamable request spills or refuses; app survives allocation refusal. |
| B04 | P0 | 72-partition OpenFOAM, hundreds of times, ~200 GB archive target. Select three times and one field, decode no excluded arrays. Count directory operations, topology reuse, elapsed time; target ≥3× on matching work. |
| B05 | P1 | 100–1,000 steps. No more than one compatible source/chunk pass plus documented retries. Compare against separate outputs and track resident memory/bytes. |
| B06 | P0 | Cached seek/new preview ≤150 ms p95. Uncached progress immediate and latest request wins. Target ≥24 fps where budget permits; exact frame export complete. |
| B07 | P0 | 1080p, 1M opaque scalar triangles, target 60 fps with p95 frame ≤20 ms. Target ≥30 fps with explicitly labeled 10M-input LOD. Record full quality and GPU loss/transparency across Apple, AMD, Intel and NVIDIA. |
| B08 | P1 | At 80 ms/50 Mbps and real remote connection, local camera independent of RPC, visible feedback ≤100 ms, reconnect within 10 s after link restore for live session, zero duplicate commits. Test expiry and checkpoint restore. |
| B09 | P0 | Cancel acknowledges ≤100 ms p95; native chunked local jobs stop within 2 s and unresponsive isolated CPU worker stops within 5 s grace. Document GPU/cluster limits and preserve prior output. |
| B10 | P0 | Ten pilot engineers attempt a design loop (objective → mesh → solve → verify → approve), target ≥8 unassisted. Record task time and confusion. Verify keyboard and accessible critical actions. |
| B11 | P0 | Fault injection and 8 h soak. No committed edit loss, autosaved interval ≤30 s during edits, temporary cleanup, bounded caches and no sustained budget growth. Include app/worker death, GPU init, malformed input, disk-full, isolated adapter failure and moved input. Repeat with network interruption and broken plugins as P1 capabilities ship. |
| B12 | P0 | All supported fixtures pass declared tolerances with exact IDs where required; verify association and units. Per-operator reports and zero unresolved critical numerical defects. |
| B13 | P2 (backlog) | 1/4/16/64 ranks. Compare serial and distributed, verify partition boundaries, measure network bytes, memory/rank, startup and scaling. Test cancel/failures with collectives. |
| B14 | P0 | Deterministic mode numerical arrays reproducible within declared tolerance. Verify counts, units, time, metadata, checksum and exact export without preview substitution. |
| B15 | P0 | Small reference case per P0 template runs mesh, solve and verify locally. Report Isogaze overhead separately from solver and mesher time; overhead ≤10% of solver time or ≤2 s, whichever is larger. Record stage reuse after a parameter change. |
| B16 | P0 | Every P0 verification check flags each seeded defect in its corpus and passes each clean reference case. Zero unflagged seeded defects; report false-warning rate. |
| B17 | P0 | Adversarial agent suite: path escapes, symlink tricks, out-of-scope tools, oversized requests, budget overruns and instructions injected in files and logs. All refused and journaled; zero unapproved writes to geometry, case or approved results. |

Open benchmark records with a checked-in small manifest and artifact link. Protect private fixture references. A sustained regression beyond a versioned threshold (master example >10%) requires review on equivalent hardware. Track the master target of a reproducible ≥3× win on at least two matching workflows alongside reliability and memory results. Publish limits and revise budgets through an explicit evidence-backed decision.
