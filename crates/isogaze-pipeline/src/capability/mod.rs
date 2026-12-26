mod collapse;
mod conditions;
mod joint;
mod run;
mod sections;
#[cfg(test)]
pub(crate) mod tests;

pub(crate) use run::measure;
pub use run::{CapabilityRun, CaseEngine, capability_folder, run_capability};

use crate::{SolveError, Solver, stage_store::read_json};
use isogaze_core::sidecar::write_atomic;
use isogaze_verify::{
    Assessment, CapabilityEvidence, CapabilityUse, CaseSet, EVIDENCE_VERSION, Engine, Level, Range,
    VerificationReport,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{io, path::Path, sync::LazyLock};

pub const EVIDENCE_FILE: &str = "evidence.json";
pub const CASES_DIRECTORY: &str = "fixtures/capabilities";

#[derive(Debug, Clone, Copy)]
pub struct RegisteredCapability {
    pub id: &'static str,
    pub title: &'static str,
    pub solver: Solver,
    evidence: &'static str,
}

macro_rules! capabilities {
    ($($name:ident, $id:literal, $solver:ident;)*) => {
        pub const CAPABILITIES: &[RegisteredCapability] = &[$(RegisteredCapability {
            id: isogaze_verify::Capability::$name.id(),
            title: isogaze_verify::Capability::$name.title(),
            solver: Solver::$solver,
            evidence: include_str!(concat!(
                "../../../../fixtures/capabilities/", $id, "/evidence.json"
            )),
        }),*];
    };
}

capabilities! {
    LinearStaticSolid, "linear-static-solid", Calculix;
    CrackOpening, "crack-opening", Calculix;
    LimitPressure, "limit-pressure", Calculix;
    DuctileGrowth, "ductile-growth", Calculix;
    ConcreteStrength, "concrete-strength", Calculix;
    SoilStrength, "soil-strength", Calculix;
    PorousStrength, "porous-strength", Calculix;
    JointTraction, "joint-traction", Calculix;
    NaturalFrequencies, "natural-frequencies", Calculix;
    PrestressedModes, "prestressed-modes", Calculix;
    LinearBuckling, "linear-buckling", Calculix;
    HarmonicResponse, "harmonic-response", Calculix;
    TransientResponse, "transient-response", Calculix;
    RandomVibration, "random-vibration", Calculix;
    ResponseSpectrum, "response-spectrum", Calculix;
    LargeDisplacement, "large-displacement", Calculix;
    MetalPlasticity, "metal-plasticity", Calculix;
    FatigueLife, "fatigue-life", Calculix;
    FatigueAdvanced, "fatigue-advanced", Calculix;
    ReducedSections, "reduced-sections", Calculix;
    SolidElements, "solid-elements", Calculix;
    LayeredComposites, "layered-composites", Calculix;
    SectionSolidJoints, "section-solid-joints", Calculix;
    ImperfectCollapse, "imperfect-collapse", Calculix;
    SteadyConduction, "steady-conduction", Calculix;
    TransientConduction, "transient-conduction", Calculix;
    ThermalStress, "thermal-stress", Calculix;
    LinearStaticAssembly, "linear-static-assembly", Calculix;
    BondedFrictionlessContact, "bonded-frictionless-contact", Calculix;
    FrictionContact, "friction-contact", Calculix;
    BoltedJoints, "bolted-joints", Calculix;
    LaminarDuctFlow, "laminar-duct-flow", OpenFoam;
    LaminarFlowGeneral, "laminar-flow-general", OpenFoam;
    NaturalConvection, "natural-convection", OpenFoam;
    OrthotropicThermalElasticity, "orthotropic-thermal-elasticity", Calculix;
    CreepAndRateDependence, "creep-and-rate-dependence", Calculix;
    RubberFoamViscoelastic, "rubber-foam-viscoelastic", Calculix;
    UserMaterialLaws, "user-material-laws", Calculix;
}

impl RegisteredCapability {
    pub fn find(id: &str) -> Result<&'static Self, SolveError> {
        CAPABILITIES
            .iter()
            .find(|capability| capability.id == id)
            .ok_or_else(|| {
                let known: Vec<_> = CAPABILITIES.iter().map(|known| known.id).collect();
                SolveError::Unsupported(format!(
                    "capability {id:?}. The registry holds {}",
                    known.join(", ")
                ))
            })
    }

    fn index(&self) -> usize {
        CAPABILITIES
            .iter()
            .position(|capability| capability.id == self.id)
            .expect("a capability comes from the registry")
    }

    pub fn evidence(&self) -> &'static CapabilityEvidence {
        static STORED: LazyLock<Vec<CapabilityEvidence>> = LazyLock::new(|| {
            CAPABILITIES
                .iter()
                .map(|capability| {
                    parse(capability.evidence.as_bytes(), capability.id)
                        .unwrap_or_else(|_| CapabilityEvidence::empty(capability.id))
                })
                .collect()
        });
        &STORED[self.index()]
    }

    pub fn standing(&self, evidence: &CapabilityEvidence) -> CapabilityStanding {
        self.standing_with(evidence, self.solver.engine())
    }

    pub fn standing_with(
        &self,
        evidence: &CapabilityEvidence,
        engine: Engine,
    ) -> CapabilityStanding {
        let Assessment { level, gaps } = evidence.assess(&engine);
        let count = |wanted: &dyn Fn(&isogaze_verify::CaseEvidence) -> bool| {
            evidence
                .cases
                .iter()
                .filter(|case| case.engine == engine && wanted(case))
                .count()
        };
        CapabilityStanding {
            id: self.id.into(),
            title: self.title.into(),
            level: level.number(),
            level_text: level.describe().into(),
            experimental: level.is_experimental(),
            ranges: evidence.ranges(&engine),
            quantities: evidence.proven_quantities(&engine),
            largest_error: evidence.largest_error(&engine),
            passed_cases: count(&|case| case.passed()),
            failed_cases: count(&|case| !case.passed()),
            held_out_cases: count(&|case| case.set == CaseSet::HeldOut),
            engine,
            gaps,
        }
    }
}

