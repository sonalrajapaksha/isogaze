# Isogaze design system

The 3D model is the only colorful thing in the window. Everything around it is neutral, quiet, and exact, like the body of a measuring instrument. Surfaces separate by small steps of lightness instead of heavy outlines, and every readout keeps its unit, exact value, and honest verification state.

## Grid and typography

Use logical points on a 4-point grid: 4 between related elements, 8 between controls, 12 at panel edges, and 16 between distinct groups. Controls sit at 28 points high (`Metrics::CONTROL`) with a 4-point corner radius (`Metrics::CORNER`).

`FontSet` loads the host system's native interface and monospace fonts at runtime without bundling or downloading third-party font files:

- **macOS:** SF Pro (`SFNS.ttf`) and SF Mono (`SFNSMono.ttf`)
- **Windows:** Segoe UI (`segoeui.ttf`) and Consolas (`consola.ttf`)
- **Linux:** Inter, Noto Sans, DejaVu Sans, Liberation Sans, or Ubuntu, with DejaVu/Liberation Mono
- **Fallback:** egui's bundled proportional and monospace fonts remain at the end of each font family chain so symbols and missing glyphs always render.

Three sizes and two weights cover normal use:

| Role | Size | Font | Use |
| --- | ---: | --- | --- |
| Secondary / Caption | 11 | System sans / mono | Axis ticks, secondary metadata, shortcuts, legend sublabels |
| Body / Control | 13 | System sans | Labels, buttons, fields, tree rows, table cells, dialogs |
| Measurement | 13 | System mono | Tabular numbers, coordinates, limits, times, revisions |
| Section / Title | 15 | System sans semibold | Pane titles, section headings, dialog headings |
| Precision readout | 24 | System mono | Primary displayed time or probed value |

Align labels flush-left and comparable numbers right-aligned on the decimal point using tabular monospace figures. Keep units beside values and exact unrounded values in tooltips and evidence tables.

## Palette

Light is the default theme; Dark and System remain user-selectable. All chrome surfaces and neutral text are pure neutral grays with zero warm or cool tint (`R == G == B`), verified by unit test.

One deep technical blue accent marks selection, keyboard focus, and the single primary action. Semantic green (`Pass`), amber (`Caution`), and red (`Fault`) appear only for real engineering states and are always paired with a word or icon. No gradients, drop shadows, glass fills, or pill shapes are used.

| Token | Light | Dark | Use |
| --- | --- | --- | --- |
| `chassis` | `#EBEBEB` | `#1A1A1A` | Top toolbar, tab strip, status bar, table header |
| `panel` | `#F5F5F5` | `#222222` | Docked panes, legend card, trust bar, dialogs |
| `field` | `#FFFFFF` | `#161616` | Text inputs, plot canvas, primary button label on accent |
| `hover` | `#E5E5E5` | `#2C2C2C` | Pointer hover surface |
| `pressed` | `#DCDCDC` | `#353535` | Momentary active/pressed surface |
| `selected` | `#E3EDF8` | `#1E3046` | Selected row, tab, or segment backing |
| `ink` | `#1A1A1A` | `#F0F0F0` | Primary text and icons |
| `secondary` | `#525252` | `#A8A8A8` | Secondary labels, units, inactive tabs, disabled text |
| `divider` | `#D4D4D4` | `#383838` | 1-point structural rules, card borders, plot gridlines |
| `edge` | `#6B6B6B` | `#858585` | Required control outlines, slider tracks, calibration ticks |
| `accent` | `#0A5FB4` | `#6CB0F5` | Primary action fill, selection marker, keyboard focus ring |
| `pass` | `#186638` | `#6BD492` | Verified current pass state |
| `caution` | `#854D00` | `#F0B44C` | Out-of-date, warning, preview, or fallback notice |
| `fault` | `#B42318` | `#F58B84` | Failed check, invalid input, or error state |

Every foreground token (`ink`, `secondary`, `accent`, `pass`, `caution`, `fault`) meets WCAG 2.2 AA (`>= 4.5:1`) against all six chrome surfaces (`chassis`, `panel`, `field`, `hover`, `pressed`, `selected`) in both Light and Dark themes, and `edge` meets `>= 3.0:1` across all six surfaces. `design::theme::tests::semantic_foregrounds_meet_aa_across_surfaces` enforces this automatically.

## 3D viewport background, axes, legend, and plots

