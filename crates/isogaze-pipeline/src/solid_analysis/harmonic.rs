use super::result_size::StoredFields;
use super::{
    SolidModel, deck,
    frequency::{mass_check, require_quadratic},
    modes, results,
};
use crate::solid_analysis::conditions::{self, Parameters};
use crate::{
    CaseError, GeneralCase, MeshQuality, Solution, SolveError, Solver,
    connector::{Connector, ConnectorResult},
    general::{Analysis, Place, Quantity, Statistic, Step, VectorComponent},
    general_evidence::{AnalysisEvidence, GeneralEvidence, HarmonicEvidence},
    geometry::*,
    solid_mesh::SolidMesh,
    verification::ResultSources,
};
use isogaze_verify::{
    Conditions, MeshFailure, ReportCheck,
    analysis::{
        expected_values, finite_element_mesh,
        harmonic::{
            HarmonicLimits, damping_source, missing_modes, modes_cover_range, small_amplitude,
        },
        mode_resolution, solver_finished,
    },
};
use std::{fmt::Write, path::Path};

const LIMITS: HarmonicLimits = HarmonicLimits {
    highest_mode_to_range: 1.5,
    missing_part_of_response: 0.02,
    midside_deviation: 0.3,
    amplitude_to_size: 0.1,
};
const ALMOST_STATIC: f64 = 1e-3;
const HARDLY_MOVES: f64 = 1e-3;
const SIX_PRINTED_DIGITS: f64 = 1e-5;

#[derive(Debug, Clone, Copy)]
struct Sweep {
    from_hz: f64,
    to_hz: f64,
    points: u32,
    damping_ratio: f64,
}

#[derive(Debug)]
pub(crate) struct Harmonic {
    model: SolidModel,
    modes: u32,
    sweep: Sweep,
    damping_source: Option<String>,
    requested_hz: Vec<f64>,
}

struct Response {
    frequency_hz: f64,
    real: Vec<Vector>,
    imaginary: Vec<Vector>,
}

impl Response {
    fn read(block: &str, points: usize) -> Result<Self, SolveError> {
        let rows = crate::calculix::read_field(block, "PDISP", 6, points)?;
        let part = |of: fn(f64) -> f64| {
            rows.chunks_exact(6)
                .map(|row| std::array::from_fn(|axis| row[axis] * of(row[axis + 3].to_radians())))
                .collect()
        };
        Ok(Self {
            frequency_hz: modes::printed_value(block)?,
            real: part(f64::cos),
            imaginary: part(f64::sin),
        })
    }

    fn amplitude_at(&self, node: usize, component: VectorComponent) -> f64 {
        amplitude(self.real[node], self.imaginary[node], component)
    }

    fn largest_m(&self) -> f64 {
        (0..self.real.len())
            .map(|node| self.amplitude_at(node, VectorComponent::Magnitude))
            .fold(0., f64::max)
    }

    fn at(
        &self,
        model: &SolidModel,
        place: &Place,
        component: VectorComponent,
    ) -> Result<f64, CaseError> {
        if let Place::Region {
            statistic: Statistic::Minimum | Statistic::Maximum,
            ..
        } = place
        {
            return model.at(place, |node| self.amplitude_at(node, component));
        }
        let mean = |part: &[Vector]| -> Result<Vector, CaseError> {
            Ok([
                model.at(place, |node| part[node][0])?,
                model.at(place, |node| part[node][1])?,
                model.at(place, |node| part[node][2])?,
            ])
        };
        Ok(amplitude(
            mean(&self.real)?,
            mean(&self.imaginary)?,
            component,
        ))
    }
}

fn larger_or_nan(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}

fn relative_loss(lost_m: f64, found_m: f64, largest_m: f64) -> f64 {
    lost_m / larger_or_nan(found_m, HARDLY_MOVES * largest_m)
}

fn is_printed_as(hz: f64, printed_hz: f64) -> bool {
    (printed_hz - hz).abs() <= SIX_PRINTED_DIGITS * hz
}

