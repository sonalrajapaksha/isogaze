use super::{CellZone, MeshPatch, PolyMesh, invalid};
use crate::{CaseError, geometry::*, mesh_budget::MeshBudget};
use std::collections::{BTreeMap, BTreeSet};

type Edge = [usize; 2];
type Link = [RingNode; 2];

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

struct Corners {
    nodes: Vec<[usize; 4]>,
    dual_cells: Vec<[usize; 4]>,
    dual_cell_count: usize,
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

    pub(crate) fn median_dual(&self, budget: &mut MeshBudget) -> Result<Self, CaseError> {
        let internal = self.neighbour.len();
        let boundary_faces = self.faces.len() - internal;
        let charge = |budget: &mut MeshBudget, entries: usize| {
            budget
                .charge(entries as u64)
                .map_err(|detail| invalid("faces", detail))
        };
        charge(budget, 7 * self.cell_count() + 19 * boundary_faces)?;
        let corners = Corners::of(self, budget)?;
        let mean = |nodes: &[usize]| {
            centroid(nodes.iter().map(|&node| self.points[node])).unwrap_or_default()
        };
        let mut points: Vec<Vector> = corners.nodes.iter().map(|nodes| mean(nodes)).collect();
        self.require_outward_faces(&points, budget)?;
        let face_point = points.len();
        points.extend(self.faces[internal..].iter().map(|face| mean(face)));

        let mut node_points = BTreeMap::<usize, usize>::new();
        let mut edge_points = BTreeMap::<Edge, usize>::new();
        let mut rings = BTreeMap::<Edge, Vec<Link>>::new();
        for (index, face) in self.faces.iter().enumerate() {
            budget.require_active()?;
            let owner = RingNode::Cell(self.owner[index]);
            let other = match self.neighbour.get(index) {
                Some(&cell) => RingNode::Cell(cell),
                None => RingNode::Boundary(index - internal),
            };
            for (first, second) in sides(face) {
                let edge = sorted(first, second);
                rings.entry(edge).or_default().push(if first < second {
                    [owner, other]
                } else {
                    [other, owner]
                });
                if index >= internal {
                    edge_points.entry(edge).or_insert_with(|| {
                        points.push(midpoint(self.points[first], self.points[second]));
                        points.len() - 1
                    });
                    node_points
                        .entry(corners.dual_cell(self.owner[index], first))
                        .or_insert_with(|| {
                            points.push(self.points[first]);
                            points.len() - 1
                        });
                }
            }
        }
        charge(budget, 3 * rings.len())?;

        let mut faces = Vec::with_capacity(rings.len() + 3 * boundary_faces);
        for (edge, links) in rings {
            budget.require_active()?;
            let [start, end] = edge.map(|node| self.points[node]);
            let refused = |detail: &str| {
                invalid(
                    "faces",
                    format!(
                        "the cells around the edge from {} to {} {detail}",
                        position(start),
                        position(end)
                    ),
                )
            };
            let ring = ordered(&links).ok_or_else(|| {
                refused("do not form one closed fan, so parts of the mesh touch only along it")
            })?;
            let cell = ring.iter().find_map(|node| match node {
                RingNode::Cell(cell) => Some(*cell),
                RingNode::Boundary(_) => None,
            });
            let cell = cell.ok_or_else(|| refused("are missing"))?;
            let polygon: Vec<usize> = edge_points
                .get(&edge)
                .copied()
                .into_iter()
                .chain(ring.into_iter().map(|node| match node {
                    RingNode::Cell(cell) => cell,
                    RingNode::Boundary(face) => face_point + face,
                }))
                .collect();
            let outline: Vec<_> = polygon.iter().map(|&point| points[point]).collect();
            let area = polygon_area_and_centre(&outline).0;
            if !is_positive(dot(area, subtract(end, start))) {
                return Err(refused("overlap each other"));
            }
            faces.push(DualFace {
                owner: corners.dual_cell(cell, edge[0]),
                neighbour: Some(corners.dual_cell(cell, edge[1])),
                points: polygon,
            });
        }
        faces.sort_by_key(|face| (face.owner, face.neighbour));
        let dual_internal = faces.len();
        let mut patches = Vec::with_capacity(self.patches.len());
        for patch in &self.patches {
            let start = faces.len();
            for face in patch.faces.clone() {
                budget.require_active()?;
                let nodes = &self.faces[face];
                for (position, &node) in nodes.iter().enumerate() {
                    let next = nodes[(position + 1) % 3];
                    let previous = nodes[(position + 2) % 3];
                    let owner = corners.dual_cell(self.owner[face], node);
                    faces.push(DualFace {
                        owner,
                        neighbour: None,
                        points: vec![
                            node_points[&owner],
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

        let mesh = Self {
            points,
            owner: faces.iter().map(|face| face.owner).collect(),
            neighbour: faces[..dual_internal]
                .iter()
                .filter_map(|face| face.neighbour)
                .collect(),
            faces: faces.into_iter().map(|face| face.points).collect(),
            patches,
            zones: self.dual_zones(&corners)?,
            sha256: self.sha256.clone(),
        };
        mesh.validate(budget)?;
        if let Some(face) = mesh.boundary_face_behind_its_cell() {
            return Err(invalid(
                "points",
                format!(
                    "the solver cell around {} has its centre behind its own boundary face, because the fluid bends around a part that is too thin for the cells there. Use smaller cells or a thicker part",
                    position(mesh.points[mesh.faces[face][0]])
                ),
            ));
        }
        Ok(mesh)
    }

    fn require_outward_faces(
        &self,
        centres: &[Vector],
        budget: &MeshBudget,
    ) -> Result<(), CaseError> {
        for (index, &owner) in self.owner.iter().enumerate() {
            budget.require_active()?;
            let (area, centre) = polygon_area_and_centre(&self.face_points(index));
            let neighbour = self.neighbour.get(index).map(|&cell| (cell, -1.));
            for (cell, outward) in std::iter::once((owner, 1.)).chain(neighbour) {
                if !is_positive(outward * dot(area, subtract(centre, centres[cell]))) {
                    return Err(invalid(
                        "faces",
                        format!(
                            "face {index} does not point out of cell {cell}, so the cell is flat or inverted, or the face lists its points in the wrong order"
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    fn dual_zones(&self, corners: &Corners) -> Result<Vec<CellZone>, CaseError> {
        let mut zone_of = vec![usize::MAX; corners.dual_cell_count];
        for (index, zone) in self.zones.iter().enumerate() {
            for &cell in &zone.cells {
                for dual_cell in corners.dual_cells[cell] {
                    zone_of[dual_cell] = zone_of[dual_cell].min(index);
                }
            }
        }
        let mut cells = vec![Vec::new(); self.zones.len()];
        for (dual_cell, zone) in zone_of.into_iter().enumerate() {
            cells[zone].push(dual_cell);
        }
        self.zones
            .iter()
            .zip(cells)
            .map(|(zone, cells)| {
                if cells.is_empty() {
                    return Err(invalid(
                        "cellZones",
                        format!(
                            "zone {} is too thin for the flow solver, which has one cell for each node: every node of the zone also belongs to an earlier zone",
                            zone.name
                        ),
                    ));
                }
                Ok(CellZone {
                    name: zone.name.clone(),
                    cells,
                })
            })
            .collect()
    }
}

impl Corners {
    fn of(mesh: &PolyMesh, budget: &MeshBudget) -> Result<Self, CaseError> {
        let mut found = vec![Vec::with_capacity(4); mesh.cell_count()];
        for (index, face) in mesh.faces.iter().enumerate() {
            budget.require_active()?;
            let (owner, neighbour) = mesh.face_cells(index);
            for cell in std::iter::once(owner).chain(neighbour) {
                for node in face {
                    if !found[cell].contains(node) {
                        found[cell].push(*node);
                    }
                }
            }
        }
        let nodes = found
            .into_iter()
            .enumerate()
            .map(|(cell, nodes)| {
                <[usize; 4]>::try_from(nodes).map_err(|_| {
                    invalid(
                        "faces",
                        format!("the four triangles of cell {cell} do not form a tetrahedron"),
                    )
                })
            })
            .collect::<Result<Vec<_>, _>>()?;

        let mut groups: Vec<usize> = (0..4 * nodes.len()).collect();
        for (index, &neighbour) in mesh.neighbour.iter().enumerate() {
            budget.require_active()?;
            for &node in &mesh.faces[index] {
                let [a, b] = [mesh.owner[index], neighbour]
                    .map(|cell| root(&mut groups, 4 * cell + slot(&nodes[cell], node)));
                groups[a.max(b)] = a.min(b);
            }
        }
        let mut numbers = BTreeMap::<[usize; 2], usize>::new();
        let keys: Vec<[usize; 2]> = (0..groups.len())
            .map(|corner| [nodes[corner / 4][corner % 4], root(&mut groups, corner)])
            .collect();
        for &key in &keys {
            numbers.insert(key, 0);
        }
        for (number, value) in numbers.values_mut().enumerate() {
            *value = number;
        }
        budget.require_active()?;
        Ok(Self {
            dual_cells: (0..nodes.len())
                .map(|cell| std::array::from_fn(|corner| numbers[&keys[4 * cell + corner]]))
                .collect(),
            dual_cell_count: numbers.len(),
            nodes,
        })
    }

    fn dual_cell(&self, cell: usize, node: usize) -> usize {
        self.dual_cells[cell][slot(&self.nodes[cell], node)]
    }
}

fn slot(nodes: &[usize; 4], node: usize) -> usize {
    nodes
        .iter()
        .position(|&candidate| candidate == node)
        .expect("the node is a corner of the cell")
}

fn root(groups: &mut [usize], mut corner: usize) -> usize {
    while groups[corner] != corner {
        groups[corner] = groups[groups[corner]];
        corner = groups[corner];
    }
    corner
}

fn ordered(links: &[Link]) -> Option<Vec<RingNode>> {
    let next: BTreeMap<_, _> = links.iter().map(|&[from, to]| (from, to)).collect();
    let reached: BTreeSet<_> = links.iter().map(|&[_, to]| to).collect();
    if next.len() != links.len() || reached.len() != links.len() {
        return None;
    }
    let first = next.keys().find(|node| !reached.contains(node));
    let start = *first.or_else(|| next.keys().next())?;
    let mut ring = vec![start];
    let mut current = start;
    while let Some(&node) = next.get(&current).filter(|&&node| node != start) {
        ring.push(node);
        current = node;
    }
    let nodes = links.len() + usize::from(first.is_some());
    (ring.len() == nodes).then_some(ring)
}

fn is_positive(value: f64) -> bool {
    value > 0.
}

fn position([x, y, z]: Vector) -> String {
    format!("({x}, {y}, {z}) m")
}

fn sorted(a: usize, b: usize) -> Edge {
    [a.min(b), a.max(b)]
}

fn sides(face: &[usize]) -> [(usize, usize); 3] {
    [(face[0], face[1]), (face[1], face[2]), (face[2], face[0])]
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
        let mut budget = MeshBudget::new(&token);
        let tetrahedra =
            PolyMesh::read(&test_meshes::template_pipe_mesh(root.path()), &mut budget).unwrap();
        assert!(tetrahedra.is_tetrahedral());
        let dual = tetrahedra.median_dual(&mut budget).unwrap();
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

    fn fixture(name: &str) -> PolyMesh {
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/phase07/dual")
            .join(name);
        PolyMesh::read(&directory, &mut MeshBudget::new(&Default::default())).unwrap()
    }

    fn dual_of(name: &str) -> PolyMesh {
        fixture(name)
            .median_dual(&mut MeshBudget::new(&Default::default()))
            .unwrap()
    }

    fn separate_bodies(mesh: &PolyMesh) -> usize {
        let mut body: Vec<usize> = (0..mesh.cell_count()).collect();
        loop {
            let before = body.clone();
            for (&owner, &neighbour) in mesh.owner.iter().zip(&mesh.neighbour) {
                let joined = body[owner].min(body[neighbour]);
                body[owner] = joined;
                body[neighbour] = joined;
            }
            if body == before {
                break;
            }
        }
        body.into_iter().collect::<BTreeSet<_>>().len()
    }

    #[test]
    fn bodies_that_touch_at_a_node_stay_separate() {
        let source = fixture("shared-node");
        assert_eq!(separate_bodies(&source), 2);
        let dual = source
            .median_dual(&mut MeshBudget::new(&Default::default()))
            .unwrap();
        assert_eq!(separate_bodies(&dual), 2);
        assert_eq!(dual.cell_count(), source.points.len() + 1);
        assert!((volume(&dual) / volume(&source) - 1.).abs() < 1e-12);
    }

    #[test]
    fn a_point_that_no_face_uses_gets_no_cell() {
        assert_eq!(
            dual_of("unused-point").cell_count(),
            fixture("unused-point").points.len() - 1
        );
    }

    #[test]
    fn a_boundary_face_that_points_into_its_cell_is_refused() {
        let mut mesh = fixture("unused-point");
        let wall = mesh.patches.last().unwrap().faces.start;
        mesh.faces[wall].reverse();
        let error = mesh
            .median_dual(&mut MeshBudget::new(&Default::default()))
            .unwrap_err();
        assert!(
            error.to_string().contains(&format!("face {wall}")),
            "{error}"
        );
    }

    #[test]
    fn cancellation_stops_the_build_before_it_can_fail() {
        let token = CancellationToken::default();
        token.cancel();
        assert_eq!(
            fixture("shared-edge")
                .median_dual(&mut MeshBudget::new(&token))
                .unwrap_err(),
            CaseError::Cancelled
        );
    }

    #[test]
    fn the_dual_is_charged_to_the_budget_of_the_file() {
        let token = CancellationToken::default();
        let mut budget = MeshBudget::new(&token);
        while budget.charge(1000).is_ok() {}
        let error = fixture("concave").median_dual(&mut budget).unwrap_err();
        assert!(error.to_string().contains("entries"), "{error}");
    }
}
