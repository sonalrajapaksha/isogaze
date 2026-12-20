//! Selective reader for local VTK XML multiblock manifests containing VTU leaves.
use crate::{
    Association, Dataset,
    graph::CancellationToken,
    vtk_series::{CountingReader, SeriesError, SourceGeneration, validate_relative_vtu_path},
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
    pub manifest_bytes_read: u64,
    generation: Option<(SourceGeneration, u64)>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct SelectedBlock {
    pub dataset: Dataset,
    pub bytes_read: u64,
    pub files_opened: usize,
}
#[derive(Debug, Error)]
pub enum MultiblockError {
    #[error("request cancelled")]
    Cancelled,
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
    #[error("invalid source generation: {0}")]
    Generation(SeriesError),
    #[error("block {0:?} is absent")]
    MissingBlock(Vec<usize>),
    #[error("cannot read selected block: {0}")]
    Vtu(#[from] VtkXmlError),
}
fn check_cancel(token: &CancellationToken) -> Result<(), MultiblockError> {
    if token.is_cancelled() {
        Err(MultiblockError::Cancelled)
    } else {
        Ok(())
    }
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
    /// Discovers a catalog tied to the owner's current source generation.
    pub fn open_current(
        path: impl AsRef<Path>,
        authority: &SourceGeneration,
    ) -> Result<Self, MultiblockError> {
        let generation = authority.current();
        let mut catalog = Self::open(path)?;
        authority
            .require_current(generation)
            .map_err(MultiblockError::Generation)?;
        catalog.generation = Some((authority.clone(), generation));
        Ok(catalog)
    }

    /// Reads only the manifest. Referenced files are opened only when selected.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, MultiblockError> {
        Self::open_cancellable(path, &CancellationToken::default())
    }
    pub fn open_cancellable(
        path: impl AsRef<Path>,
        cancellation: &CancellationToken,
    ) -> Result<Self, MultiblockError> {
        check_cancel(cancellation)?;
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
        let mut counted = CountingReader {
            inner: file,
            bytes: 0,
            cancellation: Some(cancellation),
        };
        let mut reader = Reader::from_reader(BufReader::new(&mut counted));
        let mut buf = Vec::new();
        let mut hierarchy = Vec::new();
        let mut elements = Vec::<String>::new();
        let mut seen = HashSet::new();
        let mut blocks = Vec::new();
        let mut root_seen = false;
        let mut dataset_seen = false;
        loop {
            buf.clear();
            check_cancel(cancellation)?;
            let event = reader.read_event_into(&mut buf);
            check_cancel(cancellation)?;
            let event = event?;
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
        check_cancel(cancellation)?;
        drop(reader);
        Ok(Self {
            base,
            blocks,
            manifest_bytes_read: counted.bytes,
            generation: None,
        })
    }
    /// Opens a leaf only while this catalog's generation remains current.
    pub fn read_block_current(
        &self,
        indices: &[usize],
        projection: Option<&[(Association, String)]>,
    ) -> Result<Dataset, MultiblockError> {
        Ok(self
            .read_block_current_with_stats(indices, projection)?
            .dataset)
    }

    /// Reads a current-generation leaf and reports its source I/O.
    pub fn read_block_current_with_stats(
        &self,
        indices: &[usize],
        projection: Option<&[(Association, String)]>,
    ) -> Result<SelectedBlock, MultiblockError> {
        let (authority, generation) = self.generation.as_ref().ok_or_else(|| {
            MultiblockError::Unsupported("catalog has no source generation".into())
        })?;
        authority
            .require_current(*generation)
            .map_err(MultiblockError::Generation)?;
        let result = self.read_block_with_stats(indices, *generation, projection)?;
        authority
            .require_current(*generation)
            .map_err(MultiblockError::Generation)?;
        Ok(result)
    }
    /// Opens a single selected VTU leaf. No other leaf is visited.
    pub fn read_block(
        &self,
        indices: &[usize],
        generation: u64,
        projection: Option<&[(Association, String)]>,
    ) -> Result<Dataset, MultiblockError> {
        self.read_block_cancellable(
            indices,
            generation,
            projection,
            &CancellationToken::default(),
        )
    }

    pub fn read_block_cancellable(
        &self,
        indices: &[usize],
        generation: u64,
        projection: Option<&[(Association, String)]>,
        cancellation: &CancellationToken,
    ) -> Result<Dataset, MultiblockError> {
        Ok(self
            .read_block_cancellable_with_stats(indices, generation, projection, cancellation)?
            .dataset)
    }

    pub fn read_block_with_stats(
        &self,
        indices: &[usize],
        generation: u64,
        projection: Option<&[(Association, String)]>,
    ) -> Result<SelectedBlock, MultiblockError> {
        self.read_block_cancellable_with_stats(
            indices,
            generation,
            projection,
            &CancellationToken::default(),
        )
    }

    fn read_block_cancellable_with_stats(
        &self,
        indices: &[usize],
        generation: u64,
        projection: Option<&[(Association, String)]>,
        cancellation: &CancellationToken,
    ) -> Result<SelectedBlock, MultiblockError> {
        check_cancel(cancellation)?;
        let mut entry = None;
        for block in &self.blocks {
            check_cancel(cancellation)?;
            if block.indices == indices {
                entry = Some(block);
                break;
            }
        }
        let entry = entry.ok_or_else(|| MultiblockError::MissingBlock(indices.into()))?;
        let path = self.base.join(&entry.file);
        let path =
            std::fs::canonicalize(&path).map_err(|source| MultiblockError::Io { path, source })?;
        if !path.starts_with(&self.base) {
            return Err(MultiblockError::Unsupported(
                "block escapes manifest directory".into(),
            ));
        }
        let file = File::open(&path).map_err(|source| MultiblockError::Io { path, source })?;
        let mut counted = CountingReader {
            inner: file,
            bytes: 0,
            cancellation: Some(cancellation),
        };
        let result =
            read_vtu_ascii_projected_reader(BufReader::new(&mut counted), generation, projection);
        check_cancel(cancellation)?;
        let dataset = result?;
        Ok(SelectedBlock {
            dataset,
            bytes_read: counted.bytes,
            files_opened: 1,
        })
    }
}

#[derive(Debug, Error)]
pub enum MultiblockPublicationError {
    #[error(transparent)]
    Read(#[from] MultiblockError),
    #[error(transparent)]
    Publication(#[from] crate::publication::PublicationError),
}

/// Discover, read and publish one leaf under the same revision cancellation ticket.
pub fn read_and_publish_block(
    path: impl AsRef<Path>,
    indices: &[usize],
    generation: u64,
    projection: Option<&[(Association, String)]>,
    sink: &crate::publication::PublicationSink<Dataset>,
    ticket: &crate::publication::PublicationTicket,
) -> Result<crate::publication::PublishedSnapshot<Dataset>, MultiblockPublicationError> {
    let catalog = MultiblockCatalog::open_cancellable(path, ticket.cancellation())?;
    let dataset =
        catalog.read_block_cancellable(indices, generation, projection, ticket.cancellation())?;
    Ok(sink.try_publish(
        ticket.revision(),
        ticket.graph_signature(),
        ticket.cancellation(),
        dataset,
    )?)
}
