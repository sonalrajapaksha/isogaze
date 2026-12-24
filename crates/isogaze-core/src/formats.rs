mod element_order;
mod frd;
mod gmsh_results;
mod legacy;
mod mesh;
mod parallel;
mod streamed;
mod surface_file;
mod writer;
mod xml;
mod xml_payload;

use std::fs::OpenOptions;
use std::io::{self, Read};
use std::path::Path;

use thiserror::Error;

use crate::{CellBlock, DataError, Dataset, Field};

pub use frd::{FrdFrame, read_frd_file_admitted};
pub use streamed::{ReadProgress, read_vtk_file_admitted};
pub use surface_file::read_surface_file_admitted;
pub use writer::{write_dataset, write_vtu};
pub(crate) use xml_payload::width as value_width;

pub const INPUT_LIMIT: usize = 16 * 1024 * 1024;
pub const DECODE_RESERVATION: u64 = 192 * 1024 * 1024;
const MAX_POINTS: usize = 500_000;
const MAX_INDICES: usize = 2_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Vtu,
    Vtk,
    Frd,
    Vtp,
    Vti,
    Vtr,
    Vts,
    Pvtu,
    Pvtp,
    Pvti,
    Pvtr,
    Pvts,
    Pvd,
    Vtm,
    OpenFoam,
    VtkHdf,
    Exodus,
    Ensight,
    Cgns,
    Fluent,
    Tecplot,
    Plot3d,
    Xdmf,
    Netcdf,
    Png,
    Jpeg,
    Bmp,
    Tiff,
    Pnm,
    MetaImage,
    Nifti,
    Nrrd,
    Mrc,
    Tga,
    Byu,
    Facet,
    Mni,
    Xyz,
    Ucd,
    GeoJson,
    Gltf,
    Vtpd,
    Vtpc,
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
    (Format::Vtk, "Legacy VTK", &["vtk"], false),
    (Format::Frd, "CalculiX FRD", &["frd"], false),
    (Format::Vtp, "VTK XML PolyData", &["vtp"], true),
    (Format::Vti, "VTK XML ImageData", &["vti"], false),
    (Format::Vtr, "VTK XML RectilinearGrid", &["vtr"], false),
    (Format::Vts, "VTK XML StructuredGrid", &["vts"], false),
    (
        Format::Pvtu,
        "Parallel VTK XML UnstructuredGrid",
        &["pvtu"],
        false,
    ),
    (Format::Pvtp, "Parallel VTK XML PolyData", &["pvtp"], false),
    (Format::Pvti, "Parallel VTK XML ImageData", &["pvti"], false),
    (
        Format::Pvtr,
        "Parallel VTK XML RectilinearGrid",
        &["pvtr"],
        false,
    ),
    (
        Format::Pvts,
        "Parallel VTK XML StructuredGrid",
        &["pvts"],
        false,
    ),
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
    (Format::Ensight, "EnSight via VTK", &["case"], false),
    (Format::Cgns, "CGNS via VTK", &["cgns"], false),
    (Format::Fluent, "Fluent via VTK", &["cas"], false),
    (Format::Tecplot, "Tecplot via VTK", &["tec"], false),
    (Format::Plot3d, "PLOT3D via VTK", &["p3d"], false),
    (Format::Xdmf, "XDMF via VTK", &["xdmf", "xmf"], false),
    (Format::Netcdf, "NetCDF via VTK", &["nc"], false),
    (Format::Png, "PNG via VTK", &["png"], false),
    (Format::Jpeg, "JPEG via VTK", &["jpg"], false),
    (Format::Bmp, "BMP via VTK", &["bmp"], false),
    (Format::Tiff, "TIFF via VTK", &["tiff"], false),
    (Format::Pnm, "Netpbm PPM via VTK", &["ppm"], false),
    (Format::MetaImage, "MetaImage via VTK", &["mha"], false),
    (Format::Nifti, "NIfTI via VTK", &["nii"], false),
    (Format::Nrrd, "NRRD via VTK", &["nrrd"], false),
    (Format::Mrc, "MRC via VTK", &["mrc"], false),
    (Format::Tga, "Targa via VTK", &["tga"], false),
    (Format::Byu, "BYU geometry via VTK", &["byu"], false),
    (Format::Facet, "FACET via VTK", &["facet"], false),
    (Format::Mni, "MNI Object via VTK", &["mni"], false),
    (Format::Xyz, "XYZ points via VTK", &["xyz"], false),
    (Format::Ucd, "AVS UCD via VTK", &["ucd"], false),
    (Format::GeoJson, "GeoJSON via VTK", &["geojson"], false),
    (Format::Gltf, "glTF via VTK", &["gltf"], false),
    (
        Format::Vtpd,
        "VTK XML partitioned dataset via VTK",
        &["vtpd"],
        false,
    ),
    (
        Format::Vtpc,
        "VTK XML partitioned collection via VTK",
        &["vtpc"],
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

    pub fn adapter_name(self) -> Option<&'static str> {
        match self {
            Self::Ensight => Some("ensight"),
            Self::Cgns => Some("cgns"),
            Self::Fluent => Some("fluent"),
            Self::Tecplot => Some("tecplot"),
            Self::Plot3d => Some("plot3d"),
            Self::Xdmf => Some("xdmf"),
            Self::Netcdf => Some("netcdf"),
            Self::Png => Some("png"),
            Self::Jpeg => Some("jpg"),
            Self::Bmp => Some("bmp"),
            Self::Tiff => Some("tiff"),
            Self::Pnm => Some("ppm"),
            Self::MetaImage => Some("mha"),
            Self::Nifti => Some("nii"),
            Self::Nrrd => Some("nrrd"),
            Self::Mrc => Some("mrc"),
            Self::Tga => Some("tga"),
            Self::Byu => Some("byu"),
            Self::Facet => Some("facet"),
            Self::Mni => Some("mni"),
            Self::Xyz => Some("xyz"),
            Self::Ucd => Some("ucd"),
            Self::GeoJson => Some("geojson"),
            Self::Gltf => Some("gltf"),
            Self::Vtpd => Some("vtpd"),
            Self::Vtpc => Some("vtpc"),
            _ => None,
        }
    }

    pub fn is_native_mesh(self) -> bool {
        matches!(
            self,
            Self::Vtk
                | Self::Frd
                | Self::Pvtu
                | Self::Pvtp
                | Self::Pvti
                | Self::Pvtr
                | Self::Pvts
                | Self::Vtp
                | Self::Vti
                | Self::Vtr
                | Self::Vts
                | Self::Stl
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
    #[error(transparent)]
    Partition(#[from] crate::partition::PartitionError),
    #[error(transparent)]
    Admission(#[from] crate::admission::AdmissionError),
}

pub fn parallel_piece_paths(path: &Path) -> Result<Vec<std::path::PathBuf>, FormatError> {
    match Format::detect(path) {
        Some(
            format @ (Format::Pvtu | Format::Pvtp | Format::Pvti | Format::Pvtr | Format::Pvts),
        ) => parallel::paths(path, format),
        _ => Ok(Vec::new()),
    }
}

pub fn read_mesh(path: &Path, format: Format, generation: u64) -> Result<Dataset, FormatError> {
    if matches!(
        format,
        Format::Pvtu | Format::Pvtp | Format::Pvti | Format::Pvtr | Format::Pvts
    ) {
        return parallel::read(path, format, generation);
    }
    if format == Format::Frd {
        return read_frd_frames(path, generation)?
            .into_iter()
            .next()
            .map(|frame| frame.dataset.as_ref().clone())
            .ok_or(FormatError::Malformed("FRD has no geometry"));
    }
    if matches!(format, Format::Stl | Format::Ply) {
        let budgets = crate::admission::ProductBudgets::detect(&std::env::temp_dir())?;
        if let Some((dataset, _)) = read_surface_file_admitted(
            path,
            format,
            generation,
            &budgets,
            &Default::default(),
            &mut |_| {},
        )? {
            return Ok(dataset);
        }
    }
    read_mesh_bytes(&read_bounded(path, INPUT_LIMIT)?, format, generation)
}

fn read_bounded(path: &Path, limit: usize) -> Result<Vec<u8>, FormatError> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(FormatError::Malformed("expected a regular input file"));
    }
    if metadata.len() > limit as u64 {
        return Err(FormatError::Limit);
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(FormatError::Limit);
    }
    Ok(bytes)
}

pub fn read_mesh_bytes(
    bytes: &[u8],
    format: Format,
    generation: u64,
) -> Result<Dataset, FormatError> {
    if bytes.len() > INPUT_LIMIT {
        return Err(FormatError::Limit);
    }
    let bytes = match format {
        Format::Stl => bytes,
        _ => without_mark(bytes),
    };
    let mesh = match format {
        Format::Stl => mesh::stl(bytes)?,
        Format::Ply => mesh::ply(bytes)?,
        Format::Vtk => legacy::parse(bytes)?,
        Format::Frd => {
            return Ok(read_frd_bytes(bytes, generation)?[0]
                .dataset
                .as_ref()
                .clone());
        }
        Format::Vtu | Format::Vtp | Format::Vti | Format::Vtr | Format::Vts => {
            xml::parse(bytes, format)?
        }
        _ => {
            let input = std::str::from_utf8(bytes)
                .map_err(|_| FormatError::Unsupported("expected text input"))?;
            match format {
                Format::Obj => mesh::obj(input)?,
                Format::Off => mesh::off(input)?,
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
    dataset(mesh, generation)
}

pub fn read_frd_frames(path: &Path, generation: u64) -> Result<Vec<FrdFrame>, FormatError> {
    let budgets = crate::admission::ProductBudgets::detect(&std::env::temp_dir())?;
    read_frd_file_admitted(path, generation, &budgets, &Default::default(), &mut |_| {})
        .map(|(frames, _)| frames)
}

pub fn read_frd_bytes(bytes: &[u8], generation: u64) -> Result<Vec<FrdFrame>, FormatError> {
    if bytes.len() > INPUT_LIMIT {
        return Err(FormatError::Limit);
    }
    frd::parse_frames(without_mark(bytes), generation)
}

fn without_mark(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)
}

fn dataset(mesh: Mesh, generation: u64) -> Result<Dataset, FormatError> {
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

pub fn is_extended_vtu(error: &crate::vtk_xml::VtkXmlError) -> bool {
    use crate::vtk_xml::VtkXmlError;
    matches!(
        error,
        VtkXmlError::UnsupportedCompression(_)
            | VtkXmlError::UnsupportedAppendedData
            | VtkXmlError::UnsupportedFormat { .. }
    )
}
