use super::result_size::StoredFields;
use super::{SolidModel, deck, frequency::require_quadratic, modes, results};
use crate::solid_analysis::conditions::{self, Parameters};
use crate::{
    GeneralCase, MeshQuality, Solution, SolveError, Solver,
    connector::{Connector, ConnectorResult},
    general::{Analysis, ConditionKind, Quantity, Step},
    general_evidence::{AnalysisEvidence, BucklingEvidence, GeneralEvidence},
    geometry::*,
    solid_mesh::SolidMesh,
    verification::ResultSources,
};
use isogaze_verify::{
    Conditions, MeshFailure, ReportCheck,
    analysis::{
        buckling::{
            BucklingLimits, linear_value_alone, load_direction, movement_before_buckling,
            yield_before_buckling,
        },
        expected_values, finite_element_mesh, mode_resolution, solver_finished,
    },
};
use std::{collections::BTreeMap, fmt::Write, path::Path};

const LIMITS: BucklingLimits = BucklingLimits {
    midside_deviation: 0.3,
    movement_before_buckling_to_size: 0.02,
};

#[derive(Debug)]
pub(crate) struct Buckling {
    model: SolidModel,
    modes: u32,
    uniform_displacement: Option<([bool; 3], Vec<usize>)>,
}

impl Buckling {
    pub(crate) fn new(case: &GeneralCase, mesh: SolidMesh) -> Result<Self, SolveError> {
        let model = SolidModel::new(case, mesh);
        let step = &case.steps()[0];
        let Analysis::Buckling { modes } = step.analysis else {
            unreachable!("a buckling case has one buckling step");
        };
        require_quadratic(&model.mesh.elements)?;
        model.require_held_bodies(step)?;
        let mut uniform_displacement = None;
        for (surface, condition) in model.on_surfaces(step) {
            let ConditionKind::UniformDisplacement { axes } = condition.kind else {
                continue;
            };
            if uniform_displacement.is_some() || surface.measure.nodes.len() < 2 {
                return Err(SolveError::InvalidCase(
                    "A buckling step can tie displacements on one region with at least two nodes."
                        .into(),
                ));
            }
            if model.supports(step).iter().any(|support| {
                support
                    .axes
                    .iter()
                    .zip(axes)
                    .any(|(fixed, tied)| *fixed && tied)
                    && support
                        .nodes
                        .iter()
                        .any(|node| surface.measure.nodes.contains(node))
            }) {
                return Err(SolveError::InvalidCase(format!(
                    "Uniform displacement on {} overlaps a fixed displacement in the same direction.",
                    surface.name
                )));
            }
            uniform_displacement = Some((axes, surface.measure.nodes.iter().copied().collect()));
        }
        Ok(Self {
            model,
            modes,
            uniform_displacement,
        })
    }

    fn step(&self) -> &Step {
        &self.model.case.steps()[0]
    }

    fn stress_to_strength(&self, found: &BucklingEvidence) -> Option<f64> {
        let factor = found.factors.first()?.abs();
        self.model
            .case
            .bodies()
            .iter()
            .filter_map(|body| {
                let origin = self.model.case.material_of(body).origin.as_ref()?;
                let stress = found.maximum_stress_pa.get(body.name.as_str())?;
                Some(factor * stress / origin.strength_pa?)
            })
            .max_by(f64::total_cmp)
    }
}

impl Buckling {
    fn fields(
        &self,
        generation: u64,
        factors: Vec<f64>,
        shapes: Vec<Vec<Vector>>,
        movement: &[Vector],
        stress: Vec<[f64; 6]>,
        sources: ResultSources,
    ) -> Result<ConnectorResult, SolveError> {
        let model = &self.model;
        let outputs = model.outputs(|output| match output.quantity {
            Quantity::BucklingFactor { mode } => Ok(factors[mode as usize - 1]),
            ref other => unreachable!("a parsed buckling case has no output {other:?}"),
        })?;
        let elements: Vec<_> = model.mesh.elements.iter().collect();
        let maximum_stress_pa: BTreeMap<String, f64> = model
            .case
            .bodies()
            .iter()
            .zip(&model.bodies)
            .map(|(body, parts)| {
                let largest = parts
                    .elements
                    .iter()
                    .flat_map(|&element| elements[element])
                    .map(|&node| results::von_mises(stress[node]))
                    .fold(0., f64::max);
                (body.name.to_string(), largest)
            })
            .collect();
        let evidence = BucklingEvidence {
            factors,
            largest_movement_m: movement.iter().map(|&u| norm(u)).fold(0., f64::max),
            maximum_stress_pa,
            midside_deviation: shapes
                .iter()
                .map(|shape| modes::midside_deviation(&model.mesh.elements, shape))
                .collect(),
        };
        let mut fields = modes::shape_fields(&shapes);
        fields.push(results::point_field("displacement_m", movement));
        fields.push(results::point_field("stress_pa", &stress));
        Ok(ConnectorResult {
            dataset: results::dataset(model, generation, fields)?.into(),
            evidence: GeneralEvidence {
                capability: model.case.capability(),
                outputs,
                details: AnalysisEvidence::Buckling(evidence),
            },
            sources,
        })
    }
}

