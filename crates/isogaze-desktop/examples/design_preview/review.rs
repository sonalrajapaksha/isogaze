use eframe::egui::{self, Frame, RichText, Ui};
use isogaze_desktop::design::{
    CellKind, Column, Control, ControlKind, ControlState, Metrics, Notice, Palette, ResultCurrency,
    Verdict, data_table, emphasis_label,
};

use super::{button, buttons, field, group};

const CHECKS: &[&[&str]] = &[
    &[
        "Continuity residual",
        "0.00032",
        "≤ 0.00100",
        "1",
        "Final normalized residual is within the convergence limit.",
    ],
    &[
        "Mass imbalance",
        "0.18",
        "≤ 0.50",
        "%",
        "Absolute imbalance relative to inlet mass flow.",
    ],
    &[
        "Pressure drop",
        "1187.42",
        "1140–1260",
        "Pa",
        "Computed between the inlet and outlet reference planes.",
    ],
];

const REPORT_COLUMNS: [Column<'static>; 5] = [
    column("Check", 166.0, CellKind::Label),
    column("Value", 112.0, CellKind::Decimal(5)),
    column("Limit", 104.0, CellKind::Decimal(5)),
    column("Unit", 56.0, CellKind::Unit),
    column("Reason", 258.0, CellKind::Text),
];

const fn column(label: &str, fraction: f32, kind: CellKind) -> Column<'_> {
    Column {
        label,
        fraction,
        kind,
    }
}

fn heading(ui: &mut Ui, p: Palette, label: &str, detail: &str, action: &str) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(detail).monospace().small().color(p.secondary));
            emphasis_label(ui, label, 28.0);
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            button(ui, p, action, ControlState::Ready);
        });
    });
    ui.separator();
    ui.add_space(8.0);
}

fn state_band(ui: &mut Ui, p: Palette, notice: Notice<'_>, reason: &str) {
    let ink = match notice {
        Notice::Current(Verdict::Pass) => p.pass,
        Notice::Current(Verdict::Fail) | Notice::Error(_) => p.fault,
        _ => p.accent,
    };
    Frame::new()
        .fill(p.chassis)
        .inner_margin(16.0)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new(notice.label())
                    .size(30.0)
                    .monospace()
                    .strong()
                    .color(ink),
            );
            ui.label(reason);
        });
}

pub fn status(ui: &mut Ui, p: Palette, _compact: bool) {
    heading(
        ui,
        p,
        "Pipeline Status",
        "ELBOW FLOW / STAGE STORE",
        "Refresh",
    );
    state_band(
        ui,
        p,
        Notice::OutOfDate(""),
        "Mesh request changed after revision 011. Run the project to update dependent stages.",
    );
    let stages: &[&[&str]] = &[
        &[
            "Geometry",
            "Reused",
            "fcb41fa0",
            "0.12",
            "s",
            "Inputs match",
        ],
        &[
            "Mesh",
            "Out of date",
            "e43cc072",
            "0.82",
            "s",
            "Element size changed",
        ],
        &[
            "Case",
            "Out of date",
            "24aeb7ac",
            "0.04",
            "s",
            "Mesh dependency changed",
        ],
        &[
            "Solve",
            "Out of date",
            "bba8231e",
            "6.24",
            "s",
            "Case dependency changed",
        ],
        &[
            "Verify",
            "Out of date",
            "0db27cf4",
            "0.05",
            "s",
            "Solve dependency changed",
        ],
    ];
    group(ui, "Stages · last run", |ui| {
        data_table(
            ui,
            p,
            &[
                column("Stage", 95.0, CellKind::Label),
                column("State", 112.0, CellKind::Text),
                column("Signature", 104.0, CellKind::Unit),
                column("Elapsed", 86.0, CellKind::Decimal(2)),
                column("Unit", 44.0, CellKind::Unit),
                column("Reason", 220.0, CellKind::Text),
            ],
            stages,
            false,
        );
    });
    group(ui, "Mesh evidence", |ui| {
        ui.monospace("e43cc0720a4d02a1   /cases/elbow/.isogaze/mesh/mesh.msh");
        measurements(
            ui,
            p,
            &[
                &["Previous element size", "2.000", "mm"],
                &["Requested element size", "1.500", "mm"],
            ],
            false,
        );
    });
}

