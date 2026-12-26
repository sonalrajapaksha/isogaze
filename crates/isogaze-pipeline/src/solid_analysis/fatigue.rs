use super::result_size::StoredFields;
use super::{
    SolidModel, deck,
    frequency::require_quadratic,
    modes,
    random_vibration::{compute_random_fields, modal_participation_along},
    results,
};
use crate::solid_analysis::conditions::{self, Parameters};
use crate::{
    CaseError, GeneralCase, MeshQuality, PeakCause, Solution, SolveError, Solver, StressPeak,
    connector::{Connector, ConnectorResult},
    general::{Analysis, FatigueMethod, MeanStressCorrection, Quantity, Step},
    general_evidence::{AnalysisEvidence, FatigueEvidence, GeneralEvidence},
    geometry::*,
    solid_mesh::SolidMesh,
    verification::ResultSources,
};
use isogaze_verify::{
    Conditions, MeshFailure, ReportCheck,
    analysis::{
        dynamics::PsdSample,
        expected_values,
        fatigue::{
            EnMaterial, MeanStressModel, SnMaterial, critical_plane_findley, curve_source_check,
            miner_damage_sum, rainflow_count, scatter_reported_check, singular_corner_check,
            strain_life_cycles, stress_life_cycles, surface_size_source_check, survival_life,
            survival_life_factor, vibration_damage_dirlik, vibration_damage_narrow_band,
            weld_hot_spot_life,
        },
        finite_element_mesh, solver_finished,
    },
};
use std::{fmt::Write, path::Path};

#[derive(Debug)]
pub(crate) struct FatigueAnalysis {
    model: SolidModel,
    built: Option<crate::BuiltMesh>,
    checked_by_refinement: bool,
    method: FatigueMethod,
    mean_stress: MeanStressCorrection,
    load_ratio: f64,
    load_history: Vec<f64>,
    surface_factor: Option<f64>,
    surface_source: Option<String>,
    size_factor: Option<f64>,
    size_source: Option<String>,
    stress_concentration_kt: f64,
    weld_class_fat_mpa: Option<f64>,
    weld_slope: f64,
    weld_source: Option<String>,
    survival_probability: f64,
    exposure_time_s: f64,
    is_vibration: bool,
}

impl FatigueAnalysis {
    pub(crate) fn new(
        case: &GeneralCase,
        mesh: SolidMesh,
        built: Option<crate::BuiltMesh>,
    ) -> Result<Self, SolveError> {
        let model = SolidModel::new(case, mesh);
        let fatigue_step = case.steps().last().expect("fatigue case has steps");
        let Analysis::Fatigue {
            method,
            mean_stress,
            load_ratio,
            ref load_history,
            surface_factor,
            ref surface_source,
            size_factor,
            ref size_source,
            stress_concentration_kt,
            weld_class_fat_mpa,
            weld_slope,
            ref weld_source,
            survival_probability,
            exposure_time_s,
        } = fatigue_step.analysis
        else {
            unreachable!("fatigue connector needs a fatigue step");
        };
        let is_vibration = matches!(
            method,
            FatigueMethod::VibrationDirlik | FatigueMethod::VibrationNarrowBand
        );
        if is_vibration {
            require_quadratic(&model.mesh.elements)?;
        }
        model.require_held_bodies(&case.steps()[0])?;
        model.require_places()?;
        let checked_by_refinement = built
            .as_ref()
            .is_some_and(|b| b.block.is_some() || b.cylinder_sector.is_some());
        Ok(Self {
            built,
            checked_by_refinement,
            model,
            method,
            mean_stress: mean_stress.unwrap_or(MeanStressCorrection::None),
            load_ratio: load_ratio.unwrap_or(-1.0),
            load_history: load_history.clone(),
            surface_factor,
            surface_source: surface_source.clone(),
            size_factor,
            size_source: size_source.clone(),
            stress_concentration_kt: stress_concentration_kt.unwrap_or(1.0),
            weld_class_fat_mpa,
            weld_slope: weld_slope.unwrap_or(3.0),
            weld_source: weld_source.clone(),
            survival_probability: survival_probability.unwrap_or(0.95),
            exposure_time_s: exposure_time_s.unwrap_or(3600.0),
            is_vibration,
        })
    }

    fn first_step(&self) -> &Step {
        &self.model.case.steps()[0]
    }

