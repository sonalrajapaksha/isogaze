use eframe::egui::{
    self, Align2, Color32, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, pos2, vec2,
};
use isogaze_desktop::design::{
    Calibration, CellKind, Column, Control, ControlKind, ControlState, Notice, Palette, data_table,
    section,
};

use super::{button, buttons, field, group};

pub const PROBE_VALUE_PA: f64 = 101_824.204;
pub const PROBE_FRACTION: f32 = ((PROBE_VALUE_PA - 101_200.0) / 1_200.0) as f32;

const SCIENCE: [Color32; 7] = [
    Color32::from_rgb(49, 54, 149),
    Color32::from_rgb(61, 97, 171),
    Color32::from_rgb(69, 145, 189),
    Color32::from_rgb(113, 184, 193),
    Color32::from_rgb(183, 213, 171),
    Color32::from_rgb(235, 224, 132),
    Color32::from_rgb(250, 196, 89),
];

pub fn scene(ui: &mut Ui, p: Palette) -> Rect {
    let (rect, response) =
        ui.allocate_exact_size(ui.available_size().max(vec2(1.0, 1.0)), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "VTK 3D viewport"));
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, p.field);
    let center = rect.center() + vec2(34.0, 48.0);
    let scale = (rect.width() / 3.2).min(((rect.height() - 106.0) / 1.45).max(32.0));
    let project =
        |x: f32, y: f32, z: f32| center + vec2(x - 0.55 * y, 0.33 * x + 0.42 * y - z) * scale;
    for i in -6..=6 {
        let q = i as f32 / 6.0;
        let grid = Stroke::new(0.6, p.divider);
        painter.line_segment([project(-1.15, q, -0.32), project(1.15, q, -0.32)], grid);
        painter.line_segment(
            [
                project(q * 1.15, -1.0, -0.32),
                project(q * 1.15, 1.0, -0.32),
            ],
            grid,
        );
    }
    let rings: Vec<_> = (0..=20)
        .map(|i| {
            let t = i as f32 / 20.0;
            let (x, y, angle) = if t < 0.40 {
                (-1.04 + t * 1.7, 0.47, 0.0)
            } else if t < 0.76 {
                let a = (t - 0.40) / 0.36 * std::f32::consts::FRAC_PI_2;
                (-0.36 + 0.55 * a.sin(), -0.08 + 0.55 * a.cos(), a)
            } else {
                (0.19, -0.08 - (t - 0.76) * 3.3, std::f32::consts::FRAC_PI_2)
            };
            (0..16)
                .map(|j| {
                    let b = j as f32 / 16.0 * std::f32::consts::TAU;
                    project(
                        x + 0.19 * angle.sin() * b.cos(),
                        y + 0.19 * angle.cos() * b.cos(),
                        0.25 + 0.19 * b.sin(),
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let mut tiles = Vec::new();
    for i in 0..20 {
        for j in 0..16 {
            let next = (j + 1) % 16;
            let points = [
                rings[i][j],
                rings[i + 1][j],
                rings[i + 1][next],
                rings[i][next],
            ];
            let u = points[1] - points[0];
            let v = points[3] - points[0];
            if u.x * v.y - u.y * v.x > 0.0 {
                continue;
            }
            let index = (i * 6 / 20 + usize::from(j < 4)).min(6);
            let shade = 0.63 + 0.33 * (j as f32 / 16.0 * std::f32::consts::TAU).sin().abs();
            let depth = points.iter().map(|q| q.y).sum::<f32>();
            tiles.push((depth, points, shade_color(SCIENCE[6 - index], shade)));
        }
    }
    tiles.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, points, fill) in tiles {
        painter.add(Shape::convex_polygon(
            points.to_vec(),
            fill,
            Stroke::new(0.45, Color32::from_rgb(35, 54, 66)),
        ));
    }
    let mut mono = egui::TextStyle::Monospace.resolve(ui.style());
    mono.size = 12.0;
    let axes = rect.left_bottom() + vec2(29.0, -31.0);
    for (at, axis) in [
        (axes + vec2(24.0, 6.0), "X"),
        (axes + vec2(-14.0, 9.0), "Y"),
        (axes + vec2(0.0, -24.0), "Z"),
    ] {
        painter.line_segment([axes, at], Stroke::new(1.0, p.ink));
        painter.text(
            at + vec2(3.0, -7.0),
            Align2::LEFT_CENTER,
            axis,
            mono.clone(),
            p.ink,
        );
    }
    if rect.height() >= 220.0 {
        let width = (rect.width() * 0.27).clamp(148.0, 260.0);
        let origin = rect.right_bottom() - vec2(width + 24.0, 53.0);
        let ruler = Rect::from_min_size(origin, vec2(width, 30.0));
        for (i, fill) in SCIENCE.iter().enumerate() {
            let bin = width / SCIENCE.len() as f32;
            painter.rect_filled(
                Rect::from_min_size(origin + vec2(i as f32 * bin, -14.0), vec2(bin, 10.0)),
                0,
                *fill,
            );
        }
        painter.text(
            origin - vec2(0.0, 23.0),
            Align2::LEFT_BOTTOM,
            "PRESSURE / Pa",
            mono.clone(),
            p.ink,
        );
        Calibration::new(2, 10, PROBE_FRACTION).paint(
            &painter,
            ruler,
            p,
            &["101200", "101800", "102400"],
            mono,
        );
    }
    rect
}

fn shade_color(color: Color32, shade: f32) -> Color32 {
    let scale = |channel| (f32::from(channel) * shade).round() as u8;
    Color32::from_rgb(scale(color.r()), scale(color.g()), scale(color.b()))
}

pub fn catalog(ui: &mut Ui, p: Palette) {
    section(ui, "Catalog");
    field(ui, "Catalog filter", "", 260.0);
    ui.horizontal_wrapped(|ui| {
        ui.label("Sort");
        button(ui, p, "ID asc", ControlState::Selected);
        buttons(ui, p, &["ID desc", "Name"]);
        ui.weak("4 / 4 indexed · 1 selected");
    });
    group(ui, "Dataset · frames.pvd", |ui| {
        for (name, detail) in [
            ("Pressure", "Point scalar · Pa"),
            ("Velocity", "Point vector · m/s"),
            ("Cell volume", "Cell scalar · m³"),
            ("Mesh points", "Stored coordinates · m"),
        ] {
            ui.horizontal_wrapped(|ui| {
                let mut checked = name == "Pressure";
                ui.allocate_ui_with_layout(
                    [152.0, 32.0].into(),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.checkbox(&mut checked, name);
                    },
                );
                for (label, state) in [
                    ("Visible", ControlState::Selected),
                    ("Unlocked", ControlState::Ready),
                    ("Color", ControlState::Ready),
                ] {
                    Control { label, state }.show_kind(ui, p, ControlKind::Segment);
                }
                ui.label(detail);
            });
            ui.separator();
        }
    });
    group(ui, "Multiblock browser (.vtm)", |ui| {
        field(ui, "Path", "/cases/elbow/blocks.vtm", 290.0);
        ui.horizontal_wrapped(|ui| buttons(ui, p, &["Open hierarchy", "Cancel"]));
        field(ui, "Filter", "", 200.0);
        buttons(ui, p, &["+ Fluid regions", "Load more (2 / 5 shown)…"]);
    });
}

pub fn plot(ui: &mut Ui, p: Palette, compact: bool) {
    section(ui, "Pressure history");
    ui.label("Pressure / Pa · Point (0.421, 0.280, 0.135) m · Exact samples");
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), if compact { 202.0 } else { 340.0 }),
        Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    let plot = Rect::from_min_max(rect.min + vec2(61.0, 19.0), rect.max - vec2(18.0, 38.0));
    painter.rect_filled(rect, 0.0, p.field);
    for i in 0..=4 {
        let y = plot.bottom() - plot.height() * i as f32 / 4.0;
        painter.hline(plot.x_range(), y, Stroke::new(1.0, p.divider));
        painter.text(
            pos2(plot.left() - 7.0, y),
            Align2::RIGHT_CENTER,
            format!("{}", 101200 + 300 * i),
            egui::TextStyle::Monospace.resolve(ui.style()),
            p.ink,
        );
    }
    let samples: Vec<Pos2> = (0..=50)
        .map(|i| {
            let t = i as f32 / 50.0;
            let value = 0.52 + 0.28 * (t * 6.5).sin() + 0.13 * (t * 20.0).sin();
            pos2(
                plot.left() + t * plot.width(),
                plot.bottom() - value * plot.height(),
            )
        })
        .collect();
    painter.add(Shape::line(samples.clone(), Stroke::new(2.0, SCIENCE[2])));
    let selected = samples[23];
    painter.vline(selected.x, plot.y_range(), Stroke::new(1.0, p.accent));
    painter.circle_filled(selected, 4.0, p.accent);
    Calibration::new(5, 10, 23.0 / 50.0).paint(
        &painter,
        Rect::from_min_size(
            plot.left_bottom() + vec2(0.0, 4.0),
            vec2(plot.width(), 30.0),
        ),
        p,
        &["0.00", "0.20", "0.40", "0.60", "0.80", "1.00 s"],
        egui::TextStyle::Monospace.resolve(ui.style()),
    );
    group(ui, "Exact samples · select a row to seek", |ui| {
        data_table(
            ui,
            p,
            &[
                Column {
                    label: "Time (s)",
                    fraction: 120.0,
                    kind: CellKind::Decimal(3),
                },
                Column {
                    label: "Pressure",
                    fraction: 150.0,
                    kind: CellKind::Decimal(3),
                },
                Column {
                    label: "Unit",
                    fraction: 94.0,
                    kind: CellKind::Unit,
                },
                Column {
                    label: "Revision",
                    fraction: 160.0,
                    kind: CellKind::Unit,
                },
                Column {
                    label: "State",
                    fraction: 158.0,
                    kind: CellKind::Text,
                },
            ],
            &[
                &["0.440", "101887.235", "Pa", "011", "Available"],
                &["0.460", "101824.204", "Pa", "011", "Displayed"],
                &["0.480", "101793.843", "Pa", "011", "Available"],
            ],
            false,
        );
    });
    ui.label(RichText::new("Committed Slice · area 0.03142 m²").monospace());
}

