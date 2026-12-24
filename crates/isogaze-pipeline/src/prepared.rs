use crate::{
    Case, CaseDocument, CaseError, DISK_BYTES, ExternalCase, Problem, ResultStanding, SolveError,
    Solver, calculix,
    connector::{Connector, connect},
    docker::platform,
    flow::FlowSetup,
    mesh_budget::MeshBudget,
    openfoam,
    polymesh::PolyMesh,
    publish_directory,
    solid::SolidSetup,
    solid_analysis::result_size::{StoredFields, require_room},
    tetmesh::TetMesh,
    verification::FLOW_MESH_LIMITS,
};
use isogaze_core::graph::{CancellationToken, CostClass, PipelineStage, PortType, StageOperation};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Debug, Clone)]
pub(crate) enum Setup {
    Flow(FlowSetup),
    Solid(SolidSetup),
    General(Arc<dyn Connector>),
}

#[derive(Debug, Clone)]
pub struct PreparedCase {
    pub(crate) document: CaseDocument,
    pub(crate) setup: Setup,
    pub(crate) mesh_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CaseSummary {
    pub status: &'static str,
    pub destination: PathBuf,
    pub solver: Solver,
    pub solver_version: &'static str,
    pub mesh_sha256: Option<String>,
    pub standing: ResultStanding,
}

impl PreparedCase {
    pub fn new(
        document: CaseDocument,
        mesh: Option<&Path>,
        token: &CancellationToken,
    ) -> Result<Self, SolveError> {
        match (document, mesh) {
            (CaseDocument::Structured(case), None) => Self::structured(case),
            (CaseDocument::External(case), Some(mesh)) => Self::external(case, mesh, token),
            (CaseDocument::General(case), Some(mesh)) => {
                let (setup, sha256) = connect(&case, mesh, token)?;
                Ok(Self {
                    document: CaseDocument::General(case),
                    setup,
                    mesh_sha256: Some(sha256),
                })
            }
            (CaseDocument::Structured(_), Some(_)) => Err(CaseError::MeshArgument(
                "a version 1 case builds its own mesh and accepts no mesh path",
            )
            .into()),
            (CaseDocument::External(_), None) => Err(CaseError::MeshArgument(
                "a version 2 case needs the path of an exported mesh",
            )
            .into()),
            (CaseDocument::General(_), None) => Err(CaseError::MeshArgument(
                "a version 3 case needs the path of a mesh, either exported or built in",
            )
            .into()),
        }
    }

    pub fn structured(case: Case) -> Result<Self, SolveError> {
        case.validate()?;
        let setup = FlowSetup::structured(&case)
            .map(Setup::Flow)
            .or_else(|| SolidSetup::structured(&case).map(Setup::Solid))
            .expect("every version 1 problem has a setup");
        Ok(Self {
            document: CaseDocument::Structured(case),
            setup,
            mesh_sha256: None,
        })
    }

    pub fn external(
        case: ExternalCase,
        mesh: &Path,
        token: &CancellationToken,
    ) -> Result<Self, SolveError> {
        let (setup, sha256) = match case.problem() {
            Problem::LaminarPipeFlow(flow) => {
                let mut budget = MeshBudget::new(token);
                let mesh = PolyMesh::read(mesh, &mut budget)?;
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
                (
                    Setup::Flow(FlowSetup::external(flow, mesh, &mut budget)?),
                    sha256,
                )
            }
            Problem::LinearStaticCantilever(solid) => {
                let mesh = TetMesh::read(mesh, token)?;
                case.check_regions(&mesh.regions())?;
                let sha256 = mesh.sha256.clone();
                (Setup::Solid(SolidSetup::external(solid, mesh)?), sha256)
            }
        };
        Ok(Self {
            document: CaseDocument::External(case),
            setup,
            mesh_sha256: Some(sha256),
        })
    }

    pub fn document(&self) -> &CaseDocument {
        &self.document
    }

    pub fn mesh_sha256(&self) -> Option<&str> {
        self.mesh_sha256.as_deref()
    }

    pub fn solver(&self) -> Solver {
        self.document.solver()
    }

    pub fn stage(&self) -> Result<StageOperation, SolveError> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut signature = DefaultHasher::new();
        self.solver().image().hash(&mut signature);
        platform(self.solver()).hash(&mut signature);
        self.document
            .solver_settings()?
            .to_string()
            .hash(&mut signature);
        if let Some(mesh) = &self.mesh_sha256 {
            mesh.hash(&mut signature);
        }
        Ok(StageOperation::Solve(PipelineStage {
            outputs: vec![PortType::Solution],
            cost: CostClass::External,
            content_signature: signature.finish(),
        }))
    }

    pub fn summary(&self, destination: PathBuf) -> CaseSummary {
        CaseSummary {
            status: "written",
            destination,
            solver: self.solver(),
            solver_version: self.solver().version(),
            mesh_sha256: self.mesh_sha256.clone(),
            standing: ResultStanding::of_use(Some(&self.capability_use())),
        }
    }

    pub(crate) fn require_storable_result(&self, solver: Solver) -> Result<(), SolveError> {
        match &self.setup {
            Setup::Flow(setup) => setup.require_storable_result(),
            Setup::Solid(setup) => require_room(
                &setup.points,
                &setup.elements,
                setup.constrained_nodes().values(),
                StoredFields {
                    movements: 1,
                    values_per_point: 9,
                    ..Default::default()
                },
                DISK_BYTES,
            ),
            Setup::General(connector) => connector.require_storable_result(solver, DISK_BYTES),
        }
    }

    pub(crate) fn write(&self, directory: &Path) -> Result<&'static str, SolveError> {
        match &self.setup {
            Setup::Flow(setup) => openfoam::write(setup, directory),
            Setup::Solid(setup) => calculix::write(setup, directory),
            Setup::General(connector) => connector.write(directory),
        }
    }

    pub fn write_input(&self, destination: &Path) -> Result<(), SolveError> {
        publish_directory(destination, |files| self.write(files).map(drop))
    }
}
