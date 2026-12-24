use super::{B29Metrics, SolveError};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SolidResult {
    pub bodies: Vec<String>,
    pub sha256: String,
    pub target_m: f64,
    pub size_m: f64,
    pub estimated_cells: u64,
    pub metrics: Option<B29Metrics>,
    pub error: Option<String>,
}

pub(super) fn combine(
    solids: &[SolidResult],
    volume: f64,
    area: f64,
) -> Result<B29Metrics, SolveError> {
    let mut total = B29Metrics {
        source_volume_m3: volume,
        source_area_m2: area,
        ..Default::default()
    };
    for solid in solids {
        let m = solid.metrics.as_ref().ok_or_else(|| {
            SolveError::InvalidMesh(format!(
                "{}: {}",
                solid.bodies.join(", "),
                solid.error.as_deref().unwrap_or("missing mesh")
            ))
        })?;
        let copies = solid.bodies.len();
        total.solid_count += copies;
        total.surface_count += m.surface_count * copies;
        total.node_count += m.node_count * copies;
        total.tet_count += m.tet_count * copies;
        total.surface_tri_count += m.surface_tri_count * copies;
        total.inverted_elements += m.inverted_elements * copies;
        total.mesh_volume_m3 += m.mesh_volume_m3 * copies as f64;
        total.mesh_area_m2 += m.mesh_area_m2 * copies as f64;
        total.minimum_tet_volume_m3 = total
            .minimum_tet_volume_m3
            .into_iter()
            .chain(m.minimum_tet_volume_m3)
            .reduce(f64::min);
        total.minimum_scaled_jacobian = total
            .minimum_scaled_jacobian
            .into_iter()
            .chain(m.minimum_scaled_jacobian)
            .reduce(f64::min);
        total.maximum_aspect_ratio = total
            .maximum_aspect_ratio
            .into_iter()
            .chain(m.maximum_aspect_ratio)
            .reduce(f64::max);
    }
    total.volume_relative_deviation = (total.mesh_volume_m3 - volume).abs() / volume;
    total.area_relative_deviation = (total.mesh_area_m2 - area).abs() / area;
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_parts_pay_for_each_copy_and_keep_the_worst_quality() {
        let mut part = SolidResult {
            bodies: vec!["first".into(), "second".into()],
            sha256: "a".repeat(64),
            target_m: 0.01,
            size_m: 0.02,
            estimated_cells: 10,
            metrics: Some(B29Metrics {
                tet_count: 12,
                mesh_volume_m3: 1.,
                mesh_area_m2: 6.,
                minimum_scaled_jacobian: Some(0.3),
                ..Default::default()
            }),
            error: None,
        };
        let mut results = vec![part.clone()];
        part.bodies = vec!["third".into()];
        part.metrics.as_mut().unwrap().minimum_scaled_jacobian = Some(0.07);
        results.push(part);
        let total = combine(&results, 3., 18.).unwrap();
        assert_eq!(total.tet_count, 36);
        assert_eq!(total.minimum_scaled_jacobian, Some(0.07));
        assert_eq!(total.volume_relative_deviation, 0.);
        assert_eq!(total.area_relative_deviation, 0.);
        results[1].metrics = None;
        results[1].error = Some("surface failed".into());
        assert!(
            combine(&results, 3., 18.)
                .unwrap_err()
                .to_string()
                .contains("third")
        );
        assert_eq!(results[0].metrics.as_ref().unwrap().tet_count, 12);
    }
}
