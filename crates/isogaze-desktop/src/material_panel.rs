use crate::design::{Metrics, Palette, emphasis_label};
use eframe::egui;
use isogaze_pipeline::materials::{
    CustomSolidInput, FitResult, FitTargetLaw, MaterialOperatingConditions, MaterialRank,
    MaterialRecord, ResolvedMaterial, TestDataset, TestMode, TestPoint, build_custom_solid_record,
    builtin_library, fit_test_data, resolve_material,
};

pub struct MaterialPanelState {
    pub records: Vec<MaterialRecord>,
    pub selected_index: usize,
    pub operating_temp_k: String,
    pub thickness_m: String,
    pub custom_open: bool,
    pub custom_id: String,
    pub custom_name: String,
    pub custom_source: String,
    pub custom_condition: String,
    pub custom_scatter: String,
    pub custom_rank: MaterialRank,
    pub custom_young_gpa: String,
    pub custom_poisson: String,
    pub custom_density: String,
    pub custom_yield_mpa: String,
    pub custom_lower_bound: bool,
    pub custom_temp_min_k: String,
    pub custom_temp_max_k: String,
    pub custom_thick_min_mm: String,
    pub custom_thick_max_mm: String,
    pub status_message: Option<String>,
    pub error_message: Option<String>,
    pub fit_open: bool,
    pub fit_mode: TestMode,
    pub fit_law: FitTargetLaw,
    pub fit_young_gpa: String,
    pub fit_creep_stress_mpa: String,
    pub fit_compressibility_d1_per_pa: String,
    pub fit_table_text: String,
    pub fit_result: Option<FitResult>,
    pub fit_error: Option<String>,
}

impl Default for MaterialPanelState {
    fn default() -> Self {
        Self {
            records: builtin_library(),
            selected_index: 0,
            operating_temp_k: "294".into(),
            thickness_m: "0.003".into(),
            custom_open: false,
            custom_id: "customer-alloy".into(),
            custom_name: "Customer Alloy".into(),
            custom_source: "Customer test certificate".into(),
            custom_condition: "As received".into(),
            custom_scatter: "Lower bound of 5 coupons".into(),
            custom_rank: MaterialRank::CustomerMeasured,
            custom_young_gpa: "70.0".into(),
            custom_poisson: "0.33".into(),
            custom_density: "2700".into(),
            custom_yield_mpa: "240".into(),
            custom_lower_bound: true,
            custom_temp_min_k: "273.15".into(),
            custom_temp_max_k: "423.15".into(),
            custom_thick_min_mm: "1.0".into(),
            custom_thick_max_mm: "10.0".into(),
            status_message: None,
            error_message: None,
            fit_open: false,
            fit_mode: TestMode::Tension,
            fit_law: FitTargetLaw::MooneyRivlin,
            fit_young_gpa: "200.0".into(),
            fit_creep_stress_mpa: "100.0".into(),
            fit_compressibility_d1_per_pa: "2.0e-8".into(),
            fit_table_text:
                "0.05, 1.48e5\n0.10, 2.94e5\n0.18, 5.45e5\n0.26, 8.20e5\n0.34, 1.12e6\n0.42, 1.45e6"
                    .into(),
            fit_result: None,
            fit_error: None,
        }
    }
}

impl MaterialPanelState {
    pub fn selected_record(&self) -> Option<&MaterialRecord> {
        self.records.get(self.selected_index)
    }

    pub fn resolved_selected(&self) -> Option<ResolvedMaterial> {
        let record = self.selected_record()?;
        let conditions = MaterialOperatingConditions {
            operating_temperature_k: self.operating_temp_k.trim().parse::<f64>().ok(),
            thickness_m: self.thickness_m.trim().parse::<f64>().ok(),
        };
        resolve_material(record, &conditions).ok()
    }

