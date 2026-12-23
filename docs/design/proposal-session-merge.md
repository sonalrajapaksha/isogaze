# Proposal session integration

The normal merge commit `0a5ebfa` joins design commit `f2f153a` and proposal commit `5c33b25`.

| Conflict | Resolution |
| --- | --- |
| `crates/isogaze-desktop/src/app.rs`, module declarations | Kept the design drawing modules and added the proposal branch's arrivals and watching modules. |
| `crates/isogaze-desktop/src/app.rs`, command bar, Tasks, transport and dialogs | Kept the extracted drawing modules and used the worker-backed recent-source check in the Open dialog. The app runs the incoming session admission, job dispatch, watcher, quit registration and close guard. |
| `crates/isogaze-desktop/src/app/persistence.rs`, notices and unsaved question | Kept the proposal branch's session and persistence operations. The design module draws their notices and question, passes the issuing project path back with each notice action, and uses the original choice handlers. Replace receives the digest held by the existing save conflict. |

The remaining changes merged automatically. The close and quit guards, deferred discard, stale worker result handling, and protection for saves, exports, decisions and recoveries stay in the proposal branch's session code. Agent Review displays UTC.

The watcher drains notifications before admitting worker completions for the frame. As soon as a changed project is withdrawn, Verification Report and Pipeline Status clear their snapshots. Affected Comparison slots clear theirs and replace the pending job ID. The views show **CHECKING** until the matching job completes. The watcher regression holds the reload completions back and proves that all four cached views have lost their current result at the same boundary.

All named desktop tests from both parents remain. The merged layout checks use the approved visual headers and check document and parameter metadata through AccessKit. The verification test checks the exact residual with its units in AccessKit and the three aligned on-screen fields. The whole-beam test checks four table reasons and the separately presented evidence reason at each original width. Text bounds include both strokes when a label uses an intentional overprint, and distinct overlapping labels still fail the test.

## Native images

The eight pairs under `phase08-handoff/design-screenshots/live/session-guards/` show the real WGPU desktop at 1280 × 800 logical points, light on the left and dark on the right.

| Pair | Native state |
| --- | --- |
| `closing-save.png` | A submitted save holds the close request. Stay open is the primary action. |
| `closing-decision.png` | A submitted rejection holds the close request. Agent Review shows that the decision is in progress. |
| `closing-recovery.png` | A submitted recovery holds the close request. |
| `quit-question.png` | The macOS application termination route presents the unsaved changes question. |
| `two-project-notices.png` | Lock and recovery notices for different projects show separate paths, separators and actions. |
| `save-conflict.png` | The save conflict shows Replace, Open the file on disk, and Not now. The exact conflicting path and previous-version recovery text stay visible. |
| `checking-result.png` | An external edit triggers the watcher and replaces the verification result with a checking banner. |
| `crashed-job.png` | A fixture panic crosses the real worker boundary, appears as a failed job with details, and leaves the workbench visible. |

A temporary native runner delayed the worker queue so that the close and recheck states lasted long enough to capture. It seeded the two project health records and save conflict directly for their visual proofs. It used the real macOS termination callback, edited the watched manifest on disk, and panicked inside a job submitted to the real worker. The runner used scratch copies of the projects and is outside the production tree.

## Reused package results

This command returned exit 0 with empty output on the merge. There is no file difference in these package trees from `45d0a08`.

```sh
git diff --exit-code 45d0a08 HEAD -- crates/isogaze-core crates/isogaze-agent crates/isogaze-verify crates/isogaze-pipeline
```

## Checks

The full CLI run on the first integration passed 117 tests, including concurrent desktop and CLI saves, process interruption, and both external-agent study fixtures. Host and Windows-target Clippy passed with warnings denied. The native smoke passed keyboard focus, exact workflow, cancellation, safe save and reopen, and exact exports. Formatting and specifications passed.

The final full desktop suite will run after the authorized follow-up merge. Runner sources and the first integration logs are in the handoff under `reviews/proposal-session-merge/`.

## Review follow-up

Approval rows show the readable parameter name, the document and its full location in the document. When display labels match, the exact parameter paths separate the rows. The rationale is marked as unchecked agent text. The approval test lays out every changeable parameter in the cantilever and pipe studies at both actual window sizes, including separate inlet names.

Verification evidence retains the full quantity identity and uses recorded same-unit evidence as rounding boundaries. Iteration Comparison shows the check identifier beside each quantity, and verdict-only checks show both verdicts for current results. A shortened single-limit label ends with an ellipsis and exposes the complete limit.

A newly displayed dataset or time frame clears its old pick. Load, inspect and save banners show their status with a short project path and complete details. Recovery disables the decision inputs for the affected project. After a worker crash, the retained viewport identifies the displayed run as the last completed run.
