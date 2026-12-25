use super::result_size::StoredFields;
use super::{
    SolidModel, deck,
    frequency::require_quadratic,
    modes,
    outputs::{stress_component, vector_component},
    random_vibration::modal_participation_along,
    results,
};
use crate::solid_analysis::conditions::{self, Parameters};
use crate::{
    CaseError, GeneralCase, MeshQuality, Solution, SolveError, Solver,
    connector::{Connector, ConnectorResult},
    general::{Analysis, BaseAcceleration, HistoryPoint, Quantity, Step, TransientMethod},
    general_evidence::{AnalysisEvidence, GeneralEvidence, TransientEvidence},
    geometry::*,
    solid_mesh::SolidMesh,
    verification::ResultSources,
};
use isogaze_verify::{
    Conditions, MeshFailure, ReportCheck,
    analysis::{
        dynamics::{
            damping_source_check, integrate_modal_transient, modes_cover_range_check,
            small_amplitude_check, transient_energy_balance, transient_time_step,
        },
        expected_values, finite_element_mesh, solver_finished,
    },
};
use std::{fmt::Write, path::Path};

const MIN_STEPS_PER_PERIOD: f64 = 10.0;
const ENERGY_BALANCE_TOL: f64 = 0.05;
const AMPLITUDE_TO_SIZE: f64 = 0.1;

#[derive(Debug)]
pub(crate) struct TransientResponse {
    model: SolidModel,
    method: TransientMethod,
    modes: u32,
    duration_s: f64,
    time_step_s: f64,
    damping_ratio: Option<f64>,
    rayleigh_alpha_per_s: Option<f64>,
    rayleigh_beta_s: Option<f64>,
    damping_source: Option<String>,
    base_acceleration: Option<BaseAcceleration>,
    base_history: Vec<HistoryPoint>,
}

impl TransientResponse {
    pub(crate) fn new(case: &GeneralCase, mesh: SolidMesh) -> Result<Self, SolveError> {
        let model = SolidModel::new(case, mesh);
        let step = case.steps().last().expect("transient case has steps");
        let Analysis::Transient {
            method,
            duration_s,
            time_step_s,
            damping_ratio,
            rayleigh_alpha_per_s,
            rayleigh_beta_s,
            ref damping_source,
            base_acceleration,
            ref base_history,
        } = step.analysis
        else {
            unreachable!("transient connector needs a transient step");
        };
        let modes = match case.steps()[0].analysis {
            Analysis::Frequency {
                modes,
                rigid_body_modes,
                ..
            } => {
                if rigid_body_modes > 0 {
                    return Err(CaseError::UnsupportedAnalysis(
                        "modal transient on a free body is not supported".into(),
                    )
                    .into());
                }
                modes
            }
            _ => 0,
        };
        require_quadratic(&model.mesh.elements)?;
        model.require_held_bodies(&case.steps()[0])?;
        model.require_places()?;
        Ok(Self {
            model,
            method,
            modes,
            duration_s,
            time_step_s,
            damping_ratio,
            rayleigh_alpha_per_s,
            rayleigh_beta_s,
            damping_source: damping_source.clone(),
            base_acceleration,
            base_history: base_history.clone(),
        })
    }

    fn direct_work_available(&self) -> bool {
        self.model.bodies.len() == 1
            && self.base_acceleration.is_none()
            && self.rayleigh_alpha_per_s.unwrap_or(0.0) == 0.0
            && self.rayleigh_beta_s.unwrap_or(0.0) == 0.0
            && self.transient_step().conditions.iter().all(|condition| {
                matches!(
                    condition.kind,
                    crate::general::ConditionKind::SurfaceForce { .. }
                        | crate::general::ConditionKind::Moment { .. }
                        | crate::general::ConditionKind::Fixed { .. }
                        | crate::general::ConditionKind::Free
                )
            })
    }

    fn support_step(&self) -> &Step {
        &self.model.case.steps()[0]
    }

