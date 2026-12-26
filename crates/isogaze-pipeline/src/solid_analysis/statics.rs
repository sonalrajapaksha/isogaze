use super::result_size::StoredFields;
use super::{
    SolidModel, deck,
    outputs::{stress_component, vector_component},
    results,
};
use crate::solid_analysis::conditions::{self, Parameters};
use crate::{
    CaseError, GeneralCase, MeshQuality, Solution, SolveError, Solver, calculix,
    connector::{Connector, ConnectorResult},
    general::{JointCriterion, Quantity},
    general_evidence::{AnalysisEvidence, GeneralEvidence, StaticEvidence},
    geometry::*,
    solid_mesh::SolidMesh,
    verification::ResultSources,
};
use isogaze_verify::{
    Conditions, MeshFailure, ReportCheck,
    analysis::{
        expected_values, finite_element_mesh, moment_balance, solver_finished,
        statics::{
            StaticLimits, elastic_yield, force_balance, node_equilibrium, small_displacement,
        },
    },
};
use std::{collections::BTreeMap, path::Path};

pub(super) const LIMITS: StaticLimits = StaticLimits {
    force_balance_relative: 1.01e-4,
    displacement_to_size: 0.1,
    volume_above_strength: 0.01,
};

const UNREACHABLE_YIELD: &str = "*PLASTIC\n1.e20,0.\n";

#[derive(Debug)]
pub(crate) struct Statics {
    model: SolidModel,
}

impl Statics {
    pub(crate) fn new(case: &GeneralCase, mesh: SolidMesh) -> Result<Self, SolveError> {
        let order = if matches!(mesh.elements, crate::solid::Elements::Hexahedra(_)) {
            1
        } else {
            2
        };
        if case
            .bodies()
            .iter()
            .any(|body| body.solid_order.is_some_and(|requested| requested != order))
        {
            return Err(SolveError::InvalidMesh("The order of the solid mesh differs from the requested solid_order. Regenerate the mesh with the requested order.".into()));
        }
        let model = SolidModel::new(case, mesh);
        model.require_held_bodies(&case.steps()[0])?;
        model.require_places()?;
        Ok(Self { model })
    }

    fn stress_in_bodies(&self, solution: &Solution) -> Result<BTreeMap<String, f64>, SolveError> {
        let stress = calculix::point_field(&solution.dataset, "stress_pa", 6)?;
        let at = |index| stress.values.value_f64(index).unwrap_or(f64::NAN);
        Ok(self.model.largest_in_bodies(|node| {
            results::von_mises(std::array::from_fn(|component| at(6 * node + component)))
        }))
    }
}

