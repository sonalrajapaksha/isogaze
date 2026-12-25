use crate::{SolveError, geometry::*};
use isogaze_core::Dataset;

#[derive(Debug, Clone, PartialEq)]
pub struct MappedTemperature {
    pub temperatures_k: Vec<f64>,
    pub source_mean_k: f64,
    pub raw_target_mean_k: f64,
    pub conserved_target_mean_k: f64,
    pub raw_conservation_error_k: f64,
    pub final_conservation_error_k: f64,
}

pub fn map_temperature_conservative(
    source_points: &[Vector],
    source_temps_k: &[f64],
    source_weights: &[f64],
    target_points: &[Vector],
    target_weights: &[f64],
) -> Result<MappedTemperature, SolveError> {
    if source_points.is_empty()
        || source_points.len() != source_temps_k.len()
        || source_points.len() != source_weights.len()
    {
        return Err(SolveError::InvalidCase(
            "source temperature field points, values and weights must be nonempty and equal length"
                .into(),
        ));
    }
    if target_points.is_empty() || target_points.len() != target_weights.len() {
        return Err(SolveError::InvalidCase(
            "target mesh points and weights must be nonempty and equal length".into(),
        ));
    }
    let src_weight_sum: f64 = source_weights.iter().sum();
    let tgt_weight_sum: f64 = target_weights.iter().sum();
    if src_weight_sum <= 0.0 || tgt_weight_sum <= 0.0 {
        return Err(SolveError::InvalidCase(
            "volume weights for conservative temperature mapping must be positive".into(),
        ));
    }
    let source_mean_k = source_temps_k
        .iter()
        .zip(source_weights)
        .map(|(&t, &w)| t * w)
        .sum::<f64>()
        / src_weight_sum;

    let mut raw = Vec::with_capacity(target_points.len());
    for &tp in target_points {
        let mut nearest: Vec<(f64, f64)> = source_points
            .iter()
            .zip(source_temps_k)
            .map(|(&sp, &t)| (norm(subtract(tp, sp)), t))
            .collect();
        nearest.sort_by(|a, b| a.0.total_cmp(&b.0));
        if nearest[0].0 <= 1e-12 {
            raw.push(nearest[0].1);
        } else {
            let k = nearest.len().min(4);
            let mut w_sum = 0.0;
            let mut t_sum = 0.0;
            for &(dist, t) in &nearest[..k] {
                let w = 1.0 / (dist * dist);
                w_sum += w;
                t_sum += w * t;
            }
            raw.push(t_sum / w_sum);
        }
    }

    let raw_target_mean_k = raw
        .iter()
        .zip(target_weights)
        .map(|(&t, &w)| t * w)
        .sum::<f64>()
        / tgt_weight_sum;
    let shift = source_mean_k - raw_target_mean_k;
    let temperatures_k: Vec<f64> = raw.into_iter().map(|t| t + shift).collect();
    let conserved_target_mean_k = temperatures_k
        .iter()
        .zip(target_weights)
        .map(|(&t, &w)| t * w)
        .sum::<f64>()
        / tgt_weight_sum;

    Ok(MappedTemperature {
        temperatures_k,
        source_mean_k,
        raw_target_mean_k,
        conserved_target_mean_k,
        raw_conservation_error_k: (raw_target_mean_k - source_mean_k).abs(),
        final_conservation_error_k: (conserved_target_mean_k - source_mean_k).abs(),
    })
}

pub fn map_dataset_temperature_to_points(
    thermal_dataset: &Dataset,
    target_points: &[Vector],
    target_weights: &[f64],
) -> Result<MappedTemperature, SolveError> {
    let temp_field = thermal_dataset
        .fields
        .iter()
        .find(|f| {
            matches!(
                f.name.as_str(),
                "temperature_k" | "NDTEMP" | "TEMP" | "T"
            )
        })
        .ok_or_else(|| {
            SolveError::InvalidCase(
                "thermal dataset contains no temperature field (expected temperature_k, NDTEMP, TEMP, or T)".into(),
            )
        })?;
    let source_points: Vec<Vector> = thermal_dataset
        .points
        .iter()
        .map(|p| [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])])
        .collect();
    let source_temps_k: Vec<f64> = (0..source_points.len())
        .map(|i| temp_field.values.value_f64(i).unwrap_or(f64::NAN))
        .collect();
    if source_temps_k.iter().any(|t| !t.is_finite() || *t <= 0.0) {
        return Err(SolveError::InvalidCase(
            "source thermal dataset contains non-finite or non-positive temperatures".into(),
        ));
    }
    let source_weights = vec![1.0; source_points.len()];
    map_temperature_conservative(
        &source_points,
        &source_temps_k,
        &source_weights,
        target_points,
        target_weights,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conservative_mapping_preserves_mean_temperature_across_dissimilar_meshes() {
        let src_pts = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
        let src_t = vec![300.0, 500.0];
        let src_w = vec![1.0, 1.0];
        let tgt_pts = vec![[0.0, 0.0, 0.0], [0.25, 0.0, 0.0], [1.0, 0.0, 0.0]];
        let tgt_w = vec![0.25, 0.5, 0.25];
        let mapped =
            map_temperature_conservative(&src_pts, &src_t, &src_w, &tgt_pts, &tgt_w).unwrap();
        assert!((mapped.source_mean_k - 400.0).abs() < 1e-12);
        assert!(mapped.final_conservation_error_k < 1e-11);
        assert!(mapped.temperatures_k[2] > mapped.temperatures_k[0]);
    }
}
