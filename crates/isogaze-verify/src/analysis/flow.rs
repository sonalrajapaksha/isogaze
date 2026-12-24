use crate::{ReportCheck, ReportError, check_outcome, measurement};

pub const RESIDUAL_LIMIT: f64 = 1e-5;
pub const MASS_IMBALANCE_LIMIT: f64 = 1e-5;
pub const HEAT_IMBALANCE_LIMIT: f64 = 5e-3;

pub fn mass_balance(
    imbalance: f64,
    inflow_error: f64,
    reversed: bool,
) -> Result<ReportCheck, ReportError> {
    ReportCheck::new(
        "analysis.flow-mass-balance",
        1,
        "Sum signed flux over every patch and compare the prescribed inlet flow and opening directions.",
        MASS_IMBALANCE_LIMIT,
        check_outcome(
            !reversed && imbalance <= MASS_IMBALANCE_LIMIT && inflow_error <= MASS_IMBALANCE_LIMIT,
            "The patch flows balance and have the specified magnitude and direction.",
            "The patch flows do not balance or an opening has the wrong flow.",
            vec![
                measurement("relative_flux_imbalance", "1", imbalance),
                measurement("relative_inflow_error", "1", inflow_error),
            ],
        ),
    )
}

pub fn heat_balance(imbalance: f64) -> Result<ReportCheck, ReportError> {
    ReportCheck::new(
        "analysis.convection-heat-balance",
        1,
        "Compare the integrated heat flux over the isothermal walls.",
        HEAT_IMBALANCE_LIMIT,
        check_outcome(
            imbalance <= HEAT_IMBALANCE_LIMIT,
            "The heat flows across the cavity walls balance.",
            "The heat flows across the cavity walls do not balance.",
            vec![measurement("relative_heat_imbalance", "1", imbalance)],
        ),
    )
}