pub fn analysis(ui: &mut Ui, p: Palette) {
    section(ui, "Analysis & Export");
    ui.label("/cases/elbow/frames.pvd · 51 frames");
    if ui.available_width() >= 960.0 {
        ui.columns(2, |cols| {
            operators(&mut cols[0], p);
            export(&mut cols[1], p);
        });
    } else {
        operators(ui, p);
        export(ui, p);
    }
}

fn operators(ui: &mut Ui, p: Palette) {
    group(ui, "Workflow operators", |ui| {
        for (label, value) in [
            ("Slice field", "pressure"),
            ("Normal and offset", "1, 0, 0 · 0.420 m"),
            ("Contour", "pressure · 101800 Pa"),
            ("Threshold", "pressure · 101500–102000 Pa"),
            ("Probe XYZ", "0.421, 0.280, 0.135 m"),
            ("History field", "pressure"),
        ] {
            field(ui, label, value, 230.0);
        }
        ui.horizontal_wrapped(|ui| {
            Control {
                label: "Run Workflow (Exact)",
                state: ControlState::Ready,
            }
            .show_kind(ui, p, ControlKind::Primary);
            button(ui, p, "Run Workflow (Preview)", ControlState::Ready);
        });
    });
}

fn export(ui: &mut Ui, p: Palette) {
    group(ui, "Project file", |ui| {
        field(ui, "File", "/cases/elbow/design.isogaze.json", 300.0);
        ui.horizontal_wrapped(|ui| buttons(ui, p, &["Save Project Atomic", "Safe Reopen & Run"]));
    });
    group(ui, "Exact export", |ui| {
        field(ui, "Directory", "/cases/elbow/out", 260.0);
        field(ui, "Prefix", "elbow", 260.0);
        ui.horizontal_wrapped(|ui| {
            for label in ["History CSV", "Slice CSV", "Figure SVG", "Figure PNG"] {
                ui.checkbox(&mut (label == "History CSV"), label);
            }
        });
        ui.checkbox(&mut false, "Confirm overwrite of existing destinations");
        Notice::OutOfDate("Run Exact to export current results.").show(ui, p);
        button(ui, p, "Export Exact Artifacts", ControlState::Disabled);
    });
}
