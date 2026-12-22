use serde::{Deserialize, Serialize};

use crate::{
    CheckDefinition, CheckOutcome, Evidence, ResultKind, VerificationInputs, check_outcome,
    unsupported_result,
};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CfdMeshLimits {
    pub minimum_volume_m3: f64,
    pub maximum_non_orthogonality_deg: f64,
    pub maximum_skewness: f64,
    pub maximum_aspect_ratio: f64,
}

impl CfdMeshLimits {
    pub fn definition(&self) -> CheckDefinition<&Self> {
        CheckDefinition {
            id: "cfd.mesh-quality",
            version: 1,
            applies_to: ResultKind::SimpleFoamLaminarDuct,
            method: "Check the minimum cell volume and maximum non-orthogonality, skewness and aspect ratio.",
            thresholds: self,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FeaMeshLimits {
    pub minimum_scaled_jacobian: f64,
    pub maximum_aspect_ratio: f64,
    pub maximum_distortion: f64,
}

impl FeaMeshLimits {
    pub fn definition(&self) -> CheckDefinition<&Self> {
        CheckDefinition {
            id: "fea.mesh-quality",
            version: 1,
            applies_to: ResultKind::CalculixLinearCantilever,
            method: "Check the minimum scaled Jacobian and maximum element aspect ratio and distortion.",
            thresholds: self,
        }
    }
}

pub fn cfd_mesh_quality(inputs: &VerificationInputs, limits: &CfdMeshLimits) -> CheckOutcome {
    let VerificationInputs::SimpleFoamLaminarDuct(inputs) = inputs else {
        return unsupported_result();
    };
    let Some(mesh) = inputs.mesh else {
        return missing_metrics();
    };
    let pass = limits.minimum_volume_m3.is_finite()
        && limits.minimum_volume_m3 >= 0.0
        && mesh.minimum_volume_m3.is_finite()
        && mesh.minimum_volume_m3 > 0.0
        && mesh.minimum_volume_m3 >= limits.minimum_volume_m3
        && limits.maximum_non_orthogonality_deg <= 180.0
        && within_range(
            mesh.maximum_non_orthogonality_deg,
            0.0,
            limits.maximum_non_orthogonality_deg,
        )
        && within_range(mesh.maximum_skewness, 0.0, limits.maximum_skewness)
        && within_range(mesh.maximum_aspect_ratio, 1.0, limits.maximum_aspect_ratio);
    mesh_outcome(
        pass,
        [
            ("minimum_volume", "m³", mesh.minimum_volume_m3),
            (
                "maximum_non_orthogonality",
                "deg",
                mesh.maximum_non_orthogonality_deg,
            ),
            ("maximum_skewness", "1", mesh.maximum_skewness),
            ("maximum_aspect_ratio", "1", mesh.maximum_aspect_ratio),
        ],
    )
}

pub fn fea_mesh_quality(inputs: &VerificationInputs, limits: &FeaMeshLimits) -> CheckOutcome {
    let VerificationInputs::CalculixLinearCantilever(inputs) = inputs else {
        return unsupported_result();
    };
    let Some(mesh) = inputs.mesh else {
        return missing_metrics();
    };
    let pass = (0.0..=1.0).contains(&limits.minimum_scaled_jacobian)
        && mesh.minimum_scaled_jacobian > 0.0
        && within_range(
            mesh.minimum_scaled_jacobian,
            limits.minimum_scaled_jacobian,
            1.0,
        )
        && within_range(mesh.maximum_aspect_ratio, 1.0, limits.maximum_aspect_ratio)
        && within_range(mesh.maximum_distortion, 0.0, limits.maximum_distortion);
    mesh_outcome(
        pass,
        [
            ("minimum_scaled_jacobian", "1", mesh.minimum_scaled_jacobian),
            ("maximum_aspect_ratio", "1", mesh.maximum_aspect_ratio),
            ("maximum_distortion", "1", mesh.maximum_distortion),
        ],
    )
}

fn within_range(value: f64, minimum: f64, maximum: f64) -> bool {
    maximum.is_finite() && (minimum..=maximum).contains(&value)
}

fn mesh_outcome<const N: usize>(pass: bool, metrics: [(&str, &str, f64); N]) -> CheckOutcome {
    check_outcome(
        pass,
        "Mesh metrics meet the declared limits.",
        "Mesh metrics or limits are invalid, or the mesh exceeds the declared limits.",
        metrics
            .into_iter()
            .map(|(quantity, unit, value)| Evidence {
                quantity: quantity.into(),
                unit: unit.into(),
                value: value.is_finite().then_some(value),
            })
            .collect(),
    )
}

fn missing_metrics() -> CheckOutcome {
    check_outcome(
        false,
        "",
        "Full-mesh quality metrics are missing.",
        Vec::new(),
    )
}