pub fn convergence(
    id: &'static str,
    residuals: impl IntoIterator<Item = (&'static str, Option<f64>)>,
) -> Result<ReportCheck, ReportError> {
    let residuals = residuals.into_iter().collect::<Vec<_>>();
    ReportCheck::new(
        id,
        1,
        "Check the last reported initial residual for each solved equation.",
        RESIDUAL_LIMIT,
        check_outcome(
            residuals
                .iter()
                .all(|(_, value)| value.is_some_and(|n| n <= RESIDUAL_LIMIT)),
            "The final residuals meet their limits.",
            "At least one equation has a missing residual or exceeds its limit.",
            residuals
                .into_iter()
                .map(|(name, value)| crate::Evidence {
                    quantity: name.into(),
                    unit: "1".into(),
                    value,
                })
                .collect(),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Verdict;

    #[test]
    fn flow_checks_flag_seeded_boundary_and_convergence_errors() {
        let bad_flux = mass_balance(0.01, 0., false).unwrap();
        let reversed = mass_balance(0., 0., true).unwrap();
        let wrong_inflow = mass_balance(0., 0.01, false).unwrap();
        let bad_heat = heat_balance(0.01).unwrap();
        let bad_residual = convergence(
            "analysis.convection-convergence",
            [("T", Some(0.01)), ("p_rgh", Some(0.))],
        )
        .unwrap();

        for check in [bad_flux, reversed, wrong_inflow, bad_heat, bad_residual] {
            assert_eq!(check.outcome.verdict, Verdict::Fail, "{}", check.id);
        }
        assert_eq!(
            mass_balance(0., 0., false).unwrap().outcome.verdict,
            Verdict::Pass,
        );
        assert_eq!(heat_balance(0.).unwrap().outcome.verdict, Verdict::Pass);
    }

    #[test]
    fn velocity_scaling_refuses_stopped_runs_and_unsettled_secondary_flow() {
        let check = |completed, peak, change, secondary_residual| {
            convergence_with_velocity(
                "analysis.flow-convergence",
                [("p", Some(1e-8))],
                [Some(1e-8), secondary_residual, None],
                [None; 3],
                Some(VelocityChange {
                    peak_m_s: peak,
                    change_m_s: change,
                }),
                1.,
                completed,
            )
            .unwrap()
        };
        let still = check(true, [1., 1e-8, 0.], [1e-8; 3], Some(0.7));
        assert_eq!(still.outcome.verdict, Verdict::Pass);
        assert!(still.outcome.reason.contains("no residual for Uz"));
        let stopped = check(false, [1., 1e-8, 0.], [1e-8; 3], Some(1e-8));
        assert_eq!(stopped.outcome.verdict, Verdict::Fail);
        let secondary = check(true, [1., 0.02, 0.], [0., 2e-4, 0.], Some(2e-3));
        assert_eq!(secondary.outcome.verdict, Verdict::Fail);
        let small_but_changing = check(true, [1., 8e-4, 0.], [0., 5e-4, 0.], None);
        assert_eq!(small_but_changing.outcome.verdict, Verdict::Fail);
    }
}

pub const SMALL_VELOCITY_FRACTION: f64 = 1e-3;

#[derive(
    Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub struct VelocityChange {
    pub peak_m_s: [f64; 3],
    pub change_m_s: [f64; 3],
}

pub fn convergence_with_velocity(
    id: &'static str,
    equations: impl IntoIterator<Item = (&'static str, Option<f64>)>,
    residuals: [Option<f64>; 3],
    earlier_residuals: [Option<f64>; 3],
    velocity: Option<VelocityChange>,
    scale_m_s: f64,
    completed: bool,
) -> Result<ReportCheck, ReportError> {
    let mut values = equations.into_iter().collect::<Vec<_>>();
    let mut unreported = Vec::new();
    let samples = velocity.filter(|_| scale_m_s.is_finite() && scale_m_s > 0.);
    let mut passed = completed && samples.is_some();
    if let Some(samples) = samples {
        for (axis, name) in ["Ux", "Uy", "Uz"].into_iter().enumerate() {
            let size = samples.peak_m_s[axis] / scale_m_s;
            let change = samples.change_m_s[axis] / scale_m_s;
            let significant = size >= SMALL_VELOCITY_FRACTION;
            match (significant, residuals[axis]) {
                (true, Some(residual)) => values.push((name, Some(residual))),
                (true, None) => {
                    unreported.push(name);
                    values.push((name, earlier_residuals[axis]));
                    passed &= change <= RESIDUAL_LIMIT;
                }
                (false, residual) => {
                    if residual.is_none() {
                        unreported.push(name);
                    }
                    passed &= change <= RESIDUAL_LIMIT;
                }
            }
        }
    }
    passed &= values
        .iter()
        .all(|(_, value)| value.is_some_and(|value| value <= RESIDUAL_LIMIT));
    let mut evidence: Vec<_> = values
        .into_iter()
        .map(|(name, value)| crate::Evidence {
            quantity: name.into(),
            unit: "1".into(),
            value,
        })
        .collect();
    if let Some(samples) = samples {
        evidence.push(measurement("problem_velocity_scale", "m/s", scale_m_s));
        for (axis, name) in ["Ux", "Uy", "Uz"].into_iter().enumerate() {
            evidence.push(measurement(
                &format!("{name}_peak_over_scale"),
                "1",
                samples.peak_m_s[axis] / scale_m_s,
            ));
            evidence.push(measurement(
                &format!("{name}_change_over_scale"),
                "1",
                samples.change_m_s[axis] / scale_m_s,
            ));
        }
    }
    let mut outcome = check_outcome(
        passed,
        "The final equations and velocity changes meet their convergence limits.",
        "The run is incomplete, velocity samples are missing, or a final convergence measure exceeds its limit.",
        evidence,
    );
    if !unreported.is_empty() {
        outcome.reason.push_str(&format!(
            " OpenFOAM reported no residual for {} in the final iteration.",
            unreported.join(", ")
        ));
    }
    ReportCheck::new(
        id,
        2,
        "Use the final pressure and temperature residuals. Check the velocity residual for a component at or above 0.1% of the problem velocity scale. Below that fraction, check the maximum change between the final two iterations relative to that scale. A significant component absent from the final log must have an earlier converged residual and a small final change.",
        RESIDUAL_LIMIT,
        outcome,
    )
}
