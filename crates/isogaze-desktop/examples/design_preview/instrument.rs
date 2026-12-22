use eframe::egui::{
    self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, pos2, vec2,
};
use isogaze_desktop::design::{ControlState, Notice, Palette, measurement, section};

use super::{button, buttons, field, group};

const SCIENCE: [Color32; 7] = [
    Color32::from_rgb(49, 54, 149),
    Color32::from_rgb(61, 97, 171),
    Color32::from_rgb(69, 145, 189),
    Color32::from_rgb(113, 184, 193),
    Color32::from_rgb(183, 213, 171),
    Color32::from_rgb(235, 224, 132),
    Color32::from_rgb(250, 196, 89),
];

pub fn viewport(ui: &mut Ui, p: Palette, compact: bool) {
    ui.horizontal_wrapped(|ui| {
        for (label, options) in [
            ("Pressure", &["Pressure", "Velocity"][..]),
            ("Surface", &["Surface", "Wireframe", "Points"][..]),
            ("Color map", &["Viridis", "Grayscale", "Cool to warm"][..]),
        ] {
            egui::ComboBox::from_id_salt(label)
                .width(72.0)
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for option in options {
                        ui.label(*option);
                    }
                });
        }
        ui.checkbox(&mut false, "Glyphs [G]");
        buttons(ui, p, &["Ortho [C]", "Reset [R]", "Pick [P]"]);
        if !compact {
            button(ui, p, "Cancel [X]", ControlState::Ready);
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.monospace("EXACT · rev 011");
        ui.separator();
        ui.weak("Point pressure · Pa");
    });
    let (rect, response) =
        ui.allocate_exact_size(ui.available_size().max(vec2(1.0, 1.0)), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "VTK 3D viewport"));
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, p.field);
    let center = rect.center() + vec2(12.0, 30.0);
    let scale = (rect.width() / 3.2).min(rect.height() / 1.75);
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
            if u.x * v.y - u.y * v.x < 0.0 {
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
    let mono = FontId::monospace(12.0);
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
    let legend = rect.right_bottom() + vec2(-152.0, -52.0);
    for (i, fill) in SCIENCE.iter().enumerate() {
        painter.rect_filled(
            Rect::from_min_size(legend + vec2(i as f32 * 20.0, 0.0), vec2(20.0, 8.0)),
            0,
            *fill,
        );
    }
    painter.text(
        legend - vec2(0.0, 7.0),
        Align2::LEFT_BOTTOM,
        "Pressure / Pa",
        mono.clone(),
        p.ink,
    );
    painter.text(
        legend + vec2(0.0, 13.0),
        Align2::LEFT_TOP,
        "101200     102400",
        mono,
        p.ink,
    );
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
                ui.checkbox(&mut checked, name);
                button(ui, p, "VIS", ControlState::Selected);
                buttons(ui, p, &["UNL", "Color"]);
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

pub fn pipeline(ui: &mut Ui, p: Palette, narrow: bool) {
    section(ui, "Pipeline");
    if narrow {
        ui.label("Filter search");
        ui.text_edit_singleline(&mut String::new());
    } else {
        field(ui, "Filter search", "", 260.0);
    }
    ui.horizontal_wrapped(|ui| {
        buttons(
            ui,
            p,
            &[
                "+ Surface",
                "+ Slice",
                "+ Contour",
                "+ Threshold",
                "+ Probe",
            ],
        )
    });
    group(ui, "Execution outline", |ui| {
        for (name, state) in [
            ("frames.pvd", "Committed"),
            ("Extract Surface", "Committed"),
            ("Slice Plane", "Draft"),
            ("Point Probe", "Committed"),
        ] {
            ui.horizontal_wrapped(|ui| {
                button(
                    ui,
                    p,
                    name,
                    if name == "Slice Plane" {
                        ControlState::Selected
                    } else {
                        ControlState::Ready
                    },
                );
                ui.label(state);
                if name == "Slice Plane" {
                    buttons(ui, p, &["Up", "Down", "Remove"]);
                }
            });
        }
    });
    group(ui, "Displayed · rev 011", |ui| {
        ui.weak("Slice Plane has draft edits.");
        ui.horizontal_wrapped(|ui| buttons(ui, p, &["Preview", "Run Exact"]));
    });
}

pub fn inspector(ui: &mut Ui, p: Palette, narrow: bool) {
    section(ui, "Inspector");
    ui.horizontal_wrapped(|ui| {
        button(ui, p, "Parameters", ControlState::Ready);
        button(ui, p, "Data & Probe", ControlState::Selected);
    });
    group(ui, "Quantitative pick", |ui| {
        measurement(ui, "Pressure", "101824.204", "Pa");
        measurement(ui, "Cell", "048 271", "");
        measurement(ui, "X", "0.421", "m");
        measurement(ui, "Y", "0.280", "m");
        measurement(ui, "Z", "0.135", "m");
        ui.weak("Interpolated · f64 · rev 011 · Exact");
    });
    group(ui, "Dataset metadata", |ui| {
        ui.label("VTK time series (.pvd)");
        measurement(ui, "Points", "254 160", "");
        measurement(ui, "Cells", "247 996", "");
        ui.label("Provenance · stored source arrays");
    });
    if !narrow {
        group(ui, "Parameters · Slice Plane", |ui| {
            field(ui, "Point scalar field", "pressure", 160.0);
            measurement(ui, "Normal", "1.000   0.000   0.000", "");
            measurement(ui, "Offset", "0.420", "m");
            ui.horizontal_wrapped(|ui| buttons(ui, p, &["Preview", "Run Exact"]));
        });
        group(ui, "Runtime & GPU", |ui| {
            ui.label("Metal · revision 011");
        });
    }
}

pub fn plot(ui: &mut Ui, p: Palette, compact: bool) {
    section(ui, "Pressure history");
    ui.label("Point (0.421, 0.280, 0.135) m · Exact samples");
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), if compact { 162.0 } else { 268.0 }),
        Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    let plot = Rect::from_min_max(rect.min + vec2(61.0, 19.0), rect.max - vec2(18.0, 24.0));
    painter.rect_filled(rect, 0.0, p.field);
    for i in 0..=4 {
        let y = plot.bottom() - plot.height() * i as f32 / 4.0;
        painter.hline(plot.x_range(), y, Stroke::new(1.0, p.divider));
        painter.text(
            pos2(plot.left() - 7.0, y),
            Align2::RIGHT_CENTER,
            format!("{}", 101200 + 300 * i),
            FontId::monospace(12.0),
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
    painter.text(
        rect.right_bottom() - vec2(14.0, 6.0),
        Align2::RIGHT_BOTTOM,
        "Time / s",
        FontId::monospace(12.0),
        p.ink,
    );
    group(ui, "Exact samples · select a row to seek", |ui| {
        for (i, row) in [
            "0.440 s      101887.235 Pa      rev 011",
            "0.460 s      101824.204 Pa      rev 011",
            "0.480 s      101793.843 Pa      rev 011",
        ]
        .iter()
        .enumerate()
        {
            button(
                ui,
                p,
                row,
                if i == 1 {
                    ControlState::Selected
                } else {
                    ControlState::Ready
                },
            );
        }
    });
    ui.label(RichText::new("Committed Slice · area 0.03142 m²").monospace());
}

pub fn analysis(ui: &mut Ui, p: Palette) {
    section(ui, "Analysis & Export");
    ui.label("/cases/elbow/frames.pvd · 51 frames");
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
            buttons(ui, p, &["Run Workflow (Exact)", "Run Workflow (Preview)"])
        });
    });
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
