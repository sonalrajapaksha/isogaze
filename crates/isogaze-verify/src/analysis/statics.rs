use crate::{
    CheckOutcome, ReportCheck, ReportError, Verdict, check_outcome, measurement, resultant,
};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct StaticLimits {
    pub force_balance_relative: f64,
    pub displacement_to_size: f64,
    pub volume_above_strength: f64,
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

pub fn node_equilibrium(
    residual_n: f64,
    scale_n: f64,
    limits: &StaticLimits,
) -> Result<ReportCheck, ReportError> {
    let allowed = limits.force_balance_relative * scale_n;
    ReportCheck::new(
        "statics.node-equilibrium",
        1,
        "Subtract the applied force from the internal force at every free node, and compare the size of all these differences together with a fraction of the largest force involved.",
        limits.force_balance_relative,
        check_outcome(
            residual_n.is_finite() && residual_n <= allowed,
            "The iterative solution holds every free node in equilibrium.",
            "The iterative solution stopped before the free nodes were in equilibrium.",
            vec![
                measurement("node_residual", "N", residual_n),
                measurement("allowed_node_residual", "N", allowed),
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

pub fn elastic_yield(
    volume_above: Option<f64>,
    limits: &StaticLimits,
) -> Result<ReportCheck, ReportError> {
    let outcome = match volume_above {
        None => CheckOutcome {
            verdict: Verdict::NotApplicable,
            reason: "The case gives no strength for the material, so yielding was not checked."
                .into(),
            evidence: Vec::new(),
        },
        Some(fraction) => check_outcome(
            fraction.is_finite() && fraction <= limits.volume_above_strength,
            "The stress stays below the strength of the material, apart from at most a small spot.",
            "The stress is above the strength of the material in a large part of the body, so an elastic result is wrong. Give the material a plastic curve.",
            vec![measurement("volume_above_strength", "1", fraction)],
        ),
    };
    ReportCheck::new(
        "statics.elastic-yield",
        1,
        "Compare the mean von Mises stress of each element with the strength of its material, and add the volume of the elements above it.",
        limits.volume_above_strength,
        outcome,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Verdict;

    const LIMITS: StaticLimits = StaticLimits {
        force_balance_relative: 1e-4,
        displacement_to_size: 0.1,
        volume_above_strength: 0.01,
    };

    #[test]
    fn a_lost_part_of_the_load_is_flagged() {
        let balance = |reaction: f64| {
            force_balance([0., 0., -100.], [0., 0., reaction], 100., &LIMITS)
                .unwrap()
                .outcome
                .verdict
        };
        assert_eq!(balance(100.), Verdict::Pass);
        assert_eq!(balance(99.5), Verdict::Fail);
        assert_eq!(balance(f64::NAN), Verdict::Fail);
    }

    #[test]
    fn an_iterative_solution_that_stopped_early_is_flagged() {
        let verdict = |residual| {
            node_equilibrium(residual, 100., &LIMITS)
                .unwrap()
                .outcome
                .verdict
        };
        assert_eq!(verdict(0.001), Verdict::Pass);
        assert_eq!(verdict(0.1), Verdict::Fail);
        assert_eq!(verdict(f64::NAN), Verdict::Fail);
    }

    #[test]
    fn an_elastic_result_above_the_strength_is_flagged() {
        let verdict = |fraction| elastic_yield(fraction, &LIMITS).unwrap().outcome.verdict;
        assert_eq!(verdict(None), Verdict::NotApplicable);
        assert_eq!(verdict(Some(0.001)), Verdict::Pass);
        assert_eq!(verdict(Some(0.4)), Verdict::Fail);
        assert_eq!(verdict(Some(f64::NAN)), Verdict::Fail);
    }

    #[test]
    fn a_large_displacement_is_flagged() {
        let verdict = |maximum: f64| {
            small_displacement(maximum, 1., &LIMITS)
                .unwrap()
                .outcome
                .verdict
        };
        assert_eq!(verdict(0.05), Verdict::Pass);
        assert_eq!(verdict(0.2), Verdict::Fail);
    }
}
