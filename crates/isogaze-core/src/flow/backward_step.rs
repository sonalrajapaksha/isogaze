#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BackwardStepReference {
    pub citation: &'static str,
    pub reynolds_step_height: f64,
    pub expansion_ratio: f64,
    pub top_wall_divergence_deg: f64,
    pub reattachment_over_step_height: f64,
    pub uncertainty_over_step_height: f64,
}

pub const DRIVER_SEEGMILLER_1985_ZERO_DEGREE: BackwardStepReference = BackwardStepReference {
    citation: "Driver, D. M. and Seegmiller, H. L. (1985), AIAA Journal 23(2):163-171 (DOI 10.2514/3.8890); NASA TMR 2DBFS",
    reynolds_step_height: 36_000.0,
    expansion_ratio: 1.125,
    top_wall_divergence_deg: 0.0,
    reattachment_over_step_height: 6.26,
    uncertainty_over_step_height: 0.10,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BackwardStepBenchmark {
    pub reference: BackwardStepReference,
    pub measured_reattachment_over_step_height: f64,
    pub absolute_error: f64,
    pub relative_error: f64,
    pub passed: bool,
}

fn reference_is_valid(reference: BackwardStepReference) -> bool {
    !reference.citation.is_empty()
        && [
            reference.reynolds_step_height,
            reference.expansion_ratio,
            reference.top_wall_divergence_deg,
            reference.reattachment_over_step_height,
            reference.uncertainty_over_step_height,
        ]
        .into_iter()
        .all(f64::is_finite)
        && reference.reynolds_step_height > 0.0
        && reference.expansion_ratio > 1.0
        && (-90.0..90.0).contains(&reference.top_wall_divergence_deg)
        && reference.reattachment_over_step_height > 0.0
        && reference.uncertainty_over_step_height >= 0.0
}

pub fn verify_backward_step(
    step_height: f64,
    measured_reattachment_x: f64,
) -> Option<BackwardStepBenchmark> {
    verify_backward_step_against(
        DRIVER_SEEGMILLER_1985_ZERO_DEGREE,
        step_height,
        measured_reattachment_x,
    )
}

pub fn verify_backward_step_against(
    reference: BackwardStepReference,
    step_height: f64,
    measured_reattachment_x: f64,
) -> Option<BackwardStepBenchmark> {
    if !reference_is_valid(reference)
        || ![step_height, measured_reattachment_x]
            .into_iter()
            .all(f64::is_finite)
        || step_height <= 0.0
        || measured_reattachment_x < 0.0
    {
        return None;
    }

    let measured_reattachment_over_step_height = measured_reattachment_x / step_height;
    if !measured_reattachment_over_step_height.is_finite() {
        return None;
    }

    let absolute_error =
        (measured_reattachment_over_step_height - reference.reattachment_over_step_height).abs();
    let relative_error = absolute_error / reference.reattachment_over_step_height;
    if !absolute_error.is_finite() || !relative_error.is_finite() {
        return None;
    }
    Some(BackwardStepBenchmark {
        reference,
        measured_reattachment_over_step_height,
        absolute_error,
        relative_error,
        passed: absolute_error <= reference.uncertainty_over_step_height,
    })
}

pub fn reattachment_from_wall_shear(samples: &[(f64, f64)]) -> Option<f64> {
    if samples.len() < 2 {
        return None;
    }
    for &(x, shear) in samples {
        if !x.is_finite() || !shear.is_finite() || x < 0.0 {
            return None;
        }
    }
    for pair in samples.windows(2) {
        if pair[1].0 <= pair[0].0 {
            return None;
        }
    }
    if samples.last()?.1 <= 0.0 {
        return None;
    }
    let last_negative = samples.iter().rposition(|&(_, shear)| shear < 0.0)?;
    let first_positive_after = samples[last_negative + 1..]
        .iter()
        .position(|&(_, shear)| shear > 0.0)?
        + last_negative
        + 1;
    if first_positive_after == last_negative + 1 {
        let (x0, s0) = samples[last_negative];
        let (x1, s1) = samples[first_positive_after];
        let denom = s1 - s0;
        let share = if denom.is_finite() {
            (-s0) / denom
        } else {
            (-0.5 * s0) / (0.5 * s1 - 0.5 * s0)
        };
        let crossing = x0 + share * (x1 - x0);
        return crossing.is_finite().then_some(crossing);
    }
    let zero_start = samples[last_negative + 1].0;
    let zero_end = samples[first_positive_after - 1].0;
    let midpoint = 0.5 * (zero_start + zero_end);
    midpoint.is_finite().then_some(midpoint)
}

pub fn verify_backward_step_wall_shear(
    step_height: f64,
    samples: &[(f64, f64)],
) -> Option<BackwardStepBenchmark> {
    let reattachment_x = reattachment_from_wall_shear(samples)?;
    verify_backward_step(step_height, reattachment_x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn driver_seegmiller_benchmark_accepts_measured_reattachment_within_uncertainty() {
        let step_height = 0.0127;
        let exact = verify_backward_step(step_height, 6.26 * step_height).unwrap();
        assert_eq!(exact.reference, DRIVER_SEEGMILLER_1985_ZERO_DEGREE);
        assert!(exact.passed);
        assert!(exact.absolute_error < 1e-12);
        assert!(exact.relative_error < 1e-12);

        assert!(
            verify_backward_step(step_height, 6.17 * step_height)
                .unwrap()
                .passed
        );
        assert!(
            verify_backward_step(step_height, 6.35 * step_height)
                .unwrap()
                .passed
        );
        assert!(
            !verify_backward_step(step_height, 6.15 * step_height)
                .unwrap()
                .passed
        );
        assert!(
            !verify_backward_step(step_height, 6.37 * step_height)
                .unwrap()
                .passed
        );

        let zero = verify_backward_step(step_height, 0.0).unwrap();
        assert!(!zero.passed);
        assert_eq!(zero.measured_reattachment_over_step_height, 0.0);
    }

    #[test]
    fn extracts_reattachment_from_wall_shear_past_corner_eddy() {
        let step_height = 0.0127;
        let samples = [
            (0.0 * step_height, 0.0004),
            (0.5 * step_height, -0.0008),
            (6.0 * step_height, -0.00026),
            (6.5 * step_height, 0.00024),
            (8.0 * step_height, 0.0012),
        ];
        let result = verify_backward_step_wall_shear(step_height, &samples).unwrap();
        assert!(result.passed);
        assert!((result.measured_reattachment_over_step_height - 6.26).abs() < 1e-12);

        let exact_zero = [
            (6.0 * step_height, -0.0002),
            (6.26 * step_height, 0.0),
            (7.0 * step_height, 0.0005),
        ];
        assert!(
            (reattachment_from_wall_shear(&exact_zero).unwrap() - 6.26 * step_height).abs() < 1e-15
        );

        let tertiary_eddy = [
            (0.0 * step_height, -0.0001),
            (0.1 * step_height, 0.0002),
            (0.5 * step_height, -0.0008),
            (2.0 * step_height, 0.0),
            (3.0 * step_height, -0.0005),
            (6.0 * step_height, -0.00026),
            (6.5 * step_height, 0.00024),
            (8.0 * step_height, 0.0012),
        ];
        let past_eddies = verify_backward_step_wall_shear(step_height, &tertiary_eddy).unwrap();
        assert!(past_eddies.passed);
        assert!((past_eddies.measured_reattachment_over_step_height - 6.26).abs() < 1e-12);

        let short_bubble = [
            (0.0, -0.001),
            (5.5 * step_height, -0.0003),
            (6.1 * step_height, 0.0003),
        ];
        let failed = verify_backward_step_wall_shear(step_height, &short_bubble).unwrap();
        assert!(!failed.passed);
        assert!((failed.measured_reattachment_over_step_height - 5.8).abs() < 1e-12);
    }

    #[test]
    fn rejects_invalid_inputs_and_profiles() {
        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0] {
            assert!(verify_backward_step(invalid, 0.08).is_none());
            assert!(verify_backward_step(0.0127, invalid).is_none());
        }
        assert!(verify_backward_step(0.0, 0.08).is_none());
        assert!(verify_backward_step(1e-308, 1e10).is_none());

        let invalid_references = [
            BackwardStepReference {
                citation: "",
                ..DRIVER_SEEGMILLER_1985_ZERO_DEGREE
            },
            BackwardStepReference {
                reynolds_step_height: 0.0,
                ..DRIVER_SEEGMILLER_1985_ZERO_DEGREE
            },
            BackwardStepReference {
                expansion_ratio: 1.0,
                ..DRIVER_SEEGMILLER_1985_ZERO_DEGREE
            },
            BackwardStepReference {
                reattachment_over_step_height: 0.0,
                ..DRIVER_SEEGMILLER_1985_ZERO_DEGREE
            },
            BackwardStepReference {
                uncertainty_over_step_height: -0.05,
                ..DRIVER_SEEGMILLER_1985_ZERO_DEGREE
            },
            BackwardStepReference {
                top_wall_divergence_deg: f64::NAN,
                ..DRIVER_SEEGMILLER_1985_ZERO_DEGREE
            },
            BackwardStepReference {
                top_wall_divergence_deg: 90.0,
                ..DRIVER_SEEGMILLER_1985_ZERO_DEGREE
            },
        ];
        for reference in invalid_references {
            assert!(verify_backward_step_against(reference, 0.0127, 6.26 * 0.0127).is_none());
        }

        assert!(reattachment_from_wall_shear(&[]).is_none());
        assert!(reattachment_from_wall_shear(&[(0.0, -0.1)]).is_none());
        assert!(reattachment_from_wall_shear(&[(-0.1, -0.1), (1.0, 0.1)]).is_none());
        assert!(reattachment_from_wall_shear(&[(1.0, -0.1), (1.0, 0.1)]).is_none());
        assert!(reattachment_from_wall_shear(&[(2.0, -0.1), (1.0, 0.1)]).is_none());
        assert!(reattachment_from_wall_shear(&[(0.0, f64::NAN), (1.0, 0.1)]).is_none());
        assert!(reattachment_from_wall_shear(&[(0.0, 0.1), (1.0, 0.2)]).is_none());
        assert!(reattachment_from_wall_shear(&[(0.0, -0.2), (1.0, -0.1)]).is_none());
        assert!(reattachment_from_wall_shear(&[(0.0, -0.2), (1.0, 0.0), (2.0, -0.1)]).is_none());
        assert!(reattachment_from_wall_shear(&[(0.0, -0.2), (1.0, 0.0)]).is_none());
    }
}
