use crate::{SolveError, geometry::Vector, polymesh::PolyMesh};
use isogaze_core::{Association, CellBlock, Dataset, NumericBuffer};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use std::{
    borrow::Cow,
    io::{self, Write},
    ops::Deref,
};

const PIECES_VERSION: u32 = 1;
const SOLVED_CELLS_VERSION: u32 = 2;
const VALUES_PER_CELL: u64 = 4;
const SHORTEST_VALUE: u64 = "0.0,".len() as u64;

type CellField = (String, usize, Vec<f32>);

#[derive(Debug, Clone)]
pub struct SolvedDataset {
    dataset: Dataset,
    solved: Option<SolvedCells>,
}

#[derive(Debug, Clone)]
struct SolvedCells {
    mesh: PolyMesh,
    fields: Vec<CellField>,
}

impl Deref for SolvedDataset {
    type Target = Dataset;

    fn deref(&self) -> &Dataset {
        &self.dataset
    }
}

impl From<Dataset> for SolvedDataset {
    fn from(dataset: Dataset) -> Self {
        Self {
            dataset,
            solved: None,
        }
    }
}

impl SolvedDataset {
    pub(crate) fn from_cells(
        mesh: &PolyMesh,
        generation: u64,
        fields: &[(&str, usize, Vec<f32>)],
    ) -> Result<Self, SolveError> {
        Ok(Self {
            dataset: mesh.decomposed_dataset(generation, fields)?,
            solved: Some(SolvedCells {
                mesh: mesh.clone(),
                fields: fields
                    .iter()
                    .map(|(name, components, values)| {
                        ((*name).to_owned(), *components, values.clone())
                    })
                    .collect(),
            }),
        })
    }

    pub(crate) fn artifact_version(&self) -> u32 {
        if self.solved.is_some() {
            SOLVED_CELLS_VERSION
        } else {
            PIECES_VERSION
        }
    }
}

pub(crate) fn require_room(mesh: &PolyMesh, limit: u64) -> Result<(), SolveError> {
    let mut size = ByteCount(0);
    serde_json::to_writer(&mut size, &(mesh.points(), StoredSolvedCells::of(mesh)))
        .map_err(|error| SolveError::Failed(error.to_string()))?;
    let least = size.0 + mesh.cell_count() as u64 * VALUES_PER_CELL * SHORTEST_VALUE;
    if least > limit {
        return Err(SolveError::Budget(format!(
            "the result would need at least {} MiB, and one file may have {} MiB, so the case was not solved. Use larger cells",
            least.div_ceil(1 << 20),
            limit >> 20
        )));
    }
    Ok(())
}

struct ByteCount(u64);

impl Write for ByteCount {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.0 += buffer.len() as u64;
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
struct StoredDataset<'a> {
    schema_version: u32,
    source_generation: u64,
    points: Cow<'a, [Vector]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cells: Option<StoredPieces<'a>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    solved_cells: Option<StoredSolvedCells<'a>>,
    fields: Vec<StoredField<'a>>,
}

#[derive(Serialize, Deserialize)]
struct StoredPieces<'a> {
    types: Cow<'a, [u8]>,
    offsets: Cow<'a, [u64]>,
    connectivity: Cow<'a, [u64]>,
}

#[derive(Serialize, Deserialize)]
struct StoredSolvedCells<'a> {
    faces: Cow<'a, [Vec<usize>]>,
    owner: Cow<'a, [usize]>,
    neighbour: Cow<'a, [usize]>,
}

impl<'a> StoredSolvedCells<'a> {
    fn of(mesh: &'a PolyMesh) -> Self {
        Self {
            faces: mesh.faces().into(),
            owner: mesh.owner().into(),
            neighbour: mesh.neighbour().into(),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct StoredField<'a> {
    name: Cow<'a, str>,
    association: Location,
    components: usize,
    values: StoredValues,
}

#[derive(Serialize)]
#[serde(untagged)]
enum StoredValues {
    Single(Vec<Option<f32>>),
    Double(Vec<Option<f64>>),
}

impl<'de> Deserialize<'de> for StoredValues {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::deserialize(deserializer).map(Self::Double)
    }
}

impl StoredValues {
    fn to_single(&self) -> Vec<f32> {
        match self {
            Self::Single(values) => values
                .iter()
                .map(|value| value.unwrap_or(f32::NAN))
                .collect(),
            Self::Double(values) => values
                .iter()
                .map(|value| value.map_or(f32::NAN, |value| value as f32))
                .collect(),
        }
    }

