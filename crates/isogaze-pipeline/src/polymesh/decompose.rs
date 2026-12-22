use super::PolyMesh;
use crate::{SolveError, geometry::*};
use isogaze_core::{Association, CellBlock, Dataset, Field, NumericBuffer};

const VTK_TETRA: u8 = 10;
const VTK_PYRAMID: u8 = 14;
const LARGEST_STANDARD_FACE: usize = 4;

impl PolyMesh {
    pub(crate) fn has_polyhedra(&self) -> bool {
        self.faces
            .iter()
            .any(|face| face.len() > LARGEST_STANDARD_FACE)
    }

    pub(crate) fn piece_count(&self) -> Option<usize> {
        self.faces
            .iter()
            .enumerate()
            .try_fold(0_usize, |total, (index, face)| {
                let sides = 1 + usize::from(index < self.neighbour.len());
                total.checked_add(sides * ((face.len() - 1) / 2))
            })
    }

    pub(crate) fn decomposed_dataset(
        &self,
        generation: u64,
        fields: &[(&str, usize, &[f32])],
    ) -> Result<Dataset, SolveError> {
        let failed = |message: String| SolveError::Failed(message);
        let cells = self.cell_count();
        let first_centre = self.points.len();
        let mut sums = vec![([0.; 3], 0_u32); cells];
        let mut parents = Vec::new();
        let mut types = Vec::new();
        let mut offsets = Vec::new();
        let mut connectivity = Vec::new();
        for (index, face) in self.faces.iter().enumerate() {
            let sides = [
                Some((self.owner[index], true)),
                self.neighbour.get(index).map(|&cell| (cell, false)),
            ];
            for (cell, points_outward) in sides.into_iter().flatten() {
                for &corner in face {
                    sums[cell].0 = add(sums[cell].0, self.points[corner]);
                    sums[cell].1 += 1;
                }
                for piece in standard_pieces(face) {
                    let base = connectivity.len();
                    connectivity.extend(piece.iter().map(|&point| point as u64));
                    if points_outward {
                        connectivity[base..].reverse();
                    }
                    connectivity.push((first_centre + cell) as u64);
                    offsets.push(connectivity.len() as u64);
                    types.push(if piece.len() == LARGEST_STANDARD_FACE {
                        VTK_PYRAMID
                    } else {
                        VTK_TETRA
                    });
                    parents.push(cell);
                }
            }
        }
        let fields = fields
            .iter()
            .map(|(name, components, values)| {
                let components = *components;
                if cells.checked_mul(components) != Some(values.len()) {
                    return Err(failed(format!(
                        "the solver field {name} does not cover the {cells} cells"
                    )));
                }
                Ok(Field {
                    name: (*name).into(),
                    association: Association::Cell,
                    components,
                    values: NumericBuffer::F32(
                        parents
                            .iter()
                            .flat_map(|cell| &values[cell * components..][..components])
                            .copied()
                            .collect(),
                    ),
                })
            })
            .collect::<Result<_, SolveError>>()?;
        let mut points = self.points.clone();
        points.extend(
            sums.into_iter()
                .map(|(sum, count)| scale(sum, 1. / f64::from(count))),
        );
        Dataset::new(
            generation,
            points,
            CellBlock {
                types: types.into(),
                offsets: offsets.into(),
                connectivity: connectivity.into(),
            },
            fields,
        )
        .map_err(|error| failed(error.to_string()))
    }
}

fn standard_pieces(face: &[usize]) -> impl Iterator<Item = Vec<usize>> {
    (1..face.len() - 1).step_by(2).map(|first| {
        let last = (first + 2).min(face.len() - 1);
        let mut piece = vec![face[0]];
        piece.extend(&face[first..=last]);
        piece
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{mesh_budget::MeshBudget, test_meshes};
    use isogaze_core::graph::CancellationToken;

    fn signed_volume(dataset: &Dataset, cell: usize) -> f64 {
        let end = dataset.cells.offsets[cell] as usize;
        let start = cell
            .checked_sub(1)
            .map_or(0, |previous| dataset.cells.offsets[previous] as usize);
        let corners: Vec<Vector> = dataset.cells.connectivity[start..end]
            .iter()
            .map(|&point| dataset.points[point as usize])
            .collect();
        let (base, apex) = corners.split_at(corners.len() - 1);
        let (area, centre) = polygon_area_and_centre(base);
        dot(area, subtract(apex[0], centre)) / 3.
    }

    #[test]
    fn polyhedra_split_into_standard_cells_that_fill_the_solid_and_keep_their_values() {
        let root = tempfile::tempdir().unwrap();
        let token = CancellationToken::default();
        let mut budget = MeshBudget::new(&token);
        let tetrahedra =
            PolyMesh::read(&test_meshes::template_pipe_mesh(root.path()), &mut budget).unwrap();
        assert!(!tetrahedra.has_polyhedra());
        let dual = tetrahedra.median_dual(&mut budget).unwrap();
        assert!(dual.has_polyhedra());
        let labels: Vec<f32> = (0..dual.cell_count()).map(|cell| cell as f32).collect();
        let dataset = dual.decomposed_dataset(1, &[("p", 1, &labels)]).unwrap();

        let count = dataset.cells.types.len();
        assert_eq!(dual.piece_count(), Some(count));
        let volumes: Vec<f64> = (0..count)
            .map(|cell| signed_volume(&dataset, cell))
            .collect();
        let inverted: f64 = volumes.iter().filter(|volume| **volume < 0.).sum();
        let filled: f64 = volumes.iter().sum();
        assert!(-inverted / filled < 1e-3, "{inverted} of {filled}");
        let boundary: f64 = (dual.neighbour.len()..dual.faces.len())
            .map(|face| {
                let (area, centre) = polygon_area_and_centre(&dual.face_points(face));
                dot(area, centre) / 3.
            })
            .sum();
        assert!((filled / boundary - 1.).abs() < 1e-3, "{filled} {boundary}");

        let first_centre = dual.points.len() as u64;
        for cell in 0..count {
            let apex = dataset.cells.connectivity[dataset.cells.offsets[cell] as usize - 1];
            assert_eq!(
                dataset.fields[0].values.value_f64(cell),
                Some((apex - first_centre) as f64)
            );
        }
        assert!(dual.decomposed_dataset(1, &[("p", 3, &labels)]).is_err());
    }

    #[test]
    fn pieces_beside_a_concave_edge_are_not_inverted() {
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/phase07/dual/concave");
        let token = CancellationToken::default();
        let mut budget = MeshBudget::new(&token);
        let dual = PolyMesh::read(&directory, &mut budget)
            .unwrap()
            .median_dual(&mut budget)
            .unwrap();
        let labels = vec![0.; dual.cell_count()];
        let dataset = dual.decomposed_dataset(1, &[("p", 1, &labels)]).unwrap();
        let volumes: Vec<f64> = (0..dataset.cells.types.len())
            .map(|cell| signed_volume(&dataset, cell))
            .collect();
        let rounding = 1e-9 * volumes.iter().sum::<f64>() / volumes.len() as f64;
        let inverted: Vec<_> = volumes
            .iter()
            .filter(|volume| **volume < -rounding)
            .collect();
        assert!(inverted.is_empty(), "{inverted:?}");
    }
}
