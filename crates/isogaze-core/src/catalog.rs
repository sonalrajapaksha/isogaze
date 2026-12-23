//! Metadata-only catalog discovery for serial ASCII VTK XML UnstructuredGrid (`.vtu`) files.
//!
//! # Purpose and Catalog/Payload Separation
//! This module implements Phase 02 catalog/payload separation: it inspects `<VTKFile>`,
//! `<UnstructuredGrid>`, `<Piece>`, `<Points>`, `<Cells>`, `<PointData>`, and `<CellData>`
//! declarations using `quick-xml` without parsing numeric `<DataArray>` tokens or accumulating
//! array text payloads in memory.
//!
//! Because numeric payloads are skipped rather than decoded:
//! - Malformed numeric tokens or out-of-range numbers inside `<DataArray>` text are **not**
//!   validated by the catalog; full payload validation happens later in
//!   [`crate::vtk_xml::read_vtu_ascii`] / [`crate::vtk_xml::parse_vtu_ascii`].
//! - Structural XML errors, unsupported format variants (`binary`, `appended`, compressed,
//!   non-`UnstructuredGrid`, multiple `<Piece>`, non-empty `<FieldData>`, `<!DOCTYPE>`), and
//!   metadata invariants (missing attributes, unsupported dtypes, invalid component counts,
//!   duplicate field names within an association, mismatched `NumberOfTuples`) are rejected with
//!   typed [`VtkXmlError`] values immediately.
//!
//! # Public API
//! - [`catalog_vtu_ascii`]: opens a `.vtu` file and discovers its [`VtuCatalog`].
//! - [`parse_vtu_catalog_ascii`]: discovers a [`VtuCatalog`] from an in-memory XML string.
//! - [`catalog_vtu_ascii_reader`]: discovers a [`VtuCatalog`] from any [`BufRead`] stream without
//!   buffering `<DataArray>` payloads.
//! - [`VtuCatalog`], [`PointsCatalog`], [`CellsCatalog`], [`FieldCatalogEntry`]: declared mesh
//!   counts and field metadata returned by catalog discovery.

use std::collections::HashSet;
use std::fs::File;
use std::io::{BufRead, BufReader, Cursor};
use std::path::Path;

use quick_xml::Reader;
use quick_xml::encoding::Decoder;
use quick_xml::events::{BytesStart, Event};

use crate::graph::CancellationToken;
use crate::vtk_xml::VtkXmlError;
use crate::{Association, DataError, SCHEMA_VERSION, VtkDtype};

const CATALOG_READER_BUFFER_BYTES: usize = 256 * 1024;

/// Metadata declaration for `<Points>` inside a serial ASCII `.vtu` `<Piece>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PointsCatalog {
    pub name: Option<String>,
    pub dtype: VtkDtype,
    pub components: usize,
    pub declared_tuples: Option<usize>,
}

/// Metadata declarations for the required `<Cells>` arrays (`connectivity`, `offsets`, `types`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellsCatalog {
    pub connectivity_dtype: VtkDtype,
    pub offsets_dtype: VtkDtype,
    pub types_dtype: VtkDtype,
}

/// Metadata declaration for one `<PointData>` or `<CellData>` `<DataArray>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldCatalogEntry {
    pub name: String,
    pub association: Association,
    pub dtype: VtkDtype,
    pub components: usize,
    pub declared_tuples: Option<usize>,
    /// Expected tuple count implied by `<Piece NumberOfPoints>` or `<Piece NumberOfCells>`.
    pub expected_tuples: usize,
}

/// Metadata-only catalog discovered from a serial ASCII `.vtu` UnstructuredGrid document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VtuCatalog {
    pub schema_version: u32,
    pub number_of_points: usize,
    pub number_of_cells: usize,
    pub points: Option<PointsCatalog>,
    pub cells: Option<CellsCatalog>,
    pub fields: Vec<FieldCatalogEntry>,
}

impl VtuCatalog {
    pub fn from_dataset(dataset: &crate::Dataset) -> Self {
        let fields = dataset
            .fields
            .iter()
            .map(|field| FieldCatalogEntry {
                name: field.name.clone(),
                association: field.association,
                dtype: field.values.dtype(),
                components: field.components,
                declared_tuples: Some(field.tuple_count()),
                expected_tuples: match field.association {
                    Association::Point => dataset.points.len(),
                    Association::Cell => dataset.cells.types.len(),
                },
            })
            .collect();
        Self {
            schema_version: dataset.schema_version,
            number_of_points: dataset.points.len(),
            number_of_cells: dataset.cells.types.len(),
            points: None,
            cells: None,
            fields,
        }
    }

    /// Looks up a declared field by association and name.
    pub fn field(&self, association: Association, name: &str) -> Option<&FieldCatalogEntry> {
        self.fields
            .iter()
            .find(|entry| entry.association == association && entry.name == name)
    }

    /// Iterates over all declared `Point` fields in document order.
    pub fn point_fields(&self) -> impl Iterator<Item = &FieldCatalogEntry> {
        self.fields
            .iter()
            .filter(|entry| entry.association == Association::Point)
    }

    /// Iterates over all declared `Cell` fields in document order.
    pub fn cell_fields(&self) -> impl Iterator<Item = &FieldCatalogEntry> {
        self.fields
            .iter()
            .filter(|entry| entry.association == Association::Cell)
    }
}