pub fn report(ui: &mut Ui, p: Palette, compact: bool, guides: bool) {
    heading(
        ui,
        p,
        "Verification Report",
        "ELBOW FLOW / REVISION 011",
        "Reload Report",
    );
    let reason = "Mesh request changed. The values below belong to revision 011.";
    state_band(
        ui,
        p,
        Notice::verification(ResultCurrency::OutOfDate(reason), Verdict::Pass),
        reason,
    );
    if compact || ui.available_width() < 1040.0 {
        report_checks(ui, p, guides);
        report_evidence(ui, p, guides);
    } else {
        paired(
            ui,
            |ui| report_checks(ui, p, guides),
            |ui| report_evidence(ui, p, guides),
        );
    }
}

fn paired(ui: &mut Ui, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui)) {
    let width = ui.available_width();
    let right_width = 352.0;
    let gutter = 20.0;
    let left_width = width - right_width - gutter;
    let start = ui.cursor().min;
    let mut left_ui = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(
        start,
        egui::vec2(left_width, 0.0),
    )));
    left_ui.set_width(left_width);
    left(&mut left_ui);
    let mut right_ui = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(
        start + egui::vec2(left_width + gutter, 0.0),
        egui::vec2(right_width, 0.0),
    )));
    right_ui.set_width(right_width);
    right(&mut right_ui);
    ui.advance_cursor_after_rect(left_ui.min_rect().union(right_ui.min_rect()));
}

fn report_checks(ui: &mut Ui, p: Palette, guides: bool) {
    group(
        ui,
        if guides {
            "Historical checks / alignment guides"
        } else {
            "Historical checks · revision 011"
        },
        |ui| {
            data_table(ui, p, &REPORT_COLUMNS, CHECKS, guides);
        },
    );
}

fn report_evidence(ui: &mut Ui, p: Palette, guides: bool) {
    group(ui, "Continuity residual · evidence", |ui| {
        measurements(
            ui,
            p,
            &[
                &["Final iteration", "240", "1"],
                &["Initial residual", "0.08142", "1"],
                &["Final normalized residual", "0.00032", "1"],
            ],
            guides,
        );
    });
}

fn measurements(ui: &mut Ui, p: Palette, rows: &[&[&str]], guides: bool) {
    data_table(
        ui,
        p,
        &[
            column("Measurement", 212.0, CellKind::Label),
            column("Value", 110.0, CellKind::Decimal(5)),
            column("Unit", 54.0, CellKind::Unit),
        ],
        rows,
        guides,
    );
}

pub fn compare(ui: &mut Ui, p: Palette, _compact: bool) {
    heading(
        ui,
        p,
        "Iteration Comparison",
        "BASELINE A / CANDIDATE B",
        "Swap A and B",
    );
    for (prefix, path, load, current, state) in [
        (
            "A · Baseline",
            "/cases/elbow/mesh-2mm/project.json",
            "Load A",
            "Set A = Current",
            Notice::OutOfDate("Mesh request changed."),
        ),
        (
            "B · Candidate",
            "/cases/elbow/mesh-1p5mm/project.json",
            "Load B",
            "Set B = Current",
            Notice::Current(Verdict::Pass),
        ),
    ] {
        ui.horizontal_wrapped(|ui| {
            field(ui, prefix, path, 290.0);
            buttons(ui, p, &[load, current]);
        });
        state.show(ui, p);
    }
    ui.checkbox(&mut true, "Show changed inputs only");
    let inputs: &[&[&str]] = &[&["Element size", "2.000", "1.500", "−0.500", "mm", "Changed"]];
    let metrics: &[&[&str]] = &[
        &[
            "Pressure drop",
            "1187.42",
            "1204.55",
            "+17.13",
            "Pa",
            "Historical baseline",
        ],
        &[
            "Mass imbalance",
            "0.18",
            "0.11",
            "−0.07",
            "%",
            "Historical baseline",
        ],
    ];
    for (label, data) in [("Changed inputs", inputs), ("Results", metrics)] {
        group(ui, label, |ui| {
            data_table(
                ui,
                p,
                &[
                    column("Quantity", 145.0, CellKind::Label),
                    column("A · historical", 108.0, CellKind::Decimal(3)),
                    column("B · current", 108.0, CellKind::Decimal(3)),
                    column("Delta", 88.0, CellKind::Decimal(3)),
                    column("Unit", 58.0, CellKind::Unit),
                    column("Status", 135.0, CellKind::Text),
                ],
                data,
                false,
            );
        });
    }
}

