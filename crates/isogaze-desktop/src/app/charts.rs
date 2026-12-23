use std::sync::{
    Weak,
    mpsc::{self, Receiver, TryRecvError},
};

use isogaze_core::{
    admission::ProductBudgets,
    chart::{Chart, ChartField, ChartKind, ChartSample, Marks, build_chart},
    export::{ChartExport, ChartFormat, FigureSpec, export_chart},
    graph::CancellationToken,
    resources::{Lease, Resources},
};

mod view;

use super::*;
use view::{ChartView, nearest_pick};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Kind {
    #[default]
    Line,
    Histogram,
    Scatter,
    Time,
    Bars,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Line => "Line profile",
            Self::Histogram => "Histogram",
            Self::Scatter => "Scatter",
            Self::Time => "Time history",
            Self::Bars => "Mean bars",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChartTools {
    Settings,
    Navigation,
    Export,
}

impl ChartTools {
    fn label(self) -> &'static str {
        match self {
            Self::Settings => "Chart settings",
            Self::Navigation => "Navigate chart",
            Self::Export => "Export chart",
        }
    }
}

struct ChartResult {
    chart: Chart,
    source_path: PathBuf,
    source_sha256: String,
    _lease: Lease,
}

type ChartJob = (
    CancellationToken,
    Receiver<Result<Arc<ChartResult>, String>>,
);

type ExportJob = (CancellationToken, Receiver<Result<String, String>>);

pub(super) struct ChartPanel {
    kind: Kind,
    start: [f64; 3],
    end: [f64; 3],
    count: usize,
    bins: usize,
    cell: Option<usize>,
    x: Option<ChartField>,
    fields: Vec<ChartField>,
    log: [bool; 2],
    chart_view: ChartView,
    tools: Option<ChartTools>,
    title: String,
    export_path: String,
    source_path: Option<PathBuf>,
    source_dataset: Option<Weak<Dataset>>,
    marker: Option<[f64; 3]>,
    result: Option<Arc<ChartResult>>,
    pending: Option<ChartJob>,
    exporting: Option<ExportJob>,
    message: String,
}

impl Default for ChartPanel {
    fn default() -> Self {
        Self {
            kind: Kind::Line,
            start: [0.0; 3],
            end: [1.0; 3],
            count: 128,
            bins: 24,
            cell: None,
            x: None,
            fields: Vec::new(),
            log: [false; 2],
            chart_view: ChartView::default(),
            tools: None,
            title: String::new(),
            export_path: String::new(),
            source_path: None,
            source_dataset: None,
            marker: None,
            result: None,
            pending: None,
            exporting: None,
            message: String::new(),
        }
    }
}

impl Drop for ChartPanel {
    fn drop(&mut self) {
        if let Some((cancel, _)) = &self.pending {
            cancel.cancel();
        }
        if let Some((cancel, _)) = &self.exporting {
            cancel.cancel();
        }
    }
}

impl ChartPanel {
    pub(super) fn marker(
        &self,
        source: Option<&PathBuf>,
        dataset: Option<&Arc<Dataset>>,
    ) -> Option<[f64; 3]> {
        let dataset = dataset?;
        (self.source_path.as_ref() == source
            && self
                .source_dataset
                .as_ref()
                .is_some_and(|source| source.ptr_eq(&Arc::downgrade(dataset))))
        .then_some(self.marker)
        .flatten()
    }

    fn kind(&self) -> ChartKind {
        match self.kind {
            Kind::Line => ChartKind::Line {
                start: self.start,
                end: self.end,
                count: self.count,
            },
            Kind::Histogram => ChartKind::Histogram { bins: self.bins },
            Kind::Scatter => ChartKind::Scatter,
            Kind::Time => ChartKind::Time {
                point: self.start,
                cell: self.cell,
            },
            Kind::Bars => ChartKind::MeanBars,
        }
    }

