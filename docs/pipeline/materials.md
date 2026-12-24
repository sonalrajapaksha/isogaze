# Materials library and provenance (MAT-01)

[Physics build-out](../product/full-platform/physics.md#materials) · [Architecture](../product/full-platform/architecture.md#1-product-model) · [Traceability](../quality/traceability.md)

Every material property and curve carries its source, license, condition, thickness range, temperature range, scatter, rank (`customer_measured`, `standard`, `supplier_sheet`, `estimate`), and valid operating range. Strength values used for claims are lower bounds (`is_lower_bound: true`).

## Built-in library and redistribution rights

Only data from public-domain U.S. Government publications (17 U.S.C. 105) ships inside Isogaze:

| ID | Material | Kind | Strength basis | Source |
| --- | --- | --- | --- | --- |
| `al-6061-t6` | Aluminum 6061-T6 | Solid | A-basis lower bound (241 MPa yield) | MIL-HDBK-5J (2003), Table 3.6.2.0(b1) & Figs. 3.6.2.1.1(a), 3.6.2.1.4(a) |
| `al-7075-t6` | Aluminum 7075-T6 | Solid | A-basis lower bound (455 MPa yield) | MIL-HDBK-5J (2003), Table 3.7.4.0(b) & Fig. 3.7.4.1.4(a) |
| `steel-4130-norm` | AISI 4130 Steel (Normalized) | Solid | S-basis minimum (483 MPa yield) | MIL-HDBK-5J (2003), Table 2.3.1.0(b1) |
| `steel-a36` | Structural Steel A36 | Solid | Specification minimum (250 MPa yield) | FHWA-NHI-15-044 / NIST Technical Note 1907 |
| `ss-304-annealed` | AISI 304 Stainless Steel (Annealed) | Solid | Specification minimum (205 MPa yield) | NIST Cryogenic Material Properties Database & MIL-HDBK-5J Ch. 2 |
| `ti-6al-4v-annealed` | Ti-6Al-4V (Annealed) | Solid | A-basis lower bound (827 MPa yield) | MIL-HDBK-5J (2003), Table 5.4.1.0(b) |
| `water-liquid` | Water (Liquid, 1 atm) | Fluid | N/A | NIST Chemistry WebBook (IAPWS-95 reference tables) |
| `air-dry-std` | Dry Air (1 atm) | Fluid | N/A | U.S. Standard Atmosphere (1976, NOAA-S/T 76-1562) & NIST |

Each solid includes a temperature-dependence curve for Young's modulus (and yield strength for 6061-T6) plus a lower-bound isotropic plasticity curve (`plasticity_true_stress_strain`) with its valid plastic-strain range. Each fluid includes temperature-dependence curves for density and kinematic viscosity.

## Case model integration

Version 3 cases store material values inline (scalars and curves) so solver input never depends on external library files and old projects reproduce identically after library updates. An optional `origin` block records the source record identifier, SHA-256 digest, operating temperature, part thickness, valid ranges (`temperature_k`, `thickness_m`, `plastic_strain`), `strength_pa`, and `strength_is_lower_bound`.

`isogaze_pipeline::materials::resolve_material` turns any built-in or customer `MaterialRecord` plus operating conditions into inline values and the `origin` block.

## Verification warning for out-of-range use

`isogaze_pipeline::materials::check_material_validity` produces check `material.valid-range`:

- Without an `origin` block, the verdict is `not-applicable` (never `pass`).
- With an `origin` block, operating temperature, solved temperature extrema, thickness, and maximum plastic strain are checked against `valid`, and strength values are checked for `strength_is_lower_bound` and peak von Mises stress. Any violation yields `warn` with the measured and valid bounds in `evidence`.

## CLI and desktop usage

- CLI:
  - `isogaze material list`
  - `isogaze material show <id-or-file>`
  - `isogaze material resolve <id-or-file> [--temperature-k <K>] [--thickness-m <m>]`
  - `isogaze material custom --id <id> --name <name> --source <text> --condition <text> --scatter <text> --rank <rank> --young-modulus-pa <Pa> --poisson-ratio <v> --density-kg-m3 <kg/m3> [--yield-strength-pa <Pa>] [--lower-bound] [--thickness-range-m <min,max>] --temperature-range-k <min,max> --out <file.json>`
- Desktop:
  - Open **Set up -> Materials** to browse built-in materials, enter operating temperature and thickness, inspect provenance, curves, and range warnings, or add custom customer-supplied material records.

## Known limits

- Custom material entry in the desktop form creates scalar solid records in the current session; curve editing and fluid custom entry use JSON files via the CLI.
- Full wiring of `check_material_validity` into the version 3 case verification pipeline completes once the version 3 case parser lands on `feat/phase-12`.
