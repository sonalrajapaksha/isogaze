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
