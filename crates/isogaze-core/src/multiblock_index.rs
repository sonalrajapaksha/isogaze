use crate::vtk_multiblock::BlockEntry;
use std::collections::HashMap;

pub(crate) const LEAF_BIT: u32 = 1 << 31;
pub(crate) const INDEX_MAGIC: &[u8; 8] = b"IGMBIDX2";
const NO_NAME: u32 = u32::MAX;
const RECORD: usize = 32;
const HEADER: usize = 8 + 4 + 8 + 16 + 8 + 8 + 8;
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TreeNode {
    pub indices: Vec<usize>,
    pub name: Option<String>,
    pub children: Vec<u32>,
    pub subtree_leaf_count: usize,
    pub leaf_sorted: Vec<u32>,
}

#[derive(Debug, Clone)]
pub(crate) enum LeafStore {
    Eager {
        blocks: Vec<BlockEntry>,
        by_path: HashMap<Vec<usize>, usize>,
    },
    Packed(Packed),
}

#[derive(Debug, Clone)]
pub(crate) struct Packed {
    buf: std::sync::Arc<[u8]>,
    table: usize,
    heap: usize,
    count: usize,
}

struct Record {
    parent: usize,
    local: usize,
    name: Option<(usize, usize)>,
    file: (usize, usize),
}

impl Packed {
    fn record(&self, i: usize) -> Option<Record> {
        if i >= self.count {
            return None;
        }
        let o = self.table + i * RECORD;
        let word = |at: usize| u32::from_le_bytes(self.buf[o + at..o + at + 4].try_into().unwrap());
        let name_len = word(4);
        Some(Record {
            parent: word(0) as usize,
            local: u64::from_le_bytes(self.buf[o + 24..o + 32].try_into().unwrap()) as usize,
            name: (name_len != NO_NAME).then(|| (word(8) as usize, name_len as usize)),
            file: (word(12) as usize, word(16) as usize),
        })
    }

    fn text(&self, (offset, len): (usize, usize)) -> Option<&str> {
        let start = self.heap.checked_add(offset)?;
        std::str::from_utf8(self.buf.get(start..start.checked_add(len)?)?).ok()
    }
}

impl LeafStore {
    pub fn len(&self) -> usize {
        match self {
            Self::Eager { blocks, .. } => blocks.len(),
            Self::Packed(p) => p.count,
        }
    }
    pub fn entry(&self, i: usize, nodes: &[TreeNode]) -> Option<BlockEntry> {
        match self {
            Self::Eager { blocks, .. } => blocks.get(i).cloned(),
            Self::Packed(p) => {
                let r = p.record(i)?;
                let parent = nodes.get(r.parent)?;
                let mut indices = Vec::with_capacity(parent.indices.len() + 1);
                indices.extend_from_slice(&parent.indices);
                indices.push(r.local);
                let file = p.text(r.file)?;
                crate::vtk_series::validate_relative_vtu_path(file, i).ok()?;
                Some(BlockEntry {
                    indices,
                    name: r.name.and_then(|n| p.text(n)).map(str::to_owned),
                    file: file.to_owned(),
                })
            }
        }
    }
    pub fn text(&self, i: usize) -> Option<(Option<&str>, &str)> {
        match self {
            Self::Eager { blocks, .. } => {
                let b = blocks.get(i)?;
                Some((b.name.as_deref(), b.file.as_str()))
            }
            Self::Packed(p) => {
                let r = p.record(i)?;
                Some((r.name.and_then(|n| p.text(n)), p.text(r.file)?))
            }
        }
    }
    pub fn find_linear_at(&self, i: usize, path: &[usize], nodes: &[TreeNode]) -> bool {
        match self {
            Self::Eager { blocks, .. } => blocks.get(i).is_some_and(|b| b.indices == path),
            Self::Packed(p) => {
                let Some((&local, parent_path)) = path.split_last() else {
                    return false;
                };
                p.record(i).is_some_and(|r| {
                    r.local == local
                        && nodes
                            .get(r.parent)
                            .is_some_and(|n| n.indices == parent_path)
                })
            }
        }
    }

