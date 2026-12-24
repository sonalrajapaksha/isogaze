use crate::{SolveError, geometry::Vector, mesh_budget::ENTRIES, polymesh::PolyMesh};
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

#[derive(Debug, Clone)]
pub struct SolvedDataset {
    dataset: Dataset,
    solved: Option<SolvedCells>,
    inlet: Option<InletPoints>,
}

#[derive(Debug, Clone)]
struct SolvedCells {
    mesh: PolyMesh,
    pressure: Vec<f32>,
    velocity: Vec<f32>,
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
            inlet: None,
        }
    }
}

impl SolvedDataset {
    pub(crate) fn from_cells(
        mesh: PolyMesh,
        generation: u64,
        pressure: Vec<f32>,
        velocity: Vec<f32>,
    ) -> Result<Self, SolveError> {
        require_few_pieces(&mesh)?;
        let dataset =
            mesh.decomposed_dataset(generation, &[("p", 1, &pressure), ("U", 3, &velocity)])?;
        Ok(Self {
            dataset,
            inlet: None,
            solved: Some(SolvedCells {
                mesh,
                pressure,
                velocity,
            }),
        })
    }

    pub(crate) fn with_pressure_origin(mut self, origin: f64) -> Result<Self, SolveError> {
        if origin == 0. {
            return Ok(self);
        }
        let Some(field) = std::sync::Arc::make_mut(&mut self.dataset.fields)
            .iter_mut()
            .find(|field| field.name == "p")
        else {
            return Err(SolveError::Failed("missing OpenFOAM pressure".into()));
        };
        match &mut field.values {
            NumericBuffer::F32(values) => {
                for value in std::sync::Arc::make_mut(values) {
                    *value = (f64::from(*value) + origin) as f32;
                }
            }
            NumericBuffer::F64(values) => {
                for value in std::sync::Arc::make_mut(values) {
                    *value += origin;
                }
            }
            _ => return Err(SolveError::Failed("invalid OpenFOAM pressure type".into())),
        }
        if let Some(cells) = &mut self.solved {
            for p in &mut cells.pressure {
                *p = (f64::from(*p) + origin) as f32;
            }
        }
        Ok(self)
    }

    pub(crate) fn with_inlet(mut self, label: &str, points: Vec<usize>) -> Self {
        if let Some(field) = isogaze_core::flow::inlet_point_mask(label, self.points.len(), &points)
        {
            let mut fields = self.dataset.fields.to_vec();
            fields.retain(|existing| {
                existing.name != field.name || existing.association != field.association
            });
            fields.push(field);
            self.dataset.fields = fields.into();
            self.inlet = Some(InletPoints {
                label: label.into(),
                points,
            });
        }
        self
    }

    pub(crate) fn matches(&self, mesh: &PolyMesh) -> bool {
        match &self.solved {
            Some(solved) => solved.mesh.cell_count() == mesh.cell_count(),
            None if mesh.has_polyhedra() => {
                Some(self.dataset.cells.types.len()) == mesh.piece_count()
            }
            None => self.dataset.cells.types.len() == mesh.cell_count(),
        }
    }

    pub(crate) fn artifact_version(&self) -> u32 {
        if self.solved.is_some() {
            SOLVED_CELLS_VERSION
        } else {
            PIECES_VERSION
        }
    }
}

fn require_few_pieces(mesh: &PolyMesh) -> Result<(), SolveError> {
    let values = mesh
        .piece_count()
        .and_then(|pieces| (pieces as u64).checked_mul(VALUES_PER_CELL));
    if values.is_none_or(|values| values > ENTRIES) {
        return Err(SolveError::Budget(format!(
            "the solved cells split into pieces with more than {ENTRIES} values. Use larger cells"
        )));
    }
    Ok(())
}

