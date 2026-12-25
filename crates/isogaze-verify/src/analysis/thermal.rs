use crate::{CheckOutcome, Evidence, ReportCheck, ReportError, Verdict};
use serde::{Deserialize, Serialize};

pub const STEADY_BALANCE_TOLERANCE: f64 = 1e-4;
pub const TRANSIENT_BALANCE_TOLERANCE: f64 = 0.02;
pub const RADIATION_SCREEN_K: f64 = 600.;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ThermalEvidence {
    pub minimum_k: f64,
    pub maximum_k: f64,
    pub thermal_balance: Option<(f64, f64)>,
    pub mechanical_balance_n: Option<(f64, f64)>,
    pub transient: bool,
    pub requested_time_s: Option<f64>,
    pub final_time_s: f64,
    #[serde(default)]
    pub balance_start_time_s: Option<f64>,
    pub has_material_temperature_range: bool,
    pub inside_material_temperature_range: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stress_free_temperatures_k: Vec<f64>,
}

pub fn checks(found: &ThermalEvidence) -> Result<Vec<ReportCheck>, ReportError> {
    let mut checks = vec![ReportCheck::new(
        "thermal.positive-temperature",
        1,
        "Confirm computed absolute temperatures remain physically meaningful.",
        0.0,
        outcome(
            verdict(found.minimum_k > 0.0),
            "Compare the minimum temperature with absolute zero.",
            vec![measurement("minimum_temperature", "K", found.minimum_k)],
        ),
    )?];
    let tolerance = if found.transient {
        TRANSIENT_BALANCE_TOLERANCE
    } else {
        STEADY_BALANCE_TOLERANCE
    };
    let unit = if found.transient { "J" } else { "W" };
    checks.push(ReportCheck::new(
        "thermal.energy-balance", 2,
        "Sum prescribed heat, convective heat and temperature reactions. For transient heat, integrate successive saved power samples with the trapezoidal rule and compare with the stored heat change over the same interval.",
        tolerance,
        match found.thermal_balance {
            Some((imbalance, scale)) => outcome(
                verdict(imbalance <= (scale * tolerance).max(1e-8)),
                "The thermal energy residual is compared with the heat moved or stored.",
                vec![measurement("thermal_residual", unit, imbalance), measurement("thermal_scale", unit, scale)],
            ),
            None => outcome(Verdict::NotApplicable, "An energy balance needs solved heat flow and at least two stored times for a transient case.", vec![]),
        },
    )?);
    checks.push(ReportCheck::new(
        "thermal.radiation-screen",
        1,
        "Flag high absolute temperatures for review of omitted radiation.",
        RADIATION_SCREEN_K,
        outcome(
            if found.maximum_k <= RADIATION_SCREEN_K {
                Verdict::Pass
            } else {
                Verdict::Warn
            },
            "Compare peak absolute temperature with the radiation review threshold.",
            vec![measurement("maximum_temperature", "K", found.maximum_k)],
        ),
    )?);
    checks.push(ReportCheck::new(
        "thermal.material-temperature", 1,
        "Compare the computed temperature envelope with the specified bounds of constant material properties.",
        "declared temperature bounds",
        outcome(
            if found.has_material_temperature_range { verdict(found.inside_material_temperature_range) } else { Verdict::NotApplicable },
            if found.has_material_temperature_range { "Compare the temperature envelope with declared material limits." } else { "No material temperature range was supplied." },
            vec![measurement("minimum_temperature", "K", found.minimum_k), measurement("maximum_temperature", "K", found.maximum_k)],
        ),
    )?);
    if let Some(time) = found.requested_time_s {
        checks.push(ReportCheck::new(
            "thermal.final-time",
            1,
            "Confirm that the final stored time matches the requested transient duration.",
            1e-5,
            outcome(
                verdict((found.final_time_s - time).abs() <= 1e-5 * time.max(1.)),
                "Compare requested and measured final times.",
                vec![
                    measurement("requested_time", "s", time),
                    measurement("final_time", "s", found.final_time_s),
                ],
            ),
        )?);
    }
    if let Some((net, scale)) = found.mechanical_balance_n {
        checks.push(ReportCheck::new(
            "thermal.mechanical-balance",
            1,
            "Compare the resultant support and applied force with the mechanical load scale.",
            1e-4,
            outcome(
                verdict(net <= (scale * 1e-4).max(1e-7)),
                "Inspect force balance of the thermal stress result.",
                vec![
                    measurement("net_force", "N", net),
                    measurement("force_scale", "N", scale),
                ],
            ),
        )?);
    }
    if !found.stress_free_temperatures_k.is_empty() {
        let min_ref = found
            .stress_free_temperatures_k
            .iter()
            .copied()
            .fold(f64::INFINITY, f64::min);
        let max_delta = found
            .stress_free_temperatures_k
            .iter()
            .map(|&t_ref| {
                (found.maximum_k - t_ref)
                    .abs()
                    .max((found.minimum_k - t_ref).abs())
            })
            .fold(0.0, f64::max);
        let check_verdict = if min_ref < 100.0 {
            Verdict::Fail
        } else if max_delta > 2000.0 {
            Verdict::Warn
        } else {
            Verdict::Pass
        };
        let reason = if min_ref < 100.0 {
            "A stress-free reference temperature below 100 K was given. Check whether degrees Celsius were entered instead of Kelvin."
        } else if max_delta > 2000.0 {
            "The temperature change from the stress-free reference exceeds 2000 K. Confirm the reference temperature and constant expansion coefficient."
        } else {
            "Stress-free reference temperatures are physically plausible in Kelvin."
        };
        checks.push(ReportCheck::new(
            "thermal.reference-temperature",
            1,
            "Check that stress-free reference temperatures are in Kelvin and consistent with the thermal field.",
            100.0,
            outcome(
                check_verdict,
                reason,
                vec![
                    measurement("min_reference_temperature", "K", min_ref),
                    measurement("max_temperature_change", "K", max_delta),
                ],
            ),
        )?);
    }
    Ok(checks)
}

fn verdict(pass: bool) -> Verdict {
    if pass { Verdict::Pass } else { Verdict::Fail }
}

fn outcome(verdict: Verdict, reason: &str, evidence: Vec<Evidence>) -> CheckOutcome {
    CheckOutcome {
        verdict,
        reason: reason.into(),
        evidence,
    }
}

fn measurement(quantity: &str, unit: &str, value: f64) -> Evidence {
    Evidence {
        quantity: quantity.into(),
        unit: unit.into(),
        value: value.is_finite().then_some(value),
    }
}
