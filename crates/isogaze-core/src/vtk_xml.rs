//! Serial ASCII VTK XML UnstructuredGrid (`.vtu`) reader.
//!
//! # Supported subset
//! - Single-`<Piece>` serial `<VTKFile type="UnstructuredGrid">` documents with uncompressed
//!   inline ASCII `<DataArray>` payloads (`format="ascii"` or omitted).
//! - `<Points>` (`Float32` or `Float64`, `NumberOfComponents="3"`), `<Cells>` (`connectivity`,
//!   `offsets`, `types`), `<PointData>`, and `<CellData>`.
//! - All 10 [`VtkDtype`] scalar types preserved verbatim in [`NumericBuffer`] for point and cell
//!   fields, along with declared component counts.
//! - Core linear VTK cell types validated by [`Dataset::new`]: vertex (`1`), line (`3`),
//!   polyline (`4`, at least 2 points), triangle (`5`), quad (`9`), tetrahedron (`10`),
//!   hexahedron (`12`), wedge (`13`), and pyramid (`14`), with exact per-cell arity validation.
//!
//! # Explicit rejections
//! Non-`UnstructuredGrid` datasets, multiple `<Piece>` elements, binary/appended/compressed
//! payloads, `<AppendedData>`, non-empty `<FieldData>`, unsupported VTK scalar types, unsupported
//! cell types, mismatched cell arities, malformed arrays/XML, and any invariant violated by
//! [`Dataset::new`] are rejected with typed [`VtkXmlError`] values rather than coerced or skipped.

use std::fs::File;
use std::io::{BufRead, BufReader, Cursor};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;

use quick_xml::Reader;
use quick_xml::encoding::Decoder;
use quick_xml::events::{BytesStart, Event};
use thiserror::Error;

use crate::{
    Association, CellBlock, DataError, Dataset, Field, NumericBuffer, VtkDtype,
    graph::CancellationToken,
};

