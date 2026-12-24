use super::{ProductError, ProductModel, Requirement};
use crate::{ResultCurrency, capability::RegisteredCapability};
use isogaze_core::project::sha256_bytes;
use isogaze_verify::{CapabilityEvidence, CapabilityUse, Level, Verdict, VerificationReport};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClaimEvidence {
    pub value: f64,
    pub margin: f64,
    pub level: u8,
    pub largest_case_error: f64,
    pub verdict: Verdict,
    pub used: CapabilityUse,
    pub result_id: String,
    pub solve_signature: String,
    pub case_sha256: String,
    pub requirement_sha256: String,
    pub assumptions_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", content = "reasons", rename_all = "snake_case")]
pub enum ClaimState {
    Current,
    OutOfDate(Vec<String>),
}

pub(crate) struct ResultFacts<'a> {
    pub currency: &'a ResultCurrency,
    pub report: Option<&'a VerificationReport>,
    pub solve_signature: Option<&'a str>,
    pub value: Option<f64>,
}

pub(crate) fn stored_evidence(
    used: &CapabilityUse,
) -> Result<&'static CapabilityEvidence, ProductError> {
    RegisteredCapability::find(&used.capability)
        .map(RegisteredCapability::evidence)
        .map_err(|error| ProductError::ClaimRefused(vec![error.to_string()]))
}

pub(crate) fn judge<'e>(
    model: &ProductModel,
    requirement_id: &str,
    facts: &ResultFacts,
    evidence: impl Fn(&CapabilityUse) -> Result<&'e CapabilityEvidence, ProductError>,
) -> Result<ClaimEvidence, ProductError> {
    let refuse = |reason: String| ProductError::ClaimRefused(vec![reason]);
    let (entry, requirement) = model.requirement(requirement_id)?;
    if !entry.is_confirmed() {
        return Err(refuse(format!(
            "an engineer has not confirmed {requirement_id}"
        )));
    }
    match facts.currency {
        ResultCurrency::Current => {}
        ResultCurrency::NoPipeline => {
            return Err(refuse(
                "the project has no pipeline, so its result has no recorded origin".into(),
            ));
        }
        ResultCurrency::OutOfDate(reason) | ResultCurrency::Unknown(reason) => {
            return Err(refuse(format!("the result is out of date: {reason}")));
        }
    }
    let (Some(report), Some(solve_signature)) = (facts.report, facts.solve_signature) else {
        return Err(refuse("the project has no finished result".into()));
    };
    if report.verdict == Verdict::Fail {
        return Err(refuse("the result failed its verification".into()));
    }
    let used = report.capability.as_ref().ok_or_else(|| {
        refuse("the report does not record which capability made the result".into())
    })?;
    let evidence = evidence(used)?;
    if facts.value.is_none() {
        return Err(refuse(missing_quantity(
            used,
            evidence,
            &requirement.quantity,
        )));
    }
    let assessment = evidence.assess_quantity(used, &requirement.quantity);
    if assessment.level < Level::Verified {
        return Err(ProductError::ClaimRefused(
            std::iter::once(format!(
                "{} is at level {} for this result, and a claim needs level 2",
                used.capability,
                assessment.level.number()
            ))
            .chain(assessment.gaps)
            .collect(),
        ));
    }
    let proven_unit = evidence.unit_of(&used.measure(&requirement.quantity));
    if proven_unit != Some(requirement.unit.as_str()) {
        return Err(refuse(format!(
            "{} is in {}, not in {}",
            requirement.quantity,
            proven_unit.unwrap_or("an unknown unit"),
            requirement.unit
        )));
    }
    let value = facts
        .value
        .filter(|value| value.is_finite())
        .ok_or_else(|| refuse(format!("the result has no {}", requirement.quantity)))?;
    let largest_case_error = evidence.largest_error(&used.engine).unwrap_or_default();
    let margin = requirement.margin(value);
    if margin < largest_case_error {
        return Err(refuse(format!(
            "the margin is {:.2}%, and it must be at least {:.2}%, the largest error in the reference cases",
            100. * margin,
            100. * largest_case_error
        )));
    }
    Ok(ClaimEvidence {
        value,
        margin,
        level: assessment.level.number(),
        largest_case_error,
        verdict: report.verdict,
        used: used.clone(),
        result_id: report.result.id.clone(),
        solve_signature: solve_signature.into(),
        case_sha256: report.provenance.case_id.clone(),
        requirement_sha256: requirement_sha256(requirement),
        assumptions_sha256: model.assumptions_sha256(),
    })
}

fn missing_quantity(used: &CapabilityUse, evidence: &CapabilityEvidence, quantity: &str) -> String {
    let known: Vec<_> = if used.outputs.is_empty() {
        evidence
            .confirmed_names()
            .into_iter()
            .map(String::from)
            .collect()
    } else {
        used.outputs
            .iter()
            .map(|(name, measure)| format!("outputs/{name}/value ({})", measure.kind))
            .collect()
    };
    format!(
        "the result has no quantity {quantity}. Use one of these names: {}",
        known.join(", ")
    )
}

fn requirement_sha256(requirement: &Requirement) -> String {
    sha256_bytes(&serde_json::to_vec(requirement).expect("a requirement is plain data"))
}

impl ClaimState {
    pub(crate) fn of(stored: &ClaimEvidence, now: Result<ClaimEvidence, ProductError>) -> Self {
        let now = match now {
            Ok(now) => now,
            Err(ProductError::ClaimRefused(reasons)) => return Self::OutOfDate(reasons),
            Err(error) => return Self::OutOfDate(vec![error.to_string()]),
        };
        let changed = [
            ("the case", stored.case_sha256 != now.case_sha256),
            (
                "the solved result",
                stored.solve_signature != now.solve_signature || stored.result_id != now.result_id,
            ),
            ("the engine", stored.used.engine != now.used.engine),
            (
                "the requirement",
                stored.requirement_sha256 != now.requirement_sha256,
            ),
            (
                "the assumptions",
                stored.assumptions_sha256 != now.assumptions_sha256,
            ),
            (
                "the value or its margin",
                stored.value != now.value || stored.margin != now.margin,
            ),
        ];
        let reasons: Vec<_> = changed
            .into_iter()
            .filter(|(_, changed)| *changed)
            .map(|(what, _)| format!("{what} changed after the claim was made"))
            .collect();
        if reasons.is_empty() {
            Self::Current
        } else {
            Self::OutOfDate(reasons)
        }
    }
}
