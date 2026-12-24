use super::MaterialOrigin;
use isogaze_verify::{CheckOutcome, Evidence, ReportCheck, Verdict};
use serde_json::json;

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
        if origin.strength_is_lower_bound == Some(false) {
            warnings.push(
                "material strength is not marked as a lower bound; strength claims require lower-bound data".into(),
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
