use crate::{CaseError, geometry::*, mesh_budget::MeshBudget};
use std::collections::BTreeMap;

const TOLERANCE: f64 = 1e-12;

pub(crate) struct MeshedSection {
    points: Vec<Vector>,
    triangles: Vec<[usize; 3]>,
    fixed: Vec<bool>,
    nodes: BTreeMap<usize, usize>,
}

impl MeshedSection {
    pub(crate) fn new(faces: &[(Vec<usize>, Vec<Vector>)]) -> Self {
        let mut ids = BTreeMap::new();
        let mut points = Vec::new();
        for (corners, positions) in faces {
            for (&corner, &position) in corners.iter().zip(positions) {
                ids.entry(corner).or_insert_with(|| {
                    points.push(position);
                    points.len() - 1
                });
            }
        }
        let mut uses = BTreeMap::<[usize; 2], usize>::new();
        let mut triangles = Vec::new();
        for (corners, positions) in faces {
            let centre = points.len();
            points.push(polygon_area_and_centre(positions).1);
            for (index, corner) in corners.iter().enumerate() {
                let a = ids[corner];
                let b = ids[&corners[(index + 1) % corners.len()]];
                triangles.push([a, b, centre]);
                *uses.entry([a.min(b), a.max(b)]).or_default() += 1;
            }
        }
        let mut fixed = vec![false; points.len()];
        for ([a, b], _) in uses.into_iter().filter(|(_, count)| *count == 1) {
            fixed[a] = true;
            fixed[b] = true;
        }
        Self {
            points,
            triangles,
            fixed,
            nodes: ids,
        }
    }

    pub(crate) fn developed_shape(
        &self,
        budget: &MeshBudget,
    ) -> Result<Option<Vec<f64>>, CaseError> {
        Ok(self
            .developed_shape_within(self.points.len(), budget)?
            .map(|mut speed| speed.split_off(self.nodes.len())))
    }

    pub(crate) fn nodal_shape(
        &self,
        budget: &MeshBudget,
    ) -> Result<Option<BTreeMap<usize, f64>>, CaseError> {
        Ok(self
            .developed_shape_within(self.points.len(), budget)?
            .map(|speed| {
                self.nodes
                    .iter()
                    .map(|(&node, &index)| (node, speed[index]))
                    .collect()
            }))
    }