pub(crate) fn require_room(mesh: &PolyMesh, limit: u64) -> Result<(), SolveError> {
    require_few_pieces(mesh)?;
    let stored = (mesh.points(), StoredSolvedCells::of(mesh, &[], &[]));
    let least =
        stored_bytes(&stored)? + mesh.cell_count() as u64 * VALUES_PER_CELL * SHORTEST_VALUE;
    if least > limit {
        return Err(SolveError::Budget(format!(
            "the result would need at least {} MiB, and one file may have {} MiB, so the case was not solved. Use larger cells",
            least.div_ceil(1 << 20),
            limit >> 20
        )));
    }
    Ok(())
}

fn stored_bytes(value: &impl Serialize) -> Result<u64, SolveError> {
    let mut size = ByteCount(0);
    serde_json::to_writer(&mut size, value)
        .map_err(|error| SolveError::Failed(error.to_string()))?;
    Ok(size.0)
}

pub(crate) fn stored_mesh_bytes(points: &[Vector], cells: &CellBlock) -> Result<u64, SolveError> {
    stored_bytes(&(points, StoredPieces::of(cells)))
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

#[derive(Debug, Clone, Serialize, Deserialize)]
struct InletPoints {
    label: String,
    points: Vec<usize>,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    fields: Vec<StoredField<'a>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inlet: Option<Cow<'a, InletPoints>>,
}

#[derive(Serialize, Deserialize)]
struct StoredPieces<'a> {
    types: Cow<'a, [u8]>,
    offsets: Cow<'a, [u64]>,
    connectivity: Cow<'a, [u64]>,
}

