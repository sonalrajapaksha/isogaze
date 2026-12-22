use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    CentresBehindBoundary, CfdMeshQuality, CheckDefinition, CheckOutcome, Evidence, FeaMeshQuality,
    ResultKind, Verdict, VerificationInputs, check_outcome, measurement, unsupported_result,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MeshFailure {
    pub quantity: String,
    pub unit: String,
    pub value: Option<f64>,
    pub limit: f64,
}

impl std::fmt::Display for MeshFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(formatter, "{} is ", self.quantity)?;
        match self.value {
            Some(value) => write!(formatter, "{value:.4e}")?,
            None => write!(formatter, "not finite")?,
        }
        write!(formatter, " against a limit of {}", self.limit)?;
        if self.unit != "1" {
            write!(formatter, " {}", self.unit)?;
        }
        Ok(())
    }
}

struct Metric {
    quantity: &'static str,
    unit: &'static str,
    value: f64,
    limit: f64,
    pass: bool,
}

fn failures(metrics: impl IntoIterator<Item = Metric>) -> Vec<MeshFailure> {
    metrics
        .into_iter()
        .filter(|metric| !metric.pass)
        .map(|metric| MeshFailure {
            quantity: metric.quantity.into(),
            unit: metric.unit.into(),
            value: metric.value.is_finite().then_some(metric.value),
            limit: metric.limit,
        })
        .collect()
}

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
            version: 2,
            applies_to: ResultKind::SimpleFoamLaminarDuct,
            method: "Check the minimum cell volume and maximum non-orthogonality, skewness and aspect ratio. Warn when a cell centre lies behind a boundary face of its own cell.",
            thresholds: self,
        }
    }

    pub fn failures(&self, mesh: &CfdMeshQuality) -> Vec<MeshFailure> {
        failures(self.metrics(mesh))
    }

    fn metrics(&self, mesh: &CfdMeshQuality) -> [Metric; 4] {
        [
            Metric {
                quantity: "minimum_volume",
                unit: "m³",
                value: mesh.minimum_volume_m3,
                limit: self.minimum_volume_m3,
                pass: self.minimum_volume_m3.is_finite()
                    && self.minimum_volume_m3 >= 0.0
                    && mesh.minimum_volume_m3.is_finite()
                    && mesh.minimum_volume_m3 > 0.0
                    && mesh.minimum_volume_m3 >= self.minimum_volume_m3,
            },
            Metric {
                quantity: "maximum_non_orthogonality",
                unit: "deg",
                value: mesh.maximum_non_orthogonality_deg,
                limit: self.maximum_non_orthogonality_deg,
                pass: self.maximum_non_orthogonality_deg <= 180.0
                    && within_range(
                        mesh.maximum_non_orthogonality_deg,
                        0.0,
                        self.maximum_non_orthogonality_deg,
                    ),
            },
            Metric {
                quantity: "maximum_skewness",
                unit: "1",
                value: mesh.maximum_skewness,
                limit: self.maximum_skewness,
                pass: within_range(mesh.maximum_skewness, 0.0, self.maximum_skewness),
            },
            Metric {
                quantity: "maximum_aspect_ratio",
                unit: "1",
                value: mesh.maximum_aspect_ratio,
                limit: self.maximum_aspect_ratio,
                pass: within_range(mesh.maximum_aspect_ratio, 1.0, self.maximum_aspect_ratio),
            },
        ]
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
    pub fn failures(&self, mesh: &FeaMeshQuality) -> Vec<MeshFailure> {
        failures(self.metrics(mesh))
    }

    fn metrics(&self, mesh: &FeaMeshQuality) -> [Metric; 3] {
        [
            Metric {
                quantity: "minimum_scaled_jacobian",
                unit: "1",
                value: mesh.minimum_scaled_jacobian,
                limit: self.minimum_scaled_jacobian,
                pass: (0.0..=1.0).contains(&self.minimum_scaled_jacobian)
                    && mesh.minimum_scaled_jacobian > 0.0
                    && within_range(
                        mesh.minimum_scaled_jacobian,
                        self.minimum_scaled_jacobian,
                        1.0,
                    ),
            },
            Metric {
                quantity: "maximum_aspect_ratio",
                unit: "1",
                value: mesh.maximum_aspect_ratio,
                limit: self.maximum_aspect_ratio,
                pass: within_range(mesh.maximum_aspect_ratio, 1.0, self.maximum_aspect_ratio),
            },
            Metric {
                quantity: "maximum_distortion",
                unit: "1",
                value: mesh.maximum_distortion,
                limit: self.maximum_distortion,
                pass: within_range(mesh.maximum_distortion, 0.0, self.maximum_distortion),
            },
        ]
    }
}

pub fn cfd_mesh_quality(inputs: &VerificationInputs, limits: &CfdMeshLimits) -> CheckOutcome {
    let VerificationInputs::SimpleFoamLaminarDuct(inputs) = inputs else {
        return unsupported_result();
    };
    inputs.mesh.map_or_else(missing_metrics, |mesh| {
        let outcome = mesh_outcome(limits.metrics(&mesh));
        match mesh.centres_behind_boundary {
            Some(centres) => with_centres_behind_boundary(outcome, centres),
            None => outcome,
        }
    })
}

fn with_centres_behind_boundary(
    mut outcome: CheckOutcome,
    centres: CentresBehindBoundary,
) -> CheckOutcome {
    outcome.evidence.extend([
        measurement(
            "boundary_faces_with_centre_behind",
            "1",
            centres.faces as f64,
        ),
        measurement(
            "deepest_centre_behind_in_cell_sizes",
            "1",
            centres.deepest_in_cell_sizes,
        ),
    ]);
    if centres.faces > 0 && outcome.verdict == Verdict::Pass {
        outcome.verdict = Verdict::Warn;
        outcome.reason = "Mesh metrics meet the declared limits, but some cell centres lie behind a boundary face of their own cell, so the distance to the wall has the wrong sign there. The effect on this result is not known.".into();
    }
    outcome
}

pub fn fea_mesh_quality(inputs: &VerificationInputs, limits: &FeaMeshLimits) -> CheckOutcome {
    let VerificationInputs::CalculixLinearCantilever(inputs) = inputs else {
        return unsupported_result();
    };
    inputs
        .mesh
        .map_or_else(missing_metrics, |mesh| mesh_outcome(limits.metrics(&mesh)))
}

fn within_range(value: f64, minimum: f64, maximum: f64) -> bool {
    maximum.is_finite() && (minimum..=maximum).contains(&value)
}

fn mesh_outcome<const N: usize>(metrics: [Metric; N]) -> CheckOutcome {
    check_outcome(
        metrics.iter().all(|metric| metric.pass),
        "Mesh metrics meet the declared limits.",
        "Mesh metrics or limits are invalid, or the mesh exceeds the declared limits.",
        metrics
            .into_iter()
            .map(|metric| Evidence {
                quantity: metric.quantity.into(),
                unit: metric.unit.into(),
                value: metric.value.is_finite().then_some(metric.value),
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
