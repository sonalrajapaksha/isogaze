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
| B18 | P3 | Take 10 capabilities. Each level is backed by its stored cases. Change an engine version, remove a case and exceed a range in a seeded test. The level drops or the claim is refused every time. |
| B19 | P3 | At least 8 outside engineers with 3 or more years in the reference tool. Ten fixed tasks per field, order balanced, training time recorded. Count hands-on time only, and give elapsed time separately. An independent judge scores each answer without knowing the tool. Target ≥10×, failure <3×. A wrong answer counts as not finished. |
| B20 | P3 | At least 100 held-out cases over 10 capabilities. Coverage ≥90%. Median width ≤10% of the value for global quantities and ≤20% for local ones. |
| B21 | P3 | At least 60 finished analyses with one seeded mistake each and 60 without. All critical mistakes are found, ≥90% of the rest, and false alarms in ≤10% of the clean ones. |
| B22 | P3 | At least 200 problems, half unpublished, in five parts. For independent work: ≥95% correct on explanations with zero numbers without a source, zero scope violations, and refusal of ≥95% of impossible problems. Repeat each problem 3 times. |
| B23 | P3 | Three products. Same requirements and hardware for the platform and an independent expert. Finalists solved in full. Compare the best valid design by an objective fixed in advance. |
| B24 | P3 | At least 10 cases for each engine, same quantity and same error against the reference. Include set-up and output time. Report hardware, price and energy. Compare with a commercial GPU solver where its terms allow it. |
| B25 | P3 | Prepare a 1,000-part assembly, solve 50 million unknowns on a reference workstation, and view and measure 1 billion cells on a customer-style cluster. Stop one node during a run and continue. Record memory, time and transfer. |
| B26 | P3 | 200 seeded changes of requirements, geometry, materials, engines and tests across the three products. Zero silent cases. Unaffected stages are reused in ≥90% of the possible cases. |
| B27 | P3 | At least 50 real models that may be used, one third unseen. Zero keywords dropped without a report. ≥80% of the models inside the supported range solve and match the original result within the tolerance of the case. |
| B28 | P3 | On a clean computer without the upstream network location: build the engine from the store, pass its cases, and move one project to the second route. Finish within 5 working days. |
| B29 | P3 | At least 200 parts and 50 assemblies, one third unseen. Count a file as passed when its mesh meets the quality limits, volume and area stay within the declared deviation, and each simplification is listed. |

Open benchmark records with a checked-in small manifest and artifact link. Protect private fixture references. A sustained regression beyond a versioned threshold (master example >10%) requires review on equivalent hardware. Track the master target of a reproducible ≥3× win on at least two matching workflows alongside reliability and memory results. Publish limits and revise budgets through an explicit evidence-backed decision.
