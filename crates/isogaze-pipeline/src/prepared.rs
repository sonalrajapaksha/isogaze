use crate::{
    Case, CaseDocument, CaseError, ExternalCase, Problem, SolveError, Solver, calculix,
    flow::FlowSetup, openfoam, polymesh::PolyMesh, solid::SolidSetup, tetmesh::TetMesh,
};
use isogaze_core::graph::{CostClass, PipelineStage, PortType, StageOperation};
use std::path::Path;

#[derive(Debug, Clone)]
pub(crate) enum Setup {
    Flow(FlowSetup),
    Solid(SolidSetup),
}

#[derive(Debug, Clone)]
pub struct PreparedCase {
    pub(crate) document: CaseDocument,
    pub(crate) setup: Setup,
    pub(crate) mesh_sha256: Option<String>,
}

impl PreparedCase {
    pub fn new(document: CaseDocument, mesh: Option<&Path>) -> Result<Self, SolveError> {
        match (document, mesh) {
            (CaseDocument::Structured(case), None) => Self::structured(case),
            (CaseDocument::External(case), Some(mesh)) => Self::external(case, mesh),
            (CaseDocument::Structured(_), Some(_)) => Err(CaseError::MeshArgument(
                "a version 1 case builds its own mesh and accepts no mesh path",
            )
            .into()),
            (CaseDocument::External(_), None) => Err(CaseError::MeshArgument(
                "a version 2 case needs the path of an exported mesh",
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

    pub fn external(case: ExternalCase, mesh: &Path) -> Result<Self, SolveError> {
        let (setup, sha256) = match case.problem() {
            Problem::LaminarPipeFlow(flow) => {
                let mesh = PolyMesh::read(mesh)?;
                case.check_regions(&mesh.regions())?;
                let sha256 = mesh.sha256.clone();
                (Setup::Flow(FlowSetup::external(flow, mesh)?), sha256)
            }
            Problem::LinearStaticCantilever(solid) => {
                let mesh = TetMesh::read(mesh)?;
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
        serde_json::to_vec(&self.document)
            .map_err(|e| SolveError::InvalidCase(e.to_string()))?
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

    pub(crate) fn write(&self, directory: &Path) -> Result<&'static str, SolveError> {
        match &self.setup {
            Setup::Flow(setup) => openfoam::write(setup, directory),
            Setup::Solid(setup) => calculix::write(setup, directory),
        }
    }

    pub fn write_input(&self, destination: &Path) -> Result<(), SolveError> {
        if destination.symlink_metadata().is_ok() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!("{} already exists", destination.display()),
            )
            .into());
        }
        let parent = destination
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let staging = tempfile::Builder::new()
            .prefix(".isogaze-case-")
            .tempdir_in(parent)?;
        let input = staging.path().join("input");
        std::fs::create_dir(&input)?;
        self.write(&input)?;
        std::fs::rename(&input, destination)?;
        Ok(())
    }
}
