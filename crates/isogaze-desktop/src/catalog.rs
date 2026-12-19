//! Virtualized dataset & partition catalog with stable IDs and bounded paging.
//!
//! Combines real metadata entries discovered by [`isogaze_core::catalog::VtuCatalog`] /
//! [`isogaze_core::Dataset`] with optional large-scale virtual partition rows so the UI can
//! browse 50,000+ logical entries while materializing only the visible viewport slice (`<= 256`
//! rows per fetch). Selection, visibility, and lock state are tracked independently by stable
//! [`CatalogId`] and survive paging, sorting, and filtering (`docs/design/workspace.md`).

use std::collections::BTreeSet;

use isogaze_core::catalog::VtuCatalog;
use isogaze_core::{Association, Dataset, VtkDtype};

/// Stable row identity that survives sorting, filtering, paging, and row recycling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CatalogId(pub u64);

/// Sort order for catalog queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder {
    IdAsc,
    IdDesc,
    NameAsc,
}

/// Kind of entry displayed in the virtual catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogEntryKind {
    DatasetSource,
    PointField,
    CellField,
    VolumeBlock,
    SurfacePatch,
}

impl CatalogEntryKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::DatasetSource => "source",
            Self::PointField => "point_field",
            Self::CellField => "cell_field",
            Self::VolumeBlock => "volume_block",
            Self::SurfacePatch => "surface_patch",
        }
    }
}

/// Materialized row returned in a bounded [`CatalogPage`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogRow {
    pub id: CatalogId,
    pub name: String,
    pub kind: CatalogEntryKind,
    pub detail: String,
    pub selected: bool,
    pub visible: bool,
    pub locked: bool,
    pub field_binding: Option<(Association, String)>,
}

/// Bounded page response returned by [`VirtualCatalog::fetch_page`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogPage {
    pub offset: usize,
    pub limit: usize,
    pub total_matched: usize,
    pub indexed_count: usize,
    pub total_entries: usize,
    pub indexed_complete: bool,
    pub rows: Vec<CatalogRow>,
}

#[derive(Debug, Clone)]
struct RealEntry {
    id: CatalogId,
    name: String,
    kind: CatalogEntryKind,
    detail: String,
    field_binding: Option<(Association, String)>,
}

const VIRTUAL_ID_BASE: u64 = 1_000_000;
const MAX_PAGE_LIMIT: usize = 256;

/// Virtualized catalog holding real source/field entries plus optional virtual partition rows.
#[derive(Debug)]
pub struct VirtualCatalog {
    real_entries: Vec<RealEntry>,
    virtual_total: usize,
    virtual_indexed: usize,
    selected: BTreeSet<CatalogId>,
    hidden: BTreeSet<CatalogId>,
    locked: BTreeSet<CatalogId>,
    focused_id: Option<CatalogId>,
}

impl VirtualCatalog {
    /// Creates a catalog with `virtual_total` logical partition entries (`virtual_indexed` ready).
    pub fn new(virtual_total: usize, virtual_indexed: usize) -> Self {
        Self {
            real_entries: Vec::new(),
            virtual_total,
            virtual_indexed: virtual_indexed.min(virtual_total),
            selected: BTreeSet::new(),
            hidden: BTreeSet::new(),
            locked: BTreeSet::new(),
            focused_id: None,
        }
    }

    /// Populates real catalog rows from a metadata-only [`VtuCatalog`] before payload decode.
    pub fn set_from_vtu_catalog(&mut self, source_label: &str, catalog: &VtuCatalog) {
        let mut entries = Vec::with_capacity(1 + catalog.fields.len());
        entries.push(RealEntry {
            id: CatalogId(1),
            name: source_label.to_string(),
            kind: CatalogEntryKind::DatasetSource,
            detail: format!(
                "{} pts, {} cells (catalog)",
                catalog.number_of_points, catalog.number_of_cells
            ),
            field_binding: None,
        });
        for (idx, field) in catalog.fields.iter().enumerate() {
            let kind = match field.association {
                Association::Point => CatalogEntryKind::PointField,
                Association::Cell => CatalogEntryKind::CellField,
            };
            entries.push(RealEntry {
                id: CatalogId(10 + idx as u64),
                name: field.name.clone(),
                kind,
                detail: format!(
                    "{:?} x{} ({:?})",
                    field.dtype, field.components, field.association
                ),
                field_binding: Some((field.association, field.name.clone())),
            });
        }
        self.real_entries = entries;
        self.selected.insert(CatalogId(1));
        self.focused_id = Some(CatalogId(1));
    }

