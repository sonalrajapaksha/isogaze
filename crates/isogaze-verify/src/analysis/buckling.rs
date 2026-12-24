use crate::{CheckOutcome, ReportCheck, ReportError, Verdict, check_outcome, measurement};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct BucklingLimits {
    pub midside_deviation: f64,
    pub movement_before_buckling_to_size: f64,
}

pub fn load_direction(factors: &[f64]) -> Result<ReportCheck, ReportError> {
    let lowest = factors.first().copied().unwrap_or(f64::NAN);
    let wrong_way = factors.iter().filter(|factor| **factor <= 0.).count();
    ReportCheck::new(
        "buckling.load-direction",
        1,
        "Require every buckling factor to be positive. A negative factor means that the structure buckles only under the opposite load.",
        (),
        check_outcome(
            !factors.is_empty() && wrong_way == 0 && lowest.is_finite(),
            "The load presses the structure towards buckling.",
            "A buckling factor is negative, so the structure buckles only when the load acts the other way. Check the sign of the load.",
            vec![
                measurement("lowest_factor", "1", lowest),
                measurement("factors_of_the_opposite_load", "1", wrong_way as f64),
            ],
        ),
    )
}

pub fn movement_before_buckling(
    movement_at_buckling_m: f64,
    size_m: f64,
    limits: &BucklingLimits,
) -> Result<ReportCheck, ReportError> {
    let ratio = movement_at_buckling_m / size_m;
    ReportCheck::new(
        "buckling.movement-before-buckling",
        1,
        "Scale the movement under the given load with the lowest factor and divide it by the size of the model. The linear method assumes that the shape hardly changes before buckling.",
        limits.movement_before_buckling_to_size,
        check_outcome(
            ratio.is_finite() && ratio <= limits.movement_before_buckling_to_size,
            "The shape hardly changes before buckling.",
            "The shape changes too much before buckling for a linear value. Use a static step with large displacement.",
            vec![
                measurement("movement_at_buckling", "m", movement_at_buckling_m),
                measurement("movement_to_size", "1", ratio),
            ],
        ),
    )
}

pub fn yield_before_buckling(
    stress_to_strength: Option<f64>,
) -> Result<ReportCheck, ReportError> {
    let outcome = match stress_to_strength {
        None => CheckOutcome {
            verdict: Verdict::NotApplicable,
            reason: "The case gives no strength for the material, so yielding before buckling was not checked.".into(),
            evidence: Vec::new(),
        },
        Some(ratio) => check_outcome(
            ratio.is_finite() && ratio < 1.,
            "The material stays elastic up to the lowest buckling load.",
            "The material yields before the lowest buckling load, so the real structure fails earlier.",
            vec![measurement("stress_to_strength", "1", ratio)],
        ),
    };
    ReportCheck::new(
        "buckling.yield-before-buckling",
        1,
        "Scale the largest stress under the given load with the lowest factor and compare it with the strength of the material.",
        (),
        outcome,
    )
}

pub fn linear_value_alone(factors: &[f64]) -> Result<ReportCheck, ReportError> {
    let evidence = match factors {
        [first, second, ..] if *first > 0. => {
            vec![measurement("second_to_first_factor", "1", second / first)]
        }
        _ => Vec::new(),
    };
    ReportCheck::new(
        "buckling.linear-value-alone",
        1,
        "State that no imperfection was studied. This warning is part of every linear buckling report.",
        (),
        CheckOutcome {
            verdict: Verdict::Warn,
            reason: "This is the buckling load of a perfect shape. Small imperfections can lower the real load, for thin shells to a fraction of it. Do not use the value alone to approve a design.".into(),
            evidence,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: BucklingLimits = BucklingLimits {
        midside_deviation: 0.3,
        movement_before_buckling_to_size: 0.02,
    };

    fn verdict(check: Result<ReportCheck, ReportError>) -> Verdict {
        check.unwrap().outcome.verdict
    }

    #[test]
    fn a_load_in_the_wrong_direction_is_flagged() {
        assert_eq!(verdict(load_direction(&[7772., 31089.])), Verdict::Pass);
        assert_eq!(verdict(load_direction(&[-7772., 31089.])), Verdict::Fail);
        assert_eq!(verdict(load_direction(&[])), Verdict::Fail);
    }

    #[test]
    fn yield_and_large_movement_before_buckling_are_flagged() {
        assert_eq!(verdict(yield_before_buckling(Some(0.4))), Verdict::Pass);
        assert_eq!(verdict(yield_before_buckling(Some(1.2))), Verdict::Fail);
        assert_eq!(verdict(yield_before_buckling(None)), Verdict::NotApplicable);
        assert_eq!(
            verdict(movement_before_buckling(0.001, 1., &LIMITS)),
            Verdict::Pass
        );
        assert_eq!(
            verdict(movement_before_buckling(0.1, 1., &LIMITS)),
            Verdict::Fail
        );
    }

    #[test]
    fn every_linear_value_carries_a_warning() {
        assert_eq!(verdict(linear_value_alone(&[1., 4.])), Verdict::Warn);
    }
}
