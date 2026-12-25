use super::SolidModel;
use crate::{
    CaseError,
    general::Quantity,
    geometry::{Vector, norm, subtract},
};

impl SolidModel {
    pub(super) fn crack_opening(
        &self,
        quantity: &Quantity,
        displacement: &[Vector],
    ) -> Result<f64, CaseError> {
        let Quantity::ModeI {
            upper_face,
            lower_face,
            tip_m,
            distance_m,
            plane_strain,
            release_rate,
        } = quantity
        else {
            unreachable!("only mode I requests a crack opening")
        };
        let refuse = |detail: &str| CaseError::UnsuitableRegion {
            region: upper_face.to_string(),
            detail: detail.into(),
        };
        let upper = &self.mesh.surface(upper_face)?.measure.nodes;
        let lower = &self.mesh.surface(lower_face)?.measure.nodes;
        let tolerance = 1e-7 * self.extent_m();
        let tip = self.node_at(*tip_m)?;
        if *distance_m <= 0. || !distance_m.is_finite() {
            return Err(refuse(
                "Choose a finite positive sampling distance in metres.",
            ));
        }
        if !upper.contains(&tip) || !lower.contains(&tip) || *distance_m < 100. * tolerance {
            return Err(refuse(
                "Select the shared crack tip and two distinct faces. Increase the sampling distance or refine the crack mesh.",
            ));
        }
        let material =
            self.bodies[0].material.elastic.as_ref().ok_or_else(|| {
                refuse("Choose one isotropic elastic material to recover mode I.")
            })?;
        let young = material.young_modulus_pa;
        let modulus = if *plane_strain {
            young / (1. - material.poisson_ratio.powi(2))
        } else {
            young
        };
        let at = |distance: f64| -> Result<f64, CaseError> {
            let mut probe = *tip_m;
            probe[0] -= distance;
            let find = |nodes: &std::collections::BTreeSet<usize>| {
                let mut found = nodes
                    .iter()
                    .copied()
                    .filter(|&node| norm(subtract(self.mesh.points[node], probe)) <= tolerance);
                let node=found.next().ok_or_else(||refuse("Put matching nodes on both faces at the requested distance and twice that distance behind the tip along negative x."))?;
                if found.next().is_some() {
                    return Err(refuse(
                        "Several crack nodes coincide on one face. Split the upper and lower faces into separate regions.",
                    ));
                }
                Ok(node)
            };
            let above = find(upper)?;
            let below = find(lower)?;
            if above == below {
                return Err(refuse(
                    "The crack faces share a node behind the tip. Separate the two faces before meshing.",
                ));
            }
            let jump = subtract(displacement[above], displacement[below]);
            if jump[1] <= 0. || jump[0].hypot(jump[2]) > 0.05 * jump[1] {
                return Err(refuse(
                    "The crack faces close or slide. Check the face order and opening direction. Choose mixed mode analysis if the shear is intentional.",
                ));
            }
            Ok(modulus * jump[1] * (std::f64::consts::TAU / distance).sqrt() / 8.)
        };
        let near = at(*distance_m)?;
        let far = at(2. * distance_m)?;
        if (near - far).abs() > 0.1 * near || !near.is_finite() {
            return Err(refuse(
                "The two crack opening estimates differ by over ten percent. Refine the tip and sample closer to the front.",
            ));
        }
        let intensity = 2. * near - far;
        let output = if *release_rate {
            intensity.powi(2) / modulus
        } else {
            intensity
        };
        if !output.is_finite() {
            return Err(refuse(
                "The computed crack value overflows. Check force, length and modulus units.",
            ));
        }
        Ok(output)
    }
}
