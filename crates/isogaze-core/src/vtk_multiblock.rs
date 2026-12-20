//! Selective, indexed reader for local VTK XML multiblock manifests containing VTU leaves.
use crate::{
    Association, Dataset,
    graph::CancellationToken,
    resources::{Budget, Lease, ResourceError, Resources},
    vtk_bounds::{BoundsError, catalog_vtu_ascii_with_bounds_admitted},
    vtk_series::{CountingReader, SeriesError, SourceGeneration, validate_relative_vtu_path},
    vtk_xml::{VtkXmlError, read_vtu_ascii_projected_reader, with_parse_cancellation},
};
use quick_xml::{
    Reader,
    events::{BytesStart, Event},
};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::atomic::AtomicU64,
    time::UNIX_EPOCH,
};
use thiserror::Error;

const MANIFEST_READER_BUFFER_BYTES: usize = 256 * 1024;
const INDEX_MAGIC: &[u8; 8] = b"IGMBIDX1";
pub const DISPOSABLE_INDEX_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockEntry {
    pub indices: Vec<usize>,
    pub name: Option<String>,
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TreeNode {
    indices: Vec<usize>,
    name: Option<String>,
    leaf_index: Option<usize>,
    children: Vec<usize>,
    subtree_leaf_count: usize,
}

/// Summary of one direct child returned by lazy paged tree expansion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeChild {
    pub indices: Vec<usize>,
    pub name: Option<String>,
    pub is_leaf: bool,
    pub child_count: usize,
    pub subtree_leaf_count: usize,
    pub file: Option<String>,
}

/// One bounded page of tree children or search results.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogPage<T> {
    pub total: usize,
    pub offset: usize,
    pub items: Vec<T>,
}

/// Statistics from opening or expanding via the disposable binary catalog index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexOpenStats {
    pub used_cache: bool,
    pub index_bytes_read: u64,
}

#[derive(Debug, Clone)]
pub struct MultiblockCatalog {
    base: PathBuf,
    pub blocks: Vec<BlockEntry>,
    pub manifest_bytes_read: u64,
    generation: Option<(SourceGeneration, u64)>,
    nodes: Vec<TreeNode>,
    node_by_path: HashMap<Vec<usize>, usize>,
    leaf_by_path: HashMap<Vec<usize>, usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SelectedBlock {
    pub dataset: Dataset,
    pub bytes_read: u64,
    pub files_opened: usize,
}

/// A selected block whose declared budget lease stays held until dropped.
#[derive(Debug)]
pub struct AdmittedBlock {
    pub selected: SelectedBlock,
    _lease: Lease,
}

/// Point counts and merged exact bounds of every leaf, without decoding point arrays.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CompositePreview {
    pub blocks: usize,
    pub points: u64,
    pub bounds: Option<[[f64; 2]; 3]>,
}

/// Every leaf of a composite decoded and held together; the budget lease is held until drop.
#[derive(Debug)]
pub struct AssembledComposite {
    pub datasets: Vec<Dataset>,
    pub points: u64,
    pub bytes_read: u64,
    pub bounds: Option<[[f64; 2]; 3]>,
    _lease: Lease,
}

fn merge_bounds(
    current: Option<[[f64; 2]; 3]>,
    next: Option<[[f64; 2]; 3]>,
) -> Option<[[f64; 2]; 3]> {
    match (current, next) {
        (Some(mut a), Some(b)) => {
            for axis in 0..3 {
                a[axis][0] = a[axis][0].min(b[axis][0]);
                a[axis][1] = a[axis][1].max(b[axis][1]);
            }
            Some(a)
        }
        (a, b) => a.or(b),
    }
}

