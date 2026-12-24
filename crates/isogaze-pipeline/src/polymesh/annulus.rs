use super::{CellZone, MeshPatch, PolyMesh};
use crate::{
    CaseError, RegionName,
    built_mesh::Annulus,
    mesh_budget::{MeshBudget, invalid},
};
use std::{
    collections::{BTreeMap, btree_map::Entry},
    f64::consts::TAU,
};

const FACES: [[usize; 4]; 6] = [
    [0, 3, 2, 1],
    [4, 5, 6, 7],
    [0, 1, 5, 4],
    [1, 2, 6, 5],
    [2, 3, 7, 6],
    [3, 0, 4, 7],
];

struct Face {
    points: [usize; 4],
    owner: usize,
}

impl PolyMesh {
    pub(crate) fn annulus(
        shape: Annulus,
        sha256: String,
        budget: &mut MeshBudget<'_>,
    ) -> Result<Self, CaseError> {
        let [nr, nt, nz] = shape.divisions.map(|count| count as usize);
        let cells = nr * nt * nz;
        budget
            .charge(64 * cells as u64)
            .map_err(|error| invalid("annulus", error))?;
        let point = |r, t, z| (r * nt + t % nt) * (nz + 1) + z;
        let mut points = Vec::with_capacity((nr + 1) * nt * (nz + 1));
        for r in 0..=nr {
            let radius = shape.inner_radius_m
                + (shape.outer_radius_m - shape.inner_radius_m) * r as f64 / nr as f64;
            for t in 0..nt {
                budget.require_active()?;
                let (sin, cos) = (TAU * t as f64 / nt as f64).sin_cos();
                for z in 0..=nz {
                    points.push([
                        radius * cos,
                        radius * sin,
                        shape.length_m * z as f64 / nz as f64,
                    ]);
                }
            }
        }
        let mut pending = BTreeMap::new();
        let mut boundary: [Vec<Face>; 4] = std::array::from_fn(|_| Vec::new());
        let mut internal = Vec::new();
        for r in 0..nr {
            for t in 0..nt {
                for z in 0..nz {
                    budget.require_active()?;
                    let cell = (r * nt + t) * nz + z;
                    let corners = [
                        point(r, t, z),
                        point(r + 1, t, z),
                        point(r + 1, t + 1, z),
                        point(r, t + 1, z),
                        point(r, t, z + 1),
                        point(r + 1, t, z + 1),
                        point(r + 1, t + 1, z + 1),
                        point(r, t + 1, z + 1),
                    ];
                    for (index, nodes) in FACES.iter().enumerate() {
                        let points = nodes.map(|node| corners[node]);
                        let side = match index {
                            0 if z == 0 => Some(0),
                            1 if z + 1 == nz => Some(1),
                            3 if r + 1 == nr => Some(2),
                            5 if r == 0 => Some(3),
                            _ => None,
                        };
                        if let Some(side) = side {
                            boundary[side].push(Face {
                                points,
                                owner: cell,
                            });
                            continue;
                        }
                        let mut key = points;
                        key.sort_unstable();
                        match pending.entry(key) {
                            Entry::Vacant(entry) => {
                                entry.insert(Face {
                                    points,
                                    owner: cell,
                                });
                            }
                            Entry::Occupied(entry) => {
                                let previous = entry.remove();
                                internal.push((previous.owner, cell, previous.points));
                            }
                        }
                    }
                }
            }
        }
        if !pending.is_empty() {
            return Err(invalid("annulus", "the mesh has an unpaired interior face"));
        }
        internal.sort_unstable_by_key(|&(owner, neighbour, _)| (owner, neighbour));
        let mut faces = Vec::with_capacity(internal.len() + 2 * nt * (nr + nz));
        let mut owner = Vec::with_capacity(faces.capacity());
        let mut neighbour = Vec::with_capacity(internal.len());
        for (lower, higher, nodes) in internal {
            faces.push(nodes.to_vec());
            owner.push(lower);
            neighbour.push(higher);
        }
        let mut patches = Vec::new();
        for (name, side) in ["inlet", "outlet", "outer", "inner"]
            .into_iter()
            .zip(boundary)
        {
            let start = faces.len();
            for face in side {
                faces.push(face.points.to_vec());
                owner.push(face.owner);
            }
            patches.push(MeshPatch {
                name: RegionName::new("annulus", name)?,
                faces: start..faces.len(),
            });
        }
        let mesh = Self {
            points,
            faces,
            owner,
            neighbour,
            patches,
            zones: vec![CellZone {
                name: RegionName::new("annulus", "fluid")?,
                cells: (0..cells).collect(),
            }],
            sha256,
        };
        mesh.validate(budget)?;
        Ok(mesh)
    }
}
