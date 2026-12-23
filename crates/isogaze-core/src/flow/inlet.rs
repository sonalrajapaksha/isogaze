use std::collections::BTreeMap;

use crate::{
    Association, Dataset, Field, NumericBuffer,
    operators::solid_cells,
    shape::{self, Element},
};

use super::{FlowError, Point, add, curved, scale, sub};

const PREFIX: &str = "flow_inlet:";

pub fn inlet_point_mask(label: &str, point_count: usize, points: &[usize]) -> Option<Field> {
    if label.trim().is_empty()
        || points.is_empty()
        || points.iter().any(|&point| point >= point_count)
    {
        return None;
    }
    let mut values = vec![0; point_count];
    for &index in points {
        values[index] = 1;
    }
    Some(Field {
        name: format!("{PREFIX}{label}"),
        association: Association::Point,
        components: 1,
        values: NumericBuffer::U8(values.into()),
    })
}

pub fn inlet_label(dataset: &Dataset) -> Option<&str> {
    let mut labels = dataset
        .fields
        .iter()
        .filter(|field| field.association == Association::Point && field.components == 1)
        .filter_map(|field| field.name.strip_prefix(PREFIX))
        .filter(|label| !label.is_empty());
    let label = labels.next()?;
    labels.next().is_none().then_some(label)
}

pub(super) fn labelled_seeds(
    mesh: &Dataset,
    count: usize,
    cancelled: &impl Fn() -> bool,
) -> Result<Option<Vec<Point>>, FlowError> {
    let Some(label) = inlet_label(mesh) else {
        return Ok(None);
    };
    let name = format!("{PREFIX}{label}");
    let field = mesh
        .field(Association::Point, &name)
        .expect("inlet label names a point mask");
    let centre = |ids: &[u64]| {
        ids.iter().fold([0.0; 3], |sum, &id| {
            add(sum, scale(mesh.points[id as usize], 1.0 / ids.len() as f64))
        })
    };
    let mut faces = BTreeMap::new();
    let on_patch = |id: u64| field.values.value_f64(id as usize) == Some(1.0);
    let mut record = |mut ids: Vec<u64>, seed: Option<Point>| {
        ids.sort_unstable();
        faces
            .entry(ids)
            .and_modify(|previous| *previous = None)
            .or_insert(seed);
    };
    for (cell, shape, corners) in solid_cells(&mesh.cells) {
        if cell.is_multiple_of(256) && cancelled() {
            return Err(FlowError::Cancelled);
        }
        for face in shape.faces {
            let ids: Vec<_> = face.iter().map(|&local| corners[local]).collect();
            if !ids.iter().copied().all(on_patch) {
                continue;
            }
            let outside = centre(&ids);
            let inside = centre(corners);
            record(ids, Some(add(outside, scale(sub(inside, outside), 0.001))));
        }
    }
    let mut start = 0;
    for (index, (&kind, &end)) in mesh
        .cells
        .types
        .iter()
        .zip(mesh.cells.offsets.iter())
        .enumerate()
    {
        if index.is_multiple_of(256) && cancelled() {
            return Err(FlowError::Cancelled);
        }
        let end = end as usize;
        let ids = &mesh.cells.connectivity[std::mem::replace(&mut start, end)..end];
        let Some(element) =
            shape::element(kind).filter(|element| element.dimension == 3 && element.is_quadratic())
        else {
            continue;
        };
        let nodes = curved::coordinates(mesh, ids);
        let nodes = &nodes[..ids.len()];
        let centre = std::array::from_fn(|axis| {
            (0..element.corners)
                .map(|node| element.node_place(node)[axis])
                .sum::<f64>()
                / element.corners as f64
        });
        let inside = element.position(nodes, centre);
        for face in element.faces {
            let ids: Vec<_> = face.iter().map(|&local| ids[local]).collect();
            if !ids.iter().copied().all(on_patch) {
                continue;
            }
            let face = shape::element(Element::face_type(face)).expect("quadratic solid face");
            let coordinates = curved::coordinates(mesh, &ids);
            let middle = if face.corners == 3 {
                [1.0 / 3.0, 1.0 / 3.0, 0.0]
            } else {
                [0.5, 0.5, 0.0]
            };
            let outside = face.position(&coordinates[..ids.len()], middle);
            let seed = [0.001, 0.01, 0.1].into_iter().find_map(|step| {
                let seed = add(outside, scale(sub(inside, outside), step));
                element.locate(nodes, seed).map(|_| seed)
            });
            record(ids, seed);
        }
    }
    let candidates: Vec<_> = faces.into_values().flatten().collect();
    if candidates.is_empty() {
        return Err(FlowError::InvalidInletPatch(label.to_owned()));
    }
    let count = count.min(candidates.len());
    Ok(Some(
        (0..count)
            .map(|i| candidates[(i * candidates.len() + candidates.len() / 2) / count])
            .collect(),
    ))
}
