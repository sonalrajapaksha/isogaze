use eframe::egui::{self, Rect, Sense, Stroke, Ui, pos2, vec2};

use super::{Metrics, Palette};

pub struct Column<'a> {
    pub label: &'a str,
    pub fraction: f32,
    pub kind: CellKind,
}

#[derive(Clone, Copy)]
pub enum CellKind {
    Label,
    Decimal(usize),
    Unit,
    Text,
}

pub fn data_table(ui: &mut Ui, p: Palette, columns: &[Column<'_>], rows: &[&[&str]], guides: bool) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let width = ui.available_width();
        let total: f32 = columns.iter().map(|column| column.fraction).sum();
        for index in 0..=rows.len() {
            let header = index == 0;
            let height = if header { Metrics::ROW } else { 44.0 };
            let (row, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
            let stripe = if header {
                p.chassis
            } else if index % 2 == 1 {
                p.field
            } else {
                p.panel
            };
            ui.painter().rect_filled(row, 0, stripe);
            ui.painter()
                .hline(row.x_range(), row.bottom(), Stroke::new(1.0, p.divider));
            let mut x = row.left();
            for (i, column) in columns.iter().enumerate() {
                let next_x = x + row.width() * column.fraction / total;
                let cell = Rect::from_min_max(
                    pos2(x + 10.0, row.top()),
                    pos2(next_x - 10.0, row.bottom()),
                );
                let text = if header {
                    column.label
                } else {
                    rows[index - 1][i]
                };
                let guide = draw_cell(ui, p, cell, text, column.kind, header);
                if guides {
                    let stroke = Stroke::new(1.0, p.accent.gamma_multiply(0.45));
                    ui.painter().vline(x, row.y_range(), stroke);
                    if let Some(anchor) = guide {
                        ui.painter().vline(anchor, row.y_range(), stroke);
                    }
                }
                x = next_x;
            }
            if guides {
                ui.painter().hline(
                    row.x_range(),
                    row.center().y,
                    Stroke::new(1.0, p.accent.gamma_multiply(0.25)),
                );
            }
        }
    });
}

fn draw_cell(
    ui: &mut Ui,
    p: Palette,
    cell: Rect,
    text: &str,
    kind: CellKind,
    header: bool,
) -> Option<f32> {
    let ink = if header || matches!(kind, CellKind::Unit) {
        p.secondary
    } else {
        p.ink
    };
    let font = if !header && matches!(kind, CellKind::Decimal(_) | CellKind::Unit) {
        egui::TextStyle::Monospace.resolve(ui.style())
    } else {
        egui::TextStyle::Body.resolve(ui.style())
    };
    let painter = ui.painter_at(cell);
    let wrap = if !header && matches!(kind, CellKind::Text) {
        cell.width()
    } else {
        f32::INFINITY
    };
    let galley = painter.layout(text.to_owned(), font, ink, wrap);
    let (x, anchor) = match kind {
        CellKind::Decimal(places) => {
            let mono = egui::TextStyle::Monospace.resolve(ui.style());
            let tail = format!(".{}", "0".repeat(places));
            let reserved = painter.layout_no_wrap(tail, mono.clone(), ink).size().x;
            let anchor = cell.right() - reserved;
            let x = if header {
                cell.right() - galley.size().x
            } else if let Some(prefix) = decimal_prefix(text) {
                anchor
                    - painter
                        .layout_no_wrap(prefix.to_owned(), mono, ink)
                        .size()
                        .x
            } else {
                cell.right() - galley.size().x
            };
            (x, Some(anchor))
        }
        _ => (cell.left(), None),
    };
    let x = x.max(cell.left());
    let position = pos2(x, cell.center().y - galley.size().y / 2.0);
    let overflow = galley.size().x > cell.right() - x + 0.5 || galley.size().y > cell.height();
    if header || matches!(kind, CellKind::Label) {
        painter.galley(position + vec2(0.29, 0.0), galley.clone(), ink);
    }
    painter.galley(position, galley, ink);
    let response = ui.interact(cell, ui.next_auto_id(), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    ui.skip_ahead_auto_ids(1);
    if overflow {
        response.on_hover_text(text);
    }
    anchor
}

fn decimal_prefix(value: &str) -> Option<&str> {
    let numeric = value.trim().strip_prefix("≤ ").unwrap_or(value.trim());
    if numeric.replace('−', "-").parse::<f64>().is_err() || numeric.contains(['e', 'E']) {
        return None;
    }
    Some(value.split_once('.').map_or(value, |(prefix, _)| prefix))
}

pub fn exact_number(ui: &mut Ui, value: &str, width: f32) -> egui::Response {
    let palette = Palette::for_ui(ui);
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let candidate_prefix = value
        .find(['.', 'e', 'E'])
        .map_or(value, |index| &value[..index]);
    let prefix = if value.parse::<f64>().is_ok() {
        ui.painter()
            .layout_no_wrap(candidate_prefix.to_owned(), font.clone(), palette.ink)
            .size()
            .x
    } else {
        0.0
    };
    let galley = ui
        .painter()
        .layout(value.to_owned(), font, palette.ink, width);
    let (slot, response) = ui.allocate_exact_size(
        vec2(width, galley.size().y.max(Metrics::CONTROL)),
        Sense::hover(),
    );
    let last_x = (slot.right() - galley.size().x).max(slot.left());
    let x = if prefix > 0.0 {
        (slot.left() + 46.0 - prefix).clamp(slot.left(), last_x)
    } else {
        last_x
    };
    ui.painter_at(slot).galley(
        pos2(x, slot.center().y - galley.size().y / 2.0),
        galley,
        palette.ink,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, value));
    response
}