    fn transient_step(&self) -> &Step {
        self.model.case.steps().last().unwrap()
    }
}

fn eval_history(history: &[HistoryPoint], t: f64) -> f64 {
    if history.is_empty() {
        return 1.0;
    }
    if t <= history[0].time_s {
        return history[0].factor;
    }
    let last = history[history.len() - 1];
    if t >= last.time_s {
        return last.factor;
    }
    for pair in history.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if t >= a.time_s && t <= b.time_s {
            let s = (t - a.time_s) / (b.time_s - a.time_s);
            return a.factor + s * (b.factor - a.factor);
        }
    }
    last.factor
}

impl Connector for TransientResponse {
    fn write(&self, directory: &Path) -> Result<&'static str, SolveError> {
        let supports = self.model.supports(self.support_step());
        let mut text = deck::model(&self.model, deck::MaterialCards { density: true });
        deck::node_sets(&mut text, &self.model, &supports);
        deck::fixed(&mut text, &supports);
        let solver = deck::equation_solver(&self.model);
        match self.method {
            TransientMethod::Modal => {
                writeln!(
                    text,
                    "*STEP\n*FREQUENCY{solver}\n{}\n*NODE FILE\nU\n*EL FILE\nS\n*END STEP",
                    self.modes
                )
                .unwrap();
            }
            TransientMethod::Direct => {
                let step = self.transient_step();
                writeln!(
                    text,
                    "*AMPLITUDE,NAME=DYN_CONST\n0,1,{:.10e},1",
                    self.duration_s
                )
                .unwrap();
                for (index, condition) in step.conditions.iter().enumerate() {
                    if !condition.history.is_empty() {
                        writeln!(text, "*AMPLITUDE,NAME=DYN_HIST{index}").unwrap();
                        for p in &condition.history {
                            writeln!(text, "{:.10e},{:.10e}", p.time_s, p.factor).unwrap();
                        }
                    }
                }
                if !self.base_history.is_empty() {
                    text.push_str("*AMPLITUDE,NAME=BASE_HIST\n");
                    for p in &self.base_history {
                        writeln!(text, "{:.10e},{:.10e}", p.time_s, p.factor).unwrap();
                    }
                }
                if self.rayleigh_alpha_per_s.is_some() || self.rayleigh_beta_s.is_some() {
                    let alpha = self.rayleigh_alpha_per_s.unwrap_or(0.0);
                    let beta = self.rayleigh_beta_s.unwrap_or(0.0);
                    writeln!(text, "*DAMPING,ALPHA={alpha:.10e},BETA={beta:.10e}").unwrap();
                }
                let inc = ((self.duration_s / self.time_step_s).ceil() as u32 + 10).max(100);
                writeln!(
                    text,
                    "*STEP,INC={inc}\n*DYNAMIC,DIRECT{solver}\n{:.10e},{:.10e}",
                    self.time_step_s, self.duration_s
                )
                .unwrap();
                for (index, condition) in step.conditions.iter().enumerate() {
                    let amp = if !condition.history.is_empty() {
                        format!(",AMPLITUDE=DYN_HIST{index}")
                    } else {
                        ",AMPLITUDE=DYN_CONST".into()
                    };
                    match condition.kind {
                        crate::general::ConditionKind::SurfaceForce { .. }
                        | crate::general::ConditionKind::Moment { .. } => {
                            let single = Step {
                                name: step.name.clone(),
                                after: step.after.clone(),
                                analysis: step.analysis.clone(),
                                conditions: vec![condition.clone()],
                            };
                            let forces = self.model.nodal_forces(&single);
                            if !forces.is_empty() {
                                writeln!(text, "*CLOAD{amp}").unwrap();
                                for (node, force) in &forces {
                                    for (axis, component) in force.iter().enumerate() {
                                        if *component != 0.0 {
                                            writeln!(
                                                text,
                                                "{},{},{component:.10e}",
                                                node + 1,
                                                axis + 1
                                            )
                                            .unwrap();
                                        }
                                    }
                                }
                            }
                        }
                        crate::general::ConditionKind::Pressure { pressure_pa } => {
                            if let crate::general::Target::Region(name) = &condition.target {
                                let surface = self.model.mesh.surface(name)?;
                                writeln!(text, "*DLOAD{amp}").unwrap();
                                for (element, side) in &surface.sides {
                                    writeln!(
                                        text,
                                        "{},P{},{pressure_pa:.10e}",
                                        element + 1,
                                        side + 1
                                    )
                                    .unwrap();
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(shaking) = self.base_acceleration
                    && let Some([x, y, z]) = unit(shaking.vector_m_s2)
                {
                    let amp = if !self.base_history.is_empty() {
                        ",AMPLITUDE=BASE_HIST"
                    } else {
                        ",AMPLITUDE=DYN_CONST"
                    };
                    writeln!(text, "*DLOAD{amp}").unwrap();
                    for index in 0..self.model.bodies.len() {
                        writeln!(
                            text,
                            "SECTION{index},GRAV,{:.10e},{:.10e},{:.10e},{:.10e}",
                            norm(shaking.vector_m_s2),
                            -x,
                            -y,
                            -z
                        )
                        .unwrap();
                    }
                }
                if self.direct_work_available() {
                    text.push_str("*EL PRINT,ELSET=SECTION0,TOTALS=ONLY\nELSE,ELKE\n");
                }
                text.push_str("*NODE FILE\nU\n*EL FILE\nS\n*END STEP\n");
            }
        }
        deck::save(&text, directory)
    }

    fn require_storable_result(&self, _solver: Solver, limit: u64) -> Result<(), SolveError> {
        self.model.require_storable_result(
            StoredFields {
                mode_shapes: self.modes.max(1),
                values_per_point: 12,
                ..Default::default()
            },
            limit,
        )
    }

    fn read(&self, work: &Path, log: &str, generation: u64) -> Result<ConnectorResult, SolveError> {
        results::require_finished(log, "transient step")?;
        let model = &self.model;
        let points = model.mesh.points.len();
        let blocks = modes::Blocks::read(work)?;
        match self.method {
            TransientMethod::Modal => {
                let n_modes = self.modes as usize;
                let shapes = blocks.vectors(points)?;
                let stresses = blocks.stresses(points)?;
                if shapes.len() < n_modes || stresses.len() < n_modes {
                    return Err(SolveError::Failed(
                        "CalculiX did not output all modal displacements and stresses".into(),
                    ));
                }
                let table =
                    modes::ModeTable::read(work, n_modes)?.with_more_digits(&shapes[..n_modes])?;
                let participation = modes::ModeTable::read_participation(work, n_modes)?;
                let step = self.transient_step();
                let mut condition_projections: Vec<(Vec<f64>, Vec<HistoryPoint>)> = Vec::new();
                for condition in &step.conditions {
                    if matches!(
                        condition.kind,
                        crate::general::ConditionKind::SurfaceForce { .. }
                            | crate::general::ConditionKind::Moment { .. }
                            | crate::general::ConditionKind::Pressure { .. }
                    ) {
                        let single = Step {
                            name: step.name.clone(),
                            after: step.after.clone(),
                            analysis: step.analysis.clone(),
                            conditions: vec![condition.clone()],
                        };
                        let nodal_f = model.applied_loads(&single);
                        let modal_f: Vec<f64> = shapes[..n_modes]
                            .iter()
                            .map(|shape| {
                                nodal_f
                                    .iter()
                                    .map(|(&node, &f)| dot(shape.movement[node], f))
                                    .sum()
                            })
                            .collect();
                        condition_projections.push((modal_f, condition.history.clone()));
                    }
                }
                let base_modal: Option<Vec<f64>> = self.base_acceleration.and_then(|shaking| {
                    let mag = norm(shaking.vector_m_s2);
                    let dir = unit(shaking.vector_m_s2)?;
                    let gamma = modal_participation_along(&participation, dir);
                    Some(gamma.into_iter().map(|g| -g * mag).collect())
                });
                let zeta = self.damping_ratio.unwrap_or(0.0);
                let hist = integrate_modal_transient(
                    &table.frequencies_hz,
                    zeta,
                    self.duration_s,
                    self.time_step_s,
                    |m, t| {
                        let mut f = 0.0;
                        for (proj, h) in &condition_projections {
                            f += proj[m] * eval_history(h, t);
                        }
                        if let Some(bm) = &base_modal {
                            f += bm[m] * eval_history(&self.base_history, t);
                        }
                        f
                    },
                );
                let n_times = hist.times_s.len();
                let disp_at_time = |ti: usize, node: usize| -> Vector {
                    let mut u = [0.0; 3];
                    for (m, mode) in shapes.iter().take(n_modes).enumerate() {
                        let q = hist.coordinates[m][ti];
                        for (a, component) in u.iter_mut().enumerate() {
                            *component += q * mode.movement[node][a];
                        }
                    }
                    u
                };
                let stress_at_time = |ti: usize, node: usize| -> [f64; 6] {
                    let mut s = [0.0; 6];
                    for (m, mode) in stresses.iter().take(n_modes).enumerate() {
                        let q = hist.coordinates[m][ti];
                        for (c, component) in s.iter_mut().enumerate() {
                            *component += q * mode[node][c];
                        }
                    }
                    s
                };
                let outputs = model.outputs(|output| match &output.quantity {
                    Quantity::TransientDisplacement {
                        place,
                        component,
                        time_s,
                    } => {
                        if let Some(t) = time_s {
                            let ti = nearest_time_index(&hist.times_s, *t);
                            model.at(place, |node| {
                                vector_component(*component, disp_at_time(ti, node))
                            })
                        } else {
                            let mut peak = 0.0_f64;
                            for ti in 0..n_times {
                                let v = model.at(place, |node| {
                                    vector_component(*component, disp_at_time(ti, node))
                                })?;
                                if v.abs() > peak.abs() {
                                    peak = v;
                                }
                            }
                            Ok(peak)
                        }
                    }
                    Quantity::TransientStress {
                        place,
                        component,
                        time_s,
                    } => {
                        if let Some(t) = time_s {
                            let ti = nearest_time_index(&hist.times_s, *t);
                            model.at(place, |node| {
                                stress_component(*component, stress_at_time(ti, node))
                            })
                        } else {
                            let mut peak = 0.0_f64;
                            for ti in 0..n_times {
                                let v = model.at(place, |node| {
                                    stress_component(*component, stress_at_time(ti, node))
                                })?;
                                if v.abs() > peak.abs() {
                                    peak = v;
                                }
                            }
                            Ok(peak)
                        }
                    }
                    other => unreachable!("transient has no output {other:?}"),
                })?;
                let mut peak_disp = vec![[0.0; 3]; points];
                let mut peak_stress = vec![[0.0; 6]; points];
                let mut peak_displacement_m = 0.0_f64;
                for ti in 0..n_times {
                    for node in 0..points {
                        let u = disp_at_time(ti, node);
                        let m = norm(u);
                        if m > norm(peak_disp[node]) {
                            peak_disp[node] = u;
                        }
                        peak_displacement_m = peak_displacement_m.max(m);
                        let s = stress_at_time(ti, node);
                        if results::von_mises(s) > results::von_mises(peak_stress[node]) {
                            peak_stress[node] = s;
                        }
                    }
                }
                let fields = vec![
                    results::point_field("peak_displacement_m", &peak_disp),
                    results::point_field("peak_stress_pa", &peak_stress),
                ];
                let evidence = TransientEvidence {
                    frequencies_hz: table.frequencies_hz,
                    time_step_s: self.time_step_s,
                    duration_s: self.duration_s,
                    peak_displacement_m,
                    energy_balance_relative_error: Some(hist.energy_balance_relative_error),
                    is_modal: true,
                };
                Ok(ConnectorResult {
                    dataset: results::dataset(model, generation, fields)?.into(),
                    evidence: GeneralEvidence {
                        capability: model.case.capability(),
                        outputs,
                        details: AnalysisEvidence::Transient(evidence),
                    },
                    sources: ResultSources::calculix(work)?,
                })
            }
            TransientMethod::Direct => {
                let disp_frames = blocks.vectors(points)?;
                let stress_frames = blocks.stresses(points)?;
                if disp_frames.is_empty() || stress_frames.len() != disp_frames.len() {
                    return Err(SolveError::Failed(
                        "CalculiX direct transient did not write displacement and stress frames"
                            .into(),
                    ));
                }
                let times_s: Vec<f64> = disp_frames.iter().map(|f| f.printed_value).collect();
                let energy_balance_relative_error = if self.direct_work_available() {
                    let step = self.transient_step();
                    let mut work_history = vec![0.0; times_s.len()];
                    for condition in &step.conditions {
                        let mut single = step.clone();
                        single.conditions = vec![condition.clone()];
                        let forces = model.nodal_forces(&single);
                        let mut previous = 0.0;
                        let mut previous_factor = eval_history(&condition.history, 0.0);
                        let mut work_j = 0.0;
                        for (i, frame) in disp_frames.iter().enumerate() {
                            let projection = forces
                                .iter()
                                .map(|(&node, force)| dot(*force, frame.movement[node]))
                                .sum::<f64>();
                            let factor = eval_history(&condition.history, times_s[i]);
                            work_j += 0.5 * (previous_factor + factor) * (projection - previous);
                            work_history[i] += work_j;
                            previous = projection;
                            previous_factor = factor;
                        }
                    }
                    let dat = std::fs::read_to_string(work.join("beam.dat"))?;
                    Some(direct_work_error(&dat, &times_s, &work_history)?)
                } else {
                    None
                };
                let outputs = model.outputs(|output| match &output.quantity {
                    Quantity::TransientDisplacement {
                        place,
                        component,
                        time_s,
                    } => {
                        if let Some(t) = time_s {
                            let ti = nearest_time_index(&times_s, *t);
                            model.at(place, |node| {
                                vector_component(*component, disp_frames[ti].movement[node])
                            })
                        } else {
                            let mut peak = 0.0_f64;
                            for frame in &disp_frames {
                                let v = model.at(place, |node| {
                                    vector_component(*component, frame.movement[node])
                                })?;
                                if v.abs() > peak.abs() {
                                    peak = v;
                                }
                            }
                            Ok(peak)
                        }
                    }
                    Quantity::TransientStress {
                        place,
                        component,
                        time_s,
                    } => {
                        if let Some(t) = time_s {
                            let ti = nearest_time_index(&times_s, *t);
                            model.at(place, |node| {
                                stress_component(*component, stress_frames[ti][node])
                            })
                        } else {
                            let mut peak = 0.0_f64;
                            for frame in &stress_frames {
                                let v = model
                                    .at(place, |node| stress_component(*component, frame[node]))?;
                                if v.abs() > peak.abs() {
                                    peak = v;
                                }
                            }
                            Ok(peak)
                        }
                    }
                    other => unreachable!("transient has no output {other:?}"),
                })?;
                let mut peak_disp = vec![[0.0; 3]; points];
                let mut peak_stress = vec![[0.0; 6]; points];
                let mut peak_displacement_m = 0.0_f64;
                for (df, sf) in disp_frames.iter().zip(&stress_frames) {
                    for node in 0..points {
                        let u = df.movement[node];
                        let m = norm(u);
                        if m > norm(peak_disp[node]) {
                            peak_disp[node] = u;
                        }
                        peak_displacement_m = peak_displacement_m.max(m);
                        if results::von_mises(sf[node]) > results::von_mises(peak_stress[node]) {
                            peak_stress[node] = sf[node];
                        }
                    }
                }
                let fields = vec![
                    results::point_field("peak_displacement_m", &peak_disp),
                    results::point_field("peak_stress_pa", &peak_stress),
                ];
                let evidence = TransientEvidence {
                    frequencies_hz: vec![model.wave_crossing_hz()],
                    time_step_s: self.time_step_s,
                    duration_s: self.duration_s,
                    peak_displacement_m,
                    energy_balance_relative_error,
                    is_modal: false,
                };
                Ok(ConnectorResult {
                    dataset: results::dataset(model, generation, fields)?.into(),
                    evidence: GeneralEvidence {
                        capability: model.case.capability(),
                        outputs,
                        details: AnalysisEvidence::Transient(evidence),
                    },
                    sources: ResultSources::calculix(work)?,
                })
            }
        }
    }

    fn checks(
        &self,
        solution: &Solution,
        evidence: &GeneralEvidence,
    ) -> Result<Vec<ReportCheck>, SolveError> {
        let AnalysisEvidence::Transient(found) = &evidence.details else {
            return Err(results::foreign_evidence());
        };
        let model = &self.model;
        let highest_hz = found.frequencies_hz.last().copied().unwrap_or(1.0);
        let first_hz = found.frequencies_hz.first().copied().unwrap_or(1.0);
        let omega = std::f64::consts::TAU * first_hz;
        let damping_val = self.damping_ratio.unwrap_or_else(|| {
            0.5 * (self.rayleigh_alpha_per_s.unwrap_or(0.0) / omega
                + self.rayleigh_beta_s.unwrap_or(0.0) * omega)
        });
        let modes_check = if found.is_modal {
            let target_hz = self
                .transient_step()
                .conditions
                .iter()
                .map(|condition| condition.history.as_slice())
                .chain([self.base_history.as_slice()])
                .flat_map(|history| history.windows(2))
                .filter(|pair| pair[0].factor != pair[1].factor)
                .map(|pair| 0.5 / (pair[1].time_s - pair[0].time_s))
                .fold(1.0 / self.duration_s, f64::max);
            modes_cover_range_check("transient.modes-cover-range", highest_hz, target_hz, 1.0)?
        } else {
            ReportCheck::new(
                "transient.modes-cover-range",
                1,
                "Direct transient integrates all finite-element degrees of freedom without modal truncation.",
                (),
                isogaze_verify::CheckOutcome {
                    verdict: isogaze_verify::Verdict::NotApplicable,
                    reason: "Direct integration does not truncate modes.".into(),
                    evidence: Vec::new(),
                },
            )?
        };
        let mut checks = vec![
            solver_finished(
                results::finished(&solution.log),
                "CalculiX did not finish the transient step.",
            )?,
            finite_element_mesh(model.quality(), &model.mesh_limits())?,
            transient_time_step(found.time_step_s, highest_hz, MIN_STEPS_PER_PERIOD)?,
            damping_source_check(
                "transient.damping-source",
                damping_val,
                self.damping_source.as_deref(),
            )?,
            match found.energy_balance_relative_error {
                Some(error) => transient_energy_balance(error, ENERGY_BALANCE_TOL)?,
                None => ReportCheck::new(
                    "transient.energy-balance",
                    1,
                    "Energy balance requires work and dissipation histories.",
                    (),
                    isogaze_verify::CheckOutcome {
                        verdict: isogaze_verify::Verdict::NotApplicable,
                        reason: "The work check requires one undamped body with nodal loads and no base motion.".into(),
                        evidence: Vec::new(),
                    },
                )?,
            },
            modes_check,
            small_amplitude_check(
                "transient.small-displacement",
                found.peak_displacement_m,
                model.extent_m(),
                AMPLITUDE_TO_SIZE,
            )?,
            expected_values(&model.case.expected_values(&evidence.outputs))?,
        ];
        if self.base_acceleration.is_none()
            && self.damping_ratio.unwrap_or(0.0) == 0.0
            && self.rayleigh_alpha_per_s.unwrap_or(0.0) == 0.0
            && self.rayleigh_beta_s.unwrap_or(0.0) == 0.0
            && let Some(check) = super::hand_estimate::axial_bar_check(
                model,
                self.support_step(),
                self.transient_step(),
                found.peak_displacement_m,
                Some(self.duration_s),
            )?
        {
            checks.push(check);
        }
        Ok(checks)
    }

    fn conditions(&self) -> Conditions {
        conditions::known(&self.model)
    }

    fn reached(&self, evidence: &GeneralEvidence) -> Parameters {
        conditions::reached(&self.model, evidence)
    }

    fn limits(&self) -> serde_json::Value {
        serde_json::json!({
            "min_steps_per_period": MIN_STEPS_PER_PERIOD,
            "energy_balance_tolerance": ENERGY_BALANCE_TOL,
            "amplitude_to_size": AMPLITUDE_TO_SIZE,
        })
    }

    fn limitations(&self) -> Vec<String> {
        vec![
            "Transient response uses linear small-displacement theory and constant material properties."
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

fn nearest_time_index(times: &[f64], target: f64) -> usize {
    times
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (*a - target).abs().total_cmp(&(*b - target).abs()))
        .map(|(i, _)| i)
        .unwrap_or(0)
}

fn direct_work_error(dat: &str, times: &[f64], work: &[f64]) -> Result<f64, SolveError> {
    let missing =
        || SolveError::Failed("Direct transient energy frames are missing or misaligned".into());
    let mut stored = vec![0.0; times.len()];
    for label in ["total internal energy", "total kinetic energy"] {
        let mut lines = dat.lines().filter(|line| !line.trim().is_empty());
        for (i, &time) in times.iter().enumerate() {
            let header = lines
                .find(|line| line.trim_start().starts_with(label))
                .ok_or_else(missing)?;
            let printed = header
                .split_whitespace()
                .last()
                .and_then(|v| v.parse::<f64>().ok())
                .ok_or_else(missing)?;
            let energy = lines
                .next()
                .and_then(|s| s.trim().parse::<f64>().ok())
                .ok_or_else(missing)?;
            if !energy.is_finite()
                || !printed.is_finite()
                || (printed - time).abs() > time.abs() * 1e-5
            {
                return Err(missing());
            }
            stored[i] += energy;
        }
    }
    let mut scale = 0.0_f64;
    let mut residual = 0.0_f64;
    for (energy, &input) in stored.into_iter().zip(work) {
        scale = scale.max(energy.abs()).max(input.abs());
        residual = residual.max((energy - input).abs());
    }
    Ok(residual / scale.max(f64::MIN_POSITIVE))
}

#[cfg(test)]
mod direct_energy_tests {
    use super::*;

    #[test]
    fn direct_fields_reject_energy_loss_even_if_final_energy_recovers() {
        let dat = "total internal energy for set SECTION0 and time 0.1\n3.0\ntotal kinetic energy for set SECTION0 and time 0.1\n1.0\ntotal internal energy for set SECTION0 and time 0.2\n5.0\ntotal kinetic energy for set SECTION0 and time 0.2\n0.0";
        let times = [0.1, 0.2];
        assert_eq!(direct_work_error(dat, &times, &[4., 5.]).unwrap(), 0.0);
        assert_eq!(direct_work_error(dat, &times, &[2., 5.]).unwrap(), 0.4);
        assert!(direct_work_error(dat, &[0.1, 0.3], &[4., 5.]).is_err());
    }
}