impl Connector for Buckling {
    fn write(&self, directory: &Path) -> Result<&'static str, SolveError> {
        let supports = self.model.supports(self.step());
        let mut text = deck::model(&self.model, deck::MaterialCards::default());
        deck::node_sets(&mut text, &self.model, &supports);
        deck::fixed(&mut text, &supports);
        if let Some((axes, nodes)) = &self.uniform_displacement {
            let reference_node = nodes[0] + 1;
            for (axis, tied) in axes.iter().enumerate() {
                if *tied {
                    let dof = axis + 1;
                    for &node in &nodes[1..] {
                        let node = node + 1;
                        writeln!(
                            text,
                            "*EQUATION\n2\n{node},{dof},1.,{reference_node},{dof},-1."
                        )
                        .unwrap();
                    }
                }
            }
        }
        writeln!(
            text,
            "*STEP\n*BUCKLE{}\n{}",
            deck::equation_solver(&self.model),
            self.modes
        )
        .unwrap();
        deck::loads(&mut text, &self.model, self.step());
        text.push_str("*NODE FILE\nU\n*EL FILE\nS\n*END STEP\n");
        deck::save(&text, directory)
    }

    fn require_storable_result(&self, _solver: Solver, limit: u64) -> Result<(), SolveError> {
        self.model.require_storable_result(
            StoredFields {
                mode_shapes: self.modes,
                movements: 1,
                values_per_point: 6,
            },
            limit,
        )
    }

    fn read(&self, work: &Path, log: &str, generation: u64) -> Result<ConnectorResult, SolveError> {
        results::require_finished(log, "buckling step")?;
        let model = &self.model;
        let modes = self.modes as usize;
        let points = model.mesh.points.len();
        let blocks = modes::Blocks::read(work)?;
        let movement = blocks.vectors(points)?;
        let [given, shapes @ ..] = movement.as_slice() else {
            return Err(SolveError::Failed("CalculiX gave no buckling shape".into()));
        };
        if shapes.len() != modes {
            return Err(SolveError::Failed(format!(
                "CalculiX gave {} buckling modes and {modes} were requested",
                shapes.len()
            )));
        }
        let stress = blocks.first_stress(points)?;
        let factors: Vec<f64> = shapes.iter().map(|shape| shape.printed_value).collect();
        let shapes: Vec<_> = shapes.iter().map(modes::ModeShape::scaled_to_one).collect();
        self.fields(
            generation,
            factors,
            shapes,
            &given.movement,
            stress,
            ResultSources::calculix(work)?,
        )
    }

    fn write_aster(&self, directory: &Path) -> Result<&'static str, SolveError> {
        if self.uniform_displacement.is_some() {
            return Err(SolveError::Unsupported("Replace the rigid end coupling with an explicit force and supports for the Code_Aster buckling route.".into()));
        }
        super::aster::write(&self.model, directory)
    }

    fn read_aster(
        &self,
        work: &Path,
        log: &str,
        generation: u64,
    ) -> Result<ConnectorResult, SolveError> {
        let (fields, sources) =
            super::aster::read::<(Vec<f64>, Vec<Vec<Vector>>, Vec<Vector>, Vec<[f64; 6]>)>(
                work, log,
            )?;
        let (factors, mut shapes, movement, stress) = fields;
        let count = self.modes as usize;
        let nodes = self.model.mesh.points.len();
        if factors.len() != count || movement.len() != nodes || stress.len() != nodes {
            return Err(SolveError::Failed(
                "Code_Aster returned incomplete buckling results. Check the preload and mesh."
                    .into(),
            ));
        }
        super::aster::normalize(&mut shapes, nodes, count)?;
        self.fields(generation, factors, shapes, &movement, stress, sources)
    }

    fn checks(
        &self,
        solution: &Solution,
        evidence: &GeneralEvidence,
    ) -> Result<Vec<ReportCheck>, SolveError> {
        let AnalysisEvidence::Buckling(found) = &evidence.details else {
            return Err(results::foreign_evidence());
        };
        let model = &self.model;
        let lowest = found.factors.first().copied().unwrap_or(f64::NAN);
        Ok(vec![
            solver_finished(
                if solution.provenance.solver == Solver::CodeAster {
                    solution.log.contains("ARRET NORMAL")
                } else {
                    results::finished(&solution.log)
                },
                "The solver did not finish the buckling step.",
            )?,
            finite_element_mesh(model.quality(), &model.mesh_limits())?,
            load_direction(&found.factors)?,
            movement_before_buckling(
                lowest.abs() * found.largest_movement_m,
                model.extent_m(),
                &LIMITS,
            )?,
            yield_before_buckling(self.stress_to_strength(found))?,
            mode_resolution(
                "buckling.mesh-resolution",
                &found.midside_deviation,
                LIMITS.midside_deviation,
            )?,
            linear_value_alone(&found.factors)?,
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
        vec!["The buckling factor belongs to a perfect shape and an elastic material. Imperfections and yielding can make the real structure fail at a much lower load.".into()]
    }

    fn mesh_quality(&self) -> Option<MeshQuality> {
        self.model.mesh_quality()
    }

    fn mesh_failures(&self) -> Vec<MeshFailure> {
        self.model.mesh_failures()
    }
}
