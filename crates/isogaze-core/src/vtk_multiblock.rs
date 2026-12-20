//! Selective, indexed reader for local VTK XML multiblock manifests containing VTU leaves.
use crate::{
    Association, Dataset,
    graph::CancellationToken,
    multiblock_cache,
    multiblock_index::{self, LEAF_BIT, LeafStore, TreeNode},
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
    io::{BufReader, Read},
    path::{Path, PathBuf},
    sync::atomic::AtomicU64,
    time::UNIX_EPOCH,
};
use thiserror::Error;

const MANIFEST_READER_BUFFER_BYTES: usize = 256 * 1024;
pub const DISPOSABLE_INDEX_VERSION: u32 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockEntry {
    pub indices: Vec<usize>,
    pub name: Option<String>,
    pub file: String,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersistentOpen {
    pub loaded: bool,
    pub written: bool,
    pub index_bytes: u64,
    pub index_path: Option<PathBuf>,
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
    leaves: LeafStore,
    pub manifest_bytes_read: u64,
    generation: Option<(SourceGeneration, u64)>,
    nodes: Vec<TreeNode>,
    node_by_path: HashMap<Vec<usize>, usize>,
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
            children: Vec::new(),
            subtree_leaf_count: 0,
            leaf_sorted: Vec::new(),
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
                            nodes[parent_node].children.push(node_id as u32);
                            node_by_path.insert(path_vec.clone(), node_id);
                            nodes.push(TreeNode {
                                indices: path_vec,
                                name,
                                children: Vec::new(),
                                subtree_leaf_count: 0,
                                leaf_sorted: Vec::new(),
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
                            if leaf_idx >= LEAF_BIT as usize {
                                return Err(MultiblockError::Unsupported("too many leaves".into()));
                            }
                            let parent_node = *node_stack.last().unwrap();
                            nodes[parent_node].children.push(LEAF_BIT | leaf_idx as u32);
                            for &ancestor in &node_stack {
                                nodes[ancestor].subtree_leaf_count += 1;
                            }
                            leaf_by_path.insert(path_vec.clone(), leaf_idx);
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
            leaves: LeafStore::Eager {
                blocks,
                by_path: leaf_by_path,
            },
            manifest_bytes_read: counted.bytes,
            generation: None,
            nodes,
            node_by_path,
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
        let fingerprint = file_fingerprint(manifest_path.as_ref())?;
        self.write_index_stamped(fingerprint, index_path.as_ref(), version, u64::MAX, None)
    }

    fn write_index_stamped(
        &self,
        fingerprint: (u64, u128),
        index_path: &Path,
        version: u32,
        max_bytes: u64,
        cancellation: Option<&CancellationToken>,
    ) -> Result<u64, MultiblockError> {
        let bytes = multiblock_index::encode(
            version,
            fingerprint,
            &self.nodes,
            &self.leaves,
            &self.node_by_path,
        )
        .ok_or_else(|| MultiblockError::Unsupported("catalog is too large to index".into()))?;
        if bytes.len() as u64 > max_bytes {
            return Err(MultiblockError::Unsupported(
                "index exceeds the cache size limit".into(),
            ));
        }
        if let Some(token) = cancellation {
            check_cancel(token)?;
        }
        let tmp_path = index_path.with_extension(format!(
            "tmp-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let result = fs::write(&tmp_path, &bytes).and_then(|()| fs::rename(&tmp_path, index_path));
        match result {
            Ok(()) => Ok(bytes.len() as u64),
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
    pub fn open_with_persistent_index(
        manifest_path: impl AsRef<Path>,
        cancellation: &CancellationToken,
    ) -> Result<(Self, PersistentOpen), MultiblockError> {
        let manifest_path = manifest_path.as_ref();
        check_cancel(cancellation)?;
        let mut outcome = PersistentOpen {
            loaded: false,
            written: false,
            index_bytes: 0,
            index_path: None,
        };
        let cancelled = || cancellation.is_cancelled();
        let Some(index_path) = multiblock_cache::index_path_for(manifest_path) else {
            return Ok((
                Self::open_cancellable(manifest_path, cancellation)?,
                outcome,
            ));
        };
        let Some(_guard) = multiblock_cache::lock_manifest(manifest_path, &cancelled) else {
            check_cancel(cancellation)?;
            return Ok((
                Self::open_cancellable(manifest_path, cancellation)?,
                outcome,
            ));
        };
        outcome.index_path = Some(index_path.clone());
        if let Ok(Some((catalog, bytes))) = Self::try_load_disposable_index(
            manifest_path,
            &index_path,
            DISPOSABLE_INDEX_VERSION,
            cancellation,
        ) {
            outcome.loaded = true;
            outcome.index_bytes = bytes;
            return Ok((catalog, outcome));
        }
        check_cancel(cancellation)?;
        let mut stable = None;
        let mut last = None;
        for _ in 0..2 {
            let before = file_fingerprint(manifest_path)?;
            let catalog = Self::open_cancellable(manifest_path, cancellation)?;
            check_cancel(cancellation)?;
            let after = file_fingerprint(manifest_path)?;
            if before == after {
                stable = Some((catalog, before));
                break;
            }
            last = Some(catalog);
        }
        let Some((catalog, stamp)) = stable else {
            let catalog = last.ok_or(MultiblockError::Cancelled)?;
            return Ok((catalog, outcome));
        };
        if let Some(dir) = index_path.parent()
            && multiblock_cache::prepare_dir(dir).is_ok()
            && multiblock_cache::may_replace(&index_path)
        {
            match catalog.write_index_stamped(
                stamp,
                &index_path,
                DISPOSABLE_INDEX_VERSION,
                multiblock_cache::MAX_CACHE_BYTES,
                Some(cancellation),
            ) {
                Ok(bytes) => {
                    outcome.written = true;
                    outcome.index_bytes = bytes;
                    multiblock_cache::prune(dir, &index_path);
                }
                Err(MultiblockError::Cancelled) => return Err(MultiblockError::Cancelled),
                Err(_) => {}
            }
        }
        Ok((catalog, outcome))
    }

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
        let fingerprint = file_fingerprint(manifest_path)?;
        let cancelled = || cancellation.is_cancelled();
        let buf = match multiblock_index::read_cancellable(index_path, &cancelled) {
            Ok(Some(buf)) => buf,
            Ok(None) => {
                check_cancel(cancellation)?;
                return Ok(None);
            }
            Err(_) => return Ok(None),
        };
        let bytes = buf.len() as u64;
        let base = manifest_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let base = fs::canonicalize(base).map_err(|source| MultiblockError::Io {
            path: base.into(),
            source,
        })?;
        let decoded = match multiblock_index::decode(buf, expected_version, fingerprint, &cancelled)
        {
            Ok(Some(decoded)) => decoded,
            Ok(None) => return Ok(None),
            Err(multiblock_index::Cancelled) => return Err(MultiblockError::Cancelled),
        };
        Ok(Some((
            Self {
                base,
                leaves: decoded.leaves,
                manifest_bytes_read: 0,
                generation: None,
                nodes: decoded.nodes,
                node_by_path: decoded.node_by_path,
            },
            bytes,
        )))
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len() + self.leaves.len()
    }

    pub fn block_count(&self) -> usize {
        self.leaves.len()
    }

    pub fn block(&self, i: usize) -> Option<BlockEntry> {
        self.leaves.entry(i, &self.nodes)
    }

    pub fn blocks(&self) -> impl Iterator<Item = BlockEntry> + '_ {
        (0..self.leaves.len()).filter_map(|i| self.block(i))
    }

    /// Number of direct children under the root element.
    pub fn root_child_count(&self) -> usize {
        self.nodes.first().map_or(0, |root| root.children.len())
    }

    /// Number of direct children of the block at `parent_indices` (`&[]` for root).
    pub fn children_count(&self, parent_indices: &[usize]) -> Option<usize> {
        match self.node_by_path.get(parent_indices) {
            Some(&node_id) => Some(self.nodes[node_id].children.len()),
            None => self.find_leaf(parent_indices).map(|_| 0),
        }
    }

    fn find_leaf(&self, indices: &[usize]) -> Option<usize> {
        self.leaves.find(indices, &self.nodes, &self.node_by_path)
    }

    /// O(page_size) lazy paged expansion of direct children under `parent_indices` (`&[]` for root).
    pub fn children_page(
        &self,
        parent_indices: &[usize],
        offset: usize,
        limit: usize,
    ) -> Option<CatalogPage<TreeChild>> {
        let Some(&node_id) = self.node_by_path.get(parent_indices) else {
            return self.find_leaf(parent_indices).map(|_| CatalogPage {
                total: 0,
                offset: 0,
                items: Vec::new(),
            });
        };
        let children = &self.nodes[node_id].children;
        let total = children.len();
        let start = offset.min(total);
        let end = start.saturating_add(limit).min(total);
        let mut items = Vec::with_capacity(end - start);
        for &child in &children[start..end] {
            if child & LEAF_BIT != 0 {
                let entry = self.block((child & !LEAF_BIT) as usize)?;
                items.push(TreeChild {
                    indices: entry.indices,
                    name: entry.name,
                    is_leaf: true,
                    child_count: 0,
                    subtree_leaf_count: 1,
                    file: Some(entry.file),
                });
            } else {
                let group = &self.nodes[child as usize];
                items.push(TreeChild {
                    indices: group.indices.clone(),
                    name: group.name.clone(),
                    is_leaf: false,
                    child_count: group.children.len(),
                    subtree_leaf_count: group.subtree_leaf_count,
                    file: None,
                });
            }
        }
        Some(CatalogPage {
            total,
            offset: start,
            items,
        })
    }

    pub fn lookup_block(&self, indices: &[usize]) -> Option<BlockEntry> {
        self.block(self.find_leaf(indices)?)
    }

    /// Explicit unindexed O(N) linear scan baseline for matched benchmark comparisons.
    pub fn lookup_block_linear(&self, indices: &[usize]) -> Option<BlockEntry> {
        self.block(self.leaves.find_linear(indices, &self.nodes)?)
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
            let total = self.leaves.len();
            let start = offset.min(total);
            let end = start.saturating_add(limit).min(total);
            return CatalogPage {
                total,
                offset: start,
                items: (start..end).collect(),
            };
        }

        if let Some(path) = parse_index_query(trimmed) {
            if let Some(leaf_idx) = self.find_leaf(&path) {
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
        for idx in 0..self.leaves.len() {
            let Some((name, file)) = self.leaves.text(idx) else {
                continue;
            };
            let matched = name.is_some_and(|n| n.to_ascii_lowercase().contains(&needle))
                || file.to_ascii_lowercase().contains(&needle);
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
        for &child in &node.children {
            if child & LEAF_BIT != 0 {
                if *skipped < offset {
                    *skipped += 1;
                } else {
                    out.push((child & !LEAF_BIT) as usize);
                }
            } else {
                self.collect_subtree_leaves(child as usize, offset, limit, skipped, out);
            }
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
        self.decode_entry_observed(&entry, generation, projection, cancellation, Some(progress))
    }

    /// Cheap composite preview: per-block point counts and exact merged bounds from streaming
    /// scans, retaining no point arrays. Reserves one scan buffer per call from `budget`.
    pub fn composite_preview(
        &self,
        budget: &Budget,
        cancellation: &CancellationToken,
    ) -> Result<CompositePreview, MultiblockError> {
        let mut preview = CompositePreview::default();
        for entry in self.blocks() {
            check_cancel(cancellation)?;
            let path = self.block_path(&entry)?;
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
        let total = estimated_bytes_per_block.saturating_mul(self.leaves.len() as u64);
        let lease = budget.try_reserve(Resources {
            memory: total,
            disk: 0,
            ..Resources::default()
        })?;
        let mut datasets = Vec::with_capacity(self.leaves.len());
        let (mut points, mut bytes_read, mut bounds) = (0u64, 0u64, None);
        for entry in self.blocks() {
            check_cancel(cancellation)?;
            let selected = self.decode_entry(&entry, generation, None, cancellation)?;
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
        let entry = self.unindexed_entry(indices, cancellation)?;
        self.decode_entry(&entry, generation, projection, cancellation)
    }

    fn unindexed_entry(
        &self,
        indices: &[usize],
        cancellation: &CancellationToken,
    ) -> Result<BlockEntry, MultiblockError> {
        for id in 0..self.leaves.len() {
            if id % 4096 == 0 {
                check_cancel(cancellation)?;
            }
            if self.leaves.find_linear_at(id, indices, &self.nodes) {
                return self
                    .block(id)
                    .ok_or_else(|| MultiblockError::MissingBlock(indices.into()));
            }
        }
        Err(MultiblockError::MissingBlock(indices.into()))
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
        self.decode_entry(&entry, generation, projection, cancellation)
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

/// Remove a disposable index file (for rollback or version invalidation) without touching sources.
pub fn remove_disposable_index(index_path: impl AsRef<Path>) -> std::io::Result<()> {
    match fs::remove_file(index_path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

pub fn inspect_disposable_index_header(
    index_path: impl AsRef<Path>,
) -> std::io::Result<Option<(u32, u64, u64)>> {
    let mut file = match File::open(index_path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut header = [0u8; 60];
    if file.read_exact(&mut header).is_err() {
        return Ok(None);
    }
    Ok(multiblock_index::peek_header(&header)
        .map(|(version, len, leaves, _)| (version, len, leaves)))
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
