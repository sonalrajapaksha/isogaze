# Layout and workflow wireframes

[Workspace and screen specifications](workspace.md) · [Interaction states and accessibility](interaction.md)

The default **Workstation** layout keeps the 3D viewport prominent, places the model tree and selected item's properties together on the left, keeps the right review drawer closed until requested, and shows time controls only for time-series data. Power-user docking presets (`Default 3-Column`, `Bottom Inspector`, `Compact Tabbed`) remain available via **Panels** or `[D]`.

```text
┌────────────────────────────────────────────────────────────────────────────┐
│ File ↩ ↪ | Set up · [Results] · Review | Slice Clip Streamlines Filters    │
│           | Field ▾  Surface+Edges ▾  View ▾ | Charts Evidence Panels ⌘K   │
├──────────────────┬─────────────────────────────────────────────────────────┤
│ Model   +Filter  │                                                         │
│  👁 model        │                                                         │
│  👁 Slice 1      │                      3D Viewport                        │
│                  │                 (with 3D slice/clip handle)             │
├──────────────────┤                                                         │
│ Selected item    │                                                         │
│  [Settings|Data] │                                                         │
│  Key results     │                                                         │
│  Parameters /    │                                    [Trust] [Legend bar] │
│  Color (swatches)│  Axes                                                   │
├──────────────────┴─────────────────────────────────────────────────────────┤
│ (Optional: Charts split below 3D Viewport; Evidence drawer on right)       │
├────────────────────────────────────────────────────────────────────────────┤
│ (Only for time series: Displayed time · Play/Step · Calibrated scrubber)   │
├────────────────────────────────────────────────────────────────────────────┤
│ Active file / job status                                         Tasks [J] │
└────────────────────────────────────────────────────────────────────────────┘
```

At constrained widths (`1024 × 700`), secondary toolbar actions fold into **Filters** and **View** menus so the top toolbar stays on a single row without wrapping or clipping.

## Engineering workflow

| Step | Visible controls and data | Done when |
| --- | --- | --- |
| Open | `File → Open…` (`Ctrl/Cmd+O`), drag/drop, or empty-state **Open…** button. | The model opens in **Results**, displays in 3D, and immediately lists **Key results** with units in Properties. |
| Inspect key answers | **Key results** in Properties (highest speed, pressure drop, peak stress/displacement). Click any row to mark its 3D location. | The 3D view marks the exact location and selects the matching field. |
| Cut or clip | Click **Slice** or **Clip** in the toolbar (or search in `Ctrl/Cmd+K`). Filter runs immediately with a sensible middle cut. | The cut appears on the first click, its settings sit below the tree, and dragging the 3D handle updates offset live (preview during drag, exact on release). |
| Color & compare | Choose a color map from Properties (each entry shows a painted gradient preview), adjust range/log/steps, or open **Charts** split below the 3D view. | Color settings never cover the 3D model; charts and 3D markers stay linked. |
| Review & export | Click the trust line or **Evidence** to open Verification/Comparison/Agent Review on the right, or switch to **Set up → Export**. | Provenance and verification status stay explicit and honest. |

## Keyboard and focus scenarios

- `Ctrl/Cmd+O` opens the dataset dialog; `Escape` dismisses it and restores focus to the initiating control.
- `Ctrl/Cmd+K` opens command search, which lists all filters (Slice, Clip, Contour, Threshold, Streamlines, Calculator, Derivatives, Cell/Point conversion, Integrate, Warp by Vector/Scalar, Probe) and workspace commands in plain words.
- `J` toggles the bottom Tasks & Diagnostics drawer; `D` cycles layout presets; `T` cycles Light/Dark/System themes; `R` fits view; `C` toggles perspective/orthographic; `P` picks the center cell; `Ctrl/Cmd+Z` and `Ctrl/Cmd+Shift+Z` undo/redo pipeline edits.
