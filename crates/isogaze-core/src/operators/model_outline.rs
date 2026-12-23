use super::{add, cell_shape::solid_cells, cross, dot, norm, scale, sub};
use crate::Dataset;
use std::collections::HashMap;

const NO_POINT: u64 = u64::MAX;

pub fn model_outline(dataset: &Dataset, crease_degrees: f64) -> Vec<[u64; 2]> {
    let mut faces: HashMap<[u64; 4], Option<[u64; 4]>> = HashMap::new();
    for (_, shape, corners) in solid_cells(&dataset.cells) {
        for face in shape.faces {
            let mut ids = [NO_POINT; 4];
            for (id, &corner) in ids.iter_mut().zip(*face) {
                *id = corners[corner];
            }
            let mut key = ids;
            key.sort_unstable();
            faces
                .entry(key)
                .and_modify(|seen| *seen = None)
                .or_insert(Some(ids));
        }
    }
    let mut creases: HashMap<[u64; 2], (bool, [f64; 3])> = HashMap::new();
    let least_cosine = crease_degrees.to_radians().cos();
    for face in faces.into_values().flatten() {
        let face = &face[..face.iter().take_while(|&&id| id != NO_POINT).count()];
        let corner = |index: usize| dataset.points[face[index] as usize];
        let area = (2..face.len()).fold([0.0; 3], |sum, last| {
            add(
                sum,
                cross(
                    sub(corner(last - 1), corner(0)),
                    sub(corner(last), corner(0)),
                ),
            )
        });
        let length = norm(area);
        if length == 0.0 {
            continue;
        }
        let normal = scale(area, 1.0 / length);
        for index in 0..face.len() {
            let (a, b) = (face[index], face[(index + 1) % face.len()]);
            creases
                .entry([a.min(b), a.max(b)])
                .and_modify(|(crease, first)| *crease = dot(*first, normal) < least_cosine)
                .or_insert((true, normal));
        }
    }
    let mut outline: Vec<_> = creases
        .into_iter()
        .filter_map(|(edge, (crease, _))| crease.then_some(edge))
        .collect();
    outline.sort_unstable();
    outline
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CellBlock;

    #[test]
    fn a_box_of_wedges_keeps_its_twelve_sides_and_no_diagonal() {
        let mesh = Dataset::new(
            1,
            vec![
                [0.0, 0.0, 0.0],
                [2.0, 0.0, 0.0],
                [2.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                [2.0, 0.0, 1.0],
                [2.0, 1.0, 1.0],
                [0.0, 1.0, 1.0],
            ],
            CellBlock {
                types: vec![13, 13].into(),
                offsets: vec![6, 12].into(),
                connectivity: vec![0, 1, 2, 4, 5, 6, 0, 2, 3, 4, 6, 7].into(),
            },
            Vec::new(),
        )
        .unwrap();
        let outline = model_outline(&mesh, 30.0);
        assert_eq!(outline.len(), 12);
        assert!(!outline.contains(&[0, 2]) && !outline.contains(&[4, 6]));
    }
}
