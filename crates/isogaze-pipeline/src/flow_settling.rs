use crate::{GeneralCase, SolveError, general::Quantity};
use isogaze_verify::{CheckOutcome, Evidence, ReportCheck, ReportError, Verdict};
use std::{collections::BTreeMap, fs, path::Path};

pub(crate) fn samples(iterations: u32) -> Vec<u32> {
    (0..4)
        .map(|i| iterations - (iterations / 16) * (4 - i))
        .filter(|&time| time > 0 && time < iterations)
        .collect()
}

pub(crate) fn temperature_writes(iterations: u32) -> String {
    samples(iterations)
        .iter()
        .map(|step| format!(
            "thermalHistory{step} {{ type writeObjects; libs (utilityFunctionObjects); objects (T); writeOption anyWrite; timeStart {step}; timeEnd {step}; writeControl timeStep; writeInterval 1; }}"
        ))
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) fn pressure_history(
    case: &GeneralCase,
    work: &Path,
    iterations: u32,
) -> Result<BTreeMap<String, Vec<f64>>, SolveError> {
    let mut history = BTreeMap::new();
    let times = samples(iterations);
    for output in case.outputs() {
        let Quantity::PressureDrop { from, to } = &output.quantity else {
            continue;
        };
        let values = |name: &str| -> Result<BTreeMap<u32, f64>, SolveError> {
            let directory = work.join("postProcessing").join(format!("{name}_p"));
            let file = fs::read_dir(directory)?.next().ok_or_else(|| {
                SolveError::Failed(format!("missing pressure samples for {name}"))
            })??;
            let contents = fs::read_to_string(file.path().join("surfaceFieldValue.dat"))?;
            Ok(contents
                .lines()
                .filter_map(|line| {
                    let mut fields = line.split_whitespace();
                    let time = fields.next()?.parse::<u32>().ok()?;
                    let value = fields.next()?.parse::<f64>().ok()?;
                    Some((time, value))
                })
                .collect())
        };
        let inlet = values(from.as_str())?;
        let outlet = values(to.as_str())?;
        let drops = times
            .iter()
            .chain([&iterations])
            .filter_map(|time| Some(inlet.get(time)? - outlet.get(time)?))
            .collect();
        history.insert(output.name.to_string(), drops);
    }
    Ok(history)
}

pub(crate) fn check(
    history: &BTreeMap<String, Vec<f64>>,
    outputs: &[crate::general::Output],
    patches: &[crate::Patch],
) -> Result<ReportCheck, ReportError> {
    let mut pressures = patches.iter().filter_map(|patch| patch.mean_pressure_pa);
    let pressure_floor = pressures.next().map_or(0., |first| {
        let (min, max) = pressures.fold((first, first), |(min, max), value| {
            (min.min(value), max.max(value))
        });
        (max - min) * 1e-6
    });
    let mut verdict = Verdict::NotApplicable;
    let mut reason =
        "This run has no monitored OpenFOAM pressure loss or wall heat flow.".to_string();
    let mut evidence = Vec::new();
    for (name, values) in history {
        let Some(output) = outputs.iter().find(|o| o.name.as_str() == name) else {
            verdict = Verdict::Fail;
            reason = format!("Missing the final value for {name}.");
            continue;
        };
        let limit = output.relative_accuracy / 4.;
        let min = values.iter().copied().fold(f64::INFINITY, f64::min);
        let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let floor = if matches!(output.quantity, Quantity::PressureDrop { .. }) {
            pressure_floor
        } else {
            0.
        };
        let scale = min.abs().max(max.abs()).max(floor);
        let range = if scale == 0. {
            0.
        } else {
            max / scale - min / scale
        };
        evidence.push(Evidence {
            quantity: format!("{name}_relative_range"),
            unit: "1".into(),
            value: range.is_finite().then_some(range),
        });
        evidence.push(Evidence {
            quantity: format!("{name}_allowance"),
            unit: "1".into(),
            value: Some(limit),
        });
        if values.len() != 5 || values.iter().any(|x| !x.is_finite()) {
            verdict = Verdict::Fail;
            reason = format!(
                "Five samples of {name} are needed across the final quarter. Run at least 16 iterations and retain every sample."
            );
        } else if range > limit {
            verdict = Verdict::Fail;
            reason = format!(
                "{name} varied by {:.4}% across the final quarter, above {:.4}%. Continue iterating until the output settles.",
                range * 100.,
                limit * 100.
            );
        } else if verdict == Verdict::NotApplicable {
            verdict = Verdict::Pass;
            reason =
                "Each output stayed within one quarter of its requested relative accuracy.".into();
        }
    }
    ReportCheck::new(
        "flow.output-settled",
        1,
        "Compare five samples in the last quarter with their largest magnitude, using a floor of one millionth of the patch pressure span for pressure differences.",
        0.25,
        CheckOutcome {
            verdict,
            reason,
            evidence,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RegionName, general::Output};

    fn requested(name: &str, relative_accuracy: f64) -> Output {
        Output {
            name: RegionName::new("name", name).unwrap(),
            step: None,
            expected: None,
            quantity: Quantity::PressureDrop {
                from: RegionName::new("from", "inlet").unwrap(),
                to: RegionName::new("to", "outlet").unwrap(),
            },
            relative_accuracy,
        }
    }

    #[test]
    fn late_wall_flux_steps_fail_even_when_the_last_two_readings_match() {
        let output = requested("Nu", 0.02);
        let history = [(
            "Nu".into(),
            vec![1.10346354, 1.10346354, 1.10976156, 1.10976156, 1.10976156],
        )]
        .into();
        let result = check(&history, &[output], &[]).unwrap();
        assert_eq!(result.outcome.verdict, Verdict::Fail);
    }

    #[test]
    fn equal_pressure_inlets_ignore_only_roundoff() {
        let patches = [("inlet", 100010.), ("outlet", 100010.), ("other", 100000.)].map(
            |(name, pressure)| crate::Patch {
                name: name.into(),
                faces: 1,
                area_m2: 1.,
                outward_flow_m3_s: None,
                mean_pressure_pa: Some(pressure),
            },
        );
        for (noise, expected) in [(1e-12, Verdict::Pass), (1e-7, Verdict::Fail)] {
            let history = [("drop".into(), vec![noise, -noise, 0., 0., 0.])].into();
            let result = check(&history, &[requested("drop", 0.01)], &patches).unwrap();
            assert_eq!(result.outcome.verdict, expected);
        }
    }

    #[test]
    fn pressure_loss_uses_the_requested_accuracy_and_the_entire_window() {
        let history = [("drop".into(), vec![100., 100., 100.4, 100., 100.])].into();
        for (accuracy, verdict) in [(0.01, Verdict::Fail), (0.02, Verdict::Pass)] {
            let output = requested("drop", accuracy);
            assert_eq!(
                check(&history, &[output], &[]).unwrap().outcome.verdict,
                verdict
            );
        }
    }
}
