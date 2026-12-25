use super::run::{Runner, read_document, read_json};
use crate::{GeneralCase, SolveError, SolveGrant, TwoBarArch, collapse_peak};
use isogaze_verify::{
    CaseEvidence, CaseOutcome, Comparison, Conditions, MeshStudy, Reference, StudyBasis, StudyPoint,
};
use std::{collections::BTreeMap, path::Path};

pub(super) fn run(
    runner: &Runner<'_>,
    folder: &Path,
    mut evidence: CaseEvidence,
) -> Result<CaseEvidence, SolveError> {
    let model: TwoBarArch = read_json(&folder.join("mesh.json"))?;
    let input = read_document(&folder.join("case.json"))?;
    let evaluate = |arch: TwoBarArch| {
        let case = GeneralCase::parse(&input)?;
        let path = arch.path(
            &case,
            runner.engine.docker()?,
            SolveGrant::default().limits(runner.wall_time),
            runner.token,
        )?;
        collapse_peak(&path)
    };
    if folder.join("mistake.json").is_file() {
        let mistake: super::run::Mistake = read_json(&folder.join("mistake.json"))?;
        let attempt = evaluate(model);
        let found = mistake.flagged_by == "refusal"
            && matches!(
                attempt,
                Err(SolveError::Case(_) | SolveError::InvalidCase(_) | SolveError::Unsupported(_))
            );
        evidence.outcome = CaseOutcome::Mistake {
            mistake: mistake.mistake,
            flagged_by: mistake.flagged_by,
            found,
            detail: attempt.err().map(|e| e.to_string()).unwrap_or_default(),
        };
        return Ok(evidence);
    }
    let reference: Reference = read_json(&folder.join("reference.json"))?;
    if reference.quantity != "first_peak_n" || reference.unit != "N" {
        return Err(SolveError::InvalidCase(
            "Measure first_peak_n in newtons.".into(),
        ));
    }
    let peak = evaluate(model)?.peak;
    evidence.set = reference.set;
    evidence.conditions = Some(Conditions {
        setting: BTreeMap::from([("path".into(), "shallow two-bar arch".into())]),
        ..Default::default()
    });
    let mut mesh_study = None;
    if folder.join("mesh-study.json").is_file() {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Plan {
            increments: [usize; 3],
            expected_order: f64,
            order_tolerance: f64,
        }
        let plan: Plan = read_json(&folder.join("mesh-study.json"))?;
        if plan.increments[2] != model.increments
            || !plan.increments.windows(2).all(|pair| pair[0] < pair[1])
        {
            return Err(SolveError::InvalidCase(
                "Use three increasing step counts ending at the case count.".into(),
            ));
        }
        let mut points = vec![];
        for increments in plan.increments {
            let measured = if increments == model.increments {
                peak.reaction_n
            } else {
                evaluate(TwoBarArch {
                    increments,
                    ..model
                })?
                .peak
                .reaction_n
            };
            points.push(StudyPoint {
                size: 1. / increments as f64,
                measured,
            });
        }
        mesh_study = Some(Box::new(MeshStudy {
            quantity: reference.quantity.clone(),
            measure: None,
            against: StudyBasis::Reference,
            reference: Some(reference.value),
            expected_order: plan.expected_order,
            order_tolerance: plan.order_tolerance,
            points,
        }));
    }
    evidence.outcome = CaseOutcome::Reference {
        comparisons: vec![Comparison {
            reference,
            measure: None,
            measured: Some(peak.reaction_n),
        }],
        failures: vec![],
        mesh_study,
        time_study: None,
    };
    Ok(evidence)
}
