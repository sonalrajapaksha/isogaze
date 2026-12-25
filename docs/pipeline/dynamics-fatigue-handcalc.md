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

## Numerical cross-checks

The rainflow regression uses the published A–P reversal sequence in the [MathWorks rainflow worked example](https://www.mathworks.com/help/signal/ref/rainflow.html). It checks range, signed mean and multiplicity for all nine groups, including the residual half cycles.

The following are independent substitutions into published equations. The input numbers are local examples.

- Neuber’s rule, H. Neuber, *Theory of Stress Concentration for Shear-Strained Prismatical Bodies With Arbitrary Nonlinear Stress-Strain Law* (1961). For 200 MPa nominal amplitude, elastic concentration 2 and E of 200 GPa, local stress times local strain must equal 800 kJ/m³. The second equation uses cyclic Ramberg–Osgood with K′ of 1 GPa and n′ of 0.2.
- Modified Goodman, Shigley’s *Mechanical Engineering Design*, fatigue chapter. A 120 MPa amplitude and 150 MPa tensile mean at 600 MPa ultimate strength give 120/(1−150/600) = 160 MPa. The input is half the range.
- [Dirlik and Benasciutti, 2021](https://www.mdpi.com/2075-4701/11/9/1333). Two equal lines with area 0.5 Pa² at 1 and 3 Hz give moments (1, 2, 5, 41) in powers of Hz. The peak rate is √(41/5) per second. Integrating the third moment of the range density for one second with C = 1 Pa³·cycle gives damage 56.6833234150. The normalized variable is range divided by twice RMS. Angular frequency moments would require dividing the peak rate by 2π.
- Wilson, Der Kiureghian and Bayo, *A replacement for the SRSS method in seismic analysis* (1981). At 10 and 8 Hz with 5% damping, the equal-damping CQC correlation is 0.165634665. Responses of 3 and ±4 give a combined squared response of 25 ± 24ρ.

## Transient work

Modal work uses the displacement increment and the mean generalized force over each interval. For average-acceleration Newmark the damping work uses the square of the mean velocity. Each mass-normalized mode is checked at every stored time so one modal error cannot cancel another. For a single undamped directly integrated solid with fixed supports and applied nodal forces, the external work from the displacement frames is compared with the sum of [CalculiX element energy totals](https://stuff.mit.edu/afs/athena.mit.edu/software/calculix_v2.7/CalculiX/ccx_2.7/doc/ccx/node197.html). The direct check excludes base motion and distributed pressure.

## Mesh decisions and units

For built blocks and annular sectors, fatigue re-solves the same history with half the spacing in each parametric direction. The comparison samples the sharp support edge on both meshes, including when the solver places the global stress maximum one row of nodes away. The local length is the element span at the stress peak. A rise larger than rounding of the two six-significant-digit stress fields refuses the life at that edge. Two samples can show a lack of convergence but cannot prove a mathematical singularity. A local radius and an independently resolved stress are the appropriate next checks. The two rounded-rim references have different inner radii and use uniform axial extension. The check does not construct a refined companion for an imported tetrahedral mesh.

The prestressed strip mesh study measures ratios of successive frequency differences. A Rayleigh–Ritz beam prediction has shear and end-restraint error independent of mesh spacing. Keeping the same transverse grid while halving axial pitch can obscure the apparent order. The three meshes scale radial, transverse and thickness counts together and retain the original order and frequency tolerances.

The rotating steel example also admits a direct calculation independent of the solver. For the first fixed-free Euler–Bernoulli shape φ at βL = 1.8751040687, the centrifugal axial load is ρAΩ²(L²−x²)/2. Integrating the geometric stiffness with this mode gives the Southwell coefficient ∫(1−s²)φ′² ds/(2∫φ² ds) = 1.19333638 on the unit interval. With E = 200 GPa, density 7850 kg/m³, thickness 10 mm, length 1 m and speed 50 rad/s the first-order estimate is 11.91862 Hz. The approximation neglects gyroscopic coupling and variation of the mode shape with speed. The centrifugal deck takes Ω², a point in metres, and the unit axis direction. The cyclic model instead takes two points on the axis. On the dependent sector boundary, a tied node inherits the independent side support through the constraint equation.

The [SAE 4340 notch example](https://blog.vibrationdata.com/2026/07/08/low-cycle-fatigue-strain-method/) supplies a second Neuber test. With the rounded cyclic strength coefficient 2050 MPa and exponent 0.15, the expected response is about 768 MPa and strain amplitude 0.00527. The test converts all stress inputs to Pa before solving.