pub fn field_label(ui: &mut Ui, caption: &str, size: egui::Vec2) -> egui::Response {
    let (slot, response) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter_at(slot);
    let ink = ui.visuals().text_color();
    let galley = painter.layout_no_wrap(
        caption.to_owned(),
        egui::TextStyle::Body.resolve(ui.style()),
        ink,
    );
    let position = pos2(slot.left(), slot.center().y - galley.size().y / 2.0);
    painter.galley(position + vec2(0.29, 0.0), galley.clone(), ink);
    painter.galley(position, galley, ink);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, caption));
    response
}

pub fn emphasis_label(ui: &mut Ui, label: &str, size: f32) -> egui::Response {
    let mut font = egui::TextStyle::Body.resolve(ui.style());
    font.size = size;
    let ink = ui.visuals().text_color();
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, ink);
    let (rect, response) = ui.allocate_exact_size(galley.size() + vec2(1.0, 0.0), Sense::hover());
    ui.painter()
        .galley(rect.min + vec2(0.29, 0.0), galley.clone(), ink);
    ui.painter().galley(rect.min, galley, ink);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, label));
    response
}

pub struct ReviewCell {
    text: String,
    detail: Option<String>,
    semantic: Option<String>,
    color: Option<egui::Color32>,
    emphasis: bool,
}

impl ReviewCell {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            detail: None,
            semantic: None,
            color: None,
            emphasis: false,
        }
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn semantic(mut self, label: impl Into<String>) -> Self {
        self.semantic = Some(label.into());
        self
    }

    pub fn color(mut self, color: egui::Color32) -> Self {
        self.color = Some(color);
        self
    }

    pub fn emphasis(mut self) -> Self {
        self.emphasis = true;
        self
    }
}

