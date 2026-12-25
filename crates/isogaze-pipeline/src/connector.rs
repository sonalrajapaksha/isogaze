use crate::{
    BuiltMesh, CaseError, GeneralCase, MeshQuality, RegionName, Solution, SolveError,
    SolvedDataset, Solver,
    flow::FlowSetup,
    general::{ConditionKind, Interaction, Target},
    general_evidence::GeneralEvidence,
    mesh_budget::MeshBudget,
    polymesh::PolyMesh,
    prepared::Setup,
    solid::bodies_joined_by_faces,
    solid_analysis,
    solid_mesh::SolidMesh,
    verification::{FLOW_MESH_LIMITS, ResultSources},
};
use isogaze_core::graph::CancellationToken;
use isogaze_verify::{Capability, Conditions, MeshFailure, Parameter, ReportCheck};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Debug,
    path::Path,
    sync::Arc,
};

pub(crate) struct ConnectorResult {
    pub(crate) dataset: SolvedDataset,
    pub(crate) evidence: GeneralEvidence,
    pub(crate) sources: ResultSources,
}

pub(crate) trait Connector: Debug + Send + Sync {
    fn fatigue_refinement(&self) -> Result<Option<crate::PreparedCase>, SolveError> {
        Ok(None)
    }

    fn write(&self, directory: &Path) -> Result<&'static str, SolveError>;

    fn read(&self, work: &Path, log: &str, generation: u64) -> Result<ConnectorResult, SolveError>;

    fn checks(
        &self,
        solution: &Solution,
        evidence: &GeneralEvidence,
    ) -> Result<Vec<ReportCheck>, SolveError>;

    fn limits(&self) -> serde_json::Value;

    fn limitations(&self) -> Vec<String>;

    fn contact_name(&self, _index: usize) -> Option<String> {
        None
    }

    fn require_storable_result(&self, _solver: Solver, _limit: u64) -> Result<(), SolveError> {
        Ok(())
    }

    fn write_aster(&self, _directory: &Path) -> Result<&'static str, SolveError> {
        Err(SolveError::Unsupported(
            "Choose a linear static solid case for Code_Aster.".into(),
        ))
    }

    fn read_aster(
        &self,
        _work: &Path,
        _log: &str,
        _generation: u64,
    ) -> Result<ConnectorResult, SolveError> {
        Err(SolveError::Unsupported(
            "Code_Aster has no result reader for this analysis.".into(),
        ))
    }

    fn write_elmer(&self, _directory: &Path) -> Result<&'static str, SolveError> {
        Err(SolveError::Unsupported(
            "Elmer is unavailable for this analysis".into(),
        ))
    }

    fn read_elmer(
        &self,
        _work: &Path,
        _log: &str,
        _generation: u64,
    ) -> Result<ConnectorResult, SolveError> {
        Err(SolveError::Unsupported(
            "Elmer is unavailable for this analysis".into(),
        ))
    }

    fn inlet_pressure_warning(
        &self,
        _studied: Option<&str>,
    ) -> Result<Option<ReportCheck>, SolveError> {
        Ok(None)
    }

    fn conditions(&self) -> Conditions {
        Conditions {
            not_comparable: Some("the range of this analysis is not described yet".into()),
            ..Conditions::default()
        }
    }

    fn reached(&self, _evidence: &GeneralEvidence) -> BTreeMap<String, Parameter> {
        BTreeMap::new()
    }

    fn mesh_quality(&self) -> Option<MeshQuality>;

    fn mesh_failures(&self) -> Vec<MeshFailure>;
}

