use super::run::{Runner, read_document, read_json};
use crate::{EndBlock, GeneralCase, SolveError, SolveGrant, general::ConditionKind};
use isogaze_verify::{CaseEvidence, CaseOutcome, Comparison, Conditions, Reference};
use std::{collections::BTreeMap, path::Path};

pub(super) fn run(
    runner: &Runner<'_>,
    folder: &Path,
    mut evidence: CaseEvidence,
) -> Result<CaseEvidence, SolveError> {
    let block: EndBlock = read_json(&folder.join("mesh.json"))?;
    let document = read_document(&folder.join("case.json"))?;
    let prepare = || {
        let case = GeneralCase::parse(&document)?;
        block.attachment_deck(&case)?;
        Ok::<_, SolveError>(case)
    };
    if folder.join("mistake.json").is_file() {
        let seed: super::run::Mistake = read_json(&folder.join("mistake.json"))?;
        let response = prepare();
        evidence.outcome = CaseOutcome::Mistake {
            mistake: seed.mistake,
            flagged_by: seed.flagged_by.clone(),
            found: seed.flagged_by == "refusal"
                && matches!(
                    response,
                    Err(SolveError::Case(_) | SolveError::InvalidCase(_))
                ),
            detail: response.err().map(|e| e.to_string()).unwrap_or_default(),
        };
        return Ok(evidence);
    }
    let case = prepare()?;
    let references: Vec<Reference> = read_json(&folder.join("reference.json"))?;
    let solve = |sample: &EndBlock| {
        runner.engine.docker()?.solve_attachment(
            sample,
            &case,
            &std::env::temp_dir(),
            SolveGrant::default().limits(runner.wall_time),
            runner.token,
        )
    };
    let result = solve(&block)?;
    let mut failures = vec![];
    let applied = case.steps()[0]
        .conditions
        .iter()
        .find_map(|c| match c.kind {
            ConditionKind::SurfaceForce { force_n } => Some(force_n[0]),
            _ => None,
        })
        .ok_or_else(|| SolveError::InvalidCase("Apply one axial tip load.".into()))?;
    if (applied + result.support_force_n).abs() > 0.001 * applied.abs() {
        failures.push("joints.equilibrium".into())
    }
    if (applied - result.cut_force_n).abs() > 0.001 * applied.abs() {
        failures.push("joints.cut-force".into())
    }
    evidence.conditions = Some(Conditions {
        setting: BTreeMap::from([("connection".into(), "beam to block".into())]),
        ..Default::default()
    });
    let mut refinement = None;
    if folder.join("mesh-study.json").is_file() {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Series {
            divisions: [usize; 3],
            expected_order: f64,
            order_tolerance: f64,
        }
        let series: Series = read_json(&folder.join("mesh-study.json"))?;
        if series.divisions[2] != block.divisions
            || !series
                .divisions
                .windows(2)
                .all(|pair| pair[0] > 0 && pair[0] < pair[1])
        {
            return Err(SolveError::InvalidCase(
                "Refine through three increasing positive counts ending on the declared end block."
                    .into(),
            ));
        }
        let mut points = vec![];
        for count in series.divisions {
            let observed = if count == block.divisions {
                result.end_motion_m
            } else {
                solve(&EndBlock {
                    divisions: count,
                    ..block
                })?
                .end_motion_m
            };
            points.push(isogaze_verify::StudyPoint {
                size: block.length_m / count as f64,
                measured: observed,
            })
        }
        refinement = Some(Box::new(isogaze_verify::MeshStudy {
            quantity: "tip_x_m".into(),
            measure: None,
            against: isogaze_verify::StudyBasis::Differences,
            reference: None,
            expected_order: series.expected_order,
            order_tolerance: series.order_tolerance,
            points,
        }))
    }
    let mut comparisons = vec![];
    for reference in references {
        let measured = match (reference.quantity.as_str(), reference.unit.as_str()) {
            ("joint_force_n", "N") => result.cut_force_n,
            ("tip_x_m", "m") => result.end_motion_m,
            _ => {
                return Err(SolveError::InvalidCase(
                    "Measure joint_force_n in N and tip_x_m in m.".into(),
                ));
            }
        };
        comparisons.push(Comparison {
            reference,
            measure: None,
            measured: Some(measured),
        })
    }
    evidence.outcome = CaseOutcome::Reference {
        comparisons,
        failures,
        mesh_study: refinement,
        time_study: None,
    };
    Ok(evidence)
}
