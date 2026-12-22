use crate::{
    MeshQuality, PreparedCase, SolveError, calculix,
    flow::FlowMesh,
    prepared::Setup,
    verification::{FLOW_MESH_LIMITS, TETRAHEDRAL_MESH_LIMITS},
};
use isogaze_verify::{MeshFailure, MeshQualityOverride};

#[derive(Debug, Clone)]
pub struct AdmittedCase {
    case: PreparedCase,
    accepted: Option<MeshQualityOverride>,
}

impl AdmittedCase {
    pub fn case(&self) -> &PreparedCase {
        &self.case
    }

    pub fn mesh_quality_override(&self) -> Option<&MeshQualityOverride> {
        self.accepted.as_ref()
    }
}

impl MeshQuality {
    pub fn failures(&self) -> Vec<MeshFailure> {
        match self {
            Self::OpenFoam(quality) => FLOW_MESH_LIMITS.failures(quality),
            Self::Calculix(quality) => TETRAHEDRAL_MESH_LIMITS.failures(quality),
        }
    }
}

impl PreparedCase {
    pub fn mesh_quality(&self) -> Option<MeshQuality> {
        self.mesh_sha256.as_ref()?;
        match &self.setup {
            Setup::Flow(flow) => match &flow.mesh {
                FlowMesh::External(mesh) => Some(MeshQuality::OpenFoam(mesh.quality())),
                FlowMesh::Wedge { .. } => None,
            },
            Setup::Solid(solid) => {
                calculix::mesh_quality(&solid.points, &solid.elements).map(MeshQuality::Calculix)
            }
        }
    }

    pub fn mesh_failures(&self) -> Result<Vec<MeshFailure>, SolveError> {
        if self.mesh_sha256.is_none() {
            return Ok(Vec::new());
        }
        self.mesh_quality()
            .map(|quality| quality.failures())
            .ok_or_else(|| {
                SolveError::InvalidMesh(
                    "the mesh quality cannot be measured, because an element has an edge without length"
                        .into(),
                )
            })
    }

    pub fn admit(self) -> Result<AdmittedCase, SolveError> {
        self.admit_with(|_, _| Ok(None))
    }

    pub(crate) fn admit_with(
        self,
        accepted: impl FnOnce(&str, &[MeshFailure]) -> Result<Option<MeshQualityOverride>, SolveError>,
    ) -> Result<AdmittedCase, SolveError> {
        let failures = self.mesh_failures()?;
        let Some(mesh_sha256) = self.mesh_sha256.clone().filter(|_| !failures.is_empty()) else {
            return Ok(AdmittedCase {
                case: self,
                accepted: None,
            });
        };
        match accepted(&mesh_sha256, &failures)? {
            Some(accepted) => Ok(AdmittedCase {
                case: self,
                accepted: Some(accepted),
            }),
            None => Err(SolveError::MeshQuality {
                mesh_sha256,
                failures,
            }),
        }
    }
}