    fn into_double(self) -> Vec<f64> {
        match self {
            Self::Single(values) => values
                .into_iter()
                .map(|value| value.map_or(f64::NAN, f64::from))
                .collect(),
            Self::Double(values) => values
                .into_iter()
                .map(|value| value.unwrap_or(f64::NAN))
                .collect(),
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Location {
    Point,
    Cell,
}

impl Serialize for SolvedDataset {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let dataset = &self.dataset;
        let (points, cells, solved_cells, fields) = match &self.solved {
            Some(solved) => (
                solved.mesh.points(),
                None,
                Some(StoredSolvedCells::of(&solved.mesh)),
                solved
                    .fields
                    .iter()
                    .map(|(name, components, values)| StoredField {
                        name: name.into(),
                        association: Location::Cell,
                        components: *components,
                        values: StoredValues::Single(
                            values.iter().map(|value| Some(*value)).collect(),
                        ),
                    })
                    .collect(),
            ),
            None => (
                &*dataset.points,
                Some(StoredPieces {
                    types: Cow::Borrowed(&dataset.cells.types),
                    offsets: Cow::Borrowed(&dataset.cells.offsets),
                    connectivity: Cow::Borrowed(&dataset.cells.connectivity),
                }),
                None,
                dataset
                    .fields
                    .iter()
                    .map(|field| StoredField {
                        name: Cow::Borrowed(&field.name),
                        association: match field.association {
                            Association::Point => Location::Point,
                            Association::Cell => Location::Cell,
                        },
                        components: field.components,
                        values: StoredValues::Double(
                            (0..field.values.len())
                                .map(|index| field.values.value_f64(index))
                                .collect(),
                        ),
                    })
                    .collect(),
            ),
        };
        StoredDataset {
            schema_version: dataset.schema_version,
            source_generation: dataset.source_generation,
            points: points.into(),
            cells,
            solved_cells,
            fields,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SolvedDataset {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let stored = StoredDataset::deserialize(deserializer)?;
        match (stored.cells, stored.solved_cells) {
            (Some(cells), None) => Dataset::from_schema(
                stored.schema_version,
                stored.source_generation,
                stored.points.into_owned(),
                CellBlock {
                    types: cells.types.into(),
                    offsets: cells.offsets.into(),
                    connectivity: cells.connectivity.into(),
                },
                stored
                    .fields
                    .into_iter()
                    .map(|field| isogaze_core::Field {
                        name: field.name.into_owned(),
                        association: match field.association {
                            Location::Point => Association::Point,
                            Location::Cell => Association::Cell,
                        },
                        components: field.components,
                        values: NumericBuffer::F64(field.values.into_double().into()),
                    })
                    .collect(),
            )
            .map(Self::from)
            .map_err(D::Error::custom),
            (None, Some(cells)) => {
                let mesh = PolyMesh::from_cells(
                    stored.points.into_owned(),
                    cells.faces.into_owned(),
                    cells.owner.into_owned(),
                    cells.neighbour.into_owned(),
                )
                .map_err(D::Error::custom)?;
                let fields: Vec<(&str, usize, Vec<f32>)> = stored
                    .fields
                    .iter()
                    .map(|field| (&*field.name, field.components, field.values.to_single()))
                    .collect();
                Self::from_cells(&mesh, stored.source_generation, &fields).map_err(D::Error::custom)
            }
            _ => Err(D::Error::custom(
                "a dataset needs either cells or solved_cells",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{mesh_budget::MeshBudget, test_meshes};
    use isogaze_core::graph::CancellationToken;
    use serde_json::{Value, json};

    fn dual() -> PolyMesh {
        let root = tempfile::tempdir().unwrap();
        let token = CancellationToken::default();
        let mut budget = MeshBudget::new(&token);
        PolyMesh::read(&test_meshes::template_pipe_mesh(root.path()), &mut budget)
            .unwrap()
            .median_dual(&mut budget)
            .unwrap()
    }

    fn solved(mesh: &PolyMesh) -> SolvedDataset {
        let values = |count: usize| (0..count).map(|index| 1. / (index as f32 + 3.)).collect();
        let cells = mesh.cell_count();
        SolvedDataset::from_cells(
            mesh,
            7,
            &[("p", 1, values(cells)), ("U", 3, values(3 * cells))],
        )
        .unwrap()
    }

    #[test]
    fn each_solved_cell_is_stored_once_and_the_pieces_are_rebuilt_exactly() {
        let mesh = dual();
        let dataset = solved(&mesh);
        let stored = serde_json::to_value(&dataset).unwrap();
        assert_eq!(
            stored["fields"][0]["values"].as_array().unwrap().len(),
            mesh.cell_count()
        );
        assert!(stored.get("cells").is_none());
        let text = serde_json::to_vec(&dataset).unwrap();
        let read: SolvedDataset = serde_json::from_slice(&text).unwrap();
        assert_eq!(*read, *dataset);
        assert_eq!(serde_json::to_vec(&read).unwrap(), text);
    }

    #[test]
    fn a_dataset_stored_as_pieces_is_still_read() {
        let pieces = SolvedDataset::from((*solved(&dual())).clone());
        let read: SolvedDataset =
            serde_json::from_slice(&serde_json::to_vec(&pieces).unwrap()).unwrap();
        assert_eq!(read.points, pieces.points);
        assert_eq!(read.cells, pieces.cells);
        for (read, field) in read.fields.iter().zip(pieces.fields.iter()) {
            assert!(
                (0..field.values.len())
                    .all(|index| read.values.value_f64(index) == field.values.value_f64(index))
            );
        }
    }

    #[test]
    fn a_result_that_cannot_fit_is_refused_from_its_mesh() {
        let mesh = dual();
        let size = serde_json::to_vec(&solved(&mesh)).unwrap().len() as u64;
        require_room(&mesh, size).unwrap();
        let error = require_room(&mesh, size * 3 / 4).unwrap_err().to_string();
        assert!(error.contains("Use larger cells"), "{error}");
    }

    #[test]
    fn a_damaged_file_is_refused() {
        let whole = serde_json::to_value(solved(&dual())).unwrap();
        let refused = |change: &dyn Fn(&mut Value)| {
            let mut stored = whole.clone();
            change(&mut stored);
            serde_json::from_value::<SolvedDataset>(stored).is_err()
        };
        assert!(!refused(&|_| {}));
        assert!(refused(
            &|stored| stored["solved_cells"]["faces"][0][0] = json!(99_999_999)
        ));
        assert!(refused(
            &|stored| stored["solved_cells"]["faces"][0] = json!([0, 1])
        ));
        assert!(refused(
            &|stored| stored["solved_cells"]["owner"][0] = json!(99_999_999)
        ));
        assert!(refused(
            &|stored| stored["solved_cells"]["owner"] = json!([])
        ));
        assert!(refused(
            &|stored| stored["fields"][0]["values"] = json!([1.])
        ));
        assert!(refused(&|stored| stored["solved_cells"] = Value::Null));
    }
}
