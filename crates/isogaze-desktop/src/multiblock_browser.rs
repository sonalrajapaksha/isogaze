//! Asynchronous multiblock catalog and selected-leaf browser.
use eframe::egui;
use isogaze_core::{
    Dataset,
    graph::CancellationToken,
    publication::{PublicationSink, PublicationTicket},
    vtk_multiblock::MultiblockCatalog,
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::Duration,
};

enum Event {
    Catalog(Result<Arc<MultiblockCatalog>, String>),
    Selection(Result<(), String>),
}
pub struct MultiblockBrowser {
    path: String,
    catalog: Option<Arc<MultiblockCatalog>>,
    selected: Option<Vec<usize>>,
    sink: Arc<PublicationSink<Dataset>>,
    revision: u64,
    active: Option<CancellationToken>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    status: String,
}
impl Default for MultiblockBrowser {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            path: String::new(),
            catalog: None,
            selected: None,
            sink: Arc::new(PublicationSink::new()),
            revision: 0,
            active: None,
            tx,
            rx,
            status: "Choose a local .vtm file".into(),
        }
    }
}
impl MultiblockBrowser {
    pub fn open_path(&mut self, path: PathBuf) {
        self.path = path.display().to_string();
        self.open();
    }
    pub fn is_busy(&self) -> bool {
        self.active.is_some()
    }
    pub fn leaf_count(&self) -> usize {
        self.catalog
            .as_ref()
            .map_or(0, |catalog| catalog.blocks.len())
    }
    pub fn snapshot(&self) -> Option<isogaze_core::publication::PublishedSnapshot<Dataset>> {
        self.sink.snapshot().ok().flatten()
    }
    fn open(&mut self) {
        if self.active.is_some() {
            return;
        }
        let token = CancellationToken::default();
        self.active = Some(token.clone());
        let path = PathBuf::from(self.path.trim());
        let tx = self.tx.clone();
        self.status = "Reading hierarchy…".into();
        thread::spawn(move || {
            let result = MultiblockCatalog::open_cancellable(path, &token)
                .map(Arc::new)
                .map_err(|e| e.to_string());
            let _ = tx.send(Event::Catalog(result));
        });
    }
    pub fn select(&mut self, indices: Vec<usize>) {
        if self.active.is_some() {
            return;
        }
        let Some(catalog) = self.catalog.clone() else {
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
        self.selected = Some(indices.clone());
        self.status = "Reading selected block…".into();
        let sink = Arc::clone(&self.sink);
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = catalog
                .read_block_cancellable(&indices, revision, None, ticket.cancellation())
                .map_err(|e| e.to_string())
                .and_then(|dataset| {
                    sink.try_publish(revision, revision, ticket.cancellation(), dataset)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                });
            let _ = tx.send(Event::Selection(result));
        });
    }
    pub fn cancel(&mut self) {
        if let Some(token) = &self.active {
            token.cancel();
            self.status = "Cancelling…".into();
        }
    }
    pub fn poll(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            self.active = None;
            match event {
                Event::Catalog(Ok(catalog)) => {
                    self.status = format!("{} leaves", catalog.blocks.len());
                    self.catalog = Some(catalog);
                    self.selected = None;
                }
                Event::Selection(Ok(())) => self.status = "Selected block ready".into(),
                Event::Catalog(Err(error)) | Event::Selection(Err(error)) => self.status = error,
            }
        }
    }
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        self.poll();
        ui.separator();
        ui.label("Multiblock browser (.vtm)");
        ui.horizontal(|ui| {
            ui.text_edit_singleline(&mut self.path);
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
        ui.label(&self.status);
        if let Some(catalog) = self.catalog.clone() {
            let mut select = None;
            egui::ScrollArea::vertical()
                .id_salt("multiblock_rows")
                .max_height(200.0)
                .show_rows(ui, 20.0, catalog.blocks.len(), |ui, range| {
                    for block in &catalog.blocks[range] {
                        let label = format!(
                            "{:?}  {}",
                            block.indices,
                            block.name.as_deref().unwrap_or(&block.file)
                        );
                        if ui
                            .add_enabled(
                                self.active.is_none(),
                                egui::Button::selectable(
                                    self.selected.as_ref() == Some(&block.indices),
                                    label,
                                ),
                            )
                            .clicked()
                        {
                            select = Some(block.indices.clone());
                        }
                    }
                });
            if let Some(indices) = select {
                self.select(indices);
            }
        }
        if let Ok(Some(snapshot)) = self.sink.snapshot() {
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
    fn wait(browser: &mut MultiblockBrowser) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while browser.is_busy() && Instant::now() < deadline {
            browser.poll();
            thread::sleep(Duration::from_millis(1));
        }
        assert!(!browser.is_busy());
    }
    #[test]
    fn browser_loads_selected_leaf_and_keeps_prior_on_failure() {
        let dir = std::env::temp_dir().join(format!(
            "isogaze-browser-{}-{:?}",
            std::process::id(),
            thread::current().id()
        ));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("mesh.vtm"), r#"<VTKFile type="vtkMultiBlockDataSet"><vtkMultiBlockDataSet><Block index="3"><DataSet index="4" file="cube.vtu"/><DataSet index="5" file="missing.vtu"/></Block></vtkMultiBlockDataSet></VTKFile>"#).unwrap();
        let fixture =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
        fs::copy(fixture, dir.join("cube.vtu")).unwrap();
        let mut browser = MultiblockBrowser::default();
        browser.open_path(dir.join("mesh.vtm"));
        wait(&mut browser);
        assert_eq!(browser.leaf_count(), 2);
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
}
