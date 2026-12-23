use super::*;
use crate::design::{Control, ControlKind, ControlState, Metrics, Palette, emphasis_label};

impl DesktopTabViewer<'_> {
    pub(super) fn ui_catalog(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        emphasis_label(ui, "Catalog", Metrics::SECTION);
        self.multiblock_browser.ui(ui);
        ui.horizontal_wrapped(|ui| {
            let lbl = ui.label("Catalog filter:");
            let width = ui.available_width().clamp(76.0, 300.0);
            let resp = ui
                .add(egui::TextEdit::singleline(self.catalog_filter).desired_width(width))
                .labelled_by(lbl.id);
            ctx.accesskit_node_builder(resp.id, |node| {
                node.set_label("Catalog filter");
            });
            self.a11y.filter_node = describe_accesskit_node(ctx, resp.id);
        });

        ui.horizontal_wrapped(|ui| {
            for (sort, label, accessible_name) in [
                (SortOrder::IdAsc, "ID asc", "ID ↑"),
                (SortOrder::IdDesc, "ID desc", "ID ↓"),
                (SortOrder::NameAsc, "Name", "Name"),
            ] {
                let control = Control {
                    label,
                    state: if *self.catalog_sort == sort {
                        ControlState::Selected
                    } else {
                        ControlState::Ready
                    },
                };
                let button = control.show_kind(ui, Palette::for_ui(ui), ControlKind::Segment);
                ctx.accesskit_node_builder(button.id, |node| node.set_label(accessible_name));
                if button.clicked() {
                    *self.catalog_sort = sort;
                }
            }
        });

        let probe = self
            .catalog
            .fetch_page(self.catalog_filter, *self.catalog_sort, 0, 1);
        let idx_badge = if probe.indexed_complete {
            "Indexed"
        } else {
            "Indexing incomplete"
        };
        let viewport_width = ui.clip_rect().right() - ui.cursor().left() - 8.0;
        ui.allocate_ui_with_layout(
            egui::vec2(viewport_width.max(1.0), 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.add(
                    egui::Label::new(format!(
                        "Matched: {} / {} ({idx_badge}) · Sel: {}",
                        probe.total_matched,
                        probe.total_entries,
                        self.catalog.selected_ids().len()
                    ))
                    .wrap(),
                );
            },
        );
        ui.separator();

        let mut drawn = 0usize;
        let row_h = Metrics::CONTROL;
        egui::ScrollArea::vertical()
            .id_salt("catalog_virtual_scroll")
            .auto_shrink([false, false])
            .show_rows(ui, row_h, probe.total_matched, |ui, row_range| {
                let page = self.catalog.fetch_page(
                    self.catalog_filter,
                    *self.catalog_sort,
                    row_range.start,
                    row_range.len().max(1),
                );
                for row in page.rows {
                    drawn += 1;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        let mut sel = row.selected;
                        let sel_label = if row.selected {
                            format!("[SEL] {}", row.name)
                        } else {
                            row.name.clone()
                        };
                        let show_detail = viewport_width > 440.0;
                        let label_width = (viewport_width - 134.0)
                            .clamp(42.0, if show_detail { 190.0 } else { 320.0 });
                        let font = egui::TextStyle::Body.resolve(ui.style());
                        let ink = ui.visuals().text_color();
                        let text_width = (label_width - 30.0).max(12.0);
                        let visible =
                            ui.painter()
                                .layout_no_wrap(row.name.clone(), font.clone(), ink);
                        let caption = if visible.size().x > text_width {
                            let mut caption: String = row.name.chars().take(12).collect();
                            while ui
                                .painter()
                                .layout_no_wrap(format!("{caption}…"), font.clone(), ink)
                                .size()
                                .x
                                > text_width
                            {
                                if caption.pop().is_none() {
                                    break;
                                }
                            }
                            format!("{caption}…")
                        } else {
                            row.name.clone()
                        };
                        let cb = ui
                            .add_sized([label_width, row_h], egui::Checkbox::new(&mut sel, caption))
                            .on_hover_text(format!("{sel_label} · {}", row.detail));
                        ctx.accesskit_node_builder(cb.id, |node| node.set_label(sel_label));
                        if drawn == 1 {
                            self.a11y.checkbox_node = describe_accesskit_node(ctx, cb.id);
                        }
                        if cb.changed() {
                            self.catalog.set_selected(row.id, sel);
                            self.catalog.set_focused_id(Some(row.id));
                        }
                        let mut vis = row.visible;
                        let vis_label = if vis { "VIS" } else { "HID" };
                        if ui.toggle_value(&mut vis, vis_label).changed() {
                            self.catalog.set_visible(row.id, vis);
                        }
                        let mut locked = row.locked;
                        let lock_label = if locked { "LOCK" } else { "UNL" };
                        if ui.toggle_value(&mut locked, lock_label).changed() {
                            self.catalog.set_locked(row.id, locked);
                        }
                        if let Some((assoc, name)) = &row.field_binding
                            && ui.small_button("Color").clicked()
                        {
                            *self.active_field = Some((*assoc, name.clone()));
                            self.actions.rebuild_snapshot = true;
                        }
                        if show_detail {
                            ui.add(
                                egui::Label::new(egui::RichText::new(&row.detail).weak())
                                    .truncate(),
                            );
                        }
                    });
                }
            });
        *self.catalog_visible_rows_rendered = drawn;
    }
}