    pub fn add_custom_from_form(&mut self) -> Result<(), String> {
        let young_gpa = self
            .custom_young_gpa
            .trim()
            .parse::<f64>()
            .map_err(|_| "Young's modulus (GPa) must be a number".to_owned())?;
        let poisson = self
            .custom_poisson
            .trim()
            .parse::<f64>()
            .map_err(|_| "Poisson's ratio must be a number".to_owned())?;
        let density = self
            .custom_density
            .trim()
            .parse::<f64>()
            .map_err(|_| "Density (kg/m^3) must be a number".to_owned())?;
        let yield_strength_pa = if self.custom_yield_mpa.trim().is_empty() {
            None
        } else {
            Some(
                self.custom_yield_mpa
                    .trim()
                    .parse::<f64>()
                    .map_err(|_| "Yield strength (MPa) must be a number".to_owned())?
                    * 1e6,
            )
        };
        let t_min = self
            .custom_temp_min_k
            .trim()
            .parse::<f64>()
            .map_err(|_| "Minimum temperature (K) must be a number".to_owned())?;
        let t_max = self
            .custom_temp_max_k
            .trim()
            .parse::<f64>()
            .map_err(|_| "Maximum temperature (K) must be a number".to_owned())?;
        let thickness_range_m = if self.custom_thick_min_mm.trim().is_empty()
            && self.custom_thick_max_mm.trim().is_empty()
        {
            None
        } else {
            let th_min = self
                .custom_thick_min_mm
                .trim()
                .parse::<f64>()
                .map_err(|_| "Minimum thickness (mm) must be a number".to_owned())?;
            let th_max = self
                .custom_thick_max_mm
                .trim()
                .parse::<f64>()
                .map_err(|_| "Maximum thickness (mm) must be a number".to_owned())?;
            Some([th_min * 1e-3, th_max * 1e-3])
        };

        let record = build_custom_solid_record(CustomSolidInput {
            id: self.custom_id.trim().to_owned(),
            name: self.custom_name.trim().to_owned(),
            source: self.custom_source.trim().to_owned(),
            condition: self.custom_condition.trim().to_owned(),
            scatter: self.custom_scatter.trim().to_owned(),
            rank: self.custom_rank,
            young_modulus_pa: young_gpa * 1e9,
            poisson_ratio: poisson,
            density_kg_m3: density,
            yield_strength_pa,
            strength_is_lower_bound: self.custom_lower_bound,
            thickness_range_m,
            temperature_range_k: [t_min, t_max],
        })
        .map_err(|error| error.to_string())?;

        if let Some(pos) = self.records.iter().position(|r| r.id == record.id) {
            self.records[pos] = record;
            self.selected_index = pos;
        } else {
            self.records.push(record);
            self.selected_index = self.records.len() - 1;
        }
        self.error_message = None;
        self.status_message = Some(format!(
            "Added custom material '{}'",
            self.records[self.selected_index].name
        ));
        Ok(())
    }

