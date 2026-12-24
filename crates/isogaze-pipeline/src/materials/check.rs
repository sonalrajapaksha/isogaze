use super::{MaterialOrigin, MaterialValidRanges};
use crate::{GeneralCase, general::Material};
use isogaze_verify::{CheckOutcome, Evidence, ReportCheck, Verdict};
use serde_json::json;
use std::collections::BTreeMap;

pub fn check_general_case_materials(
    case: &GeneralCase,
    observed_temperature_k: Option<[f64; 2]>,
    max_plastic_strain: Option<f64>,
    max_von_mises_pa: &BTreeMap<String, f64>,
) -> ReportCheck {
    let stress_in = |material: &Material| {
        case.bodies()
            .iter()
            .filter(|body| body.material == material.name)
            .filter_map(|body| max_von_mises_pa.get(body.name.as_str()).copied())
            .reduce(f64::max)
    };
    let mut origins: Vec<(MaterialOrigin, Option<f64>)> = case
        .materials()
        .iter()
        .filter_map(|m| Some((m.origin.as_ref()?, stress_in(m))))
        .map(|(o, stress_pa)| {
            (
                MaterialOrigin {
                    record: o.record.clone(),
                    record_digest: o.record_digest.clone(),
                    operating_temperature_k: o.operating_temperature_k,
                    thickness_m: o.thickness_m,
                    valid: o.valid.map(|v| MaterialValidRanges {
                        temperature_k: v.temperature_k,
                        thickness_m: v.thickness_m,
                        plastic_strain: v.plastic_strain,
                    }),
                    strength_pa: o.strength_pa,
                    strength_is_lower_bound: o.strength_is_lower_bound,
                },
                stress_pa,
            )
        })
        .collect();
    if origins.is_empty() {
        return check_material_validity(&MaterialCheckInput::default());
    }
    if origins.len() == 1 {
        let (origin, max_von_mises_pa) = origins.remove(0);
        return check_material_validity(&MaterialCheckInput {
            origin: Some(origin),
            observed_temperature_k,
            max_plastic_strain,
            max_von_mises_pa,
        });
    }
    let mut worst = Verdict::Pass;
    let mut reasons = Vec::new();
    let mut evidence = Vec::new();
    for (origin, max_von_mises_pa) in origins {
        let check = check_material_validity(&MaterialCheckInput {
            origin: Some(origin),
            observed_temperature_k,
            max_plastic_strain,
            max_von_mises_pa,
        });
        if check.outcome.verdict > worst {
            worst = check.outcome.verdict;
        }
        if check.outcome.verdict != Verdict::Pass {
            reasons.push(check.outcome.reason);
        }
        evidence.extend(check.outcome.evidence);
    }
    let reason = if reasons.is_empty() {
        "All materials with origin records stay within their valid ranges.".into()
    } else {
        reasons.join("; ")
    };
    ReportCheck {
        id: "material.valid-range".into(),
        version: 1,
        method:
            "Compare case operating conditions and solved peak values against material valid ranges"
                .into(),
        thresholds: json!({}),
        outcome: CheckOutcome {
            verdict: worst,
            reason,
            evidence,
        },
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MaterialCheckInput {
    pub origin: Option<MaterialOrigin>,
    pub observed_temperature_k: Option<[f64; 2]>,
    pub max_plastic_strain: Option<f64>,
    pub max_von_mises_pa: Option<f64>,
}

fn evidence(quantity: &str, unit: &str, value: f64) -> Evidence {
    Evidence {
        quantity: quantity.into(),
        unit: unit.into(),
        value: value.is_finite().then_some(value),
    }
}

pub fn check_material_validity(input: &MaterialCheckInput) -> ReportCheck {
    let Some(origin) = &input.origin else {
        return ReportCheck {
            id: "material.valid-range".into(),
            version: 1,
            method: "Compare case operating conditions and solved peak values against material valid ranges".into(),
            thresholds: json!({}),
            outcome: CheckOutcome {
                verdict: Verdict::NotApplicable,
                reason: "No material origin record is present on the case, so valid ranges cannot be checked.".into(),
                evidence: Vec::new(),
            },
        };
    };

    let mut warnings = Vec::new();
    let mut items = Vec::new();

    if let Some(valid) = &origin.valid {
        if let Some([min_t, max_t]) = valid.temperature_k {
            items.push(evidence("valid_temperature_min_k", "K", min_t));
            items.push(evidence("valid_temperature_max_k", "K", max_t));
            if let Some(op_t) = origin.operating_temperature_k {
                items.push(evidence("operating_temperature_k", "K", op_t));
                if op_t < min_t || op_t > max_t {
                    warnings.push(format!(
                        "operating temperature {op_t:.2} K is outside valid temperature range [{min_t:.2}, {max_t:.2}] K"
                    ));
                }
            }
            if let Some([obs_min, obs_max]) = input.observed_temperature_k {
                items.push(evidence("observed_temperature_min_k", "K", obs_min));
                items.push(evidence("observed_temperature_max_k", "K", obs_max));
                if obs_min < min_t || obs_max > max_t {
                    warnings.push(format!(
                        "solved temperature range [{obs_min:.2}, {obs_max:.2}] K exceeds valid temperature range [{min_t:.2}, {max_t:.2}] K"
                    ));
                }
            }
        }

        if let Some([min_th, max_th]) = valid.thickness_m {
            items.push(evidence("valid_thickness_min_m", "m", min_th));
            items.push(evidence("valid_thickness_max_m", "m", max_th));
            if let Some(th) = origin.thickness_m {
                items.push(evidence("thickness_m", "m", th));
                if th < min_th || th > max_th {
                    warnings.push(format!(
                        "part thickness {th:.6} m is outside valid thickness range [{min_th:.6}, {max_th:.6}] m"
                    ));
                }
            }
        }

        if let Some([min_eps, max_eps]) = valid.plastic_strain {
            items.push(evidence("valid_plastic_strain_min", "1", min_eps));
            items.push(evidence("valid_plastic_strain_max", "1", max_eps));
            if let Some(eps) = input.max_plastic_strain {
                items.push(evidence("max_plastic_strain", "1", eps));
                if eps < min_eps || eps > max_eps {
                    warnings.push(format!(
                        "maximum plastic strain {eps:.6} exceeds valid plastic strain range [{min_eps:.6}, {max_eps:.6}]"
                    ));
                }
            }
        }
    }

    if let Some(strength) = origin.strength_pa {
        items.push(evidence("strength_pa", "Pa", strength));
        if origin.strength_is_lower_bound != Some(true) {
            warnings.push(
                "material strength is an estimate or not marked as a lower bound; strength claims require verified lower-bound data".into(),
            );
        }
        if let Some(vm) = input.max_von_mises_pa {
            items.push(evidence("max_von_mises_pa", "Pa", vm));
            if vm > strength {
                warnings.push(format!(
                    "peak von Mises stress {vm:.3e} Pa exceeds material strength {strength:.3e} Pa"
                ));
            }
        }
    }

    let (verdict, reason) = if warnings.is_empty() {
        (
            Verdict::Pass,
            format!(
                "Operating conditions and solved values stay within the valid range of material {}.",
                origin.record.as_deref().unwrap_or("record")
            ),
        )
    } else {
        (Verdict::Warn, warnings.join("; "))
    };

    ReportCheck {
        id: "material.valid-range".into(),
        version: 1,
        method:
            "Compare case operating conditions and solved peak values against material valid ranges"
                .into(),
        thresholds: serde_json::to_value(origin).unwrap_or_else(|_| json!({})),
        outcome: CheckOutcome {
            verdict,
            reason,
            evidence: items,
        },
    }
}