fn amplitude(real: Vector, imaginary: Vector, component: VectorComponent) -> f64 {
    let one = |axis: usize| real[axis].hypot(imaginary[axis]);
    match component {
        VectorComponent::X => one(0),
        VectorComponent::Y => one(1),
        VectorComponent::Z => one(2),
        VectorComponent::Magnitude => {
            let [a, b, c] = [
                dot(real, real),
                dot(imaginary, imaginary),
                dot(real, imaginary),
            ];
            (0.5 * (a + b + (a - b).hypot(2. * c))).sqrt()
        }
    }
}

impl Harmonic {
    pub(crate) fn new(case: &GeneralCase, mesh: SolidMesh) -> Result<Self, SolveError> {
        let model = SolidModel::new(case, mesh);
        let [first, second] = case.steps() else {
            unreachable!("a harmonic case has two steps");
        };
        let Analysis::Frequency {
            modes,
            rigid_body_modes,
            ..
        } = first.analysis
        else {
            unreachable!("a harmonic case starts with a frequency step");
        };
        let Analysis::Harmonic {
            from_hz,
            to_hz,
            points,
            damping_ratio,
            ref damping_source,
            ..
        } = second.analysis
        else {
            unreachable!("a harmonic case ends with a harmonic step");
        };
        if rigid_body_modes > 0 {
            return Err(CaseError::UnsupportedAnalysis(
                "a harmonic step on a body with free motions. Hold every free motion. The response of a free body".into(),
            )
            .into());
        }
        require_quadratic(&model.mesh.elements)?;
        model.require_held_bodies(first)?;
        model.require_places()?;
        let mut requested_hz: Vec<f64> = case
            .outputs()
            .iter()
            .filter_map(|output| match output.quantity {
                Quantity::ResponseAmplitude { frequency_hz, .. } => frequency_hz,
                _ => None,
            })
            .collect();
        requested_hz.sort_by(f64::total_cmp);
        requested_hz.dedup();
        Ok(Self {
            modes,
            sweep: Sweep {
                from_hz,
                to_hz,
                points,
                damping_ratio,
            },
            damping_source: damping_source.clone(),
            requested_hz,
            model,
        })
    }

    fn supported_step(&self) -> &Step {
        &self.model.case.steps()[0]
    }

    fn loaded_step(&self) -> &Step {
        &self.model.case.steps()[1]
    }

    fn almost_static_hz(&self) -> f64 {
        ALMOST_STATIC * self.sweep.from_hz.min(self.model.wave_crossing_hz())
    }

    fn loads(&self, text: &mut String) {
        deck::loads(text, &self.model, self.loaded_step());
        if let Analysis::Harmonic {
            base_acceleration: Some(shaking),
            ..
        } = self.loaded_step().analysis
        {
            deck::inertia_of_moving_base(text, &self.model, shaking.vector_m_s2);
        }
    }

    fn response_step(&self, text: &mut String, range: &str) {
        writeln!(
            text,
            "*STEP\n*STEADY STATE DYNAMICS\n{range}\n*MODAL DAMPING\n1,{},{:.10e}",
            self.modes, self.sweep.damping_ratio
        )
        .unwrap();
        self.loads(text);
        text.push_str("*NODE FILE\nPU\n*END STEP\n");
    }
}

