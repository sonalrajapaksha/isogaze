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