/// Errors returned while reading or validating an ASCII serial `.vtu` dataset.
#[derive(Debug, Error)]
pub enum VtkXmlError {
    #[error("failed to read VTU file {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("XML syntax error: {0}")]
    Xml(#[from] quick_xml::Error),
    #[error("XML attribute error: {0}")]
    XmlAttribute(#[from] quick_xml::events::attributes::AttrError),
    #[error("UTF-8 decoding error: {0}")]
    Encoding(#[from] quick_xml::encoding::EncodingError),
    #[error("unexpected end of XML document while reading {context}")]
    UnexpectedEof { context: &'static str },
    #[error("missing required XML element <{0}>")]
    MissingElement(&'static str),
    #[error("duplicate XML element <{0}>")]
    DuplicateElement(&'static str),
    #[error("unexpected XML element <{element}> inside {context}")]
    UnexpectedElement {
        element: String,
        context: &'static str,
    },
    #[error("unexpected text content inside {context}")]
    UnexpectedText { context: &'static str },
    #[error("missing required attribute '{attribute}' on <{element}>")]
    MissingAttribute {
        element: &'static str,
        attribute: &'static str,
    },
    #[error("invalid attribute '{attribute}' on <{element}>: {value}")]
    InvalidAttribute {
        element: &'static str,
        attribute: &'static str,
        value: String,
    },
    #[error("unsupported VTK dataset type '{0}'; only UnstructuredGrid is supported")]
    UnsupportedDatasetType(String),
    #[error("unsupported multiple <Piece> elements in UnstructuredGrid")]
    UnsupportedMultiplePieces,
    #[error("unsupported VTK compression '{0}'; only uncompressed ASCII is supported")]
    UnsupportedCompression(String),
    #[error("unsupported DataArray format '{format}' for array '{array}'; only ASCII is supported")]
    UnsupportedFormat { array: String, format: String },
    #[error("unsupported AppendedData payload; only inline ASCII DataArrays are supported")]
    UnsupportedAppendedData,
    #[error(
        "unsupported DataArray encoding '{encoding}' for array '{array}'; only plain ASCII is supported"
    )]
    UnsupportedEncoding { array: String, encoding: String },
    #[error("unsupported VTK scalar type '{0}'")]
    UnsupportedScalarType(String),
    #[error("unsupported scalar type {dtype:?} for '{array}' array")]
    UnsupportedArrayDtype { array: String, dtype: VtkDtype },
    #[error("unsupported <Cells> array '{0}'")]
    UnsupportedCellsArray(String),
    #[error("missing required <Cells> array '{0}'")]
    MissingCellsArray(&'static str),
    #[error("duplicate <Cells> array '{0}'")]
    DuplicateCellsArray(String),
    #[error("unsupported non-empty <FieldData>; only PointData and CellData are supported")]
    UnsupportedFieldData,
    #[error("malformed array '{array}': {reason}")]
    MalformedArray { array: String, reason: String },
    #[error("requested field {name:?} with association {association:?} is absent")]
    MissingProjectedField {
        association: Association,
        name: String,
    },
    #[error(transparent)]
    Data(#[from] DataError),
    #[error("request cancelled")]
    Cancelled,
}

thread_local! {
    static PARSE_CANCELLATION: std::cell::RefCell<Option<CancellationToken>> =
        const { std::cell::RefCell::new(None) };
}

/// Numeric ASCII parsing of one array can run for seconds after its text is buffered, outside any
/// cancellable I/O. While `body` runs on this thread, token parsing polls `token` and fails with
/// [`VtkXmlError::Cancelled`]. The previous token is restored on return.
pub fn with_parse_cancellation<T>(token: &CancellationToken, body: impl FnOnce() -> T) -> T {
    struct Restore(Option<CancellationToken>);
    impl Drop for Restore {
        fn drop(&mut self) {
            PARSE_CANCELLATION.with(|slot| *slot.borrow_mut() = self.0.take());
        }
    }
    let _restore =
        Restore(PARSE_CANCELLATION.with(|slot| slot.borrow_mut().replace(token.clone())));
    body()
}

fn parse_cancelled() -> bool {
    PARSE_CANCELLATION.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
    })
}

/// Reads and validates an ASCII serial VTK XML UnstructuredGrid (`.vtu`) file.
pub fn read_vtu_ascii(
    path: impl AsRef<Path>,
    source_generation: u64,
) -> Result<Dataset, VtkXmlError> {
    let path = path.as_ref();
    let file = File::open(path).map_err(|source| VtkXmlError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    read_vtu_ascii_reader(BufReader::new(file), source_generation)
}

/// Parses and validates an ASCII serial VTK XML UnstructuredGrid (`.vtu`) from an in-memory string.
pub fn parse_vtu_ascii(xml: &str, source_generation: u64) -> Result<Dataset, VtkXmlError> {
    read_vtu_ascii_reader(Cursor::new(xml.as_bytes()), source_generation)
}

/// Reads and validates an ASCII serial VTK XML UnstructuredGrid (`.vtu`) from a buffered byte stream.
pub fn read_vtu_ascii_reader<R: BufRead>(
    reader: R,
    source_generation: u64,
) -> Result<Dataset, VtkXmlError> {
    read_vtu_ascii_projected_reader(reader, source_generation, None)
}

/// Reads only the requested field arrays, while reading geometry and scanning all XML.
/// `None` selects all fields; an empty slice selects geometry only.
pub fn read_vtu_ascii_projected_reader<R: BufRead>(
    reader: R,
    source_generation: u64,
    projection: Option<&[(Association, String)]>,
) -> Result<Dataset, VtkXmlError> {
    let mut xml = Reader::from_reader(reader);
    let mut buf = Vec::new();
    let mut parsed_piece: Option<ParsedPiece> = None;

    loop {
        buf.clear();
        match xml.read_event_into(&mut buf)? {
            Event::Decl(_) | Event::Comment(_) | Event::PI(_) => {}
            Event::DocType(_) => {
                return Err(VtkXmlError::UnexpectedElement {
                    element: "DOCTYPE".to_string(),
                    context: "document root",
                });
            }
            Event::Text(e) => {
                let text = xml.decoder().decode(e.as_ref())?;
                if !text.trim().is_empty() {
                    return Err(VtkXmlError::UnexpectedText {
                        context: "document root",
                    });
                }
            }
            Event::CData(e) => {
                let text = xml.decoder().decode(e.as_ref())?;
                if !text.trim().is_empty() {
                    return Err(VtkXmlError::UnexpectedText {
                        context: "document root",
                    });
                }
            }
            Event::GeneralRef(_) => {
                return Err(VtkXmlError::UnexpectedText {
                    context: "document root",
                });
            }
            Event::Start(e) => {
                let name = decode_name(e.name().as_ref(), xml.decoder())?;
                if parsed_piece.is_some() {
                    return Err(VtkXmlError::UnexpectedElement {
                        element: name,
                        context: "document root",
                    });
                }
                if name != "VTKFile" {
                    return Err(VtkXmlError::UnexpectedElement {
                        element: name,
                        context: "document root",
                    });
                }
                validate_vtk_file_attrs(&e, xml.decoder())?;
                parsed_piece = Some(read_vtk_file(&mut xml, false, projection)?);
            }
            Event::Empty(e) => {
                let name = decode_name(e.name().as_ref(), xml.decoder())?;
                if parsed_piece.is_some() || name != "VTKFile" {
                    return Err(VtkXmlError::UnexpectedElement {
                        element: name,
                        context: "document root",
                    });
                }
                validate_vtk_file_attrs(&e, xml.decoder())?;
                parsed_piece = Some(read_vtk_file(&mut xml, true, projection)?);
            }
            Event::End(e) => {
                let name = decode_name(e.name().as_ref(), xml.decoder())?;
                return Err(VtkXmlError::UnexpectedElement {
                    element: name,
                    context: "document root",
                });
            }
            Event::Eof => break,
        }
    }

    let piece = parsed_piece.ok_or(VtkXmlError::MissingElement("VTKFile"))?;
    let dataset = build_and_validate_dataset(piece, source_generation)?;
    if let Some(projection) = projection {
        for (association, name) in projection {
            if dataset.field(*association, name).is_none() {
                return Err(VtkXmlError::MissingProjectedField {
                    association: *association,
                    name: name.clone(),
                });
            }
        }
    }
    Ok(dataset)
}

struct ParsedPiece {
    number_of_points: usize,
    number_of_cells: usize,
    points: Vec<[f64; 3]>,
    cells: CellBlock,
    fields: Vec<Field>,
}

struct DataArrayMeta {
    name: Option<String>,
    dtype: VtkDtype,
    components: usize,
    tuples: Option<usize>,
}

fn build_and_validate_dataset(
    piece: ParsedPiece,
    source_generation: u64,
) -> Result<Dataset, VtkXmlError> {
    let dataset = Dataset::new(source_generation, piece.points, piece.cells, piece.fields)?;

    if dataset.points.len() != piece.number_of_points {
        return Err(VtkXmlError::MalformedArray {
            array: "Points".to_string(),
            reason: format!(
                "point count {} does not match Piece NumberOfPoints={}",
                dataset.points.len(),
                piece.number_of_points
            ),
        });
    }

    if dataset.cells.types.len() != piece.number_of_cells {
        return Err(VtkXmlError::MalformedArray {
            array: "Cells".to_string(),
            reason: format!(
                "cell count {} does not match Piece NumberOfCells={}",
                dataset.cells.types.len(),
                piece.number_of_cells
            ),
        });
    }

    Ok(dataset)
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

enum ChildEvent {
    Tag {
        name: String,
        tag: BytesStart<'static>,
        is_empty: bool,
    },
    End,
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

fn read_vtk_file<R: BufRead>(
    xml: &mut Reader<R>,
    is_empty: bool,
    projection: Option<&[(Association, String)]>,
) -> Result<ParsedPiece, VtkXmlError> {
    if is_empty {
        return Err(VtkXmlError::MissingElement("UnstructuredGrid"));
    }

    let mut buf = Vec::new();
    let mut piece: Option<ParsedPiece> = None;

    while let ChildEvent::Tag { name, is_empty, .. } = next_child_element(xml, &mut buf, "VTKFile")?
    {
        match name.as_str() {
            "UnstructuredGrid" => {
                if piece.is_some() {
                    return Err(VtkXmlError::DuplicateElement("UnstructuredGrid"));
                }
                piece = Some(read_unstructured_grid(xml, is_empty, projection)?);
            }
            "AppendedData" => return Err(VtkXmlError::UnsupportedAppendedData),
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
            | "Collection" => return Err(VtkXmlError::UnsupportedDatasetType(name)),
            _ => {
                return Err(VtkXmlError::UnexpectedElement {
                    element: name,
                    context: "VTKFile",
                });
            }
        }
    }

    piece.ok_or(VtkXmlError::MissingElement("UnstructuredGrid"))
}

fn read_unstructured_grid<R: BufRead>(
    xml: &mut Reader<R>,
    is_empty: bool,
    projection: Option<&[(Association, String)]>,
) -> Result<ParsedPiece, VtkXmlError> {
    if is_empty {
        return Err(VtkXmlError::MissingElement("Piece"));
    }

    let mut buf = Vec::new();
    let mut piece: Option<ParsedPiece> = None;

    while let ChildEvent::Tag {
        name,
        tag,
        is_empty,
    } = next_child_element(xml, &mut buf, "UnstructuredGrid")?
    {
        match name.as_str() {
            "Piece" => {
                if piece.is_some() {
                    return Err(VtkXmlError::UnsupportedMultiplePieces);
                }
                let (num_points, num_cells) = parse_piece_attrs(&tag, xml.decoder())?;
                piece = Some(read_piece(
                    xml, num_points, num_cells, is_empty, projection,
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
                });
            }
        }
    }

    piece.ok_or(VtkXmlError::MissingElement("Piece"))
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

fn read_piece<R: BufRead>(
    xml: &mut Reader<R>,
    number_of_points: usize,
    number_of_cells: usize,
    is_empty: bool,
    projection: Option<&[(Association, String)]>,
) -> Result<ParsedPiece, VtkXmlError> {
    if is_empty {
        return Err(VtkXmlError::MissingElement("Points"));
    }

    let mut buf = Vec::new();
    let mut points: Option<Vec<[f64; 3]>> = None;
    let mut cells: Option<CellBlock> = None;
    let mut saw_point_data = false;
    let mut saw_cell_data = false;
    let mut fields = Vec::new();

    while let ChildEvent::Tag { name, is_empty, .. } = next_child_element(xml, &mut buf, "Piece")? {
        match name.as_str() {
            "Points" => {
                if points.is_some() {
                    return Err(VtkXmlError::DuplicateElement("Points"));
                }
                points = Some(read_points(xml, number_of_points, is_empty)?);
            }
            "Cells" => {
                if cells.is_some() {
                    return Err(VtkXmlError::DuplicateElement("Cells"));
                }
                cells = Some(read_cells(xml, number_of_cells, is_empty)?);
            }
            "PointData" => {
                if saw_point_data {
                    return Err(VtkXmlError::DuplicateElement("PointData"));
                }
                saw_point_data = true;
                read_field_section(
                    xml,
                    Association::Point,
                    "PointData",
                    is_empty,
                    &mut fields,
                    projection,
                )?;
            }
            "CellData" => {
                if saw_cell_data {
                    return Err(VtkXmlError::DuplicateElement("CellData"));
                }
                saw_cell_data = true;
                read_field_section(
                    xml,
                    Association::Cell,
                    "CellData",
                    is_empty,
                    &mut fields,
                    projection,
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
                });
            }
        }
    }

    let points = points.ok_or(VtkXmlError::MissingElement("Points"))?;
    let cells = cells.ok_or(VtkXmlError::MissingElement("Cells"))?;

    Ok(ParsedPiece {
        number_of_points,
        number_of_cells,
        points,
        cells,
        fields,
    })
}

fn read_points<R: BufRead>(
    xml: &mut Reader<R>,
    number_of_points: usize,
    is_empty: bool,
) -> Result<Vec<[f64; 3]>, VtkXmlError> {
    if is_empty {
        return if number_of_points == 0 {
            Ok(Vec::new())
        } else {
            Err(VtkXmlError::MissingElement("DataArray"))
        };
    }

    let mut buf = Vec::new();
    let mut parsed_points: Option<Vec<[f64; 3]>> = None;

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
            });
        }
        if parsed_points.is_some() {
            return Err(VtkXmlError::DuplicateElement("DataArray"));
        }
        let meta = parse_data_array_meta(&tag, xml.decoder(), false, "Points")?;
        let text = read_data_array_text(xml, is_empty)?;
        parsed_points = Some(parse_points_array(&meta, &text, number_of_points)?);
    }

    match parsed_points {
        Some(pts) => Ok(pts),
        None if number_of_points == 0 => Ok(Vec::new()),
        None => Err(VtkXmlError::MissingElement("DataArray")),
    }
}

fn read_cells<R: BufRead>(
    xml: &mut Reader<R>,
    number_of_cells: usize,
    is_empty: bool,
) -> Result<CellBlock, VtkXmlError> {
    if is_empty {
        return if number_of_cells == 0 {
            Ok(CellBlock {
                types: Arc::from([]),
                offsets: Arc::from([]),
                connectivity: Arc::from([]),
            })
        } else {
            Err(VtkXmlError::MissingCellsArray("connectivity"))
        };
    }

    let mut buf = Vec::new();
    let mut connectivity: Option<Arc<[u64]>> = None;
    let mut offsets: Option<Arc<[u64]>> = None;
    let mut types: Option<Arc<[u8]>> = None;
    let mut saw_any = false;

    while let ChildEvent::Tag {
        name,
        tag,
        is_empty,
    } = next_child_element(xml, &mut buf, "Cells")?
    {
        if name != "DataArray" {
            return Err(VtkXmlError::UnexpectedElement {
                element: name,
                context: "Cells",
            });
        }
        saw_any = true;
        let meta = parse_data_array_meta(&tag, xml.decoder(), true, "Cells")?;
        let text = read_data_array_text(xml, is_empty)?;
        assign_cells_array(meta, &text, &mut connectivity, &mut offsets, &mut types)?;
    }

    if !saw_any && number_of_cells == 0 {
        return Ok(CellBlock {
            types: Arc::from([]),
            offsets: Arc::from([]),
            connectivity: Arc::from([]),
        });
    }

    let connectivity = connectivity.ok_or(VtkXmlError::MissingCellsArray("connectivity"))?;
    let offsets = offsets.ok_or(VtkXmlError::MissingCellsArray("offsets"))?;
    let types = types.ok_or(VtkXmlError::MissingCellsArray("types"))?;

    Ok(CellBlock {
        types,
        offsets,
        connectivity,
    })
}

fn assign_cells_array(
    meta: DataArrayMeta,
    text: &str,
    connectivity: &mut Option<Arc<[u64]>>,
    offsets: &mut Option<Arc<[u64]>>,
    types: &mut Option<Arc<[u8]>>,
) -> Result<(), VtkXmlError> {
    let array_name = meta.name.as_deref().unwrap_or("");
    match array_name {
        "connectivity" => {
            if connectivity.is_some() {
                return Err(VtkXmlError::DuplicateCellsArray("connectivity".to_string()));
            }
            *connectivity = Some(parse_u64_index_array(&meta, text, "connectivity")?);
        }
        "offsets" => {
            if offsets.is_some() {
                return Err(VtkXmlError::DuplicateCellsArray("offsets".to_string()));
            }
            *offsets = Some(parse_u64_index_array(&meta, text, "offsets")?);
        }
        "types" => {
            if types.is_some() {
                return Err(VtkXmlError::DuplicateCellsArray("types".to_string()));
            }
            *types = Some(parse_cell_types_array(&meta, text)?);
        }
        other => return Err(VtkXmlError::UnsupportedCellsArray(other.to_string())),
    }
    Ok(())
}

fn read_field_section<R: BufRead>(
    xml: &mut Reader<R>,
    association: Association,
    section_name: &'static str,
    is_empty: bool,
    fields: &mut Vec<Field>,
    projection: Option<&[(Association, String)]>,
) -> Result<(), VtkXmlError> {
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
        if name != "DataArray" {
            return Err(VtkXmlError::UnexpectedElement {
                element: name,
                context: section_name,
            });
        }
        let meta = parse_data_array_meta(&tag, xml.decoder(), true, section_name)?;
        if projection.is_none_or(|requested| {
            requested
                .iter()
                .any(|(a, n)| *a == association && Some(n.as_str()) == meta.name.as_deref())
        }) {
            let text = read_data_array_text(xml, is_empty)?;
            fields.push(parse_field_array(meta, &text, association)?);
        } else {
            crate::catalog::skip_data_array_payload(xml, is_empty)?;
        }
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

fn read_data_array_text<R: BufRead>(
    xml: &mut Reader<R>,
    is_empty: bool,
) -> Result<String, VtkXmlError> {
    if is_empty {
        return Ok(String::new());
    }

    let mut buf = Vec::new();
    let mut text = String::new();
    let mut info_key_depth: usize = 0;

    loop {
        buf.clear();
        match xml.read_event_into(&mut buf)? {
            Event::Comment(_) | Event::PI(_) => {}
            Event::Text(e) => {
                if info_key_depth == 0 {
                    text.push_str(&xml.decoder().decode(e.as_ref())?);
                }
            }
            Event::CData(e) => {
                if info_key_depth == 0 {
                    text.push_str(&xml.decoder().decode(e.as_ref())?);
                }
            }
            Event::GeneralRef(e) => {
                if info_key_depth == 0 {
                    match e.resolve_char_ref()? {
                        Some(ch) => text.push(ch),
                        None => {
                            return Err(VtkXmlError::UnexpectedText {
                                context: "DataArray",
                            });
                        }
                    }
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
                    });
                }
            }
            Event::Empty(e) => {
                let name = decode_name(e.name().as_ref(), xml.decoder())?;
                if info_key_depth == 0 && name != "InformationKey" {
                    return Err(VtkXmlError::UnexpectedElement {
                        element: name,
                        context: "DataArray",
                    });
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
                    });
                }
            }
            Event::Eof => {
                return Err(VtkXmlError::UnexpectedEof {
                    context: "DataArray",
                });
            }
            Event::Decl(_) | Event::DocType(_) => {
                return Err(VtkXmlError::UnexpectedElement {
                    element: "declaration".to_string(),
                    context: "DataArray",
                });
            }
        }
    }

    Ok(text)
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

fn parse_points_array(
    meta: &DataArrayMeta,
    text: &str,
    number_of_points: usize,
) -> Result<Vec<[f64; 3]>, VtkXmlError> {
    let array_name = meta.name.as_deref().unwrap_or("Points");
    if meta.components != 3 {
        return Err(VtkXmlError::MalformedArray {
            array: array_name.to_string(),
            reason: format!(
                "Points array must have NumberOfComponents=3, got {}",
                meta.components
            ),
        });
    }
    if let Some(tuples) = meta.tuples
        && tuples != number_of_points
    {
        return Err(VtkXmlError::MalformedArray {
            array: array_name.to_string(),
            reason: format!(
                "NumberOfTuples={tuples} does not match Piece NumberOfPoints={number_of_points}"
            ),
        });
    }

    let expected_values =
        number_of_points
            .checked_mul(3)
            .ok_or_else(|| VtkXmlError::MalformedArray {
                array: array_name.to_string(),
                reason: "point coordinate count overflow".to_string(),
            })?;

    let flat: Vec<f64> = match meta.dtype {
        VtkDtype::Float32 => parse_typed_vec::<f32>(text, array_name, "Float32")?
            .into_iter()
            .map(f64::from)
            .collect(),
        VtkDtype::Float64 => parse_typed_vec::<f64>(text, array_name, "Float64")?,
        other => {
            return Err(VtkXmlError::UnsupportedArrayDtype {
                array: array_name.to_string(),
                dtype: other,
            });
        }
    };

    if flat.len() != expected_values {
        return Err(VtkXmlError::MalformedArray {
            array: array_name.to_string(),
            reason: format!(
                "expected {expected_values} values for {number_of_points} 3D points, got {}",
                flat.len()
            ),
        });
    }

    let mut points = Vec::with_capacity(number_of_points);
    for chunk in flat.chunks_exact(3) {
        points.push([chunk[0], chunk[1], chunk[2]]);
    }
    Ok(points)
}

fn parse_u64_index_array(
    meta: &DataArrayMeta,
    text: &str,
    array_name: &str,
) -> Result<Arc<[u64]>, VtkXmlError> {
    if meta.components != 1 {
        return Err(VtkXmlError::MalformedArray {
            array: array_name.to_string(),
            reason: format!(
                "expected NumberOfComponents=1 for {array_name}, got {}",
                meta.components
            ),
        });
    }

    let values: Vec<u64> = match meta.dtype {
        VtkDtype::Int8 => convert_ints::<i8, u64>(text, array_name, "Int8")?,
        VtkDtype::UInt8 => convert_ints::<u8, u64>(text, array_name, "UInt8")?,
        VtkDtype::Int16 => convert_ints::<i16, u64>(text, array_name, "Int16")?,
        VtkDtype::UInt16 => convert_ints::<u16, u64>(text, array_name, "UInt16")?,
        VtkDtype::Int32 => convert_ints::<i32, u64>(text, array_name, "Int32")?,
        VtkDtype::UInt32 => convert_ints::<u32, u64>(text, array_name, "UInt32")?,
        VtkDtype::Int64 => convert_ints::<i64, u64>(text, array_name, "Int64")?,
        VtkDtype::UInt64 => parse_typed_vec::<u64>(text, array_name, "UInt64")?,
        other @ (VtkDtype::Float32 | VtkDtype::Float64) => {
            return Err(VtkXmlError::UnsupportedArrayDtype {
                array: array_name.to_string(),
                dtype: other,
            });
        }
    };

    if let Some(tuples) = meta.tuples
        && tuples != values.len()
    {
        return Err(VtkXmlError::MalformedArray {
            array: array_name.to_string(),
            reason: format!(
                "expected {tuples} values from NumberOfTuples, got {}",
                values.len()
            ),
        });
    }

    Ok(values.into())
}

fn parse_cell_types_array(meta: &DataArrayMeta, text: &str) -> Result<Arc<[u8]>, VtkXmlError> {
    let array_name = "types";
    if meta.components != 1 {
        return Err(VtkXmlError::MalformedArray {
            array: array_name.to_string(),
            reason: format!(
                "expected NumberOfComponents=1 for types, got {}",
                meta.components
            ),
        });
    }

    let values: Vec<u8> = match meta.dtype {
        VtkDtype::UInt8 => parse_typed_vec::<u8>(text, array_name, "UInt8")?,
        VtkDtype::Int8 => convert_ints::<i8, u8>(text, array_name, "Int8")?,
        VtkDtype::Int16 => convert_ints::<i16, u8>(text, array_name, "Int16")?,
        VtkDtype::UInt16 => convert_ints::<u16, u8>(text, array_name, "UInt16")?,
        VtkDtype::Int32 => convert_ints::<i32, u8>(text, array_name, "Int32")?,
        VtkDtype::UInt32 => convert_ints::<u32, u8>(text, array_name, "UInt32")?,
        VtkDtype::Int64 => convert_ints::<i64, u8>(text, array_name, "Int64")?,
        VtkDtype::UInt64 => convert_ints::<u64, u8>(text, array_name, "UInt64")?,
        other @ (VtkDtype::Float32 | VtkDtype::Float64) => {
            return Err(VtkXmlError::UnsupportedArrayDtype {
                array: array_name.to_string(),
                dtype: other,
            });
        }
    };

    if let Some(tuples) = meta.tuples
        && tuples != values.len()
    {
        return Err(VtkXmlError::MalformedArray {
            array: array_name.to_string(),
            reason: format!(
                "expected {tuples} values from NumberOfTuples, got {}",
                values.len()
            ),
        });
    }

    Ok(values.into())
}

fn parse_field_array(
    meta: DataArrayMeta,
    text: &str,
    association: Association,
) -> Result<Field, VtkXmlError> {
    let name = meta.name.unwrap_or_default();
    let values = parse_numeric_buffer(meta.dtype, text, &name)?;

    if let Some(tuples) = meta.tuples {
        let expected =
            tuples
                .checked_mul(meta.components)
                .ok_or_else(|| VtkXmlError::MalformedArray {
                    array: name.clone(),
                    reason: "NumberOfTuples * NumberOfComponents overflow".to_string(),
                })?;
        if values.len() != expected {
            return Err(VtkXmlError::MalformedArray {
                array: name,
                reason: format!(
                    "expected {expected} values from NumberOfTuples={tuples} and NumberOfComponents={}, got {}",
                    meta.components,
                    values.len()
                ),
            });
        }
    }

    Ok(Field {
        name,
        association,
        components: meta.components,
        values,
    })
}

fn parse_numeric_buffer(
    dtype: VtkDtype,
    text: &str,
    array_name: &str,
) -> Result<NumericBuffer, VtkXmlError> {
    Ok(match dtype {
        VtkDtype::Int8 => {
            NumericBuffer::I8(parse_typed_vec::<i8>(text, array_name, "Int8")?.into())
        }
        VtkDtype::UInt8 => {
            NumericBuffer::U8(parse_typed_vec::<u8>(text, array_name, "UInt8")?.into())
        }
        VtkDtype::Int16 => {
            NumericBuffer::I16(parse_typed_vec::<i16>(text, array_name, "Int16")?.into())
        }
        VtkDtype::UInt16 => {
            NumericBuffer::U16(parse_typed_vec::<u16>(text, array_name, "UInt16")?.into())
        }
        VtkDtype::Int32 => {
            NumericBuffer::I32(parse_typed_vec::<i32>(text, array_name, "Int32")?.into())
        }
        VtkDtype::UInt32 => {
            NumericBuffer::U32(parse_typed_vec::<u32>(text, array_name, "UInt32")?.into())
        }
        VtkDtype::Int64 => {
            NumericBuffer::I64(parse_typed_vec::<i64>(text, array_name, "Int64")?.into())
        }
        VtkDtype::UInt64 => {
            NumericBuffer::U64(parse_typed_vec::<u64>(text, array_name, "UInt64")?.into())
        }
        VtkDtype::Float32 => {
            NumericBuffer::F32(parse_typed_vec::<f32>(text, array_name, "Float32")?.into())
        }
        VtkDtype::Float64 => {
            NumericBuffer::F64(parse_typed_vec::<f64>(text, array_name, "Float64")?.into())
        }
    })
}

fn parse_typed_vec<T>(
    text: &str,
    array_name: &str,
    type_name: &'static str,
) -> Result<Vec<T>, VtkXmlError>
where
    T: FromStr,
    T::Err: std::fmt::Display,
{
    let mut values = Vec::new();
    for (idx, token) in text.split_whitespace().enumerate() {
        if idx & 0xffff == 0 && parse_cancelled() {
            return Err(VtkXmlError::Cancelled);
        }
        let parsed = token
            .parse::<T>()
            .map_err(|err| VtkXmlError::MalformedArray {
                array: array_name.to_string(),
                reason: format!("invalid {type_name} token '{token}' at index {idx}: {err}"),
            })?;
        values.push(parsed);
    }
    Ok(values)
}

fn convert_ints<S, D>(
    text: &str,
    array_name: &str,
    src_type_name: &'static str,
) -> Result<Vec<D>, VtkXmlError>
where
    S: FromStr + std::fmt::Display + Copy,
    S::Err: std::fmt::Display,
    D: TryFrom<S>,
{
    let raw = parse_typed_vec::<S>(text, array_name, src_type_name)?;
    let mut out = Vec::with_capacity(raw.len());
    for (idx, value) in raw.into_iter().enumerate() {
        let converted = D::try_from(value).map_err(|_| VtkXmlError::MalformedArray {
            array: array_name.to_string(),
            reason: format!("{src_type_name} value {value} at index {idx} is out of valid range"),
        })?;
        out.push(converted);
    }
    Ok(out)
}

fn decode_name(raw: &[u8], decoder: Decoder) -> Result<String, VtkXmlError> {
    Ok(decoder.decode(raw)?.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SCHEMA_VERSION;

    fn minimal_triangle_vtu() -> &'static str {
        r#"<?xml version="1.0"?>
<VTKFile type="UnstructuredGrid" version="0.1" byte_order="LittleEndian">
  <UnstructuredGrid>
    <Piece NumberOfPoints="3" NumberOfCells="1">
      <PointData Scalars="pressure" Vectors="velocity">
        <DataArray type="Float64" Name="pressure" format="ascii">
          1.5 2.5 3.5
        </DataArray>
        <DataArray type="Float32" Name="velocity" NumberOfComponents="3" format="ascii">
          <InformationKey name="L2_NORM_RANGE" location="vtkDataArray" length="2">
            <Value index="0">0</Value>
            <Value index="1">1</Value>
          </InformationKey>
          0.0 0.0 0.0
          1.0 0.0 0.0
          0.0 1.0 0.0
        </DataArray>
      </PointData>
      <CellData Scalars="material">
        <DataArray type="UInt16" Name="material" format="ascii">
          42
        </DataArray>
      </CellData>
      <Points>
        <DataArray type="Float64" Name="Points" NumberOfComponents="3" format="ascii">
          0.0 0.0 0.0
          1.0 0.0 0.0
          0.0 1.0 0.0
        </DataArray>
      </Points>
      <Cells>
        <DataArray type="Int64" Name="connectivity" format="ascii">
          0 1 2
        </DataArray>
        <DataArray type="Int64" Name="offsets" format="ascii">
          3
        </DataArray>
        <DataArray type="UInt8" Name="types" format="ascii">
          5
        </DataArray>
      </Cells>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#
    }

    #[test]
    fn parses_valid_triangle_with_point_and_cell_fields() {
        let dataset = parse_vtu_ascii(minimal_triangle_vtu(), 7).unwrap();
        assert_eq!(dataset.schema_version, SCHEMA_VERSION);
        assert_eq!(dataset.source_generation, 7);
        assert_eq!(
            dataset.points.as_ref(),
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
        );
        assert_eq!(dataset.cells.types.as_ref(), &[5]);
        assert_eq!(dataset.cells.offsets.as_ref(), &[3]);
        assert_eq!(dataset.cells.connectivity.as_ref(), &[0, 1, 2]);

        let pressure = dataset.field(Association::Point, "pressure").unwrap();
        assert_eq!(pressure.components, 1);
        assert_eq!(pressure.values.dtype(), VtkDtype::Float64);
        assert_eq!(pressure.values.value_f64(2), Some(3.5));

        let velocity = dataset.field(Association::Point, "velocity").unwrap();
        assert_eq!(velocity.components, 3);
        assert_eq!(velocity.values.dtype(), VtkDtype::Float32);
        assert_eq!(velocity.values.len(), 9);
        assert_eq!(velocity.values.value_f64(3), Some(1.0));

        let material = dataset.field(Association::Cell, "material").unwrap();
        assert_eq!(material.components, 1);
        assert_eq!(material.values.dtype(), VtkDtype::UInt16);
        assert_eq!(material.values.value_f64(0), Some(42.0));
    }

    #[test]
    fn preserves_all_ten_vtk_dtypes_and_shared_field_names_across_associations() {
        let xml = r#"
<VTKFile type="UnstructuredGrid" version="1.0">
  <UnstructuredGrid>
    <Piece NumberOfPoints="2" NumberOfCells="1">
      <Points>
        <DataArray type="Float32" NumberOfComponents="3">
          0.0 0.0 0.0  1.5 -2.25 3.0
        </DataArray>
      </Points>
      <Cells>
        <DataArray type="UInt32" Name="types">3</DataArray>
        <DataArray type="Int32" Name="offsets">2</DataArray>
        <DataArray type="Int32" Name="connectivity">0 1</DataArray>
      </Cells>
      <PointData>
        <DataArray type="Int8" Name="i8" format="ascii">-8 7</DataArray>
        <DataArray type="UInt8" Name="u8" format="ascii">0 255</DataArray>
        <DataArray type="Int16" Name="i16" format="ascii">-1000 1000</DataArray>
        <DataArray type="UInt16" Name="u16" format="ascii">10 65000</DataArray>
        <DataArray type="Int32" Name="i32" format="ascii">-100000 100000</DataArray>
        <DataArray type="UInt32" Name="u32" format="ascii">1 4000000000</DataArray>
        <DataArray type="Int64" Name="i64" format="ascii">-9000000000000 9000000000000</DataArray>
        <DataArray type="UInt64" Name="u64" format="ascii">0 18000000000000000000</DataArray>
        <DataArray type="Float32" Name="shared" NumberOfComponents="2" format="ascii">1.0 NaN -2.5 4.0</DataArray>
        <DataArray type="Float64" Name="f64" format="ascii">1e-12 3.141592653589793</DataArray>
      </PointData>
      <CellData>
        <DataArray type="Int32" Name="shared" NumberOfComponents="2" format="ascii">10 20</DataArray>
      </CellData>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;

        let dataset = parse_vtu_ascii(xml, 1).unwrap();
        assert_eq!(dataset.points[1], [1.5, -2.25, 3.0]);
        assert_eq!(
            dataset.field(Association::Point, "i8").unwrap().values,
            NumericBuffer::I8(Arc::from([-8_i8, 7]))
        );
        assert_eq!(
            dataset.field(Association::Point, "u8").unwrap().values,
            NumericBuffer::U8(Arc::from([0_u8, 255]))
        );
        assert_eq!(
            dataset.field(Association::Point, "i16").unwrap().values,
            NumericBuffer::I16(Arc::from([-1000_i16, 1000]))
        );
        assert_eq!(
            dataset.field(Association::Point, "u16").unwrap().values,
            NumericBuffer::U16(Arc::from([10_u16, 65000]))
        );
        assert_eq!(
            dataset.field(Association::Point, "i32").unwrap().values,
            NumericBuffer::I32(Arc::from([-100_000_i32, 100_000]))
        );
        assert_eq!(
            dataset.field(Association::Point, "u32").unwrap().values,
            NumericBuffer::U32(Arc::from([1_u32, 4_000_000_000]))
        );
        assert_eq!(
            dataset.field(Association::Point, "i64").unwrap().values,
            NumericBuffer::I64(Arc::from([-9_000_000_000_000_i64, 9_000_000_000_000]))
        );
        assert_eq!(
            dataset.field(Association::Point, "u64").unwrap().values,
            NumericBuffer::U64(Arc::from([0_u64, 18_000_000_000_000_000_000]))
        );

        let point_shared = dataset.field(Association::Point, "shared").unwrap();
        assert_eq!(point_shared.components, 2);
        assert_eq!(point_shared.values.dtype(), VtkDtype::Float32);
        assert!(point_shared.values.value_f64(1).unwrap().is_nan());

        let cell_shared = dataset.field(Association::Cell, "shared").unwrap();
        assert_eq!(cell_shared.components, 2);
        assert_eq!(
            cell_shared.values,
            NumericBuffer::I32(Arc::from([10_i32, 20]))
        );
    }

    #[test]
    fn parses_all_supported_linear_cell_types() {
        // 8 points -> Vertex(1), Line(3), PolyLine(4), Triangle(5), Quad(9),
        // Tetra(10), Hexahedron(12), Wedge(13), Pyramid(14)
        let xml = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="8" NumberOfCells="9">
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="ascii">
          0 0 0  1 0 0  1 1 0  0 1 0
          0 0 1  1 0 1  1 1 1  0 1 1
        </DataArray>
      </Points>
      <Cells>
        <DataArray type="Int64" Name="connectivity" format="ascii">
          0
          0 1
          0 1 2
          0 1 2
          0 1 2 3
          0 1 2 4
          0 1 2 3 4 5 6 7
          0 1 2 4 5 6
          0 1 2 3 4
        </DataArray>
        <DataArray type="Int64" Name="offsets" format="ascii">
          1 3 6 9 13 17 25 31 36
        </DataArray>
        <DataArray type="UInt8" Name="types" format="ascii">
          1 3 4 5 9 10 12 13 14
        </DataArray>
      </Cells>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;

        let dataset = parse_vtu_ascii(xml, 2).unwrap();
        assert_eq!(
            dataset.cells.types.as_ref(),
            &[1, 3, 4, 5, 9, 10, 12, 13, 14]
        );
        assert_eq!(dataset.cells.connectivity.len(), 36);
    }

    #[test]
    fn parses_empty_mesh_with_self_closing_arrays() {
        let xml = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <FieldData/>
    <Piece NumberOfPoints="0" NumberOfCells="0">
      <PointData/>
      <CellData/>
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="ascii"/>
      </Points>
      <Cells>
        <DataArray type="Int64" Name="connectivity" format="ascii"/>
        <DataArray type="Int64" Name="offsets" format="ascii"/>
        <DataArray type="UInt8" Name="types" format="ascii"/>
      </Cells>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;

        let dataset = parse_vtu_ascii(xml, 1).unwrap();
        assert!(dataset.points.is_empty());
        assert!(dataset.cells.types.is_empty());
        assert!(dataset.fields.is_empty());
    }

    #[test]
    fn reads_from_disk_via_read_vtu_ascii_and_reports_io_error() {
        let mut path = std::env::temp_dir();
        let unique = format!(
            "isogaze_vtk_xml_test_{}_{}.vtu",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        path.push(unique);

        std::fs::write(&path, minimal_triangle_vtu()).unwrap();
        let result = read_vtu_ascii(&path, 5);
        let _ = std::fs::remove_file(&path);

        let dataset = result.unwrap();
        assert_eq!(dataset.source_generation, 5);
        assert_eq!(dataset.points.len(), 3);

        let err = read_vtu_ascii(&path, 1).unwrap_err();
        assert!(matches!(err, VtkXmlError::Io { .. }));
    }

    #[test]
    fn rejects_non_unstructured_grid_datasets() {
        for kind in [
            "PolyData",
            "ImageData",
            "RectilinearGrid",
            "PUnstructuredGrid",
        ] {
            let xml = format!(r#"<VTKFile type="{kind}" version="0.1"></VTKFile>"#);
            let err = parse_vtu_ascii(&xml, 1).unwrap_err();
            assert!(
                matches!(err, VtkXmlError::UnsupportedDatasetType(ref t) if t == kind),
                "expected UnsupportedDatasetType({kind}), got {err:?}"
            );
        }
    }

    #[test]
    fn rejects_binary_appended_and_compressed_inputs() {
        let compressed = r#"
<VTKFile type="UnstructuredGrid" version="0.1" compressor="vtkZLibDataCompressor">
  <UnstructuredGrid/>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(compressed, 1).unwrap_err(),
            VtkXmlError::UnsupportedCompression(ref c) if c == "vtkZLibDataCompressor"
        ));

        let binary_array = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="1" NumberOfCells="0">
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="binary">AAAA</DataArray>
      </Points>
      <Cells/>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(binary_array, 1).unwrap_err(),
            VtkXmlError::UnsupportedFormat { ref format, .. } if format == "binary"
        ));

        let appended_array = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="1" NumberOfCells="0">
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="appended" offset="0"/>
      </Points>
      <Cells/>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(appended_array, 1).unwrap_err(),
            VtkXmlError::UnsupportedFormat { ref format, .. } if format == "appended"
        ));

        let implicit_offset_appended = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="1" NumberOfCells="0">
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" offset="0"/>
      </Points>
      <Cells/>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(implicit_offset_appended, 1).unwrap_err(),
            VtkXmlError::UnsupportedFormat { ref format, .. } if format == "appended"
        ));

        // Raw non-UTF-8 binary payload inside <AppendedData> after valid ASCII <UnstructuredGrid>.
        let mut raw_appended = Vec::new();
        raw_appended.extend_from_slice(
            br#"<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="0" NumberOfCells="0">
      <Points/>
      <Cells/>
    </Piece>
  </UnstructuredGrid>
  <AppendedData encoding="raw">_"#,
        );
        raw_appended.extend_from_slice(&[0xff, 0xfe, 0x00, 0x80]);
        raw_appended.extend_from_slice(b"</AppendedData></VTKFile>");
        assert!(matches!(
            read_vtu_ascii_reader(Cursor::new(raw_appended.as_slice()), 1).unwrap_err(),
            VtkXmlError::UnsupportedAppendedData
        ));

        let encoded_array = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="1" NumberOfCells="0">
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="ascii" encoding="base64">0 0 0</DataArray>
      </Points>
      <Cells/>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(encoded_array, 1).unwrap_err(),
            VtkXmlError::UnsupportedEncoding { ref encoding, .. } if encoding == "base64"
        ));
    }

    #[test]
    fn rejects_unsupported_scalar_types_and_array_dtypes() {
        let string_field = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="1" NumberOfCells="0">
      <PointData>
        <DataArray type="String" Name="label" format="ascii">foo</DataArray>
      </PointData>
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="ascii">0 0 0</DataArray>
      </Points>
      <Cells/>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(string_field, 1).unwrap_err(),
            VtkXmlError::UnsupportedScalarType(ref s) if s == "String"
        ));

        let int_points = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="1" NumberOfCells="0">
      <Points>
        <DataArray type="Int32" NumberOfComponents="3" format="ascii">0 0 0</DataArray>
      </Points>
      <Cells/>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(int_points, 1).unwrap_err(),
            VtkXmlError::UnsupportedArrayDtype {
                dtype: VtkDtype::Int32,
                ..
            }
        ));

        let float_connectivity = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="3" NumberOfCells="1">
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="ascii">0 0 0 1 0 0 0 1 0</DataArray>
      </Points>
      <Cells>
        <DataArray type="Float32" Name="connectivity" format="ascii">0 1 2</DataArray>
        <DataArray type="Int64" Name="offsets" format="ascii">3</DataArray>
        <DataArray type="UInt8" Name="types" format="ascii">5</DataArray>
      </Cells>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(float_connectivity, 1).unwrap_err(),
            VtkXmlError::UnsupportedArrayDtype {
                dtype: VtkDtype::Float32,
                ..
            }
        ));
    }

    #[test]
    fn rejects_unsupported_cell_types_and_wrong_vertex_counts() {
        for unsupported in [0_u8, 7, 8, 11, 22, 42, 255] {
            let xml = format!(
                r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="4" NumberOfCells="1">
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="ascii">
          0 0 0  1 0 0  1 1 0  0 1 0
        </DataArray>
      </Points>
      <Cells>
        <DataArray type="Int64" Name="connectivity" format="ascii">0 1 2 3</DataArray>
        <DataArray type="Int64" Name="offsets" format="ascii">4</DataArray>
        <DataArray type="UInt8" Name="types" format="ascii">{unsupported}</DataArray>
      </Cells>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#
            );
            let err = parse_vtu_ascii(&xml, 1).unwrap_err();
            assert!(
                matches!(
                    err,
                    VtkXmlError::Data(DataError::UnsupportedCellType(cell_type))
                        if cell_type == unsupported
                ),
                "expected Data(UnsupportedCellType({unsupported})), got {err:?}"
            );
        }

        // Triangle (5) with 4 vertices instead of 3.
        let bad_arity = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="4" NumberOfCells="1">
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="ascii">
          0 0 0  1 0 0  1 1 0  0 1 0
        </DataArray>
      </Points>
      <Cells>
        <DataArray type="Int64" Name="connectivity" format="ascii">0 1 2 3</DataArray>
        <DataArray type="Int64" Name="offsets" format="ascii">4</DataArray>
        <DataArray type="UInt8" Name="types" format="ascii">5</DataArray>
      </Cells>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(bad_arity, 1).unwrap_err(),
            VtkXmlError::Data(DataError::InvalidCellArity {
                cell_type: 5,
                actual: 4,
                expected: 3
            })
        ));

        // PolyLine (4) with 1 vertex (minimum is 2).
        let bad_polyline = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="2" NumberOfCells="1">
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="ascii">
          0 0 0  1 0 0
        </DataArray>
      </Points>
      <Cells>
        <DataArray type="Int64" Name="connectivity" format="ascii">0</DataArray>
        <DataArray type="Int64" Name="offsets" format="ascii">1</DataArray>
        <DataArray type="UInt8" Name="types" format="ascii">4</DataArray>
      </Cells>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(bad_polyline, 1).unwrap_err(),
            VtkXmlError::Data(DataError::InvalidCellArity {
                cell_type: 4,
                actual: 1,
                expected: 2
            })
        ));
    }

    #[test]
    fn rejects_malformed_arrays_and_structure() {
        // Float token in integer array (no silent truncation).
        let float_in_int = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="1" NumberOfCells="0">
      <PointData>
        <DataArray type="Int32" Name="ids" format="ascii">1.5</DataArray>
      </PointData>
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="ascii">0 0 0</DataArray>
      </Points>
      <Cells/>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(float_in_int, 1).unwrap_err(),
            VtkXmlError::MalformedArray { ref array, .. } if array == "ids"
        ));

        // Negative connectivity index.
        let neg_conn = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="3" NumberOfCells="1">
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="ascii">0 0 0 1 0 0 0 1 0</DataArray>
      </Points>
      <Cells>
        <DataArray type="Int64" Name="connectivity" format="ascii">0 -1 2</DataArray>
        <DataArray type="Int64" Name="offsets" format="ascii">3</DataArray>
        <DataArray type="UInt8" Name="types" format="ascii">5</DataArray>
      </Cells>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(neg_conn, 1).unwrap_err(),
            VtkXmlError::MalformedArray { ref array, .. } if array == "connectivity"
        ));

        // Wrong NumberOfComponents on Points.
        let bad_points_comp = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="1" NumberOfCells="0">
      <Points>
        <DataArray type="Float64" NumberOfComponents="2" format="ascii">0 0</DataArray>
      </Points>
      <Cells/>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(bad_points_comp, 1).unwrap_err(),
            VtkXmlError::MalformedArray { .. }
        ));

        // Unsupported polyhedral faces array inside Cells.
        let polyhedron_faces = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="1" NumberOfCells="1">
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="ascii">0 0 0</DataArray>
      </Points>
      <Cells>
        <DataArray type="Int64" Name="connectivity" format="ascii">0</DataArray>
        <DataArray type="Int64" Name="offsets" format="ascii">1</DataArray>
        <DataArray type="UInt8" Name="types" format="ascii">1</DataArray>
        <DataArray type="Int64" Name="faces" format="ascii">1</DataArray>
      </Cells>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(polyhedron_faces, 1).unwrap_err(),
            VtkXmlError::UnsupportedCellsArray(ref a) if a == "faces"
        ));

        // Multiple <Piece> elements.
        let multi_piece = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="0" NumberOfCells="0"><Points/><Cells/></Piece>
    <Piece NumberOfPoints="0" NumberOfCells="0"><Points/><Cells/></Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(multi_piece, 1).unwrap_err(),
            VtkXmlError::UnsupportedMultiplePieces
        ));

        // Non-empty <FieldData>.
        let field_data = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <FieldData>
      <DataArray type="Float64" Name="TimeValue" format="ascii">0.5</DataArray>
    </FieldData>
    <Piece NumberOfPoints="0" NumberOfCells="0"><Points/><Cells/></Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(field_data, 1).unwrap_err(),
            VtkXmlError::UnsupportedFieldData
        ));
    }

    #[test]
    fn validates_invariants_through_dataset_new() {
        // Out-of-bounds connectivity.
        let oob = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="3" NumberOfCells="1">
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="ascii">0 0 0 1 0 0 0 1 0</DataArray>
      </Points>
      <Cells>
        <DataArray type="Int64" Name="connectivity" format="ascii">0 1 3</DataArray>
        <DataArray type="Int64" Name="offsets" format="ascii">3</DataArray>
        <DataArray type="UInt8" Name="types" format="ascii">5</DataArray>
      </Cells>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(oob, 1).unwrap_err(),
            VtkXmlError::Data(DataError::ConnectivityOutOfBounds {
                index: 3,
                point_count: 3
            })
        ));

        // Non-finite point coordinate.
        let nan_point = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="1" NumberOfCells="0">
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="ascii">0.0 NaN 0.0</DataArray>
      </Points>
      <Cells/>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(nan_point, 1).unwrap_err(),
            VtkXmlError::Data(DataError::NonFinitePoint)
        ));

        // Bad offsets (exceeds connectivity length and non-monotonic repeated offsets).
        let bad_offsets = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="3" NumberOfCells="1">
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="ascii">0 0 0 1 0 0 0 1 0</DataArray>
      </Points>
      <Cells>
        <DataArray type="Int64" Name="connectivity" format="ascii">0 1 2</DataArray>
        <DataArray type="Int64" Name="offsets" format="ascii">4</DataArray>
        <DataArray type="UInt8" Name="types" format="ascii">5</DataArray>
      </Cells>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(bad_offsets, 1).unwrap_err(),
            VtkXmlError::Data(DataError::InvalidOffsets)
        ));

        let repeated_offsets = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="3" NumberOfCells="2">
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="ascii">0 0 0 1 0 0 0 1 0</DataArray>
      </Points>
      <Cells>
        <DataArray type="Int64" Name="connectivity" format="ascii">0 1 2</DataArray>
        <DataArray type="Int64" Name="offsets" format="ascii">3 3</DataArray>
        <DataArray type="UInt8" Name="types" format="ascii">5 5</DataArray>
      </Cells>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(repeated_offsets, 1).unwrap_err(),
            VtkXmlError::Data(DataError::InvalidOffsets)
        ));

        // Cell count mismatch between types and offsets.
        let cell_count_mismatch = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="3" NumberOfCells="1">
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="ascii">0 0 0 1 0 0 0 1 0</DataArray>
      </Points>
      <Cells>
        <DataArray type="Int64" Name="connectivity" format="ascii">0 1 2</DataArray>
        <DataArray type="Int64" Name="offsets" format="ascii">3</DataArray>
        <DataArray type="UInt8" Name="types" format="ascii">5 5</DataArray>
      </Cells>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(cell_count_mismatch, 1).unwrap_err(),
            VtkXmlError::Data(DataError::CellCountMismatch)
        ));

        // Field cardinality mismatch.
        let bad_field_shape = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="3" NumberOfCells="1">
      <PointData>
        <DataArray type="Float32" Name="p" NumberOfComponents="2" format="ascii">1 2 3 4 5</DataArray>
      </PointData>
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="ascii">0 0 0 1 0 0 0 1 0</DataArray>
      </Points>
      <Cells>
        <DataArray type="Int64" Name="connectivity" format="ascii">0 1 2</DataArray>
        <DataArray type="Int64" Name="offsets" format="ascii">3</DataArray>
        <DataArray type="UInt8" Name="types" format="ascii">5</DataArray>
      </Cells>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(bad_field_shape, 1).unwrap_err(),
            VtkXmlError::Data(DataError::InvalidFieldShape {
                actual: 5,
                expected: 6,
                components: 2,
                ..
            })
        ));

        // Duplicate field name in same association.
        let dup_field = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="1" NumberOfCells="0">
      <PointData>
        <DataArray type="Float64" Name="p" format="ascii">1.0</DataArray>
        <DataArray type="Float32" Name="p" format="ascii">2.0</DataArray>
      </PointData>
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="ascii">0 0 0</DataArray>
      </Points>
      <Cells/>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(dup_field, 1).unwrap_err(),
            VtkXmlError::Data(DataError::DuplicateField(ref n)) if n == "p"
        ));

        // Zero source_generation.
        assert!(matches!(
            parse_vtu_ascii(minimal_triangle_vtu(), 0).unwrap_err(),
            VtkXmlError::Data(DataError::InvalidGeneration)
        ));

        // Empty field name passes through Dataset::new.
        let empty_field_name = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="1" NumberOfCells="0">
      <PointData>
        <DataArray type="Float64" Name="  " format="ascii">1.0</DataArray>
      </PointData>
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="ascii">0 0 0</DataArray>
      </Points>
      <Cells/>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(empty_field_name, 1).unwrap_err(),
            VtkXmlError::Data(DataError::EmptyFieldName)
        ));

        // Zero components passes through Dataset::new.
        let zero_components = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="1" NumberOfCells="0">
      <PointData>
        <DataArray type="Float64" Name="empty" NumberOfComponents="0" format="ascii"/>
      </PointData>
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="ascii">0 0 0</DataArray>
      </Points>
      <Cells/>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(zero_components, 1).unwrap_err(),
            VtkXmlError::Data(DataError::ZeroComponents(ref n)) if n == "empty"
        ));

        // Piece NumberOfCells mismatch when types and offsets agree on 1 cell instead of 2.
        let piece_cells_mismatch = r#"
<VTKFile type="UnstructuredGrid" version="0.1">
  <UnstructuredGrid>
    <Piece NumberOfPoints="3" NumberOfCells="2">
      <Points>
        <DataArray type="Float64" NumberOfComponents="3" format="ascii">0 0 0 1 0 0 0 1 0</DataArray>
      </Points>
      <Cells>
        <DataArray type="Int64" Name="connectivity" format="ascii">0 1 2</DataArray>
        <DataArray type="Int64" Name="offsets" format="ascii">3</DataArray>
        <DataArray type="UInt8" Name="types" format="ascii">5</DataArray>
      </Cells>
    </Piece>
  </UnstructuredGrid>
</VTKFile>"#;
        assert!(matches!(
            parse_vtu_ascii(piece_cells_mismatch, 1).unwrap_err(),
            VtkXmlError::MalformedArray { ref array, .. } if array == "Cells"
        ));

        // Truncated XML document.
        let truncated = r#"<VTKFile type="UnstructuredGrid"><UnstructuredGrid><Piece NumberOfPoints="1" NumberOfCells="0">"#;
        assert!(matches!(
            parse_vtu_ascii(truncated, 1).unwrap_err(),
            VtkXmlError::UnexpectedEof { .. }
        ));
    }
}
