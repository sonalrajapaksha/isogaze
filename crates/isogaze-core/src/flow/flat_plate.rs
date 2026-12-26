pub const BLASIUS_LOCAL_CF_COEFFICIENT: f64 = 0.664_114_672_430_392_6;
pub const BLASIUS_REYNOLDS_X_MIN: f64 = 1_000.0;
pub const BLASIUS_REYNOLDS_X_MAX: f64 = 500_000.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlatPlateBenchmark {
    pub expected_local_cf: f64,
    pub relative_error: f64,
    pub passed: bool,
}

pub fn verify_flat_plate(
    reynolds_x: f64,
    measured_local_cf: f64,
    relative_tolerance: f64,
) -> Option<FlatPlateBenchmark> {
    if ![reynolds_x, measured_local_cf, relative_tolerance]
        .into_iter()
        .all(f64::is_finite)
        || !(BLASIUS_REYNOLDS_X_MIN..=BLASIUS_REYNOLDS_X_MAX).contains(&reynolds_x)
        || measured_local_cf < 0.0
        || !(0.0..1.0).contains(&relative_tolerance)
    {
        return None;
    }

    let expected_local_cf = BLASIUS_LOCAL_CF_COEFFICIENT / reynolds_x.sqrt();
    let relative_error = (measured_local_cf - expected_local_cf).abs() / expected_local_cf;
    if !expected_local_cf.is_finite() || !relative_error.is_finite() {
        return None;
    }
    Some(FlatPlateBenchmark {
        expected_local_cf,
        relative_error,
        passed: relative_error <= relative_tolerance,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn laminar_local_friction_matches_blasius_wall_gradient() {
        let result = verify_flat_plate(10_000.0, 2.0 * 0.332057336 / 100.0, 1e-6).unwrap();
        assert!(result.passed);
        assert!((result.expected_local_cf - 0.006641146724303926).abs() < 1e-15);
        assert!(!verify_flat_plate(10_000.0, 0.01328, 0.05).unwrap().passed);
    }

    #[test]
    fn rejects_invalid_measurements_and_limits() {
        for invalid in [f64::NAN, f64::INFINITY, -1.0] {
            assert!(verify_flat_plate(invalid, 0.01, 0.05).is_none());
            assert!(verify_flat_plate(10_000.0, invalid, 0.05).is_none());
            assert!(verify_flat_plate(10_000.0, 0.01, invalid).is_none());
        }
        assert!(verify_flat_plate(0.0, 0.01, 0.05).is_none());
        assert!(verify_flat_plate(999.0, 0.01, 0.05).is_none());
        assert!(verify_flat_plate(500_001.0, 0.01, 0.05).is_none());
        assert!(verify_flat_plate(10_000.0, 0.01, 1.0).is_none());
        assert!(verify_flat_plate(10_000.0, f64::MAX, 0.05).is_none());
    }
}