    fn developed_shape_within(
        &self,
        steps: usize,
        budget: &MeshBudget,
    ) -> Result<Option<Vec<f64>>, CaseError> {
        let count = self.points.len();
        let mut diagonal = vec![0.; count];
        let mut couplings = BTreeMap::<[usize; 2], f64>::new();
        let mut load = vec![0.; count];
        for triangle in &self.triangles {
            let [a, b, c] = triangle.map(|node| self.points[node]);
            let opposite = [subtract(c, b), subtract(a, c), subtract(b, a)];
            let area = norm(cross(opposite[2], subtract(c, a))) / 2.;
            if area <= 0. {
                return Ok(None);
            }
            for i in 0..3 {
                load[triangle[i]] += area / 3.;
                diagonal[triangle[i]] += dot(opposite[i], opposite[i]) / (4. * area);
                let j = (i + 1) % 3;
                let pair = [triangle[i].min(triangle[j]), triangle[i].max(triangle[j])];
                *couplings.entry(pair).or_default() += dot(opposite[i], opposite[j]) / (4. * area);
            }
        }
        let couplings: Vec<_> = couplings
            .into_iter()
            .filter(|([a, b], _)| !self.fixed[*a] && !self.fixed[*b])
            .collect();
        let apply = |x: &[f64]| {
            let mut y: Vec<f64> = x.iter().zip(&diagonal).map(|(x, d)| x * d).collect();
            for &([a, b], value) in &couplings {
                y[a] += value * x[b];
                y[b] += value * x[a];
            }
            y
        };
        let inner = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
        let precondition =
            |r: &[f64]| -> Vec<f64> { r.iter().zip(&diagonal).map(|(r, d)| r / d).collect() };

        let mut speed = vec![0.; count];
        let mut residual: Vec<f64> = load
            .iter()
            .zip(&self.fixed)
            .map(|(&value, &fixed)| if fixed { 0. } else { value })
            .collect();
        let mut scaled = precondition(&residual);
        let mut direction = scaled.clone();
        let mut energy = inner(&residual, &scaled);
        let target = energy * TOLERANCE.powi(2);
        for _ in 0..steps {
            if energy <= target {
                break;
            }
            budget.require_active()?;
            let image = apply(&direction);
            let step = energy / inner(&direction, &image);
            for node in 0..count {
                speed[node] += step * direction[node];
                residual[node] -= step * image[node];
            }
            scaled = precondition(&residual);
            let next = inner(&residual, &scaled);
            let ratio = next / energy;
            energy = next;
            for node in 0..count {
                direction[node] = scaled[node] + ratio * direction[node];
            }
        }
        let shape = &speed[self.nodes.len()..];
        let converged = energy <= target;
        Ok((converged && shape.iter().all(|value| *value > 0.)).then_some(speed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_core::graph::CancellationToken;

    fn rectangle(cells: usize, width: f64) -> Vec<(Vec<usize>, Vec<Vector>)> {
        let node = |i: usize, j: usize| i * (cells + 1) + j;
        let at =
            |i: usize, j: usize| [0., width * i as f64 / cells as f64, j as f64 / cells as f64];
        (0..cells * cells)
            .map(|index| {
                let (i, j) = (index / cells, index % cells);
                let corners = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
                (
                    corners.map(|(i, j)| node(i, j)).to_vec(),
                    corners.map(|(i, j)| at(i, j)).to_vec(),
                )
            })
            .collect()
    }

    fn peak_over_mean(cells: usize) -> f64 {
        let shape = MeshedSection::new(&rectangle(cells, 1.))
            .developed_shape(&MeshBudget::new(&Default::default()))
            .unwrap()
            .unwrap();
        let mean = shape.iter().sum::<f64>() / shape.len() as f64;
        shape.iter().copied().fold(0., f64::max) / mean
    }

    #[test]
    fn a_square_section_approaches_the_exact_peak_velocity() {
        let exact = 2.0962;
        let coarse = (peak_over_mean(15) / exact - 1.).abs();
        let fine = (peak_over_mean(45) / exact - 1.).abs();
        assert!(fine < 0.002, "{fine}");
        assert!(fine < coarse / 5., "{coarse} {fine}");
    }

    #[test]
    fn a_profile_that_has_not_converged_is_not_returned() {
        let section = MeshedSection::new(&rectangle(15, 1.));
        let token = Default::default();
        let budget = MeshBudget::new(&token);
        assert!(section.developed_shape(&budget).unwrap().is_some());
        assert_eq!(section.developed_shape_within(8, &budget), Ok(None));
    }

    #[test]
    fn developed_nodes_keep_the_wall_fixed_when_the_inlet_is_numbered_backwards() {
        let mut faces = rectangle(4, 1.);
        faces.reverse();
        let section = MeshedSection::new(&faces);
        let token = CancellationToken::default();
        let speeds = section
            .nodal_shape(&MeshBudget::new(&token))
            .unwrap()
            .unwrap();
        for (&node, &speed) in &speeds {
            let wall = matches!(node % 5, 0 | 4) || matches!(node / 5, 0 | 4);
            assert_eq!(speed == 0., wall);
        }
        assert!(speeds[&12] > speeds[&7]);
    }

    #[test]
    fn cancellation_stops_the_profile() {
        let token = CancellationToken::default();
        token.cancel();
        let section = MeshedSection::new(&rectangle(15, 1.));
        assert_eq!(
            section.developed_shape(&MeshBudget::new(&token)),
            Err(CaseError::Cancelled)
        );
    }
}
