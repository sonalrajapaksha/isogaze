use crate::design::{Metrics, Palette, emphasis_label};
use eframe::egui;
use isogaze_pipeline::materials::{
    CustomSolidInput, MaterialOperatingConditions, MaterialRank, MaterialRecord, ResolvedMaterial,
    build_custom_solid_record, builtin_library, resolve_material,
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
            });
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
    }
}