    fn reset_source(
        &mut self,
        source: Option<&PathBuf>,
        mesh: &Arc<Dataset>,
        active: Option<&(Association, String)>,
    ) -> bool {
        let identity = Arc::downgrade(mesh);
        let same_path = self.source_path.as_ref() == source;
        if same_path
            && self
                .source_dataset
                .as_ref()
                .is_some_and(|source| source.ptr_eq(&identity))
        {
            return false;
        }
        let initialized = self.source_dataset.replace(identity).is_some();
        if let Some((cancel, _)) = self.pending.take() {
            cancel.cancel();
        }
        self.source_path = source.cloned();
        self.result = None;
        self.marker = None;
        self.chart_view = ChartView::default();
        self.message.clear();
        if same_path && initialized {
            self.message = "The displayed data changed. Plot the chart again to use it.".into();
            let present = |field: &ChartField| mesh.field(field.association, &field.name).is_some();
            self.fields.retain(present);
            if !self.x.as_ref().is_some_and(present) {
                self.x = self.fields.first().cloned();
            }
            if self.cell.is_some_and(|cell| cell >= mesh.cells.types.len()) {
                self.cell = None;
            }
            if !self.fields.is_empty() {
                return false;
            }
        }
        self.cell = None;
        self.kind = Kind::Line;
        self.fields.clear();
        if let Some(field) = mesh
            .field(Association::Point, "speed_m_s")
            .or_else(|| active.and_then(|(association, name)| mesh.field(*association, name)))
            .or_else(|| mesh.fields.first())
        {
            self.fields.push(ChartField {
                association: field.association,
                name: field.name.clone(),
            });
        }
        self.x = mesh.fields.first().map(|field| ChartField {
            association: field.association,
            name: field.name.clone(),
        });
        if let Some(bounds) = mesh.bounds() {
            self.start = bounds.map(|[lo, hi]| lo.midpoint(hi));
            self.end = self.start;
            let axis = (0..3)
                .max_by(|&a, &b| {
                    (bounds[a][1] - bounds[a][0]).total_cmp(&(bounds[b][1] - bounds[b][0]))
                })
                .unwrap();
            self.start[axis] = bounds[axis][0];
            self.end[axis] = bounds[axis][1];
        }
        !self.fields.is_empty() && mesh.bounds().is_some()
    }

