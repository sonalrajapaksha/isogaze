# Dynamics, fatigue, hand calculations, and thermal mapping

[Case model](case-model.md) · [Capability registry](capabilities.md) · [Add an analysis](add-an-analysis.md)

This page documents the Phase 14 structural dynamics, fatigue, hand-calculation, and thermal-stress extensions.

## Structural dynamics

### Prestressed modes, rotating parts, and cyclic symmetry (`prestressed-modes`)

- **Prestressed modes**: a small-displacement `static` preload step followed by a `frequency` step. CalculiX runs `*STATIC` with `*STEP, NLGEOM` and then `*STEP, PERTURBATION` with `*FREQUENCY` so geometric (stress) stiffness modifies the natural frequencies.
- **Rotating parts**: a `centrifugal` body condition (`origin_m`, `axis`, `rad_s`) in the preload step applies `*DLOAD` `CENTRIF` for centrifugal stiffening. Setting `operating_speed_rad_s` on the `frequency` step checks separation from critical speeds (`prestressed.critical-speed-margin`, minimum 15% separation).
- **Cyclic symmetry**: setting `cyclic_symmetry` (`sectors`, `axis`, `origin_m`, `nodal_diameter`) on a `frequency` step ties `start_angle` and `end_angle` of a sector mesh with `*CYCLIC SYMMETRY MODEL` and `*SELECT CYCLIC SYMMETRY MODES`.
- **Known limits**: gyroscopic Coriolis coupling is omitted; prestress is linearised about the static equilibrium state.

### Transient response (`transient-response`)

- **Modal transient**: a `frequency` step followed by a `transient` step with `"method": "modal"`. CalculiX extracts mass-normalized mode shapes and modal stresses; Isogaze integrates modal coordinates in Rust (`isogaze_verify::analysis::dynamics::integrate_modal_transient`) with unconditional Newmark average acceleration and computes work-energy balance.
- **Direct transient**: a standalone `transient` step with `"method": "direct"` runs CalculiX `*DYNAMIC, DIRECT` with `*AMPLITUDE` load histories and optional Rayleigh damping (`rayleigh_alpha_per_s`, `rayleigh_beta_s`).
- **Checks**: `transient.time-step` (at least 10 steps per fundamental period), `transient.damping-source` (warns if damping has no source), `transient.energy-balance`, `transient.modes-cover-range`, and `transient.small-displacement`.

### Random vibration (`random-vibration`)

- A `frequency` step followed by a `random_vibration` step specifying base acceleration PSD `psd_points` (`frequency_hz`, `value_m2_s4_hz`), `direction`, `from_hz`, `to_hz`, and `damping_ratio`.
- Isogaze integrates the modal transfer functions over a resonance-clustered frequency grid in Rust (`modal_random_moments`), producing RMS displacement, RMS stress, spectral moments `(m0, m1, m2, m4)`, and 1-, 2-, and 3-sigma von Mises stress fields.
- **Checks**: `frequency.effective-mass`, `random.modes-cover-range`, `random.damping-source`, `random.psd-positive`, and `random.small-amplitude`.

### Response spectrum (`response-spectrum`)

- A `frequency` step followed by a `response_spectrum` step specifying `combination` (`srss` or `cqc`), `direction`, `damping_ratio`, and `spectrum_points` (`frequency_hz`, `acceleration_m_s2`).
- Isogaze computes modal responses in Rust and combines them using SRSS or Der Kiureghian's CQC modal correlation coefficient.
- **Checks**: `frequency.effective-mass`, `spectrum.modes-cover-range`, `spectrum.damping-source`, `spectrum.effective-mass-fraction` (at least 85% effective mass along excitation direction), and `spectrum.small-amplitude`.

## Fatigue (`fatigue-life` and `fatigue-advanced`)

- **Stress-life (`stress_life`)**: Basquin S-N law with mean-stress corrections (`none`, `goodman`, `gerber`, `swt`), optional rainflow counting (ASTM E1049 four-point algorithm) over `load_history` with Palmgren-Miner damage sum, surface finish (`surface_factor`) and size (`size_factor`) factors with required sources, and scatter (`scatter_log10_std` at `survival_probability`).
- **Strain-life (`strain_life`)**: Neuber notch correction (`stress_concentration_kt`) solved on the Ramberg-Osgood cyclic curve followed by Coffin-Manson-Basquin life inversion.
- **Multiaxial (`multiaxial_critical_plane`)**: hemisphere scan computing the Findley critical-plane parameter from the 3D stress tensor.
- **Welds (`weld_hot_spot`)**: hot-spot stress range evaluated against published IIW FAT classes (`weld_class_fat_mpa`, `weld_slope`, `weld_source`).
- **Vibration fatigue (`vibration_dirlik`, `vibration_narrow_band`)**: Dirlik (1985) and Bendat narrow-band damage from stress PSD spectral moments following `frequency` and `random_vibration`.
- **Outputs and refusal**: produces nodal `fatigue_life_cycles`, `fatigue_log10_life`, and `fatigue_damage` fields, reports life with scatter and the critical location, and refuses results when the stress peak sits on a singular corner or support edge (`fatigue.singular-corner`).

## Hand calculations

The pure-Rust module `isogaze_verify::hand_calc` provides closed-form engineering calculations for ten domains: `beam`, `plate`, `bolt`, `weld`, `shaft`, `bearing`, `spring`, `pressure_vessel`, `column`, and `contact_stress`.

- **CLI**: `isogaze hand-calc <request.json>` (or `isogaze hand-calc domains`).
- **Agent tool**: `hand_calculate`.
- **Output**: primary value with unit, intermediate steps with formulas, textbook source (without reproducing standard text), and explicit valid-range checks with warnings.
- **Automatic check on solves**: static and modal solves that fit a textbook beam geometry automatically emit `hand.estimate-comparison`, warning with an explanation when the solved value diverges from the hand estimate by more than 25%.

## Thermal stress extensions

- **Conservative temperature mapping**: `solid_analysis::thermal::map::map_temperature_conservative` and `map_dataset_temperature_to_mesh` map temperature fields from any thermal solve onto a structural mesh while conserving the volume-weighted mean temperature.
- **Transient-to-static thermal stress**: `transient_heat` followed by a small `static` step is supported by the CalculiX thermal-stress connector.
- **Reference temperature check**: `thermal.reference-temperature` fails if a stress-free reference temperature is below 100 K (catching degrees Celsius entered as Kelvin) and warns if the temperature swing exceeds 2000 K.
