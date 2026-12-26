use crate::GeneralCase;
use isogaze_verify::{CheckOutcome, Evidence, ReportCheck, Verdict};
use serde_json::json;

const SOLID_DENSITY_RANGE: [f64; 2] = [50.0, 23_000.0];
const FLUID_DENSITY_RANGE: [f64; 2] = [0.05, 14_000.0];
const YOUNG_MODULUS_RANGE: [f64; 2] = [1.0e6, 1.2e12];
const CONDUCTIVITY_RANGE: [f64; 2] = [0.015, 2_500.0];
const SPECIFIC_HEAT_RANGE: [f64; 2] = [100.0, 15_000.0];
const SOLID_DIFFUSIVITY_RANGE: [f64; 2] = [1.0e-8, 2.0e-3];
const EXPANSION_RANGE: [f64; 2] = [1.0e-7, 5.0e-4];
const LIQUID_KINEMATIC_VISCOSITY_RANGE: [f64; 2] = [1.0e-7, 1.0e-3];
const GAS_KINEMATIC_VISCOSITY_RANGE: [f64; 2] = [1.0e-6, 5.0e-4];
const YIELD_STRESS_RANGE: [f64; 2] = [1.0e5, 5.0e9];

fn evidence(quantity: &str, unit: &str, value: f64) -> Evidence {
    Evidence {
        quantity: quantity.into(),
        unit: unit.into(),
        value: value.is_finite().then_some(value),
    }
}

