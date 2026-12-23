# Phase 03 developer preview packaging

[Phase 03 plan](../../plans/03-preview.md) · [Phase 03 status](../product/phase-03-status.md) · [CI workflow](ci.md) · [Release policy](release.md) · [OpenFOAM-derived VTK fixture](../data/phase-03-openfoam-vtk.md)

## Scope and artifact status

Phase 03 distributes **unsigned, portable CI workflow artifacts** on manual dispatch via [Developer Preview Artifacts](../../.github/workflows/preview-artifacts.yml) (read-only `contents: read`, no release publishing). Signed installers, notarization, SBOMs, and auto-update rollback remain Phase 09 scope.

| Platform | Runner | Archive format | Binaries |
| --- | --- | --- | --- |
| macOS Apple Silicon | `macos-15` (`aarch64-apple-darwin`) | `.tar.gz` + `.sha256` | `bin/isogaze`, `bin/isogaze-desktop` |
| Linux x86-64 | `ubuntu-24.04` (`x86_64-unknown-linux-gnu`) | `.tar.gz` + `.sha256` | `bin/isogaze`, `bin/isogaze-desktop` |
| Windows x86-64 | `windows-2025` (`x86_64-pc-windows-msvc`) | `.zip` + `.sha256` | `bin/isogaze.exe`, `bin/isogaze-desktop.exe` |

Each archive contains `bin/`, the verified Phase 02 and Phase 03 fixtures under `fixtures/` (auto-discovered by `isogaze-desktop` from the archive root or `bin/`), this guide as `PREVIEW.md`, `MANIFEST.json`, and `SHA256SUMS.txt`.

## Verify and run an unpacked preview

Verify checksums, then run from the unpacked bundle directory:

```sh
# macOS / Linux
shasum -a 256 -c isogaze-preview-*.tar.gz.sha256
tar -xzf isogaze-preview-*.tar.gz
cd isogaze-preview-*/
shasum -a 256 -c SHA256SUMS.txt

# Launch desktop preview (requires active display + GPU)
./bin/isogaze-desktop
./bin/isogaze-desktop --smoke

# Run verified headless OpenFOAM-derived VTK workflow
./bin/isogaze inspect fixtures/phase-03/openfoam-channel/channel.pvd
./bin/isogaze history fixtures/phase-03/openfoam-channel/channel.pvd --field p --point 2.0,0.5,0.5
./bin/isogaze benchmark fixtures/phase-03/openfoam-channel/channel.pvd --trials 10
```

On Windows PowerShell, compare `Get-FileHash <archive>.zip -Algorithm SHA256` against the `.sha256` file, expand the `.zip`, and invoke `.\bin\isogaze-desktop.exe` or `.\bin\isogaze.exe` from the unpacked directory.

## Runtime prerequisites and explicit limitations

- **macOS (Apple Silicon):** Requires Metal-capable hardware. Because preview CI artifacts are unsigned and not notarized, macOS Gatekeeper blocks downloaded executables until approved locally (or quarantine cleared with `xattr -dr com.apple.quarantine <unpacked-dir>`).
- **Linux x86-64:** Built dynamically against system windowing/graphics loaders; runtime requires a Wayland or X11 display session, `libxkbcommon` (plus `libxkbcommon-x11` / Debian/Ubuntu package `libxkbcommon-x11-0` for X11 sessions via `winit`), and a Vulkan or EGL/OpenGL GPU driver (`wgpu`). Screen-reader accessibility requires an active AT-SPI D-Bus session. Headless CI runners verify CLI parity only and do not execute `isogaze-desktop --smoke`.
- **Windows x86-64:** Requires a Direct3D 12 or Vulkan GPU driver and standard MSVC runtime. Unsigned CI downloads trigger Windows SmartScreen warnings. Headless CI runners verify CLI parity only.
- **Scientific and format scope:** Supports serial uncompressed ASCII `.vtu` and local single-part `.pvd` series, with surface/probe restricted to canonical axis-aligned `VTK_HEXAHEDRON` meshes. Slices and contours accept tetrahedra, hexahedra, wedges and pyramids. Binary/appended/compressed VTK, polyhedral cells, decomposed OpenFOAM cases, and unsupported operator/quality combinations fail with typed errors rather than silent approximation.

## Local packaging and verification

Build and package locally without publishing or pushing:

```sh
python3 tools/package_preview.py --build --out-dir target/preview-dist --verify
```

Add `--run-desktop-smoke` on a machine with an active graphical session to run the unpacked `isogaze-desktop --smoke` check as well.

## Withdrawal and rollback

Preview artifacts modify no system directories, registries, or global state. Withdraw a preview candidate by deleting the workflow artifact in GitHub Actions and halting further dispatches. Users roll back by deleting the unpacked preview directory and unpacking a prior archive; saved `.isogaze.json` project manifests remain intact.

## Evidence status

- **Hosted builds and portable packages:** The manually started workflows build Rust and package unsigned archives for macOS ARM64, Linux x86-64, and Windows x86-64. They verify archive checksums and run the bundled CLI parity checks. Headless hosted runners do not run the interactive desktop smoke test.
- **Local macOS desktop and accessibility:** The unpacked macOS package passed `--smoke` on Apple M2 Metal. An OS-level accessibility-tree and keyboard audit verified the named time and viewport controls, button focus, and shortcuts. The two `egui_dock` splitter nodes remain unnamed. VoiceOver speech has not been tested.
- **Isolated Linux and Windows checks:** An Xvfb/Mesa Lavapipe Linux container passed `--smoke`, exposed the desktop through AT-SPI2, and drove GNOME Orca 43.1/`speech-dispatcher`/`espeak-ng` WAV speech on keyboard focus, but is containerized/emulated and not native Linux desktop evidence. Windows package and CI tests run on hosted Windows; Wine GUI testing did not provide a usable GPU, so native Windows desktop rendering remains unverified. See [Phase 03 implementation status](../product/phase-03-status.md) for measured benchmark and audit records.
- **Pilot feedback:** Pilot discovery and recruitment remain deferred at the user's direction; no participant feedback or permissioned pilot data is claimed.

When `--smoke --open` supplies a different dataset, the desktop checks
that dataset's initial render and interaction, then opens the bundled
OpenFOAM channel for the analytic workflow, cancellation, persistence,
and export assertions.