    fn marin_factor(&self) -> f64 {
        self.surface_factor.unwrap_or(1.0) * self.size_factor.unwrap_or(1.0)
    }

    fn mean_stress_model(&self) -> MeanStressModel {
        match self.mean_stress {
            MeanStressCorrection::None => MeanStressModel::None,
            MeanStressCorrection::Goodman => MeanStressModel::Goodman,
            MeanStressCorrection::Gerber => MeanStressModel::Gerber,
            MeanStressCorrection::Swt => MeanStressModel::Swt,
        }
    }

    fn sn_material(&self) -> Result<SnMaterial, SolveError> {
        let mat = &self.model.bodies[0].material;
        let fat = mat
            .fatigue
            .as_ref()
            .ok_or_else(|| CaseError::MissingProperty {
                material: mat.name.to_string(),
                property: "fatigue",
                analysis: self.model.case.capability().id(),
            })?;
        Ok(SnMaterial {
            sn_coefficient_pa: fat.sn_coefficient_pa.unwrap_or(900e6),
            sn_exponent: fat.sn_exponent.unwrap_or(-0.1),
            ultimate_strength_pa: fat.ultimate_strength_pa.unwrap_or(600e6),
            endurance_limit_pa: fat.endurance_limit_pa,
            scatter_log10_std: fat.scatter_log10_std.unwrap_or(0.0),
        })
    }

    fn en_material(&self) -> Result<EnMaterial, SolveError> {
        let mat = &self.model.bodies[0].material;
        let elastic = mat.elastic.ok_or_else(|| CaseError::MissingProperty {
            material: mat.name.to_string(),
            property: "elastic",
            analysis: self.model.case.capability().id(),
        })?;
        let fat = mat
            .fatigue
            .as_ref()
            .ok_or_else(|| CaseError::MissingProperty {
                material: mat.name.to_string(),
                property: "fatigue",
                analysis: self.model.case.capability().id(),
            })?;
        Ok(EnMaterial {
            young_modulus_pa: elastic.young_modulus_pa,
            fatigue_strength_coeff_pa: fat.sn_coefficient_pa.unwrap_or(900e6),
            fatigue_strength_exp: fat.sn_exponent.unwrap_or(-0.09),
            fatigue_ductility_coeff: fat.ductility_coefficient.unwrap_or(0.5),
            fatigue_ductility_exp: fat.ductility_exponent.unwrap_or(-0.6),
            cyclic_strength_coeff_pa: fat.cyclic_strength_coefficient_pa.unwrap_or(1000e6),
            cyclic_hardening_exp: fat.cyclic_hardening_exponent.unwrap_or(0.15),
            scatter_log10_std: fat.scatter_log10_std.unwrap_or(0.0),
        })
    }
}

impl Connector for FatigueAnalysis {
    fn fatigue_refinement(&self) -> Result<Option<crate::PreparedCase>, SolveError> {
        let Some(mut built) = self.built.clone() else {
            return Ok(None);
        };
        let (divisions, layers) = if let Some(block) = &mut built.block {
            (&mut block.divisions, &mut block.layers)
        } else if let Some(sector) = &mut built.cylinder_sector {
            (&mut sector.divisions, &mut sector.layers)
        } else {
            return Ok(None);
        };
        for count in divisions
            .iter_mut()
            .chain(layers.iter_mut().map(|layer| &mut layer.divisions))
        {
            *count = count.checked_mul(2).ok_or_else(|| {
                SolveError::InvalidCase("Fatigue refinement exceeds mesh capacity".into())
            })?;
        }
        built.validate().map_err(SolveError::InvalidCase)?;
        let bytes =
            serde_json::to_vec(&built).map_err(|e| SolveError::InvalidCase(e.to_string()))?;
        let digest = isogaze_core::project::sha256_bytes(&bytes);
        let mesh = built.solid(digest.clone())?;
        let case = &self.model.case;
        let mut analysis = Self::new(case, mesh, None)?;
        analysis.checked_by_refinement = true;
        Ok(Some(crate::PreparedCase {
            document: crate::CaseDocument::General(case.clone()),
            setup: crate::prepared::Setup::General(std::sync::Arc::new(analysis)),
            mesh_sha256: Some(digest),
        }))
    }

