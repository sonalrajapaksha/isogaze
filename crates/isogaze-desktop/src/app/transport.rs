use super::chrome::{panel_palette, ui_control};
use super::picture_work::PictureState;
use super::*;
use crate::design::{
    BUSY_SHOW_DELAY_MS, Calibration, CellKind, Column, ControlKind, Icon, Metrics, ReviewCell,
    emphasis_label, icon_button, quiet_menu_button, review_table, time_slider,
};

impl DesktopApp {
    fn show_cancel(&mut self, ui: &mut egui::Ui) {
        if ui_control(ui, "Cancel", ControlKind::Quiet, true)
            .on_hover_text("Cancel [X]")
            .clicked()
        {
            self.picture_work.cancel();
            self.jobs.request_cancel();
        }
    }

    pub(super) fn show_time_and_tasks_bars(&mut self, ui: &mut egui::Ui, time_visible: bool) {
        let colors = panel_palette(ui);
        let state = self.time.display_state();
        let show_time = time_visible && state.has_series;

        egui::Panel::bottom("isogaze_tasks_strip")
            .frame(
                egui::Frame::new()
                    .fill(colors.chassis)
                    .inner_margin(egui::Margin::symmetric(10, 4)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if let Some(active) = self.jobs.active_job() {
                        let elapsed_ms = active
                            .started_at
                            .unwrap_or(active.queued_at)
                            .elapsed()
                            .as_millis() as u64;
                        if elapsed_ms >= BUSY_SHOW_DELAY_MS {
                            let progress = active.read_progress.map_or_else(String::new, |read| {
                                let percent =
                                    read.completed.saturating_mul(100) / read.total.max(1);
                                format!(" {percent}%")
                            });
                            ui.colored_label(
                                colors.secondary,
                                format!("{} — {}{progress}", active.label, active.state.label()),
                            );
                            self.show_cancel(ui);
                        } else {
                            ui.ctx().request_repaint_after(Duration::from_millis(
                                BUSY_SHOW_DELAY_MS.saturating_sub(elapsed_ms).max(16),
                            ));
                        }
                    } else if let Some((preparing, _)) = self
                        .picture_work
                        .state()
                        .filter(|state| matches!(state, PictureState::Preparing { .. }))
                        .and_then(|state| state.note())
                    {
                        ui.colored_label(colors.secondary, preparing);
                        self.show_cancel(ui);
                    } else if let Some((msg, is_err)) = &self.status_banner
                        && (*is_err || !msg.starts_with("Committed "))
                    {
                        let color = if *is_err {
                            colors.fault
                        } else {
                            colors.secondary
                        };
                        let (summary, detail) = status_presentation(msg, *is_err);
                        let has_retry = self.retry_source.is_some() && self.open_error.is_none();
                        let reserve = if has_retry { 188.0 } else { 96.0 };
                        let max_w = (ui.available_width() - reserve).max(120.0);
                        let response = ui
                            .allocate_ui_with_layout(
                                egui::vec2(max_w, 20.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    let label = egui::Label::new(
                                        egui::RichText::new(&summary).color(color),
                                    );
                                    ui.add(if has_retry {
                                        label.wrap()
                                    } else {
                                        label.truncate()
                                    })
                                    .on_hover_text(&detail)
                                },
                            )
                            .inner;
                        label_accesskit_node(ui.ctx(), response.id, &detail);
                        if has_retry
                            && ui_control(ui, "Try again", ControlKind::Quiet, true).clicked()
                        {
                            self.retry_failed_open();
                        }
                    } else if let Some(path) = self
                        .shown_run
                        .as_ref()
                        .map(shown_run::ShownRun::project)
                        .or(self.source_path.as_deref())
                    {
                        ui.weak(short_project_path(path))
                            .on_hover_text(path.display().to_string());
                    } else {
                        ui.weak("Ready");
                    }

                    if self.committed_quality == RenderQuality::Preview {
                        let stride = self
                            .render_snapshot
                            .as_ref()
                            .map_or(1, |s| s.decimation_stride);
                        ui.colored_label(colors.accent, "Preview")
                            .on_hover_text(format!("Fast preview (sampling stride {stride})"));
                    }
                    if !self.jobs.has_active_job()
                        && self.is_view_stale()
                        && self.active_dataset.is_some()
                    {
                        ui.colored_label(colors.accent, "Needs to run");
                    }
                    if self.viewport_raster.software_reason.is_some() || !self.wgpu_available {
                        ui.colored_label(colors.accent, "Software renderer")
                            .on_hover_text(
                                self.viewport_raster
                                    .software_reason
                                    .as_deref()
                                    .unwrap_or("Hardware acceleration is unavailable"),
                            );
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let toggle_label = if self.tasks_drawer_open {
                            "Close Tasks Drawer [J]"
                        } else {
                            "Open Tasks Drawer [J]"
                        };
                        let tasks_text = if self.jobs.records().is_empty() {
                            "Tasks".to_owned()
                        } else {
                            format!("Tasks ({})", self.jobs.records().len())
                        };
                        let tasks = ui_control(ui, &tasks_text, ControlKind::Quiet, true);
                        label_accesskit_node(ui.ctx(), tasks.id, toggle_label);
                        if tasks.clicked() {
                            self.tasks_drawer_open = !self.tasks_drawer_open;
                        }
                    });
                });
                if self.tasks_drawer_open {
                    ui.separator();
                    let kib = self
                        .render_snapshot
                        .as_ref()
                        .map_or(0, |s| s.estimated_bytes.div_ceil(1024));
                    ui.horizontal(|ui| {
                        emphasis_label(ui, "Tasks & Diagnostics", Metrics::BODY);
                        ui.weak(format!("Render memory: {kib} KiB"));
                    });
                    egui::ScrollArea::vertical()
                        .max_height(145.0)
                        .show(ui, |ui| {
                            let records = self.jobs.records();
                            let rows: Vec<_> = records
                                .iter()
                                .rev()
                                .map(|rec| {
                                    let quality = match rec.quality {
                                        RenderQuality::Exact => "Full",
                                        RenderQuality::Preview => "Preview",
                                    };
                                    let mut details = vec![format!("Job #{}", rec.id)];
                                    if let Some(queue) = rec.queue_delay_ms {
                                        details.push(format!("Queued for {queue:.1} ms"));
                                    }
                                    if let Some(bytes) = rec.bytes_decoded {
                                        details.push(format!("{bytes} bytes decoded"));
                                    }
                                    let state = if let JobState::Failed(reason) = &rec.state {
                                        let (_, detail) = status_presentation(reason, true);
                                        ReviewCell::text("Failed")
                                            .semantic(rec.state.label())
                                            .detail(detail)
                                            .color(colors.fault)
                                    } else {
                                        ReviewCell::text(rec.state.label())
                                    };
                                    [
                                        ReviewCell::text(&rec.label).detail(details.join("\n")),
                                        state,
                                        ReviewCell::text(quality),
                                        ReviewCell::text(rec.elapsed_ms.map_or_else(
                                            || "—".into(),
                                            |time| format!("{time:.1}"),
                                        )),
                                        ReviewCell::text(if rec.elapsed_ms.is_some() {
                                            "ms"
                                        } else {
                                            "—"
                                        }),
                                    ]
                                })
                                .collect();
                            review_table(
                                ui,
                                &[
                                    Column {
                                        label: "Job",
                                        fraction: 2.2,
                                        kind: CellKind::Label,
                                    },
                                    Column {
                                        label: "State",
                                        fraction: 1.0,
                                        kind: CellKind::Text,
                                    },
                                    Column {
                                        label: "Quality",
                                        fraction: 0.9,
                                        kind: CellKind::Text,
                                    },
                                    Column {
                                        label: "Elapsed",
                                        fraction: 0.9,
                                        kind: CellKind::Decimal(3),
                                    },
                                    Column {
                                        label: "Unit",
                                        fraction: 0.5,
                                        kind: CellKind::Unit,
                                    },
                                ],
                                &rows,
                                None,
                                None,
                            );
                        });
                }
            });

        if !show_time {
            return;
        }

        egui::Panel::bottom("isogaze_time_bar")
            .frame(
                egui::Frame::new()
                    .fill(colors.chassis)
                    .inner_margin(egui::Margin::symmetric(10, 2)),
            )
            .show(ui, |ui| {
                let console_width = ui.available_width();
                ui.horizontal(|ui| {
                    if state.has_series {
                        let displayed = state.displayed_time.unwrap_or(0.0);
                        let requested = state.requested_time.unwrap_or(displayed);
                        let calculix = self.source_kind
                            == Some(SourceKind::NativeMesh(isogaze_core::formats::Format::Frd));
                        ui.horizontal(|ui| {
                            let shown_time = if calculix {
                                format!("{displayed:.3}")
                            } else {
                                format!("{displayed:.3} s")
                            };
                            let label = ui.label(
                                egui::RichText::new(shown_time)
                                    .size(Metrics::BODY)
                                    .color(colors.ink),
                            );
                            if calculix {
                                label.on_hover_text(
                                    "CalculiX step time. The result file does not specify units.",
                                );
                            }
                            let index = state.displayed_index.map_or(0, |number| number + 1);
                            ui.label(
                                egui::RichText::new(format!(
                                    "Step {index} of {}",
                                    state.frame_count
                                ))
                                .small()
                                .color(colors.secondary),
                            );
                        });
                        ui.separator();
                        if icon_button(ui, Icon::StepFirst, "First step", colors, false).clicked()
                            && let Some((index, time, request)) = self.time.request_index(0)
                        {
                            self.seek_to_time_frame(index, time, request, Duration::ZERO);
                        }
                        if icon_button(ui, Icon::StepBack, "Previous step ([)", colors, false)
                            .clicked()
                            && let Some((index, time, request)) = self.time.step(-1)
                        {
                            self.seek_to_time_frame(index, time, request, Duration::ZERO);
                        }
                        let (play_icon, play_tip) = if self.time.playing {
                            (Icon::Pause, "Pause (Space)")
                        } else {
                            (Icon::Play, "Play (Space)")
                        };
                        if icon_button(ui, play_icon, play_tip, colors, self.time.playing).clicked()
                        {
                            self.time.playing = !self.time.playing;
                        }
                        if icon_button(ui, Icon::StepForward, "Next step (])", colors, false)
                            .clicked()
                            && let Some((index, time, request)) = self.time.step(1)
                        {
                            self.seek_to_time_frame(index, time, request, Duration::ZERO);
                        }
                        let last_idx = state.frame_count.saturating_sub(1);
                        if icon_button(ui, Icon::StepLast, "Last step", colors, false).clicked()
                            && let Some((index, time, request)) = self.time.request_index(last_idx)
                        {
                            self.seek_to_time_frame(index, time, request, Duration::ZERO);
                        }
                        let width = (console_width - 490.0).max(80.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().slider_width = width;
                            let (response, start, end, shown) = match self.time.seek_mode {
                                TimeSeekMode::Physical => {
                                    let start = state.min_time.unwrap_or(0.0);
                                    let end = state.max_time.unwrap_or(1.0).max(start + 1e-6);
                                    let mut target = requested;
                                    let resp = time_slider(
                                        ui,
                                        colors,
                                        egui::Slider::new(&mut target, start..=end)
                                            .show_value(false),
                                        true,
                                    );
                                    if resp.changed()
                                        && let Some((index, time, request)) =
                                            self.time.request_physical_time(target)
                                    {
                                        self.seek_to_time_frame(
                                            index,
                                            time,
                                            request,
                                            Duration::ZERO,
                                        );
                                    }
                                    (resp, start, end, displayed)
                                }
                                TimeSeekMode::Index => {
                                    let mut target = state.requested_index.unwrap_or(0);
                                    let end = state.frame_count.saturating_sub(1);
                                    let resp = time_slider(
                                        ui,
                                        colors,
                                        egui::Slider::new(&mut target, 0..=end).show_value(false),
                                        true,
                                    );
                                    if resp.changed()
                                        && let Some((index, time, request)) =
                                            self.time.request_index(target)
                                    {
                                        self.seek_to_time_frame(
                                            index,
                                            time,
                                            request,
                                            Duration::ZERO,
                                        );
                                    }
                                    (
                                        resp,
                                        0.0,
                                        end as f64,
                                        state.displayed_index.unwrap_or(0) as f64,
                                    )
                                }
                            };
                            label_accesskit_node(
                                ui.ctx(),
                                response.id,
                                match self.time.seek_mode {
                                    TimeSeekMode::Physical if calculix => "Seek CalculiX step time",
                                    TimeSeekMode::Physical => "Seek physical time",
                                    TimeSeekMode::Index => "Seek frame index",
                                },
                            );
                            let (labels_space, _) = ui
                                .allocate_exact_size(egui::vec2(width, 17.0), egui::Sense::hover());
                            let rect = egui::Rect::from_min_max(
                                egui::pos2(
                                    response.rect.left() + 8.0,
                                    response.rect.center().y + 3.0,
                                ),
                                egui::pos2(response.rect.right() - 8.0, labels_space.bottom()),
                            );
                            let ticks = if width > 250.0 { 4 } else { 2 };
                            let values: Vec<_> = (0..=ticks)
                                .map(|i| {
                                    let tick =
                                        start + (end - start) * f64::from(i) / f64::from(ticks);
                                    match self.time.seek_mode {
                                        TimeSeekMode::Physical => format!("{tick:.3}"),
                                        TimeSeekMode::Index => format!("{tick:.0}"),
                                    }
                                })
                                .collect();
                            let labels: Vec<_> = values.iter().map(String::as_str).collect();
                            let fraction = if end > start {
                                ((shown - start) / (end - start)) as f32
                            } else {
                                0.0
                            };
                            let marker = if state.is_time_stale {
                                fraction
                            } else {
                                f32::NAN
                            };
                            Calibration::new(ticks, 5, marker).on_slider().paint(
                                ui.painter(),
                                rect,
                                colors,
                                &labels,
                                egui::TextStyle::Small.resolve(ui.style()),
                            );
                        });
                        let edit = ui
                            .add(
                                egui::TextEdit::singleline(&mut self.time_input_text)
                                    .desired_width(64.0),
                            )
                            .on_hover_text("Enter time and press Return to jump");
                        label_accesskit_node(ui.ctx(), edit.id, "Physical time");
                        self.a11y.time_entry_node = describe_accesskit_node(ui.ctx(), edit.id);
                        let seek =
                            edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if seek
                            && let Ok(parsed) = self.time_input_text.trim().parse::<f64>()
                            && let Some((index, time, request)) =
                                self.time.request_physical_time(parsed)
                        {
                            self.seek_to_time_frame(index, time, request, Duration::ZERO);
                        }
                        quiet_menu_button(ui, "Time", |ui| {
                            ui.checkbox(&mut self.time.looping, "Loop");
                            ui.horizontal(|ui| {
                                ui.selectable_value(
                                    &mut self.time.seek_mode,
                                    TimeSeekMode::Physical,
                                    "Physical",
                                );
                                ui.selectable_value(
                                    &mut self.time.seek_mode,
                                    TimeSeekMode::Index,
                                    "Index",
                                );
                            });
                            ui.label(self.time.interpolation_mode.label());
                            ui.add_enabled(false, egui::Button::new("Linear Interp"))
                                .on_disabled_hover_text(
                                    TimeInterpolationMode::LinearUnsupported.label(),
                                );
                            self.quality_control(ui);
                        });
                        if state.is_time_stale {
                            ui.colored_label(colors.accent, "Pending")
                                .on_hover_text(format!(
                                    "Requested {requested:.3} s · displayed time is out of date"
                                ));
                        }
                    } else {
                        if self.active_dataset.is_some() {
                            ui.label("Static dataset (no physical time series)");
                        }
                        self.quality_control(ui);
                    }
                });
            });
    }

    fn quality_control(&mut self, ui: &mut egui::Ui) {
        let text = format!("Quality: {} [M]", self.committed_quality.label());
        if ui_control(ui, &text, ControlKind::Quiet, true).clicked() {
            self.execute_palette_command(PaletteCommand::ToggleQualityMode, ui.ctx());
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OpenError {
    pub(super) file_name: Option<String>,
    pub(super) summary: String,
    pub(super) guidance: String,
    pub(super) detail: String,
}

fn normalize_technical_error(message: &str) -> String {
    let cleaned = clean(message);
    cleaned.replace("XML syntax error: syntax error: ", "XML syntax error: ")
}

fn memory_guidance(technical: &str) -> Option<String> {
    let (_, memory) = technical.rsplit_once(" needs ")?;
    let (needed, memory) = memory.split_once(" bytes of ")?;
    let (_, memory) = memory.split_once(" but only ")?;
    let (available, memory) = memory.split_once(" bytes are available ")?;
    let (_, memory) = memory.split_once("System memory free now: ")?;
    let (free, _) = memory.split_once(" bytes.")?;
    Some(format!(
        "It needs {} to open. Isogaze can use {} now. The system has {} available. Close other apps and try again.",
        memory_size(needed.parse().ok()?),
        memory_size(available.parse().ok()?),
        memory_size(free.parse().ok()?),
    ))
}

fn memory_size(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.2} GiB", bytes as f64 / (1 << 30) as f64)
    } else if bytes >= 1 << 20 {
        format!("{:.0} MiB", bytes as f64 / (1 << 20) as f64)
    } else {
        format!("{bytes} bytes")
    }
}