/// Reads metadata declarations from a serial ASCII `.vtu` file without decoding numeric payloads.
pub fn catalog_vtu_ascii(path: impl AsRef<Path>) -> Result<VtuCatalog, VtkXmlError> {
    let path = path.as_ref();
    let file = File::open(path).map_err(|source| VtkXmlError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    catalog_vtu_ascii_reader(BufReader::with_capacity(CATALOG_READER_BUFFER_BYTES, file))
}

/// Parses metadata declarations from an in-memory serial ASCII `.vtu` XML string without decoding
/// numeric payloads.
pub fn parse_vtu_catalog_ascii(xml: &str) -> Result<VtuCatalog, VtkXmlError> {
    catalog_vtu_ascii_reader(Cursor::new(xml.as_bytes()))
}

/// Streams metadata declarations from a buffered serial ASCII `.vtu` reader without parsing
/// numeric tokens or accumulating `<DataArray>` payload text.
pub fn catalog_vtu_ascii_reader<R: BufRead>(reader: R) -> Result<VtuCatalog, VtkXmlError> {
    catalog_vtu_ascii_reader_with_points(
        reader,
        None,
        || unreachable!("cancellation not enabled"),
        |xml, _points, _dtype, is_empty| skip_data_array_payload(xml, is_empty),
    )
}

pub(crate) fn catalog_vtu_ascii_reader_with_points<R, E, C, F>(
    reader: R,
    cancellation: Option<&CancellationToken>,
    on_cancelled: C,
    mut on_points: F,
) -> Result<VtuCatalog, E>
where
    R: BufRead,
    E: From<VtkXmlError>,
    C: Copy + Fn() -> E,
    F: FnMut(&mut Reader<R>, usize, VtkDtype, bool) -> Result<(), E>,
{
    let mut xml = Reader::from_reader(reader);
    let mut buf = Vec::new();
    let mut catalog: Option<VtuCatalog> = None;

    loop {
        if cancellation.is_some_and(CancellationToken::is_cancelled) {
            return Err(on_cancelled());
        }
        buf.clear();
        match xml.read_event_into(&mut buf).map_err(VtkXmlError::from)? {
            Event::Decl(_) | Event::Comment(_) | Event::PI(_) => {}
            Event::DocType(_) => {
                return Err(VtkXmlError::UnexpectedElement {
                    element: "DOCTYPE".to_string(),
                    context: "document root",
                }
                .into());
            }
            Event::Text(e) => {
                if !xml
                    .decoder()
                    .decode(e.as_ref())
                    .map_err(VtkXmlError::from)?
                    .trim()
                    .is_empty()
                {
                    return Err(VtkXmlError::UnexpectedText {
                        context: "document root",
                    }
                    .into());
                }
            }
            Event::CData(e) => {
                if !xml
                    .decoder()
                    .decode(e.as_ref())
                    .map_err(VtkXmlError::from)?
                    .trim()
                    .is_empty()
                {
                    return Err(VtkXmlError::UnexpectedText {
                        context: "document root",
                    }
                    .into());
                }
            }
            Event::GeneralRef(_) => {
                return Err(VtkXmlError::UnexpectedText {
                    context: "document root",
                }
                .into());
            }
            Event::Start(e) => {
                let name = decode_name(e.name().as_ref(), xml.decoder())?;
                if catalog.is_some() || name != "VTKFile" {
                    return Err(VtkXmlError::UnexpectedElement {
                        element: name,
                        context: "document root",
                    }
                    .into());
                }
                validate_vtk_file_attrs(&e, xml.decoder())?;
                catalog = Some(read_vtk_file(
                    &mut xml,
                    false,
                    cancellation,
                    on_cancelled,
                    &mut on_points,
                )?);
            }
            Event::Empty(e) => {
                let name = decode_name(e.name().as_ref(), xml.decoder())?;
                if catalog.is_some() || name != "VTKFile" {
                    return Err(VtkXmlError::UnexpectedElement {
                        element: name,
                        context: "document root",
                    }
                    .into());
                }
                validate_vtk_file_attrs(&e, xml.decoder())?;
                catalog = Some(read_vtk_file(
                    &mut xml,
                    true,
                    cancellation,
                    on_cancelled,
                    &mut on_points,
                )?);
            }
            Event::End(e) => {
                let name = decode_name(e.name().as_ref(), xml.decoder())?;
                return Err(VtkXmlError::UnexpectedElement {
                    element: name,
                    context: "document root",
                }
                .into());
            }
            Event::Eof => break,
        }
    }

    catalog.ok_or_else(|| VtkXmlError::MissingElement("VTKFile").into())
}

struct DataArrayMeta {
    name: Option<String>,
    dtype: VtkDtype,
    components: usize,
    tuples: Option<usize>,
}

enum ChildEvent {
    Tag {
        name: String,
        tag: BytesStart<'static>,
        is_empty: bool,
    },
    End,
}

fn validate_vtk_file_attrs(tag: &BytesStart<'_>, decoder: Decoder) -> Result<(), VtkXmlError> {
    let mut dataset_type: Option<String> = None;
    let mut compressor: Option<String> = None;

    for attr in tag.attributes() {
        let attr = attr?;
        let key = decode_name(attr.key.as_ref(), decoder)?;
        let value = attr.decode_and_unescape_value(decoder)?.into_owned();
        match key.as_str() {
            "type" => dataset_type = Some(value),
            "compressor" => compressor = Some(value),
            _ => {}
        }
    }

    let dataset_type = dataset_type.ok_or(VtkXmlError::MissingAttribute {
        element: "VTKFile",
        attribute: "type",
    })?;
    if dataset_type != "UnstructuredGrid" {
        return Err(VtkXmlError::UnsupportedDatasetType(dataset_type));
    }
    if let Some(comp) = compressor
        && !comp.trim().is_empty()
    {
        return Err(VtkXmlError::UnsupportedCompression(comp));
    }

    Ok(())
}

fn read_vtk_file<R, E, C, F>(
    xml: &mut Reader<R>,
    is_empty: bool,
    cancellation: Option<&CancellationToken>,
    on_cancelled: C,
    on_points: &mut F,
) -> Result<VtuCatalog, E>
where
    R: BufRead,
    E: From<VtkXmlError>,
    C: Copy + Fn() -> E,
    F: FnMut(&mut Reader<R>, usize, VtkDtype, bool) -> Result<(), E>,
{
    if is_empty {
        return Err(VtkXmlError::MissingElement("UnstructuredGrid").into());
    }

    let mut buf = Vec::new();
    let mut catalog: Option<VtuCatalog> = None;

    while let ChildEvent::Tag { name, is_empty, .. } = next_child_element(xml, &mut buf, "VTKFile")?
    {
        if cancellation.is_some_and(CancellationToken::is_cancelled) {
            return Err(on_cancelled());
        }
        match name.as_str() {
            "UnstructuredGrid" => {
                if catalog.is_some() {
                    return Err(VtkXmlError::DuplicateElement("UnstructuredGrid").into());
                }
                catalog = Some(read_unstructured_grid(
                    xml,
                    is_empty,
                    cancellation,
                    on_cancelled,
                    on_points,
                )?);
            }
            "AppendedData" => return Err(VtkXmlError::UnsupportedAppendedData.into()),
            "PolyData"
            | "ImageData"
            | "RectilinearGrid"
            | "StructuredGrid"
            | "PUnstructuredGrid"
            | "PPolyData"
            | "PImageData"
            | "PRectilinearGrid"
            | "PStructuredGrid"
            | "vtkMultiBlockDataSet"
            | "Collection" => return Err(VtkXmlError::UnsupportedDatasetType(name).into()),
            _ => {
                return Err(VtkXmlError::UnexpectedElement {
                    element: name,
                    context: "VTKFile",
                }
                .into());
            }
        }
    }

    catalog.ok_or_else(|| VtkXmlError::MissingElement("UnstructuredGrid").into())
}

fn read_unstructured_grid<R, E, C, F>(
    xml: &mut Reader<R>,
    is_empty: bool,
    cancellation: Option<&CancellationToken>,
    on_cancelled: C,
    on_points: &mut F,
) -> Result<VtuCatalog, E>
where
    R: BufRead,
    E: From<VtkXmlError>,
    C: Copy + Fn() -> E,
    F: FnMut(&mut Reader<R>, usize, VtkDtype, bool) -> Result<(), E>,
{
    if is_empty {
        return Err(VtkXmlError::MissingElement("Piece").into());
    }

    let mut buf = Vec::new();
    let mut catalog: Option<VtuCatalog> = None;

    while let ChildEvent::Tag {
        name,
        tag,
        is_empty,
    } = next_child_element(xml, &mut buf, "UnstructuredGrid")?
    {
        if cancellation.is_some_and(CancellationToken::is_cancelled) {
            return Err(on_cancelled());
        }
        match name.as_str() {
            "Piece" => {
                if catalog.is_some() {
                    return Err(VtkXmlError::UnsupportedMultiplePieces.into());
                }
                let (num_points, num_cells) = parse_piece_attrs(&tag, xml.decoder())?;
                catalog = Some(read_piece(
                    xml,
                    num_points,
                    num_cells,
                    is_empty,
                    cancellation,
                    on_cancelled,
                    on_points,
                )?);
            }
            "FieldData" => {
                if !is_empty {
                    reject_non_empty_field_data(xml)?;
                }
            }
            _ => {
                return Err(VtkXmlError::UnexpectedElement {
                    element: name,
                    context: "UnstructuredGrid",
                }
                .into());
            }
        }
    }

    catalog.ok_or_else(|| VtkXmlError::MissingElement("Piece").into())
}

fn reject_non_empty_field_data<R: BufRead>(xml: &mut Reader<R>) -> Result<(), VtkXmlError> {
    let mut buf = Vec::new();
    match next_child_element(xml, &mut buf, "FieldData")? {
        ChildEvent::End => Ok(()),
        ChildEvent::Tag { .. } => Err(VtkXmlError::UnsupportedFieldData),
    }
}

fn parse_piece_attrs(
    tag: &BytesStart<'_>,
    decoder: Decoder,
) -> Result<(usize, usize), VtkXmlError> {
    let mut number_of_points: Option<usize> = None;
    let mut number_of_cells: Option<usize> = None;

    for attr in tag.attributes() {
        let attr = attr?;
        let key = decode_name(attr.key.as_ref(), decoder)?;
        let value = attr.decode_and_unescape_value(decoder)?.into_owned();
        match key.as_str() {
            "NumberOfPoints" => {
                number_of_points = Some(value.trim().parse::<usize>().map_err(|_| {
                    VtkXmlError::InvalidAttribute {
                        element: "Piece",
                        attribute: "NumberOfPoints",
                        value,
                    }
                })?);
            }
            "NumberOfCells" => {
                number_of_cells = Some(value.trim().parse::<usize>().map_err(|_| {
                    VtkXmlError::InvalidAttribute {
                        element: "Piece",
                        attribute: "NumberOfCells",
                        value,
                    }
                })?);
            }
            _ => {}
        }
    }

    let number_of_points = number_of_points.ok_or(VtkXmlError::MissingAttribute {
        element: "Piece",
        attribute: "NumberOfPoints",
    })?;
    let number_of_cells = number_of_cells.ok_or(VtkXmlError::MissingAttribute {
        element: "Piece",
        attribute: "NumberOfCells",
    })?;

    Ok((number_of_points, number_of_cells))
}

fn read_piece<R, E, C, F>(
    xml: &mut Reader<R>,
    number_of_points: usize,
    number_of_cells: usize,
    is_empty: bool,
    cancellation: Option<&CancellationToken>,
    on_cancelled: C,
    on_points: &mut F,
) -> Result<VtuCatalog, E>
where
    R: BufRead,
    E: From<VtkXmlError>,
    C: Copy + Fn() -> E,
    F: FnMut(&mut Reader<R>, usize, VtkDtype, bool) -> Result<(), E>,
{
    if is_empty {
        return Err(VtkXmlError::MissingElement("Points").into());
    }

    let mut buf = Vec::new();
    let mut saw_points = false;
    let mut points: Option<PointsCatalog> = None;
    let mut saw_cells = false;
    let mut cells: Option<CellsCatalog> = None;
    let mut saw_point_data = false;
    let mut saw_cell_data = false;
    let mut fields = Vec::new();
    let mut seen_fields: HashSet<(Association, String)> = HashSet::new();

    while let ChildEvent::Tag { name, is_empty, .. } = next_child_element(xml, &mut buf, "Piece")? {
        if cancellation.is_some_and(CancellationToken::is_cancelled) {
            return Err(on_cancelled());
        }
        match name.as_str() {
            "Points" => {
                if saw_points {
                    return Err(VtkXmlError::DuplicateElement("Points").into());
                }
                saw_points = true;
                points = read_points_catalog(xml, number_of_points, is_empty, on_points)?;
            }
            "Cells" => {
                if saw_cells {
                    return Err(VtkXmlError::DuplicateElement("Cells").into());
                }
                saw_cells = true;
                cells =
                    read_cells_catalog(xml, number_of_cells, is_empty, cancellation, on_cancelled)?;
            }
            "PointData" => {
                if saw_point_data {
                    return Err(VtkXmlError::DuplicateElement("PointData").into());
                }
                saw_point_data = true;
                read_field_section_catalog(
                    xml,
                    Association::Point,
                    "PointData",
                    number_of_points,
                    is_empty,
                    &mut seen_fields,
                    &mut fields,
                    cancellation,
                    on_cancelled,
                )?;
            }
            "CellData" => {
                if saw_cell_data {
                    return Err(VtkXmlError::DuplicateElement("CellData").into());
                }
                saw_cell_data = true;
                read_field_section_catalog(
                    xml,
                    Association::Cell,
                    "CellData",
                    number_of_cells,
                    is_empty,
                    &mut seen_fields,
                    &mut fields,
                    cancellation,
                    on_cancelled,
                )?;
            }
            "FieldData" => {
                if !is_empty {
                    reject_non_empty_field_data(xml)?;
                }
            }
            _ => {
                return Err(VtkXmlError::UnexpectedElement {
                    element: name,
                    context: "Piece",
                }
                .into());
            }
        }
    }

    if !saw_points {
        return Err(VtkXmlError::MissingElement("Points").into());
    }
    if !saw_cells {
        return Err(VtkXmlError::MissingElement("Cells").into());
    }

    Ok(VtuCatalog {
        schema_version: SCHEMA_VERSION,
        number_of_points,
        number_of_cells,
        points,
        cells,
        fields,
    })
}

fn read_points_catalog<R, E, F>(
    xml: &mut Reader<R>,
    number_of_points: usize,
    is_empty: bool,
    on_points: &mut F,
) -> Result<Option<PointsCatalog>, E>
where
    R: BufRead,
    E: From<VtkXmlError>,
    F: FnMut(&mut Reader<R>, usize, VtkDtype, bool) -> Result<(), E>,
{
    if is_empty {
        return if number_of_points == 0 {
            Ok(None)
        } else {
            Err(VtkXmlError::MissingElement("DataArray").into())
        };
    }

    let mut buf = Vec::new();
    let mut catalog: Option<PointsCatalog> = None;

    while let ChildEvent::Tag {
        name,
        tag,
        is_empty,
    } = next_child_element(xml, &mut buf, "Points")?
    {
        if name != "DataArray" {
            return Err(VtkXmlError::UnexpectedElement {
                element: name,
                context: "Points",
            }
            .into());
        }
        if catalog.is_some() {
            return Err(VtkXmlError::DuplicateElement("DataArray").into());
        }

        let meta = parse_data_array_meta(&tag, xml.decoder(), false, "Points")?;
        let array_name = meta.name.as_deref().unwrap_or("Points");
        if meta.components != 3 {
            return Err(VtkXmlError::MalformedArray {
                array: array_name.to_string(),
                reason: format!(
                    "Points array must have NumberOfComponents=3, got {}",
                    meta.components
                ),
            }
            .into());
        }
        if !matches!(meta.dtype, VtkDtype::Float32 | VtkDtype::Float64) {
            return Err(VtkXmlError::UnsupportedArrayDtype {
                array: array_name.to_string(),
                dtype: meta.dtype,
            }
            .into());
        }
        if let Some(tuples) = meta.tuples
            && tuples != number_of_points
        {
            return Err(VtkXmlError::MalformedArray {
                array: array_name.to_string(),
                reason: format!(
                    "NumberOfTuples={tuples} does not match Piece NumberOfPoints={number_of_points}"
                ),
            }
            .into());
        }

        on_points(xml, number_of_points, meta.dtype, is_empty)?;
        catalog = Some(PointsCatalog {
            name: meta.name,
            dtype: meta.dtype,
            components: meta.components,
            declared_tuples: meta.tuples,
        });
    }

    if catalog.is_none() && number_of_points > 0 {
        return Err(VtkXmlError::MissingElement("DataArray").into());
    }
    Ok(catalog)
}

fn read_cells_catalog<R, E, C>(
    xml: &mut Reader<R>,
    number_of_cells: usize,
    is_empty: bool,
    cancellation: Option<&CancellationToken>,
    on_cancelled: C,
) -> Result<Option<CellsCatalog>, E>
where
    R: BufRead,
    E: From<VtkXmlError>,
    C: Copy + Fn() -> E,
{
    if is_empty {
        return if number_of_cells == 0 {
            Ok(None)
        } else {
            Err(VtkXmlError::MissingCellsArray("connectivity").into())
        };
    }

    let mut buf = Vec::new();
    let mut connectivity_dtype: Option<VtkDtype> = None;
    let mut offsets_dtype: Option<VtkDtype> = None;
    let mut types_dtype: Option<VtkDtype> = None;
    let mut saw_any = false;

    while let ChildEvent::Tag {
        name,
        tag,
        is_empty,
    } = next_child_element(xml, &mut buf, "Cells")?
    {
        if cancellation.is_some_and(CancellationToken::is_cancelled) {
            return Err(on_cancelled());
        }
        if name != "DataArray" {
            return Err(VtkXmlError::UnexpectedElement {
                element: name,
                context: "Cells",
            }
            .into());
        }
        saw_any = true;
        let meta = parse_data_array_meta(&tag, xml.decoder(), true, "Cells")?;
        let array_name = meta.name.as_deref().unwrap_or("");
        match array_name {
            "connectivity" => {
                if connectivity_dtype.is_some() {
                    return Err(VtkXmlError::DuplicateCellsArray("connectivity".to_string()).into());
                }
                validate_cells_array_meta(&meta, "connectivity", None)?;
                connectivity_dtype = Some(meta.dtype);
            }
            "offsets" => {
                if offsets_dtype.is_some() {
                    return Err(VtkXmlError::DuplicateCellsArray("offsets".to_string()).into());
                }
                validate_cells_array_meta(&meta, "offsets", Some(number_of_cells))?;
                offsets_dtype = Some(meta.dtype);
            }
            "types" => {
                if types_dtype.is_some() {
                    return Err(VtkXmlError::DuplicateCellsArray("types".to_string()).into());
                }
                validate_cells_array_meta(&meta, "types", Some(number_of_cells))?;
                types_dtype = Some(meta.dtype);
            }
            other => return Err(VtkXmlError::UnsupportedCellsArray(other.to_string()).into()),
        }

        skip_data_array_payload_cancellable(xml, is_empty, cancellation, on_cancelled)?;
    }

    if !saw_any && number_of_cells == 0 {
        return Ok(None);
    }

    Ok(Some(CellsCatalog {
        connectivity_dtype: connectivity_dtype
            .ok_or(VtkXmlError::MissingCellsArray("connectivity"))?,
        offsets_dtype: offsets_dtype.ok_or(VtkXmlError::MissingCellsArray("offsets"))?,
        types_dtype: types_dtype.ok_or(VtkXmlError::MissingCellsArray("types"))?,
    }))
}

fn validate_cells_array_meta(
    meta: &DataArrayMeta,
    array_name: &str,
    expected_tuples: Option<usize>,
) -> Result<(), VtkXmlError> {
    if meta.components != 1 {
        return Err(VtkXmlError::MalformedArray {
            array: array_name.to_string(),
            reason: format!(
                "expected NumberOfComponents=1 for {array_name}, got {}",
                meta.components
            ),
        });
    }
    if matches!(meta.dtype, VtkDtype::Float32 | VtkDtype::Float64) {
        return Err(VtkXmlError::UnsupportedArrayDtype {
            array: array_name.to_string(),
            dtype: meta.dtype,
        });
    }
    if let (Some(declared), Some(expected)) = (meta.tuples, expected_tuples)
        && declared != expected
    {
        return Err(VtkXmlError::MalformedArray {
            array: array_name.to_string(),
            reason: format!(
                "NumberOfTuples={declared} does not match Piece NumberOfCells={expected}"
            ),
        });
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn read_field_section_catalog<R, E, C>(
    xml: &mut Reader<R>,
    association: Association,
    section_name: &'static str,
    expected_tuples: usize,
    is_empty: bool,
    seen_fields: &mut HashSet<(Association, String)>,
    fields: &mut Vec<FieldCatalogEntry>,
    cancellation: Option<&CancellationToken>,
    on_cancelled: C,
) -> Result<(), E>
where
    R: BufRead,
    E: From<VtkXmlError>,
    C: Copy + Fn() -> E,
{
    if is_empty {
        return Ok(());
    }

    let mut buf = Vec::new();
    while let ChildEvent::Tag {
        name,
        tag,
        is_empty,
    } = next_child_element(xml, &mut buf, section_name)?
    {
        if cancellation.is_some_and(CancellationToken::is_cancelled) {
            return Err(on_cancelled());
        }
        if name != "DataArray" {
            return Err(VtkXmlError::UnexpectedElement {
                element: name,
                context: section_name,
            }
            .into());
        }
        let meta = parse_data_array_meta(&tag, xml.decoder(), true, section_name)?;
        let field_name = meta.name.unwrap_or_default();
        if field_name.trim().is_empty() {
            return Err(VtkXmlError::Data(DataError::EmptyFieldName).into());
        }
        if meta.components == 0 {
            return Err(VtkXmlError::Data(DataError::ZeroComponents(field_name)).into());
        }
        if let Some(declared) = meta.tuples
            && declared != expected_tuples
        {
            return Err(VtkXmlError::MalformedArray {
                array: field_name,
                reason: format!(
                    "NumberOfTuples={declared} does not match expected {association:?} tuple count {expected_tuples}"
                ),
            }
            .into());
        }
        if !seen_fields.insert((association, field_name.clone())) {
            return Err(VtkXmlError::Data(DataError::DuplicateField(field_name)).into());
        }

        skip_data_array_payload_cancellable(xml, is_empty, cancellation, on_cancelled)?;
        fields.push(FieldCatalogEntry {
            name: field_name,
            association,
            dtype: meta.dtype,
            components: meta.components,
            declared_tuples: meta.tuples,
            expected_tuples,
        });
    }

    Ok(())
}

fn parse_data_array_meta(
    tag: &BytesStart<'_>,
    decoder: Decoder,
    require_name: bool,
    default_label: &str,
) -> Result<DataArrayMeta, VtkXmlError> {
    let mut name: Option<String> = None;
    let mut raw_dtype: Option<String> = None;
    let mut format: Option<String> = None;
    let mut has_offset = false;
    let mut encoding: Option<String> = None;
    let mut compressor: Option<String> = None;
    let mut components: usize = 1;
    let mut tuples: Option<usize> = None;

    for attr in tag.attributes() {
        let attr = attr?;
        let key = decode_name(attr.key.as_ref(), decoder)?;
        let value = attr.decode_and_unescape_value(decoder)?.into_owned();
        match key.as_str() {
            "Name" => name = Some(value),
            "type" => raw_dtype = Some(value),
            "format" => format = Some(value),
            "offset" => has_offset = true,
            "encoding" => encoding = Some(value),
            "compressor" => compressor = Some(value),
            "NumberOfComponents" => {
                components =
                    value
                        .trim()
                        .parse::<usize>()
                        .map_err(|_| VtkXmlError::InvalidAttribute {
                            element: "DataArray",
                            attribute: "NumberOfComponents",
                            value,
                        })?;
            }
            "NumberOfTuples" => {
                tuples = Some(value.trim().parse::<usize>().map_err(|_| {
                    VtkXmlError::InvalidAttribute {
                        element: "DataArray",
                        attribute: "NumberOfTuples",
                        value,
                    }
                })?);
            }
            _ => {}
        }
    }

    let array_label = name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(default_label)
        .to_string();

    if let Some(comp) = compressor
        && !comp.trim().is_empty()
    {
        return Err(VtkXmlError::UnsupportedCompression(comp));
    }

    if let Some(fmt) = format
        && !fmt.eq_ignore_ascii_case("ascii")
    {
        return Err(VtkXmlError::UnsupportedFormat {
            array: array_label,
            format: fmt,
        });
    }

    if has_offset {
        return Err(VtkXmlError::UnsupportedFormat {
            array: array_label,
            format: "appended".to_string(),
        });
    }

    if let Some(enc) = encoding {
        return Err(VtkXmlError::UnsupportedEncoding {
            array: array_label,
            encoding: enc,
        });
    }

    let raw_dtype = raw_dtype.ok_or(VtkXmlError::MissingAttribute {
        element: "DataArray",
        attribute: "type",
    })?;
    let dtype = parse_vtk_dtype(&raw_dtype)?;

    if require_name && name.is_none() {
        return Err(VtkXmlError::MissingAttribute {
            element: "DataArray",
            attribute: "Name",
        });
    }

    Ok(DataArrayMeta {
        name,
        dtype,
        components,
        tuples,
    })
}

/// Advances past the body of `<DataArray>` without decoding numeric tokens or accumulating
/// text/CDATA bytes.
pub(crate) fn skip_data_array_payload<R: BufRead>(
    xml: &mut Reader<R>,
    is_empty: bool,
) -> Result<(), VtkXmlError> {
    skip_data_array_payload_cancellable(xml, is_empty, None, || {
        unreachable!("cancellation not enabled")
    })
}

fn skip_data_array_payload_cancellable<R, E, C>(
    xml: &mut Reader<R>,
    is_empty: bool,
    cancellation: Option<&CancellationToken>,
    on_cancelled: C,
) -> Result<(), E>
where
    R: BufRead,
    E: From<VtkXmlError>,
    C: Copy + Fn() -> E,
{
    if is_empty {
        return Ok(());
    }

    let mut buf = Vec::new();
    let mut info_key_depth: usize = 0;

    loop {
        if cancellation.is_some_and(CancellationToken::is_cancelled) {
            return Err(on_cancelled());
        }
        buf.clear();
        skip_raw_text(xml, cancellation, on_cancelled)?;
        match xml.read_event_into(&mut buf).map_err(VtkXmlError::from)? {
            Event::Text(_) | Event::CData(_) | Event::Comment(_) | Event::PI(_) => {
                // Intentionally ignored: catalog discovery neither buffers nor parses payloads.
            }
            Event::GeneralRef(e) => {
                if info_key_depth == 0 && e.resolve_char_ref().map_err(VtkXmlError::from)?.is_none()
                {
                    return Err(VtkXmlError::UnexpectedText {
                        context: "DataArray",
                    }
                    .into());
                }
            }
            Event::Start(e) => {
                let name = decode_name(e.name().as_ref(), xml.decoder())?;
                if info_key_depth > 0 || name == "InformationKey" {
                    info_key_depth += 1;
                } else {
                    return Err(VtkXmlError::UnexpectedElement {
                        element: name,
                        context: "DataArray",
                    }
                    .into());
                }
            }
            Event::Empty(e) => {
                let name = decode_name(e.name().as_ref(), xml.decoder())?;
                if info_key_depth == 0 && name != "InformationKey" {
                    return Err(VtkXmlError::UnexpectedElement {
                        element: name,
                        context: "DataArray",
                    }
                    .into());
                }
            }
            Event::End(e) => {
                let name = decode_name(e.name().as_ref(), xml.decoder())?;
                if info_key_depth > 0 {
                    info_key_depth -= 1;
                } else if name == "DataArray" {
                    break;
                } else {
                    return Err(VtkXmlError::UnexpectedElement {
                        element: name,
                        context: "DataArray",
                    }
                    .into());
                }
            }
            Event::Eof => {
                return Err(VtkXmlError::UnexpectedEof {
                    context: "DataArray",
                }
                .into());
            }
            Event::Decl(_) | Event::DocType(_) => {
                return Err(VtkXmlError::UnexpectedElement {
                    element: "declaration".to_string(),
                    context: "DataArray",
                }
                .into());
            }
        }
    }

    Ok(())
}

/// Consumes character data straight from the underlying stream up to the next `<` or `&`, so
/// quick-xml never copies a whole payload text node into its event buffer. Markup and entity
/// references are left for `read_event_into`, which keeps validating them.
fn skip_raw_text<R, E, C>(
    xml: &mut Reader<R>,
    cancellation: Option<&CancellationToken>,
    on_cancelled: C,
) -> Result<(), E>
where
    R: BufRead,
    E: From<VtkXmlError>,
    C: Copy + Fn() -> E,
{
    let inner = xml.get_mut();
    loop {
        if cancellation.is_some_and(CancellationToken::is_cancelled) {
            return Err(on_cancelled());
        }
        let available = inner
            .fill_buf()
            .map_err(|e| VtkXmlError::Xml(quick_xml::Error::Io(e.into())))?;
        if available.is_empty() {
            return Ok(());
        }
        match available.iter().position(|b| *b == b'<' || *b == b'&') {
            Some(stop) => {
                inner.consume(stop);
                return Ok(());
            }
            None => {
                let len = available.len();
                inner.consume(len);
            }
        }
    }
}

fn next_child_element<R: BufRead>(
    xml: &mut Reader<R>,
    buf: &mut Vec<u8>,
    parent: &'static str,
) -> Result<ChildEvent, VtkXmlError> {
    loop {
        buf.clear();
        match xml.read_event_into(buf)? {
            Event::Comment(_) | Event::PI(_) => {}
            Event::Text(e) => {
                if !xml.decoder().decode(e.as_ref())?.trim().is_empty() {
                    return Err(VtkXmlError::UnexpectedText { context: parent });
                }
            }
            Event::CData(e) => {
                if !xml.decoder().decode(e.as_ref())?.trim().is_empty() {
                    return Err(VtkXmlError::UnexpectedText { context: parent });
                }
            }
            Event::GeneralRef(_) => {
                return Err(VtkXmlError::UnexpectedText { context: parent });
            }
            Event::Start(e) => {
                let name = decode_name(e.name().as_ref(), xml.decoder())?;
                return Ok(ChildEvent::Tag {
                    name,
                    tag: e.into_owned(),
                    is_empty: false,
                });
            }
            Event::Empty(e) => {
                let name = decode_name(e.name().as_ref(), xml.decoder())?;
                return Ok(ChildEvent::Tag {
                    name,
                    tag: e.into_owned(),
                    is_empty: true,
                });
            }
            Event::End(e) => {
                let name = decode_name(e.name().as_ref(), xml.decoder())?;
                if name == parent {
                    return Ok(ChildEvent::End);
                }
                return Err(VtkXmlError::UnexpectedElement {
                    element: name,
                    context: parent,
                });
            }
            Event::Eof => return Err(VtkXmlError::UnexpectedEof { context: parent }),
            Event::Decl(_) | Event::DocType(_) => {
                return Err(VtkXmlError::UnexpectedElement {
                    element: "declaration".to_string(),
                    context: parent,
                });
            }
        }
    }
}

fn parse_vtk_dtype(raw: &str) -> Result<VtkDtype, VtkXmlError> {
    match raw {
        "Int8" => Ok(VtkDtype::Int8),
        "UInt8" => Ok(VtkDtype::UInt8),
        "Int16" => Ok(VtkDtype::Int16),
        "UInt16" => Ok(VtkDtype::UInt16),
        "Int32" => Ok(VtkDtype::Int32),
        "UInt32" => Ok(VtkDtype::UInt32),
        "Int64" => Ok(VtkDtype::Int64),
        "UInt64" => Ok(VtkDtype::UInt64),
        "Float32" => Ok(VtkDtype::Float32),
        "Float64" => Ok(VtkDtype::Float64),
        other => Err(VtkXmlError::UnsupportedScalarType(other.to_string())),
    }
}

fn decode_name(bytes: &[u8], decoder: Decoder) -> Result<String, VtkXmlError> {
    Ok(decoder.decode(bytes)?.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, Read};

    use crate::vtk_xml::parse_vtu_ascii;

    const F_MESH: &str = include_str!("../../../fixtures/phase-02/f-mesh.vtu");

    #[test]
    fn catalogs_f_mesh_declarations_and_all_field_metadata() {
        let catalog = parse_vtu_catalog_ascii(F_MESH).expect("F-MESH catalog should succeed");
        assert_eq!(catalog.schema_version, SCHEMA_VERSION);
        assert_eq!(catalog.number_of_points, 6);
        assert_eq!(catalog.number_of_cells, 3);
        assert_eq!(
            catalog.points,
            Some(PointsCatalog {
                name: Some("Points".to_string()),
                dtype: VtkDtype::Float64,
                components: 3,
                declared_tuples: None,
            })
        );
        assert_eq!(
            catalog.cells,
            Some(CellsCatalog {
                connectivity_dtype: VtkDtype::Int64,
                offsets_dtype: VtkDtype::Int64,
                types_dtype: VtkDtype::UInt8,
            })
        );

        let expected = [
            (Association::Point, "pressure", VtkDtype::Float64, 1, 6),
            (Association::Point, "velocity", VtkDtype::Float32, 3, 6),
            (Association::Point, "node_id", VtkDtype::UInt64, 1, 6),
            (Association::Point, "boundary_tag", VtkDtype::UInt16, 1, 6),
            (Association::Cell, "material_id", VtkDtype::Int32, 1, 3),
            (Association::Cell, "region_flag", VtkDtype::UInt8, 1, 3),
            (Association::Cell, "heat_flux", VtkDtype::Int16, 2, 3),
            (Association::Cell, "stress_sym", VtkDtype::Float64, 6, 3),
        ];
        assert_eq!(catalog.fields.len(), expected.len());
        assert_eq!(catalog.point_fields().count(), 4);
        assert_eq!(catalog.cell_fields().count(), 4);

        for (association, name, dtype, components, expected_tuples) in expected {
            let entry = catalog
                .field(association, name)
                .unwrap_or_else(|| panic!("missing catalog field {name}"));
            assert_eq!(entry.dtype, dtype, "{name}");
            assert_eq!(entry.components, components, "{name}");
            assert_eq!(entry.expected_tuples, expected_tuples, "{name}");
            assert_eq!(entry.declared_tuples, None, "{name}");
        }

        let disk_path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-mesh.vtu");
        let disk_catalog = catalog_vtu_ascii(disk_path).expect("F-MESH file catalog should match");
        assert_eq!(disk_catalog, catalog);
    }

    #[test]
    fn does_not_decode_malformed_numeric_payloads_rejected_by_full_reader() {
        let malformed_payload_vtu = r#"<?xml version="1.0" encoding="UTF-8"?>
<VTKFile type="UnstructuredGrid" version="0.1" byte_order="LittleEndian">
  <UnstructuredGrid>
    <Piece NumberOfPoints="6" NumberOfCells="3">
      <PointData Scalars="pressure">
        <DataArray type="Float64" Name="pressure" NumberOfComponents="1" format="ascii">
          NOT_A_FLOAT ??? 1e9999999999999999999
        </DataArray>
        <DataArray type="Float32" Name="velocity" NumberOfComponents="3" format="ascii">
          bad vector payload tokens
        </DataArray>
      </PointData>
      <CellData Scalars="material_id">
        <DataArray type="Int32" Name="material_id" NumberOfComponents="1" format="ascii">
          999999999999999999999999999999 invalid_int
        </DataArray>
      </CellData>
      <Points>
        <DataArray type="Float64" Name="Points" NumberOfComponents="3" format="ascii">
          corrupted_x corrupted_y corrupted_z
        </DataArray>
      </Points>
      <Cells>
        <DataArray type="Int64" Name="connectivity" format="ascii">
          not_an_index -42
        </DataArray>
        <DataArray type="Int64" Name="offsets" format="ascii">
          broken_offsets
        </DataArray>
        <DataArray type="UInt8" Name="types" format="ascii">
          not_a_cell_type 999
        </DataArray>
      </Cells>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;

        let catalog = parse_vtu_catalog_ascii(malformed_payload_vtu)
            .expect("metadata-only catalog must not decode numeric payloads");
        assert_eq!(catalog.number_of_points, 6);
        assert_eq!(catalog.number_of_cells, 3);
        assert_eq!(
            catalog.field(Association::Point, "pressure").unwrap().dtype,
            VtkDtype::Float64
        );
        assert_eq!(
            catalog
                .field(Association::Point, "velocity")
                .unwrap()
                .components,
            3
        );
        assert_eq!(
            catalog
                .field(Association::Cell, "material_id")
                .unwrap()
                .dtype,
            VtkDtype::Int32
        );

        assert!(matches!(
            parse_vtu_ascii(malformed_payload_vtu, 1),
            Err(VtkXmlError::MalformedArray { .. })
        ));
    }

    #[test]
    fn rejects_unsupported_variants_and_metadata_invariants() {
        let binary_vtu = r#"<?xml version="1.0" encoding="UTF-8"?>
<VTKFile type="UnstructuredGrid" version="0.1" byte_order="LittleEndian">
  <UnstructuredGrid>
    <Piece NumberOfPoints="1" NumberOfCells="1">
      <Points>
        <DataArray type="Float64" Name="Points" NumberOfComponents="3" format="binary">
          AAAA
        </DataArray>
      </Points>
      <Cells>
        <DataArray type="Int64" Name="connectivity" format="ascii">0</DataArray>
        <DataArray type="Int64" Name="offsets" format="ascii">1</DataArray>
        <DataArray type="UInt8" Name="types" format="ascii">1</DataArray>
      </Cells>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_catalog_ascii(binary_vtu),
            Err(VtkXmlError::UnsupportedFormat { format, .. }) if format == "binary"
        ));

        let compressed_vtu = r#"<?xml version="1.0" encoding="UTF-8"?>
<VTKFile type="UnstructuredGrid" version="0.1" compressor="vtkZLibDataCompressor">
  <UnstructuredGrid/>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_catalog_ascii(compressed_vtu),
            Err(VtkXmlError::UnsupportedCompression(_))
        ));

        let polydata_vtu = r#"<?xml version="1.0" encoding="UTF-8"?>
<VTKFile type="PolyData" version="0.1">
  <PolyData/>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_catalog_ascii(polydata_vtu),
            Err(VtkXmlError::UnsupportedDatasetType(t)) if t == "PolyData"
        ));

        let duplicate_field_vtu = r#"<?xml version="1.0" encoding="UTF-8"?>
