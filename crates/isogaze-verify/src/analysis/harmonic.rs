use crate::{CheckOutcome, ReportCheck, ReportError, Verdict, check_outcome, measurement};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct HarmonicLimits {
    pub highest_mode_to_range: f64,
    pub missing_part_of_response: f64,
    pub midside_deviation: f64,
    pub amplitude_to_size: f64,
}

pub fn modes_cover_range(
    highest_mode_hz: f64,
    to_hz: f64,
    limits: &HarmonicLimits,
) -> Result<ReportCheck, ReportError> {
    let ratio = highest_mode_hz / to_hz;
    ReportCheck::new(
        "harmonic.modes-cover-range",
        1,
        "Divide the highest computed natural frequency by the highest frequency of the range.",
        limits.highest_mode_to_range,
        check_outcome(
            ratio.is_finite() && ratio >= limits.highest_mode_to_range,
            "The computed modes reach far enough above the frequency range.",
            "The computed modes end too close to the frequency range or inside it. Ask for more modes in the frequency step.",
            vec![
                measurement("highest_mode", "Hz", highest_mode_hz),
                measurement("highest_mode_to_range", "1", ratio),
            ],
        ),
    )
}

pub fn missing_modes(
    missing_part: f64,
    limits: &HarmonicLimits,
) -> Result<ReportCheck, ReportError> {
    ReportCheck::new(
        "harmonic.missing-modes",
        1,
        "Solve the same load as a static step and with the modes at almost zero frequency. The difference is the part that the missing modes carry. Divide it by each requested response, but at least by a thousandth of the largest response of the body, and take the largest quotient.",
        limits.missing_part_of_response,
        check_outcome(
            missing_part.is_finite() && missing_part <= limits.missing_part_of_response,
            "The missing modes carry only a small part of the response.",
            "The missing modes carry a noticeable part of the response. Ask for more modes in the frequency step.",
            vec![measurement("missing_part_of_response", "1", missing_part)],
        ),
    )
}

pub fn damping_source(ratio: f64, source: Option<&str>) -> Result<ReportCheck, ReportError> {
    let evidence = vec![measurement("damping_ratio", "1", ratio)];
    ReportCheck::new(
        "harmonic.damping-source",
        1,
        "Require a source for the damping ratio, because the height of a resonance is inversely proportional to it.",
        (),
        match source {
            Some(source) => CheckOutcome {
                verdict: Verdict::Pass,
                reason: format!("The case names the source of the damping: {source}"),
                evidence,
            },
            None => CheckOutcome {
                verdict: Verdict::Warn,
                reason: "The case gives no source for the damping. The height of each resonance depends directly on this value.".into(),
                evidence,
            },
        },
    )
}

pub fn small_amplitude(
    amplitude_m: f64,
    size_m: f64,
    limits: &HarmonicLimits,
) -> Result<ReportCheck, ReportError> {
    let ratio = amplitude_m / size_m;
    ReportCheck::new(
        "harmonic.small-amplitude",
        1,
        "Divide the largest amplitude in the range by the largest dimension of the model. The linear method ignores the change of shape.",
        limits.amplitude_to_size,
        check_outcome(
            ratio.is_finite() && ratio <= limits.amplitude_to_size,
            "The amplitude is small against the size of the model.",
            "The amplitude is too large for a linear response.",
            vec![
                measurement("largest_amplitude", "m", amplitude_m),
                measurement("amplitude_to_size", "1", ratio),
            ],
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: HarmonicLimits = HarmonicLimits {
        highest_mode_to_range: 1.5,
        missing_part_of_response: 0.02,
        midside_deviation: 0.3,
        amplitude_to_size: 0.1,
    };

    fn verdict(check: Result<ReportCheck, ReportError>) -> Verdict {
        check.unwrap().outcome.verdict
    }

    #[test]
    fn too_few_modes_are_flagged() {
        assert_eq!(
            verdict(modes_cover_range(300., 100., &LIMITS)),
            Verdict::Pass
        );
        assert_eq!(
            verdict(modes_cover_range(120., 100., &LIMITS)),
            Verdict::Fail
        );
        assert_eq!(verdict(missing_modes(0.01, &LIMITS)), Verdict::Pass);
        assert_eq!(verdict(missing_modes(0.05, &LIMITS)), Verdict::Fail);
        assert_eq!(verdict(missing_modes(f64::NAN, &LIMITS)), Verdict::Fail);
    }

    #[test]
    fn damping_without_a_source_and_a_large_amplitude_are_flagged() {
        assert_eq!(verdict(damping_source(0.02, Some("test"))), Verdict::Pass);
        assert_eq!(verdict(damping_source(0.02, None)), Verdict::Warn);
        assert_eq!(verdict(small_amplitude(0.01, 1., &LIMITS)), Verdict::Pass);
        assert_eq!(verdict(small_amplitude(0.5, 1., &LIMITS)), Verdict::Fail);
    }
}