    pub fn run_fit_from_table(&mut self) -> Result<(), String> {
        let mut points = Vec::new();
        for (idx, line) in self.fit_table_text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = trimmed
                .split([',', '\t', ' '])
                .filter(|s| !s.is_empty())
                .collect();
            if parts.len() < 2 {
                let err = format!("Line {} needs two numbers: x, y", idx + 1);
                self.fit_error = Some(err.clone());
                return Err(err);
            }
            let x = match parts[0].parse::<f64>() {
                Ok(v) => v,
                Err(_) => {
                    let err = format!("Line {}: invalid x value '{}'", idx + 1, parts[0]);
                    self.fit_error = Some(err.clone());
                    return Err(err);
                }
            };
            let y = match parts[1].parse::<f64>() {
                Ok(v) => v,
                Err(_) => {
                    let err = format!("Line {}: invalid y value '{}'", idx + 1, parts[1]);
                    self.fit_error = Some(err.clone());
                    return Err(err);
                }
            };
            points.push(TestPoint { x, y });
        }
        let young_modulus_pa = match self.fit_law {
            FitTargetLaw::PlasticIsotropic
            | FitTargetLaw::PlasticKinematic
            | FitTargetLaw::PlasticCombined => match self.fit_young_gpa.trim().parse::<f64>() {
                Ok(gpa) if gpa.is_finite() && gpa > 0.0 => Some(gpa * 1e9),
                _ => {
                    let err = "Young's modulus (GPa) must be a positive number".to_owned();
                    self.fit_error = Some(err.clone());
                    return Err(err);
                }
            },
            _ => None,
        };
        let creep_stress_pa = match self.fit_law {
            FitTargetLaw::NortonCreep => match self.fit_creep_stress_mpa.trim().parse::<f64>() {
                Ok(mpa) if mpa.is_finite() && mpa > 0.0 => Some(mpa * 1e6),
                _ => {
                    let err = "Creep stress (MPa) must be a positive number".to_owned();
                    self.fit_error = Some(err.clone());
                    return Err(err);
                }
            },
            _ => None,
        };
        let compressibility_d1_per_pa = match self.fit_law {
            FitTargetLaw::NeoHooke
            | FitTargetLaw::MooneyRivlin
            | FitTargetLaw::Yeoh
            | FitTargetLaw::Ogden1
            | FitTargetLaw::ArrudaBoyce => {
                match self.fit_compressibility_d1_per_pa.trim().parse::<f64>() {
                    Ok(d1) if d1.is_finite() && d1 >= 0.0 => Some(d1),
                    _ => {
                        let err =
                            "Compressibility D1 (1/Pa) must be a non-negative number".to_owned();
                        self.fit_error = Some(err.clone());
                        return Err(err);
                    }
                }
            }
            _ => None,
        };
        let dataset = TestDataset {
            mode: self.fit_mode,
            target_law: self.fit_law,
            convention: None,
            young_modulus_pa,
            creep_stress_pa,
            compressibility_d1_per_pa,
            points,
        };
        match fit_test_data(&dataset) {
            Ok(result) => {
                self.fit_result = Some(result);
                self.fit_error = None;
                Ok(())
            }
            Err(err) => {
                self.fit_error = Some(err.to_string());
                Err(err.to_string())
            }
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, palette: Palette) {
        let ctx = ui.ctx().clone();
        egui::ScrollArea::vertical()
            .id_salt("materials_panel_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                emphasis_label(ui, "Materials library", Metrics::SECTION);
                ui.add_space(Metrics::UNIT);

                ui.horizontal(|ui| {
                    let label = ui.label("Material");
                    let current = self
                        .selected_record()
                        .map(|r| r.name.as_str())
                        .unwrap_or("None");
                    let combo = egui::ComboBox::from_id_salt("material_library_selector")
                        .selected_text(current)
                        .show_ui(ui, |ui| {
                            for (idx, record) in self.records.iter().enumerate() {
                                ui.selectable_value(
                                    &mut self.selected_index,
                                    idx,
                                    format!("{} ({})", record.name, record.id),
                                );
                            }
                        })
                        .response
                        .labelled_by(label.id);
                    ctx.accesskit_node_builder(combo.id, |node| node.set_label("Material"));
                });

                ui.add_space(Metrics::UNIT);
                ui.horizontal(|ui| {
                    let temp_label = ui.label("Operating temperature (K)");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.operating_temp_k).desired_width(90.0),
                    )
                    .labelled_by(temp_label.id);
                    let thick_label = ui.label("Thickness (m)");
                    ui.add(egui::TextEdit::singleline(&mut self.thickness_m).desired_width(90.0))
                        .labelled_by(thick_label.id);
                });