impl Harmonic {
    fn finish(
        &self,
        generation: u64,
        table: modes::ModeTable,
        shapes: Vec<Vec<Vector>>,
        fixed_load: Vec<Vector>,
        mut responses: Vec<Response>,
        sources: ResultSources,
    ) -> Result<ConnectorResult, SolveError> {
        let model = &self.model;
        let points = model.mesh.points.len();
        let missing = || SolveError::Failed("The frequency sweep is incomplete.".into());
        let almost_static_hz = self.almost_static_hz();
        let is_at = |response: &Response, hz: f64| is_printed_as(hz, response.frequency_hz);
        let almost_static = responses.pop().ok_or_else(missing)?;
        if !is_at(&almost_static, almost_static_hz) {
            return Err(missing());
        }
        while responses
            .last()
            .is_some_and(|response| is_at(response, almost_static_hz))
        {
            responses.pop();
        }
        let sweep_end = responses
            .iter()
            .position(|response| is_at(response, self.sweep.to_hz))
            .ok_or_else(missing)?;
        let (sweep, requested) = responses.split_at(sweep_end + 1);
        let at_frequency = |hz: f64| {
            requested
                .iter()
                .find(|response| is_at(response, hz))
                .ok_or_else(missing)
        };
        let peak = |place: &Place, component| -> Result<(&Response, f64), CaseError> {
            let mut best = (&sweep[0], f64::NEG_INFINITY);
            for response in sweep {
                let found = response.at(model, place, component)?;
                if found > best.1 {
                    best = (response, found);
                }
            }
            Ok(best)
        };
        for &hz in &self.requested_hz {
            at_frequency(hz)?;
        }
        let mut missing_part: f64 = 0.;
        let outputs = model.outputs(|output| match &output.quantity {
            Quantity::ResponseAmplitude {
                place,
                component,
                frequency_hz,
            } => {
                let (response, found) = match frequency_hz {
                    Some(hz) => {
                        let response =
                            at_frequency(*hz).expect("the requested responses were found above");
                        (response, response.at(model, place, *component)?)
                    }
                    None => peak(place, *component)?,
                };
                let lost = Response {
                    frequency_hz: 0.,
                    real: almost_static
                        .real
                        .iter()
                        .zip(&fixed_load)
                        .map(|(&modal, &full)| subtract(full, modal))
                        .collect(),
                    imaginary: vec![[0.; 3]; points],
                };
                missing_part = larger_or_nan(
                    missing_part,
                    relative_loss(
                        lost.at(model, place, *component)?,
                        found,
                        response.largest_m(),
                    ),
                );
                Ok(found)
            }
            Quantity::ResonanceFrequency { place, component } => {
                Ok(peak(place, *component)?.0.frequency_hz)
            }
            other => unreachable!("a parsed harmonic case has no output {other:?}"),
        })?;
        let highest = sweep
            .iter()
            .max_by(|a, b| a.largest_m().total_cmp(&b.largest_m()))
            .ok_or_else(missing)?;
        let peak_shape: Vec<Vector> = (0..points)
            .map(|node| {
                [VectorComponent::X, VectorComponent::Y, VectorComponent::Z]
                    .map(|component| highest.amplitude_at(node, component))
            })
            .collect();
        let mut fields = vec![results::point_field("peak_amplitude_m", &peak_shape)];
        fields.extend(modes::shape_fields(&shapes));
        let evidence = HarmonicEvidence {
            midside_deviation: shapes
                .iter()
                .map(|shape| modes::midside_deviation(&model.mesh.elements, shape))
                .collect(),
            sweep_hz: sweep.iter().map(|response| response.frequency_hz).collect(),
            largest_amplitude_m: sweep.iter().map(Response::largest_m).collect(),
            missing_part_of_response: missing_part,
            moving_mass_kg: table.moving_mass_kg,
            effective_mass_kg: table.effective_mass_kg,
            frequencies_hz: table.frequencies_hz,
        };
        Ok(ConnectorResult {
            dataset: results::dataset(model, generation, fields)?.into(),
            evidence: GeneralEvidence {
                capability: model.case.capability(),
                outputs,
                details: AnalysisEvidence::Harmonic(evidence),
            },
            sources,
        })
    }
}