impl Statics {
    fn fields(
        &self,
        generation: u64,
        displacement: Vec<Vector>,
        stress: Vec<[f64; 6]>,
        internal: Vec<Vector>,
        sources: ResultSources,
    ) -> Result<ConnectorResult, SolveError> {
        let model = &self.model;
        let step = &model.case.steps()[0];
        let applied = model.applied_loads(step);
        let held = model.held_axes(step);
        let reaction = |node: usize| -> Vector {
            let load = applied.get(&node).copied().unwrap_or_default();
            let axes = held.get(&node).copied().unwrap_or_default();
            std::array::from_fn(|axis| {
                if axes[axis] {
                    internal[node][axis] - load[axis]
                } else {
                    0.
                }
            })
        };
        let outputs = model.outputs(|output| match &output.quantity {
            Quantity::ContinuumIndex{place,law}=>{
                let weights=model.weights(place)?;
                let values=weights.keys().map(|&node|super::continuum::index(stress[node],*law).map(|index|(node,index))).collect::<Result<BTreeMap<_,_>,_>>()?;
                model.at(place,|node|values[&node])
            },
            Quantity::JointUtilization{face,law}=>{
                let area=&model.mesh.surface(face)?.measure;
                let refuse=|reason:&str| CaseError::UnsuitableRegion{region:face.to_string(),detail:reason.into()};
                if area.area<=0. || norm(area.outward_area)<area.area*(1.-1e-7) {
                    return Err(refuse("Choose one flat weld throat or bond plane with consistent outward normals. Split curved faces into planar patches."));
                }
                let normal=scale(area.outward_area,1./area.area);
                let traction=area.node_share.iter().fold([0.;3],|sum,(&node,&weight)|{
                    let [xx,yy,zz,xy,yz,zx]=stress[node];
                    let t=[[xx,xy,zx],[xy,yy,yz],[zx,yz,zz]].map(|row|dot(row,normal));
                    add(sum,scale(t,weight))
                });
                let opening=dot(traction,normal);
                let shear=norm(subtract(traction,scale(normal,opening)));
                match *law{
                    JointCriterion::Weld{allowable_pa}=>Ok(opening.hypot(3_f64.sqrt()*shear)/allowable_pa),
                    JointCriterion::Adhesive{peel_strength_pa,shear_strength_pa}=>Ok((opening.max(0.)/peel_strength_pa).hypot(shear/shear_strength_pa)),
                    JointCriterion::Gasket{minimum_pa,maximum_pa}=>{
                        if opening>=0. || shear>0.01*opening.abs(){
                            return Err(refuse("The gasket is open or carries significant shear. Check preload and use a contact model for slip or lift-off."));
                        }
                        Ok((minimum_pa/(-opening)).max(-opening/maximum_pa))
                    }
                }
            }
            Quantity::ModeI { .. } => model.crack_opening(&output.quantity, &displacement),
            Quantity::Displacement { place, component } => model.at(place, |node| {
                vector_component(*component, displacement[node])
            }),
            Quantity::Stress { place, component } => {
                model.at(place, |node| stress_component(*component, stress[node]))
            }
            Quantity::ReactionForce { region, component } => {
                let nodes = &model.mesh.surface(region)?.measure.nodes;
                let total = nodes
                    .iter()
                    .fold([0.; 3], |sum, &node| add(sum, reaction(node)));
                Ok(vector_component(*component, total))
            }
            other => unreachable!("a parsed static case has no output {other:?}"),
        })?;
        let force_scale_n = model.largest_region_force(step, reaction);
        let reactions = held.keys().map(|&node| (node, reaction(node))).collect();
        let node_residual_n = deck::is_iterative(model).then(|| {
            (0..model.mesh.points.len())
                .flat_map(|node| {
                    let load = applied.get(&node).copied().unwrap_or_default();
                    let axes = held.get(&node).copied().unwrap_or_default();
                    (0..3)
                        .filter(move |&axis| !axes[axis])
                        .map(move |axis| (node, axis, load[axis]))
                })
                .map(|(node, axis, load)| (internal[node][axis] - load).powi(2))
                .sum::<f64>()
                .sqrt()
        });
        let evidence = StaticEvidence {
            node_residual_n,
            stress_peak: crate::StressPeak::locate(
                &model.mesh,
                &stress,
                |node| held.contains_key(&node),
                |node| applied.contains_key(&node),
            )
            .map(Box::new),
            moment_balance: model.moment_balance(
                &model.mesh.points,
                &applied,
                &reactions,
                force_scale_n,
            ),
            volume_above_strength: model
                .volume_above_strength(|node| results::von_mises(stress[node])),
            force_scale_n,
            applied_force_n: applied
                .values()
                .fold([0.; 3], |sum, &force| add(sum, force)),
            reaction_force_n: held
                .keys()
                .fold([0.; 3], |sum, &node| add(sum, reaction(node))),
            maximum_displacement_m: displacement.iter().map(|&u| norm(u)).fold(0., f64::max),
            maximum_von_mises_stress_pa: stress
                .iter()
                .map(|&s| results::von_mises(s))
                .fold(0., f64::max),
        };
        let fields = vec![
            results::point_field("displacement_m", &displacement),
            results::point_field("stress_pa", &stress),
            results::point_field("nodal_force_n", &internal),
        ];
        Ok(ConnectorResult {
            dataset: results::dataset(model, generation, fields)?.into(),
            evidence: GeneralEvidence {
                capability: model.case.capability(),
                outputs,
                details: AnalysisEvidence::Static(evidence),
            },
            sources,
        })
    }
}