    /// Populates real catalog rows from a validated committed [`Dataset`].
    pub fn set_from_dataset(
        &mut self,
        source_label: &str,
        dataset: &Dataset,
        frame_info: Option<(usize, usize, f64)>,
    ) {
        let mut entries = Vec::with_capacity(1 + dataset.fields.len());
        let frame_suffix = match frame_info {
            Some((idx, total, time)) => format!(" · frame {}/{total} t={time:.3}", idx + 1),
            None => String::new(),
        };
        entries.push(RealEntry {
            id: CatalogId(1),
            name: source_label.to_string(),
            kind: CatalogEntryKind::DatasetSource,
            detail: format!(
                "{} pts, {} cells, gen {}{frame_suffix}",
                dataset.points.len(),
                dataset.cells.types.len(),
                dataset.source_generation
            ),
            field_binding: None,
        });
        for (idx, field) in dataset.fields.iter().enumerate() {
            let kind = match field.association {
                Association::Point => CatalogEntryKind::PointField,
                Association::Cell => CatalogEntryKind::CellField,
            };
            entries.push(RealEntry {
                id: CatalogId(10 + idx as u64),
                name: field.name.clone(),
                kind,
                detail: format_field_detail(
                    field.values.dtype(),
                    field.components,
                    field.association,
                ),
                field_binding: Some((field.association, field.name.clone())),
            });
        }
        self.real_entries = entries;
        if self.selected.is_empty() {
            self.selected.insert(CatalogId(1));
        }
        if self.focused_id.is_none() {
            self.focused_id = Some(CatalogId(1));
        }
    }

    pub fn set_virtual_indexed(&mut self, count: usize) {
        self.virtual_indexed = count.min(self.virtual_total);
    }

    pub fn set_selected(&mut self, id: CatalogId, is_selected: bool) {
        if is_selected {
            self.selected.insert(id);
        } else {
            self.selected.remove(&id);
        }
    }

    pub fn set_visible(&mut self, id: CatalogId, is_visible: bool) {
        if is_visible {
            self.hidden.remove(&id);
        } else {
            self.hidden.insert(id);
        }
    }

    pub fn set_locked(&mut self, id: CatalogId, is_locked: bool) {
        if is_locked {
            self.locked.insert(id);
        } else {
            self.locked.remove(&id);
        }
    }

    pub fn is_selected(&self, id: CatalogId) -> bool {
        self.selected.contains(&id)
    }

    pub fn is_visible(&self, id: CatalogId) -> bool {
        !self.hidden.contains(&id)
    }

    pub fn is_locked(&self, id: CatalogId) -> bool {
        self.locked.contains(&id)
    }

    pub fn selected_ids(&self) -> &BTreeSet<CatalogId> {
        &self.selected
    }

    pub fn hidden_ids(&self) -> &BTreeSet<CatalogId> {
        &self.hidden
    }

    pub fn locked_ids(&self) -> &BTreeSet<CatalogId> {
        &self.locked
    }

    pub fn focused_id(&self) -> Option<CatalogId> {
        self.focused_id
    }

    pub fn set_focused_id(&mut self, id: Option<CatalogId>) {
        self.focused_id = id;
    }

    pub fn total_entries(&self) -> usize {
        self.real_entries.len() + self.virtual_total
    }

    pub fn indexed_count(&self) -> usize {
        self.real_entries.len() + self.virtual_indexed
    }

