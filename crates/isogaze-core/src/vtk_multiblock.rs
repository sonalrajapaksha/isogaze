//! Selective reader for local VTK XML multiblock manifests containing VTU leaves.
use crate::{
    Association, Dataset,
    vtk_series::{SeriesError, validate_relative_vtu_path},
    vtk_xml::{VtkXmlError, read_vtu_ascii_projected_reader},
};
use quick_xml::{
    Reader,
    events::{BytesStart, Event},
};
use std::{
    collections::HashSet,
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockEntry {
    pub indices: Vec<usize>,
    pub name: Option<String>,
    pub file: String,
}
#[derive(Debug, Clone)]
pub struct MultiblockCatalog {
    base: PathBuf,
    pub blocks: Vec<BlockEntry>,
}
#[derive(Debug, Error)]
pub enum MultiblockError {
    #[error("I/O at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid XML: {0}")]
    Xml(#[from] quick_xml::Error),
    #[error("invalid attribute: {0}")]
    Attribute(#[from] quick_xml::events::attributes::AttrError),
    #[error("invalid XML text encoding: {0}")]
    Encoding(#[from] quick_xml::encoding::EncodingError),
    #[error("unsupported or malformed multiblock document: {0}")]
    Unsupported(String),
    #[error("invalid block reference: {0}")]
    Reference(#[from] SeriesError),
    #[error("block {0:?} is absent")]
    MissingBlock(Vec<usize>),
    #[error("cannot read selected block: {0}")]
    Vtu(#[from] VtkXmlError),
}
fn attribute(
    tag: &BytesStart<'_>,
    decoder: quick_xml::encoding::Decoder,
    name: &[u8],
) -> Result<Option<String>, MultiblockError> {
    for attr in tag.attributes() {
        let attr = attr?;
        if attr.key.as_ref() == name {
            return Ok(Some(attr.decode_and_unescape_value(decoder)?.into_owned()));
        }
    }
    Ok(None)
}
fn index(
    tag: &BytesStart<'_>,
    decoder: quick_xml::encoding::Decoder,
) -> Result<usize, MultiblockError> {
    attribute(tag, decoder, b"index")?
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| MultiblockError::Unsupported("missing or invalid index".into()))
}
impl MultiblockCatalog {
    /// Reads only the manifest. Referenced files are opened only when selected.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, MultiblockError> {
        let path = path.as_ref();
        let file = File::open(path).map_err(|source| MultiblockError::Io {
            path: path.into(),
            source,
        })?;
        let base = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let base = std::fs::canonicalize(base).map_err(|source| MultiblockError::Io {
            path: base.into(),
            source,
        })?;
        let mut reader = Reader::from_reader(BufReader::new(file));
        let mut buf = Vec::new();
        let mut hierarchy = Vec::new();
        let mut elements = Vec::<String>::new();
        let mut seen = HashSet::new();
        let mut blocks = Vec::new();
        let mut root_seen = false;
        let mut dataset_seen = false;
        loop {
            buf.clear();
            let event = reader.read_event_into(&mut buf)?;
            let is_empty = matches!(&event, Event::Empty(_));
            match event {
                Event::Start(tag) | Event::Empty(tag) => {
                    let name = reader.decoder().decode(tag.name().as_ref())?.into_owned();
                    let parent = elements.last().map(String::as_str);
                    match (parent, name.as_str()) {
                        (None, "VTKFile") if !root_seen => {
                            if is_empty {
                                return Err(MultiblockError::Unsupported("empty VTKFile".into()));
                            }
                            root_seen = true;
                            if attribute(&tag, reader.decoder(), b"type")?.as_deref()
                                != Some("vtkMultiBlockDataSet")
                            {
                                return Err(MultiblockError::Unsupported(
                                    "expected vtkMultiBlockDataSet".into(),
                                ));
                            }
                            elements.push(name);
                        }
                        (Some("VTKFile"), "vtkMultiBlockDataSet") if !dataset_seen && !is_empty => {
                            dataset_seen = true;
                            elements.push(name);
                        }
                        (Some("vtkMultiBlockDataSet" | "Block"), "Block") => {
                            let mut path = hierarchy.clone();
                            path.push(index(&tag, reader.decoder())?);
                            if path.len() > 64 || !seen.insert(path.clone()) {
                                return Err(MultiblockError::Unsupported(
                                    "duplicate index or excessive nesting".into(),
                                ));
                            }
                            if !is_empty {
                                hierarchy = path;
                                elements.push(name);
                            }
                        }
                        (Some("vtkMultiBlockDataSet" | "Block"), "DataSet") => {
                            if !is_empty {
                                return Err(MultiblockError::Unsupported(
                                    "DataSet must be self-closing".into(),
                                ));
                            }
                            let mut path = hierarchy.clone();
                            path.push(index(&tag, reader.decoder())?);
                            if !seen.insert(path.clone()) {
                                return Err(MultiblockError::Unsupported("duplicate index".into()));
                            }
                            let file =
                                attribute(&tag, reader.decoder(), b"file")?.ok_or_else(|| {
                                    MultiblockError::Unsupported("DataSet has no file".into())
                                })?;
                            validate_relative_vtu_path(&file, blocks.len())?;
                            blocks.push(BlockEntry {
                                indices: path,
                                name: attribute(&tag, reader.decoder(), b"name")?,
                                file,
                            });
                            // DataSet must be self-closing; handled by the event check below.
                        }
                        _ => {
                            return Err(MultiblockError::Unsupported(format!("unexpected {name}")));
                        }
                    }
                }
                Event::End(tag) => {
                    let name = reader.decoder().decode(tag.name().as_ref())?.into_owned();
                    if elements.pop().as_deref() != Some(name.as_str()) {
                        return Err(MultiblockError::Unsupported(format!(
                            "unexpected closing {name}"
                        )));
                    }
                    if name == "Block" {
                        hierarchy.pop();
                    }
                }
                Event::Text(t) if !reader.decoder().decode(t.as_ref())?.trim().is_empty() => {
                    return Err(MultiblockError::Unsupported("unexpected text".into()));
                }
                Event::Decl(_) | Event::Comment(_) | Event::PI(_) | Event::Text(_) => {}
                Event::Eof => break,
                _ => {
                    return Err(MultiblockError::Unsupported(
                        "unsupported XML construct".into(),
                    ));
                }
            }
        }
        if !elements.is_empty() || !root_seen || !dataset_seen {
            return Err(MultiblockError::Unsupported("incomplete document".into()));
        }
        Ok(Self { base, blocks })
    }
    /// Opens a single selected VTU leaf. No other leaf is visited.
    pub fn read_block(
        &self,
        indices: &[usize],
        generation: u64,
        projection: Option<&[(Association, String)]>,
    ) -> Result<Dataset, MultiblockError> {
        let entry = self
            .blocks
            .iter()
            .find(|b| b.indices == indices)
            .ok_or_else(|| MultiblockError::MissingBlock(indices.into()))?;
        let path = self.base.join(&entry.file);
        let path =
            std::fs::canonicalize(&path).map_err(|source| MultiblockError::Io { path, source })?;
        if !path.starts_with(&self.base) {
            return Err(MultiblockError::Unsupported(
                "block escapes manifest directory".into(),
            ));
        }
        let file = File::open(&path).map_err(|source| MultiblockError::Io { path, source })?;
        Ok(read_vtu_ascii_projected_reader(
            BufReader::new(file),
            generation,
            projection,
        )?)
    }
}
