use crate::{solid_analysis::results::von_mises, solid_mesh::SolidMesh};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PeakCause {
    Support,
    LoadTransfer,
    SurfaceJunction,
    Unresolved,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StressPeak {
    pub point_m: [f64; 3],
    pub von_mises_pa: f64,
    pub regions: Vec<String>,
    pub likely_cause: PeakCause,
    pub element_span_m: f64,
}

impl StressPeak {
    pub(crate) fn locate(
        mesh: &SolidMesh,
        stress: &[[f64; 6]],
        held: impl Fn(usize) -> bool,
        loaded: impl Fn(usize) -> bool,
    ) -> Option<Self> {
        Self::locate_where(mesh, stress, held, loaded, |_| true)
    }

    pub(crate) fn locate_where(
        mesh: &SolidMesh,
        stress: &[[f64; 6]],
        held: impl Fn(usize) -> bool,
        loaded: impl Fn(usize) -> bool,
        include: impl Fn(usize) -> bool,
    ) -> Option<Self> {
        let (node, value) = stress
            .iter()
            .enumerate()
            .filter(|(i, _)| include(*i))
            .map(|(i, &s)| (i, von_mises(s)))
            .max_by(|a, b| a.1.total_cmp(&b.1))?;
        let point_m = mesh.points[node];
        let regions: Vec<_> = mesh
            .surfaces
            .iter()
            .filter(|surface| surface.measure.nodes.contains(&node))
            .map(|surface| surface.name.to_string())
            .collect();
        let likely_cause = if held(node) {
            PeakCause::Support
        } else if loaded(node) {
            PeakCause::LoadTransfer
        } else if regions.len() > 1 {
            PeakCause::SurfaceJunction
        } else {
            PeakCause::Unresolved
        };
        let element_span_m = mesh
            .elements
            .iter()
            .filter(|cell| cell.contains(&node))
            .flatten()
            .map(|&other| {
                crate::geometry::norm(crate::geometry::subtract(mesh.points[other], point_m))
            })
            .fold(0., f64::max);
        Some(Self {
            point_m,
            von_mises_pa: value,
            regions,
            likely_cause,
            element_span_m,
        })
    }
}

impl StressPeak {
    pub fn singular_corner(
        &self,
        document: &crate::GeometryDocument,
        tolerance_m: f64,
    ) -> Option<crate::EdgeId> {
        if !tolerance_m.is_finite() || tolerance_m <= 0. {
            return None;
        }
        let mut candidates = document.edges.iter().filter(|edge| {
            if edge.join != crate::EdgeJoin::Concave
                || !matches!(edge.curve, crate::Curve::Line { .. })
                || edge.faces.len() != 2
            {
                return false;
            }
            if !edge.faces.iter().all(|id| {
                document
                    .face(id)
                    .is_some_and(|face| matches!(face.surface, crate::Surface::Plane {}))
            }) {
                return false;
            }
            let Some([a, b]) = edge.ends_m else {
                return false;
            };
            let ab = crate::geometry::subtract(b, a);
            let ap = crate::geometry::subtract(self.point_m, a);
            let length_squared = crate::geometry::dot(ab, ab);
            if length_squared <= 0. {
                return false;
            }
            let t = (crate::geometry::dot(ap, ab) / length_squared).clamp(0., 1.);
            crate::geometry::norm(std::array::from_fn(|i| ap[i] - t * ab[i])) <= tolerance_m
        });
        let edge = candidates.next()?;
        candidates.next().is_none().then(|| edge.id.clone())
    }
}

impl StressPeak {
    pub(crate) fn unresolved_on_refinement(&self, fine: &Self) -> bool {
        if matches!(fine.likely_cause, PeakCause::Unresolved) {
            return false;
        }
        let printed_resolution = |value: f64| {
            if value > 0.0 {
                10.0_f64.powf(value.log10().floor() - 5.0)
            } else {
                0.0
            }
        };
        let uncertainty =
            0.5 * (printed_resolution(self.von_mises_pa) + printed_resolution(fine.von_mises_pa));
        fine.element_span_m >= self.element_span_m
            || fine.von_mises_pa - self.von_mises_pa > uncertainty
    }
}

#[cfg(test)]
mod fatigue_peak_tests {
    use super::*;

    #[test]
    fn smooth_fillet_and_sharp_support_at_two_local_scales() {
        for radius in [0.002, 0.007] {
            let coarse = StressPeak {
                point_m: [radius, 0., 0.],
                von_mises_pa: 200e6,
                regions: vec!["root".into(), "side".into()],
                likely_cause: PeakCause::Support,
                element_span_m: radius / 2.0,
            };
            let sharp = StressPeak {
                von_mises_pa: coarse.von_mises_pa * 2.0_f64.sqrt(),
                element_span_m: radius / 4.0,
                ..coarse.clone()
            };
            assert!(coarse.unresolved_on_refinement(&sharp));
            let fillet = StressPeak {
                likely_cause: PeakCause::Unresolved,
                point_m: [radius / 2.0_f64.sqrt(), radius / 2.0_f64.sqrt(), 0.0],
                regions: vec!["fillet".into()],
                ..sharp
            };
            assert!(!coarse.unresolved_on_refinement(&fillet));
        }
    }
}