    /// Returns the row index of `focused_id` in the current filtered/sorted view if visible.
    pub fn find_row_position(&self, id: CatalogId, filter: &str, sort: SortOrder) -> Option<usize> {
        let filter_lower = filter.trim().to_ascii_lowercase();
        if filter_lower.is_empty() && sort == SortOrder::IdAsc {
            if let Some(pos) = self.real_entries.iter().position(|e| e.id == id) {
                return Some(pos);
            }
            if id.0 >= VIRTUAL_ID_BASE {
                let v_idx = (id.0 - VIRTUAL_ID_BASE) as usize;
                if v_idx < self.virtual_indexed {
                    return Some(self.real_entries.len() + v_idx);
                }
            }
            return None;
        }
        let matched = self.collect_matched_indices(&filter_lower, sort);
        matched.iter().position(|&idx| self.entry_id(idx) == id)
    }

    /// Fetches a bounded page `[offset..offset+limit]` (clamped to 256 rows).
    ///
    /// `shortcut: linear scan over indexed_count for filtered/name-sorted queries; upgrade to prefix/trigram index above 1M items.`
    pub fn fetch_page(
        &self,
        filter: &str,
        sort: SortOrder,
        offset: usize,
        limit: usize,
    ) -> CatalogPage {
        let limit = limit.clamp(1, MAX_PAGE_LIMIT);
        let filter_lower = filter.trim().to_ascii_lowercase();
        let indexed_count = self.indexed_count();
        let total_entries = self.total_entries();

        if filter_lower.is_empty() && matches!(sort, SortOrder::IdAsc | SortOrder::IdDesc) {
            let total_matched = indexed_count;
            let start = offset.min(total_matched);
            let end = start.saturating_add(limit).min(total_matched);
            let mut rows = Vec::with_capacity(end - start);
            for pos in start..end {
                let logical_idx = match sort {
                    SortOrder::IdAsc => pos,
                    SortOrder::IdDesc => total_matched - 1 - pos,
                    SortOrder::NameAsc => unreachable!(),
                };
                rows.push(self.build_row(logical_idx));
            }
            return CatalogPage {
                offset,
                limit,
                total_matched,
                indexed_count,
                total_entries,
                indexed_complete: self.virtual_indexed == self.virtual_total,
                rows,
            };
        }

        let matched = self.collect_matched_indices(&filter_lower, sort);
        let total_matched = matched.len();
        let start = offset.min(total_matched);
        let end = start.saturating_add(limit).min(total_matched);
        let rows = matched[start..end]
            .iter()
            .map(|&logical_idx| self.build_row(logical_idx))
            .collect();

        CatalogPage {
            offset,
            limit,
            total_matched,
            indexed_count,
            total_entries,
            indexed_complete: self.virtual_indexed == self.virtual_total,
            rows,
        }
    }

    fn collect_matched_indices(&self, filter_lower: &str, sort: SortOrder) -> Vec<usize> {
        let total = self.indexed_count();
        let mut matched = Vec::new();
        for logical_idx in 0..total {
            if filter_lower.is_empty() || self.matches_filter(logical_idx, filter_lower) {
                matched.push(logical_idx);
            }
        }
        match sort {
            SortOrder::IdAsc => {}
            SortOrder::IdDesc => matched.reverse(),
            SortOrder::NameAsc => {
                matched.sort_by_key(|&a| self.entry_name(a));
            }
        }
        matched
    }

    fn matches_filter(&self, logical_idx: usize, filter_lower: &str) -> bool {
        if let Some(real) = self.real_entries.get(logical_idx) {
            return real.name.to_ascii_lowercase().contains(filter_lower)
                || real.kind.label().contains(filter_lower)
                || real.detail.to_ascii_lowercase().contains(filter_lower);
        }
        let v_idx = logical_idx - self.real_entries.len();
        let (_, name, kind, _) = describe_virtual_entry(v_idx);
        name.contains(filter_lower) || kind.label().contains(filter_lower)
    }

