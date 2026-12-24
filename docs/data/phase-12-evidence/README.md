# Phase 12 solver resource measurements

The 8 GiB macOS Arm64 machine was shared with other Phase 12 work. The measurements used pinned local solver images and did not include downloads.

## B03

The full physical field-stream rerun needed more than 16 GiB solely for the fixture. The workspace had 23,994,687,488 bytes free at preflight and the handoff required 8 GiB to remain free. Even the smallest valid fixture would have needed 25,769,803,777 bytes including that headroom. The physical B03 gate remains unmeasured on this run. [Disk preflight](b03-disk-preflight.json)

## B09

The release Phase 04 probes ran ten trials each with two additional CPU burners, using the existing 300 ms supervisor grace period. The isolated unresponsive process escalated on all ten trials. The tree probe counted three process IDs and zero survivors on every trial.

| Probe | Stop p95 | Peak RSS |
| --- | ---: | ---: |
| [Unresponsive worker](b09_unresponsive.csv) | 303.961 ms | 15,794,176 bytes |
| [Worker tree cleanup](b09_tree_cleanup.csv) | 303.525 ms | 6,160,384 bytes |
| [Precancelled sparse read](cancel.csv) | 0.003 ms | 6,160,384 bytes |

The dormant read numbers measure a token that was already cancelled. Interactive acknowledgement needs a separate UI timing measurement.
