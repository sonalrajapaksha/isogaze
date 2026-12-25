use super::SolidModel;
use crate::{
    CaseError,
    general::{ConditionKind, Quantity},
};

impl SolidModel {
    pub(super) fn cylinder_strength(&self, quantity: &Quantity) -> Result<f64, CaseError> {
        let Quantity::CylinderStrength {
            bore,
            outside,
            shakedown,
        } = quantity
        else {
            unreachable!("only cylinder strength requests a pressure limit")
        };
        let refuse = |detail: &str| CaseError::UnsuitableRegion {
            region: bore.to_string(),
            detail: detail.into(),
        };
        let wall = self.mesh.surface(bore)?;
        let rim = self.mesh.surface(outside)?;
        let radius = |nodes: &std::collections::BTreeSet<usize>| -> Result<f64, CaseError> {
            let mut radii = nodes.iter().map(|&node| {
                let [x, y, _] = self.mesh.points[node];
                x.hypot(y)
            });
            let r = radii
                .next()
                .ok_or_else(|| refuse("Select the curved bore and outer wall surfaces."))?;
            if r <= 0. || radii.any(|value| (value - r).abs() > 1e-7 * r) {
                return Err(refuse(
                    "Choose complete circular walls centred on the z axis. A notch or a taper needs a separate collapse study.",
                ));
            }
            Ok(r)
        };
        let a = radius(&wall.measure.nodes)?;
        let b = radius(&rim.measure.nodes)?;
        if a >= b
            || self.mesh.points.iter().any(|&[x, y, _]| {
                let r = x.hypot(y);
                r < a * (1. - 1e-7) || r > b * (1. + 1e-7)
            })
        {
            return Err(refuse(
                "Choose the smaller radius as the bore and the larger radius as the outside. Keep all cells inside that annulus.",
            ));
        }
        let material = &self.bodies[0].material;
        let law = material
            .elastic
            .as_ref()
            .ok_or_else(|| refuse("Choose isotropic elasticity."))?;
        let plastic=material.plastic.as_ref().filter(|law|law.curve.len()==1).ok_or_else(||refuse("Enter one yield point at zero plastic strain. A hardening curve requires an incremental collapse calculation."))?;
        if plastic.curve[0].plastic_strain != 0.
            || plastic.curve[0].temperature_k.is_some()
            || plastic.cyclic_hardening.is_some()
        {
            return Err(refuse(
                "Use a single ideal yield point at zero strain and constant temperature. Supply a cycle history for cyclic hardening.",
            ));
        }
        let step = &self.case.steps()[0];
        if step.conditions.len() != self.on_surfaces(step).count() {
            return Err(refuse(
                "Remove body acceleration and other loads. This cylinder limit covers a single internal pressure cycle.",
            ));
        }
        let mut pressure = None;
        let held = self.held_axes(step);
        for (surface, condition) in self.on_surfaces(step) {
            match condition.kind {
                ConditionKind::Pressure { pressure_pa }
                    if surface.name == *bore && pressure_pa > 0. =>
                {
                    pressure = Some(pressure_pa)
                }
                ConditionKind::Fixed { .. } | ConditionKind::Free => (),
                _ => {
                    return Err(refuse(
                        "Apply internal pressure alone, starting from zero. Remove external loads and imposed motion.",
                    ));
                }
            }
        }
        let pressure = pressure.ok_or_else(|| {
            refuse("Put a positive pressure on the bore to check the load range.")
        })?;
        let [min, max] = self.mesh.points.iter().fold(
            [f64::INFINITY, f64::NEG_INFINITY],
            |[low, high], &[_, _, z]| [low.min(z), high.max(z)],
        );
        let mut ends = [false; 2];
        let mut sides = [false; 2];
        for node in self.mesh.boundary_nodes() {
            let [x, y, z] = self.mesh.points[node];
            let axes = held.get(&node).copied().unwrap_or_default();
            for (side, end) in [min, max].into_iter().enumerate() {
                if (z - end).abs() < 1e-8 * (max - min) {
                    if !axes[2] {
                        return Err(refuse(
                            "Hold the two end planes in z to impose plane strain.",
                        ));
                    }
                    ends[side] = true;
                }
            }
            sides[0] |= axes[0] && x.abs() <= b * 1e-7;
            sides[1] |= axes[1] && y.abs() <= b * 1e-7;
            if (axes[0] && x.abs() > b * 1e-7) || (axes[1] && y.abs() > b * 1e-7) {
                return Err(refuse(
                    "Allow the cylinder to expand. Fix x only on x = 0 and y only on y = 0.",
                ));
            }
        }
        if !sides.into_iter().all(|side| side) {
            return Err(refuse(
                "Support the two symmetry planes in their normal directions.",
            ));
        }
        if !ends.into_iter().all(|end| end) {
            return Err(refuse(
                "Name both end planes and hold their axial displacement.",
            ));
        }
        let limit = pressures(
            a,
            b,
            plastic.curve[0].true_stress_pa,
            law.poisson_ratio,
            *shakedown,
        );
        if pressure >= limit || !limit.is_finite() {
            return Err(refuse(
                "The requested pressure reaches the capacity. Reduce the pressure or increase the wall thickness before solving.",
            ));
        }
        Ok(limit)
    }
}

fn pressures(a: f64, b: f64, yield_pa: f64, poisson: f64, shakedown: bool) -> f64 {
    let ratio_sq = (a / b).powi(2);
    let plastic = 2. * yield_pa * ((b - a) / a).ln_1p() / 3_f64.sqrt();
    if shakedown {
        let first =
            yield_pa * (1. - ratio_sq) / (3. + ((1. - 2. * poisson) * ratio_sq).powi(2)).sqrt();
        plastic.min(2. * first)
    } else {
        plastic
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_bore_cycles_before_it_collapses() {
        let collapse = pressures(1., 4., 300e6, 0.3, false);
        let repeated = pressures(1., 4., 300e6, 0.3, true);
        assert!((collapse - 480226453.5411775).abs() < 1.);
        assert!((repeated - 324725702.5867112).abs() < 1.);
    }
}