                if let Some(record) = self.selected_record().cloned() {
                    ui.add_space(Metrics::GAP);
                    ui.label(format!("Source: {}", record.source_summary));
                    ui.label(format!("License: {}", record.license));
                    ui.label(format!("Condition: {}", record.default_condition));
                    ui.label(format!("Rank: {}", record.rank.label()));

                    if let Some(resolved) = self.resolved_selected() {
                        if !resolved.warnings.is_empty() {
                            ui.add_space(Metrics::UNIT);
                            for warning in &resolved.warnings {
                                ui.colored_label(palette.caution, format!("Warning: {warning}"));
                            }
                        }
                        ui.add_space(Metrics::UNIT);
                        emphasis_label(ui, "Resolved values", Metrics::BODY);
                        egui::Grid::new("material_properties_grid")
                            .striped(true)
                            .show(ui, |ui| {
                                ui.strong("Property");
                                ui.strong("Value");
                                ui.strong("Unit");
                                ui.strong("Lower bound");
                                ui.end_row();
                                for (key, val) in &record.properties {
                                    let shown =
                                        resolved.scalars.get(key).copied().unwrap_or(val.value);
                                    ui.label(key);
                                    ui.monospace(format_number(shown));
                                    ui.label(&val.unit);
                                    ui.label(if val.is_lower_bound { "Yes" } else { "No" });
                                    ui.end_row();
                                }
                            });

                        if !record.curves.is_empty() {
                            ui.add_space(Metrics::UNIT);
                            emphasis_label(ui, "Curves", Metrics::BODY);
                            for curve in &record.curves {
                                ui.label(format!(
                                    "{}: {} points, valid [{}, {}] {}",
                                    curve.name,
                                    curve.points.len(),
                                    format_number(curve.valid_x_range.min),
                                    format_number(curve.valid_x_range.max),
                                    curve.valid_x_range.unit
                                ));
                            }
                        }
                    }
                }

                ui.add_space(Metrics::GAP);
                ui.separator();
                ui.add_space(Metrics::UNIT);
                ui.toggle_value(&mut self.custom_open, "Enter custom material");

                if self.custom_open {
                    ui.add_space(Metrics::UNIT);
                    egui::Grid::new("custom_material_form").show(ui, |ui| {
                        let id_lbl = ui.label("ID");
                        ui.text_edit_singleline(&mut self.custom_id)
                            .labelled_by(id_lbl.id);
                        ui.end_row();

                        let name_lbl = ui.label("Name");
                        ui.text_edit_singleline(&mut self.custom_name)
                            .labelled_by(name_lbl.id);
                        ui.end_row();

                        let src_lbl = ui.label("Source");
                        ui.text_edit_singleline(&mut self.custom_source)
                            .labelled_by(src_lbl.id);
                        ui.end_row();

                        let cond_lbl = ui.label("Condition");
                        ui.text_edit_singleline(&mut self.custom_condition)
                            .labelled_by(cond_lbl.id);
                        ui.end_row();

                        let scat_lbl = ui.label("Scatter");
                        ui.text_edit_singleline(&mut self.custom_scatter)
                            .labelled_by(scat_lbl.id);
                        ui.end_row();

                        let rank_lbl = ui.label("Rank");
                        let rank_combo = egui::ComboBox::from_id_salt("custom_material_rank")
                            .selected_text(self.custom_rank.label())
                            .show_ui(ui, |ui| {
                                for candidate in MaterialRank::ALL {
                                    ui.selectable_value(
                                        &mut self.custom_rank,
                                        candidate,
                                        candidate.label(),
                                    );
                                }
                            })
                            .response
                            .labelled_by(rank_lbl.id);
                        ctx.accesskit_node_builder(rank_combo.id, |node| {
                            node.set_label("Material rank")
                        });
                        ui.end_row();

                        let e_lbl = ui.label("Young's modulus (GPa)");
                        ui.text_edit_singleline(&mut self.custom_young_gpa)
                            .labelled_by(e_lbl.id);
                        ui.end_row();

                        let nu_lbl = ui.label("Poisson's ratio");
                        ui.text_edit_singleline(&mut self.custom_poisson)
                            .labelled_by(nu_lbl.id);
                        ui.end_row();

                        let rho_lbl = ui.label("Density (kg/m^3)");
                        ui.text_edit_singleline(&mut self.custom_density)
                            .labelled_by(rho_lbl.id);
                        ui.end_row();

                        let sy_lbl = ui.label("Yield strength (MPa)");
                        ui.text_edit_singleline(&mut self.custom_yield_mpa)
                            .labelled_by(sy_lbl.id);
                        ui.end_row();

                        ui.label("Strength basis");
                        ui.checkbox(&mut self.custom_lower_bound, "Lower bound");
                        ui.end_row();

                        let tmin_lbl = ui.label("Temperature min (K)");
                        ui.text_edit_singleline(&mut self.custom_temp_min_k)
                            .labelled_by(tmin_lbl.id);
                        ui.end_row();

                        let tmax_lbl = ui.label("Temperature max (K)");
                        ui.text_edit_singleline(&mut self.custom_temp_max_k)
                            .labelled_by(tmax_lbl.id);
                        ui.end_row();

                        let thmin_lbl = ui.label("Thickness min (mm)");
                        ui.text_edit_singleline(&mut self.custom_thick_min_mm)
                            .labelled_by(thmin_lbl.id);
                        ui.end_row();

                        let thmax_lbl = ui.label("Thickness max (mm)");
                        ui.text_edit_singleline(&mut self.custom_thick_max_mm)
                            .labelled_by(thmax_lbl.id);
                        ui.end_row();
                    });

                    ui.add_space(Metrics::UNIT);
                    if ui.button("Add custom material").clicked()
                        && let Err(err) = self.add_custom_from_form()
                    {
                        self.error_message = Some(err);
                        self.status_message = None;
                    }
                    if let Some(msg) = &self.status_message {
                        ui.colored_label(palette.pass, msg);
                    }
                    if let Some(err) = &self.error_message {
                        ui.colored_label(palette.fault, err);
                    }
                }

