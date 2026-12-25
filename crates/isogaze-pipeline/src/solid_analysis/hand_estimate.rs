use super::{SolidModel, shape::Shape};
use crate::{
    SolveError,
    general::{ConditionKind, Step},
    geometry::norm,
};
use isogaze_verify::{
    ReportCheck,
    hand_calc::{BeamInput, BeamSupport, beam, compare_with_solve},
};

const HAND_WARN_RELATIVE: f64 = 0.25;

pub(crate) fn cantilever_static_check(
    model: &SolidModel,
    step: &Step,
    solved_max_displacement_m: f64,
) -> Result<Option<ReportCheck>, SolveError> {
    if model.bodies.len() != 1 {
        return Ok(None);
    }
    let Some(shape) = Shape::of(&model.mesh) else {
        return Ok(None);
    };
    if shape.class != "block" {
        return Ok(None);
    }
    let Some(elastic) = model.bodies[0].material.elastic else {
        return Ok(None);
    };
    let clamped_count = step
        .conditions
        .iter()
        .filter(|c| {
            matches!(
                c.kind,
                ConditionKind::Fixed {
                    axes: [true, true, true]
                }
            )
        })
        .count();
    let forces: Vec<[f64; 3]> = step
        .conditions
        .iter()
        .filter_map(|c| match c.kind {
            ConditionKind::SurfaceForce { force_n } => Some(force_n),
            _ => None,
        })
        .collect();
    if clamped_count != 1 || forces.len() != 1 {
        return Ok(None);
    }
    let force_mag = norm(forces[0]);
    let [longest, middle, thinnest] = shape.sizes;
    if longest / thinnest < 5.0 || force_mag <= 0.0 {
        return Ok(None);
    }
    let load_axis = (0..3)
        .max_by(|&a, &b| forces[0][a].abs().total_cmp(&forces[0][b].abs()))
        .unwrap_or(2);
    let height_m = shape.along_axes[load_axis];
    if (height_m - longest).abs() <= 1e-3 * longest {
        return Ok(None);
    }
    let width_m = if (height_m - thinnest).abs() <= 1e-3 * thinnest {
        middle
    } else {
        thinnest
    };
    let Ok(estimate) = beam(&BeamInput {
        support: BeamSupport::CantileverPointEnd,
        length_m: longest,
        width_m,
        height_m,
        young_modulus_pa: elastic.young_modulus_pa,
        total_load_n: force_mag,
        density_kg_m3: model.bodies[0].material.density_kg_m3,
    }) else {
        return Ok(None);
    };
    Ok(Some(compare_with_solve(
        &estimate,
        solved_max_displacement_m,
        HAND_WARN_RELATIVE,
    )?))
}

pub(crate) fn cantilever_frequency_check(
    model: &SolidModel,
    step: &Step,
    first_frequency_hz: f64,
) -> Result<Option<ReportCheck>, SolveError> {
    if model.bodies.len() != 1 || !first_frequency_hz.is_finite() || first_frequency_hz <= 0.0 {
        return Ok(None);
    }
    let Some(shape) = Shape::of(&model.mesh) else {
        return Ok(None);
    };
    if shape.class != "block" {
        return Ok(None);
    }
    let Some(elastic) = model.bodies[0].material.elastic else {
        return Ok(None);
    };
    let Some(density) = model.bodies[0].material.density_kg_m3 else {
        return Ok(None);
    };
    let clamped_count = step
        .conditions
        .iter()
        .filter(|c| {
            matches!(
                c.kind,
                ConditionKind::Fixed {
                    axes: [true, true, true]
                }
            )
        })
        .count();
    let other_fixed = step
        .conditions
        .iter()
        .filter(|c| matches!(c.kind, ConditionKind::Fixed { .. }))
        .count();
    if clamped_count != 1 || other_fixed != 1 {
        return Ok(None);
    }
    let [longest, middle, thinnest] = shape.sizes;
    if longest / thinnest < 5.0 {
        return Ok(None);
    }
    let Ok(mut estimate) = beam(&BeamInput {
        support: BeamSupport::CantileverPointEnd,
        length_m: longest,
        width_m: middle,
        height_m: thinnest,
        young_modulus_pa: elastic.young_modulus_pa,
        total_load_n: 1.0,
        density_kg_m3: Some(density),
    }) else {
        return Ok(None);
    };
    if let Some(freq) = estimate.outputs.get("first_natural_frequency_hz").cloned() {
        estimate.primary_value = freq.value;
        estimate.primary_unit = freq.unit;
        estimate.case_name = "cantilever beam first bending frequency".into();
        return Ok(Some(compare_with_solve(
            &estimate,
            first_frequency_hz,
            HAND_WARN_RELATIVE,
        )?));
    }
    Ok(None)
}