    fn entry_id(&self, logical_idx: usize) -> CatalogId {
        if let Some(real) = self.real_entries.get(logical_idx) {
            return real.id;
        }
        let v_idx = logical_idx - self.real_entries.len();
        CatalogId(VIRTUAL_ID_BASE + v_idx as u64)
    }

    fn entry_name(&self, logical_idx: usize) -> String {
        if let Some(real) = self.real_entries.get(logical_idx) {
            return real.name.to_ascii_lowercase();
        }
        let v_idx = logical_idx - self.real_entries.len();
        describe_virtual_entry(v_idx).1
    }

    fn build_row(&self, logical_idx: usize) -> CatalogRow {
        if let Some(real) = self.real_entries.get(logical_idx) {
            return CatalogRow {
                id: real.id,
                name: real.name.clone(),
                kind: real.kind,
                detail: real.detail.clone(),
                selected: self.selected.contains(&real.id),
                visible: !self.hidden.contains(&real.id),
                locked: self.locked.contains(&real.id),
                field_binding: real.field_binding.clone(),
            };
        }
        let v_idx = logical_idx - self.real_entries.len();
        let (id, name, kind, cells) = describe_virtual_entry(v_idx);
        CatalogRow {
            id,
            name,
            kind,
            detail: format!("{cells} cells"),
            selected: self.selected.contains(&id),
            visible: !self.hidden.contains(&id),
            locked: self.locked.contains(&id),
            field_binding: None,
        }
    }
}

fn format_field_detail(dtype: VtkDtype, components: usize, association: Association) -> String {
    let shape = match components {
        1 => "scalar".to_string(),
        3 => "vector3".to_string(),
        n => format!("{n}-comp"),
    };
    format!("{shape} · {dtype:?} · {association:?}")
}

fn describe_virtual_entry(v_idx: usize) -> (CatalogId, String, CatalogEntryKind, u64) {
    let id = CatalogId(VIRTUAL_ID_BASE + v_idx as u64);
    let region = match v_idx % 4 {
        0 => "fluid_core",
        1 => "boundary_wall",
        2 => "inlet_patch",
        _ => "outlet_patch",
    };
    let rank = v_idx / 4;
    let kind = if v_idx.is_multiple_of(4) {
        CatalogEntryKind::VolumeBlock
    } else {
        CatalogEntryKind::SurfacePatch
    };
    let name = format!("{region}_rank_{rank:05}");
    let cells = 128 + ((v_idx as u64 * 37) % 4096);
    (id, name, kind, cells)
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_core::synthetic::unit_cube_pressure;

    #[test]
    fn preserves_selection_visibility_lock_and_focus_across_paging_and_sort() {
        let mut catalog = VirtualCatalog::new(50_000, 45_000);
        let cube = unit_cube_pressure(1).unwrap();
        catalog.set_from_dataset("f-cube.vtu", &cube, None);

        let target_id = CatalogId(VIRTUAL_ID_BASE + 12);
        catalog.set_selected(target_id, true);
        catalog.set_visible(target_id, false);
        catalog.set_locked(target_id, true);
        catalog.set_focused_id(Some(target_id));

        let unfiltered = catalog.fetch_page("", SortOrder::IdAsc, 0, 500);
        assert_eq!(unfiltered.rows.len(), MAX_PAGE_LIMIT);
        assert!(!unfiltered.indexed_complete);
        assert_eq!(unfiltered.rows[0].name, "f-cube.vtu");

        let filtered = catalog.fetch_page("fluid_core_rank_00003", SortOrder::NameAsc, 0, 10);
        assert_eq!(filtered.total_matched, 1);
        let row = &filtered.rows[0];
        assert_eq!(row.id, target_id);
        assert!(row.selected);
        assert!(!row.visible);
        assert!(row.locked);

        let recovered_pos =
            catalog.find_row_position(target_id, "fluid_core_rank_00003", SortOrder::NameAsc);
        assert_eq!(recovered_pos, Some(0));
    }
}