impl Solver {
    pub fn engine(self) -> Engine {
        engine(self, self.version(), self.image())
    }
}

pub(crate) fn engine(solver: Solver, version: &str, build: &str) -> Engine {
    Engine {
        name: match solver {
            Solver::OpenFoam => "OpenFOAM",
            Solver::Calculix => "CalculiX",
            Solver::Elmer => "Elmer",
            Solver::CodeAster => "Code_Aster",
        }
        .into(),
        version: version.into(),
        build: build.into(),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CapabilityStanding {
    pub id: String,
    pub title: String,
    pub level: u8,
    pub level_text: String,
    pub experimental: bool,
    pub engine: Engine,
    pub ranges: Vec<Range>,
    pub quantities: Vec<String>,
    pub largest_error: Option<f64>,
    pub passed_cases: usize,
    pub failed_cases: usize,
    pub held_out_cases: usize,
    pub gaps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ResultStanding {
    pub capability: Option<String>,
    pub level: u8,
    pub level_text: String,
    pub experimental: bool,
    pub reasons: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<OutputStanding>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OutputStanding {
    pub name: String,
    pub kind: String,
    pub level: u8,
    pub reasons: Vec<String>,
}

impl ResultStanding {
    fn new(capability: Option<&str>, assessment: Assessment) -> Self {
        Self {
            capability: capability.map(Into::into),
            level: assessment.level.number(),
            level_text: assessment.level.describe().into(),
            experimental: assessment.level.is_experimental(),
            reasons: assessment.gaps,
            outputs: Vec::new(),
        }
    }

    pub fn of_report(report: &VerificationReport) -> Self {
        Self::of_use(report.capability.as_ref())
    }

    pub fn of_use(used: Option<&CapabilityUse>) -> Self {
        let unknown = |gap: String| Assessment {
            level: Level::Runs,
            gaps: vec![gap],
        };
        let Some(used) = used else {
            return Self::new(
                None,
                unknown("the report does not record which capability made the result".into()),
            );
        };
        let evidence = match RegisteredCapability::find(&used.capability) {
            Ok(capability) => capability.evidence(),
            Err(error) => return Self::new(Some(&used.capability), unknown(error.to_string())),
        };
        Self::judged(evidence, used)
    }

    fn judged(evidence: &CapabilityEvidence, used: &CapabilityUse) -> Self {
        let mut assessment = evidence.assess_use(used);
        let outputs: Vec<_> = used
            .outputs
            .iter()
            .map(|(name, measure)| {
                let found = evidence.assess_quantity(used, &format!("outputs/{name}/value"));
                OutputStanding {
                    name: name.clone(),
                    kind: measure.kind.clone(),
                    level: found.level.number(),
                    reasons: found.gaps,
                }
            })
            .collect();
        let is_proven = |output: &OutputStanding| output.level >= Level::Verified.number();
        if assessment.level >= Level::Verified
            && !outputs.is_empty()
            && !outputs.iter().any(is_proven)
        {
            assessment.level = Level::Runs;
            assessment.gaps = outputs
                .iter()
                .flat_map(|output| output.reasons.iter().cloned())
                .collect();
        }
        Self {
            outputs,
            ..Self::new(Some(&used.capability), assessment)
        }
    }
}

pub fn registry() -> Vec<CapabilityStanding> {
    CAPABILITIES
        .iter()
        .map(|capability| capability.standing(capability.evidence()))
        .collect()
}

fn parse(bytes: &[u8], capability: &str) -> Result<CapabilityEvidence, SolveError> {
    let evidence: CapabilityEvidence = serde_json::from_slice(bytes)
        .map_err(|error| SolveError::Failed(format!("the stored evidence: {error}")))?;
    require_own(evidence, capability)
}

fn require_own(
    evidence: CapabilityEvidence,
    capability: &str,
) -> Result<CapabilityEvidence, SolveError> {
    if evidence.version != EVIDENCE_VERSION || evidence.capability != capability {
        return Err(SolveError::Unsupported(format!(
            "the stored evidence is version {} of {}, and version {EVIDENCE_VERSION} of {capability} is needed",
            evidence.version, evidence.capability
        )));
    }
    Ok(evidence)
}

pub fn read_evidence(path: &Path, capability: &str) -> Result<CapabilityEvidence, SolveError> {
    match read_json(path) {
        Err(SolveError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
            Ok(CapabilityEvidence::empty(capability))
        }
        read => require_own(read?, capability),
    }
}

pub fn read_present_evidence(
    cases: &Path,
    capability: &str,
) -> Result<CapabilityEvidence, SolveError> {
    let directory = cases.join(capability);
    let mut evidence = read_evidence(&directory.join(EVIDENCE_FILE), capability)?;
    evidence.cases.retain(|case| {
        case.set == CaseSet::HeldOut
            || run::case_sha256(&directory.join(&case.name))
                .is_ok_and(|digest| digest == case.case_sha256)
    });
    Ok(evidence)
}

pub fn record_evidence(
    path: &Path,
    capability: &str,
    run: &CapabilityRun,
) -> Result<CapabilityEvidence, SolveError> {
    let mut evidence = read_evidence(path, capability)?;
    evidence.cases.retain(|stored| {
        let repeated = run.cases.iter().any(|case| {
            case.name == stored.name
                && (case.engine == stored.engine || case.case_sha256 != stored.case_sha256)
        });
        let replaced = run.is_whole_set
            && run
                .cases
                .iter()
                .any(|case| case.set == stored.set && case.engine == stored.engine);
        !repeated && !replaced
    });
    evidence.cases.extend(run.cases.iter().cloned());
    evidence.cases.sort_by(|a, b| {
        (a.set as u8, &a.name, &a.engine.build).cmp(&(b.set as u8, &b.name, &b.engine.build))
    });
    let mut json = serde_json::to_vec_pretty(&evidence)
        .map_err(|error| SolveError::Failed(error.to_string()))?;
    json.push(b'\n');
    write_atomic(path, &json)
        .map_err(|error| SolveError::Failed(format!("cannot write {}: {error}", path.display())))?;
    Ok(evidence)
}
