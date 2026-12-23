# Desktop sessions, watching and quitting

This page explains rules in `crates/isogaze-desktop` that the code cannot state by itself.

## A result belongs to one session

A session is one opened dataset or project. `session::SessionId` names it. The worker wraps every result as `FromSession`. Its content is private, so the only way to read it is `Sessions::receive`, which says where it belongs:

| Arrival | Meaning | What happens |
| --- | --- | --- |
| `Current` | The session on the screen asked for it | It is applied |
| `Opening` | It is the dataset that was asked for last | It waits until no work can be lost, then it becomes the current session |
| `Late` | Another session asked for it | It changes nothing on the screen. A save, an export, a recovery or a failure is still reported |

`DesktopApp::next_event` is the only place that receives results. Panels of a reviewed project do not depend on the session. They compare the job ID or the project path.

Values of a new project apply together with its dataset. The desktop asks about unsaved work when an open is requested and again when the dataset arrives. After **Discard changes**, the saved values return if nothing replaces the view. This undo is tied to its session, so it never reaches the next dataset. Discarding covers the work as it was when the button was pressed. If the engineer edits again while the autosave is deleted, the desktop asks again.

An autosave holds only work that is not saved. When the edits are reverted, the desktop deletes the autosave of this session, at the latest before it opens something else or closes. A quit waits for this too. An autosave that ends after its session is deleted as well. The desktop deletes a file only if its time is the one that this session wrote or opened, so an autosave of another program stays and is offered. If another program holds the lock, the desktop tries again every 5 seconds. A window that closes does not wait for that lock, so the autosave can then be offered at the next open.

A workflow result names the SHA-256 of the dataset that its job read. If that is not the open dataset, the result is refused and a message says so. The SHA-256 in the project file is not used for this, because the dataset can change after a save. Such a project still opens and runs, and the next save records the dataset as it is now. The warning compares the project with the dataset that was read, so it also appears for an autosaved version and for a dataset that changed while the project was opened.

A new picture clears the picked value, because that value belongs to the old picture.

## A project is watched while it is shown

`ProjectEvidence` holds what a result depends on: the project file, the inputs, the journal, the stage store, the proposals, the overrides with the permissions of their directory, and the project lock. It is collected before an inspection. The inspection compares digests, sizes and times again at its end, and answers `Unknown` if something changed or another program holds the lock.

`watcher::ProjectWatcher` compares sizes, times and the lock every 2 seconds, and at once when the window gets the focus. It has its own thread, so a long job does not delay it. A change removes the shown result and starts a new inspection. While another program holds the lock, only the end of the lock is awaited.

If a project cannot be read, the inspection reads it a second time and then shows the error. The project file, its dataset and every known frame of a `.pvd` collection stay watched, so a project that was read half written is inspected again after the next change. Without a change nothing is read again. An inspection that crashes is not watched. Use **Reload Report** there.

One check of a finished cantilever project took 0.18 ms in a debug build on macOS arm64. Without a shown project the thread sleeps.

A check can hang if a network drive stops answering. The result then stays on the screen. On Windows the comparison every 2 seconds sees only sizes and times, so it misses a change that keeps both. The check at the end of an inspection compares digests of the inputs there too.

## Quitting on macOS

A quit from Cmd+Q, the menu, the Dock or a logout does not close the window first. `quit.rs` therefore adds `applicationShouldTerminate:` to the delegate of winit. If nothing can be lost, the quit continues at once. Otherwise it is cancelled, the window comes to the front and asks. After **Save changes** or **Discard changes** the window closes and the application ends. A logout that was cancelled must be started again.

All unsafe code is in the private `platform` module of `quit.rs`:

| Call | Why it is sound |
| --- | --- |
| `class_addMethod` | The class is registered and lives as long as the process. The function has the C calling convention and the types that the signature `Q@:@` names: an object, a selector, an object, and an unsigned 64-bit result. The call never replaces a method |
| `transmute` to `Imp` | `Imp` is the untyped form of the same function pointer. Only the Objective-C runtime calls it, with the types above |
| `msg_send!` to `NSApplication`, `NSWindow`, `NSMenu` and `NSArray` | Each selector is public AppKit API with the types in the call. `MainThreadMarker` shows that the call is on the main thread. Every returned object is retained. Indexes come from the count that was just read |
| `setDelegate:` | The delegate is set to nothing and then to the same object, so AppKit looks up its methods again. The object is retained during both calls |

`catch_unwind` surrounds the work in the added method and the installation, so no Rust panic crosses into Objective-C and a failure does not stop the start. It does not catch an Objective-C exception. None is known for these calls. The method is added only if the delegate is a `WinitApplicationDelegate` that does not answer quits yet. If something differs, for example after an update of winit, Quit in the menu closes the window instead, and a line that starts with `[QUIT]` says what is not covered.

`tests/quit.rs` sends a real `terminate:` to a process without a window. `--smoke` fails if the method is missing on the live delegate. A person must check these in the real application, each with and without unsaved work: Cmd+Q, Quit in the menu, Quit in the Dock, and a logout.
