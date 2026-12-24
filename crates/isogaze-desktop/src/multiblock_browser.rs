use crate::source_watch::SourceWatch;
use eframe::egui;
use isogaze_core::{
    Dataset,
    admission::{ProductBudgets, SourceAdmission},
    graph::CancellationToken,
    project_source::SourceSelection,
    publication::{PublicationSink, PublicationTicket},
    vtk_multiblock::{DISPOSABLE_INDEX_VERSION, IndexOpenStats, MultiblockCatalog, PersistentOpen},
    workflow::{OpenedSource, open_imported_source},
};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::Duration,
};

const DEFAULT_PAGE_SIZE: usize = 100;

type CatalogOpen = (
    PathBuf,
    Arc<MultiblockCatalog>,
    IndexOpenStats,
    Option<PersistentOpen>,
);

enum Event {
    Catalog(Result<CatalogOpen, String>),
    Selection(Result<SelectedLeaf, String>),
}

pub struct SelectedLeaf {
    pub path: PathBuf,
    pub dataset: Arc<Dataset>,
    pub source: Arc<OpenedSource>,
    pub source_watch: Arc<SourceWatch>,
    pub admission: Arc<SourceAdmission>,
}

#[derive(Debug, Clone)]
enum VisibleRow {
    Group {
        indices: Vec<usize>,
        depth: usize,
        label: String,
        expanded: bool,
    },
    Leaf {
        indices: Vec<usize>,
        depth: usize,
        label: String,
    },
    LoadMore {
        parent: Vec<usize>,
        depth: usize,
        shown: usize,
        total: usize,
    },
}

pub struct MultiblockBrowser {
    path: String,
    generation: u64,
    catalog_path: Option<PathBuf>,
    catalog: Option<Arc<MultiblockCatalog>>,
    ready: Option<SelectedLeaf>,
    published_admission: Option<Arc<SourceAdmission>>,
    selected: Option<Vec<usize>>,
    shown_label: Option<String>,
    sink: Arc<PublicationSink<OpenedSource>>,
    revision: u64,
    active: Option<CancellationToken>,
    cancelling: bool,
    tx: Sender<(u64, Event)>,
    rx: Receiver<(u64, Event)>,
    status: String,
    page_size: usize,
    expanded: BTreeMap<Vec<usize>, usize>,
    search_query: String,
    search_limit: usize,
    visible_rows: Vec<VisibleRow>,
    last_open_used_index: bool,
    last_persistent_open: Option<PersistentOpen>,
    budgets: Result<Arc<ProductBudgets>, String>,
}

impl Default for MultiblockBrowser {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            path: String::new(),
            generation: 0,
            catalog_path: None,
            catalog: None,
            ready: None,
            published_admission: None,
            selected: None,
            shown_label: None,
            sink: Arc::new(PublicationSink::new()),
            revision: 0,
            active: None,
            cancelling: false,
            tx,
            rx,
            status: "Choose a local .vtm file".into(),
            page_size: DEFAULT_PAGE_SIZE,
            expanded: BTreeMap::new(),
            search_query: String::new(),
            search_limit: DEFAULT_PAGE_SIZE,
            visible_rows: Vec::new(),
            last_open_used_index: false,
            last_persistent_open: None,
            budgets: ProductBudgets::detect_live(&std::env::temp_dir())
                .map(Arc::new)
                .map_err(|e| e.to_string()),
        }
    }
}

impl MultiblockBrowser {
    pub fn set_budgets(&mut self, budgets: Result<Arc<ProductBudgets>, String>) {
        self.budgets = budgets;
    }

    pub fn open_path(&mut self, path: PathBuf) {
        self.path = path.display().to_string();
        self.open_persistent();
    }

    pub(crate) fn note_shown_leaf(&mut self, source: &OpenedSource) {
        if let OpenedSource::Imported {
            selection:
                SourceSelection::Multiblock {
                    indices,
                    name,
                    leaf_file,
                },
            ..
        } = source
        {
            self.selected = Some(indices.clone());
            let label = name
                .as_deref()
                .filter(|name| !name.is_empty())
                .or(leaf_file.as_deref())
                .unwrap_or("Unnamed block");
            self.shown_label = Some(format!("{} {indices:?}", crate::review_text::clean(label)));
        }
    }

