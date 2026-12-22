use eframe::egui::{self, RichText, Ui};
use isogaze_desktop::design::{
    ControlState, Notice, Palette, ResultCurrency, Verdict, measurement, section,
};

use super::{button, buttons, field, group};

fn table(ui: &mut Ui, id: &str, widths: &[f32], headers: &[&str], rows: &[&[&str]]) {
    egui::Grid::new(id)
        .spacing([8.0, 9.0])
        .striped(true)
        .show(ui, |ui| {
            for (row_index, row) in std::iter::once(headers)
                .chain(rows.iter().copied())
                .enumerate()
            {
                for ((text, width), header) in row.iter().zip(widths).zip(headers) {
                    let numeric = matches!(
                        *header,
                        "Value"
                            | "Limit"
                            | "Before"
                            | "After"
                            | "Elapsed"
                            | "A · historical"
                            | "B · current"
                    );
                    let align = if numeric {
                        egui::Align::Max
                    } else {
                        egui::Align::Min
                    };
                    ui.allocate_ui_with_layout(
                        [*width, 0.0].into(),
                        egui::Layout::top_down(align),
                        |ui| {
                            ui.set_width(*width);
                            let mut text = RichText::new(*text);
                            if row_index == 0 {
                                text = text.strong();
                            } else if numeric || matches!(*header, "Unit" | "Signature") {
                                text = text.monospace();
                            }
                            ui.add(egui::Label::new(text).wrap());
                        },
                    );
                }
                ui.end_row();
            }
        });
}

pub fn status(ui: &mut Ui, p: Palette, compact: bool) {
    section(ui, "Pipeline Status");
    ui.horizontal_wrapped(|ui| {
        button(ui, p, "Refresh", ControlState::Ready);
        ui.label("Elbow flow · /cases/elbow/project.json");
    });
    Notice::OutOfDate("Mesh request changed after revision 011. Run the project to update Solving and Verification.").show(ui, p);
    let stages: &[&[&str]] = &[
        &["Geometry", "Reused", "fcb41fa0", "0.12 s", "Inputs match"],
        &[
            "Mesh",
            "Out of date",
            "e43cc072",
            "0.82 s",
            "Element size changed",
        ],
        &[
            "Case",
            "Out of date",
            "24aeb7ac",
            "0.04 s",
            "Mesh dependency changed",
        ],
        &[
            "Solve",
            "Out of date",
            "bba8231e",
            "6.24 s",
            "Case dependency changed",
        ],
        &[
            "Verify",
            "Out of date",
            "0db27cf4",
            "0.05 s",
            "Solve dependency changed",
        ],
    ];
    group(ui, "Stages · last run", |ui| {
        if compact {
            for stage in stages {
                ui.horizontal_wrapped(|ui| {
                    button(
                        ui,
                        p,
                        stage[0],
                        if stage[0] == "Mesh" {
                            ControlState::Selected
                        } else {
                            ControlState::Ready
                        },
                    );
                    ui.label(stage[1]);
                    ui.monospace(stage[2]);
                    ui.monospace(stage[3]);
                    ui.label(stage[4]);
                });
            }
        } else {
            table(
                ui,
                "stages",
                &[160., 156., 164., 132., 280.],
                &["Stage", "State", "Signature", "Elapsed", "Reason"],
                stages,
            );
        }
    });
    group(ui, "Mesh evidence", |ui| {
        ui.monospace("Signature  e43cc0720a4d02a1");
        ui.label("Artifact · /cases/elbow/.isogaze/mesh/mesh.msh");
        measurement(ui, "Previous element size", "2.000", "mm");
        measurement(ui, "Requested element size", "1.500", "mm");
    });
}