/// A catalog whose declared budget lease stays held until dropped.
#[derive(Debug)]
pub struct AdmittedMultiblockCatalog {
    pub catalog: MultiblockCatalog,
    _lease: Lease,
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
    #[error(transparent)]
    Resource(#[from] ResourceError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ElementKind {
    VtkFile,
    MultiBlock,
    Block,
}

fn check_cancel(token: &CancellationToken) -> Result<(), MultiblockError> {
    if token.is_cancelled() {
        Err(MultiblockError::Cancelled)
    } else {
        Ok(())
    }
}

fn parse_vtkfile_type(
    tag: &BytesStart<'_>,
    decoder: quick_xml::encoding::Decoder,
) -> Result<bool, MultiblockError> {
    for attr in tag.attributes() {
        let attr = attr?;
        if attr.key.as_ref() == b"type" {
            let value = attr.decode_and_unescape_value(decoder)?;
            return Ok(value.as_ref() == "vtkMultiBlockDataSet");
        }
    }
    Ok(false)
}

fn parse_block_attrs(
    tag: &BytesStart<'_>,
    decoder: quick_xml::encoding::Decoder,
) -> Result<(usize, Option<String>), MultiblockError> {
    let mut idx = None;
    let mut name = None;
    for attr in tag.attributes() {
        let attr = attr?;
        match attr.key.as_ref() {
            b"index" => {
                let s = attr.decode_and_unescape_value(decoder)?;
                idx = s.parse::<usize>().ok();
            }
            b"name" => {
                name = Some(attr.decode_and_unescape_value(decoder)?.into_owned());
            }
            _ => {}
        }
    }
    let idx = idx.ok_or_else(|| MultiblockError::Unsupported("missing or invalid index".into()))?;
    Ok((idx, name))
}

fn parse_dataset_attrs(
    tag: &BytesStart<'_>,
    decoder: quick_xml::encoding::Decoder,
) -> Result<(usize, Option<String>, String), MultiblockError> {
    let mut idx = None;
    let mut name = None;
    let mut file = None;
    for attr in tag.attributes() {
        let attr = attr?;
        match attr.key.as_ref() {
            b"index" => {
                let s = attr.decode_and_unescape_value(decoder)?;
                idx = s.parse::<usize>().ok();
            }
            b"name" => {
                name = Some(attr.decode_and_unescape_value(decoder)?.into_owned());
            }
            b"file" => {
                file = Some(attr.decode_and_unescape_value(decoder)?.into_owned());
            }
            _ => {}
        }
    }
    let idx = idx.ok_or_else(|| MultiblockError::Unsupported("missing or invalid index".into()))?;
    let file = file.ok_or_else(|| MultiblockError::Unsupported("DataSet has no file".into()))?;
    Ok((idx, name, file))
}

fn file_fingerprint(path: &Path) -> Result<(u64, u128), MultiblockError> {
    let meta = fs::metadata(path).map_err(|source| MultiblockError::Io {
        path: path.into(),
        source,
    })?;
    let mtime_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    Ok((meta.len(), mtime_nanos))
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

    /// Budget-admitted and cancellable manifest discovery.
    /// Reserves `peak_memory` before opening the manifest and holds the lease with the catalog.
    pub fn open_admitted(
        path: impl AsRef<Path>,
        budget: &Budget,
        peak_memory: u64,
        cancellation: &CancellationToken,
    ) -> Result<AdmittedMultiblockCatalog, MultiblockError> {
        check_cancel(cancellation)?;
        let lease = budget.try_reserve(Resources {
            memory: peak_memory,
            disk: 0,
            ..Resources::default()
        })?;
        let catalog = Self::open_cancellable(path, cancellation)?;
        Ok(AdmittedMultiblockCatalog {
            catalog,
            _lease: lease,
        })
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
        let base = fs::canonicalize(base).map_err(|source| MultiblockError::Io {
            path: base.into(),
            source,
        })?;
        let mut counted = CountingReader {
            inner: file,
            bytes: 0,
            cancellation: Some(cancellation),
            observer: None,
        };
        let mut reader = Reader::from_reader(BufReader::with_capacity(
            MANIFEST_READER_BUFFER_BYTES,
            &mut counted,
        ));
        let mut buf = Vec::with_capacity(256);
        let mut hierarchy: Vec<usize> = Vec::new();
        let mut elements: Vec<ElementKind> = Vec::new();
        let mut sibling_stack: Vec<HashSet<usize>> = vec![HashSet::new()];
        let mut node_stack: Vec<usize> = vec![0];
        let mut nodes: Vec<TreeNode> = vec![TreeNode {
            indices: Vec::new(),
            name: None,
            leaf_index: None,
            children: Vec::new(),
            subtree_leaf_count: 0,
        }];
        let mut node_by_path: HashMap<Vec<usize>, usize> = HashMap::new();
        node_by_path.insert(Vec::new(), 0);
        let mut leaf_by_path: HashMap<Vec<usize>, usize> = HashMap::new();
        let mut blocks = Vec::new();
        let mut root_seen = false;
        let mut dataset_seen = false;
        let mut event_counter = 0usize;

        loop {
            buf.clear();
            event_counter += 1;
            if event_counter & 63 == 0 {
                check_cancel(cancellation)?;
            }
            let event = reader.read_event_into(&mut buf);
            if event.is_err() {
                check_cancel(cancellation)?;
            }
            let event = event?;
            let is_empty = matches!(&event, Event::Empty(_));
            match event {
                Event::Start(tag) | Event::Empty(tag) => {
                    let tag_name = tag.name();
                    let raw = tag_name.as_ref();
                    let parent = elements.last().copied();
                    match (parent, raw) {
                        (None, b"VTKFile") if !root_seen => {
                            if is_empty {
                                return Err(MultiblockError::Unsupported("empty VTKFile".into()));
                            }
                            root_seen = true;
                            if !parse_vtkfile_type(&tag, reader.decoder())? {
                                return Err(MultiblockError::Unsupported(
                                    "expected vtkMultiBlockDataSet".into(),
                                ));
                            }
                            elements.push(ElementKind::VtkFile);
                        }
                        (Some(ElementKind::VtkFile), b"vtkMultiBlockDataSet")
                            if !dataset_seen && !is_empty =>
                        {
                            dataset_seen = true;
                            elements.push(ElementKind::MultiBlock);
                        }
                        (Some(ElementKind::MultiBlock | ElementKind::Block), b"Block") => {
                            let (idx, name) = parse_block_attrs(&tag, reader.decoder())?;
                            if hierarchy.len() + 1 > 64
                                || !sibling_stack.last_mut().unwrap().insert(idx)
                            {
                                return Err(MultiblockError::Unsupported(
                                    "duplicate index or excessive nesting".into(),
                                ));
                            }
                            let mut path_vec = Vec::with_capacity(hierarchy.len() + 1);
                            path_vec.extend_from_slice(&hierarchy);
                            path_vec.push(idx);
                            let node_id = nodes.len();
                            let parent_node = *node_stack.last().unwrap();
                            nodes[parent_node].children.push(node_id);
                            node_by_path.insert(path_vec.clone(), node_id);
                            nodes.push(TreeNode {
                                indices: path_vec,
                                name,
                                leaf_index: None,
                                children: Vec::new(),
                                subtree_leaf_count: 0,
                            });
                            if !is_empty {
                                hierarchy.push(idx);
                                elements.push(ElementKind::Block);
                                sibling_stack.push(HashSet::new());
                                node_stack.push(node_id);
                            }
                        }
                        (Some(ElementKind::MultiBlock | ElementKind::Block), b"DataSet") => {
                            if !is_empty {
                                return Err(MultiblockError::Unsupported(
                                    "DataSet must be self-closing".into(),
                                ));
                            }
                            let (idx, name, file) = parse_dataset_attrs(&tag, reader.decoder())?;
                            if !sibling_stack.last_mut().unwrap().insert(idx) {
                                return Err(MultiblockError::Unsupported("duplicate index".into()));
                            }
                            validate_relative_vtu_path(&file, blocks.len())?;
                            let mut path_vec = Vec::with_capacity(hierarchy.len() + 1);
                            path_vec.extend_from_slice(&hierarchy);
                            path_vec.push(idx);
                            let leaf_idx = blocks.len();
                            let node_id = nodes.len();
                            let parent_node = *node_stack.last().unwrap();
                            nodes[parent_node].children.push(node_id);
                            for &ancestor in &node_stack {
                                nodes[ancestor].subtree_leaf_count += 1;
                            }
                            node_by_path.insert(path_vec.clone(), node_id);
                            leaf_by_path.insert(path_vec.clone(), leaf_idx);
                            nodes.push(TreeNode {
                                indices: path_vec.clone(),
                                name: name.clone(),
                                leaf_index: Some(leaf_idx),
                                children: Vec::new(),
                                subtree_leaf_count: 1,
                            });
                            blocks.push(BlockEntry {
                                indices: path_vec,
                                name,
                                file,
                            });
                        }
                        _ => {
                            let name = reader.decoder().decode(raw)?.into_owned();
                            return Err(MultiblockError::Unsupported(format!("unexpected {name}")));
                        }
                    }
                }
                Event::End(tag) => {
                    let raw = tag.name();
                    let expected = match raw.as_ref() {
                        b"VTKFile" => Some(ElementKind::VtkFile),
                        b"vtkMultiBlockDataSet" => Some(ElementKind::MultiBlock),
                        b"Block" => Some(ElementKind::Block),
                        _ => None,
                    };
                    if expected.is_none() || elements.pop() != expected {
                        let name = reader.decoder().decode(raw.as_ref())?.into_owned();
                        return Err(MultiblockError::Unsupported(format!(
                            "unexpected closing {name}"
                        )));
                    }
                    if expected == Some(ElementKind::Block) {
                        hierarchy.pop();
                        sibling_stack.pop();
                        node_stack.pop();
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
            nodes,
            node_by_path,
            leaf_by_path,
        })
    }

    /// Write a disposable, versioned binary index for this catalog alongside the manifest
    /// (without touching the original manifest). Uses atomic temp-file + rename.
    pub fn write_disposable_index(
        &self,
        manifest_path: impl AsRef<Path>,
        index_path: impl AsRef<Path>,
    ) -> Result<u64, MultiblockError> {
        self.write_disposable_index_with_version(
            manifest_path,
            index_path,
            DISPOSABLE_INDEX_VERSION,
        )
    }

    pub fn write_disposable_index_with_version(
        &self,
        manifest_path: impl AsRef<Path>,
        index_path: impl AsRef<Path>,
        version: u32,
    ) -> Result<u64, MultiblockError> {
        let manifest_path = manifest_path.as_ref();
        let index_path = index_path.as_ref();
        let (src_len, src_mtime) = file_fingerprint(manifest_path)?;

        let tmp_path = index_path.with_extension(format!(
            "tmp-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let write_result = (|| -> std::io::Result<u64> {
            let file = File::create(&tmp_path)?;
            let mut w = BufWriter::with_capacity(256 * 1024, file);
            w.write_all(INDEX_MAGIC)?;
            w.write_all(&version.to_le_bytes())?;
            w.write_all(&src_len.to_le_bytes())?;
            w.write_all(&src_mtime.to_le_bytes())?;
            w.write_all(&(self.blocks.len() as u64).to_le_bytes())?;
            w.write_all(&(self.nodes.len() as u64).to_le_bytes())?;
            for block in &self.blocks {
                w.write_all(&(block.indices.len() as u32).to_le_bytes())?;
                for &idx in &block.indices {
                    w.write_all(&(idx as u64).to_le_bytes())?;
                }
                match &block.name {
                    Some(name) => {
                        w.write_all(&[1u8])?;
                        w.write_all(&(name.len() as u32).to_le_bytes())?;
                        w.write_all(name.as_bytes())?;
                    }
                    None => w.write_all(&[0u8])?,
                }
                w.write_all(&(block.file.len() as u32).to_le_bytes())?;
                w.write_all(block.file.as_bytes())?;
            }
            for node in &self.nodes {
                w.write_all(&(node.indices.len() as u32).to_le_bytes())?;
                for &idx in &node.indices {
                    w.write_all(&(idx as u64).to_le_bytes())?;
                }
                match &node.name {
                    Some(name) => {
                        w.write_all(&[1u8])?;
                        w.write_all(&(name.len() as u32).to_le_bytes())?;
                        w.write_all(name.as_bytes())?;
                    }
                    None => w.write_all(&[0u8])?,
                }
                match node.leaf_index {
                    Some(li) => {
                        w.write_all(&[1u8])?;
                        w.write_all(&(li as u64).to_le_bytes())?;
                    }
                    None => w.write_all(&[0u8])?,
                }
                w.write_all(&(node.subtree_leaf_count as u64).to_le_bytes())?;
                w.write_all(&(node.children.len() as u32).to_le_bytes())?;
                for &child in &node.children {
                    w.write_all(&(child as u64).to_le_bytes())?;
                }
            }
            w.flush()?;
            let inner = w.into_inner().map_err(|e| e.into_error())?;
            Ok(inner.metadata()?.len())
        })();

        match write_result {
            Ok(bytes) => {
                fs::rename(&tmp_path, index_path).map_err(|source| {
                    let _ = fs::remove_file(&tmp_path);
                    MultiblockError::Io {
                        path: index_path.into(),
                        source,
                    }
                })?;
                Ok(bytes)
            }
            Err(source) => {
                let _ = fs::remove_file(&tmp_path);
                Err(MultiblockError::Io {
                    path: index_path.into(),
                    source,
                })
            }
        }
    }

    /// Open using a disposable binary index if its format version and source fingerprint match;
    /// otherwise fall back to parsing the original XML manifest without mutating the source.
    pub fn open_with_disposable_index(
        manifest_path: impl AsRef<Path>,
        index_path: impl AsRef<Path>,
        expected_version: u32,
        cancellation: &CancellationToken,
    ) -> Result<(Self, IndexOpenStats), MultiblockError> {
        let manifest_path = manifest_path.as_ref();
        let index_path = index_path.as_ref();
        check_cancel(cancellation)?;
        if let Ok(Some((catalog, bytes))) = Self::try_load_disposable_index(
            manifest_path,
            index_path,
            expected_version,
            cancellation,
        ) {
            return Ok((
                catalog,
                IndexOpenStats {
                    used_cache: true,
                    index_bytes_read: bytes,
                },
            ));
        }
        let catalog = Self::open_cancellable(manifest_path, cancellation)?;
        Ok((
            catalog,
            IndexOpenStats {
                used_cache: false,
                index_bytes_read: 0,
            },
        ))
    }

    fn try_load_disposable_index(
        manifest_path: &Path,
        index_path: &Path,
        expected_version: u32,
        cancellation: &CancellationToken,
    ) -> Result<Option<(Self, u64)>, MultiblockError> {
        let (src_len, src_mtime) = file_fingerprint(manifest_path)?;
        let Ok(file) = File::open(index_path) else {
            return Ok(None);
        };
        let base = manifest_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let base = fs::canonicalize(base).map_err(|source| MultiblockError::Io {
            path: base.into(),
            source,
        })?;
        let mut counted = CountingReader {
            inner: file,
            bytes: 0,
            cancellation: Some(cancellation),
            observer: None,
        };
        let mut r = BufReader::with_capacity(MANIFEST_READER_BUFFER_BYTES, &mut counted);

        let mut magic = [0u8; 8];
        if r.read_exact(&mut magic).is_err() || &magic != INDEX_MAGIC {
            return Ok(None);
        }
        let Some(version) = read_u32_le(&mut r) else {
            return Ok(None);
        };
        if version != expected_version {
            return Ok(None);
        }
        let (Some(idx_len), Some(idx_mtime)) = (read_u64_le(&mut r), read_u128_le(&mut r)) else {
            return Ok(None);
        };
        if idx_len != src_len || idx_mtime != src_mtime {
            return Ok(None);
        }
        let (Some(block_count), Some(node_count)) = (read_u64_le(&mut r), read_u64_le(&mut r))
        else {
            return Ok(None);
        };
        let block_count = usize::try_from(block_count).unwrap_or(0);
        let node_count = usize::try_from(node_count).unwrap_or(0);
        let mut blocks = Vec::with_capacity(block_count);
        let mut leaf_by_path = HashMap::with_capacity(block_count);
        for leaf_idx in 0..block_count {
            if leaf_idx & 255 == 0 {
                check_cancel(cancellation)?;
            }
            let Some(indices) = read_indices(&mut r) else {
                return Ok(None);
            };
            let Some(name) = read_opt_string(&mut r) else {
                return Ok(None);
            };
            let Some(file) = read_string(&mut r) else {
                return Ok(None);
            };
            if validate_relative_vtu_path(&file, leaf_idx).is_err() {
                return Ok(None);
            }
            leaf_by_path.insert(indices.clone(), leaf_idx);
            blocks.push(BlockEntry {
                indices,
                name,
                file,
            });
        }
        let mut nodes = Vec::with_capacity(node_count);
        let mut node_by_path = HashMap::with_capacity(node_count);
        for node_id in 0..node_count {
            if node_id & 255 == 0 {
                check_cancel(cancellation)?;
            }
            let Some(indices) = read_indices(&mut r) else {
                return Ok(None);
            };
            let Some(name) = read_opt_string(&mut r) else {
                return Ok(None);
            };
            let Some(leaf_index) = read_opt_usize(&mut r) else {
                return Ok(None);
            };
            let Some(subtree_leaf_count) =
                read_u64_le(&mut r).and_then(|v| usize::try_from(v).ok())
            else {
                return Ok(None);
            };
            let Some(children) = read_indices(&mut r) else {
                return Ok(None);
            };
            node_by_path.insert(indices.clone(), node_id);
            nodes.push(TreeNode {
                indices,
                name,
                leaf_index,
                children,
                subtree_leaf_count,
            });
        }
        drop(r);
        let bytes = counted.bytes;
        Ok(Some((
            Self {
                base,
                blocks,
                manifest_bytes_read: 0,
                generation: None,
                nodes,
                node_by_path,
                leaf_by_path,
            },
            bytes,
        )))
    }

    /// Total number of nodes (root + groups + leaves) in the indexed hierarchy.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Number of direct children under the root element.
    pub fn root_child_count(&self) -> usize {
        self.nodes.first().map_or(0, |root| root.children.len())
    }

    /// Number of direct children of the block at `parent_indices` (`&[]` for root).
    pub fn children_count(&self, parent_indices: &[usize]) -> Option<usize> {
        let &node_id = self.node_by_path.get(parent_indices)?;
        Some(self.nodes[node_id].children.len())
    }

    /// O(page_size) lazy paged expansion of direct children under `parent_indices` (`&[]` for root).
    pub fn children_page(
        &self,
        parent_indices: &[usize],
        offset: usize,
        limit: usize,
    ) -> Option<CatalogPage<TreeChild>> {
        let &node_id = self.node_by_path.get(parent_indices)?;
        let children = &self.nodes[node_id].children;
        let total = children.len();
        let start = offset.min(total);
        let end = start.saturating_add(limit).min(total);
        let mut items = Vec::with_capacity(end - start);
        for &child_id in &children[start..end] {
            let child = &self.nodes[child_id];
            items.push(TreeChild {
                indices: child.indices.clone(),
                name: child.name.clone(),
                is_leaf: child.leaf_index.is_some(),
                child_count: child.children.len(),
                subtree_leaf_count: child.subtree_leaf_count,
                file: child.leaf_index.map(|i| self.blocks[i].file.clone()),
            });
        }
        Some(CatalogPage {
            total,
            offset: start,
            items,
        })
    }

    /// O(1) indexed lookup of a leaf entry by its full index path.
    pub fn lookup_block(&self, indices: &[usize]) -> Option<&BlockEntry> {
        let &leaf_idx = self.leaf_by_path.get(indices)?;
        self.blocks.get(leaf_idx)
    }

    /// Explicit unindexed O(N) linear scan baseline for matched benchmark comparisons.
    pub fn lookup_block_linear(&self, indices: &[usize]) -> Option<&BlockEntry> {
        self.blocks.iter().find(|block| block.indices == indices)
    }

    /// Bounded paged leaf search by exact index path (e.g. "159/999" or "159,999"),
    /// block-group prefix (e.g. "159"), or case-insensitive name/file substring.
    pub fn search_leaves_page(
        &self,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> CatalogPage<usize> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            let total = self.blocks.len();
            let start = offset.min(total);
            let end = start.saturating_add(limit).min(total);
            return CatalogPage {
                total,
                offset: start,
                items: (start..end).collect(),
            };
        }

        // Fast O(1) exact index-path or subtree lookup when query parses as numeric path segments.
        if let Some(path) = parse_index_query(trimmed) {
            if let Some(&leaf_idx) = self.leaf_by_path.get(&path) {
                let items = if offset == 0 && limit > 0 {
                    vec![leaf_idx]
                } else {
                    Vec::new()
                };
                return CatalogPage {
                    total: 1,
                    offset: offset.min(1),
                    items,
                };
            }
            if let Some(&node_id) = self.node_by_path.get(&path) {
                let total = self.nodes[node_id].subtree_leaf_count;
                let mut items = Vec::with_capacity(limit.min(total));
                let mut skipped = 0usize;
                self.collect_subtree_leaves(node_id, offset, limit, &mut skipped, &mut items);
                return CatalogPage {
                    total,
                    offset: offset.min(total),
                    items,
                };
            }
        }

        let needle = trimmed.to_ascii_lowercase();
        let mut total = 0usize;
        let mut items = Vec::with_capacity(limit.min(64));
        for (idx, block) in self.blocks.iter().enumerate() {
            let matched = block
                .name
                .as_deref()
                .is_some_and(|n| n.to_ascii_lowercase().contains(&needle))
                || block.file.to_ascii_lowercase().contains(&needle);
            if matched {
                if total >= offset && items.len() < limit {
                    items.push(idx);
                }
                total += 1;
            }
        }
        CatalogPage {
            total,
            offset: offset.min(total),
            items,
        }
    }

    fn collect_subtree_leaves(
        &self,
        node_id: usize,
        offset: usize,
        limit: usize,
        skipped: &mut usize,
        out: &mut Vec<usize>,
    ) {
        if out.len() >= limit {
            return;
        }
        let node = &self.nodes[node_id];
        if *skipped + node.subtree_leaf_count <= offset {
            *skipped += node.subtree_leaf_count;
            return;
        }
        if let Some(leaf_idx) = node.leaf_index {
            if *skipped < offset {
                *skipped += 1;
            } else {
                out.push(leaf_idx);
            }
            return;
        }
        for &child in &node.children {
            self.collect_subtree_leaves(child, offset, limit, skipped, out);
            if out.len() >= limit {
                return;
            }
        }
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

    /// Opens a single selected VTU leaf using the O(1) index. No other leaf is visited.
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

    /// Budget-admitted and cancellable selected-leaf read.
    pub fn read_block_admitted(
        &self,
        indices: &[usize],
        generation: u64,
        projection: Option<&[(Association, String)]>,
        budget: &Budget,
        peak: Resources,
        cancellation: &CancellationToken,
    ) -> Result<AdmittedBlock, MultiblockError> {
        check_cancel(cancellation)?;
        let lease = budget.try_reserve(peak)?;
        let selected =
            self.read_block_cancellable_with_stats(indices, generation, projection, cancellation)?;
        Ok(AdmittedBlock {
            selected,
            _lease: lease,
        })
    }

    /// Like [`Self::read_block_cancellable_with_stats`], but publishes the running source byte
    /// total to `progress` after every read so another thread can confirm the decode is active
    /// before it cancels. Dropping the result on cancellation closes the source file.
    pub fn read_block_observed(
        &self,
        indices: &[usize],
        generation: u64,
        projection: Option<&[(Association, String)]>,
        cancellation: &CancellationToken,
        progress: &AtomicU64,
    ) -> Result<SelectedBlock, MultiblockError> {
        check_cancel(cancellation)?;
        let entry = self
            .lookup_block(indices)
            .ok_or_else(|| MultiblockError::MissingBlock(indices.into()))?;
        self.decode_entry_observed(entry, generation, projection, cancellation, Some(progress))
    }

    /// Cheap composite preview: per-block point counts and exact merged bounds from streaming
    /// scans, retaining no point arrays. Reserves one scan buffer per call from `budget`.
    pub fn composite_preview(
        &self,
        budget: &Budget,
        cancellation: &CancellationToken,
    ) -> Result<CompositePreview, MultiblockError> {
        let mut preview = CompositePreview::default();
        for entry in &self.blocks {
            check_cancel(cancellation)?;
            let path = self.block_path(entry)?;
            let (catalog, bounds) =
                catalog_vtu_ascii_with_bounds_admitted(&path, budget, cancellation).map_err(
                    |error| match error {
                        BoundsError::Cancelled => MultiblockError::Cancelled,
                        BoundsError::Resource(error) => MultiblockError::Resource(error),
                        other => MultiblockError::Unsupported(other.to_string()),
                    },
                )?;
            preview.blocks += 1;
            preview.points += catalog.number_of_points as u64;
            preview.bounds = merge_bounds(preview.bounds, bounds);
        }
        Ok(preview)
    }

    /// Simultaneous composite assembly: decodes every leaf and holds all of them. The whole
    /// estimate (`estimated_bytes_per_block` per leaf) is reserved from `budget` first, so an
    /// oversize composite is refused before any file is opened. Cancellation stops between and
    /// inside block reads and drops everything decoded so far.
    pub fn assemble_composite(
        &self,
        generation: u64,
        estimated_bytes_per_block: u64,
        budget: &Budget,
        cancellation: &CancellationToken,
    ) -> Result<AssembledComposite, MultiblockError> {
        check_cancel(cancellation)?;
        let total = estimated_bytes_per_block.saturating_mul(self.blocks.len() as u64);
        let lease = budget.try_reserve(Resources {
            memory: total,
            disk: 0,
            ..Resources::default()
        })?;
        let mut datasets = Vec::with_capacity(self.blocks.len());
        let (mut points, mut bytes_read, mut bounds) = (0u64, 0u64, None);
        for entry in &self.blocks {
            check_cancel(cancellation)?;
            let selected = self.decode_entry(entry, generation, None, cancellation)?;
            points += selected.dataset.points.len() as u64;
            bytes_read += selected.bytes_read;
            bounds = merge_bounds(bounds, selected.dataset.bounds());
            datasets.push(selected.dataset);
        }
        Ok(AssembledComposite {
            datasets,
            points,
            bytes_read,
            bounds,
            _lease: lease,
        })
    }

    fn block_path(&self, entry: &BlockEntry) -> Result<PathBuf, MultiblockError> {
        let path = self.base.join(&entry.file);
        let path =
            fs::canonicalize(&path).map_err(|source| MultiblockError::Io { path, source })?;
        if !path.starts_with(&self.base) {
            return Err(MultiblockError::Unsupported(
                "block escapes manifest directory".into(),
            ));
        }
        Ok(path)
    }

    /// Matched unindexed linear-scan leaf read for B02 A/B benchmarking.
    pub fn read_block_unindexed_with_stats(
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
        self.decode_entry(entry, generation, projection, cancellation)
    }

    fn read_block_cancellable_with_stats(
        &self,
        indices: &[usize],
        generation: u64,
        projection: Option<&[(Association, String)]>,
        cancellation: &CancellationToken,
    ) -> Result<SelectedBlock, MultiblockError> {
        check_cancel(cancellation)?;
        let entry = self
            .lookup_block(indices)
            .ok_or_else(|| MultiblockError::MissingBlock(indices.into()))?;
        self.decode_entry(entry, generation, projection, cancellation)
    }

    fn decode_entry(
        &self,
        entry: &BlockEntry,
        generation: u64,
        projection: Option<&[(Association, String)]>,
        cancellation: &CancellationToken,
    ) -> Result<SelectedBlock, MultiblockError> {
        self.decode_entry_observed(entry, generation, projection, cancellation, None)
    }

    fn decode_entry_observed(
        &self,
        entry: &BlockEntry,
        generation: u64,
        projection: Option<&[(Association, String)]>,
        cancellation: &CancellationToken,
        observer: Option<&AtomicU64>,
    ) -> Result<SelectedBlock, MultiblockError> {
        let path = self.base.join(&entry.file);
        let path =
            fs::canonicalize(&path).map_err(|source| MultiblockError::Io { path, source })?;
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
            observer,
        };
        let result = with_parse_cancellation(cancellation, || {
            read_vtu_ascii_projected_reader(BufReader::new(&mut counted), generation, projection)
        });
        check_cancel(cancellation)?;
        let dataset = result?;
        Ok(SelectedBlock {
            dataset,
            bytes_read: counted.bytes,
            files_opened: 1,
        })
    }
}

fn parse_index_query(query: &str) -> Option<Vec<usize>> {
    let cleaned = query.trim_matches(|c| c == '[' || c == ']');
    let mut parts = Vec::new();
    for segment in
        cleaned.split(|c: char| c == '/' || c == ',' || c == ':' || c.is_ascii_whitespace())
    {
        if segment.is_empty() {
            continue;
        }
        parts.push(segment.parse::<usize>().ok()?);
    }
    if parts.is_empty() { None } else { Some(parts) }
}

fn read_u32_le<R: Read>(r: &mut R) -> Option<u32> {
    let mut buf = [0u8; 4];
    r.read_exact(&mut buf).ok()?;
    Some(u32::from_le_bytes(buf))
}

fn read_u64_le<R: Read>(r: &mut R) -> Option<u64> {
    let mut buf = [0u8; 8];
    r.read_exact(&mut buf).ok()?;
    Some(u64::from_le_bytes(buf))
}

fn read_u128_le<R: Read>(r: &mut R) -> Option<u128> {
    let mut buf = [0u8; 16];
    r.read_exact(&mut buf).ok()?;
    Some(u128::from_le_bytes(buf))
}

fn read_indices<R: Read>(r: &mut R) -> Option<Vec<usize>> {
    let len = read_u32_le(r)? as usize;
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        out.push(usize::try_from(read_u64_le(r)?).ok()?);
    }
    Some(out)
}

fn read_string<R: Read>(r: &mut R) -> Option<String> {
    let len = read_u32_le(r)? as usize;
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf).ok()?;
    String::from_utf8(buf).ok()
}

