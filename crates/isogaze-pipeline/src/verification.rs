use isogaze_core::project::sha256_bytes;
use isogaze_verify::{
    BalanceTolerance, CfdBounds, CfdConvergence, CfdMeshLimits, CfdThresholds, FeaBounds,
    FeaConvergence, FeaMeshLimits, FeaThresholds, ReferenceTolerance, ResultIdentity,
    SolverProvenance, VerificationInputs, VerificationReport, VerificationRequest,
    VerificationThresholds,
};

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
    source_sha256: String,
    generation: u64,
) -> Result<VerificationReport, SolveError> {
    let case_bytes = serde_json::to_vec(case.document())
        .map_err(|error| SolveError::Failed(error.to_string()))?;
    VerificationRequest {
        result: ResultIdentity {
            id: source_sha256.clone(),
            source_sha256,
            source_generation: generation,
        },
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
    fn distortion_limit_depends_on_the_element_shape() {
        let tetrahedra = Elements::QuadraticTetrahedra(Vec::new());
        assert_eq!(verdict(&tetrahedra, 0.75), Verdict::Pass);
        assert_eq!(verdict(&tetrahedra, 0.7501), Verdict::Fail);

        let hexahedra = Elements::Hexahedra(Vec::new());
        assert_eq!(verdict(&hexahedra, 0.5), Verdict::Pass);
        assert_eq!(verdict(&hexahedra, 0.5001), Verdict::Fail);
    }
}