pub fn report(ui: &mut Ui, p: Palette, compact: bool) {
    section(ui, "Verification Report");
    ui.horizontal_wrapped(|ui| {
        button(ui, p, "Reload Report", ControlState::Ready);
        ui.label("Elbow flow · revision 011");
    });
    Notice::verification(
        ResultCurrency::OutOfDate("Mesh request changed. The values below belong to revision 011."),
        Verdict::Pass,
    )
    .show(ui, p);
    let checks: &[&[&str]] = &[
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
    group(ui, "Historical checks · revision 011", |ui| {
        if compact {
            for row in checks {
                button(
                    ui,
                    p,
                    row[0],
                    if row[0] == "Continuity residual" {
                        ControlState::Selected
                    } else {
                        ControlState::Ready
                    },
                );
                ui.horizontal_wrapped(|ui| {
                    measurement(ui, "Value", row[1], row[3]);
                    ui.separator();
                    measurement(ui, "Limit", row[2], row[3]);
                });
                ui.label(format!("Reason  {}", row[4]));
                ui.separator();
            }
        } else {
            table(
                ui,
                "checks",
                &[184., 108., 144., 62., 360.],
                &["Check", "Value", "Limit", "Unit", "Reason"],
                checks,
            );
        }
    });
    group(ui, "Continuity residual · evidence", |ui| {
        measurement(ui, "Final iteration", "240", "");
        measurement(ui, "Initial residual", "0.08142", "1");
        measurement(ui, "Final normalized residual", "0.00032", "1");
    });
}

pub fn compare(ui: &mut Ui, p: Palette, compact: bool) {
    section(ui, "Iteration Comparison");
    ui.horizontal_wrapped(|ui| {
        buttons(
            ui,
            p,
            &["Swap A and B", "Set A = Current", "Set B = Current"],
        )
    });
    for (label, path, action, notice) in [
        (
            "Baseline A",
            "/cases/elbow/mesh-2mm/project.json",
            "Load A",
            Notice::OutOfDate("Mesh request changed."),
        ),
        (
            "Candidate B",
            "/cases/elbow/mesh-1p5mm/project.json",
            "Load B",
            Notice::Current(Verdict::Pass),
        ),
    ] {
        ui.horizontal_wrapped(|ui| {
            field(ui, label, path, 340.0);
            button(ui, p, action, ControlState::Ready);
        });
        notice.show(ui, p);
    }
    ui.checkbox(&mut true, "Show changed inputs only");
    let inputs: &[&[&str]] = &[&["Element size", "2.000 mm", "1.500 mm", "−0.500 mm"]];
    let metrics: &[&[&str]] = &[
        &[
            "Pressure drop",
            "1187.42 Pa",
            "1204.55 Pa",
            "+17.13 Pa · historical baseline",
        ],
        &[
            "Mass imbalance",
            "0.18 %",
            "0.11 %",
            "−0.07 pp · historical baseline",
        ],
    ];
    for (label, data) in [("Changed inputs", inputs), ("Results", metrics)] {
        group(ui, label, |ui| {
            if compact {
                for row in data {
                    ui.strong(row[0]);
                    ui.horizontal_wrapped(|ui| {
                        measurement(ui, "A · historical", row[1], "");
                        measurement(ui, "B · current", row[2], "");
                        ui.label(format!("Δ {}", row[3]));
                    });
                    ui.separator();
                }
            } else {
                table(
                    ui,
                    label,
                    &[168., 180., 180., 310.],
                    &[
                        "Quantity",
                        "A · historical",
                        "B · current",
                        "Δ B − A / status",
                    ],
                    data,
                );
            }
        });
    }
}

pub fn agent(ui: &mut Ui, p: Palette, compact: bool) {
    section(ui, "Agent Review");
    ui.horizontal_wrapped(|ui| {
        button(ui, p, "Refresh", ControlState::Ready);
        button(ui, p, "Refine elbow mesh · Pending", ControlState::Selected);
        ui.label("/cases/elbow/project.json");
    });
    group(ui, "Proposed changes", |ui| {
        ui.label("Refine the mesh near the elbow to resolve the pressure drop with a smaller element size.");
        let change: &[&[&str]] = &[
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
        ];
        if compact {
            for row in change {
                ui.strong(row[0]);
                ui.horizontal_wrapped(|ui| {
                    measurement(ui, "Before", row[1], row[3]);
                    measurement(ui, "After", row[2], row[3]);
                    ui.label(row[4]);
                });
            }
        } else {
            table(
                ui,
                "changes",
                &[200., 120., 120., 82., 320.],
                &["Input", "Before", "After", "Unit", "Rationale"],
                change,
            );
        }
    });
    group(ui, "Engineer decision", |ui| {
        if compact {
            ui.horizontal_wrapped(|ui| {
                field(ui, "Engineer", "", 124.0);
                field(ui, "Reason", "", 230.0);
            });
        } else {
            field(ui, "Engineer", "", 230.0);
            field(ui, "Reason", "", 360.0);
        }
        ui.checkbox(&mut false, "I reviewed the complete changes and units");
        ui.horizontal_wrapped(|ui| {
            button(ui, p, "Approve Proposal", ControlState::Disabled);
            button(ui, p, "Reject Proposal", ControlState::Disabled);
        });
        ui.weak("Enter your name and confirm review to approve. A reason is optional.");
    });
    group(ui, "Agent journal", |ui| {
        ui.monospace("14:32:16  proposal_submit   Pending   worker/mesh-study");
        ui.monospace("14:29:41  verify_report     Read      revision 011");
    });
}
