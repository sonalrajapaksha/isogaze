# Materials library and provenance (MAT-01)

[Physics build-out](../product/full-platform/physics.md#materials) · [Architecture](../product/full-platform/architecture.md#1-product-model) · [Traceability](../quality/traceability.md)

Every material property and curve carries its source, license, condition, optional thickness range, temperature range, scatter, rank (`customer_measured`, `standard`, `supplier_sheet`, `estimate`), and valid operating range. Strength values used to support claims must be verified lower bounds (`is_lower_bound: true` with rank other than `estimate`). An `estimate` cannot be marked as a lower bound and always triggers a warning when used in `material.valid-range`.

## Plausibility checks

Version 3 analyses report `material.plausible` when a supplied property or derived thermal diffusivity falls outside broad engineering ranges. The warning gives the value, the range and the likely unit mix-up. Values inside the ranges still require source and operating-range checks.

## Built-in library, sources, and licenses

Each record states its own license and marks only values read from an opened primary source or computed from a published formula as `standard`. Every other property and curve (including all built-in yield/ultimate strengths and plasticity curves) is honestly marked `estimate` (`is_lower_bound: false`) and must not be used to support a strength claim without substituting verified lower-bound standard or customer-measured data.

No NIST Standard Reference Data (SRD / WebBook) is redistributed, because NIST claims copyright in SRD under the Standard Reference Data Act (15 U.S.C. 290e; see <https://www.nist.gov/open/license>).

| ID | Material | Kind | Verified (`standard`) properties | Unverified (`estimate`) properties | Record license |
| --- | --- | --- | --- | --- | --- |
| `al-6061-t6` | Aluminum 6061-T6 | Solid | `young_modulus_pa` (2–295 K, GPa→Pa, 1% fit error), `thermal_conductivity_w_mk` (4–300 K, 0.5% fit error), `specific_heat_j_kgk` (4–300 K, 5% fit error) from NIST Cryogenic Materials (<https://trc.nist.gov/cryogenics/materials/6061%20Aluminum/6061_T6Aluminum_rev.htm>) | `poisson_ratio`, `density_kg_m3`, `yield_strength_pa`, `ultimate_strength_pa`, `thermal_expansion_1_k`, `plasticity_true_stress_strain` | NIST non-SRD work (17 U.S.C. 105, not subject to copyright in the U.S.; foreign copyright may apply; <https://www.nist.gov/open/license>) |
| `ss-304-annealed` | AISI 304 Stainless Steel (Annealed) | Solid | `young_modulus_pa` (57–293 K, GPa→Pa, 1% fit error), `thermal_conductivity_w_mk` (4–300 K, 2% fit error), `specific_heat_j_kgk` (4–300 K, 5% fit error) from NIST Cryogenic Materials (<https://trc.nist.gov/cryogenics/materials/304Stainless/304Stainless_rev.htm>) | `poisson_ratio`, `density_kg_m3`, `yield_strength_pa`, `ultimate_strength_pa`, `thermal_expansion_1_k`, `plasticity_true_stress_strain` | NIST non-SRD work (17 U.S.C. 105, not subject to copyright in the U.S.; foreign copyright may apply; <https://www.nist.gov/open/license>) |
| `ti-6al-4v-annealed` | Ti-6Al-4V (Annealed) | Solid | `thermal_conductivity_w_mk` (23–300 K, 2% fit error) from NIST Cryogenic Materials (<https://trc.nist.gov/cryogenics/materials/Ti6Al4V/Ti6Al4V_rev.htm>) | `young_modulus_pa`, `poisson_ratio`, `density_kg_m3`, `yield_strength_pa`, `ultimate_strength_pa`, `specific_heat_j_kgk`, `thermal_expansion_1_k`, `plasticity_true_stress_strain` | NIST non-SRD work (17 U.S.C. 105, not subject to copyright in the U.S.; foreign copyright may apply; <https://www.nist.gov/open/license>) |
| `al-7075-t6` | Aluminum 7075-T6 | Solid | None | All properties and plasticity curve | No third-party copyrighted data (unverified typical estimates only) |
| `steel-4130-norm` | AISI 4130 Steel (Normalized) | Solid | None | All properties and plasticity curve | No third-party copyrighted data (unverified typical estimates only) |
| `steel-a36` | Structural Steel A36 | Solid | None | All properties and plasticity curve | No third-party copyrighted data (unverified typical estimates only) |
| `water-liquid` | Water (Liquid, 1 atm) | Fluid | `density_kg_m3` and `density_vs_temperature` (273.15–313.15 K, 0–40 °C) computed in code from CIPM formula, Tanaka et al., *Metrologia* 38(4):301–309 (2001) (<https://doi.org/10.1088/0026-1394/38/4/3>) | `kinematic_viscosity_m2_s`, `dynamic_viscosity_pa_s`, `thermal_conductivity_w_mk`, `specific_heat_j_kgk`, `thermal_expansion_1_k` | Density computed from published mathematical formula; other values are unverified typical estimates with no third-party copyrighted data |
| `air-dry-std` | Dry Air (1 atm) | Fluid | `density_kg_m3`, `dynamic_viscosity_pa_s`, `kinematic_viscosity_m2_s`, `thermal_expansion_1_k`, and temperature curves (223.15–473.15 K) computed in code from U.S. Standard Atmosphere, 1976 (NASA-TM-X-74335 / NOAA-S/T 76-1562, <https://ntrs.nasa.gov/citations/19770009539>) ideal gas law and Sutherland's law | `thermal_conductivity_w_mk`, `specific_heat_j_kgk` | U.S. Government work (17 U.S.C. 105, NASA-TM-X-74335 / NOAA-S/T 76-1562); typical estimates carry no third-party copyrighted data |

Liquid water viscosity, thermal conductivity, specific heat and thermal expansion have estimates only at 293.15 K. Dry air also has a single temperature for conductivity, specific heat and expansion. Resolving either record at another temperature warns that the whole record is outside its valid range. Dry air dynamic viscosity uses the product of the interpolated density and kinematic viscosity at the requested temperature.

## Case model integration

Version 3 cases store material values inline (scalars and curves) so solver input never depends on external library files and old projects reproduce identically after library updates. An optional `origin` block records the source record identifier, SHA-256 digest, operating temperature, part thickness, valid ranges (`temperature_k`, `thickness_m`, `plastic_strain`), `strength_pa`, and `strength_is_lower_bound`.

`isogaze_pipeline::materials::resolve_material` turns any built-in or customer `MaterialRecord` plus operating conditions into inline values and the `origin` block.

## Verification warning for out-of-range or estimate use

`isogaze_pipeline::materials::check_material_validity` produces check `material.valid-range`:

- Without an `origin` block, the verdict is `not-applicable` (never `pass`).
- With an `origin` block, operating temperature, solved temperature extrema, thickness, and maximum plastic strain are checked against `valid`. If `strength_pa` is present and `strength_is_lower_bound != Some(true)` (which includes all `estimate` strengths), or if peak von Mises stress exceeds `strength_pa`, the verdict is `warn` with measured and valid bounds in `evidence`.

## CLI and desktop usage

- CLI:
  - `isogaze material list`
  - `isogaze material show <id-or-file>`
  - `isogaze material resolve <id-or-file> [--temperature-k <K>] [--thickness-m <m>]`
  - `isogaze material fit <test-data.json>`
  - `isogaze material import <model.inp|model.cdb>`
  - `isogaze material custom --id <id> --name <name> --source <text> --condition <text> --scatter <text> --rank <rank> --young-modulus-pa <Pa> --poisson-ratio <v> --density-kg-m3 <kg/m3> [--yield-strength-pa <Pa>] [--lower-bound] [--thickness-range-m <min,max>] --temperature-range-k <min,max> --out <file.json>`
- Desktop:
  - Open **Set up -> Materials** to browse built-in materials, enter operating temperature and thickness, inspect provenance, curves, and range/estimate warnings, add custom customer-supplied material records, or open **Fit law from test data** to fit hyperelastic, creep, or plasticity laws from tension, biaxial, shear, creep, or cyclic tables with engineering-to-true conversion, Drucker stability checks, and an overlaid data/fit chart.

## Phase 14 material laws, test-data fitting, and model import

- **Version 3 material laws:** `elastic_temperature`, `orthotropic` (with body `orientation`), `anisotropic` (21-constant symmetric stiffness checked for positive-definiteness via Cholesky decomposition), `creep` (Norton-Bailey in `visco` steps), `rate_dependent` (Cowper-Symonds power law), `hyperelastic` (Neo-Hooke, Mooney-Rivlin, Yeoh, Ogden, Arruda-Boyce), `hyperfoam`, `viscoelastic` (Prony relaxation), `plastic` with `combined` cyclic hardening (`cyclic_hardening`), and `user_law` (`calculix_umat` or `mfront`, compiled only inside the solver container).
- **Nearly incompressible elements:** Nearly incompressible hyperelastic materials on `C3D10` tetrahedra are refused in plain words in favor of reduced-integration hexahedra (`hexahedron20` / `C3D20R`) to prevent volumetric locking.
- **Test-data fitting (`isogaze_pipeline::materials::fit`):** Fits tension, equibiaxial, shear, creep, and cyclic tables to Neo-Hooke, Mooney-Rivlin, Yeoh, Ogden (N=1), Arruda-Boyce, Norton creep, or plasticity laws. Engineering stress-strain curves with necking peaks are automatically detected and converted to true stress and logarithmic strain. Each fit returns fitted constants, RMS/relative error, $R^2$, valid range, a Drucker/monotonicity stability check, and chartable `measured_series` / `fitted_series`. Queries outside the measured range warn or refuse via `OutOfRangePolicy`.
- **Abaqus `.inp` and Ansys `.cdb` import (`isogaze_pipeline::materials::import_model`):** Imports nodes, elements, sets, materials, sections, contacts, loads, boundaries, and steps into a version 3 case preview. Every keyword line is either imported or recorded in `report.unsupported_keywords` with its 1-based line number so zero keywords are dropped silently. Benchmark B27 uses 60 licensed models (48 CalculiX 2.23 `.inp` under GPL-2.0-or-later and 12 Ansys `pymapdl-reader` `.cdb` under MIT; 8.42 MB total; fixed split seed `20261427` into 40 visible models in `fixtures/b27/` and 20 held-out models).

## Known limits

- Built-in strength values and plasticity curves are `estimate` entries until verified against licensed or open primary standard tables; engineers making strength claims must enter verified lower-bound standard or customer-measured values.
- Custom material entry in the desktop form creates scalar solid records in the current session; curve editing and fluid custom entry use JSON files via the CLI.
- `check_general_case_materials` is wired into `Statics::checks`; future analysis connectors call the same function to emit `material.valid-range`. It compares each strength only with the peak stress of the bodies that use that material. A mesh point that two bodies share holds the mean stress of both, so its value counts for both bodies.
- Stock `ale10tech/calculix-core` 2.23 includes `gcc` and `gfortran` inside the container, but its `ccx` binary was compiled without `CALCULIX_EXTERNAL_BEHAVIOURS_SUPPORT` (`dlopen`), so arbitrary dynamically loaded UMAT shared libraries require a `dlopen`-enabled CalculiX build or Code_Aster with MFront.
- The CalculiX connector refuses Prony relaxation because linear Norton creep loses the equilibrium modulus.

## Solver limits and reference cases

See the [structural import guide](structural-import.md) for keyword coverage and material assignments.

The CalculiX 2.23 one-element bar with 200 GPa stiffness, 200 MPa yield stress and 20 GPa hardening reverses yield during unloading. At an axial strain of 0.005 the first plastic strain is 0.004 / 1.1. At zero total strain the reversed yield condition gives −200 / 1.1 MPa. Reloading reaches (200 + 20,000 × 0.005) / 1.1 MPa. A constant cyclic yield radius gives the same result as kinematic hardening. These are first-cycle small-strain limits. The finite-deformation solver tracks the reversal with logarithmic strain, so the fixtures retain the original limits and tolerance. The small-displacement solver gave increment-dependent reverse stress on one brick.

The Norton connector uses MPa for homogeneous elastic creep models to avoid loss of precision in the constitutive iteration. With seconds and metres unchanged, E and tractions divide by 10⁶ and A multiplies by 10^(6n). Reported stresses and forces return to SI. The initial time step resolves the integrable singularity for a negative time exponent. A constant stress gives creep strain A σ^n t^(m+1)/(m+1). A cylinder redistributes stress during creep, so its steady-state estimate alone cannot certify the transient.

CalculiX expects Poisson ratios after the foam shear and power pairs. A single term with weight μ is represented by two terms with weights μ/2, identical powers and identical Poisson ratios. The stored 2.23 executable exited 255 when a single term was used with free lateral contraction. The two-term sum has the same strain energy.

The bonded cube has shape factor 0.25 and 10% compression. Its end stress includes free-edge effects. A thin-layer estimate cannot supply an exact end-face mean or establish the mesh order. The recorded mesh failure stays open.

The stored Code_Aster distribution lacks a compiler for custom MFront laws. The CalculiX image lacks dynamic user material loading. The refusal checks only establish detection of unsupported requests. Prony relaxation needs a history-dependent constitutive update with an equilibrium spring.