pub fn check_material_plausibility(case: &GeneralCase) -> ReportCheck {
    let mut warnings = Vec::new();
    let mut items = Vec::new();

    for material in case.materials() {
        let name = material.name.as_str();
        let is_fluid = material.fluid.is_some();

        if let Some(rho) = material.density_kg_m3 {
            let [lo, hi] = if is_fluid {
                FLUID_DENSITY_RANGE
            } else {
                SOLID_DENSITY_RANGE
            };
            items.push(evidence(&format!("{name}.density_kg_m3"), "kg/m^3", rho));
            if rho < lo || rho > hi {
                let hint = if !is_fluid && rho < lo {
                    "likely entered in g/cm^3, t/m^3, or t/mm^3 instead of kg/m^3"
                } else {
                    "outside the range of real engineering materials in kg/m^3"
                };
                warnings.push(format!(
                    "{name}.density_kg_m3 = {rho:.4} kg/m^3 is outside plausible range [{lo:.2}, {hi:.1}] kg/m^3 ({hint})"
                ));
            }
        }

        if let Some(elastic) = material.elastic {
            let [lo, hi] = YOUNG_MODULUS_RANGE;
            let e = elastic.young_modulus_pa;
            items.push(evidence(&format!("{name}.young_modulus_pa"), "Pa", e));
            if e < lo || e > hi {
                let hint = if e < lo {
                    "likely entered in MPa or GPa instead of Pa"
                } else {
                    "exceeds the stiffness of known engineering solids in Pa"
                };
                warnings.push(format!(
                    "{name}.young_modulus_pa = {e:.4e} Pa is outside plausible range [{lo:.2e}, {hi:.2e}] Pa ({hint})"
                ));
            }
        }

        if let Some(plastic) = &material.plastic
            && let Some(first) = plastic.curve.first()
        {
            let [lo, hi] = YIELD_STRESS_RANGE;
            let sy = first.true_stress_pa;
            items.push(evidence(&format!("{name}.yield_stress_pa"), "Pa", sy));
            if sy < lo || sy > hi {
                let hint = if sy < lo {
                    "likely entered in MPa instead of Pa"
                } else {
                    "exceeds the strength of known engineering solids in Pa"
                };
                warnings.push(format!(
                    "{name}.plastic.curve[0].true_stress_pa = {sy:.4e} Pa is outside plausible range [{lo:.2e}, {hi:.2e}] Pa ({hint})"
                ));
            }
        }

        if let Some(thermal) = material.thermal {
            let [lo, hi] = CONDUCTIVITY_RANGE;
            let k = thermal.conductivity_w_m_k;
            items.push(evidence(
                &format!("{name}.conductivity_w_m_k"),
                "W/(m*K)",
                k,
            ));
            if k < lo || k > hi {
                let hint = if k < lo {
                    "likely entered in kW/(m*K) or W/(mm*K) instead of W/(m*K)"
                } else {
                    "likely entered in mW/(m*K) instead of W/(m*K)"
                };
                warnings.push(format!(
                    "{name}.thermal.conductivity_w_m_k = {k:.4e} W/(m*K) is outside plausible range [{lo:.3e}, {hi:.3e}] W/(m*K) ({hint})"
                ));
            }

            if let Some(cp) = thermal.specific_heat_j_kg_k {
                let [cp_lo, cp_hi] = SPECIFIC_HEAT_RANGE;
                items.push(evidence(
                    &format!("{name}.specific_heat_j_kg_k"),
                    "J/(kg*K)",
                    cp,
                ));
                if cp < cp_lo || cp > cp_hi {
                    let hint = if cp < cp_lo {
                        "likely entered in kJ/(kg*K) instead of J/(kg*K)"
                    } else {
                        "outside the specific heat range of real materials in J/(kg*K)"
                    };
                    warnings.push(format!(
                        "{name}.thermal.specific_heat_j_kg_k = {cp:.4e} J/(kg*K) is outside plausible range [{cp_lo:.2e}, {cp_hi:.2e}] J/(kg*K) ({hint})"
                    ));
                }

                if !is_fluid
                    && let Some(rho) = material.density_kg_m3
                    && rho > 0.0
                    && cp > 0.0
                {
                    let alpha = k / (rho * cp);
                    let [a_lo, a_hi] = SOLID_DIFFUSIVITY_RANGE;
                    items.push(evidence(
                        &format!("{name}.thermal_diffusivity_m2_s"),
                        "m^2/s",
                        alpha,
                    ));
                    if alpha < a_lo || alpha > a_hi {
                        let hint = if alpha > a_hi {
                            "likely density in g/cm^3, specific heat in kJ/(kg*K), or conductivity in mW/(m*K)"
                        } else {
                            "likely conductivity in W/(mm*K) or kW/(m*K)"
                        };
                        warnings.push(format!(
                            "{name}.thermal_diffusivity = {alpha:.4e} m^2/s is outside plausible range [{a_lo:.2e}, {a_hi:.2e}] m^2/s ({hint})"
                        ));
                    }
                }
            }
        }

        if let Some(expansion) = material.expansion {
            let [lo, hi] = EXPANSION_RANGE;
            let a = expansion.coefficient_per_k;
            items.push(evidence(&format!("{name}.expansion_per_k"), "1/K", a));
            if a < lo || a > hi {
                let hint = if a > hi {
                    "likely entered in ppm/K (1e-6/K) without scaling to 1/K"
                } else {
                    "outside the thermal expansion range of real engineering solids in 1/K"
                };
                warnings.push(format!(
                    "{name}.expansion.coefficient_per_k = {a:.4e} 1/K is outside plausible range [{lo:.2e}, {hi:.2e}] 1/K ({hint})"
                ));
            }
        }

        if let Some(fluid) = material.fluid {
            let is_liquid = material.density_kg_m3.is_some_and(|rho| rho > 50.0);
            let [lo, hi] = if is_liquid {
                LIQUID_KINEMATIC_VISCOSITY_RANGE
            } else {
                GAS_KINEMATIC_VISCOSITY_RANGE
            };
            let nu = fluid.kinematic_viscosity_m2_s;
            items.push(evidence(
                &format!("{name}.kinematic_viscosity_m2_s"),
                "m^2/s",
                nu,
            ));
            if nu < lo || nu > hi {
                let hint = if is_liquid && nu > hi {
                    "likely dynamic viscosity mu (Pa*s) entered where kinematic viscosity nu = mu/rho (m^2/s) is required, or cSt instead of m^2/s"
                } else if nu > hi {
                    "likely entered in cSt (mm^2/s) instead of m^2/s"
                } else {
                    "below the kinematic viscosity of real engineering fluids in m^2/s"
                };
                warnings.push(format!(
                    "{name}.fluid.kinematic_viscosity_m2_s = {nu:.4e} m^2/s is outside plausible range [{lo:.2e}, {hi:.2e}] m^2/s ({hint})"
                ));
            }
        }
    }

    let (verdict, reason) = if warnings.is_empty() {
        (
            Verdict::Pass,
            "All material properties lie within wide physical ranges for real solids, liquids and gases.".into(),
        )
    } else {
        (Verdict::Warn, warnings.join("; "))
    };

    ReportCheck {
        id: "material.plausible".into(),
        version: 1,
        method: "Check each material property and thermal diffusivity against wide physical ranges for real solids, liquids and gases to flag unit mistakes".into(),
        thresholds: json!({
            "solid_density_kg_m3": SOLID_DENSITY_RANGE,
            "fluid_density_kg_m3": FLUID_DENSITY_RANGE,
            "young_modulus_pa": YOUNG_MODULUS_RANGE,
            "conductivity_w_m_k": CONDUCTIVITY_RANGE,
            "specific_heat_j_kg_k": SPECIFIC_HEAT_RANGE,
            "solid_diffusivity_m2_s": SOLID_DIFFUSIVITY_RANGE,
            "expansion_per_k": EXPANSION_RANGE,
            "liquid_kinematic_viscosity_m2_s": LIQUID_KINEMATIC_VISCOSITY_RANGE,
            "gas_kinematic_viscosity_m2_s": GAS_KINEMATIC_VISCOSITY_RANGE,
        }),
        outcome: CheckOutcome {
            verdict,
            reason,
            evidence: items,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf};

    fn capabilities_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/capabilities")
    }

    #[test]
    fn catches_unit_mistakes_with_value_range_and_likely_unit() {
        for (rel, expected_fragment) in [
            (
                "natural-frequencies/mistake-density-unit-mismatch/case.json",
                "g/cm^3",
            ),
            (
                "steady-conduction/mistake-conductivity-unit-mismatch/case.json",
                "mW/(m*K)",
            ),
            (
                "transient-conduction/mistake-diffusivity-unit-mismatch/case.json",
                "thermal_diffusivity",
            ),
            (
                "laminar-flow-general/mistake-rectangular-viscosity-units/case.json",
                "dynamic viscosity",
            ),
            (
                "laminar-flow-general/mistake-viscosity-dynamic-vs-kinematic/case.json",
                "dynamic viscosity",
            ),
        ] {
            let bytes = fs::read(capabilities_dir().join(rel)).expect("read fixture");
            let case = GeneralCase::parse(&bytes).expect("parse fixture");
            let check = check_material_plausibility(&case);
            assert_eq!(
                check.outcome.verdict,
                Verdict::Warn,
                "expected Warn for {rel}, got {:?}",
                check.outcome
            );
            assert!(
                check.outcome.reason.contains(expected_fragment),
                "expected {expected_fragment:?} in reason for {rel}, got {}",
                check.outcome.reason
            );
        }
    }

    #[test]
    fn synthetic_stiff_plates_trigger_a_material_warning() {
        let root = capabilities_dir();
        let mut checked = 0usize;
        for cap in fs::read_dir(&root).unwrap() {
            let cap_path = cap.unwrap().path();
            if !cap_path.is_dir() {
                continue;
            }
            for entry in fs::read_dir(&cap_path).unwrap() {
                let case_dir = entry.unwrap().path();
                if !case_dir.is_dir()
                    || case_dir
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("mistake-"))
                {
                    continue;
                }
                let case_file = case_dir.join("case.json");
                if !case_file.exists() {
                    continue;
                }
                let bytes = fs::read(&case_file).unwrap();
                let Ok(case) = GeneralCase::parse(&bytes) else {
                    continue;
                };
                let check = check_material_plausibility(&case);
                let expected = if case_file
                    .ends_with("bolted-joints/solid-bolt-between-stiff-plates/case.json")
                {
                    Verdict::Warn
                } else {
                    Verdict::Pass
                };
                assert_eq!(
                    check.outcome.verdict,
                    expected,
                    "false positive on {}: {}",
                    case_file.display(),
                    check.outcome.reason
                );
                checked += 1;
            }
        }
        assert!(
            checked >= 20,
            "expected to check >= 20 known fixtures, checked {checked}"
        );
    }
}
