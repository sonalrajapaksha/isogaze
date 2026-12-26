#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReferenceSource {
    pub id: &'static str,
    pub airfoil: &'static str,
    pub citation: &'static str,
    pub url: &'static str,
    pub reynolds: f64,
    pub mach: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UncertainValue {
    pub value: f64,
    pub uncertainty: f64,
}

impl UncertainValue {
    pub fn new(value: f64, uncertainty: f64) -> Option<Self> {
        let candidate = Self { value, uncertainty };
        candidate.is_valid().then_some(candidate)
    }

    pub fn from_range(min: f64, max: f64) -> Option<Self> {
        if !min.is_finite() || !max.is_finite() || min > max {
            return None;
        }
        let value = 0.5 * (min + max);
        let uncertainty = (max - value).max(value - min);
        Self::new(value, uncertainty)
    }

    pub fn is_valid(self) -> bool {
        self.value.is_finite() && self.uncertainty.is_finite() && self.uncertainty >= 0.0
    }

    pub fn lower_bound(self) -> f64 {
        self.value - self.uncertainty
    }

    pub fn upper_bound(self) -> f64 {
        self.value + self.uncertainty
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CoefficientComparison {
    pub expected: UncertainValue,
    pub measured: UncertainValue,
    pub signed_error: f64,
    pub absolute_error: f64,
    pub relative_error: Option<f64>,
    pub combined_uncertainty: f64,
    pub normalized_error: Option<f64>,
    pub within_reference_uncertainty: bool,
    pub measured_within_reference_uncertainty: bool,
    pub within_uncertainty: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LadsonInterpolatedEnvelope {
    pub source: ReferenceSource,
    pub alpha_deg: f64,
    pub grit_lift_range: UncertainValue,
    pub grit_drag_range: UncertainValue,
    pub repeatability_cl: f64,
    pub repeatability_cd: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AirfoilReferencePoint {
    pub source: ReferenceSource,
    pub alpha_deg: f64,
    pub lift: UncertainValue,
    pub drag: UncertainValue,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AirfoilVerification {
    pub source: ReferenceSource,
    pub alpha_deg: f64,
    pub lift: CoefficientComparison,
    pub drag: CoefficientComparison,
    pub passed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiftSlopeVerification {
    pub source: ReferenceSource,
    pub expected_slope_per_deg: UncertainValue,
    pub rms_standard_error_per_deg: f64,
    pub comparison: CoefficientComparison,
    pub passed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LadsonTripGrit {
    Grit80,
    Grit120,
    Grit180,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LadsonDataPoint {
    pub alpha_deg: f64,
    pub cl: f64,
    pub cd: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NasaTmrNaca0012Angle {
    Deg0,
    Deg10,
    Deg15,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NasaTmrSstmCodeResults {
    pub alpha_deg: f64,
    pub cfl3d_cl: f64,
    pub fun3d_cl: f64,
    pub nts_cl: f64,
    pub cfl3d_cd: f64,
    pub fun3d_cd: f64,
    pub nts_cd: f64,
}

pub const LADSON_REPEATABILITY_CL: f64 = 0.004;
pub const LADSON_REPEATABILITY_CD: f64 = 0.0002;
pub const LADSON_PRESTALL_ALPHA_MIN_DEG: f64 = -3.99;
pub const LADSON_PRESTALL_ALPHA_MAX_DEG: f64 = 17.13;

pub const MCCROSKEY_RE_MIN: f64 = 2_000_000.0;
pub const MCCROSKEY_RE_MAX: f64 = 9_000_000.0;
pub const MCCROSKEY_MACH_MAX: f64 = 0.3;
pub const MCCROSKEY_SLOPE_RMS_ERROR_PER_DEG: f64 = 0.00024;
pub const MCCROSKEY_SLOPE_MAX_ERROR_PER_DEG: f64 = 0.0029;

pub const LADSON_1988_NASA_TM_4074: ReferenceSource = ReferenceSource {
    id: "nasa_tm_4074_ladson_1988_tripped",
    airfoil: "NACA 0012",
    citation: "Ladson, C. L., Effects of Independent Variation of Mach and Reynolds Numbers on the Low-Speed Aerodynamic Characteristics of the NACA 0012 Airfoil Section, NASA TM-4074, October 1988; NASA TMR 2DN00 CLCD_Ladson_expdata.dat",
    url: "https://ntrs.nasa.gov/citations/19880019495",
    reynolds: 6_000_000.0,
    mach: 0.15,
};

pub const MCCROSKEY_1987_NASA_TM_100019: ReferenceSource = ReferenceSource {
    id: "nasa_tm_100019_mccroskey_1987_group1",
    airfoil: "NACA 0012",
    citation: "McCroskey, W. J., A Critical Assessment of Wind Tunnel Results for the NACA 0012 Airfoil, NASA TM-100019, October 1987 (AGARD CP-429, July 1988)",
    url: "https://ntrs.nasa.gov/citations/19880002254",
    reynolds: 6_000_000.0,
    mach: 0.15,
};

pub const NASA_TMR_2DN00_SSTM: ReferenceSource = ReferenceSource {
    id: "nasa_tmr_2dn00_sstm_3codes",
    airfoil: "NACA 0012",
    citation: "NASA Langley Turbulence Modeling Resource, 2DN00: 2D NACA 0012 Airfoil Validation Case, SSTm Model Results (CFL3D, FUN3D, NTS on 897x257 grid)",
    url: "https://tmbwg.github.io/turbmodels/naca0012_val_sst.html",
    reynolds: 6_000_000.0,
    mach: 0.15,
};

const LADSON_GRIT_80: [LadsonDataPoint; 17] = [
    LadsonDataPoint {
        alpha_deg: -4.04,
        cl: -0.4417,
        cd: 0.00871,
    },
    LadsonDataPoint {
        alpha_deg: -2.14,
        cl: -0.2385,
        cd: 0.00800,
    },
    LadsonDataPoint {
        alpha_deg: -0.05,
        cl: -0.0126,
        cd: 0.00809,
    },
    LadsonDataPoint {
        alpha_deg: 2.05,
        cl: 0.2125,
        cd: 0.00816,
    },
    LadsonDataPoint {
        alpha_deg: 4.04,
        cl: 0.4316,
        cd: 0.00823,
    },
    LadsonDataPoint {
        alpha_deg: 6.09,
        cl: 0.6546,
        cd: 0.00885,
    },
    LadsonDataPoint {
        alpha_deg: 8.30,
        cl: 0.8873,
        cd: 0.01050,
    },
    LadsonDataPoint {
        alpha_deg: 10.12,
        cl: 1.0707,
        cd: 0.01201,
    },
    LadsonDataPoint {
        alpha_deg: 11.13,
        cl: 1.1685,
        cd: 0.01239,
    },
    LadsonDataPoint {
        alpha_deg: 12.12,
        cl: 1.2605,
        cd: 0.01332,
    },
    LadsonDataPoint {
        alpha_deg: 13.08,
        cl: 1.3455,
        cd: 0.01503,
    },
    LadsonDataPoint {
        alpha_deg: 14.22,
        cl: 1.4365,
        cd: 0.01625,
    },
    LadsonDataPoint {
        alpha_deg: 15.26,
        cl: 1.5129,
        cd: 0.01900,
    },
    LadsonDataPoint {
        alpha_deg: 16.30,
        cl: 1.5739,
        cd: 0.02218,
    },
    LadsonDataPoint {
        alpha_deg: 17.13,
        cl: 1.6116,
        cd: 0.02560,
    },
    LadsonDataPoint {
        alpha_deg: 18.02,
        cl: 0.9967,
        cd: 0.18785,
    },
    LadsonDataPoint {
        alpha_deg: 19.08,
        cl: 1.1358,
        cd: 0.27292,
    },
];

const LADSON_GRIT_120: [LadsonDataPoint; 18] = [
    LadsonDataPoint {
        alpha_deg: -4.01,
        cl: -0.4466,
        cd: 0.00843,
    },
    LadsonDataPoint {
        alpha_deg: -2.12,
        cl: -0.2425,
        cd: 0.00789,
    },
    LadsonDataPoint {
        alpha_deg: -0.01,
        cl: -0.0120,
        cd: 0.00811,
    },
    LadsonDataPoint {
        alpha_deg: 0.01,
        cl: -0.0122,
        cd: 0.00804,
    },
    LadsonDataPoint {
        alpha_deg: 2.15,
        cl: 0.2236,
        cd: 0.00823,
    },
    LadsonDataPoint {
        alpha_deg: 4.11,
        cl: 0.4397,
        cd: 0.00879,
    },
    LadsonDataPoint {
        alpha_deg: 6.01,
        cl: 0.6487,
        cd: 0.00842,
    },
    LadsonDataPoint {
        alpha_deg: 8.08,
        cl: 0.8701,
        cd: 0.00995,
    },
    LadsonDataPoint {
        alpha_deg: 10.10,
        cl: 1.0775,
        cd: 0.01175,
    },
    LadsonDataPoint {
        alpha_deg: 11.23,
        cl: 1.1849,
        cd: 0.01248,
    },
    LadsonDataPoint {
        alpha_deg: 12.13,
        cl: 1.2720,
        cd: 0.01282,
    },
    LadsonDataPoint {
        alpha_deg: 13.26,
        cl: 1.3699,
        cd: 0.01408,
    },
    LadsonDataPoint {
        alpha_deg: 14.30,
        cl: 1.4571,
        cd: 0.01628,
    },
    LadsonDataPoint {
        alpha_deg: 15.27,
        cl: 1.5280,
        cd: 0.01790,
    },
    LadsonDataPoint {
        alpha_deg: 16.16,
        cl: 1.5838,
        cd: 0.02093,
    },
    LadsonDataPoint {
        alpha_deg: 17.24,
        cl: 1.6347,
        cd: 0.02519,
    },
    LadsonDataPoint {
        alpha_deg: 18.18,
        cl: 1.1886,
        cd: 0.25194,
    },
    LadsonDataPoint {
        alpha_deg: 19.25,
        cl: 1.1888,
        cd: 0.28015,
    },
];

const LADSON_GRIT_180: [LadsonDataPoint; 18] = [
    LadsonDataPoint {
        alpha_deg: -3.99,
        cl: -0.4363,
        cd: 0.00871,
    },
    LadsonDataPoint {
        alpha_deg: -1.98,
        cl: -0.2213,
        cd: 0.00792,
    },
    LadsonDataPoint {
        alpha_deg: -0.03,
        cl: -0.0115,
        cd: 0.00803,
    },
    LadsonDataPoint {
        alpha_deg: 0.04,
        cl: -0.0013,
        cd: 0.00811,
    },
    LadsonDataPoint {
        alpha_deg: 2.00,
        cl: 0.2213,
        cd: 0.00814,
    },
    LadsonDataPoint {
        alpha_deg: 4.06,
        cl: 0.4365,
        cd: 0.00814,
    },
    LadsonDataPoint {
        alpha_deg: 6.09,
        cl: 0.6558,
        cd: 0.00851,
    },
    LadsonDataPoint {
        alpha_deg: 8.09,
        cl: 0.8689,
        cd: 0.00985,
    },
    LadsonDataPoint {
        alpha_deg: 10.18,
        cl: 1.0809,
        cd: 0.01165,
    },
    LadsonDataPoint {
        alpha_deg: 11.13,
        cl: 1.1731,
        cd: 0.01247,
    },
    LadsonDataPoint {
        alpha_deg: 12.10,
        cl: 1.2644,
        cd: 0.01299,
    },
    LadsonDataPoint {
        alpha_deg: 13.31,
        cl: 1.3676,
        cd: 0.01408,
    },
    LadsonDataPoint {
        alpha_deg: 14.08,
        cl: 1.4316,
        cd: 0.01533,
    },
    LadsonDataPoint {
        alpha_deg: 15.24,
        cl: 1.5169,
        cd: 0.01870,
    },
    LadsonDataPoint {
        alpha_deg: 16.33,
        cl: 1.5855,
        cd: 0.02186,
    },
    LadsonDataPoint {
        alpha_deg: 17.13,
        cl: 1.6219,
        cd: 0.02513,
    },
    LadsonDataPoint {
        alpha_deg: 18.21,
        cl: 1.0104,
        cd: 0.25899,
    },
    LadsonDataPoint {
        alpha_deg: 19.27,
        cl: 1.0664,
        cd: 0.43446,
    },
];

fn source_is_valid(source: ReferenceSource) -> bool {
    !source.id.is_empty()
        && !source.airfoil.is_empty()
        && !source.citation.is_empty()
        && !source.url.is_empty()
        && source.reynolds.is_finite()
        && source.reynolds > 0.0
        && source.mach.is_finite()
        && (0.0..1.0).contains(&source.mach)
}

pub fn compare_coefficient(
    expected: UncertainValue,
    measured: UncertainValue,
) -> Option<CoefficientComparison> {
    if !expected.is_valid() || !measured.is_valid() {
        return None;
    }
    let signed_error = measured.value - expected.value;
    let combined_uncertainty = if measured.uncertainty == 0.0 {
        expected.uncertainty
    } else if expected.uncertainty == 0.0 {
        measured.uncertainty
    } else {
        expected.uncertainty.hypot(measured.uncertainty)
    };
    if !signed_error.is_finite() || !combined_uncertainty.is_finite() {
        return None;
    }
    let absolute_error = signed_error.abs();
    let relative_error = (expected.value != 0.0)
        .then(|| absolute_error / expected.value.abs())
        .filter(|value| value.is_finite());
    let normalized_error = (combined_uncertainty > 0.0)
        .then(|| absolute_error / combined_uncertainty)
        .filter(|value| value.is_finite());
    Some(CoefficientComparison {
        expected,
        measured,
        signed_error,
        absolute_error,
        relative_error,
        combined_uncertainty,
        normalized_error,
        within_reference_uncertainty: absolute_error <= expected.uncertainty,
        measured_within_reference_uncertainty: measured.uncertainty <= expected.uncertainty,
        within_uncertainty: absolute_error <= combined_uncertainty,
    })
}

pub fn verify_airfoil_reference(
    reference: AirfoilReferencePoint,
    measured_lift: UncertainValue,
    measured_drag: UncertainValue,
) -> Option<AirfoilVerification> {
    if !source_is_valid(reference.source)
        || !reference.alpha_deg.is_finite()
        || !reference.lift.is_valid()
        || !reference.drag.is_valid()
        || reference.drag.value < 0.0
        || measured_drag.value < 0.0
    {
        return None;
    }
    let lift = compare_coefficient(reference.lift, measured_lift)?;
    let drag = compare_coefficient(reference.drag, measured_drag)?;
    Some(AirfoilVerification {
        source: reference.source,
        alpha_deg: reference.alpha_deg,
        lift,
        drag,
        passed: lift.within_uncertainty
            && lift.measured_within_reference_uncertainty
            && drag.within_uncertainty
            && drag.measured_within_reference_uncertainty,
    })
}

pub fn ladson_series(grit: LadsonTripGrit) -> &'static [LadsonDataPoint] {
    match grit {
        LadsonTripGrit::Grit80 => &LADSON_GRIT_80,
        LadsonTripGrit::Grit120 => &LADSON_GRIT_120,
        LadsonTripGrit::Grit180 => &LADSON_GRIT_180,
    }
}

fn interpolate_ladson_series(series: &[LadsonDataPoint], alpha_deg: f64) -> Option<(f64, f64)> {
    let first = series.first()?;
    let last = series.last()?;
    if !alpha_deg.is_finite() || alpha_deg < first.alpha_deg || alpha_deg > last.alpha_deg {
        return None;
    }
    let upper = series.partition_point(|point| point.alpha_deg < alpha_deg);
    let next = series.get(upper)?;
    if next.alpha_deg == alpha_deg {
        return Some((next.cl, next.cd));
    }
    let previous = series.get(upper.checked_sub(1)?)?;
    let span = next.alpha_deg - previous.alpha_deg;
    if span <= 0.0 {
        return None;
    }
    let share = (alpha_deg - previous.alpha_deg) / span;
    let cl = previous.cl + (next.cl - previous.cl) * share;
    let cd = previous.cd + (next.cd - previous.cd) * share;
    Some((cl, cd))
}

fn three_value_bounds(values: [f64; 3]) -> Option<(f64, f64)> {
    if !values.into_iter().all(f64::is_finite) {
        return None;
    }
    let min = values[0].min(values[1]).min(values[2]);
    let max = values[0].max(values[1]).max(values[2]);
    Some((min, max))
}

pub fn ladson_tripped_envelope(alpha_deg: f64) -> Option<LadsonInterpolatedEnvelope> {
    if !alpha_deg.is_finite()
        || !(LADSON_PRESTALL_ALPHA_MIN_DEG..=LADSON_PRESTALL_ALPHA_MAX_DEG).contains(&alpha_deg)
    {
        return None;
    }
    let (cl_80, cd_80) = interpolate_ladson_series(&LADSON_GRIT_80, alpha_deg)?;
    let (cl_120, cd_120) = interpolate_ladson_series(&LADSON_GRIT_120, alpha_deg)?;
    let (cl_180, cd_180) = interpolate_ladson_series(&LADSON_GRIT_180, alpha_deg)?;
    let (cl_min, cl_max) = three_value_bounds([cl_80, cl_120, cl_180])?;
    let (cd_min, cd_max) = three_value_bounds([cd_80, cd_120, cd_180])?;
    let grit_lift_range = UncertainValue::from_range(cl_min, cl_max)?;
    let grit_drag_range = UncertainValue::from_range(cd_min, cd_max)?;
    Some(LadsonInterpolatedEnvelope {
        source: LADSON_1988_NASA_TM_4074,
        alpha_deg,
        grit_lift_range,
        grit_drag_range,
        repeatability_cl: LADSON_REPEATABILITY_CL,
        repeatability_cd: LADSON_REPEATABILITY_CD,
    })
}

pub fn mccroskey_naca0012_lift_slope(reynolds: f64, mach: f64) -> Option<UncertainValue> {
    if !reynolds.is_finite()
        || !mach.is_finite()
        || !(MCCROSKEY_RE_MIN..=MCCROSKEY_RE_MAX).contains(&reynolds)
        || !(0.0..=MCCROSKEY_MACH_MAX).contains(&mach)
    {
        return None;
    }
    let beta = (1.0 - mach * mach).sqrt();
    let slope = (0.1025 + 0.00485 * (reynolds / 1_000_000.0).log10()) / beta;
    let max_error = MCCROSKEY_SLOPE_MAX_ERROR_PER_DEG / beta;
    UncertainValue::new(slope, max_error)
}

pub fn verify_mccroskey_lift_slope(
    reynolds: f64,
    mach: f64,
    measured_slope_per_deg: UncertainValue,
) -> Option<LiftSlopeVerification> {
    let expected_slope_per_deg = mccroskey_naca0012_lift_slope(reynolds, mach)?;
    let beta = (1.0 - mach * mach).sqrt();
    let rms_standard_error_per_deg = MCCROSKEY_SLOPE_RMS_ERROR_PER_DEG / beta;
    let comparison = compare_coefficient(expected_slope_per_deg, measured_slope_per_deg)?;
    let source = ReferenceSource {
        reynolds,
        mach,
        ..MCCROSKEY_1987_NASA_TM_100019
    };
    Some(LiftSlopeVerification {
        source,
        expected_slope_per_deg,
        rms_standard_error_per_deg,
        comparison,
        passed: comparison.within_uncertainty && comparison.measured_within_reference_uncertainty,
    })
}

pub fn nasa_tmr_sstm_code_results(angle: NasaTmrNaca0012Angle) -> NasaTmrSstmCodeResults {
    match angle {
        NasaTmrNaca0012Angle::Deg0 => NasaTmrSstmCodeResults {
            alpha_deg: 0.0,
            cfl3d_cl: 0.0,
            fun3d_cl: 0.0,
            nts_cl: 0.0,
            cfl3d_cd: 0.00809,
            fun3d_cd: 0.00808,
            nts_cd: 0.00809,
        },
        NasaTmrNaca0012Angle::Deg10 => NasaTmrSstmCodeResults {
            alpha_deg: 10.0,
            cfl3d_cl: 1.0778,
            fun3d_cl: 1.0840,
            nts_cl: 1.0765,
            cfl3d_cd: 0.01236,
            fun3d_cd: 0.01253,
            nts_cd: 0.01251,
        },
        NasaTmrNaca0012Angle::Deg15 => NasaTmrSstmCodeResults {
            alpha_deg: 15.0,
            cfl3d_cl: 1.5068,
            fun3d_cl: 1.5109,
            nts_cl: 1.5100,
            cfl3d_cd: 0.02219,
            fun3d_cd: 0.02275,
            nts_cd: 0.02187,
        },
    }
}

pub fn nasa_tmr_sstm_reference(angle: NasaTmrNaca0012Angle) -> AirfoilReferencePoint {
    let results = nasa_tmr_sstm_code_results(angle);
    let (cl_min, cl_max) =
        three_value_bounds([results.cfl3d_cl, results.fun3d_cl, results.nts_cl]).unwrap();
    let (cd_min, cd_max) =
        three_value_bounds([results.cfl3d_cd, results.fun3d_cd, results.nts_cd]).unwrap();
    AirfoilReferencePoint {
        source: NASA_TMR_2DN00_SSTM,
        alpha_deg: results.alpha_deg,
        lift: UncertainValue::from_range(cl_min, cl_max).unwrap(),
        drag: UncertainValue::from_range(cd_min, cd_max).unwrap(),
    }
}

pub fn verify_nasa_tmr_sstm(
    angle: NasaTmrNaca0012Angle,
    measured_lift: UncertainValue,
    measured_drag: UncertainValue,
) -> Option<AirfoilVerification> {
    let reference = nasa_tmr_sstm_reference(angle);
    verify_airfoil_reference(reference, measured_lift, measured_drag)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ladson_tripped_envelope_keeps_grit_spread_and_repeatability_separate() {
        let envelope = ladson_tripped_envelope(10.0).unwrap();
        assert_eq!(envelope.source, LADSON_1988_NASA_TM_4074);
        assert!((envelope.grit_lift_range.value - 1.06292).abs() < 1e-4);
        assert!(envelope.grit_lift_range.uncertainty > 0.0);
        assert!((envelope.grit_drag_range.value - 0.011703).abs() < 1e-5);
        assert!(envelope.grit_drag_range.uncertainty > 0.0);
        assert_eq!(envelope.repeatability_cl, LADSON_REPEATABILITY_CL);
        assert_eq!(envelope.repeatability_cd, LADSON_REPEATABILITY_CD);
    }

    #[test]
    fn mccroskey_lift_slope_matches_nasa_tmr_published_fit() {
        let slope = mccroskey_naca0012_lift_slope(6_000_000.0, 0.15).unwrap();
        assert!((slope.value * 10.0 - 1.074902).abs() < 1e-6);
        assert!(slope.uncertainty > MCCROSKEY_SLOPE_MAX_ERROR_PER_DEG);

        let passing = verify_mccroskey_lift_slope(
            6_000_000.0,
            0.15,
            UncertainValue::new(1.076 / 10.0, 0.0).unwrap(),
        )
        .unwrap();
        assert!(passing.passed);
        assert_eq!(passing.source.reynolds, 6_000_000.0);
        assert_eq!(passing.source.mach, 0.15);

        let failing = verify_mccroskey_lift_slope(
            6_000_000.0,
            0.15,
            UncertainValue::new(0.115, 0.0).unwrap(),
        )
        .unwrap();
        assert!(!failing.passed);
    }

    #[test]
    fn nasa_tmr_sstm_reference_envelopes_all_three_published_codes() {
        for angle in [
            NasaTmrNaca0012Angle::Deg0,
            NasaTmrNaca0012Angle::Deg10,
            NasaTmrNaca0012Angle::Deg15,
        ] {
            let codes = nasa_tmr_sstm_code_results(angle);
            for (cl, cd) in [
                (codes.cfl3d_cl, codes.cfl3d_cd),
                (codes.fun3d_cl, codes.fun3d_cd),
                (codes.nts_cl, codes.nts_cd),
            ] {
                let verification = verify_nasa_tmr_sstm(
                    angle,
                    UncertainValue::new(cl, 0.0).unwrap(),
                    UncertainValue::new(cd, 0.0).unwrap(),
                )
                .unwrap();
                assert!(verification.passed);
            }
        }

        let reference_10 = nasa_tmr_sstm_reference(NasaTmrNaca0012Angle::Deg10);
        assert!((reference_10.lift.lower_bound() - 1.0765).abs() < 1e-12);
        assert!((reference_10.lift.upper_bound() - 1.0840).abs() < 1e-12);
        assert!((reference_10.drag.lower_bound() - 0.01236).abs() < 1e-12);
        assert!((reference_10.drag.upper_bound() - 0.01253).abs() < 1e-12);

        let outside = verify_nasa_tmr_sstm(
            NasaTmrNaca0012Angle::Deg10,
            UncertainValue::new(1.095, 0.0).unwrap(),
            UncertainValue::new(0.01245, 0.0).unwrap(),
        )
        .unwrap();
        assert!(!outside.passed);
    }

    #[test]
    fn combined_uncertainty_uses_root_sum_square_and_rejects_inflated_measured_uncertainty() {
        let reference = nasa_tmr_sstm_reference(NasaTmrNaca0012Angle::Deg10);
        let verification = verify_airfoil_reference(
            reference,
            UncertainValue::new(1.084, 0.003).unwrap(),
            UncertainValue::new(0.01245, 0.0).unwrap(),
        )
        .unwrap();
        let expected_combined = 0.00375_f64.hypot(0.003);
        assert!((verification.lift.combined_uncertainty - expected_combined).abs() < 1e-12);
        assert!(verification.lift.measured_within_reference_uncertainty);
        assert!(verification.passed);

        let inflated = verify_airfoil_reference(
            reference,
            UncertainValue::new(999.0, 1000.0).unwrap(),
            UncertainValue::new(0.01245, 0.0).unwrap(),
        )
        .unwrap();
        assert!(inflated.lift.within_uncertainty);
        assert!(!inflated.lift.measured_within_reference_uncertainty);
        assert!(!inflated.passed);
    }

    #[test]
    fn rejects_out_of_range_and_non_finite_inputs() {
        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(UncertainValue::new(invalid, 0.01).is_none());
            assert!(UncertainValue::new(1.0, invalid).is_none());
            assert!(ladson_tripped_envelope(invalid).is_none());
            assert!(mccroskey_naca0012_lift_slope(invalid, 0.15).is_none());
            assert!(mccroskey_naca0012_lift_slope(6_000_000.0, invalid).is_none());
        }
        assert!(UncertainValue::new(1.0, -0.001).is_none());
        assert!(UncertainValue::from_range(2.0, 1.0).is_none());
        assert!(ladson_tripped_envelope(-4.0).is_none());
        assert!(ladson_tripped_envelope(18.0).is_none());
        assert!(mccroskey_naca0012_lift_slope(1_000_000.0, 0.15).is_none());
        assert!(mccroskey_naca0012_lift_slope(10_000_000.0, 0.15).is_none());
        assert!(mccroskey_naca0012_lift_slope(6_000_000.0, -0.01).is_none());
        assert!(mccroskey_naca0012_lift_slope(6_000_000.0, 0.31).is_none());
        assert!(mccroskey_naca0012_lift_slope(6_000_000.0, 1.0).is_none());
        assert!(mccroskey_naca0012_lift_slope(6_000_000.0, 0.3).is_some());

        let invalid_source = AirfoilReferencePoint {
            source: ReferenceSource {
                reynolds: 0.0,
                ..NASA_TMR_2DN00_SSTM
            },
            ..nasa_tmr_sstm_reference(NasaTmrNaca0012Angle::Deg10)
        };
        assert!(
            verify_airfoil_reference(
                invalid_source,
                UncertainValue::new(1.08, 0.0).unwrap(),
                UncertainValue::new(0.0124, 0.0).unwrap(),
            )
            .is_none()
        );
        assert!(
            verify_nasa_tmr_sstm(
                NasaTmrNaca0012Angle::Deg10,
                UncertainValue::new(1.08, 0.0).unwrap(),
                UncertainValue::new(-0.01, 0.0).unwrap(),
            )
            .is_none()
        );
    }

    #[test]
    fn ladson_series_are_strictly_increasing_in_alpha() {
        for grit in [
            LadsonTripGrit::Grit80,
            LadsonTripGrit::Grit120,
            LadsonTripGrit::Grit180,
        ] {
            let series = ladson_series(grit);
            assert!(!series.is_empty());
            assert!(
                series
                    .windows(2)
                    .all(|pair| pair[0].alpha_deg < pair[1].alpha_deg)
            );
        }
    }
}