    fn plot(
        &mut self,
        mesh: Arc<Dataset>,
        time: Option<Arc<TimeSeries>>,
        source_sha256: String,
        budget: Result<Arc<ProductBudgets>, String>,
        ctx: egui::Context,
    ) {
        let kind = self.kind();
        let source_path = self.source_path.clone().unwrap_or_default();
        let x = self.x.clone();
        let fields = self.fields.clone();
        let count = match kind {
            ChartKind::Line { count, .. } => count,
            ChartKind::Time { .. } => time.as_ref().map_or(0, |time| time.frames.len()),
            ChartKind::Histogram { bins } => bins,
            ChartKind::MeanBars => 1,
            ChartKind::Scatter => mesh.points.len().max(mesh.cells.types.len()),
        };
        let data_bytes = (count as u64)
            .saturating_mul(fields.len() as u64)
            .saturating_mul(std::mem::size_of::<ChartSample>() as u64)
            .saturating_mul(2);
        let locator_bytes = match kind {
            ChartKind::Line { .. } | ChartKind::Time { cell: None, .. } => {
                let cells = time.as_ref().map_or(mesh.cells.types.len(), |series| {
                    series
                        .frames
                        .iter()
                        .map(|frame| frame.dataset.cells.types.len())
                        .max()
                        .unwrap_or(0)
                });
                cells as u64 * 256
            }
            _ => 0,
        };
        self.result = None;
        self.marker = None;
        self.chart_view = ChartView::default();
        let (tx, rx) = mpsc::channel();
        let token = CancellationToken::default();
        let cancelled = token.clone();
        self.pending = Some((token, rx));
        self.message.clear();
        std::thread::spawn(move || {
            let result = (|| {
                let budget = budget?;
                let lease = budget
                    .reserve(
                        Resources {
                            memory: data_bytes,
                            ..Default::default()
                        },
                        "chart samples",
                    )
                    .map_err(|e| e.to_string())?;
                let _locator = budget
                    .reserve(
                        Resources {
                            memory: locator_bytes,
                            ..Default::default()
                        },
                        "chart cell locator",
                    )
                    .map_err(|e| e.to_string())?;
                let chart = build_chart(kind, &mesh, time.as_deref(), x.as_ref(), &fields, || {
                    cancelled.is_cancelled()
                })
                .map_err(|e| e.to_string())?;
                Ok(Arc::new(ChartResult {
                    chart,
                    source_path,
                    source_sha256,
                    _lease: lease,
                }))
            })();
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    fn poll(&mut self) {
        if let Some((_, rx)) = &self.pending {
            match rx.try_recv() {
                Ok(Ok(result)) => {
                    self.result = Some(result);
                    self.pending = None;
                }
                Ok(Err(error)) => {
                    self.message = error;
                    self.pending = None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.message = "Chart calculation ended without a result.".into();
                    self.pending = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some((_, rx)) = &self.exporting {
            match rx.try_recv() {
                Ok(Ok(message) | Err(message)) => {
                    self.message = message;
                    self.exporting = None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.message = "Chart export ended without a result.".into();
                    self.exporting = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
    }

    fn export(&mut self, format: ChartFormat, context: &DesktopTabViewer<'_>, ui: &egui::Ui) {
        let Some(result) = &self.result else { return };
        let result = Arc::clone(result);
        let chart = &result.chart;
        let path = PathBuf::from(self.export_path.trim()).with_extension(format.extension());
        let budget = context.budgets.clone();
        let title = if self.title.is_empty() {
            chart.title.clone()
        } else {
            self.title.clone()
        };
        let mut spec = FigureSpec::default_history(&chart.y_label);
        spec.title = title;
        spec.y_label = axis_label(&chart.y_label, self.log[1]);
        spec.x_label = axis_label(&chart.x_label, self.log[0]);
        let log_axes = self.log;
        let ctx = ui.ctx().clone();
        let (tx, rx) = mpsc::channel();
        let token = CancellationToken::default();
        let cancel = token.clone();
        self.exporting = Some((token, rx));
        std::thread::spawn(move || {
            let chart = &result.chart;
            let result = (|| {
                let budget = budget?;
                let sample_count: usize =
                    chart.series.iter().map(|series| series.samples.len()).sum();
                let memory = (sample_count as u64)
                    .saturating_mul(512)
                    .saturating_add(8 * 1024 * 1024);
                let _lease = budget
                    .reserve(
                        Resources {
                            memory,
                            disk: memory,
                            ..Default::default()
                        },
                        "chart export",
                    )
                    .map_err(|e| e.to_string())?;
                let artifact = export_chart(
                    ChartExport {
                        chart,
                        spec: &spec,
                        log_axes,
                        source_path: &result.source_path,
                        source_sha256: &result.source_sha256,
                    },
                    format,
                    path,
                    &cancel,
                )
                .map_err(|e| e.to_string())?;
                Ok(format!("Saved {}", artifact.path.display()))
            })();
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }
}

impl DesktopTabViewer<'_> {
    pub(super) fn ui_field_charts(&mut self, ui: &mut egui::Ui) {
        let Some(mesh) = self.active_dataset else {
            return;
        };
        let mut panel = std::mem::take(self.chart_panel);
        if panel.reset_source(self.source_path, mesh, self.active_field.as_ref()) {
            panel.plot(
                Arc::clone(mesh),
                self.time_series.cloned(),
                self.opened_source
                    .map_or(String::new(), |source| source.sha256().to_owned()),
                self.budgets.clone(),
                ui.ctx().clone(),
            );
        }
        panel.poll();
        let result = panel.result.clone();
        let time = self.time_display.displayed_time;
        let picked = result.as_ref().and_then(|result| {
            self.last_pick
                .as_ref()
                .and_then(|pick| nearest_pick(&result.chart, pick.world_centroid_f64, time))
        });
        let mut marked = None;
        let tool_width = if panel.tools.is_some() {
            (ui.available_width() * 0.33).clamp(195.0, 325.0)
        } else {
            0.0
        };
        let bounds = ui.clip_rect();
        let chart_width =
            (ui.available_width() - tool_width - if tool_width > 0.0 { 16.0 } else { 0.0 })
                .max(145.0);
        let height = (bounds.bottom() - ui.cursor().min.y).max(115.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(chart_width, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    if let Some(result) = &result {
                        let title = if panel.title.is_empty() {
                            &result.chart.title
                        } else {
                            &panel.title
                        };
                        marked = draw(
                            ui,
                            &result.chart,
                            title,
                            Presentation {
                                log: panel.log,
                                time,
                                picked,
                            },
                            &mut panel.chart_view,
                        );
                    } else if panel.pending.is_some() {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(format!("Computing {}", panel.kind.label().to_lowercase()));
                        });
                    } else if panel.message.is_empty() {
                        ui.label("Choose chart settings to plot a field.");
                    }
                    ui.horizontal_wrapped(|ui| {
                        for tool in [
                            ChartTools::Settings,
                            ChartTools::Navigation,
                            ChartTools::Export,
                        ] {
                            if ui
                                .add_enabled(
                                    tool == ChartTools::Settings || result.is_some(),
                                    egui::Button::selectable(
                                        panel.tools == Some(tool),
                                        tool.label(),
                                    ),
                                )
                                .clicked()
                            {
                                panel.tools = (panel.tools != Some(tool)).then_some(tool);
                            }
                        }
                    });
                    if !panel.message.is_empty() {
                        ui.label(&panel.message);
                    }
                },
            );
            if let Some(tool) = panel.tools.filter(|_| tool_width > 0.0) {
                ui.separator();
                ui.allocate_ui_with_layout(
                    egui::vec2(tool_width, height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.strong(tool.label());
                            if tool == ChartTools::Settings {
                                panel.plot_button(ui, self, mesh);
                            }
                        });
                        egui::ScrollArea::vertical()
                            .id_salt("chart controls")
                            .max_height((height - 23.0).max(70.0))
                            .show(ui, |ui| match tool {
                                ChartTools::Settings => {
                                    panel.controls(ui, self, mesh);
                                    ui.horizontal(|ui| {
                                        ui.checkbox(&mut panel.log[0], "Log X");
                                        ui.checkbox(&mut panel.log[1], "Log Y");
                                    });
                                    let label = ui.label("Chart title");
                                    ui.text_edit_singleline(&mut panel.title)
                                        .labelled_by(label.id);
                                }
                                ChartTools::Navigation => {
                                    if let Some(result) = &result {
                                        marked =
                                            panel.chart_view.controls(ui, &result.chart).or(marked);
                                        if let Some(sample) = picked {
                                            ui.label(format!(
                                                "Nearest sample to 3D pick · {} = {} · {} = {}",
                                                friendly_label(&result.chart.x_label),
                                                sample.x,
                                                friendly_label(&result.chart.y_label),
                                                sample.y
                                            ));
                                        }
                                    }
                                }
                                ChartTools::Export => panel.export_controls(ui, self),
                            });
                    },
                );
            }
        });
        if let Some(value) = marked {
            panel.chart_view.selection = Some(value);
            panel.marker = value.position;
            if let Some(time) = value.time {
                self.actions
                    .hook_actions
                    .push(HookAction::SeekPhysicalTime(time));
            }
        }
        *self.chart_panel = panel;
    }
}

impl ChartPanel {
    fn export_controls(&mut self, ui: &mut egui::Ui, context: &DesktopTabViewer<'_>) {
        let label = ui.label("Export path");
        ui.text_edit_singleline(&mut self.export_path)
            .labelled_by(label.id);
        if let Some((cancel, _)) = &self.exporting
            && ui.button("Cancel export").clicked()
        {
            cancel.cancel();
        }
        ui.horizontal_wrapped(|ui| {
            for format in [ChartFormat::Csv, ChartFormat::Svg, ChartFormat::Png] {
                let enabled = self.result.is_some()
                    && self.exporting.is_none()
                    && !self.export_path.trim().is_empty();
                if ui
                    .add_enabled(
                        enabled,
                        egui::Button::new(format!("Save {}", format.extension().to_uppercase())),
                    )
                    .clicked()
                {
                    self.export(format, context, ui);
                }
            }
        });
    }

    fn controls(&mut self, ui: &mut egui::Ui, context: &DesktopTabViewer<'_>, mesh: &Arc<Dataset>) {
        ui.horizontal_wrapped(|ui| {
            for kind in [
                Kind::Line,
                Kind::Histogram,
                Kind::Scatter,
                Kind::Time,
                Kind::Bars,
            ] {
                if ui
                    .selectable_value(&mut self.kind, kind, kind.label())
                    .changed()
                {
                    if kind == Kind::Scatter
                        && let Some(y) = self.fields.first()
                    {
                        self.x = mesh
                            .fields
                            .iter()
                            .filter(|field| {
                                field.association == y.association && field.name != y.name
                            })
                            .min_by_key(|field| usize::from(field.name != "pressure_pa"))
                            .map(|field| ChartField {
                                association: field.association,
                                name: field.name.clone(),
                            })
                            .or_else(|| Some(y.clone()));
                    }
                    self.result = None;
                    self.marker = None;
                    self.chart_view = ChartView::default();
                    if let Some((cancel, _)) = self.pending.take() {
                        cancel.cancel();
                    }
                }
            }
        });
        if matches!(self.kind, Kind::Line | Kind::Time) {
            let pick = context.last_pick.as_ref();
            coordinates(
                ui,
                if self.kind == Kind::Line {
                    "Start"
                } else {
                    "Sample point"
                },
                &mut self.start,
                pick,
            );
            if self.kind == Kind::Line {
                coordinates(ui, "End", &mut self.end, pick);
                super::model_tree::editable_number_scope(ui, |ui| {
                    ui.horizontal(|ui| {
                        let label = ui.label("Samples");
                        ui.add(egui::DragValue::new(&mut self.count).range(2..=16_384))
                            .labelled_by(label.id);
                    });
                });
            } else {
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(pick.is_some(), egui::Button::new("Use picked cell"))
                        .clicked()
                    {
                        self.cell = pick.map(|pick| pick.cell_id as usize);
                    }
                    if let Some(cell) = self.cell
                        && ui
                            .button(format!("Use point (cell {cell} selected)"))
                            .clicked()
                    {
                        self.cell = None;
                    }
                });
            }
        }
        if self.kind == Kind::Histogram {
            let label = ui.label("Bins");
            ui.add(egui::DragValue::new(&mut self.bins).range(1..=512))
                .labelled_by(label.id);
        }
        if self.kind == Kind::Scatter {
            ui.collapsing(
                format!(
                    "X field · {}",
                    self.x
                        .as_ref()
                        .map_or("Select field", |field| field.name.as_str())
                ),
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for field in mesh.fields.iter() {
                            let key = ChartField {
                                association: field.association,
                                name: field.name.clone(),
                            };
                            ui.selectable_value(
                                &mut self.x,
                                Some(key),
                                format!(
                                    "{} ({:?})",
                                    wording::field_display_name(&field.name),
                                    field.association
                                ),
                            );
                        }
                    });
                },
            );
        }
        if self.fields.is_empty()
            && let Some((association, name)) = context.active_field.as_ref()
        {
            self.fields.push(ChartField {
                association: *association,
                name: name.clone(),
            });
        }
        ui.collapsing("Series fields", |ui| {
            for field in mesh.fields.iter() {
                let key = ChartField {
                    association: field.association,
                    name: field.name.clone(),
                };
                let mut selected = self.fields.contains(&key);
                let label = format!(
                    "{} ({:?})",
                    wording::field_display_name(&field.name),
                    field.association
                );
                if ui.checkbox(&mut selected, label).changed() {
                    if selected && self.fields.len() < 8 {
                        self.fields.push(key);
                    } else if !selected {
                        self.fields.retain(|field| *field != key);
                    }
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            for field in &self.fields {
                ui.label(wording::field_display_name(&field.name));
            }
        });
    }

    fn plot_button(
        &mut self,
        ui: &mut egui::Ui,
        context: &DesktopTabViewer<'_>,
        mesh: &Arc<Dataset>,
    ) {
        if self.pending.is_some() {
            if ui.button("Cancel chart").clicked()
                && let Some((cancel, _)) = self.pending.take()
            {
                cancel.cancel();
            }
            ui.spinner();
        } else if ui
            .add_enabled(!self.fields.is_empty(), egui::Button::new("Plot"))
            .clicked()
        {
            self.plot(
                Arc::clone(mesh),
                context.time_series.cloned(),
                context
                    .opened_source
                    .map_or(String::new(), |source| source.sha256().to_owned()),
                context.budgets.clone(),
                ui.ctx().clone(),
            );
        }
    }
}

fn coordinates(ui: &mut egui::Ui, name: &str, point: &mut [f64; 3], pick: Option<&PickResult>) {
    super::model_tree::editable_number_scope(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(name);
            for (axis, value) in ["X", "Y", "Z"].into_iter().zip(point.iter_mut()) {
                let response = ui.add(
                    egui::DragValue::new(value)
                        .speed(0.01)
                        .prefix(format!("{axis} ")),
                );
                label_accesskit_node(ui.ctx(), response.id, &format!("{name} {axis}"));
            }
            if ui
                .add_enabled(
                    pick.is_some(),
                    egui::Button::new(format!("Use pick for {name}")),
                )
                .clicked()
                && let Some(pick) = pick
            {
                *point = pick.world_centroid_f64;
            }
        });
    });
}