    fn write(&self, directory: &Path) -> Result<&'static str, SolveError> {
        let step0 = self.first_step();
        let supports = self.model.supports(step0);
        let solver = deck::equation_solver(&self.model);
        if self.is_vibration {
            let Analysis::Frequency { modes, .. } = step0.analysis else {
                unreachable!("vibration fatigue starts with frequency");
            };
            let mut text = deck::model(&self.model, deck::MaterialCards { density: true });
            deck::node_sets(&mut text, &self.model, &supports);
            deck::fixed(&mut text, &supports);
            writeln!(
                text,
                "*STEP\n*FREQUENCY{solver}\n{modes}\n*NODE FILE\nU\n*EL FILE\nS\n*END STEP"
            )
            .unwrap();
            deck::save(&text, directory)
        } else {
            let mut text = deck::model(&self.model, deck::MaterialCards::default());
            deck::node_sets(&mut text, &self.model, &supports);
            deck::fixed(&mut text, &supports);
            writeln!(text, "*STEP\n*STATIC{solver}").unwrap();
            deck::displacements(&mut text, &self.model, step0);
            deck::loads(&mut text, &self.model, step0);
            text.push_str("*NODE FILE\nU,RF\n*EL FILE\nS\n*END STEP\n");
            deck::save(&text, directory)
        }
    }

    fn require_storable_result(&self, _solver: Solver, limit: u64) -> Result<(), SolveError> {
        self.model.require_storable_result(
            StoredFields {
                movements: 1,
                values_per_point: 12,
                ..Default::default()
            },
            limit,
        )
    }

    fn read(&self, work: &Path, log: &str, generation: u64) -> Result<ConnectorResult, SolveError> {
        results::require_finished(log, "fatigue precursor step")?;
        let model = &self.model;
        let points = model.mesh.points.len();
        let held = model.held_axes(self.first_step());
        let applied = model.applied_loads(self.first_step());
        let marin = self.marin_factor();
        let scatter_std = model.bodies[0]
            .material
            .fatigue
            .as_ref()
            .and_then(|f| f.scatter_log10_std);
        let std_val = scatter_std.unwrap_or(0.0);

        let support_edge = |node: usize| {
            held.get(&node)
                .is_some_and(|axes| axes.iter().all(|&fixed| fixed))
                && model
                    .mesh
                    .surfaces
                    .iter()
                    .filter(|face| face.measure.nodes.contains(&node))
                    .nth(1)
                    .is_some()
        };
        let local_peak = |field: &[[f64; 6]]| {
            let held_node = |node| held.contains_key(&node);
            let loaded_node = |node| applied.contains_key(&node);
            if self.checked_by_refinement {
                StressPeak::locate_where(&model.mesh, field, held_node, loaded_node, support_edge)
                    .or_else(|| StressPeak::locate(&model.mesh, field, held_node, loaded_node))
            } else {
                StressPeak::locate(&model.mesh, field, held_node, loaded_node)
            }
        };
        let (life_field, damage_field, stress_field, stress_peak) = if self.is_vibration {
            let Analysis::Frequency { modes, .. } = self.first_step().analysis else {
                unreachable!("vibration fatigue starts with frequency");
            };
            let Analysis::RandomVibration {
                from_hz,
                to_hz,
                damping_ratio,
                direction,
                ref psd_points,
                ..
            } = model.case.steps()[1].analysis
            else {
                unreachable!("vibration fatigue has a random_vibration step");
            };
            let n_modes = modes as usize;
            let blocks = modes::Blocks::read(work)?;
            let shapes = blocks.vectors(points)?;
            let stresses = blocks.stresses(points)?;
            let table =
                modes::ModeTable::read(work, n_modes)?.with_more_digits(&shapes[..n_modes])?;
            let participation = modes::ModeTable::read_participation(work, n_modes)?;
            let dir = unit(direction).unwrap_or([0.0, 0.0, 1.0]);
            let gamma = modal_participation_along(&participation, dir);
            let mode_disps: Vec<Vec<Vector>> = shapes[..n_modes]
                .iter()
                .map(|s| s.movement.clone())
                .collect();
            let psd: Vec<PsdSample> = psd_points
                .iter()
                .map(|p| PsdSample {
                    frequency_hz: p.frequency_hz,
                    value: p.value_m2_s4_hz,
                })
                .collect();
            let (_, rms_stress, vm_moments) = compute_random_fields(
                &table.frequencies_hz,
                &gamma,
                &mode_disps,
                &stresses[..n_modes],
                damping_ratio,
                from_hz,
                to_hz,
                &psd,
            );
            let sn = self.sn_material()?;
            let slope_m = (-1.0 / sn.sn_exponent).max(1.0);
            let sn_c_range = 0.5 * (2.0 * sn.sn_coefficient_pa * marin).powf(slope_m);
            let mut damages = Vec::with_capacity(points);
            let mut lives = Vec::with_capacity(points);
            for &mom in &vm_moments {
                let dmg = match self.method {
                    FatigueMethod::VibrationDirlik => {
                        vibration_damage_dirlik(mom, self.exposure_time_s, sn_c_range, slope_m)
                    }
                    _ => {
                        vibration_damage_narrow_band(mom, self.exposure_time_s, sn_c_range, slope_m)
                    }
                };
                let n_cycles = if dmg > 0.0 {
                    let v0 = if mom.m0 > 0.0 && mom.m2 > 0.0 {
                        (mom.m2 / mom.m0).sqrt()
                    } else {
                        1.0
                    };
                    (v0 * self.exposure_time_s / dmg).max(1.0)
                } else {
                    1e12
                };
                damages.push(dmg);
                lives.push(n_cycles);
            }
            let peak = local_peak(&rms_stress);
            (lives, damages, rms_stress, peak)
        } else {
            let frd = results::frd(work)?;
            let stress = results::tensors(&frd, points)?;
            let peak = local_peak(&stress);
            let mut lives = Vec::with_capacity(points);
            let mut damages = Vec::with_capacity(points);
            let cycles = if self.load_history.len() >= 2 {
                Some(rainflow_count(&self.load_history))
            } else {
                None
            };
            match self.method {
                FatigueMethod::StressLife => {
                    let sn = self.sn_material()?;
                    let ms = self.mean_stress_model();
                    for &s in &stress {
                        let vm = results::von_mises(s);
                        let signed_vm = results::signed_von_mises(s);
                        let (life, dmg) = if let Some(cyc) = &cycles {
                            let d = miner_damage_sum(cyc, |amp, mean| {
                                stress_life_cycles(amp * vm, mean * signed_vm, &sn, ms, marin)
                            });
                            (if d > 0.0 { (1.0 / d).min(1e12) } else { 1e12 }, d)
                        } else {
                            let sa = 0.5 * vm * (1.0 - self.load_ratio);
                            let sm = 0.5 * signed_vm * (1.0 + self.load_ratio);
                            let n = stress_life_cycles(sa, sm, &sn, ms, marin).min(1e12);
                            (n, 1.0 / n.max(1.0))
                        };
                        lives.push(life);
                        damages.push(dmg);
                    }
                }
                FatigueMethod::StrainLife => {
                    let en = self.en_material()?;
                    let ms = self.mean_stress_model();
                    for &s in &stress {
                        let vm = results::von_mises(s);
                        let signed_vm = results::signed_von_mises(s);
                        let (life, dmg) = if let Some(cyc) = &cycles {
                            let d = miner_damage_sum(cyc, |amp, mean| {
                                strain_life_cycles(
                                    amp * vm,
                                    mean * signed_vm,
                                    self.stress_concentration_kt,
                                    &en,
                                    ms,
                                    marin,
                                )
                            });
                            (if d > 0.0 { (1.0 / d).min(1e12) } else { 1e12 }, d)
                        } else {
                            let sa = 0.5 * vm * (1.0 - self.load_ratio);
                            let sm = 0.5 * signed_vm * (1.0 + self.load_ratio);
                            let n = strain_life_cycles(
                                sa,
                                sm,
                                self.stress_concentration_kt,
                                &en,
                                ms,
                                marin,
                            )
                            .min(1e12);
                            (n, 1.0 / n.max(1.0))
                        };
                        lives.push(life);
                        damages.push(dmg);
                    }
                }
                FatigueMethod::MultiaxialCriticalPlane => {
                    let sn = self.sn_material()?;
                    let findley_k: f64 = 0.3;
                    let findley_norm = (1.0 + findley_k * findley_k).sqrt() + findley_k;
                    for &s in &stress {
                        let s_min = s.map(|c| c * self.load_ratio);
                        let (fp, _) = critical_plane_findley(s, s_min, findley_k);
                        let eq_sigma = 2.0 * fp / findley_norm;
                        let n =
                            stress_life_cycles(eq_sigma, 0.0, &sn, MeanStressModel::None, marin)
                                .min(1e12);
                        lives.push(n);
                        damages.push(1.0 / n.max(1.0));
                    }
                }
                FatigueMethod::WeldHotSpot => {
                    let fat = self.weld_class_fat_mpa.unwrap_or(80.0);
                    for &s in &stress {
                        let vm = results::von_mises(s);
                        let range = vm * (1.0 - self.load_ratio).abs();
                        let n = weld_hot_spot_life(range / marin, fat, self.weld_slope).min(1e12);
                        lives.push(n);
                        damages.push(1.0 / n.max(1.0));
                    }
                }
                _ => unreachable!(),
            }
            (lives, damages, stress, peak)
        };

        let survival_lives: Vec<f64> = life_field
            .iter()
            .map(|&n| survival_life(n, std_val, self.survival_probability))
            .collect();

        let (crit_node, &min_life_cycles) = survival_lives
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .unwrap_or((0, &1e12));
        let median_life_cycles = life_field[crit_node];
        let max_damage = damage_field.iter().copied().fold(0.0, f64::max);
        let critical_point_m = model.mesh.points[crit_node];
        let critical_stress_pa = results::von_mises(stress_field[crit_node]);
        let safety_exponent = match self.method {
            FatigueMethod::WeldHotSpot => 1.0 / self.weld_slope.max(1.0),
            FatigueMethod::StrainLife => {
                (-self.en_material()?.fatigue_strength_exp).clamp(1e-4, 1.0)
            }
            FatigueMethod::StressLife
            | FatigueMethod::MultiaxialCriticalPlane
            | FatigueMethod::VibrationDirlik
            | FatigueMethod::VibrationNarrowBand => {
                (-self.sn_material()?.sn_exponent).clamp(1e-4, 1.0)
            }
        };
        let survival_factor = survival_life_factor(std_val, self.survival_probability);
        let safety_factor = |damage: f64| -> f64 {
            if damage > 0.0 {
                (survival_factor / damage).powf(safety_exponent).min(100.0)
            } else {
                100.0
            }
        };
        let min_safety_factor = safety_factor(max_damage);

        let outputs = model.outputs(|output| match &output.quantity {
            Quantity::FatigueLifeCycles { place } => match place {
                Some(p) => model.at(p, |node| survival_lives[node]),
                None => Ok(min_life_cycles),
            },
            Quantity::FatigueDamage { place } => match place {
                Some(p) => model.at(p, |node| damage_field[node]),
                None => Ok(max_damage),
            },
            Quantity::FatigueSafetyFactor { place } => match place {
                Some(p) => model.at(p, |node| safety_factor(damage_field[node])),
                None => Ok(min_safety_factor),
            },
            other => unreachable!("fatigue has no output {other:?}"),
        })?;

        let life_scalar: Vec<[f64; 1]> = survival_lives.iter().map(|&n| [n]).collect();
        let log_life_scalar: Vec<[f64; 1]> = survival_lives
            .iter()
            .map(|&n| [n.max(1.0).log10()])
            .collect();
        let damage_scalar: Vec<[f64; 1]> = damage_field.iter().map(|&d| [d]).collect();
        let fields = vec![
            results::point_field("fatigue_life_cycles", &life_scalar),
            results::point_field("fatigue_log10_life", &log_life_scalar),
            results::point_field("fatigue_damage", &damage_scalar),
            results::point_field("stress_pa", &stress_field),
        ];

        let (is_singular, singular_cause) =
            singularity_from_peak(stress_peak.as_ref(), self.checked_by_refinement);
        let evidence = FatigueEvidence {
            stress_peak,
            min_life_cycles,
            median_life_cycles,
            max_damage,
            min_safety_factor,
            critical_point_m,
            critical_stress_pa,
            is_singular_corner: is_singular,
            singular_cause,
            survival_probability: self.survival_probability,
            scatter_log10_std: scatter_std,
        };
        Ok(ConnectorResult {
            dataset: results::dataset(model, generation, fields)?.into(),
            evidence: GeneralEvidence {
                capability: model.case.capability(),
                outputs,
                details: AnalysisEvidence::Fatigue(evidence),
            },
            sources: ResultSources::calculix(work)?,
        })
    }

    fn checks(
        &self,
        solution: &Solution,
        evidence: &GeneralEvidence,
    ) -> Result<Vec<ReportCheck>, SolveError> {
        let AnalysisEvidence::Fatigue(found) = &evidence.details else {
            return Err(results::foreign_evidence());
        };
        let curve_source = if self.method == FatigueMethod::WeldHotSpot {
            self.weld_source.as_deref()
        } else {
            self.model.bodies[0]
                .material
                .fatigue
                .as_ref()
                .and_then(|f| f.source.as_deref())
        };
        Ok(vec![
            solver_finished(
                results::finished(&solution.log),
                "CalculiX did not finish the precursor step for fatigue.",
            )?,
            finite_element_mesh(self.model.quality(), &self.model.mesh_limits())?,
            singular_corner_check(
                found.is_singular_corner,
                &found.singular_cause,
                found.critical_stress_pa,
            )?,
            curve_source_check(curve_source)?,
            surface_size_source_check(
                self.surface_factor,
                self.surface_source.as_deref(),
                self.size_factor,
                self.size_source.as_deref(),
            )?,
            scatter_reported_check(found.scatter_log10_std, found.survival_probability)?,
            expected_values(&self.model.case.expected_values(&evidence.outputs))?,
        ])
    }

    fn conditions(&self) -> Conditions {
        conditions::known(&self.model)
    }

    fn reached(&self, evidence: &GeneralEvidence) -> Parameters {
        conditions::reached(&self.model, evidence)
    }

    fn limits(&self) -> serde_json::Value {
        serde_json::json!({
            "survival_probability": self.survival_probability,
        })
    }

    fn limitations(&self) -> Vec<String> {
        vec![
            "Fatigue life predictions assume constant-amplitude or rainflow-counted proportional loading and refuse peaks at singular corners."
                .into(),
        ]
    }

    fn mesh_quality(&self) -> Option<MeshQuality> {
        self.model.mesh_quality()
    }

    fn mesh_failures(&self) -> Vec<MeshFailure> {
        self.model.mesh_failures()
    }
}