pub(super) fn open_error_presentation(path: Option<&Path>, message: &str) -> OpenError {
    let technical = normalize_technical_error(message);
    let file_name = path
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .map(clean)
        .filter(|n| !n.is_empty());
    let target = file_name
        .as_deref()
        .map_or_else(|| "file".to_owned(), |name| format!("'{name}'"));
    if let Some(guidance) = memory_guidance(&technical) {
        return OpenError {
            file_name,
            summary: format!("Not enough memory to open {target}."),
            guidance,
            detail: technical,
        };
    }
    if technical.contains("missing required XML element <VTKFile>") {
        return OpenError {
            file_name,
            summary: format!("Could not open {target} — the file is empty."),
            guidance: "Choose a non-empty simulation file or project to open.".to_owned(),
            detail: technical,
        };
    }
    if technical.contains("XML syntax error:")
        || technical.contains("unexpected end of XML document")
        || technical.contains("XML attribute error:")
        || technical.contains("UTF-8 decoding error:")
    {
        return OpenError {
            file_name,
            summary: format!("Could not open {target} — the file is incomplete or damaged."),
            guidance: "Check that the file finished writing, or choose another simulation file."
                .to_owned(),
            detail: technical,
        };
    }
    OpenError {
        file_name,
        summary: format!("Could not open {target}."),
        guidance: status_summary(&technical),
        detail: technical,
    }
}