pub fn review_table<const N: usize>(
    ui: &mut Ui,
    columns: &[Column<'_>; N],
    rows: &[[ReviewCell; N]],
    names: Option<&[String]>,
    selected: Option<usize>,
) -> Option<usize> {
    let palette = Palette::for_ui(ui);
    let row_width = ui.available_width().max(1.0);
    let total: f32 = columns.iter().map(|column| column.fraction).sum();
    let widths = columns
        .each_ref()
        .map(|column| row_width * column.fraction / total);
    let mut chosen = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for index in 0..=rows.len() {
            let header = index == 0;
            let row = index.checked_sub(1);
            let text_widths = widths.map(|width| (width - 12.0).max(1.0));
            let galleys = std::array::from_fn::<_, N, _>(|cell| {
                let data = row.map(|index| &rows[index][cell]);
                let text = data.map_or(columns[cell].label, |value| value.text.as_str());
                let numeric =
                    !header && matches!(columns[cell].kind, CellKind::Unit | CellKind::Decimal(_));
                let font = if numeric {
                    egui::TextStyle::Monospace
                } else {
                    egui::TextStyle::Body
                }
                .resolve(ui.style());
                let color = data.and_then(|value| value.color).unwrap_or(if header {
                    palette.secondary
                } else {
                    palette.ink
                });
                ui.painter()
                    .layout(text.to_owned(), font, color, text_widths[cell])
            });
            let height = galleys
                .iter()
                .map(|galley| galley.size().y + 8.0)
                .fold(Metrics::ROW, f32::max);
            let (rect, response) = ui.allocate_exact_size(vec2(row_width, height), Sense::hover());
            let active = !header && row == selected;
            let fill = if header {
                palette.chassis
            } else if active {
                palette.selected
            } else if index % 2 == 0 {
                palette.panel
            } else {
                palette.field
            };
            ui.painter().rect_filled(rect, 0, fill);
            ui.painter().hline(
                rect.x_range(),
                rect.bottom(),
                Stroke::new(Metrics::DIVIDER, palette.divider),
            );
            if active {
                ui.painter().vline(
                    rect.left() + 1.0,
                    rect.y_range(),
                    Stroke::new(2.0, palette.accent),
                );
            }
            let mut x = rect.left();
            for (cell, galley) in galleys.into_iter().enumerate() {
                let width = widths[cell];
                let bounds =
                    Rect::from_min_size(pos2(x + 6.0, rect.top()), vec2(text_widths[cell], height));
                let data = row.map(|index| &rows[index][cell]);
                let detail = data.and_then(|value| value.detail.as_deref());
                let name = (cell == 0)
                    .then(|| row.and_then(|index| names.and_then(|names| names.get(index))))
                    .flatten();
                let galley_text = galley.text().to_owned();
                let is_number = !header && matches!(columns[cell].kind, CellKind::Decimal(_));
                let x_text = if header && matches!(columns[cell].kind, CellKind::Decimal(_)) {
                    (bounds.right() - galley.size().x).max(bounds.left())
                } else if is_number {
                    let prefix = galley_text
                        .find(['.', 'e', 'E'])
                        .map_or(galley_text.as_str(), |index| &galley_text[..index]);
                    let mono = egui::TextStyle::Monospace.resolve(ui.style());
                    let prefix_width = ui
                        .painter()
                        .layout_no_wrap(prefix.to_owned(), mono, palette.ink)
                        .size()
                        .x;
                    let right = (bounds.right() - galley.size().x).max(bounds.left());
                    if galley_text.parse::<f64>().is_ok() {
                        (bounds.left() + bounds.width() * 0.45 - prefix_width)
                            .clamp(bounds.left(), right)
                    } else {
                        right
                    }
                } else {
                    bounds.left()
                };
                let point = pos2(x_text, bounds.center().y - galley.size().y * 0.5);
                let painter = ui.painter_at(bounds);
                if header || data.is_some_and(|value| value.emphasis) {
                    painter.galley(point + vec2(0.29, 0.0), galley.clone(), palette.ink);
                }
                painter.galley(point, galley, palette.ink);

                let sense = if name.is_some() || detail.is_some() {
                    Sense::click()
                } else {
                    Sense::hover()
                };
                let response = ui.interact(bounds, response.id.with(cell), sense);
                let semantic = name
                    .map(String::as_str)
                    .or(data.and_then(|value| value.semantic.as_deref()))
                    .unwrap_or(&galley_text);
                response.widget_info(|| {
                    if name.is_some() {
                        egui::WidgetInfo::selected(egui::Role::Button, true, active, semantic)
                    } else {
                        egui::WidgetInfo::labeled(
                            if detail.is_some() {
                                egui::Role::Button
                            } else {
                                egui::Role::Label
                            },
                            true,
                            semantic,
                        )
                    }
                });
                if name.is_some() && response.clicked() {
                    chosen = row;
                } else if let Some(detail) = detail {
                    ui.ctx().accesskit_node_builder(response.id, |node| {
                        node.set_value(detail);
                        node.set_description(detail);
                    });
                    if response.clicked() {
                        ui.ctx().copy_text(detail.to_owned());
                    }
                    if response.has_focus() {
                        response.show_tooltip_text(detail);
                    }
                    response.clone().on_hover_text(detail);
                }
                super::focus_ring(ui, &response, palette);
                x += width;
            }
        }
    });
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_prefix_counts_signs_and_limits_without_altering_value() {
        assert_eq!(decimal_prefix("−0.500"), Some("−0"));
        assert_eq!(decimal_prefix("≤ 0.00100"), Some("≤ 0"));
        assert_eq!(decimal_prefix("42"), Some("42"));
        assert_eq!(decimal_prefix("1140–1260"), None);
    }
}
