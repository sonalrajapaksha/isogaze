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

pub(crate) fn axial_bar_check(
    model: &SolidModel,
    supports: &Step,
    loads: &Step,
    displacement_m: f64,
    duration_s: Option<f64>,
) -> Result<Option<ReportCheck>, SolveError> {
    let [body] = model.bodies.as_slice() else {
        return Ok(None);
    };
    let (Some(shape), Some(elastic)) = (Shape::of(&model.mesh), body.material.elastic) else {
        return Ok(None);
    };
    let [length, width, depth] = shape.sizes;
    if shape.class != "block" || length < 5.0 * width || elastic.young_modulus_pa <= 0.0 {
        return Ok(None);
    }
    let mut forces = model.on_surfaces(loads).filter_map(|(surface, condition)| {
        if let ConditionKind::SurfaceForce { force_n } = condition.kind {
            Some((surface, force_n))
        } else {
            None
        }
    });
    let Some((tip, force)) = forces.next() else {
        return Ok(None);
    };
    if forces.next().is_some()
        || loads.conditions.iter().any(|condition| {
            !condition.history.is_empty()
                || !matches!(
                    condition.kind,
                    ConditionKind::SurfaceForce { .. }
                        | ConditionKind::Fixed { .. }
                        | ConditionKind::Free
                )
        })
    {
        return Ok(None);
    }
    let Some(axis) = shape.along_axes.iter().position(|&size| size == length) else {
        return Ok(None);
    };
    if force[axis] == 0.0 || force[axis].abs() != norm(force) {
        return Ok(None);
    }
    let held = model.held_axes(supports);
    let mut roots = held
        .iter()
        .filter(|(_, axes)| axes[axis])
        .map(|(&node, _)| model.mesh.points[node][axis]);
    let Some(root) = roots.next() else {
        return Ok(None);
    };
    if roots.any(|x| (x - root).abs() > length * 1e-8)
        || tip.measure.nodes.iter().any(|&node| {
            ((model.mesh.points[node][axis] - root).abs() - length).abs() > length * 1e-8
        })
    {
        return Ok(None);
    }
    let mut estimate = force[axis].abs() * length / (elastic.young_modulus_pa * width * depth);
    let mut formula = "FL/(EA)";
    if let Some(duration) = duration_s {
        let Some(density) = body.material.density_kg_m3 else {
            return Ok(None);
        };
        let travel = length * (density / elastic.young_modulus_pa).sqrt();
        if duration < 2.0 * travel {
            return Ok(None);
        }
        estimate *= 2.0;
        formula = "2FL/(EA)";
    }
    let difference = (displacement_m - estimate).abs() / estimate;
    let verdict = if difference > HAND_WARN_RELATIVE {
        isogaze_verify::Verdict::Warn
    } else {
        isogaze_verify::Verdict::Pass
    };
    Ok(Some(ReportCheck::new(
        "hand.axial-bar",
        1,
        "Compare peak displacement with the uniform elastic rod solution.",
        HAND_WARN_RELATIVE,
        isogaze_verify::CheckOutcome {
            verdict,
            reason: format!(
                "The axial rod formula {formula} gives {estimate:.5e} m. The computed peak is {displacement_m:.5e} m, a {:.2}% difference. This assumes a slender uniform elastic bar loaded across its end. Local end restraint, lateral inertia and modal truncation can change the peak.",
                100.0 * difference
            ),
            evidence: Vec::new(),
        },
    )?))
}
