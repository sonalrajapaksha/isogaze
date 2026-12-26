# Phase 15 status

[Phase 15 plan](../../plans/15-fluids-and-heat.md) · [Physics build-out](full-platform/physics.md#fluids-and-heat) · [Capability matrix](full-platform/capability-matrix.md#fluids) · [Evidence rules](full-platform/evidence.md#capability-levels) · [Traceability](../quality/traceability.md)

## Result

**Phase 15 is open and none of its exit conditions are met.** Existing public evidence covers five registered capabilities carried over from Phases 12–14: three Phase 15 matrix rows stand at Level 2 within narrow tested ranges, one stands at Level 1, and ten remain at Level 0. No row is at Level 3, SU2 is not connected, and the [flat plate](../pipeline/flat-plate.md) passed on two meshes while the backward step failed and the airfoil failed to converge.

| Exit condition | State | Public evidence |
| --- | --- | --- |
| Every Phase 15 flow and heat row at Level 2 (14 rows) | Not met: 3 at Level 2, 1 at Level 1, 10 at Level 0 | [Heat](full-platform/capability-matrix.md#heat) · [Fluids](full-platform/capability-matrix.md#fluids) |
| Turbulence, heat transfer, and rotating flow at Level 3 | Not met: 0 rows at Level 3 | [Capability levels](full-platform/evidence.md#capability-levels) · [Capability matrix](full-platform/capability-matrix.md) |
| Enclosure and pump agree with published or measured data within declared uncertainty | Not met: no flow or thermal validation data; both remain structurally unqualified on two meshes | [Products](../../fixtures/products/README.md) · [Phase 13 status](phase-13-status.md) · [Phase 14 status](phase-14-status.md) |
| B19 and B21 pass for flow | Not met: no public flow B19 or B21 measurements | [Benchmark gates](../quality/benchmarks.md) · [Traceability](../quality/traceability.md) |
| Stop-gate: flat plate, backward step, and airfoil inside tolerances before adding models | Not met: the laminar flat plate passed. The backward step converged on retry but missed reattachment | [Phase 15 plan](../../plans/15-fluids-and-heat.md) · [Blasius helper](../../crates/isogaze-core/src/flow/flat_plate.rs) |

Level 4 comparisons against Fluent are deferred by the plan until a comparison licence exists.

## Steps of the plan

| Step | State | Limits and evidence |
| --- | --- | --- |
| 1. Laminar flow in any closed volume with several inlets, outlets, and fans | Partial | `laminar-flow-general` is Level 2 for pressure drop in straight rectangular ducts with a developed inlet; crosses, annuli, translating/rotating walls, and wedge pipes have single cases only; no fan boundary model is proven. [Flow notes](../pipeline/phase12-flow.md) |
| 2. Steady turbulence with checked wall spacing | Not started | `Steady turbulence (RANS)` is Level 0; OpenFOAM catalog programs cover `simpleFoam` and `buoyantBoussinesqSimpleFoam` only. [Engine catalog](../../engines/catalog.json) |
| 3. Heat in fluids and solids together, natural convection, and radiation | Partial | Solid `steady-conduction` and `transient-conduction` (CalculiX 2.23) and Boussinesq `natural-convection` (OpenFOAM 2412, square air cavities, Ra 10³–10⁶) are Level 2. Conjugate fluid-solid heat transfer, electronics cooling, and surface radiation/phase change are Level 0 (only a 600 K radiation review screen exists in thermal verification). [Thermal notes](../pipeline/thermal.md) · [Flow notes](../pipeline/phase12-flow.md) |
| 4. SU2 as second route and compressible flow | Not started | SU2 is absent from the engine catalog, verified builds, and solver crates; `Compressible, up to supersonic` is Level 0. [Engine catalog](../../engines/catalog.json) · [Verified builds](../../engines/verified-builds.json) |
| 5. Rotating frames, then moving meshes, for fans and pumps | Not started | Only a laminar rotating-wall Couette case exists (`rotating-annular-couette`); `Rotating machinery` is Level 0. [General flow ledger](../../fixtures/capabilities/laminar-flow-general/evidence.json) |
| 6. Transient turbulence with averages that carry an uncertainty | Not started | `Transient turbulence (DES, LES)` is Level 0. [Fluids matrix](full-platform/capability-matrix.md#fluids) |
| 7. Free surfaces and porous media | Not started | `Free surfaces` and `Porous media and filters` are Level 0. [Fluids matrix](full-platform/capability-matrix.md#fluids) |
| 8. Model selection from flow numbers, weakness warnings, and refusal | Partial | Laminar Re < 2000 and Boussinesq βΔT ≤ 0.1 refusals and wall-resolution/settling checks exist for laminar flow and natural convection; no regime selector spans turbulent, compressible, rotating, or multiphase models. [Capability registry](../pipeline/capabilities.md) |

## Capability matrix status

| Matrix row | Domain | Matrix level | First / second route | Public registry evidence |
| --- | --- | :---: | --- | --- |
| Conduction, steady and transient | Heat | 2 | CalculiX / Code_Aster | [steady-conduction](../../fixtures/capabilities/steady-conduction/evidence.json) · [transient-conduction](../../fixtures/capabilities/transient-conduction/evidence.json) |
| Surface radiation and phase change | Heat | 0 | OpenFOAM / CalculiX (radiation only) | None |
| Fluid and solid together | Heat | 0 | OpenFOAM / SU2 | None |
| Electronics cooling, with fans and boards | Heat | 0 | OpenFOAM / SU2 (CHT only) | None |
| Laminar flow in ducts | Fluids | 1 | OpenFOAM / SU2 | [laminar-duct-flow](../../fixtures/capabilities/laminar-duct-flow/evidence.json) |
| Laminar flow, general inlets and outlets | Fluids | 2 | OpenFOAM / SU2 | [laminar-flow-general](../../fixtures/capabilities/laminar-flow-general/evidence.json) |
| Steady turbulence (RANS) | Fluids | 0 | OpenFOAM / SU2 | None |
| Laminar to turbulent transition | Fluids | 0 | SU2 / OpenFOAM | None |
| Transient turbulence (DES, LES) | Fluids | 0 | OpenFOAM / SU2 | None |
| Compressible, up to supersonic | Fluids | 0 | SU2 / OpenFOAM | None |
| Natural convection | Fluids | 2 | OpenFOAM / SU2 | [natural-convection](../../fixtures/capabilities/natural-convection/evidence.json) |
| Rotating machinery | Fluids | 0 | OpenFOAM / SU2 | None |
| Free surfaces | Fluids | 0 | OpenFOAM / Own engine | None |
| Porous media and filters | Fluids | 0 | OpenFOAM / Bridge | None |

## Public capability ledgers

The counts below summarize public (`known`) entries in the committed `evidence.json` ledgers. Held-out suites are not inspected here.

| Capability | Engine | Level | Public reference cases | Studies | Public seeded mistakes | Recorded limits |
| --- | --- | :---: | --- | --- | --- | --- |
| [steady-conduction](../../fixtures/capabilities/steady-conduction/evidence.json) | CalculiX 2.23 | 2 | 6 passing | 2 mesh studies (`hollow-cylinder-radial`, `hollow-sphere-convection`) | 6 / 6 found | Quadratic hexahedra; temperature and heat flow proven, heat flux not proven |
| [transient-conduction](../../fixtures/capabilities/transient-conduction/evidence.json) | CalculiX 2.23 | 2 | 7 passing | 2 mesh studies (`cold-faces-step`, `slab-step-surface-temperature-steel`), 1 time study (`cold-faces-step`) | 6 / 6 found | Quadratic hexahedra; temperature proven, heat flux not proven |
| [laminar-duct-flow](../../fixtures/capabilities/laminar-duct-flow/evidence.json) | OpenFOAM 2412 | 1 | 9 recorded (`square-duct` misses 1% tolerance at 1.20%; 2 tetrahedral pipes marked `not_comparable`) | 3 mesh studies (both swept-prism studies fail to show second-order convergence) | 4 / 4 found | Demoted to Level 1 in the 24 December 2026 audit |
| [laminar-flow-general](../../fixtures/capabilities/laminar-flow-general/evidence.json) | OpenFOAM 2412 | 2 | 10 passing (5 developed rectangular ducts, 1 wedge pipe, 4 `not_comparable` shapes) | 2 mesh studies (`circular-pipe-water`, `developed-rectangular-duct-aspect2`) | 7 / 7 found | Level 2 covers straight rectangular ducts with a developed inlet and stationary walls; suite ran with a 300 s per-solve allowance ([Phase 14 status](phase-14-status.md)) |
| [natural-convection](../../fixtures/capabilities/natural-convection/evidence.json) | OpenFOAM 2412 | 2 | 7 passing, 2 failing (`tall-vertical-slot-air-conduction-regime`, `tall-vertical-slot-water-pr7`) | 2 mesh studies (`de-vahl-davis-cavity-ra1e3`, `de-vahl-davis-cavity-ra1e4`) | 7 / 7 found | Level 2 covers mean Nusselt number in square air cavities at Ra 10³–10⁶; tall slots and water (Pr = 7) fail outside that range |

## Engine store and secondary routes

- **OpenFOAM 2412** (`opencfd/openfoam-dev@sha256:2b206bc51fd428996d0ebbe67d751cc8f7e8d86aa431a62e6b409a40a5f38483`) is verified on `linux-aarch64` in [verified-builds.json](../../engines/verified-builds.json) for `blockMesh`, `checkMesh`, `simpleFoam`, `buoyantBoussinesqSimpleFoam`, `foamListTimes`, `foamDictionary`, and `foamToVTK`. [Phase 14 status](phase-14-status.md) records that an OpenFOAM source rebuild requires 23 GB free against 17 GB available on the host.
- **CalculiX 2.23** (`ale10tech/calculix-core@sha256:cb7a2dfb40482a322f6ebc38750a2e03c9487933149c7385de0efdda86eef370`) is verified on `macos-aarch64` and `linux-aarch64` in [verified-builds.json](../../engines/verified-builds.json).
- **Elmer 9.0** is verified on `linux-aarch64` in [verified-builds.json](../../engines/verified-builds.json) for `steady-conduction-slab`, `project-conduction`, and `project-duct`.
- **Code_Aster 18.2.1** is listed in [catalog.json](../../engines/catalog.json) but has no entry in [verified-builds.json](../../engines/verified-builds.json); [Phase 14 status](phase-14-status.md) notes repeated memory refusals blocked comparisons.
- **SU2** is not present in [catalog.json](../../engines/catalog.json) or [verified-builds.json](../../engines/verified-builds.json).

## Uncommitted Phase 15 work in this checkout

- [crates/isogaze-core/src/flow/flat_plate.rs](../../crates/isogaze-core/src/flow/flat_plate.rs) adds `verify_flat_plate`, a pure Blasius local skin-friction comparison (`0.664 / sqrt(Re_x)`) with unit tests. It is not connected to a solver run, capability fixture, or the backward-step and airfoil stop-gate benchmarks.

## Exact current gates

### Repository CI and local CI gates

- **Specification and workflow checks** ([ci.yml](../../.github/workflows/ci.yml), job `specification`; [local_ci.py](../../tools/local_ci.py)):
  - `python3 tools/check_specs.py` (verifies Markdown links, anchors, phase index, requirement/benchmark traceability, and reachability from `README.md`; note that this report must be linked from `README.md` or `docs/README.md` for `check_specs.py` to pass)
  - `python3 -m unittest discover -s tools`
  - `python3 fixtures/agent-exam/test_runner.py`
  - `go run github.com/rhysd/actionlint/cmd/actionlint@v1.7.12`
  - Pinned Rust toolchain check (`Cargo.lock`, exact semver in `rust-toolchain.toml`, `rustfmt` and `clippy` components)
- **Rust checks** ([ci.yml](../../.github/workflows/ci.yml), job `rust` on `ubuntu-24.04`, `macos-15`, `windows-2025`; [local_ci.py](../../tools/local_ci.py)):
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets --locked -- -D warnings` (plus `--target x86_64-pc-windows-msvc` in `local_ci.py`)
  - `cargo test --workspace --locked --no-fail-fast`
  - `cargo build --workspace --locked`
  - Windows DX12 software graphics picture and desktop smoke check on `windows-2025`
- **Live external tool checks** ([ci.yml](../../.github/workflows/ci.yml), job `live` on `ubuntu-24.04` with `ISOGAZE_REQUIRE_TEST_TOOLS=1` and pinned OpenFOAM, CalculiX, and DOLFINx images):
  - `cargo test -p isogaze-pipeline --locked --no-fail-fast --test connectors --test dual_mesh`
  - `cargo test -p isogaze-pipeline --locked --lib -- gmsh`
  - Geometry service rebuild and `cad::`, `draft_shapes`, `draft_attacks`, `regions`, and `phase13_geometry` tests
  - `cargo test -p isogaze-pipeline --locked --test external_mesh -- swept_pipe_error rotated_ step_cantilever`
  - `cargo test -p isogaze-pipeline --locked --test held_out -- deep_beam`
  - `cargo test -p isogaze --locked --test phase07_mesh`
  - `cargo test -p isogaze --locked --test phase07_pipeline -- a_change_reruns`
- Neither [ci.yml](../../.github/workflows/ci.yml) nor [local_ci.py](../../tools/local_ci.py) currently enforces Phase 15 turbulence, conjugate heat transfer, radiation, SU2/compressible, rotating-frame, transient-turbulence, free-surface, porous-media, or flat-plate/backward-step/airfoil solver gates.

### Phase 15 exit gates

- **Capability registry Level 2** ([capabilities.md](../pipeline/capabilities.md#how-the-level-is-found)): per analysis kind, at least five passing reference cases confirming the same quantity type, a mesh study (plus a time study for transient problems) meeting `expected_order - order_tolerance`, zero failing reference cases inside the range, and at least three seeded mistakes found with zero missed.
- **Capability Level 3** ([evidence.md](full-platform/evidence.md#capability-levels)): at least two published experiments within stated uncertainty with settings fixed before comparison, required for turbulence, heat transfer, and rotating flow.
- **Stop-gate** ([15-fluids-and-heat.md](../../plans/15-fluids-and-heat.md)): flat plate, backward step, and airfoil must pass inside their declared tolerances before adding further models.
- **Product validation** ([15-fluids-and-heat.md](../../plans/15-fluids-and-heat.md)): enclosure and pump results must agree with published or measured data within declared uncertainty.
- **Benchmark gates B19 and B21 for flow** ([benchmarks.md](../quality/benchmarks.md)):
  - **B19**: at least 8 outside engineers with ≥3 years in the reference tool, 10 fixed flow tasks, order balanced, independent blind judging; target ≥10× hands-on speedup, failure <3×.
  - **B21**: at least 60 finished flow analyses with one seeded mistake each and 60 clean analyses; all critical mistakes found, ≥90% of the rest, and false alarms in ≤10% of clean cases.

## Backward step trial

The baseline OpenFOAM 2412 run produced a reattachment distance of 6.399 step heights against 6.26 ± 0.10. The initial pressure residual at the last iteration was 0.04776 against a limit of 0.00001. The inlet table lacks a traceable measurement source, so this trial cannot qualify the model even if later runs converge.

The second trial used an analytical one-seventh power inlet profile. It converged after 6,000 iterations and gave 6.487 step heights, outside the upper bound of 6.36. An analytical inlet does not reproduce a measured profile.

## Airfoil trial

The initial NACA 0012 grid exceeded the aspect ratio limit. With 220 wake and 220 normal cells per block and an expansion ratio of 800 the mesh passed. Local continuity error exceeded 10²⁴ during the solve, so the coordinator stopped the run. No coefficients from the diverging solution count as evidence.

The stabilized retry at 10° completed 2,000 iterations. Its drag coefficient was 0.08786 against 0.012445 ± 0.000085. The coefficients failed the settling check and the residuals failed convergence. The reference is a comparison between codes. It provides no experimental qualification.