fn friendly_label(label: &str) -> String {
    if label == "Distance" {
        return "Distance (m)".to_owned();
    }
    let raw = label.split_once(" (").map_or(label, |(raw, _)| raw);
    if raw.contains('_') || matches!(raw, "p" | "U" | "T") {
        wording::field_display_name(raw)
    } else {
        label.to_owned()
    }
}

fn axis_label(label: &str, log: bool) -> String {
    let label = friendly_label(label);
    if log { format!("{label} (log)") } else { label }
}

struct Presentation {
    log: [bool; 2],
    time: Option<f64>,
    picked: Option<ChartSample>,
}

fn draw(
    ui: &mut egui::Ui,
    chart: &Chart,
    title: &str,
    presentation: Presentation,
    view: &mut ChartView,
) -> Option<ChartSample> {
    let Presentation {
        log,
        time: current,
        picked,
    } = presentation;
    let axes = match chart.axes(log[0], log[1]) {
        Ok(axes) => axes,
        Err(error) => {
            ui.colored_label(super::chrome::panel_palette(ui).fault, error.to_string());
            return None;
        }
    };
    ui.strong(title);
    if chart.series.len() > 1 {
        ui.horizontal_wrapped(|ui| {
            for series in &chart.series {
                ui.colored_label(color(series.color), friendly_label(&series.name));
            }
        });
    }
    let room = ui.clip_rect().bottom() - ui.cursor().min.y;
    let (response, painter) = ui.allocate_painter(
        egui::vec2(
            ui.available_width().max(140.0),
            (room - 34.0).clamp(110.0, 360.0),
        ),
        egui::Sense::click_and_drag(),
    );
    let area = egui::Rect::from_min_max(
        response.rect.min + egui::vec2(73.0, 15.0),
        response.rect.max - egui::vec2(15.0, 45.0),
    );
    let palette = super::chrome::panel_palette(ui);
    painter.rect(
        area,
        crate::design::Metrics::CORNER,
        palette.field,
        egui::Stroke::new(1.0, palette.divider),
        egui::StrokeKind::Outside,
    );
    let font = egui::TextStyle::Small.resolve(ui.style());
    if response.dragged() {
        let delta = response.drag_delta();
        view.pan([
            (-delta.x / area.width()) as f64,
            (delta.y / area.height()) as f64,
        ]);
    }
    let project = |x, y| view.project([axes[0].fraction(x), axes[1].fraction(y)], area);
    let plot = painter.with_clip_rect(area);
    for tick in 0..=4 {
        let t = tick as f64 / 4.0;
        let x = area.left() + t as f32 * area.width();
        let y = area.bottom() - t as f32 * area.height();
        painter.vline(x, area.y_range(), (1.0, palette.divider));
        painter.hline(area.x_range(), y, (1.0, palette.divider));
        painter.text(
            egui::pos2(x, area.bottom() + 4.0),
            match tick {
                0 => egui::Align2::LEFT_TOP,
                4 => egui::Align2::RIGHT_TOP,
                _ => egui::Align2::CENTER_TOP,
            },
            axis_number(axes[0].value(view.fraction(0, t))),
            font.clone(),
            palette.secondary,
        );
        painter.text(
            egui::pos2(area.left() - 5.0, y),
            egui::Align2::RIGHT_CENTER,
            axis_number(axes[1].value(view.fraction(1, t))),
            font.clone(),
            palette.secondary,
        );
    }
    painter.text(
        egui::pos2(area.center().x, response.rect.bottom() - 4.0),
        egui::Align2::CENTER_BOTTOM,
        axis_label(&chart.x_label, log[0]),
        font.clone(),
        palette.ink,
    );
    painter.text(
        egui::pos2(area.left(), area.top() - 3.0),
        egui::Align2::LEFT_BOTTOM,
        axis_label(&chart.y_label, log[1]),
        font,
        palette.ink,
    );
    if chart.series.iter().any(|series| {
        series
            .samples
            .first()
            .is_some_and(|sample| sample.time.is_some())
    }) && let Some(time) = current.filter(|time| !log[0] || *time > 0.0)
    {
        plot.vline(
            project(time, axes[1].value(0.0)).x,
            area.y_range(),
            (1.0, palette.accent),
        );
    }
    let hover = response.hover_pos().filter(|point| area.contains(*point));
    let mut nearest = None;
    let mut best = 18.0_f32;
    for series in &chart.series {
        let mut previous = None;
        let stroke = (1.5, color(series.color));
        let stride = series.samples.len().div_ceil(30_000).max(1);
        for (i, sample) in series.samples.iter().enumerate() {
            if !sample.x.is_finite() || !sample.y.is_finite() {
                previous = None;
                continue;
            }
            let p = project(sample.x, sample.y);
            let bar = (chart.marks == Marks::Bars).then(|| {
                let baseline = if log[1] { axes[1].value(0.0) } else { 0.0 };
                let lo = project(sample.x - sample.width * 0.45, baseline);
                let hi = project(sample.x + sample.width * 0.45, sample.y);
                egui::Rect::from_two_pos(lo, hi)
            });
            if let Some(hover) = hover {
                let distance = if let Some(rect) = bar.filter(|bar| bar.intersects(area)) {
                    hover.distance(hover.clamp(rect.min, rect.max))
                } else if area.contains(p) {
                    hover.distance(p)
                } else {
                    f32::INFINITY
                };
                if distance < best {
                    best = distance;
                    nearest = Some((&series.name, *sample, p));
                }
            }
            if !i.is_multiple_of(stride) && i + 1 != series.samples.len() {
                continue;
            }
            match chart.marks {
                Marks::Line => {
                    if let Some(previous) = previous {
                        plot.line_segment([previous, p], stroke);
                    } else {
                        plot.circle_filled(p, 2.0, color(series.color));
                    }
                    previous = Some(p);
                }
                Marks::Points => {
                    plot.circle_filled(p, 2.0, color(series.color));
                }
                Marks::Bars => {
                    if let Some(rect) = bar {
                        plot.rect_filled(rect, 0.0, color(series.color).gamma_multiply(0.65));
                    }
                }
            }
        }
    }
    for (sample, tint) in [(picked, palette.accent), (view.selection, palette.ink)] {
        if let Some(sample) = sample
            && (!log[0] || sample.x > 0.0)
            && (!log[1] || sample.y > 0.0)
        {
            plot.circle_stroke(project(sample.x, sample.y), 6.0, (2.0, tint));
        }
    }
    if let Some((name, sample, position)) = nearest {
        plot.circle_stroke(position, 5.0, (1.25, palette.ink));
        let clicked = response.clicked();
        response.on_hover_text(format!(
            "{}\n{} = {}\n{} = {}",
            friendly_label(name),
            friendly_label(&chart.x_label),
            sample.x,
            friendly_label(&chart.y_label),
            sample.y
        ));
        if clicked {
            return Some(sample);
        }
    }
    None
}

