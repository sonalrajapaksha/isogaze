use std::collections::{BTreeMap, BTreeSet};

use crate::{Capability, analysis::EXPECTED_VALUES_CHECK};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const EVIDENCE_VERSION: u32 = 1;
pub const REFERENCE_CASES_NEEDED: usize = 5;
pub const MISTAKES_NEEDED: usize = 3;
pub const MESHES_NEEDED: usize = 3;
const RANGE_ROUNDING: f64 = 0.01;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Absent,
    Runs,
    Verified,
}

impl Level {
    pub const fn number(self) -> u8 {
        self as u8
    }

    pub const fn is_experimental(self) -> bool {
        matches!(self, Self::Absent | Self::Runs)
    }

    pub const fn describe(self) -> &'static str {
        match self {
            Self::Absent => "Level 0, absent",
            Self::Runs => "Level 1, experimental",
            Self::Verified => "Level 2, verified",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Engine {
    pub name: String,
    pub version: String,
    pub build: String,
}

impl std::fmt::Display for Engine {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(formatter, "{} {}", self.name, self.version)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Covered {
    Between,
    AtLeastSmallest,
    AtMostLargest,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    pub value: f64,
    pub unit: String,
    pub covered: Covered,
}

impl Parameter {
    pub fn new(value: f64, unit: &str, covered: Covered) -> Self {
        Self {
            value,
            unit: unit.into(),
            covered,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Conditions {
    pub setting: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub features: BTreeMap<String, String>,
    pub parameters: BTreeMap<String, Parameter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_comparable: Option<String>,
}

impl Conditions {
    fn is_like(&self, other: &Self) -> bool {
        self.not_comparable.is_none()
            && other.not_comparable.is_none()
            && self.setting == other.setting
    }

    fn describe_setting(&self) -> String {
        let words: Vec<_> = self.setting.values().map(String::as_str).collect();
        words.join(", ")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Measure {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
}

impl Measure {
    fn named(quantity: &str) -> Self {
        Self {
            kind: match output_name(quantity) {
                Some(name) => format!("outputs/{name}"),
                None => quantity.split('/').next().unwrap_or(quantity).into(),
            },
            place: None,
        }
    }
}

pub fn output_name(quantity: &str) -> Option<&str> {
    quantity.strip_prefix("outputs/")?.strip_suffix("/value")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CapabilityUse {
    pub capability: String,
    pub engine: Engine,
    pub conditions: Conditions,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub outputs: BTreeMap<String, Measure>,
}

impl CapabilityUse {
    pub fn measure(&self, quantity: &str) -> Measure {
        output_name(quantity)
            .and_then(|name| self.outputs.get(name).cloned())
            .unwrap_or_else(|| Measure::named(quantity))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CaseSet {
    Known,
    HeldOut,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub quantity: String,
    pub unit: String,
    pub value: f64,
    pub relative_tolerance: f64,
    pub source: String,
    pub set: CaseSet,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Comparison {
    pub reference: Reference,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measure: Option<Measure>,
    pub measured: Option<f64>,
}

impl Comparison {
    fn measure(&self) -> Measure {
        self.measure
            .clone()
            .unwrap_or_else(|| Measure::named(&self.reference.quantity))
    }

    pub fn relative_error(&self) -> Option<f64> {
        self.measured
            .map(|measured| (measured - self.reference.value) / self.reference.value.abs())
            .filter(|error| error.is_finite())
    }

    pub fn agrees(&self) -> bool {
        self.relative_error()
            .is_some_and(|error| error.abs() <= self.reference.relative_tolerance)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StudyBasis {
    Reference,
    Differences,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StudyPoint {
    pub size: f64,
    pub measured: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MeshStudy {
    pub quantity: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measure: Option<Measure>,
    pub against: StudyBasis,
    pub reference: Option<f64>,
    pub expected_order: f64,
    pub order_tolerance: f64,
    pub points: Vec<StudyPoint>,
}

impl MeshStudy {
    fn measures(&self, kind: &str) -> bool {
        self.measure
            .clone()
            .unwrap_or_else(|| Measure::named(&self.quantity))
            .kind
            == kind
    }

    fn errors(&self) -> Option<Vec<(f64, f64)>> {
        let refined = self
            .points
            .windows(2)
            .all(|pair| pair[1].size > 0. && pair[1].size < pair[0].size);
        if self.points.len() < MESHES_NEEDED || !refined {
            return None;
        }
        let errors: Vec<_> = match self.against {
            StudyBasis::Reference => {
                let reference = self.reference?;
                self.points
                    .iter()
                    .map(|point| (point.size, (point.measured - reference).abs()))
                    .collect()
            }
            StudyBasis::Differences => self
                .points
                .windows(2)
                .map(|pair| (pair[0].size, (pair[0].measured - pair[1].measured).abs()))
                .collect(),
        };
        errors
            .iter()
            .all(|(_, error)| error.is_finite() && *error > 0.)
            .then_some(errors)
    }

    pub fn order(&self) -> Option<f64> {
        let errors = self.errors()?;
        if self.against == StudyBasis::Differences {
            return self.order_from_differences();
        }
        let logs: Vec<_> = errors
            .iter()
            .map(|(size, error)| (size.ln(), error.ln()))
            .collect();
        let count = logs.len() as f64;
        let mean = |pick: fn(&(f64, f64)) -> f64| logs.iter().map(pick).sum::<f64>() / count;
        let (x, y) = (mean(|log| log.0), mean(|log| log.1));
        let rise: f64 = logs.iter().map(|log| (log.0 - x) * (log.1 - y)).sum();
        let run: f64 = logs.iter().map(|log| (log.0 - x).powi(2)).sum();
        Some(rise / run)
    }

    fn order_from_differences(&self) -> Option<f64> {
        let [.., coarse, medium, fine] = self.points.as_slice() else {
            return None;
        };
        let wanted =
            ((coarse.measured - medium.measured) / (medium.measured - fine.measured)).abs();
        let ratio = |order: f64| {
            (coarse.size.powf(order) - medium.size.powf(order))
                / (medium.size.powf(order) - fine.size.powf(order))
        };
        let (mut low, mut high) = (1e-3, 20.);
        if !(ratio(low)..=ratio(high)).contains(&wanted) {
            return None;
        }
        for _ in 0..80 {
            let middle = (low + high) / 2.;
            if ratio(middle) < wanted {
                low = middle;
            } else {
                high = middle;
            }
        }
        Some((low + high) / 2.)
    }

    pub fn shows_the_expected_order(&self) -> bool {
        self.errors()
            .is_some_and(|errors| errors.windows(2).all(|pair| pair[1].1 < pair[0].1))
            && self
                .order()
                .is_some_and(|order| order >= self.expected_order - self.order_tolerance)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CaseOutcome {
    Reference {
        comparisons: Vec<Comparison>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        failures: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mesh_study: Option<Box<MeshStudy>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        time_study: Option<Box<MeshStudy>>,
    },
    Mistake {
        mistake: String,
        flagged_by: String,
        found: bool,
        detail: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CaseEvidence {
    pub name: String,
    pub set: CaseSet,
    pub case_sha256: String,
    pub engine: Engine,
    pub recorded_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conditions: Option<Conditions>,
    pub outcome: CaseOutcome,
}

impl CaseEvidence {
    pub fn passed(&self) -> bool {
        match &self.outcome {
            CaseOutcome::Reference {
                comparisons,
                failures,
                mesh_study,
                time_study,
            } => {
                failures.is_empty()
                    && !comparisons.is_empty()
                    && comparisons.iter().all(Comparison::agrees)
                    && [mesh_study, time_study]
                        .into_iter()
                        .flatten()
                        .all(|study| study.shows_the_expected_order())
            }
            CaseOutcome::Mistake {
                found, flagged_by, ..
            } => *found && flagged_by != EXPECTED_VALUES_CHECK,
        }
    }

    fn is_reference(&self) -> bool {
        matches!(self.outcome, CaseOutcome::Reference { .. })
    }

    fn comparisons(&self) -> &[Comparison] {
        match &self.outcome {
            CaseOutcome::Reference { comparisons, .. } => comparisons,
            CaseOutcome::Mistake { .. } => &[],
        }
    }

    fn confirms(&self, kind: &str) -> bool {
        self.comparisons()
            .iter()
            .any(|comparison| comparison.measure().kind == kind)
    }

    fn studies(&self, kind: &str, pick: fn(&CaseOutcome) -> Option<&MeshStudy>) -> bool {
        pick(&self.outcome).is_some_and(|study| study.measures(kind))
    }
}

fn mesh_study(outcome: &CaseOutcome) -> Option<&MeshStudy> {
    match outcome {
        CaseOutcome::Reference { mesh_study, .. } => mesh_study.as_deref(),
        CaseOutcome::Mistake { .. } => None,
    }
}

fn time_study(outcome: &CaseOutcome) -> Option<&MeshStudy> {
    match outcome {
        CaseOutcome::Reference { time_study, .. } => time_study.as_deref(),
        CaseOutcome::Mistake { .. } => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct QuantityProof {
    pub kind: String,
    pub cases: usize,
    pub mesh_study: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_study: Option<bool>,
}

impl QuantityProof {
    fn gap(&self) -> Option<String> {
        let kind = &self.kind;
        if self.cases < REFERENCE_CASES_NEEDED {
            Some(format!(
                "{} reference cases confirm {kind}, and level 2 needs {REFERENCE_CASES_NEEDED}",
                self.cases
            ))
        } else if !self.mesh_study {
            Some(format!("no mesh study of {kind} shows the expected order"))
        } else if self.time_study == Some(false) {
            Some(format!("no time study of {kind} shows the expected order"))
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CapabilityEvidence {
    pub version: u32,
    pub capability: String,
    pub cases: Vec<CaseEvidence>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RangeBound {
    pub unit: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum: Option<f64>,
}

impl RangeBound {
    fn contains(&self, value: f64) -> bool {
        let slack = |bound: f64| bound.abs() * RANGE_ROUNDING;
        value.is_finite()
            && self.minimum.is_none_or(|low| value >= low - slack(low))
            && self.maximum.is_none_or(|high| value <= high + slack(high))
    }
}

impl std::fmt::Display for RangeBound {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        match (self.minimum, self.maximum) {
            (Some(low), Some(high)) => write!(formatter, "{} to {}", short(low), short(high))?,
            (Some(low), None) => write!(formatter, "at least {}", short(low))?,
            (None, Some(high)) => write!(formatter, "at most {}", short(high))?,
            (None, None) => write!(formatter, "any value")?,
        }
        if self.unit != "1" {
            write!(formatter, " {}", self.unit)?;
        }
        Ok(())
    }
}

fn short(value: f64) -> String {
    let rounded: f64 = format!("{value:.3e}").parse().unwrap_or(value);
    rounded.to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Range {
    pub setting: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<BTreeMap<String, String>>,
    pub bounds: BTreeMap<String, RangeBound>,
    pub cases: usize,
    #[serde(default)]
    pub quantities: Vec<QuantityProof>,
    pub gaps: Vec<String>,
}

impl Range {
    fn gap(&self, conditions: &Conditions) -> Option<String> {
        if !self.features.contains(&conditions.features) {
            let words: Vec<_> = conditions
                .features
                .iter()
                .map(|(name, value)| format!("{}: {value}", name.replace('_', " ")))
                .collect();
            return Some(format!(
                "no case has this combination ({})",
                words.join("; ")
            ));
        }
        let names: BTreeSet<_> = self
            .bounds
            .keys()
            .chain(conditions.parameters.keys())
            .collect();
        names.into_iter().find_map(|name| {
            let words = name.replace('_', " ");
            match (self.bounds.get(name), conditions.parameters.get(name)) {
                (Some(bound), Some(parameter)) if bound.contains(parameter.value) => None,
                (Some(bound), Some(parameter)) => Some(format!(
                    "{words} is {}, and the cases cover {bound}",
                    short(parameter.value)
                )),
                (Some(_), None) => Some(format!("{words} is not known for this result")),
                (None, _) => Some(format!("no case covers {words}")),
            }
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Assessment {
    pub level: Level,
    pub gaps: Vec<String>,
}

impl CapabilityEvidence {
    pub fn empty(capability: &str) -> Self {
        Self {
            version: EVIDENCE_VERSION,
            capability: capability.into(),
            cases: Vec::new(),
        }
    }

    fn of_engine<'a>(&'a self, engine: &'a Engine) -> impl Iterator<Item = &'a CaseEvidence> {
        self.cases.iter().filter(move |case| case.engine == *engine)
    }

    fn passing<'a>(&'a self, engine: &'a Engine) -> impl Iterator<Item = &'a CaseEvidence> {
        self.of_engine(engine)
            .filter(|case| case.is_reference() && case.passed())
    }

    fn passing_like<'a>(
        &'a self,
        engine: &'a Engine,
        conditions: &Conditions,
    ) -> Vec<&'a CaseEvidence> {
        self.passing(engine)
            .filter(|case| {
                case.conditions
                    .as_ref()
                    .is_some_and(|known| known.is_like(conditions))
            })
            .collect()
    }

    pub fn ranges(&self, engine: &Engine) -> Vec<Range> {
        let mut kinds: Vec<&Conditions> = Vec::new();
        for conditions in self
            .passing(engine)
            .filter_map(|case| case.conditions.as_ref())
        {
            if conditions.not_comparable.is_none()
                && !kinds.iter().any(|kind| kind.is_like(conditions))
            {
                kinds.push(conditions);
            }
        }
        kinds
            .into_iter()
            .map(|kind| self.range(engine, kind))
            .collect()
    }

    fn range(&self, engine: &Engine, kind: &Conditions) -> Range {
        let cases = self.passing_like(engine, kind);
        let mut range = Range {
            setting: kind.setting.clone(),
            features: Vec::new(),
            bounds: BTreeMap::new(),
            cases: cases.len(),
            quantities: self.proofs(&cases),
            gaps: Vec::new(),
        };
        for conditions in cases.iter().filter_map(|case| case.conditions.as_ref()) {
            if !range.features.contains(&conditions.features) {
                range.features.push(conditions.features.clone());
            }
        }
        for (name, parameter) in cases
            .iter()
            .filter_map(|case| case.conditions.as_ref())
            .flat_map(|conditions| &conditions.parameters)
        {
            let known = range
                .bounds
                .entry(name.clone())
                .or_insert_with(|| bound(parameter));
            known.minimum = known.minimum.map(|low| low.min(parameter.value));
            known.maximum = known.maximum.map(|high| high.max(parameter.value));
        }
        range.gaps = self.range_gaps(engine, kind, &cases, &range);
        range
    }

    fn range_gaps(
        &self,
        engine: &Engine,
        kind: &Conditions,
        cases: &[&CaseEvidence],
        range: &Range,
    ) -> Vec<String> {
        let about = kind.describe_setting();
        let mut gaps = Vec::new();
        if cases.len() < REFERENCE_CASES_NEEDED {
            gaps.push(format!(
                "{} reference cases pass for {about}, and level 2 needs {REFERENCE_CASES_NEEDED}",
                cases.len()
            ));
            if !cases.iter().any(|case| mesh_study(&case.outcome).is_some()) {
                gaps.push(format!(
                    "no mesh study shows the expected order for {about}"
                ));
            }
        } else if range.quantities.iter().all(|proof| proof.gap().is_some()) {
            gaps.extend(
                range
                    .quantities
                    .iter()
                    .filter_map(QuantityProof::gap)
                    .map(|gap| format!("{gap} for {about}")),
            );
        }
        gaps.extend(
            self.of_engine(engine)
                .filter(|case| case.is_reference() && !case.passed())
                .filter(|case| {
                    case.conditions.as_ref().is_none_or(|conditions| {
                        conditions.is_like(kind) && range.gap(conditions).is_none()
                    })
                })
                .map(|case| format!("the reference case {} fails inside the range", case.name)),
        );
        gaps
    }

    fn proofs(&self, cases: &[&CaseEvidence]) -> Vec<QuantityProof> {
        let kinds: BTreeSet<_> = cases
            .iter()
            .flat_map(|case| case.comparisons())
            .map(|comparison| comparison.measure().kind)
            .collect();
        let needs_time_study = Capability::from_id(&self.capability)
            .is_some_and(|capability| capability == Capability::TransientConduction);
        kinds
            .into_iter()
            .map(|kind| QuantityProof {
                cases: cases.iter().filter(|case| case.confirms(&kind)).count(),
                mesh_study: cases.iter().any(|case| case.studies(&kind, mesh_study)),
                time_study: needs_time_study
                    .then(|| cases.iter().any(|case| case.studies(&kind, time_study))),
                kind,
            })
            .collect()
    }

    pub fn proven_quantities(&self, engine: &Engine) -> Vec<String> {
        let names: BTreeSet<_> = self
            .ranges(engine)
            .into_iter()
            .flat_map(|range| range.quantities)
            .filter(|proof| proof.gap().is_none())
            .map(|proof| proof.kind)
            .collect();
        names.into_iter().collect()
    }

    pub fn confirmed_names(&self) -> BTreeSet<&str> {
        self.cases
            .iter()
            .flat_map(CaseEvidence::comparisons)
            .map(|comparison| comparison.reference.quantity.as_str())
            .collect()
    }

    pub fn unit_of(&self, measure: &Measure) -> Option<&str> {
        self.cases
            .iter()
            .flat_map(CaseEvidence::comparisons)
            .find(|comparison| comparison.measure().kind == measure.kind)
            .map(|comparison| comparison.reference.unit.as_str())
    }

    pub fn largest_error(&self, engine: &Engine) -> Option<f64> {
        self.of_engine(engine)
            .filter(|case| case.is_reference() && case.passed())
            .flat_map(CaseEvidence::comparisons)
            .filter_map(|comparison| comparison.relative_error())
            .map(f64::abs)
            .reduce(f64::max)
    }

    pub fn assess(&self, engine: &Engine) -> Assessment {
        let ran = |case: &CaseEvidence| {
            case.comparisons()
                .iter()
                .any(|comparison| comparison.measured.is_some())
        };
        if self.of_engine(engine).next().is_none() {
            let others: BTreeSet<_> = self
                .cases
                .iter()
                .filter(|case| ran(case))
                .map(|case| case.engine.to_string())
                .collect();
            if others.is_empty() {
                return Assessment {
                    level: Level::Absent,
                    gaps: vec!["no case has run".into()],
                };
            }
            let others: Vec<_> = others.into_iter().collect();
            return Assessment {
                level: Level::Runs,
                gaps: vec![format!(
                    "the cases ran with another build of the engine ({}) and have not run with this build of {engine}",
                    others.join(", ")
                )],
            };
        }
        if !self.of_engine(engine).any(ran) {
            return Assessment {
                level: Level::Absent,
                gaps: vec!["no case ran from start to end".into()],
            };
        }
        let gaps = self.gaps(engine);
        Assessment {
            level: if gaps.is_empty() {
                Level::Verified
            } else {
                Level::Runs
            },
            gaps,
        }
    }

    fn gaps(&self, engine: &Engine) -> Vec<String> {
        let mut gaps = self
            .ranges(engine)
            .into_iter()
            .map(|range| range.gaps)
            .min_by_key(Vec::len)
            .unwrap_or_else(|| {
                vec![format!(
                    "no reference case with comparable conditions passes, and level 2 needs {REFERENCE_CASES_NEEDED}"
                )]
            });
        let mistakes: Vec<_> = self
            .of_engine(engine)
            .filter(|case| !case.is_reference())
            .collect();
        let found = mistakes.iter().filter(|case| case.passed()).count();
        if found < MISTAKES_NEEDED {
            gaps.push(format!(
                "{found} seeded mistakes are found, and level 2 needs {MISTAKES_NEEDED}"
            ));
        }
        gaps.extend(
            mistakes
                .iter()
                .filter(|case| !case.passed())
                .map(|case| {
                    format!(
                        "no refusal and no check that works without an expected value finds the seeded mistake {}",
                        case.name
                    )
                }),
        );
        gaps
    }

    pub fn assess_use(&self, used: &CapabilityUse) -> Assessment {
        let mut assessment = self.assess(&used.engine);
        if assessment.level < Level::Verified {
            assessment.level = Level::Runs;
            return assessment;
        }
        let gaps = if let Some(reason) = &used.conditions.not_comparable {
            vec![format!("outside the proven range: {reason}")]
        } else {
            let ranges = self.ranges(&used.engine);
            let same_setting: Vec<_> = ranges
                .iter()
                .filter(|range| range.setting == used.conditions.setting)
                .collect();
            let outside = same_setting
                .iter()
                .map(|range| range.gap(&used.conditions))
                .collect::<Vec<_>>();
            match outside.iter().position(Option::is_none) {
                Some(index) => same_setting[index].gaps.clone(),
                None => {
                    let gap = outside.into_iter().flatten().next().unwrap_or_else(|| {
                        format!("no case covers {}", used.conditions.describe_setting())
                    });
                    vec![format!("outside the proven range: {gap}")]
                }
            }
        };
        if !gaps.is_empty() {
            assessment.level = Level::Runs;
            assessment.gaps = gaps;
        }
        assessment
    }

    pub fn assess_quantity(&self, used: &CapabilityUse, quantity: &str) -> Assessment {
        let assessment = self.assess_use(used);
        if assessment.level < Level::Verified {
            return assessment;
        }
        let Measure { kind, place } = used.measure(quantity);
        let cases = self.passing_like(&used.engine, &used.conditions);
        let gap = match self.proofs(&cases).iter().find(|proof| proof.kind == kind) {
            Some(proof) => proof.gap().or_else(|| {
                let is_covered =
                    cases
                        .iter()
                        .flat_map(|case| case.comparisons())
                        .any(|comparison| {
                            let known = comparison.measure();
                            known.kind == kind && known.place == place
                        });
                (!is_covered).then(|| {
                    format!(
                        "no case confirms {kind} as a {} value",
                        place.as_deref().unwrap_or("single")
                    )
                })
            }),
            None => Some(format!("no reference case confirms {kind}")),
        };
        match gap {
            Some(gap) => Assessment {
                level: Level::Runs,
                gaps: vec![gap],
            },
            None => assessment,
        }
    }
}

fn bound(parameter: &Parameter) -> RangeBound {
    let value = Some(parameter.value);
    let (minimum, maximum) = match parameter.covered {
        Covered::Between => (value, value),
        Covered::AtLeastSmallest => (value, None),
        Covered::AtMostLargest => (None, value),
    };
    RangeBound {
        unit: parameter.unit.clone(),
        minimum,
        maximum,
    }
}
