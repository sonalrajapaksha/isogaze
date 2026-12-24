use crate::{ReportCheck, ReportError, check_outcome, measurement, resultant};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct StaticLimits {
    pub force_balance_relative: f64,
    pub displacement_to_size: f64,
}

pub fn force_balance(
    applied_n: [f64; 3],
    reaction_n: [f64; 3],
    scale_n: f64,
    limits: &StaticLimits,
) -> Result<ReportCheck, ReportError> {
    let net: [f64; 3] = std::array::from_fn(|axis| applied_n[axis] + reaction_n[axis]);
    let error = resultant(net);
    let allowed = limits.force_balance_relative * scale_n;
    ReportCheck::new(
        "statics.force-balance",
        1,
        "Add the applied forces and the support reactions and compare the size of the sum with a fraction of the largest force involved.",
        limits.force_balance_relative,
        check_outcome(
            error.is_finite() && error <= allowed,
            "The applied forces and the reactions balance.",
            "The applied forces and the reactions do not balance.",
            vec![
                measurement("net_force", "N", error),
                measurement("allowed_net_force", "N", allowed),
                measurement("applied_force", "N", resultant(applied_n)),
                measurement("reaction_force", "N", resultant(reaction_n)),
            ],
        ),
    )
}

pub fn small_displacement(
    maximum_m: f64,
    size_m: f64,
    limits: &StaticLimits,
) -> Result<ReportCheck, ReportError> {
    let ratio = maximum_m / size_m;
    ReportCheck::new(
        "statics.small-displacement",
        1,
        "Divide the largest displacement by the largest dimension of the model. A linear step ignores the change of shape.",
        limits.displacement_to_size,
        check_outcome(
            ratio.is_finite() && ratio <= limits.displacement_to_size,
            "The displacement is small against the size of the model.",
            "The displacement is too large for a linear step. Use a static step with large displacement.",
            vec![
                measurement("maximum_displacement", "m", maximum_m),
                measurement("displacement_to_size", "1", ratio),
            ],
        ),
    )
}