fn axis_number(value: f64) -> String {
    if value != 0.0 && (value.abs() < 0.01 || value.abs() >= 10000.0) {
        format!("{value:.3e}")
    } else {
        format!("{value:.4}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }
}

fn color([r, g, b]: [u8; 3]) -> egui::Color32 {
    egui::Color32::from_rgb(r, g, b)
}

#[cfg(test)]
mod review_tests {
    use super::*;
    use crate::app::inside::tests::opened;

    #[test]
    fn review_6_same_path_and_same_generation_do_not_keep_old_chart_markers_or_samples() {
        let app = opened("f-cube.vtu");
        let first = app.active_dataset.as_ref().unwrap();
        let next = Arc::new(first.as_ref().clone());
        let path = PathBuf::from("solution.json");
        let mut panel = ChartPanel::default();
        assert!(panel.reset_source(Some(&path), first, None));
        panel.plot(
            Arc::clone(first),
            None,
            "hash-at-plot-time".into(),
            app.jobs.budgets_result(),
            egui::Context::default(),
        );
        let (_, receiver) = panel.pending.take().unwrap();
        panel.result = Some(
            receiver
                .recv_timeout(Duration::from_secs(3))
                .unwrap()
                .unwrap(),
        );
        let result = panel.result.as_ref().unwrap();
        assert_eq!(result.source_path, path);
        assert_eq!(result.source_sha256, "hash-at-plot-time");
        panel.marker = Some([0.5; 3]);
        assert!(!panel.reset_source(Some(&path), first, None));
        panel.reset_source(Some(&path), &next, None);
        assert!(panel.marker(Some(&path), Some(&next)).is_none());
        assert!(panel.message.contains("data changed"));
        assert!(panel.result.is_none());
    }
}