<VTKFile type="UnstructuredGrid" version="0.1" byte_order="LittleEndian">
  <UnstructuredGrid>
    <Piece NumberOfPoints="1" NumberOfCells="1">
      <PointData>
        <DataArray type="Float64" Name="pressure" format="ascii">1.0</DataArray>
        <DataArray type="Float32" Name="pressure" format="ascii">1.0</DataArray>
      </PointData>
      <Points>
        <DataArray type="Float64" Name="Points" NumberOfComponents="3" format="ascii">0 0 0</DataArray>
      </Points>
      <Cells>
        <DataArray type="Int64" Name="connectivity" format="ascii">0</DataArray>
        <DataArray type="Int64" Name="offsets" format="ascii">1</DataArray>
        <DataArray type="UInt8" Name="types" format="ascii">1</DataArray>
      </Cells>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_catalog_ascii(duplicate_field_vtu),
            Err(VtkXmlError::Data(DataError::DuplicateField(name))) if name == "pressure"
        ));

        let bad_tuples_vtu = r#"<?xml version="1.0" encoding="UTF-8"?>
<VTKFile type="UnstructuredGrid" version="0.1" byte_order="LittleEndian">
  <UnstructuredGrid>
    <Piece NumberOfPoints="2" NumberOfCells="1">
      <PointData>
        <DataArray type="Float64" Name="pressure" NumberOfTuples="5" format="ascii">ignored</DataArray>
      </PointData>
      <Points>
        <DataArray type="Float64" Name="Points" NumberOfComponents="3" format="ascii">ignored</DataArray>
      </Points>
      <Cells>
        <DataArray type="Int64" Name="connectivity" format="ascii">ignored</DataArray>
        <DataArray type="Int64" Name="offsets" format="ascii">ignored</DataArray>
        <DataArray type="UInt8" Name="types" format="ascii">ignored</DataArray>
      </Cells>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_catalog_ascii(bad_tuples_vtu),
            Err(VtkXmlError::MalformedArray { array, .. }) if array == "pressure"
        ));

        let doctype_vtu = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE VTKFile>