pub(super) fn status_presentation(message: &str, is_error: bool) -> (String, String) {
    if !is_error {
        return (status_summary(message), clean(message));
    }
    let technical = normalize_technical_error(message);
    if let Some(guidance) = memory_guidance(&technical) {
        return (guidance, technical);
    }
    if technical.contains("missing required XML element <VTKFile>") {
        let summary = "Could not open file: the file is empty.".to_owned();
        let detail = format!("{summary}\nDetail: {technical}");
        return (summary, detail);
    }
    if technical.contains("XML syntax error:")
        || technical.contains("unexpected end of XML document")
        || technical.contains("XML attribute error:")
        || technical.contains("UTF-8 decoding error:")
    {
        let summary = "Could not open file: the file is incomplete or damaged.".to_owned();
        let detail = format!("{summary}\nDetail: {technical}");
        return (summary, detail);
    }
    (status_summary(&technical), technical)
}

pub(super) fn status_summary(message: &str) -> String {
    if let Some(path) = message
        .strip_prefix("Loading ")
        .and_then(|path| path.strip_suffix("..."))
    {
        return format!("Loading {}…", short_project_path(Path::new(path)));
    }
    for prefix in ["Inspected project ", "Saved project to "] {
        if let Some(path) = message.strip_prefix(prefix) {
            return format!("{prefix}{}", short_project_path(Path::new(path)));
        }
    }
    clean(message)
}

