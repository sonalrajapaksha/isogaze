use isogaze_core::project::sha256_bytes;
use isogaze_verify::{
    BalanceTolerance, CfdBounds, CfdConvergence, CfdMeshLimits, CfdThresholds, FeaBounds,
    FeaConvergence, FeaMeshLimits, FeaThresholds, ReferenceTolerance, ResultIdentity,
    SolverProvenance, VerificationInputs, VerificationReport, VerificationRequest,
    VerificationThresholds,
};

use crate::{Case, Physics, SolveError};

pub(crate) fn thresholds(case: &Case) -> VerificationThresholds {
    let reference = ReferenceTolerance {
        absolute: 1e-12,
        relative: case.reference_relative_tolerance,
    };
    match case.physics {
        Physics::Pipe {
            inlet_mean_velocity_m_s,
            ..
        } => VerificationThresholds::SimpleFoamLaminarDuct(CfdThresholds {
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
                velocity_max_m_s: Some(2.2 * inlet_mean_velocity_m_s),
            },
            reference,
        }),
        Physics::Cantilever { .. } => {
            VerificationThresholds::CalculixLinearCantilever(FeaThresholds {
                convergence: FeaConvergence {
                    residual_force_max_n: 0.001,
                },
                mesh: FeaMeshLimits {
                    minimum_scaled_jacobian: 0.2,
                    maximum_aspect_ratio: 20.0,
                    maximum_distortion: 0.5,
                },
                conservation: BalanceTolerance {
                    absolute: 1e-4,
                    relative: 1e-4,
                },
                bounds: FeaBounds {
                    maximum_displacement_ratio: 0.01,
                },
                reference,
            })
        }
    }
}

pub(crate) fn report(
    case: &Case,
    thresholds: VerificationThresholds,
    inputs: VerificationInputs,
    source_sha256: String,
    generation: u64,
) -> Result<VerificationReport, SolveError> {
    let case_bytes =
        serde_json::to_vec(case).map_err(|error| SolveError::Failed(error.to_string()))?;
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
