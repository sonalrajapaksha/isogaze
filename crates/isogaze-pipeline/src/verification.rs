use isogaze_core::project::{sha256_bytes, sha256_file};
use isogaze_verify::{
    BalanceTolerance, CfdBounds, CfdConvergence, CfdMeshLimits, CfdThresholds, FeaBounds,
    FeaConvergence, FeaMeshLimits, FeaThresholds, ReferenceTolerance, ResultIdentity,
    SolverProvenance, VerificationInputs, VerificationReport, VerificationRequest,
    VerificationThresholds,
};
use std::{collections::BTreeMap, path::Path};

use crate::{PreparedCase, SolveError, prepared::Setup, solid::Elements};

const HEXAHEDRAL_DISTORTION_LIMIT: f64 = 0.5;
const TETRAHEDRAL_DISTORTION_LIMIT: f64 = 0.75;

pub(crate) fn thresholds(case: &PreparedCase) -> VerificationThresholds {
    let reference = ReferenceTolerance {
        absolute: 1e-12,
        relative: case
            .document()
            .reference_relative_tolerance()
            .unwrap_or_default(),
    };
    match &case.setup {
        Setup::Flow(flow) => VerificationThresholds::SimpleFoamLaminarDuct(CfdThresholds {
            convergence: CfdConvergence {
                initial_residual_max: ["p", "Ux", "Uy", "Uz"]
                    .into_iter()
                    .map(|equation| (equation.into(), 1e-5))
                    .collect(),
                monitor_relative_span_max: [("outlet_volume_flow".into(), 1e-3)].into(),
                monitor_window: 3,
            },
            mesh: CfdMeshLimits {
                minimum_volume_m3: 0.0,
                maximum_non_orthogonality_deg: 70.0,
                maximum_skewness: 4.0,
                maximum_aspect_ratio: 250.0,
            },
            conservation: BalanceTolerance {
                absolute: 1e-12,
                relative: 1e-5,
            },
            bounds: CfdBounds {
                absolute_pressure_max_pa: None,
                temperature_max_k: None,
                velocity_max_m_s: flow.maximum_speed_m_s,
            },
            reference,
        }),
        Setup::Solid(solid) => VerificationThresholds::CalculixLinearCantilever(FeaThresholds {
            convergence: FeaConvergence {
                residual_force_max_n: 0.001,
            },
            mesh: element_limits(&solid.elements),
            conservation: BalanceTolerance {
                absolute: 1e-4,
                relative: 1e-4,
            },
            bounds: FeaBounds {
                maximum_displacement_ratio: 0.01,
            },
            reference,
        }),
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ResultSources {
    primary_sha256: String,
    supporting_sha256: BTreeMap<String, String>,
}

impl ResultSources {
    pub(crate) fn single(primary_sha256: String) -> Self {
        Self {
            primary_sha256,
            supporting_sha256: BTreeMap::new(),
        }
    }

    pub(crate) fn calculix(work: &Path) -> Result<Self, SolveError> {
        Ok(Self {
            primary_sha256: sha256_file(work.join("beam.frd"))?,
            supporting_sha256: [("beam.dat".into(), sha256_file(work.join("beam.dat"))?)].into(),
        })
    }

    pub(crate) fn supporting_sha256(&self) -> &BTreeMap<String, String> {
        &self.supporting_sha256
    }

    pub(crate) fn identity(self, source_generation: u64) -> ResultIdentity {
        let id = if self.supporting_sha256.is_empty() {
            self.primary_sha256.clone()
        } else {
            let files: String = self
                .supporting_sha256
                .iter()
                .map(|(name, digest)| format!("{name} {digest}\n"))
                .collect();
            sha256_bytes(format!("{}\n{files}", self.primary_sha256).as_bytes())
        };
        ResultIdentity {
            id,
            source_sha256: self.primary_sha256,
            source_generation,
            supporting_sha256: self.supporting_sha256,
        }
    }
}

fn element_limits(elements: &Elements) -> FeaMeshLimits {
    FeaMeshLimits {
        minimum_scaled_jacobian: 0.2,
        maximum_aspect_ratio: 20.0,
        maximum_distortion: match elements {
            Elements::Hexahedra(_) => HEXAHEDRAL_DISTORTION_LIMIT,
            Elements::QuadraticTetrahedra(_) => TETRAHEDRAL_DISTORTION_LIMIT,
        },
    }
}

pub(crate) fn report(
    case: &PreparedCase,
    thresholds: VerificationThresholds,
    inputs: VerificationInputs,
    sources: ResultSources,
    generation: u64,
) -> Result<VerificationReport, SolveError> {
    let case_bytes = serde_json::to_vec(case.document())
        .map_err(|error| SolveError::Failed(error.to_string()))?;
    VerificationRequest {
        result: sources.identity(generation),
        provenance: SolverProvenance {
            case_id: sha256_bytes(&case_bytes),
            solver_version: case.solver().version().into(),
        },
        inputs,
        thresholds,
    }
    .run()
    .map_err(|error| SolveError::Failed(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_verify::{FeaMeshQuality, Verdict, fea_mesh_quality};

    fn verdict(elements: &Elements, maximum_distortion: f64) -> Verdict {
        let corpus = include_str!("../../../fixtures/phase-06/verification.jsonl");
        let mut inputs = corpus
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .filter_map(|case| serde_json::from_value(case["inputs"].clone()).ok())
            .find_map(|inputs| match inputs {
                VerificationInputs::CalculixLinearCantilever(inputs) => Some(inputs),
                VerificationInputs::SimpleFoamLaminarDuct(_) => None,
            })
            .unwrap();
        inputs.mesh = Some(FeaMeshQuality {
            minimum_scaled_jacobian: 0.9,
            maximum_aspect_ratio: 2.,
            maximum_distortion,
        });
        fea_mesh_quality(
            &VerificationInputs::CalculixLinearCantilever(inputs),
            &element_limits(elements),
        )
        .verdict
    }

    #[test]
    fn calculix_identity_covers_the_printed_forces() {
        let work = tempfile::tempdir().unwrap();
        let identity = |frd: &str, dat: &str| {
            std::fs::write(work.path().join("beam.frd"), frd).unwrap();
            std::fs::write(work.path().join("beam.dat"), dat).unwrap();
            ResultSources::calculix(work.path()).unwrap().identity(1)
        };
        let original = identity("fields", "forces");
        assert_eq!(identity("fields", "forces"), original);

        let changed = identity("fields", "other forces");
        assert_ne!(changed.id, original.id);
        assert_ne!(changed.supporting_sha256, original.supporting_sha256);
        assert_eq!(changed.source_sha256, original.source_sha256);
        assert_ne!(identity("other fields", "forces").id, original.id);

        std::fs::remove_file(work.path().join("beam.dat")).unwrap();
        assert!(ResultSources::calculix(work.path()).is_err());
    }

    #[test]
    fn distortion_limit_depends_on_the_element_shape() {
        let tetrahedra = Elements::QuadraticTetrahedra(Vec::new());
        assert_eq!(verdict(&tetrahedra, 0.75), Verdict::Pass);
        assert_eq!(verdict(&tetrahedra, 0.7501), Verdict::Fail);

        let hexahedra = Elements::Hexahedra(Vec::new());
        assert_eq!(verdict(&hexahedra, 0.5), Verdict::Pass);
        assert_eq!(verdict(&hexahedra, 0.5001), Verdict::Fail);
    }
}