                ui.add_space(Metrics::GAP);
                ui.separator();
                ui.add_space(Metrics::UNIT);
                ui.toggle_value(&mut self.fit_open, "Fit law from test data");

                if self.fit_open {
                    ui.add_space(Metrics::UNIT);
                    ui.horizontal(|ui| {
                        let mode_lbl = ui.label("Test mode");
                        let mode_cb = egui::ComboBox::from_id_salt("fit_test_mode")
                            .selected_text(test_mode_label(self.fit_mode))
                            .show_ui(ui, |ui| {
                                for m in [
                                    TestMode::Tension,
                                    TestMode::Biaxial,
                                    TestMode::Shear,
                                    TestMode::Creep,
                                    TestMode::Cyclic,
                                ] {
                                    ui.selectable_value(&mut self.fit_mode, m, test_mode_label(m));
                                }
                            })
                            .response
                            .labelled_by(mode_lbl.id);
                        ctx.accesskit_node_builder(mode_cb.id, |n| n.set_label("Test mode"));

                        let law_lbl = ui.label("Material law");
                        let law_cb = egui::ComboBox::from_id_salt("fit_target_law")
                            .selected_text(fit_law_label(self.fit_law))
                            .show_ui(ui, |ui| {
                                for l in [
                                    FitTargetLaw::NeoHooke,
                                    FitTargetLaw::MooneyRivlin,
                                    FitTargetLaw::Yeoh,
                                    FitTargetLaw::Ogden1,
                                    FitTargetLaw::ArrudaBoyce,
                                    FitTargetLaw::NortonCreep,
                                    FitTargetLaw::PlasticIsotropic,
                                    FitTargetLaw::PlasticKinematic,
                                    FitTargetLaw::PlasticCombined,
                                ] {
                                    ui.selectable_value(&mut self.fit_law, l, fit_law_label(l));
                                }
                            })
                            .response
                            .labelled_by(law_lbl.id);
                        ctx.accesskit_node_builder(law_cb.id, |n| n.set_label("Material law"));
                    });

                    ui.add_space(Metrics::UNIT);
                    ui.horizontal(|ui| match self.fit_law {
                        FitTargetLaw::PlasticIsotropic
                        | FitTargetLaw::PlasticKinematic
                        | FitTargetLaw::PlasticCombined => {
                            let lbl = ui.label("Young's modulus (GPa)");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.fit_young_gpa)
                                    .desired_width(90.0),
                            )
                            .labelled_by(lbl.id);
                        }
                        FitTargetLaw::NortonCreep => {
                            let lbl = ui.label("Creep stress (MPa)");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.fit_creep_stress_mpa)
                                    .desired_width(90.0),
                            )
                            .labelled_by(lbl.id);
                        }
                        FitTargetLaw::NeoHooke
                        | FitTargetLaw::MooneyRivlin
                        | FitTargetLaw::Yeoh
                        | FitTargetLaw::Ogden1
                        | FitTargetLaw::ArrudaBoyce => {
                            let lbl = ui.label("Compressibility D1 (1/Pa)");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.fit_compressibility_d1_per_pa)
                                    .desired_width(90.0),
                            )
                            .labelled_by(lbl.id);
                        }
                    });

                    ui.add_space(Metrics::UNIT);
                    ui.label(
                        "Test table (x = strain or time [s], y = stress [Pa] or creep strain):",
                    );
                    ui.add(
                        egui::TextEdit::multiline(&mut self.fit_table_text)
                            .desired_rows(5)
                            .desired_width(f32::INFINITY)
                            .font(egui::TextStyle::Monospace),
                    );
                    if ui.button("Fit material law").clicked() {
                        let _ = self.run_fit_from_table();
                    }
                    if let Some(err) = &self.fit_error {
                        ui.colored_label(palette.fault, err);
                    }
                    if let Some(fit) = &self.fit_result {
                        ui.add_space(Metrics::UNIT);
                        ui.label(&fit.detection_note);
                        ui.label(format!(
                            "Valid range: [{}, {}]   Rel. RMS error: {:.2}%   R^2: {:.4}",
                            format_number(fit.valid_range[0]),
                            format_number(fit.valid_range[1]),
                            fit.relative_rms_error * 100.0,
                            fit.r_squared
                        ));
                        let stab_color = if fit.stability_ok {
                            palette.pass
                        } else {
                            palette.fault
                        };
                        ui.colored_label(stab_color, &fit.stability_detail);
                        egui::Grid::new("material_fit_constants")
                            .striped(true)
                            .show(ui, |ui| {
                                ui.strong("Constant");
                                ui.strong("Fitted value");
                                ui.end_row();
                                for (k, v) in &fit.constants {
                                    ui.label(k);
                                    ui.monospace(format_number(*v));
                                    ui.end_row();
                                }
                            });
                        ui.add_space(Metrics::UNIT);
                        draw_fit_plot(ui, palette, fit);
                    }
                }
            });
    }
}