pub fn agent(ui: &mut Ui, p: Palette, compact: bool) {
    heading(
        ui,
        p,
        "Agent Review",
        "ELBOW FLOW / PROPOSAL P0001",
        "Refresh",
    );
    ui.horizontal(|ui| {
        ui.label(RichText::new("Refine elbow mesh").size(20.0).strong());
        ui.label(RichText::new("PENDING").monospace().color(p.accent));
    });
    ui.label(
        "Refine the mesh near the elbow to resolve the pressure drop with a smaller element size.",
    );
    ui.weak("/cases/elbow/project.json");
    if compact || ui.available_width() < 1040.0 {
        proposal_changes(ui, p);
        engineer_decision(ui, p);
    } else {
        paired(
            ui,
            |ui| proposal_changes(ui, p),
            |ui| engineer_decision(ui, p),
        );
    }
    ui.add_space(Metrics::GAP);
    ui.collapsing("Agent journal", |ui| {
        ui.monospace("14:32:16  proposal_submit   Pending   worker/mesh-study");
        ui.monospace("14:29:41  verify_report     Read      revision 011");
    });
}

fn proposal_changes(ui: &mut Ui, p: Palette) {
    group(ui, "Proposed changes", |ui| {
        data_table(
            ui,
            p,
            &[
                column("Input", 175.0, CellKind::Label),
                column("Before", 98.0, CellKind::Decimal(3)),
                column("After", 98.0, CellKind::Decimal(3)),
                column("Unit", 56.0, CellKind::Unit),
                column("Rationale", 230.0, CellKind::Text),
            ],
            &[
                &[
                    "Mesh · element size",
                    "2.000",
                    "1.500",
                    "mm",
                    "Refine near-wall cells",
                ],
                &[
                    "Case · inlet speed",
                    "4.000",
                    "4.200",
                    "m/s",
                    "Update inlet boundary condition",
                ],
            ],
            false,
        );
    });
}

fn engineer_decision(ui: &mut Ui, p: Palette) {
    group(ui, "Engineer decision", |ui| {
        field(ui, "Engineer", "", 206.0);
        field(ui, "Reason", "", 206.0);
        ui.checkbox(&mut false, "I reviewed the complete changes and units");
        for (label, kind, missing, accessible_name) in [
            (
                "Approve Proposal",
                ControlKind::Primary,
                "Enter your name and confirm the review.",
                "Approve selected proposal",
            ),
            (
                "Reject Proposal",
                ControlKind::Secondary,
                "Enter your name and a rejection reason.",
                "Reject selected proposal",
            ),
        ] {
            ui.horizontal(|ui| {
                let response = ui
                    .allocate_ui_with_layout(
                        egui::vec2(132.0, Metrics::CONTROL),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            Control {
                                label,
                                state: ControlState::Disabled,
                            }
                            .show_kind(ui, p, kind)
                        },
                    )
                    .inner;
                ui.ctx().accesskit_node_builder(response.id, |node| {
                    node.set_label(accessible_name);
                    node.set_description(missing);
                });
                ui.add(egui::Label::new(RichText::new(missing).weak()).wrap());
            });
        }
    });
}

pub fn specimen_table(ui: &mut Ui, p: Palette) {
    data_table(ui, p, &REPORT_COLUMNS, &CHECKS[..1], false);
}