impl Connector for Harmonic {
    fn write(&self, directory: &Path) -> Result<&'static str, SolveError> {
        let supports = self.model.supports(self.supported_step());
        let mut text = deck::model(&self.model, deck::MaterialCards { density: true });
        deck::node_sets(&mut text, &self.model, &supports);
        deck::fixed(&mut text, &supports);
        let solver = deck::equation_solver(&self.model);
        writeln!(
            text,
            "*STEP\n*FREQUENCY,STORAGE=YES{solver}\n{}\n*NODE FILE\nU\n*END STEP",
            self.modes
        )
        .unwrap();
        self.response_step(
            &mut text,
            &format!(
                "{:.10e},{:.10e},{}",
                self.sweep.from_hz, self.sweep.to_hz, self.sweep.points
            ),
        );
        for hz in self
            .requested_hz
            .iter()
            .copied()
            .chain([self.almost_static_hz()])
        {
            self.response_step(&mut text, &format!("{hz:.10e},{hz:.10e},2"));
        }
        writeln!(text, "*STEP\n*STATIC{solver}").unwrap();
        self.loads(&mut text);
        text.push_str("*NODE FILE\nU\n*END STEP\n");
        deck::save(&text, directory)
    }

    fn require_storable_result(&self, _solver: Solver, limit: u64) -> Result<(), SolveError> {
        self.model.require_storable_result(
            StoredFields {
                mode_shapes: self.modes,
                movements: 1,
                ..Default::default()
            },
            limit,
        )
    }

    fn read(&self, work: &Path, log: &str, generation: u64) -> Result<ConnectorResult, SolveError> {
        results::require_finished(log, "harmonic step")?;
        let model = &self.model;
        let modes = self.modes as usize;
        let points = model.mesh.points.len();
        let blocks = modes::Blocks::read(work)?;
        let missing = || SolveError::Failed("CalculiX did not write every response".into());
        let mut shapes = blocks.vectors(points)?;
        let fixed_load = shapes.pop().ok_or_else(missing)?;
        if shapes.len() != modes {
            return Err(missing());
        }
        let responses = blocks
            .of("PDISP")
            .map(|block| Response::read(block, points))
            .collect::<Result<Vec<_>, _>>()?;
        let table = modes::ModeTable::read(work, modes)?.with_more_digits(&shapes)?;
        let shapes = shapes.iter().map(modes::ModeShape::scaled_to_one).collect();
        self.finish(
            generation,
            table,
            shapes,
            fixed_load.movement,
            responses,
            ResultSources::calculix(work)?,
        )
    }

    fn write_aster(&self, directory: &Path) -> Result<&'static str, SolveError> {
        let mut sweep = vec![
            self.sweep.from_hz,
            self.sweep.to_hz,
            f64::from(self.sweep.points),
            self.sweep.damping_ratio,
        ];
        sweep.extend(&self.requested_hz);
        sweep.push(self.almost_static_hz());
        super::aster::write_step(
            &self.model,
            directory,
            Some((self.loaded_step(), sweep)),
            None,
        )
    }

    fn read_aster(
        &self,
        work: &Path,
        log: &str,
        generation: u64,
    ) -> Result<ConnectorResult, SolveError> {
        type ModalFields = (Vec<f64>, Vec<Vector>, Vector, Vec<Vec<Vector>>);
        type Spectrum = (
            ModalFields,
            Vec<Vector>,
            Vec<(f64, Vec<Vector>, Vec<Vector>)>,
        );
        let ((fields, fixed_load, rows), sources) = super::aster::read::<Spectrum>(work, log)?;
        let (frequencies_hz, effective_mass_kg, moving_mass_kg, mut shapes) = fields;
        let points = self.model.mesh.points.len();
        let modes = self.modes as usize;
        super::aster::normalize(&mut shapes, points, modes)?;
        if frequencies_hz.len() != modes
            || effective_mass_kg.len() != modes
            || fixed_load.len() != points
            || rows.len() != self.sweep.points as usize + self.requested_hz.len() + 1
            || rows
                .iter()
                .any(|(_, real, imaginary)| real.len() != points || imaginary.len() != points)
        {
            return Err(SolveError::Failed(
                "The Code_Aster sweep has an incomplete response or mode shape.".into(),
            ));
        }
        let table = modes::ModeTable {
            frequencies_hz,
            effective_mass_kg,
            moving_mass_kg,
        };
        let responses = rows
            .into_iter()
            .map(|(frequency_hz, real, imaginary)| Response {
                frequency_hz,
                real,
                imaginary,
            })
            .collect();
        self.finish(generation, table, shapes, fixed_load, responses, sources)
    }

    fn checks(
        &self,
        solution: &Solution,
        evidence: &GeneralEvidence,
    ) -> Result<Vec<ReportCheck>, SolveError> {
        let AnalysisEvidence::Harmonic(found) = &evidence.details else {
            return Err(results::foreign_evidence());
        };
        let model = &self.model;
        let in_reach: Vec<f64> = found
            .frequencies_hz
            .iter()
            .zip(&found.midside_deviation)
            .enumerate()
            .filter(|(index, (hz, _))| {
                *index == 0 || **hz <= LIMITS.highest_mode_to_range * self.sweep.to_hz
            })
            .map(|(_, (_, &deviation))| deviation)
            .collect();
        Ok(vec![
            solver_finished(
                if solution.provenance.solver == Solver::CodeAster {
                    solution.log.contains("ARRET NORMAL")
                } else {
                    results::finished(&solution.log)
                },
                "The solver did not finish the harmonic step.",
            )?,
            finite_element_mesh(model.quality(), &model.mesh_limits())?,
            mass_check(
                model,
                self.supported_step(),
                &found.effective_mass_kg,
                found.moving_mass_kg,
            )?,
            modes_cover_range(
                found.frequencies_hz.last().copied().unwrap_or(f64::NAN),
                self.sweep.to_hz,
                &LIMITS,
            )?,
            missing_modes(found.missing_part_of_response, &LIMITS)?,
            mode_resolution(
                "harmonic.mesh-resolution",
                &in_reach,
                LIMITS.midside_deviation,
            )?,
            damping_source(self.sweep.damping_ratio, self.damping_source.as_deref())?,
            small_amplitude(
                found.largest_amplitude_m.iter().copied().fold(0., f64::max),
                model.extent_m(),
                &LIMITS,
            )?,
            expected_values(&model.case.expected_values(&evidence.outputs))?,
        ])
    }

    fn conditions(&self) -> Conditions {
        conditions::known(&self.model)
    }

    fn reached(&self, evidence: &GeneralEvidence) -> Parameters {
        conditions::reached(&self.model, evidence)
    }

    fn limits(&self) -> serde_json::Value {
        serde_json::json!(LIMITS)
    }

    fn limitations(&self) -> Vec<String> {
        vec![
            "Every mode has the same damping ratio. A real structure damps each mode differently."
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frequency_printed_with_six_digits_is_recognized() {
        assert!(is_printed_as(0.030937332, 0.0309373));
        assert!(!is_printed_as(0.030937332, 0.0309383));
    }

    #[test]
    fn the_noise_of_a_direction_that_hardly_moves_is_not_a_missing_mode() {
        let passes =
            |lost, found| relative_loss(lost, found, 1e-4) <= LIMITS.missing_part_of_response;
        assert!(passes(1.7e-16, 5.7e-16));
        assert!(passes(0., 0.));
        assert!(!passes(3e-6, 1e-4));
        assert!(!passes(3e-9, 1e-7));
        assert!(!passes(1e-5, 0.));
        assert!(!passes(1e-9, f64::NAN));
        assert!(larger_or_nan(f64::NAN, 0.).is_nan());
        assert!(relative_loss(0., 0., 0.).is_nan());
    }

    #[test]
    fn the_amplitude_of_a_circular_motion_is_its_radius() {
        let of = |real, imaginary| amplitude(real, imaginary, VectorComponent::Magnitude);
        assert!((of([1., 0., 0.], [0., 1., 0.]) - 1.).abs() < 1e-12);
        assert!((of([3., 0., 0.], [4., 0., 0.]) - 5.).abs() < 1e-12);
        assert!((of([1., 1., 0.], [0., 0., 0.]) - 2_f64.sqrt()).abs() < 1e-12);
    }
}