pub(super) fn short_project_path(path: &Path) -> String {
    let name = path.file_name().and_then(|name| name.to_str());
    let parent = path
        .parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str());
    match (parent, name) {
        (Some(parent), Some(name)) => format!("…/{}/{}", clean(parent), clean(name)),
        (None, Some(name)) => clean(name),
        _ => clean(&path.display().to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_vtu_error_uses_plain_words_and_keeps_technical_detail() {
        let err = isogaze_core::vtk_xml::parse_vtu_ascii("", 1)
            .expect_err("empty vtu should fail to parse")
            .to_string();
        let (summary, detail) = status_presentation(&err, true);
        assert_eq!(summary, "Could not open file: the file is empty.");
        assert!(!summary.contains("VTKFile"));
        assert!(detail.contains("missing required XML element <VTKFile>"));
    }

    #[test]
    fn truncated_vtu_error_uses_plain_words_and_deduplicates_syntax_error() {
        let err = isogaze_core::vtk_xml::parse_vtu_ascii(
            "<VTKFile type=\"UnstructuredGrid\"><UnstructuredGrid><Piece",
            1,
        )
        .expect_err("truncated vtu should fail to parse")
        .to_string();
        let (summary, detail) = status_presentation(&err, true);
        assert_eq!(
            summary,
            "Could not open file: the file is incomplete or damaged."
        );
        assert!(detail.contains("XML syntax error:"));
        assert!(!detail.contains("syntax error: syntax error:"));
    }

    #[test]
    fn open_error_includes_file_name_and_guidance() {
        let empty = open_error_presentation(
            Some(Path::new("/tmp/empty.vtu")),
            "missing required XML element <VTKFile>",
        );
        assert_eq!(empty.file_name.as_deref(), Some("empty.vtu"));
        assert!(empty.summary.contains("empty.vtu"));
        assert!(empty.summary.contains("empty"));
        assert!(!empty.guidance.is_empty());
        assert!(empty.detail.contains("<VTKFile>"));

        let broken = open_error_presentation(
            Some(Path::new("/tmp/cut.vtu")),
            "XML syntax error: syntax error: tag not closed",
        );
        assert!(broken.summary.contains("cut.vtu"));
        assert!(broken.summary.contains("incomplete or damaged"));
        assert!(!broken.detail.contains("syntax error: syntax error:"));
    }

    #[test]
    fn memory_refusal_shows_requested_budget_and_system_memory() {
        let message = "refused: stress.frd needs 2147483648 bytes of decode memory but only 536870912 bytes are available (0 held by open sources, 536870912 total); the current source was left unchanged. System memory free now: 1073741824 bytes. Close other apps and try again";
        let error = open_error_presentation(Some(Path::new("stress.frd")), message);
        assert_eq!(error.summary, "Not enough memory to open 'stress.frd'.");
        assert_eq!(
            error.guidance,
            "It needs 2.00 GiB to open. Isogaze can use 512 MiB now. The system has 1.00 GiB available. Close other apps and try again."
        );
        assert_eq!(error.detail, message);
    }
}