pub(crate) fn connect(
    case: &GeneralCase,
    mesh: &Path,
    token: &CancellationToken,
) -> Result<(Setup, String), SolveError> {
    if case.bodies().iter().any(|body| body.section.is_some()) {
        return Err(SolveError::Unsupported(
            "This route needs solid elements. Supply a reduced mesh for a section.".into(),
        ));
    }
    match case.solver() {
        Solver::Elmer | Solver::CodeAster => {
            unreachable!("the digest selects Elmer after preparing the case")
        }
        Solver::Calculix => {
            let mesh_path = mesh;
            let mesh = SolidMesh::read(mesh, token)?;
            case.check_regions(&mesh.regions())?;
            require_areas(case, &mesh)?;
            require_shared_faces(case, &mesh)?;
            let sha256 = mesh.sha256.clone();
            let connector: Arc<dyn Connector> = match case.capability() {
                Capability::LinearStaticSolid
                | Capability::SolidElements
                | Capability::CrackOpening
                | Capability::ConcreteStrength
                | Capability::SoilStrength
                | Capability::PorousStrength
                | Capability::JointTraction => Arc::new(solid_analysis::Statics::new(case, mesh)?),
                Capability::LargeDisplacement
                | Capability::MetalPlasticity
                | Capability::DuctileGrowth
                | Capability::LimitPressure
                | Capability::LinearStaticAssembly
                | Capability::BondedFrictionlessContact
                | Capability::FrictionContact
                | Capability::BoltedJoints => Arc::new(solid_analysis::Nonlinear::new(case, mesh)?),
                Capability::HarmonicResponse => {
                    Arc::new(solid_analysis::Harmonic::new(case, mesh)?)
                }
                Capability::PrestressedModes => {
                    Arc::new(solid_analysis::PrestressedModes::new(case, mesh)?)
                }
                Capability::TransientResponse => {
                    Arc::new(solid_analysis::TransientResponse::new(case, mesh)?)
                }
                Capability::RandomVibration => {
                    Arc::new(solid_analysis::RandomVibration::new(case, mesh)?)
                }
                Capability::ResponseSpectrum => {
                    Arc::new(solid_analysis::ResponseSpectrum::new(case, mesh)?)
                }
                Capability::FatigueLife | Capability::FatigueAdvanced => {
                    let built = if BuiltMesh::is_document(mesh_path) {
                        Some(BuiltMesh::read_hashed(mesh_path)?.0)
                    } else {
                        None
                    };
                    Arc::new(solid_analysis::FatigueAnalysis::new(case, mesh, built)?)
                }
                Capability::LinearBuckling => Arc::new(solid_analysis::Buckling::new(case, mesh)?),
                Capability::NaturalFrequencies => {
                    Arc::new(solid_analysis::Frequency::new(case, mesh)?)
                }
                Capability::SteadyConduction
                | Capability::TransientConduction
                | Capability::ThermalStress => Arc::new(solid_analysis::Thermal::new(case, mesh)?),
                Capability::OrthotropicThermalElasticity
                | Capability::CreepAndRateDependence
                | Capability::RubberFoamViscoelastic
                | Capability::UserMaterialLaws => {
                    Arc::new(solid_analysis::MaterialLaws::new(case, mesh)?)
                }
                other => return Err(without_connector(other)),
            };
            Ok((Setup::General(connector), sha256))
        }
        Solver::OpenFoam => {
            let mut budget = MeshBudget::new(token);
            let mesh = if BuiltMesh::is_document(mesh) {
                let (built, sha256) = BuiltMesh::read_hashed(mesh)?;
                if let Some(pipe) = built.pipe_wedge {
                    let (wedge, profile) = case.as_wedge_flow(&pipe)?;
                    let mut setup =
                        FlowSetup::structured(&wedge).expect("a wedge flow is a pipe case");
                    if profile == crate::InletProfile::FullyDeveloped {
                        setup.set_pipe_profile(pipe.radial_cells)?;
                    }
                    return Ok((Setup::Flow(setup), sha256));
                }
                let annulus = built.annulus.ok_or(CaseError::MeshArgument(
                    "a flow needs a polyMesh folder, annulus or pipe wedge",
                ))?;
                PolyMesh::annulus(annulus, sha256, &mut budget)?
            } else {
                PolyMesh::read(mesh, &mut budget)?
            };
            case.check_regions(&mesh.regions())?;
            let sha256 = mesh.sha256.clone();
            if mesh.is_tetrahedral() {
                let failures = FLOW_MESH_LIMITS.failures(&mesh.quality());
                if !failures.is_empty() {
                    return Err(SolveError::MeshQuality {
                        mesh_sha256: sha256,
                        failures,
                    });
                }
            }
            match case.capability() {
                Capability::LaminarFlowGeneral => {
                    let flow = case.as_duct_flow()?;
                    let connector =
                        crate::general_flow::GeneralFlow::new(case, flow, mesh, &mut budget)?;
                    Ok((Setup::General(Arc::new(connector)), sha256))
                }
                Capability::NaturalConvection => {
                    let connector =
                        crate::natural_convection::NaturalConvection::new(case, mesh, &mut budget)?;
                    Ok((Setup::General(Arc::new(connector)), sha256))
                }
                other => Err(without_connector(other)),
            }
        }
    }
}

fn require_areas(case: &GeneralCase, mesh: &SolidMesh) -> Result<(), CaseError> {
    let conditions = case.steps().iter().flat_map(|step| &step.conditions);
    for condition in conditions {
        let Target::Region(region) = &condition.target else {
            continue;
        };
        let needs_area = matches!(
            condition.kind,
            ConditionKind::Moment { .. }
                | ConditionKind::Pressure { .. }
                | ConditionKind::HeatFlux { .. }
                | ConditionKind::Convection { .. }
        );
        if needs_area && mesh.surface(region)?.sides.is_empty() {
            return Err(CaseError::NoArea {
                condition: condition.kind.name(),
                region: region.to_string(),
            });
        }
    }
    Ok(())
}

fn require_shared_faces(case: &GeneralCase, mesh: &SolidMesh) -> Result<(), SolveError> {
    let mut known = None;
    for interaction in case.interactions() {
        let Interaction::Bonded { bodies } = interaction else {
            continue;
        };
        let (elements, pieces) = known.get_or_insert_with(|| {
            let elements: Vec<_> = mesh.elements.iter().collect();
            (elements, bodies_joined_by_faces(&mesh.elements))
        });
        let holds = |piece: &BTreeSet<usize>, name: &RegionName| {
            case.bodies()
                .iter()
                .filter(|body| body.name == *name)
                .flat_map(|body| {
                    mesh.volumes
                        .iter()
                        .filter(|(region, _)| body.regions.contains(region))
                })
                .flat_map(|(_, cells)| cells)
                .any(|&cell| elements[cell].iter().all(|node| piece.contains(node)))
        };
        if !pieces
            .iter()
            .any(|piece| bodies.iter().all(|name| holds(piece, name)))
        {
            return Err(SolveError::InvalidMesh(format!(
                "the bodies {} are bonded in the case, but their meshes share no face. Mesh them with joins_bodies, or join them with a contact of the behaviour bonded",
                bodies
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" and ")
            )));
        }
    }
    Ok(())
}

fn without_connector(capability: Capability) -> SolveError {
    SolveError::Unsupported(format!(
        "the analysis {} is defined, but no engine is connected to it yet",
        capability.id()
    ))
}