impl Connector for Statics {
    fn write(&self, directory: &Path) -> Result<&'static str, SolveError> {
        let step = &self.model.case.steps()[0];
        let supports = self.model.supports(step);
        let refined = deck::is_iterative(&self.model);
        let mut text = deck::model_with(&self.model, deck::MaterialCards::default(), |_| {
            refined.then(|| UNREACHABLE_YIELD.to_owned())
        });
        deck::node_sets(&mut text, &self.model, &supports);
        deck::fixed(&mut text, &supports);
        text.push_str(&format!(
            "*STEP\n*STATIC{}\n",
            deck::equation_solver(&self.model)
        ));
        deck::displacements(&mut text, &self.model, step);
        if refined {
            deck::nodal_loads(&mut text, &self.model.applied_loads(step), 1.);
        } else {
            deck::loads(&mut text, &self.model, step);
        }
        text.push_str("*NODE PRINT,NSET=_NODES\nRF\n");
        text.push_str("*NODE FILE\nU,RF\n*EL FILE\nS\n*END STEP\n");
        deck::save(&text, directory)
    }

    fn require_storable_result(&self, _solver: Solver, limit: u64) -> Result<(), SolveError> {
        self.model.require_storable_result(
            StoredFields {
                movements: 1,
                values_per_point: 9,
                ..Default::default()
            },
            limit,
        )
    }

    fn read(&self, work: &Path, log: &str, generation: u64) -> Result<ConnectorResult, SolveError> {
        results::require_finished(log, "static step")?;
        let model = &self.model;
        let points = model.mesh.points.len();
        let frd = results::frd(work)?;
        let displacement = results::vectors(&frd, "DISP", points)?;
        let stress = results::tensors(&frd, points)?;
        let internal = results::vectors(&frd, "FORC", points)?;
        self.fields(
            generation,
            displacement,
            stress,
            internal,
            ResultSources::calculix(work)?,
        )
    }

    fn write_aster(&self, directory: &Path) -> Result<&'static str, SolveError> {
        super::aster::write(&self.model, directory)
    }

    fn read_aster(
        &self,
        work: &Path,
        log: &str,
        generation: u64,
    ) -> Result<ConnectorResult, SolveError> {
        let (fields, sources) =
            super::aster::read::<(Vec<Vector>, Vec<[f64; 6]>, Vec<Vector>)>(work, log)?;
        let (displacement, stress, mut internal) = fields;
        let nodes = self.model.mesh.points.len();
        if [displacement.len(), stress.len(), internal.len()] != [nodes; 3] {
            return Err(SolveError::Failed(
                "Code_Aster did not report every mesh node.".into(),
            ));
        }
        for (node, load) in self.model.applied_loads(&self.model.case.steps()[0]) {
            internal[node] = add(internal[node], load);
        }
        self.fields(generation, displacement, stress, internal, sources)
    }

    fn checks(
        &self,
        solution: &Solution,
        evidence: &GeneralEvidence,
    ) -> Result<Vec<ReportCheck>, SolveError> {
        let AnalysisEvidence::Static(found) = &evidence.details else {
            return Err(results::foreign_evidence());
        };
        let mut checks = vec![
            solver_finished(
                if solution.provenance.solver == Solver::CodeAster {
                    solution.log.contains("ARRET NORMAL")
                } else {
                    results::finished(&solution.log)
                },
                "The solver did not finish the static step.",
            )?,
            finite_element_mesh(self.model.quality(), &self.model.mesh_limits())?,
            force_balance(
                found.applied_force_n,
                found.reaction_force_n,
                found.force_scale_n,
                &LIMITS,
            )?,
            moment_balance("statics.moment-balance", &[found.moment_balance])?,
            small_displacement(found.maximum_displacement_m, self.model.extent_m(), &LIMITS)?,
            elastic_yield(found.volume_above_strength, &LIMITS)?,
            expected_values(&self.model.case.expected_values(&evidence.outputs))?,
            crate::materials::check_general_case_materials(
                &self.model.case,
                None,
                None,
                &self.stress_in_bodies(solution)?,
            ),
        ];
        if let Some(residual) = found.node_residual_n {
            checks.push(node_equilibrium(residual, found.force_scale_n, &LIMITS)?);
        }
        let step = &self.model.case.steps()[0];
        if let Some(hand_check) = super::hand_estimate::axial_bar_check(
            &self.model,
            step,
            step,
            found.maximum_displacement_m,
            None,
        )? {
            checks.push(hand_check);
        } else if let Some(hand_check) = super::hand_estimate::cantilever_static_check(
            &self.model,
            &self.model.case.steps()[0],
            found.maximum_displacement_m,
        )? {
            checks.push(hand_check);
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
        serde_json::json!(LIMITS)
    }

    fn limitations(&self) -> Vec<String> {
        vec!["The force check covers translational balance. Stress at a sharp inner corner or at the edge of a support grows without limit as the mesh is refined.".into()]
    }

    fn mesh_quality(&self) -> Option<MeshQuality> {
        self.model.mesh_quality()
    }

    fn mesh_failures(&self) -> Vec<MeshFailure> {
        self.model.mesh_failures()
    }
}
