use super::{CellZone, MeshPatch, PolyMesh, invalid};
use crate::{CaseError, geometry::*, mesh_budget::MeshBudget};
use std::collections::{BTreeMap, BTreeSet};

type Edge = [usize; 2];

#[derive(Default)]
struct EdgeRing {
    links: Vec<[RingNode; 2]>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum RingNode {
    Cell(usize),
    Boundary(usize),
}

struct DualFace {
    owner: usize,
    neighbour: Option<usize>,
    points: Vec<usize>,
}

impl PolyMesh {
    pub(crate) fn is_tetrahedral(&self) -> bool {
        let mut faces_per_cell = BTreeMap::<usize, usize>::new();
        for &cell in self.owner.iter().chain(&self.neighbour) {
            *faces_per_cell.entry(cell).or_default() += 1;
        }
        self.faces.iter().all(|face| face.len() == 3)
            && faces_per_cell.values().all(|&count| count == 4)
    }

    pub(crate) fn median_dual(&self, budget: &MeshBudget) -> Result<Self, CaseError> {
        let internal = self.neighbour.len();
        let mut corners = vec![BTreeSet::new(); self.cell_count()];
        for (index, face) in self.faces.iter().enumerate() {
            corners[self.owner[index]].extend(face);
            if let Some(&neighbour) = self.neighbour.get(index) {
                corners[neighbour].extend(face);
            }
        }
        let mean = |nodes: &mut dyn Iterator<Item = usize>| {
            centroid(nodes.map(|node| self.points[node])).unwrap_or_default()
        };
        let mut points: Vec<Vector> = corners
            .iter()
            .map(|nodes| mean(&mut nodes.iter().copied()))
            .collect();
        let face_point = points.len();
        points.extend(
            self.faces[internal..]
                .iter()
                .map(|face| mean(&mut face.iter().copied())),
        );
        let boundary_nodes: BTreeSet<usize> =
            self.faces[internal..].iter().flatten().copied().collect();
        let node_points: BTreeMap<usize, usize> =
            boundary_nodes.iter().copied().zip(points.len()..).collect();
        points.extend(boundary_nodes.iter().map(|&node| self.points[node]));

        let mut rings = BTreeMap::<Edge, EdgeRing>::new();
        let mut edge_points = BTreeMap::<Edge, usize>::new();
        for (index, face) in self.faces.iter().enumerate() {
            let owner = RingNode::Cell(self.owner[index]);
            let other = match self.neighbour.get(index) {
                Some(&cell) => RingNode::Cell(cell),
                None => RingNode::Boundary(index - internal),
            };
            for edge in edges(face) {
                rings.entry(edge).or_default().links.push([owner, other]);
                if index >= internal && !edge_points.contains_key(&edge) {
                    edge_points.insert(edge, points.len());
                    points.push(midpoint(self.points[edge[0]], self.points[edge[1]]));
                }
            }
        }

        let mut faces = Vec::with_capacity(rings.len());
        for (edge, ring) in rings {
            let mut polygon: Vec<usize> = ring
                .ordered()
                .ok_or_else(|| invalid("faces", "cells around an edge do not form one closed fan"))?
                .into_iter()
                .map(|node| match node {
                    RingNode::Cell(cell) => cell,
                    RingNode::Boundary(face) => face_point + face,
                })
                .collect();
            polygon.extend(edge_points.get(&edge));
            let corners: Vec<_> = polygon.iter().map(|&point| points[point]).collect();
            let along = subtract(self.points[edge[1]], self.points[edge[0]]);
            if dot(polygon_area_and_centre(&corners).0, along) < 0. {
                polygon.reverse();
            }
            faces.push(DualFace {
                owner: edge[0],
                neighbour: Some(edge[1]),
                points: polygon,
            });
        }
        let dual_internal = faces.len();
        let mut patches = Vec::with_capacity(self.patches.len());
        for patch in &self.patches {
            let start = faces.len();
            for face in patch.faces.clone() {
                let corners = &self.faces[face];
                for (position, &node) in corners.iter().enumerate() {
                    let next = corners[(position + 1) % 3];
                    let previous = corners[(position + 2) % 3];
                    faces.push(DualFace {
                        owner: node,
                        neighbour: None,
                        points: vec![
                            node_points[&node],
                            edge_points[&sorted(node, next)],
                            face_point + face - internal,
                            edge_points[&sorted(previous, node)],
                        ],
                    });
                }
            }
            patches.push(MeshPatch {
                name: patch.name.clone(),
                faces: start..faces.len(),
            });
        }

        let mut zone_of = vec![usize::MAX; self.points.len()];
        for (index, zone) in self.zones.iter().enumerate() {
            for &cell in &zone.cells {
                for &node in &corners[cell] {
                    zone_of[node] = zone_of[node].min(index);
                }
            }
        }
        let mesh = Self {
            points,
            owner: faces.iter().map(|face| face.owner).collect(),
            neighbour: faces[..dual_internal]
                .iter()
                .filter_map(|face| face.neighbour)
                .collect(),
            faces: faces.into_iter().map(|face| face.points).collect(),
            patches,
            zones: self
                .zones
                .iter()
                .enumerate()
                .map(|(index, zone)| CellZone {
                    name: zone.name.clone(),
                    cells: (0..zone_of.len())
                        .filter(|&node| zone_of[node] == index)
                        .collect(),
                })
                .collect(),
            sha256: self.sha256.clone(),
        };
        mesh.validate(budget)?;
        Ok(mesh)
    }
}

impl EdgeRing {
    fn ordered(&self) -> Option<Vec<RingNode>> {
        let mut around = BTreeMap::<RingNode, Vec<RingNode>>::new();
        for &[first, second] in &self.links {
            around.entry(first).or_default().push(second);
            around.entry(second).or_default().push(first);
        }
        let ends = around.values().filter(|next| next.len() == 1).count();
        if around.values().any(|next| next.len() > 2) || !matches!(ends, 0 | 2) {
            return None;
        }
        let start = around
            .iter()
            .find(|(_, next)| next.len() == 1)
            .or_else(|| around.iter().next())
            .map(|(&node, _)| node)?;
        let mut ordered = vec![start];
        let mut previous = start;
        let mut current = *around[&start].first()?;
        while current != start {
            ordered.push(current);
            let next = around[&current]
                .iter()
                .copied()
                .find(|&node| node != previous);
            previous = current;
            match next {
                Some(node) => current = node,
                None => break,
            }
        }
        (ordered.len() == around.len()).then_some(ordered)
    }
}

fn sorted(a: usize, b: usize) -> Edge {
    [a.min(b), a.max(b)]
}

fn edges(face: &[usize]) -> [Edge; 3] {
    [
        sorted(face[0], face[1]),
        sorted(face[1], face[2]),
        sorted(face[2], face[0]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_meshes;
    use isogaze_core::graph::CancellationToken;

    fn volume(mesh: &PolyMesh) -> f64 {
        let mut total = 0.;
        for face in mesh.neighbour.len()..mesh.faces.len() {
            let (area, centre) = polygon_area_and_centre(&mesh.face_points(face));
            total += dot(area, centre) / 3.;
        }
        total
    }

    fn patch_areas(mesh: &PolyMesh) -> Vec<f64> {
        mesh.patches
            .iter()
            .map(|patch| {
                patch
                    .faces
                    .clone()
                    .map(|face| norm(polygon_area_and_centre(&mesh.face_points(face)).0))
                    .sum()
            })
            .collect()
    }

    #[test]
    fn the_dual_keeps_the_solid_and_has_one_closed_cell_per_node() {
        let root = tempfile::tempdir().unwrap();
        let token = CancellationToken::default();
        let tetrahedra =
            PolyMesh::read(&test_meshes::template_pipe_mesh(root.path()), &token).unwrap();
        assert!(tetrahedra.is_tetrahedral());
        let dual = tetrahedra.median_dual(&MeshBudget::new(&token)).unwrap();
        assert!(!dual.is_tetrahedral());
        assert_eq!(dual.cell_count(), tetrahedra.points.len());
        assert!((volume(&dual) / volume(&tetrahedra) - 1.).abs() < 1e-12);
        for (ours, theirs) in patch_areas(&dual).iter().zip(patch_areas(&tetrahedra)) {
            assert!((ours / theirs - 1.).abs() < 1e-12);
        }
        let mut open = vec![[0.; 3]; dual.cell_count()];
        for face in 0..dual.faces.len() {
            let (area, _) = polygon_area_and_centre(&dual.face_points(face));
            open[dual.owner[face]] = add(open[dual.owner[face]], area);
            if let Some(&cell) = dual.neighbour.get(face) {
                open[cell] = subtract(open[cell], area);
            }
        }
        assert!(open.into_iter().all(|gap| norm(gap) < 1e-18));
    }
}