fn read_opt_string<R: Read>(r: &mut R) -> Option<Option<String>> {
    let mut tag = [0u8; 1];
    r.read_exact(&mut tag).ok()?;
    match tag[0] {
        0 => Some(None),
        1 => Some(Some(read_string(r)?)),
        _ => None,
    }
}

fn read_opt_usize<R: Read>(r: &mut R) -> Option<Option<usize>> {
    let mut tag = [0u8; 1];
    r.read_exact(&mut tag).ok()?;
    match tag[0] {
        0 => Some(None),
        1 => Some(Some(usize::try_from(read_u64_le(r)?).ok()?)),
        _ => None,
    }
}

/// Remove a disposable index file (for rollback or version invalidation) without touching sources.
pub fn remove_disposable_index(index_path: impl AsRef<Path>) -> std::io::Result<()> {
    match fs::remove_file(index_path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Open a manifest and verify its Seekable index file size without reading all entries.
pub fn inspect_disposable_index_header(
    index_path: impl AsRef<Path>,
) -> std::io::Result<Option<(u32, u64, u64)>> {
    let mut file = match File::open(index_path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    file.seek(SeekFrom::Start(0))?;
    let mut magic = [0u8; 8];
    if file.read_exact(&mut magic).is_err() || &magic != INDEX_MAGIC {
        return Ok(None);
    }
    let Some(version) = read_u32_le(&mut file) else {
        return Ok(None);
    };
    let Some(src_len) = read_u64_le(&mut file) else {
        return Ok(None);
    };
    let Some(_src_mtime) = read_u128_le(&mut file) else {
        return Ok(None);
    };
    let Some(blocks) = read_u64_le(&mut file) else {
        return Ok(None);
    };
    Ok(Some((version, src_len, blocks)))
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
