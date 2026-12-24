use super::{OperatorError, lerp3};
use crate::{Association, CellBlock, Dataset, Field, NumericBuffer};
use std::collections::HashMap;

pub(super) const VERTEX: u8 = 1;
pub(super) const POLYLINE: u8 = 4;
pub(super) const TRIANGLE: u8 = 5;
pub(super) const QUAD: u8 = 9;

#[derive(Clone, Copy)]
pub(super) struct Blend {
    pub(super) ends: [u64; 2],
    pub(super) share: f64,
}

impl Blend {
    pub(super) fn vertex(id: u64) -> Self {
        Self {
            ends: [id, id],
            share: 0.0,
        }
    }

    pub(super) fn between(a: u64, b: u64, share: f64) -> Self {
        if a == b || share <= 0.0 {
            Self::vertex(a)
        } else if share >= 1.0 {
            Self::vertex(b)
        } else if a < b {
            Self {
                ends: [a, b],
                share,
            }
        } else {
            Self {
                ends: [b, a],
                share: 1.0 - share,
            }
        }
    }
}

#[derive(Default)]
pub(super) struct DerivedMesh {
    blends: Vec<Blend>,
    ids: HashMap<[u64; 2], u64>,
    types: Vec<u8>,
    offsets: Vec<u64>,
    connectivity: Vec<u64>,
    source_cells: Vec<usize>,
}

impl DerivedMesh {
    pub(super) fn point(&mut self, blend: Blend) -> u64 {
        let blends = &mut self.blends;
        *self.ids.entry(blend.ends).or_insert_with(|| {
            blends.push(blend);
            blends.len() as u64 - 1
        })
    }

    pub(super) fn cell(&mut self, cell_type: u8, corners: &[u64], source_cell: usize) {
        self.connectivity.extend_from_slice(corners);
        self.types.push(cell_type);
        self.offsets.push(self.connectivity.len() as u64);
        self.source_cells.push(source_cell);
    }

    pub(super) fn polygon(&mut self, corners: impl IntoIterator<Item = Blend>, source_cell: usize) {
        let mut ring: Vec<u64> = Vec::with_capacity(6);
        for corner in corners {
            let id = self.point(corner);
            if !ring.contains(&id) {
                ring.push(id);
            }
        }
        let mut last = 1;
        while last + 1 < ring.len() {
            if last + 2 < ring.len() {
                self.cell(
                    QUAD,
                    &[ring[0], ring[last], ring[last + 1], ring[last + 2]],
                    source_cell,
                );
                last += 2;
            } else {
                self.cell(
                    TRIANGLE,
                    &[ring[0], ring[last], ring[last + 1]],
                    source_cell,
                );
                last += 1;
            }
        }
    }

    pub(super) fn into_dataset(self, source: &Dataset) -> Result<Dataset, OperatorError> {
        let points = self
            .blends
            .iter()
            .map(|blend| {
                let [from, to] = blend.ends.map(|end| source.points[end as usize]);
                lerp3(from, to, blend.share)
            })
            .collect();
        let fields = source
            .fields
            .iter()
            .map(|field| match field.association {
                Association::Point => blended_field(field, &self.blends),
                Association::Cell => gathered_field(field, &self.source_cells),
            })
            .collect();
        Ok(Dataset::new(
            source.source_generation,
            points,
            CellBlock {
                types: self.types.into(),
                offsets: self.offsets.into(),
                connectivity: self.connectivity.into(),
            },
            fields,
        )?
        .with_pieces_of(source.pieces_among(&self.source_cells)))
    }
}

pub(super) fn empty_like(source: &Dataset) -> Result<Dataset, OperatorError> {
    DerivedMesh::default().into_dataset(source)
}

pub(crate) fn extract_cells(source: &Dataset, cells: &[usize]) -> Result<Dataset, OperatorError> {
    let mut types = Vec::with_capacity(cells.len());
    let mut offsets = Vec::with_capacity(cells.len());
    let mut connectivity = Vec::new();
    for &cell in cells {
        types.push(source.cells.types[cell]);
        connectivity.extend_from_slice(cell_corners(&source.cells, cell));
        offsets.push(connectivity.len() as u64);
    }
    with_used_points(source, types, offsets, connectivity, cells)
}

pub(super) fn with_used_points(
    source: &Dataset,
    types: Vec<u8>,
    offsets: Vec<u64>,
    mut connectivity: Vec<u64>,
    source_cells: &[usize],
) -> Result<Dataset, OperatorError> {
    let mut used = vec![false; source.points.len()];
    for &corner in &connectivity {
        used[corner as usize] = true;
    }
    let kept: Vec<usize> = (0..used.len()).filter(|&point| used[point]).collect();
    drop(used);
    let mut renumbered = vec![0_u64; source.points.len()];
    for (new, &old) in kept.iter().enumerate() {
        renumbered[old] = new as u64;
    }
    for corner in &mut connectivity {
        *corner = renumbered[*corner as usize];
    }
    let fields = source
        .fields
        .iter()
        .map(|field| match field.association {
            Association::Point => gathered_field(field, &kept),
            Association::Cell => gathered_field(field, source_cells),
        })
        .collect();
    Ok(Dataset::new(
        source.source_generation,
        kept.iter().map(|&point| source.points[point]).collect(),
        CellBlock {
            types: types.into(),
            offsets: offsets.into(),
            connectivity: connectivity.into(),
        },
        fields,
    )?
    .with_pieces_of(source.pieces_among(source_cells)))
}

pub(super) fn cell_corners(cells: &CellBlock, cell: usize) -> &[u64] {
    let start = cell
        .checked_sub(1)
        .map_or(0, |before| cells.offsets[before] as usize);
    &cells.connectivity[start..cells.offsets[cell] as usize]
}

fn blended_field(field: &Field, blends: &[Blend]) -> Field {
    let value = |tuple: u64, component: usize| {
        field
            .values
            .value_f64(tuple as usize * field.components + component)
            .unwrap_or(f64::NAN)
    };
    let values: Vec<f64> = blends
        .iter()
        .flat_map(|blend| {
            (0..field.components).map(move |component| {
                let from = value(blend.ends[0], component);
                if blend.share == 0.0 {
                    from
                } else {
                    from + blend.share * (value(blend.ends[1], component) - from)
                }
            })
        })
        .collect();
    Field {
        values: NumericBuffer::F64(values.into()),
        ..field.clone()
    }
}

pub(crate) fn gathered_field(field: &Field, tuples: &[usize]) -> Field {
    macro_rules! gather {
        ($($variant:ident),*) => {
            match &field.values {
                $(NumericBuffer::$variant(values) => NumericBuffer::$variant(
                    tuples
                        .iter()
                        .flat_map(|&tuple| {
                            let start = tuple * field.components;
                            values[start..start + field.components].iter().copied()
                        })
                        .collect(),
                ),)*
            }
        };
    }
    Field {
        values: gather!(I8, U8, I16, U16, I32, U32, I64, U64, F32, F64),
        ..field.clone()
    }
}