fn singularity_from_peak(peak: Option<&StressPeak>, checked_by_refinement: bool) -> (bool, String) {
    let Some(peak) = peak else {
        return (false, "no peak".into());
    };
    let cause = match peak.likely_cause {
        PeakCause::Support => "support",
        PeakCause::SurfaceJunction => "surface junction",
        PeakCause::LoadTransfer => "load transfer",
        PeakCause::Unresolved => "smooth surface or interior",
    };
    let is_singular = !checked_by_refinement
        && peak.von_mises_pa > 0.0
        && !matches!(peak.likely_cause, PeakCause::Unresolved);
    (is_singular, cause.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn singularity_from_peak_refuses_unrefined_support_and_junction_peaks() {
        let peak = |likely_cause| StressPeak {
            point_m: [0.0, 0.0, 0.0],
            von_mises_pa: 250e6,
            regions: vec!["root".into(), "side".into()],
            likely_cause,
            element_span_m: 0.01,
        };
        assert_eq!(
            singularity_from_peak(Some(&peak(PeakCause::Support)), false),
            (true, "support".into())
        );
        assert_eq!(
            singularity_from_peak(Some(&peak(PeakCause::SurfaceJunction)), false),
            (true, "surface junction".into())
        );
        assert_eq!(
            singularity_from_peak(Some(&peak(PeakCause::LoadTransfer)), false),
            (true, "load transfer".into())
        );
        assert_eq!(
            singularity_from_peak(Some(&peak(PeakCause::Unresolved)), false),
            (false, "smooth surface or interior".into())
        );
        assert_eq!(
            singularity_from_peak(Some(&peak(PeakCause::Support)), true),
            (false, "support".into())
        );
    }

    #[test]
    fn signed_von_mises_preserves_hydrostatic_sign() {
        assert_eq!(
            results::signed_von_mises([200e6, 0.0, 0.0, 0.0, 0.0, 0.0]),
            200e6
        );
        assert_eq!(
            results::signed_von_mises([-200e6, 0.0, 0.0, 0.0, 0.0, 0.0]),
            -200e6
        );
        assert_eq!(
            results::signed_von_mises([0.0, 0.0, 0.0, 100e6, 0.0, 0.0]),
            0.0
        );
    }
}