    pub fn find_linear(&self, path: &[usize], nodes: &[TreeNode]) -> Option<usize> {
        (0..self.len()).find(|&i| self.find_linear_at(i, path, nodes))
    }

    pub fn find(
        &self,
        path: &[usize],
        nodes: &[TreeNode],
        node_by_path: &HashMap<Vec<usize>, usize>,
    ) -> Option<usize> {
        match self {
            Self::Eager { by_path, .. } => by_path.get(path).copied(),
            Self::Packed(p) => {
                let (&local, parent_path) = path.split_last()?;
                let parent = &nodes[*node_by_path.get(parent_path)?];
                let sorted = &parent.leaf_sorted;
                let at = sorted
                    .partition_point(|&id| p.record(id as usize).is_some_and(|r| r.local < local));
                let id = *sorted.get(at)? as usize;
                (p.record(id)?.local == local).then_some(id)
            }
        }
    }
}

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn checksum(bytes: &[u8]) -> u64 {
    let mut h = 0u64;
    let mut chunks = bytes.chunks_exact(8);
    for c in &mut chunks {
        h = (h.rotate_left(5) ^ u64::from_le_bytes(c.try_into().unwrap()))
            .wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    for &b in chunks.remainder() {
        h = (h.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    h ^ bytes.len() as u64
}
pub(crate) fn encode(
    version: u32,
    fingerprint: (u64, u128),
    nodes: &[TreeNode],
    leaves: &LeafStore,
    node_by_path: &HashMap<Vec<usize>, usize>,
) -> Option<Vec<u8>> {
    let leaf_count = leaves.len();
    if leaf_count >= LEAF_BIT as usize || nodes.len() >= LEAF_BIT as usize {
        return None;
    }
    let mut payload = Vec::new();
    for node in nodes {
        put_u32(&mut payload, node.indices.len() as u32);
        for &i in &node.indices {
            payload.extend_from_slice(&(i as u64).to_le_bytes());
        }
        match &node.name {
            Some(n) => {
                payload.push(1);
                put_u32(&mut payload, n.len() as u32);
                payload.extend_from_slice(n.as_bytes());
            }
            None => payload.push(0),
        }
        payload.extend_from_slice(&(node.subtree_leaf_count as u64).to_le_bytes());
        put_u32(&mut payload, node.children.len() as u32);
        for &c in &node.children {
            put_u32(&mut payload, c);
        }
        let mut sorted: Vec<(usize, u32)> = Vec::new();
        for &c in &node.children {
            if c & LEAF_BIT != 0 {
                let id = (c & !LEAF_BIT) as usize;
                let e = leaves.entry(id, nodes)?;
                sorted.push((*e.indices.last()?, id as u32));
            }
        }
        sorted.sort_unstable();
        put_u32(&mut payload, sorted.len() as u32);
        for (_, id) in sorted {
            put_u32(&mut payload, id);
        }
    }
    let mut table = Vec::with_capacity(leaf_count * RECORD);
    let mut heap: Vec<u8> = Vec::new();
    let mut interned: HashMap<String, u32> = HashMap::new();
    let mut intern = |s: &str, heap: &mut Vec<u8>| -> u32 {
        if let Some(&o) = interned.get(s) {
            return o;
        }
        let o = heap.len() as u32;
        heap.extend_from_slice(s.as_bytes());
        interned.insert(s.to_owned(), o);
        o
    };
    for i in 0..leaf_count {
        let e = leaves.entry(i, nodes)?;
        let parent = *node_by_path.get(&e.indices[..e.indices.len() - 1])?;
        put_u32(&mut table, parent as u32);
        match &e.name {
            Some(n) => {
                put_u32(&mut table, n.len() as u32);
                let o = intern(n, &mut heap);
                put_u32(&mut table, o);
            }
            None => {
                put_u32(&mut table, NO_NAME);
                put_u32(&mut table, 0);
            }
        }
        let file_off = intern(&e.file, &mut heap);
        put_u32(&mut table, file_off);
        put_u32(&mut table, e.file.len() as u32);
        put_u32(&mut table, 0);
        table.extend_from_slice(&(*e.indices.last()? as u64).to_le_bytes());
    }
    if heap.len() >= u32::MAX as usize {
        return None;
    }
    payload.extend_from_slice(&table);
    payload.extend_from_slice(&heap);
    let mut out = Vec::with_capacity(HEADER + payload.len() + 8);
    out.extend_from_slice(INDEX_MAGIC);
    put_u32(&mut out, version);
    out.extend_from_slice(&fingerprint.0.to_le_bytes());
    out.extend_from_slice(&fingerprint.1.to_le_bytes());
    out.extend_from_slice(&(leaf_count as u64).to_le_bytes());
    out.extend_from_slice(&(nodes.len() as u64).to_le_bytes());
    out.extend_from_slice(&checksum(&payload).to_le_bytes());
    out.extend_from_slice(&payload);
    Some(out)
}
pub(crate) fn peek_header(buf: &[u8]) -> Option<(u32, u64, u64, u64)> {
    if buf.len() < HEADER || &buf[..8] != INDEX_MAGIC {
        return None;
    }
    let u64_at = |at: usize| u64::from_le_bytes(buf[at..at + 8].try_into().unwrap());
    Some((
        u32::from_le_bytes(buf[8..12].try_into().unwrap()),
        u64_at(12),
        u64_at(36),
        u64_at(44),
    ))
}

pub(crate) struct Decoded {
    pub nodes: Vec<TreeNode>,
    pub node_by_path: HashMap<Vec<usize>, usize>,
    pub leaves: LeafStore,
}

struct Cursor<'a>(&'a [u8]);
impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(n)?;
        self.0 = tail;
        Some(head)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
}
pub(crate) struct Cancelled;

const POLL_EVERY: usize = 1 << 12;
const POLL_BYTES: usize = 1 << 20;

macro_rules! some_or_reject {
    ($e:expr) => {
        match $e {
            Some(v) => v,
            None => return Ok(None),
        }
    };
}

fn checksum_polled(
    bytes: &[u8],
    poll: &mut dyn FnMut() -> Result<(), Cancelled>,
) -> Result<u64, Cancelled> {
    let mut h = 0u64;
    let mut seen = 0usize;
    for part in bytes.chunks(POLL_BYTES) {
        poll()?;
        let whole = part.len() / 8 * 8;
        for c in part[..whole].chunks_exact(8) {
            h = (h.rotate_left(5) ^ u64::from_le_bytes(c.try_into().unwrap()))
                .wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        for &b in &part[whole..] {
            h = (h.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        seen += part.len();
    }
    Ok(h ^ seen as u64)
}

pub(crate) fn decode(
    buf: Vec<u8>,
    expected_version: u32,
    fingerprint: (u64, u128),
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<Decoded>, Cancelled> {
    let mut poll = || if cancelled() { Err(Cancelled) } else { Ok(()) };
    poll()?;
    let (version, src_len, leaf_count, group_count) = some_or_reject!(peek_header(&buf));
    if version != expected_version
        || src_len != fingerprint.0
        || u128::from_le_bytes(buf[20..36].try_into().unwrap()) != fingerprint.1
    {
        return Ok(None);
    }
    let payload = &buf[HEADER..];
    if checksum_polled(payload, &mut poll)? != u64::from_le_bytes(buf[52..60].try_into().unwrap()) {
        return Ok(None);
    }
    let leaf_count = some_or_reject!(usize::try_from(leaf_count).ok());
    let group_count = some_or_reject!(usize::try_from(group_count).ok());
    let table_bytes = some_or_reject!(leaf_count.checked_mul(RECORD));
    let min_group_bytes = 4 + 1 + 8 + 4 + 4;
    let group_bytes = some_or_reject!(group_count.checked_mul(min_group_bytes));
    if group_count == 0
        || leaf_count >= LEAF_BIT as usize
        || group_count >= LEAF_BIT as usize
        || table_bytes.saturating_add(group_bytes) > payload.len()
    {
        return Ok(None);
    }
    let mut cur = Cursor(payload);
    let mut nodes = Vec::with_capacity(group_count);
    let mut node_by_path = HashMap::with_capacity(group_count);
    for id in 0..group_count {
        if id % POLL_EVERY == 0 {
            poll()?;
        }
        let depth = some_or_reject!(cur.u32()) as usize;
        let depth_bytes = some_or_reject!(depth.checked_mul(8));
        let raw = some_or_reject!(cur.take(depth_bytes));
        let mut indices = Vec::with_capacity(depth);
        for c in raw.chunks_exact(8) {
            indices.push(some_or_reject!(
                usize::try_from(u64::from_le_bytes(c.try_into().unwrap())).ok()
            ));
        }
        let name = match some_or_reject!(cur.take(1))[0] {
            0 => None,
            1 => {
                let len = some_or_reject!(cur.u32()) as usize;
                let raw = some_or_reject!(cur.take(len));
                Some(some_or_reject!(std::str::from_utf8(raw).ok()).to_owned())
            }
            _ => return Ok(None),
        };
        let subtree_leaf_count = some_or_reject!(usize::try_from(some_or_reject!(cur.u64())).ok());
        let n = some_or_reject!(cur.u32()) as usize;
        let children: Vec<u32> = some_or_reject!(cur.take(some_or_reject!(n.checked_mul(4))))
            .chunks_exact(4)
            .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        let m = some_or_reject!(cur.u32()) as usize;
        let leaf_sorted: Vec<u32> = some_or_reject!(cur.take(some_or_reject!(m.checked_mul(4))))
            .chunks_exact(4)
            .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        for &c in &children {
            let ok = if c & LEAF_BIT != 0 {
                ((c & !LEAF_BIT) as usize) < leaf_count
            } else {
                (c as usize) < group_count && c as usize != id
            };
            if !ok {
                return Ok(None);
            }
        }
        if leaf_sorted.iter().any(|&l| l as usize >= leaf_count) {
            return Ok(None);
        }
        node_by_path.insert(indices.clone(), id);
        nodes.push(TreeNode {
            indices,
            name,
            children,
            subtree_leaf_count,
            leaf_sorted,
        });
    }
    let table = buf.len() - cur.0.len();
    let heap = some_or_reject!(table.checked_add(table_bytes));
    if heap > buf.len() || node_by_path.len() != group_count {
        return Ok(None);
    }
    let heap_len = buf.len() - heap;
    let packed = Packed {
        buf: buf.into(),
        table,
        heap,
        count: leaf_count,
    };
    for i in 0..leaf_count {
        if i % POLL_EVERY == 0 {
            poll()?;
        }
        let r = some_or_reject!(packed.record(i));
        let in_heap = |(o, l): (usize, usize)| o.checked_add(l).is_some_and(|e| e <= heap_len);
        if r.parent >= group_count || !in_heap(r.file) || r.name.is_some_and(|n| !in_heap(n)) {
            return Ok(None);
        }
    }
    Ok(Some(Decoded {
        nodes,
        node_by_path,
        leaves: LeafStore::Packed(packed),
    }))
}

pub(crate) fn read_cancellable(
    path: &std::path::Path,
    cancelled: &dyn Fn() -> bool,
) -> std::io::Result<Option<Vec<u8>>> {
    use std::io::Read;
    let meta = std::fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.len() > crate::multiblock_cache::MAX_CACHE_BYTES {
        return Ok(None);
    }
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let Ok(len) = usize::try_from(len) else {
        return Ok(None);
    };
    if len > crate::multiblock_cache::MAX_CACHE_BYTES as usize {
        return Ok(None);
    }
    let mut out = Vec::new();
    out.try_reserve_exact(len).map_err(std::io::Error::other)?;
    let mut chunk = vec![0u8; POLL_BYTES];
    loop {
        if cancelled() {
            return Ok(None);
        }
        let n = file.read(&mut chunk)?;
        if n == 0 {
            return Ok(Some(out));
        }
        out.extend_from_slice(&chunk[..n]);
    }
}