- **3D background (`ViewportBackground`):** Defaults to **Auto** (`#CECECE` in Light, `#333333` in Dark — pure neutral grays with `R == G == B`) so both dark and light ends of every scientific color map remain visible, verified across all 13 `ColorMap::ALL` presets by `colormap_endpoints_stay_visible_on_neutral_3d_backgrounds`. Users can switch between **Auto**, **Gray** (`#C8C8C8` / `#333333`), **White** (`#FFFFFF`), and **Black** (`#000000`) from the `View` menu, and the choice is persisted across sessions.
- **Axis triad:** Keeps the standard engineering X red, Y green, Z blue convention, adapting lightness to the active 3D background.
- **Color map previews:** Every color map selector displays a 36 × 10 sampled swatch beside the preset name.
- **Calibrated legend and trust line:** Joined into one quiet bottom-right card (`panel` fill, 1-point `divider` border, 4-point radius) sharing the same edges. The upper section displays the human-readable field name and unit, `"Log scale"` only when non-linear, a 32-step color bar, and calibrated min/max endpoints in a single unified notation using the interface font; the lower row separated by a 1-point `divider` displays the clickable trust state.
- **Plots:** Rendered on a `field` canvas framed by `divider`, with 1-point `divider` gridlines, 11-point tabular monospace ticks in `secondary`, and crisp 1.5-point data strokes.

## Hand-drawn icon set

Icons live in `design::icons` and are drawn in code as vector strokes on a 16-point grid with a 1.5-point stroke width (`paint_icon`). No emoji are used anywhere in the interface.

- **Filters:** `Slice`, `Contour`, `Clip`, `Streamlines`, `Threshold`, `Warp`, `Calculator`, `Probe`, `Surface`, `Volume`
- **View & playback:** `FitView`, `ViewIso`, `ViewX`, `ViewY`, `ViewZ`, `Play`, `Pause`, `StepBack`, `StepForward`
- **Tree & actions:** `EyeOpen`, `EyeClosed`, `ChevronRight`, `ChevronDown`, `Undo`, `Redo`, `Open`, `Save`, `Export`, `Run`, `Search`, `Settings`, `Close`, `Plus`, `Trash`
- **Status:** `Check`, `Warning`, `Error`, `Info`

Use `icon_label_button` when an icon accompanies a label in toolbars, menus, or lists. Use `icon_button` (minimum 28 × 28 hit target) when an icon stands alone, always providing a tooltip and an accessible name.

## Controls and focus

- **Primary action (`ControlKind::Primary`):** Filled with `accent` and `field` text. Reserve for the single main action in a view.
- **Ordinary actions (`ControlKind::Quiet`, `ControlKind::Key`):** Transparent at rest with no outline; `hover` fill and 1-point `divider` border appear on pointer hover, and `pressed` fill with `edge` border on press.
- **Secondary actions (`ControlKind::Secondary`):** Quiet `field` fill with a 1-point `divider` border at rest and `edge` on hover.
- **Segments (`ControlKind::Segment`):** Grouped on `chassis`; the active segment lifts to `field` with a 1-point `divider` border.
- **Dock tabs:** Active tabs use `panel` fill and `ink` text to join the pane body seamlessly; inactive tabs sit on `chassis` in `secondary` text.
- **Tree rows (`ControlKind::Tree`):** No box border; selected rows use `selected` backing and a 2-point `accent` bar on the left edge.
- **Fields:** Quiet `field` fill with no heavy resting border; `accent` cursor and focus ring when active.
- **Focus rings:** 2-point `accent` stroke (`focus_ring`) with zero layout shift and zero animation delay (`animation_time = 0.0`). Primary buttons draw an inner `field` contrast ring when focused.

## Trust line and 3D handles

- **Trust line (`paint_trust_line`):** Drawn beside the viewport legend as a quiet clickable bar showing the honest state of the displayed result:
  - `Checked, up to date` (`Icon::Check`, `pass`) — only when verification passed and `ResultCurrency::Current` holds with no stale edits.
  - `Checked, experimental method` (`Icon::Warning`, `caution`) — when verification passed but the capability is below level 2 for this result.
  - `Checked, up to date` also needs a capability at level 2 or more.
  - `Not checked` (`Icon::Info`, `secondary`) — when no verification report or pipeline exists.
  - `Out of date: <reason>` (`Icon::Warning`, `caution`) — when inputs changed or a prior completed run is shown.
  - `Check failed: <reason>` (`Icon::Error`, `fault`) — when a current verification check failed.
  - Clicking opens the verification evidence pane. It must never appear more certain than the underlying evidence.
- **3D handles (`paint_viewport_handle`):** Interactive 28 × 28 hit-area handles for direct manipulation (slice, clip, seed line) with an axis indicator, `accent` highlight during hover/drag, and a live tabular value readout beside the handle that labels drag previews explicitly (`Preview`).