impl<'a> StoredPieces<'a> {
    fn of(cells: &'a CellBlock) -> Self {
        Self {
            types: Cow::Borrowed(&cells.types),
            offsets: Cow::Borrowed(&cells.offsets),
            connectivity: Cow::Borrowed(&cells.connectivity),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct StoredSolvedCells<'a> {
    faces: Cow<'a, [Vec<usize>]>,
    owner: Cow<'a, [usize]>,
    neighbour: Cow<'a, [usize]>,
    p: Vec<Option<f32>>,
    #[serde(rename = "U")]
    u: Vec<Option<f32>>,
}

impl<'a> StoredSolvedCells<'a> {
    fn of(mesh: &'a PolyMesh, pressure: &[f32], velocity: &[f32]) -> Self {
        let stored = |values: &[f32]| values.iter().copied().map(Some).collect();
        Self {
            p: stored(pressure),
            u: stored(velocity),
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
    values: Vec<Option<f64>>,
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
                Some(StoredSolvedCells::of(
                    &solved.mesh,
                    &solved.pressure,
                    &solved.velocity,
                )),
                Vec::new(),
            ),
            None => (
                &*dataset.points,
                Some(StoredPieces::of(&dataset.cells)),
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
                        values: (0..field.values.len())
                            .map(|index| field.values.value_f64(index))
                            .collect(),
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
            inlet: self
                .solved
                .as_ref()
                .and(self.inlet.as_ref())
                .map(Cow::Borrowed),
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
                        values: NumericBuffer::F64(
                            field
                                .values
                                .into_iter()
                                .map(|value| value.unwrap_or(f64::NAN))
                                .collect(),
                        ),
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
                let read = |values: Vec<Option<f32>>| {
                    values
                        .into_iter()
                        .map(|value| value.unwrap_or(f32::NAN))
                        .collect()
                };
                Self::from_cells(mesh, stored.source_generation, read(cells.p), read(cells.u))
                    .map(|dataset| match stored.inlet {
                        Some(inlet) => {
                            let inlet = inlet.into_owned();
                            dataset.with_inlet(&inlet.label, inlet.points)
                        }
                        None => dataset,
                    })
                    .map_err(D::Error::custom)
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
        SolvedDataset::from_cells(mesh.clone(), 7, values(cells), values(3 * cells)).unwrap()
    }

    #[test]
    fn each_solved_cell_is_stored_once_and_the_pieces_are_rebuilt_exactly() {
        let mesh = dual();
        let dataset = solved(&mesh);
        let stored = serde_json::to_value(&dataset).unwrap();
        assert_eq!(
            stored["solved_cells"]["p"].as_array().unwrap().len(),
            mesh.cell_count()
        );
        assert!(stored.get("cells").is_none());
        let text = serde_json::to_vec(&dataset).unwrap();
        let read: SolvedDataset = serde_json::from_slice(&text).unwrap();
        assert_eq!(*read, *dataset);
        assert_eq!(serde_json::to_vec(&read).unwrap(), text);
    }

    #[test]
    fn inlet_point_labels_survive_compact_solution_storage() {
        let original = solved(&dual()).with_inlet("cold_feed", vec![0, 1, 2]);
        let bytes = serde_json::to_vec(&original).unwrap();
        let read: SolvedDataset = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(isogaze_core::flow::inlet_label(&read), Some("cold_feed"));
        assert_eq!(*original, *read);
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
        assert!(refused(&|stored| stored["solved_cells"]["p"] = json!([1.])));
        assert!(refused(&|stored| stored["solved_cells"] = Value::Null));
    }

    fn read(solved_cells: Value) -> Result<SolvedDataset, String> {
        let text = json!({
            "schema_version": 1, "source_generation": 1,
            "points": [[0, 0, 0], [1, 0, 0], [0, 1, 0], [0, 0, 1]],
            "solved_cells": solved_cells,
        })
        .to_string();
        serde_json::from_str(&text).map_err(|error| error.to_string())
    }

    #[test]
    fn a_small_file_cannot_ask_for_a_large_dataset() {
        let fan = |corners: usize| {
            let face: Vec<_> = (0..corners).map(|corner| corner % 3).collect();
            read(json!({"faces": [face], "owner": [0], "neighbour": [], "p": [0], "U": [0, 0, 0]}))
        };
        assert_eq!(fan(20_000).unwrap().cells.types.len(), 9_999);
        let error = fan(5_000_000).unwrap_err();
        assert!(error.contains("Use larger cells"), "{error}");
    }

    #[test]
    fn a_file_cannot_choose_its_own_fields() {
        let text = json!({
            "schema_version": 1, "source_generation": 1,
            "points": [[0, 0, 0], [1, 0, 0], [0, 1, 0], [0, 0, 1]],
            "solved_cells": {"faces": [[0, 1, 2], [0, 1, 3]], "owner": [0, 1], "neighbour": []},
            "fields": [{"name": "p", "association": "cell",
                        "components": 9_223_372_036_854_775_808_u64, "values": []}],
        })
        .to_string();
        let error = serde_json::from_str::<SolvedDataset>(&text).unwrap_err();
        assert!(error.to_string().contains("missing field `p`"), "{error}");
    }

    #[test]
    fn single_precision_values_are_read_back_to_the_last_bit() {
        let value = f32::from_bits(0x15ae_43fd);
        let odd = [7.038_531e-26_f32, value, f32::MIN_POSITIVE, 0.1];
        for value in odd {
            let stored = read(json!({"faces": [[0, 1, 2]], "owner": [0], "neighbour": [],
                                     "p": [value], "U": [value, value, value]}))
            .unwrap();
            let text = serde_json::to_string(&stored).unwrap();
            let again: SolvedDataset = serde_json::from_str(&text).unwrap();
            let solved = again.solved.unwrap();
            assert_eq!(solved.pressure[0].to_bits(), value.to_bits(), "{value:e}");
        }
    }

    #[test]
    fn a_result_from_another_mesh_does_not_match() {
        let mesh = dual();
        let dataset = solved(&mesh);
        assert!(dataset.matches(&mesh));
        assert!(SolvedDataset::from((*dataset).clone()).matches(&mesh));
        let small = read(json!({"faces": [[0, 1, 2]], "owner": [0], "neighbour": [],
                                "p": [0], "U": [0, 0, 0]}))
        .unwrap();
        assert!(!small.matches(&mesh));
    }
}