fn test_mode_label(mode: TestMode) -> &'static str {
    match mode {
        TestMode::Tension => "Tension",
        TestMode::Biaxial => "Equibiaxial",
        TestMode::Shear => "Shear",
        TestMode::Creep => "Creep",
        TestMode::Cyclic => "Cyclic",
    }
}

fn fit_law_label(law: FitTargetLaw) -> &'static str {
    match law {
        FitTargetLaw::NeoHooke => "Neo-Hooke",
        FitTargetLaw::MooneyRivlin => "Mooney-Rivlin",
        FitTargetLaw::Yeoh => "Yeoh",
        FitTargetLaw::Ogden1 => "Ogden (N=1)",
        FitTargetLaw::ArrudaBoyce => "Arruda-Boyce",
        FitTargetLaw::NortonCreep => "Norton creep",
        FitTargetLaw::PlasticIsotropic => "Plastic (isotropic)",
        FitTargetLaw::PlasticKinematic => "Plastic (kinematic)",
        FitTargetLaw::PlasticCombined => "Plastic (combined)",
    }
}

fn draw_fit_plot(ui: &mut egui::Ui, palette: Palette, fit: &FitResult) {
    let desired = egui::vec2(ui.available_width().clamp(220.0, 460.0), 160.0);
    let (rect, _) = ui.allocate_exact_size(desired, egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 3.0, palette.field);
    painter.rect_stroke(
        rect,
        3.0,
        egui::Stroke::new(1.0, palette.divider),
        egui::StrokeKind::Inside,
    );

    let all_pts = fit.measured_series.iter().chain(&fit.fitted_series);
    let (mut xmin, mut xmax, mut ymin, mut ymax) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for &[x, y] in all_pts {
        if x.is_finite() && y.is_finite() {
            xmin = xmin.min(x);
            xmax = xmax.max(x);
            ymin = ymin.min(y);
            ymax = ymax.max(y);
        }
    }
    if !xmin.is_finite() || xmax <= xmin || ymax <= ymin {
        return;
    }
    let pad = 16.0;
    let plot = rect.shrink(pad);
    let to_screen = |x: f64, y: f64| {
        let tx = ((x - xmin) / (xmax - xmin)) as f32;
        let ty = ((y - ymin) / (ymax - ymin)) as f32;
        egui::pos2(
            plot.left() + tx * plot.width(),
            plot.bottom() - ty * plot.height(),
        )
    };
    let line_pts: Vec<egui::Pos2> = fit
        .fitted_series
        .iter()
        .map(|&[x, y]| to_screen(x, y))
        .collect();
    if line_pts.len() >= 2 {
        painter.add(egui::Shape::line(
            line_pts,
            egui::Stroke::new(2.0, palette.accent),
        ));
    }
    for &[x, y] in &fit.measured_series {
        painter.circle_filled(to_screen(x, y), 3.5, palette.ink);
    }
}