    pub fn open_path_unindexed(&mut self, path: PathBuf) {
        self.path = path.display().to_string();
        self.open_with_optional_index(None);
    }

    pub fn open_path_with_index(&mut self, path: PathBuf, index_path: PathBuf) {
        self.path = path.display().to_string();
        self.open_with_optional_index(Some(index_path));
    }

    pub fn reset(&mut self) {
        self.supersede();
        self.status = "Choose a local .vtm file".into();
        self.catalog_path = None;
        self.catalog = None;
        self.selected = None;
        self.shown_label = None;
        self.sink = Arc::new(PublicationSink::new());
        self.published_admission = None;
        self.revision = 0;
        self.expanded.clear();
        self.search_query.clear();
        self.visible_rows.clear();
    }

    pub fn catalog_path(&self) -> Option<&std::path::Path> {
        self.catalog_path.as_deref()
    }

    pub fn take_selected_leaf(&mut self) -> Option<SelectedLeaf> {
        self.ready.take()
    }

    fn supersede(&mut self) {
        if let Some(token) = self.active.take() {
            token.cancel();
        }
        self.cancelling = false;
        self.ready = None;
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn is_busy(&self) -> bool {
        self.active.is_some()
    }

    pub fn is_cancelling(&self) -> bool {
        self.cancelling
    }

    pub fn status(&self) -> &str {
        &self.status
    }

    pub fn last_persistent_open(&self) -> Option<&PersistentOpen> {
        self.last_persistent_open.as_ref()
    }

    pub fn last_open_used_index(&self) -> bool {
        self.last_open_used_index
    }

    pub fn leaf_count(&self) -> usize {
        self.catalog
            .as_ref()
            .map_or(0, |catalog| catalog.block_count())
    }

    pub fn visible_row_count(&self) -> usize {
        self.visible_rows.len()
    }

    pub fn page_size(&self) -> usize {
        self.page_size
    }

    pub fn set_page_size(&mut self, page_size: usize) {
        self.page_size = page_size.max(1);
        self.search_limit = self.page_size;
        self.rebuild_visible_rows();
    }

    pub fn snapshot(&self) -> Option<isogaze_core::publication::PublishedSnapshot<Dataset>> {
        self.sink.snapshot().ok().flatten().and_then(|snapshot| {
            Some(isogaze_core::publication::PublishedSnapshot {
                revision: snapshot.revision,
                graph_signature: snapshot.graph_signature,
                output: snapshot.output.frame_dataset(0)?,
            })
        })
    }

    pub fn expand_block(&mut self, parent: Vec<usize>) {
        let entry = self.expanded.entry(parent).or_insert(0);
        if *entry == 0 {
            *entry = self.page_size;
        }
        self.rebuild_visible_rows();
    }

    pub fn expand_next_page(&mut self, parent: &[usize]) {
        if !self.search_query.trim().is_empty() && parent.is_empty() {
            self.search_limit = self.search_limit.saturating_add(self.page_size);
        } else {
            let entry = self
                .expanded
                .entry(parent.to_vec())
                .or_insert(self.page_size);
            *entry = entry.saturating_add(self.page_size);
        }
        self.rebuild_visible_rows();
    }

    pub fn collapse_block(&mut self, parent: &[usize]) {
        self.expanded.remove(parent);
        self.rebuild_visible_rows();
    }

    pub fn set_search_query(&mut self, query: String) {
        if self.search_query != query {
            self.search_query = query;
            self.search_limit = self.page_size;
            self.rebuild_visible_rows();
        }
    }

    fn open(&mut self) {
        self.open_persistent();
    }

    fn open_persistent(&mut self) {
        self.supersede();
        let generation = self.generation;
        let token = CancellationToken::default();
        self.active = Some(token.clone());
        self.cancelling = false;
        let path = PathBuf::from(self.path.trim());
        let tx = self.tx.clone();
        self.status = "Reading hierarchy…".into();
        thread::spawn(move || {
            let result = MultiblockCatalog::open_with_persistent_index(&path, &token)
                .map(|(cat, outcome)| {
                    let stats = IndexOpenStats {
                        used_cache: outcome.loaded,
                        index_bytes_read: if outcome.loaded {
                            outcome.index_bytes
                        } else {
                            0
                        },
                    };
                    (path.clone(), Arc::new(cat), stats, Some(outcome))
                })
                .map_err(|e| e.to_string());
            let _ = tx.send((generation, Event::Catalog(result)));
        });
    }

    fn open_with_optional_index(&mut self, index_path: Option<PathBuf>) {
        self.supersede();
        let generation = self.generation;
        let token = CancellationToken::default();
        self.active = Some(token.clone());
        self.cancelling = false;
        let path = PathBuf::from(self.path.trim());
        let tx = self.tx.clone();
        self.status = "Reading hierarchy…".into();
        thread::spawn(move || {
            let result = match index_path {
                Some(idx) => MultiblockCatalog::open_with_disposable_index(
                    &path,
                    idx,
                    DISPOSABLE_INDEX_VERSION,
                    &token,
                )
                .map(|(cat, stats)| (path.clone(), Arc::new(cat), stats, None))
                .map_err(|e| e.to_string()),
                None => MultiblockCatalog::open_cancellable(&path, &token)
                    .map(|cat| {
                        (
                            path.clone(),
                            Arc::new(cat),
                            IndexOpenStats {
                                used_cache: false,
                                index_bytes_read: 0,
                            },
                            None,
                        )
                    })
                    .map_err(|e| e.to_string()),
            };
            let _ = tx.send((generation, Event::Catalog(result)));
        });
    }

    pub fn select(&mut self, indices: Vec<usize>) {
        if self.active.is_some() {
            return;
        }
        let (Some(catalog), Some(base)) = (self.catalog.clone(), self.catalog_path.clone()) else {
            return;
        };
        let Some(revision) = self.revision.checked_add(1) else {
            self.status = "Revision limit reached".into();
            return;
        };
        let ticket: PublicationTicket = match self.sink.begin_revision(revision, revision) {
            Ok(t) => t,
            Err(e) => {
                self.status = e.to_string();
                return;
            }
        };
        self.revision = revision;
        self.active = Some(ticket.cancellation().clone());
        self.cancelling = false;
        self.status = "Reading selected block…".into();
        let sink = Arc::clone(&self.sink);
        let tx = self.tx.clone();
        let budgets = self.budgets.clone();
        let generation = self.generation;
        thread::spawn(move || {
            let result = budgets.and_then(|budgets| {
                let entry = catalog
                    .lookup_block(&indices)
                    .ok_or_else(|| format!("The selected block {indices:?} is missing"))?;
                let selection = SourceSelection::multiblock(entry);
                let (source, mut admission) = open_imported_source(
                    &base,
                    Some(&selection),
                    &budgets,
                    ticket.cancellation(),
                    revision,
                )
                .map_err(|error| error.to_string())?;
                if let Some(dataset) = source.frame_dataset(0) {
                    admission.finish_reading([&*dataset]);
                }
                sink.try_publish(revision, revision, ticket.cancellation(), source)
                    .map(|snapshot| SelectedLeaf {
                        source_watch: Arc::new(SourceWatch::capture(&base, Some(&snapshot.output))),
                        path: base,
                        dataset: snapshot
                            .output
                            .frame_dataset(0)
                            .expect("validated block has a dataset"),
                        source: snapshot.output,
                        admission: Arc::new(admission),
                    })
                    .map_err(|error| error.to_string())
            });
            let _ = tx.send((generation, Event::Selection(result)));
        });
    }

    pub fn cancel(&mut self) {
        if let Some(token) = &self.active {
            token.cancel();
            self.cancelling = true;
            self.status = "Cancelling…".into();
        }
    }

    pub fn poll(&mut self) {
        while let Ok((generation, event)) = self.rx.try_recv() {
            if generation != self.generation {
                continue;
            }
            self.active = None;
            self.cancelling = false;
            match event {
                Event::Catalog(Ok((path, catalog, stats, outcome))) => {
                    self.last_open_used_index = stats.used_cache;
                    self.last_persistent_open = outcome;
                    self.status = format!(
                        "{} leaves ({} top-level groups{})",
                        catalog.block_count(),
                        catalog.root_child_count(),
                        if stats.used_cache { ", indexed" } else { "" }
                    );
                    self.catalog_path = Some(path);
                    self.catalog = Some(catalog);
                    self.sink = Arc::new(PublicationSink::new());
                    self.published_admission = None;
                    self.revision = 0;
                    self.expanded.clear();
                    self.expanded.insert(Vec::new(), self.page_size);
                    self.search_query.clear();
                    self.search_limit = self.page_size;
                    self.rebuild_visible_rows();
                }
                Event::Selection(Ok(leaf)) => {
                    self.published_admission = Some(Arc::clone(&leaf.admission));
                    self.ready = Some(leaf);
                    self.status = "Selected block ready".into();
                }
                Event::Catalog(Err(error)) | Event::Selection(Err(error)) => self.status = error,
            }
        }
    }

    fn rebuild_visible_rows(&mut self) {
        self.visible_rows.clear();
        let Some(catalog) = self.catalog.clone() else {
            return;
        };
        let query = self.search_query.trim();
        if !query.is_empty() {
            let page = catalog.search_leaves_page(query, 0, self.search_limit);
            for leaf_idx in page.items {
                let Some(block) = catalog.block(leaf_idx) else {
                    continue;
                };
                self.visible_rows.push(VisibleRow::Leaf {
                    indices: block.indices.clone(),
                    depth: 0,
                    label: format!(
                        "{:?}  {}",
                        block.indices,
                        block.name.as_deref().unwrap_or(&block.file)
                    ),
                });
            }
            if self.visible_rows.len() < page.total {
                self.visible_rows.push(VisibleRow::LoadMore {
                    parent: Vec::new(),
                    depth: 0,
                    shown: self.visible_rows.len(),
                    total: page.total,
                });
            }
            return;
        }
        let root_limit = self
            .expanded
            .get(&Vec::new())
            .copied()
            .unwrap_or(self.page_size);
        self.append_children(&catalog, &[], 0, root_limit);
    }

    fn append_children(
        &mut self,
        catalog: &MultiblockCatalog,
        parent: &[usize],
        depth: usize,
        limit: usize,
    ) {
        let Some(page) = catalog.children_page(parent, 0, limit) else {
            return;
        };
        let shown = page.items.len();
        for child in page.items {
            if child.is_leaf {
                let label = format!(
                    "{:?}  {}",
                    child.indices,
                    child
                        .name
                        .as_deref()
                        .or(child.file.as_deref())
                        .unwrap_or("leaf")
                );
                self.visible_rows.push(VisibleRow::Leaf {
                    indices: child.indices,
                    depth,
                    label,
                });
            } else {
                let expanded_limit = self.expanded.get(&child.indices).copied();
                let is_expanded = expanded_limit.is_some();
                let label = match &child.name {
                    Some(name) => format!(
                        "Block {:?} ({name}) — {} leaves",
                        child.indices, child.subtree_leaf_count
                    ),
                    None => format!(
                        "Block {:?} — {} leaves",
                        child.indices, child.subtree_leaf_count
                    ),
                };
                let child_indices = child.indices.clone();
                self.visible_rows.push(VisibleRow::Group {
                    indices: child.indices,
                    depth,
                    label,
                    expanded: is_expanded,
                });
                if let Some(child_limit) = expanded_limit {
                    self.append_children(catalog, &child_indices, depth + 1, child_limit);
                }
            }
        }
        if shown < page.total {
            self.visible_rows.push(VisibleRow::LoadMore {
                parent: parent.to_vec(),
                depth,
                shown,
                total: page.total,
            });
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        self.poll();
        ui.separator();
        ui.strong("Multiblock browser (.vtm)");
        ui.add(
            egui::TextEdit::singleline(&mut self.path)
                .desired_width(ui.available_width().min(480.0)),
        );
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    self.active.is_none() && !self.path.trim().is_empty(),
                    egui::Button::new("Open hierarchy"),
                )
                .clicked()
            {
                self.open();
            }
            if ui
                .add_enabled(self.active.is_some(), egui::Button::new("Cancel"))
                .clicked()
            {
                self.cancel();
            }
        });
        if self.catalog.is_some() {
            let mut query = self.search_query.clone();
            ui.horizontal(|ui| {
                ui.label("Filter:");
                let width = ui.available_width().clamp(36.0, 320.0);
                if ui
                    .add(egui::TextEdit::singleline(&mut query).desired_width(width))
                    .changed()
                {
                    self.set_search_query(query);
                }
            });
        }
        ui.label(&self.status);
        if let Some(label) = &self.shown_label {
            ui.label(format!("The view and its saved project use only {label}."));
        }
        if self.catalog.is_some() {
            let mut select = None;
            let mut toggle_expand: Option<(Vec<usize>, bool)> = None;
            let mut load_more: Option<Vec<usize>> = None;
            let total_rows = self.visible_rows.len();
            egui::ScrollArea::vertical()
                .id_salt("multiblock_rows")
                .max_height(200.0)
                .show_rows(
                    ui,
                    crate::design::Metrics::CONTROL,
                    total_rows,
                    |ui, range| {
                        for row in &self.visible_rows[range] {
                            match row {
                                VisibleRow::Group {
                                    indices,
                                    depth,
                                    label,
                                    expanded,
                                } => {
                                    let indent = "  ".repeat(*depth);
                                    let prefix = if *expanded { "v" } else { ">" };
                                    if ui
                                        .add(
                                            egui::Button::new(format!("{indent}{prefix} {label}"))
                                                .frame(false)
                                                .truncate(),
                                        )
                                        .clicked()
                                    {
                                        toggle_expand = Some((indices.clone(), !*expanded));
                                    }
                                }
                                VisibleRow::Leaf {
                                    indices,
                                    depth,
                                    label,
                                } => {
                                    let indent = "  ".repeat(*depth);
                                    if ui
                                        .add_enabled(
                                            self.active.is_none(),
                                            egui::Button::selectable(
                                                self.selected.as_ref() == Some(indices),
                                                format!("{indent}{label}"),
                                            )
                                            .frame(false)
                                            .truncate(),
                                        )
                                        .clicked()
                                    {
                                        select = Some(indices.clone());
                                    }
                                }
                                VisibleRow::LoadMore {
                                    parent,
                                    depth,
                                    shown,
                                    total,
                                } => {
                                    let indent = "  ".repeat(*depth);
                                    if ui
                                        .button(format!(
                                            "{indent}Load more ({shown}/{total} shown)…"
                                        ))
                                        .clicked()
                                    {
                                        load_more = Some(parent.clone());
                                    }
                                }
                            }
                        }
                    },
                );
            if let Some((parent, expand)) = toggle_expand {
                if expand {
                    self.expand_block(parent);
                } else {
                    self.collapse_block(&parent);
                }
            }
            if let Some(parent) = load_more {
                self.expand_next_page(&parent);
            }
            if let Some(indices) = select {
                self.select(indices);
            }
        }
        if let Some(snapshot) = self.snapshot() {
            ui.label(format!(
                "Last completed block: {} points, {} cells",
                snapshot.output.points.len(),
                snapshot.output.cells.types.len()
            ));
        }
        if self.active.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf, time::Instant};

    fn isolate_cache() {
        static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        DIR.get_or_init(|| {
            let dir =
                std::env::temp_dir().join(format!("isogaze-browser-cache-{}", std::process::id()));
            unsafe { std::env::set_var(isogaze_core::multiblock_cache::INDEX_CACHE_DIR_ENV, &dir) };
            dir
        });
    }

    fn wait(browser: &mut MultiblockBrowser) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while browser.is_busy() && Instant::now() < deadline {
            browser.poll();
            thread::sleep(Duration::from_millis(1));
        }
        assert!(!browser.is_busy());
    }

    #[test]
    fn browser_loads_selected_leaf_pages_and_keeps_prior_on_failure() {
        let dir = std::env::temp_dir().join(format!(
            "isogaze-browser-{}-{:?}",
            std::process::id(),
            thread::current().id()
        ));
        isolate_cache();
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("mesh.vtm"), r#"<VTKFile type="vtkMultiBlockDataSet"><vtkMultiBlockDataSet><Block index="3"><DataSet index="4" name="cube_leaf" file="cube.vtu"/><DataSet index="5" name="missing_leaf" file="missing.vtu"/></Block></vtkMultiBlockDataSet></VTKFile>"#).unwrap();
        let fixture =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
        fs::copy(fixture, dir.join("cube.vtu")).unwrap();
        let mut browser = MultiblockBrowser::default();
        browser.open_path(dir.join("mesh.vtm"));
        wait(&mut browser);
        assert_eq!(browser.leaf_count(), 2);

        assert_eq!(browser.visible_row_count(), 1);
        browser.expand_block(vec![3]);
        assert_eq!(browser.visible_row_count(), 3);
        browser.set_search_query("3/4".into());
        assert_eq!(browser.visible_row_count(), 1);
        browser.set_search_query(String::new());
        browser.select(vec![3, 4]);
        wait(&mut browser);
        let prior = browser.snapshot().unwrap();
        assert_eq!(prior.output.points.len(), 8);
        browser.select(vec![3, 5]);
        wait(&mut browser);
        assert_eq!(browser.snapshot().unwrap().revision, prior.revision);
        browser.open_path(dir.join("mesh.vtm"));
        browser.cancel();
        wait(&mut browser);
        assert_eq!(browser.snapshot().unwrap().revision, prior.revision);
        assert!(browser.status.contains("cancelled"));
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            browser.ui(ui);
        });
        output.textures_delta.clear();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reopening_supersedes_in_flight_work_and_reset_drops_leaf() {
        isolate_cache();
        let dir = std::env::temp_dir().join(format!(
            "isogaze-browser-supersede-{}-{:?}",
            std::process::id(),
            thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).unwrap();
        let fixture =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
        fs::copy(fixture, dir.join("cube.vtu")).unwrap();
        fs::write(dir.join("a.vtm"), r#"<VTKFile type="vtkMultiBlockDataSet"><vtkMultiBlockDataSet><DataSet index="0" file="cube.vtu"/></vtkMultiBlockDataSet></VTKFile>"#).unwrap();
        fs::write(dir.join("b.vtm"), r#"<VTKFile type="vtkMultiBlockDataSet"><vtkMultiBlockDataSet><DataSet index="0" file="cube.vtu"/><DataSet index="1" file="cube.vtu"/></vtkMultiBlockDataSet></VTKFile>"#).unwrap();
        let budgets = Arc::new(ProductBudgets::with_limits(
            isogaze_core::resources::Resources {
                memory: 1 << 30,
                disk: 0,
                shared: 1 << 30,
            },
        ));
        let mut browser = MultiblockBrowser::default();
        browser.set_budgets(Ok(Arc::clone(&budgets)));
        browser.open_path(dir.join("a.vtm"));
        wait(&mut browser);
        browser.select(vec![0]);
        browser.open_path(dir.join("b.vtm"));
        wait(&mut browser);
        assert_eq!(browser.leaf_count(), 2);
        assert_eq!(browser.catalog_path(), Some(dir.join("b.vtm").as_path()));
        thread::sleep(Duration::from_millis(200));
        browser.poll();
        assert!(browser.take_selected_leaf().is_none());

        browser.select(vec![1]);
        wait(&mut browser);
        let leaf = browser.take_selected_leaf().unwrap();
        assert_eq!(leaf.path, dir.join("b.vtm"));
        assert_eq!(budgets.held(), leaf.admission.reserved);
        drop(leaf);
        browser.reset();
        assert!(browser.snapshot().is_none());
        assert_eq!(
            budgets.held(),
            isogaze_core::resources::Resources::default()
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn production_open_builds_persistent_index_then_reopens_from_it_off_the_ui_thread() {
        let dir =
            std::env::temp_dir().join(format!("isogaze-browser-persist-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).unwrap();
        isolate_cache();
        let manifest = dir.join("mesh.vtm");
        fs::write(&manifest, r#"<VTKFile type="vtkMultiBlockDataSet"><vtkMultiBlockDataSet><Block index="0"><DataSet index="0" file="a.vtu"/><DataSet index="1" file="b.vtu"/></Block></vtkMultiBlockDataSet></VTKFile>"#).unwrap();
        let mut browser = MultiblockBrowser::default();
        browser.open_path(manifest.clone());
        assert!(browser.is_busy());
        wait(&mut browser);
        assert!(!browser.last_open_used_index());
        assert!(browser.last_persistent_open().unwrap().written);
        browser.open_path(manifest.clone());
        wait(&mut browser);
        assert!(browser.last_open_used_index());
        assert_eq!(browser.leaf_count(), 2);
        assert!(browser.status().contains("indexed"));
        fs::write(
            &manifest,
            fs::read_to_string(&manifest)
                .unwrap()
                .replace("b.vtu", "bb.vtu"),
        )
        .unwrap();
        browser.open_path(manifest);
        wait(&mut browser);
        assert!(!browser.last_open_used_index());
        fs::remove_dir_all(dir).unwrap();
    }
}
