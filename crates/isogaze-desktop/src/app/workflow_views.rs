use super::*;

impl DesktopTabViewer<'_> {
    pub(super) fn ui_plot(&mut self, ui: &mut egui::Ui) {
        self.ui_field_charts(ui);
        if self.active_dataset.is_some()
            && self.committed_workflow.is_none()
            && self.time_series.is_none()
        {
            return;
        }
        let hook_ctx = HookContext {
            source_path: self.source_path,
            opened_source: self.opened_source,
            dataset: self.active_dataset,
            time_series: self.time_series,
            graph_revision: self.outline.committed_revision(),
            graph_outputs: self.committed_outputs.map(|s| &s.output),
            workflow_project: self.workflow_project,
            workflow_outputs: self.committed_workflow,
            last_export_artifacts: self.last_export_artifacts,
            active_field: self.active_field.as_ref().map(|(a, n)| (*a, n.as_str())),
            last_pick: self.last_pick.as_ref(),
            displayed_time: self.time_display.displayed_time,
            requested_time: self.time_display.requested_time,
            is_stale: self.is_stale,
            quality: self.committed_quality,
        };
        if self.hook_caps.plot_panel {
            let actions = self.hooks.ui_plot(ui, &hook_ctx);
            self.actions.hook_actions.extend(actions);
            return;
        }
        ui.heading("Linked Plot");
        ui.label("No workflow history has been computed.");
        if let Some(series) = self.time_series {
            ui.separator();
            ui.strong(format!(
                "Loaded TimeSeries ({} frames)",
                series.frames.len()
            ));
            if let Ok(hist) = series.probe_pressure_history([0.5, 0.5, 0.5]) {
                ui.label("Center-point [0.5, 0.5, 0.5] pressure preview:");
                for sample in &hist.samples {
                    ui.monospace(format!(
                        "t={:.3} -> pressure={:.4} (gen {})",
                        sample.time, sample.value, sample.source_generation
                    ));
                }
            }
        }
    }

    pub(super) fn ui_analysis(&mut self, ui: &mut egui::Ui) {
        let hook_ctx = HookContext {
            source_path: self.source_path,
            opened_source: self.opened_source,
            dataset: self.active_dataset,
            time_series: self.time_series,
            graph_revision: self.outline.committed_revision(),
            graph_outputs: self.committed_outputs.map(|s| &s.output),
            workflow_project: self.workflow_project,
            workflow_outputs: self.committed_workflow,
            last_export_artifacts: self.last_export_artifacts,
            active_field: self.active_field.as_ref().map(|(a, n)| (*a, n.as_str())),
            last_pick: self.last_pick.as_ref(),
            displayed_time: self.time_display.displayed_time,
            requested_time: self.time_display.requested_time,
            is_stale: self.is_stale,
            quality: self.committed_quality,
        };
        if self.hook_caps.analysis_panel {
            let actions = self.hooks.ui_analysis(ui, &hook_ctx);
            self.actions.hook_actions.extend(actions);
            return;
        }
        ui.heading("Analysis & Export");
        ui.label("Analysis, export and project commands are unavailable for this workflow.");
    }
}
