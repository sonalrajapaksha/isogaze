mod mesh;
mod writer;

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use thiserror::Error;

use crate::{CellBlock, DataError, Dataset, Field};

pub use writer::write_dataset;

pub const INPUT_LIMIT: usize = 16 * 1024 * 1024;
pub const DECODE_RESERVATION: u64 = 192 * 1024 * 1024;
const MAX_POINTS: usize = 500_000;
const MAX_INDICES: usize = 2_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Vtu,
    Pvd,
    Vtm,
    OpenFoam,
    VtkHdf,
    Exodus,
    Json,
    Stl,
    Obj,
    Ply,
    Off,
    Csv,
    Tsv,
    Msh,
    Inp,
}

pub const FORMATS: &[(Format, &str, &[&str], bool)] = &[
    (Format::Vtu, "VTK XML UnstructuredGrid", &["vtu"], true),
    (Format::Pvd, "ParaView time series", &["pvd"], false),
    (Format::Vtm, "VTK XML multiblock", &["vtm"], false),
    (Format::OpenFoam, "OpenFOAM via VTK", &["foam"], false),
    (Format::VtkHdf, "VTKHDF via VTK", &["vtkhdf"], false),
    (
        Format::Exodus,
        "Exodus II via VTK",
        &["e", "exo", "ex2"],
        false,
    ),
    (Format::Json, "Isogaze project or result", &["json"], false),
    (Format::Stl, "STL", &["stl"], true),
    (Format::Obj, "Wavefront OBJ", &["obj"], false),
    (Format::Ply, "PLY", &["ply"], true),
    (Format::Off, "Object File Format", &["off"], false),
    (Format::Csv, "CSV points", &["csv"], true),
    (Format::Tsv, "TSV points", &["tsv"], false),
    (Format::Msh, "Gmsh mesh", &["msh"], false),
    (Format::Inp, "Abaqus or CalculiX mesh", &["inp"], false),
];

impl Format {
    pub fn detect(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?;
        FORMATS.iter().find_map(|(format, _, extensions, _)| {
            extensions
                .iter()
                .any(|ext| extension.eq_ignore_ascii_case(ext))
                .then_some(*format)
        })
    }

    pub fn extension(self) -> &'static str {
        FORMATS.iter().find(|entry| entry.0 == self).unwrap().2[0]
    }

    pub fn label(self) -> &'static str {
        FORMATS.iter().find(|entry| entry.0 == self).unwrap().1
    }

    pub fn is_native_mesh(self) -> bool {
        matches!(
            self,
            Self::Stl
                | Self::Obj
                | Self::Ply
                | Self::Off
                | Self::Csv
                | Self::Tsv
                | Self::Msh
                | Self::Inp
        )
    }
}

pub fn extensions() -> impl Iterator<Item = &'static str> {
    FORMATS.iter().flat_map(|entry| entry.2.iter().copied())
}

pub fn supported_extensions() -> String {
    extensions()
        .map(|extension| format!(".{extension}"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Debug, Error)]
pub enum FormatError {
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("unsupported variant: {0}")]
    Unsupported(&'static str),
    #[error("malformed mesh: {0}")]
    Malformed(&'static str),
    #[error("mesh exceeds the native reader size limit")]
    Limit,
    #[error("invalid dataset: {0}")]
    Dataset(#[from] DataError),
}

pub fn read_mesh(path: &Path, format: Format, generation: u64) -> Result<Dataset, FormatError> {
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(FormatError::Malformed("expected a regular input file"));
    }
    if metadata.len() > INPUT_LIMIT as u64 {
        return Err(FormatError::Limit);
    }
    let mut bytes = Vec::new();
    file.take(INPUT_LIMIT as u64 + 1).read_to_end(&mut bytes)?;
    read_mesh_bytes(&bytes, format, generation)
}

pub fn read_mesh_bytes(
    bytes: &[u8],
    format: Format,
    generation: u64,
) -> Result<Dataset, FormatError> {
    if bytes.len() > INPUT_LIMIT {
        return Err(FormatError::Limit);
    }
    let mesh = match format {
        Format::Stl => mesh::stl(bytes)?,
        _ => {
            let input = std::str::from_utf8(bytes)
                .map_err(|_| FormatError::Unsupported("expected text input"))?;
            match format {
                Format::Obj => mesh::obj(input)?,
                Format::Off => mesh::off(input)?,
                Format::Ply => mesh::ply(input)?,
                Format::Csv => mesh::table(input, ',')?,
                Format::Tsv => mesh::table(input, '\t')?,
                Format::Msh => mesh::gmsh(input)?,
                Format::Inp => mesh::inp(input)?,
                _ => {
                    return Err(FormatError::Unsupported(
                        "no native mesh reader for this format",
                    ));
                }
            }
        }
    };
    Dataset::new(
        generation,
        mesh.points,
        CellBlock {
            types: mesh.types.into(),
            offsets: mesh.offsets.into(),
            connectivity: mesh.indices.into(),
        },
        mesh.fields,
    )
    .map_err(Into::into)
}

#[derive(Default)]
struct Mesh {
    points: Vec<[f64; 3]>,
    types: Vec<u8>,
    offsets: Vec<u64>,
    indices: Vec<u64>,
    fields: Vec<Field>,
}

impl Mesh {
    fn point(&mut self, point: [f64; 3]) -> Result<u64, FormatError> {
        if self.points.len() >= MAX_POINTS {
            return Err(FormatError::Limit);
        }
        let index = self.points.len() as u64;
        self.points.push(point);
        Ok(index)
    }

    fn cell(&mut self, kind: u8, indices: &[u64]) -> Result<(), FormatError> {
        if indices.len() > MAX_INDICES - self.indices.len() {
            return Err(FormatError::Limit);
        }
        self.indices.extend(indices);
        self.types.push(kind);
        self.offsets.push(self.indices.len() as u64);
        Ok(())
    }

    fn face(&mut self, indices: &[u64]) -> Result<(), FormatError> {
        self.cell(
            match indices.len() {
                3 => 5,
                4 => 9,
                _ => {
                    return Err(FormatError::Unsupported(
                        "only triangular and quadrilateral faces are supported",
                    ));
                }
            },
            indices,
        )
    }
}