fn format_number(value: f64) -> String {
    let abs = value.abs();
    if abs != 0.0 && !(1e-2..1e5).contains(&abs) {
        format!("{value:.3e}")
    } else {
        format!("{value:.4}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_resolves_builtin_warns_outside_range_and_adds_custom_material() {
        let mut panel = MaterialPanelState::default();
        let resolved = panel
            .resolved_selected()
            .expect("default material resolves");
        assert!(resolved.warnings.iter().any(|w| w.contains("estimate")));

        panel.operating_temp_k = "600".into();
        let warned = panel.resolved_selected().expect("out-of-range resolves");
        assert!(warned.warnings.len() >= 2);

        let count_before = panel.records.len();
        panel.add_custom_from_form().expect("custom material added");
        assert_eq!(panel.records.len(), count_before + 1);
        assert_eq!(
            panel.selected_record().map(|r| r.id.as_str()),
            Some("customer-alloy")
        );
        panel.operating_temp_k = "300".into();
        let custom_resolved = panel
            .resolved_selected()
            .expect("custom lower-bound material resolves");
        assert!(custom_resolved.warnings.is_empty());

        panel
            .run_fit_from_table()
            .expect("default fit table succeeds");
        let fit = panel.fit_result.as_ref().expect("fit result populated");
        assert!(fit.stability_ok);
        assert!(fit.r_squared > 0.99);
        assert_eq!(fit.fitted_series.len(), 41);
    }

    #[test]
    fn fit_uses_user_supplied_modulus_creep_stress_and_compressibility() {
        let mut panel = MaterialPanelState {
            fit_compressibility_d1_per_pa: "1.0e-9".into(),
            ..MaterialPanelState::default()
        };
        panel
            .run_fit_from_table()
            .expect("hyperelastic fit succeeds");
        assert_eq!(
            panel.fit_result.as_ref().unwrap().constants["d1_per_pa"],
            1.0e-9
        );

        panel.fit_mode = TestMode::Creep;
        panel.fit_law = FitTargetLaw::NortonCreep;
        panel.fit_creep_stress_mpa = "250.0".into();
        panel.fit_table_text = "1, 2e-5\n4, 4e-5\n9, 6e-5".into();
        panel.run_fit_from_table().expect("creep fit succeeds");
        assert_eq!(
            panel.fit_result.as_ref().unwrap().constants["reference_stress_pa"],
            250.0e6
        );

        panel.fit_mode = TestMode::Tension;
        panel.fit_law = FitTargetLaw::PlasticIsotropic;
        panel.fit_young_gpa = "70.0".into();
        panel.fit_table_text = "0.005, 280e6\n0.02, 310e6\n0.05, 340e6".into();
        panel
            .run_fit_from_table()
            .expect("aluminum plastic fit succeeds");
        let alu_yield = panel.fit_result.as_ref().unwrap().constants["yield_stress_pa"];
        panel.fit_young_gpa = "200.0".into();
        panel
            .run_fit_from_table()
            .expect("steel plastic fit succeeds");
        let steel_yield = panel.fit_result.as_ref().unwrap().constants["yield_stress_pa"];
        assert!((alu_yield - steel_yield).abs() > 1e5);

        panel.fit_young_gpa = "not-a-number".into();
        assert!(panel.run_fit_from_table().is_err());
        assert!(panel.fit_error.is_some());
    }
}