<VTKFile type="UnstructuredGrid" version="0.1"/>"#;
        assert!(matches!(
            parse_vtu_catalog_ascii(doctype_vtu),
            Err(VtkXmlError::UnexpectedElement { element, .. }) if element == "DOCTYPE"
        ));
    }

    #[test]
    fn streams_large_payload_without_accumulating_or_parsing_tokens() {
        struct StreamingMalformedVtu {
            stage: u8,
            offset: usize,
            repeat_remaining: usize,
        }

        const PREFIX: &[u8] = br#"<?xml version="1.0" encoding="UTF-8"?>
<VTKFile type="UnstructuredGrid" version="0.1" byte_order="LittleEndian">
  <UnstructuredGrid>
    <Piece NumberOfPoints="100000" NumberOfCells="1">
      <PointData>
        <DataArray type="Float64" Name="huge_pressure" NumberOfComponents="1" format="ascii">
"#;
        const CHUNK: &[u8] = b"BAD_TOKEN_NOT_PARSED ";
        const SUFFIX: &[u8] = br#"
        </DataArray>
      </PointData>
      <Points>
        <DataArray type="Float64" Name="Points" NumberOfComponents="3" format="ascii">x y z</DataArray>
      </Points>
      <Cells>
        <DataArray type="Int64" Name="connectivity" format="ascii">bad</DataArray>
        <DataArray type="Int64" Name="offsets" format="ascii">bad</DataArray>
        <DataArray type="UInt8" Name="types" format="ascii">bad</DataArray>
      </Cells>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;

        impl Read for StreamingMalformedVtu {
            fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
                match self.stage {
                    0 => {
                        let rem = &PREFIX[self.offset..];
                        let n = rem.len().min(out.len());
                        out[..n].copy_from_slice(&rem[..n]);
                        self.offset += n;
                        if self.offset == PREFIX.len() {
                            self.stage = 1;
                            self.offset = 0;
                        }
                        Ok(n)
                    }
                    1 => {
                        if self.repeat_remaining == 0 {
                            self.stage = 2;
                            self.offset = 0;
                            return self.read(out);
                        }
                        let rem = &CHUNK[self.offset..];
                        let n = rem.len().min(out.len());
                        out[..n].copy_from_slice(&rem[..n]);
                        self.offset += n;
                        if self.offset == CHUNK.len() {
                            self.offset = 0;
                            self.repeat_remaining -= 1;
                        }
                        Ok(n)
                    }
                    2 => {
                        let rem = &SUFFIX[self.offset..];
                        let n = rem.len().min(out.len());
                        out[..n].copy_from_slice(&rem[..n]);
                        self.offset += n;
                        if self.offset == SUFFIX.len() {
                            self.stage = 3;
                        }
                        Ok(n)
                    }
                    _ => Ok(0),
                }
            }
        }

        let stream = StreamingMalformedVtu {
            stage: 0,
            offset: 0,
            repeat_remaining: 100_000, // ~2.1 MiB of malformed tokens streamed on the fly
        };
        let catalog = catalog_vtu_ascii_reader(BufReader::new(stream))
            .expect("streaming catalog should skip large malformed payload");
        assert_eq!(catalog.number_of_points, 100_000);
        assert_eq!(catalog.number_of_cells, 1);
        let field = catalog.field(Association::Point, "huge_pressure").unwrap();
        assert_eq!(field.dtype, VtkDtype::Float64);
        assert_eq!(field.expected_tuples, 100_000);
    }
}
