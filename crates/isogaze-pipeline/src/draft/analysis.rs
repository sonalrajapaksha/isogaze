use super::{
    BuiltPart, NamedRequirement, Setup,
    setup::{condition_regions, held_regions, shown},
    source::NamedFaces,
};
use crate::{
    Body, BodyKind, BoundarySelection, BoundarySelector, Bounds, CaseDocument, Curve, Docker, Edge,
    EdgeId, EdgeJoin, EquationSolver, FaceId, FacePlace, GeneralCase, GeometryDocument,
    GeometryView, MeshJob, MeshRequest, MeshResult, PreparedCase, RefinedPlace, SolveError,
    SolveLimits, SolveResult, Solver, StaticStudy, Surface, VolumeSelection, VolumeSelector,
    calculix,
    geometry::{Vector, dot, norm, subtract},
    refined_places,
    solid_analysis::results::von_mises,
    solid_mesh::SolidMesh,
};
use isogaze_core::{Dataset, graph::CancellationToken};
use isogaze_verify::Verdict;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::{Duration, Instant},
};

const MOST_CELLS: f64 = 150_000.;
const OTHER_SIZES: [f64; 4] = [0.95, 1.05, 0.88, 0.75];
const SLIGHTLY_COARSER: f64 = 1.03;
const MESH_MARGIN: f64 = 0.95;
const MOST_ADAPTED: f64 = 1.08;
const FINER_MESHES: usize = 5;
const CLOSE_ENOUGH: f64 = 0.92;
const MOST_SOLVES: u32 = 3;
const EDGES_PER_TURN: u32 = 16;
const POSSIBLE_EDGES_PER_TURN: std::ops::RangeInclusive<u32> = 8..=64;
const SIZES_PER_DIAGONAL: f64 = 30.;
const SIZES_PER_WALL: f64 = 2.;
const USUAL_CELLS: f64 = 30_000.;
const CELLS_PER_CUBE: f64 = 6. * std::f64::consts::SQRT_2;
const STRESS_OUTSIDE_SUPPORTS: &str = "stress_outside_support_zone_pa";
const MASS: &str = "mass_kg";
const SURFACE_TOLERANCE: f64 = 0.02;
const CORNER_REACH: f64 = 1. / 3.;
const TIME_TO_STORE: u32 = 10;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Judged {
    pub id: String,
    pub quantity: String,
    pub unit: String,
    pub value: f64,
    pub limit: f64,
    pub safety_factor: f64,
    pub allowed: f64,
    pub margin: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Worst {
    pub von_mises_pa: f64,
    pub at_mm: [f64; 3],
    pub faces: Vec<FaceId>,
    pub features: Vec<String>,
    pub sharp_corner: Option<EdgeId>,
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct MeshCheck {
    #[serde(default)]
    pub comparison: Option<crate::MeshComparison>,
    pub reached: bool,
    pub target: f64,
    pub largest_requirement_change: Option<f64>,
    pub displacement_change: Option<f64>,
    pub stress_change: Option<f64>,
    pub reason: String,
}

#[derive(Debug)]
pub struct Analysed {
    pub sampling: crate::MeshSampling,
    pub(super) refinement: Vec<refined_places::Cell>,
    pub(super) refined_places: Vec<RefinedPlace>,
    pub result: SolveResult,
    pub judged: Vec<Judged>,
    pub worst: Worst,
    pub evidence: Value,
    pub mesh_size_mm: f64,
    pub cells: usize,
    pub solver: EquationSolver,
    pub mesh_check: Option<MeshCheck>,
    pub repaired_cells: Option<crate::RepairedCells>,
    pub straight_edges: Option<crate::StraightEdges>,
    pub(super) files: [(&'static str, String); 3],
    pub failed_checks: Vec<String>,
}

pub(super) fn mass_kg(document: &GeometryDocument, case: &GeneralCase) -> Result<f64, SolveError> {
    let parts: BTreeMap<_, _> = document
        .parts
        .iter()
        .map(|part| (&part.id, part.name.as_str()))
        .collect();
    let mut mass = 0.;
    for body in &document.bodies {
        let volume = body
            .volume_m3
            .filter(|_| body.kind == BodyKind::Solid)
            .ok_or_else(|| SolveError::Geometry(format!("{} is not a closed solid", body.id)))?;
        let owner = match case.bodies() {
            [only] => only,
            bodies => bodies
                .iter()
                .find(|owner| {
                    owner
                        .regions
                        .iter()
                        .any(|region| Some(&region.as_str()) == parts.get(&body.part))
                })
                .ok_or_else(|| {
                    SolveError::Geometry(format!(
                        "the load case has no material for part {}",
                        parts.get(&body.part).unwrap_or(&"")
                    ))
                })?,
        };
        mass += volume
            * case
                .material_of(owner)
                .density_kg_m3
                .expect("a checked setup has a density");
    }
    Ok(mass)
}

pub(super) fn mesh_request(
    document: &GeometryDocument,
    faces: &NamedFaces,
    case: &GeneralCase,
    size_mm: Option<f64>,
    edges_per_turn: Option<u32>,
    aimed_cells: f64,
) -> Result<MeshRequest, SolveError> {
    let edges_per_turn = edges_per_turn.unwrap_or(EDGES_PER_TURN);
    if !POSSIBLE_EDGES_PER_TURN.contains(&edges_per_turn) {
        return Err(SolveError::InvalidMesh(format!(
            "edges_per_turn must be between {} and {}",
            POSSIBLE_EDGES_PER_TURN.start(),
            POSSIBLE_EDGES_PER_TURN.end()
        )));
    }
    let size_m = match size_mm {
        Some(size) if size.is_finite() && size > 0. => size * 1e-3,
        Some(size) => {
            return Err(SolveError::InvalidMesh(format!(
                "a mesh size of {size} mm is not possible"
            )));
        }
        None => usual_size(document, aimed_cells),
    };
    let volume: f64 = document
        .bodies
        .iter()
        .filter_map(|body| body.volume_m3)
        .sum();
    let cells = volume * CELLS_PER_CUBE / size_m.powi(3);
    if cells > MOST_CELLS {
        return Err(SolveError::InvalidMesh(format!(
            "a mesh size of {:.2} mm would give about {cells:.0} cells, and a draft may use {MOST_CELLS}. Choose a larger mesh_size_mm",
            size_m * 1e3
        )));
    }
    let boundaries = condition_regions(case)
        .into_iter()
        .map(|name| {
            let places = faces[&name]
                .iter()
                .filter_map(|id| document.face(id))
                .map(|face| FacePlace {
                    area_m2: face.area_m2,
                    centre_m: face.centre_m,
                    body: None,
                })
                .collect();
            BoundarySelection {
                name,
                select: BoundarySelector::Faces { faces: places },
            }
        })
        .collect();
    let regions: Vec<_> = case
        .bodies()
        .iter()
        .flat_map(|body| &body.regions)
        .collect();
    let volumes = match regions[..] {
        [only] => vec![VolumeSelection {
            name: only.to_string(),
            select: VolumeSelector::Remaining {},
        }],
        _ => regions
            .iter()
            .map(|region| {
                let body = body_of(document, region.as_str())?;
                Ok(VolumeSelection {
                    name: region.to_string(),
                    select: VolumeSelector::Body {
                        volume_m3: body.volume_m3.unwrap_or_default(),
                        centre_m: body.centre_m,
                    },
                })
            })
            .collect::<Result<_, SolveError>>()?,
    };
    Ok(MeshRequest {
        version: 1,
        geometry: "shape.step".into(),
        solver: Solver::Calculix,
        maximum_size_m: size_m,
        selection_tolerance_m: 1e-6,
        boundaries,
        volumes,
        sweep: None,
        edges_per_turn: Some(edges_per_turn),
        region_sizes_m: BTreeMap::new(),
        refined_places: Vec::new(),
        joins_bodies: document.bodies.len() > 1,
    })
}

fn body_of<'a>(document: &'a GeometryDocument, name: &str) -> Result<&'a Body, SolveError> {
    let bodies: Vec<_> = document
        .bodies
        .iter()
        .filter(|body| {
            document
                .part(&body.part)
                .is_some_and(|part| part.name == name)
        })
        .collect();
    match bodies[..] {
        [body] => Ok(body),
        _ => Err(SolveError::Geometry(format!(
            "the load case uses part {name}, and the shape has {} solids with that label",
            bodies.len()
        ))),
    }
}

fn usual_size(document: &GeometryDocument, aimed_cells: f64) -> f64 {
    let thinnest = document
        .bodies
        .iter()
        .filter_map(|body| Some(2. * body.volume_m3? / body.area_m2))
        .fold(f64::INFINITY, f64::min);
    let volume: f64 = document
        .bodies
        .iter()
        .filter_map(|body| body.volume_m3)
        .sum();
    let affordable = (volume * CELLS_PER_CUBE / aimed_cells).cbrt();
    (diagonal(document) / SIZES_PER_DIAGONAL)
        .min(SIZES_PER_WALL * thinnest)
        .max(affordable)
}

fn diagonal(document: &GeometryDocument) -> f64 {
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for body in &document.bodies {
        for axis in 0..3 {
            low[axis] = low[axis].min(body.bounds.minimum_m[axis]);
            high[axis] = high[axis].max(body.bounds.maximum_m[axis]);
        }
    }
    norm(subtract(high, low))
}

struct Finer {
    size_mm: f64,
    kept: Vec<RefinedPlace>,
    places: Vec<RefinedPlace>,
    coarse_cells: usize,
    aimed: f64,
    most_cells: f64,
    solver: EquationSolver,
}

enum Spacing {
    Even(Option<f64>, f64),
    Finer(Finer),
}

fn near_peak(nearness: &mut [f64], stress: &[f64], peak: f64) {
    for (near, &value) in nearness.iter_mut().zip(stress) {
        if value <= peak && peak > 0. {
            *near = near.max(value / peak);
        }
    }
}

pub(super) struct Analysis<'a> {
    pub docker: &'a Docker,
    pub directory: &'a Path,
    pub built: &'a BuiltPart,
    pub faces: &'a NamedFaces,
    pub setup: &'a Setup,
    pub requirements: &'a [NamedRequirement],
    pub edges_per_turn: Option<u32>,
    pub limits: SolveLimits,
    pub started: Instant,
    pub token: &'a CancellationToken,
}

impl Analysis<'_> {
    pub(super) fn run(
        &self,
        size_mm: Option<f64>,
        accuracy: Option<f64>,
    ) -> Result<Analysed, SolveError> {
        let aimed = match accuracy {
            Some(_) => refined_places::first_cells(self.limits.memory_bytes.get()).min(USUAL_CELLS),
            None => USUAL_CELLS,
        };
        let mut solved = self.solve(Spacing::Even(size_mm, aimed))?;
        let Some(target) = accuracy.filter(|_| solved.failed_checks.is_empty()) else {
            return Ok(solved);
        };
        let affordable = match solved.solver {
            EquationSolver::Direct => self.affordable_cells(&solved),
            EquationSolver::Iterative => self.iterative_cells(),
        };
        if let Some(plan) = refined_places::adapted(&solved.refinement, affordable) {
            let adapted = Spacing::Finer(Finer {
                size_mm: solved.mesh_size_mm,
                kept: Vec::new(),
                places: plan.places,
                coarse_cells: solved.cells,
                aimed: plan.cells,
                most_cells: plan.cells * MOST_ADAPTED,
                solver: solved.solver,
            });
            match self.solve(adapted) {
                Ok(adapted) if adapted.failed_checks.is_empty() => solved = adapted,
                Err(error) if self.token.is_cancelled() => return Err(error),
                _ => {}
            }
        }
        let document = &self.built.geometry.document;
        let mut study = StaticStudy::new(target, MOST_CELLS as u64, MOST_SOLVES)?;
        let mut previous: Option<(f64, Vec<Judged>, usize)> = None;
        let mut step = solved.mesh_size_mm * 1e-3;
        loop {
            let decision = study.observe_local(
                &solved.result,
                step,
                solved.cells as u64,
                Some(document),
                Some(&solved.sampling),
            )?;
            let stress = solved.worst.von_mises_pa;
            let change = previous.as_ref().map(|(_, earlier, cells)| {
                if *cells == solved.cells
                    || earlier.len() != solved.judged.len()
                    || solved.judged.is_empty()
                {
                    return f64::MAX;
                }
                solved
                    .judged
                    .iter()
                    .zip(earlier)
                    .map(|(now, old)| {
                        crate::local_refinement::relative_change(now.value, old.value)
                    })
                    .fold(0_f64, f64::max)
            });
            let reached = decision.reached && change.is_some_and(|value| value <= target);
            let check = MeshCheck {
                comparison: decision.comparison,
                reached,
                target,
                largest_requirement_change: change,
                displacement_change: decision.relative_error,
                stress_change: previous
                    .as_ref()
                    .map(|(old, _, _)| crate::local_refinement::relative_change(stress, *old)),
                reason: if decision.reached && !reached {
                    "The displacement agreed, but the judged results did not agree on two distinct meshes.".into()
                } else {
                    decision.reason
                },
            };
            solved.mesh_check = Some(check.clone());
            let Some(next) = decision.next_size_m else {
                return Ok(solved);
            };
            step = next;
            let finer = self.finer(&solved);
            if self.token.is_cancelled() {
                return Err(SolveError::Cancelled);
            }
            match finer {
                Ok(finer) => {
                    previous = Some((stress, std::mem::take(&mut solved.judged), solved.cells));
                    solved = finer;
                }
                Err(why) => {
                    solved.mesh_check = Some(MeshCheck {
                        reason: format!("{}. {}", why.trim_end_matches('.'), check.reason),
                        ..check
                    });
                    return Ok(solved);
                }
            }
        }
    }

    fn finer(&self, solved: &Analysed) -> Result<Analysed, String> {
        let iterative = self
            .setup
            .parsed()
            .is_ok_and(|case| case.with_iterative_solver().is_some());
        let direct = solved.solver == EquationSolver::Direct;
        let rooms = [
            direct.then(|| (EquationSolver::Direct, self.affordable_cells(solved))),
            iterative.then(|| (EquationSolver::Iterative, self.iterative_cells())),
        ];
        let mut refusal = String::new();
        for (solver, affordable) in rooms.into_iter().flatten() {
            let plan = refined_places::plan(&solved.refinement, affordable);
            if !plan.is_enough() {
                refusal = format!(
                    "The memory for one {solver} solve allows about {affordable:.0} cells, and this mesh has {}. That leaves no room for a mesh that is {} times finer where the results are decided. Start with a larger mesh_size_mm or fewer edges_per_turn",
                    solved.cells,
                    crate::local_refinement::MINIMUM_REFINEMENT,
                );
                continue;
            }
            let finer = self.solve(Spacing::Finer(Finer {
                size_mm: solved.mesh_size_mm,
                kept: solved.refined_places.clone(),
                places: plan.places,
                coarse_cells: solved.cells,
                aimed: plan.cells.min(affordable * MESH_MARGIN),
                most_cells: affordable,
                solver,
            }));
            let why = match finer {
                Ok(finer) if finer.failed_checks.is_empty() => return Ok(finer),
                Ok(finer) => finer.failed_checks.join("; "),
                Err(error) => error.to_string(),
            };
            refusal = format!(
                "The {solver} solve on a mesh that is finer where the results are decided did not work, so this result is from the coarser mesh: {why}"
            );
            if self.token.is_cancelled() {
                break;
            }
        }
        Err(refusal)
    }

    fn affordable_cells(&self, solved: &Analysed) -> f64 {
        refined_places::affordable_cells(
            solved.cells,
            solved.result.solution.provenance.container_peak_bytes,
            self.limits.memory_bytes.get(),
        )
    }

    fn iterative_cells(&self) -> f64 {
        refined_places::iterative_cells(self.limits.memory_bytes.get()).min(MOST_CELLS)
    }

    fn time_left(&self) -> Result<SolveLimits, SolveError> {
        let wall_time = solving_time(self.limits.wall_time, self.started.elapsed())
            .ok_or_else(|| self.limits.exceeded())?;
        Ok(SolveLimits {
            wall_time,
            ..self.limits
        })
    }

    fn meshed(
        &self,
        request: &MeshRequest,
    ) -> Result<(MeshResult, Vec<isogaze_verify::MeshFailure>), SolveError> {
        let job = MeshJob::new(request.clone(), self.directory)?;
        let mesh = self.docker.mesh(
            &job.stage()?,
            &job,
            self.directory,
            self.time_left()?,
            self.token,
        )?;
        let failures = mesh.quality.failures(mesh.mesh.element());
        Ok((mesh, failures))
    }

    fn distorted(
        &self,
        request: &MeshRequest,
        mesh: &MeshResult,
        failures: &[isogaze_verify::MeshFailure],
    ) -> SolveError {
        SolveError::InvalidMesh(format!(
            "the mesh of this shape is too distorted to solve, also with a mesh size of {:.2} mm and {} cells: {}. {}Remove very thin places and very short edges there, or change mesh_size_mm",
            request.maximum_size_m * 1e3,
            mesh.mesh.cells().len(),
            crate::list(failures),
            mesh.worst_tetrahedron()
                .map(|worst| place_of(self.built, worst.centre_m, request.maximum_size_m))
                .unwrap_or_default()
        ))
    }

    fn even_mesh(
        &self,
        case: &GeneralCase,
        size_mm: Option<f64>,
        aimed: f64,
    ) -> Result<(MeshRequest, MeshResult), SolveError> {
        let request = |size_mm| {
            mesh_request(
                &self.built.geometry.document,
                self.faces,
                case,
                size_mm,
                self.edges_per_turn,
                aimed,
            )
        };
        let mut current = request(size_mm)?;
        let first_mm = current.maximum_size_m * 1e3;
        let mut others = OTHER_SIZES.into_iter();
        loop {
            let (mesh, failures) = self.meshed(&current)?;
            if failures.is_empty() {
                return Ok((current, mesh));
            }
            let next = others
                .next()
                .filter(|_| (mesh.mesh.cells().len() as f64) < USUAL_CELLS)
                .and_then(|factor| request(Some(first_mm * factor)).ok());
            current = next.ok_or_else(|| self.distorted(&current, &mesh, &failures))?;
        }
    }

    fn finer_mesh(
        &self,
        case: &GeneralCase,
        finer: &Finer,
    ) -> Result<(MeshRequest, MeshResult), SolveError> {
        let mut request = mesh_request(
            &self.built.geometry.document,
            self.faces,
            case,
            Some(finer.size_mm),
            self.edges_per_turn,
            USUAL_CELLS,
        )?;
        let mut factor = 1.;
        let mut tried = Vec::new();
        let mut best: Option<(MeshRequest, MeshResult)> = None;
        let mut refusal = None;
        for _ in 0..FINER_MESHES {
            request.refined_places = [
                finer.kept.clone(),
                refined_places::coarser(&finer.places, factor, request.maximum_size_m),
            ]
            .concat();
            let (mesh, failures) = self.meshed(&request)?;
            let cells = mesh.mesh.cells().len();
            let fits = cells as f64 <= finer.most_cells;
            tried.push((factor, cells));
            let next = refined_places::next_factor(&tried, finer.coarse_cells, finer.aimed);
            if !failures.is_empty() {
                refusal = Some(self.distorted(&request, &mesh, &failures));
                factor = if fits {
                    factor * SLIGHTLY_COARSER
                } else {
                    next
                };
                continue;
            }
            if !fits {
                refusal = Some(SolveError::Budget(format!(
                    "The finer mesh has {cells} cells, and the memory for one solve allows about {:.0}",
                    finer.most_cells
                )));
            } else if best
                .as_ref()
                .is_none_or(|(_, kept)| kept.mesh.cells().len() < cells)
            {
                best = Some((request.clone(), mesh));
            }
            if fits && cells as f64 >= finer.aimed * CLOSE_ENOUGH {
                break;
            }
            factor = next;
        }
        best.ok_or_else(|| {
            refusal.unwrap_or_else(|| SolveError::InvalidMesh("No finer mesh was made".into()))
        })
    }

    fn solve(&self, spacing: Spacing) -> Result<Analysed, SolveError> {
        let case = self.setup.parsed()?;
        match &spacing {
            Spacing::Even(size_mm, aimed) => {
                let (request, mesh) = self.even_mesh(&case, *size_mm, *aimed)?;
                match self.solve_on(&case, &request, &mesh, EquationSolver::Direct) {
                    Err(SolveError::Budget(_))
                        if case.clone().with_iterative_solver().is_some() =>
                    {
                        self.solve_on(&case, &request, &mesh, EquationSolver::Iterative)
                    }
                    solved => solved,
                }
            }
            Spacing::Finer(finer) => {
                let (request, mesh) = self.finer_mesh(&case, finer)?;
                self.solve_on(&case, &request, &mesh, finer.solver)
            }
        }
    }

    fn solve_on(
        &self,
        case: &GeneralCase,
        request: &MeshRequest,
        mesh: &MeshResult,
        solver: EquationSolver,
    ) -> Result<Analysed, SolveError> {
        let Self {
            docker,
            directory,
            built,
            setup,
            requirements,
            token,
            ..
        } = *self;
        let document = &built.geometry.document;
        let solved_case = match solver {
            EquationSolver::Direct => Some(case.clone()),
            EquationSolver::Iterative => case.clone().with_iterative_solver(),
        }
        .ok_or_else(|| {
            SolveError::Unsupported("The iterative solver needs a linear static step".into())
        })?;
        let mesh_size_mm = request.maximum_size_m * 1e3;
        let export = tempfile::tempdir_in(directory)?;
        let export = export.path().join("mesh");
        mesh.export(&export, &[])?;
        let path = export.join("mesh.inp");
        let prepared = PreparedCase::new(CaseDocument::General(solved_case), Some(&path), token)?;
        let stage = prepared.stage()?;
        let admitted = prepared.admit()?;
        let result = docker
            .solve(
                &stage,
                &admitted,
                directory,
                self.time_left()?,
                token,
                |_| {},
            )
            .map_err(|error| too_large(error, mesh.mesh.cells().len(), mesh_size_mm, self.limits))?
            .verify(&admitted)?;
        let solid = SolidMesh::read(&path, token)?;
        let stress = node_stress(&result.solution.dataset)?;
        let (worst, site) = find_worst(&stress, &solid, built, setup, case, mesh_size_mm * 1e-3)?;
        let evidence = json!(result.solution.evidence);
        let mass = mass_kg(document, case)?;
        let judged = judge(requirements, mass, Some((&evidence, worst.von_mises_pa)))?;
        let failed_checks: Vec<String> = result
            .verification_report
            .checks
            .iter()
            .filter(|check| check.outcome.verdict == Verdict::Fail)
            .map(|check| check.outcome.reason.clone())
            .collect();
        let files = [
            ("mesh.json", json!(request).to_string()),
            ("case.json", setup.case.to_string()),
            (
                "stress.json",
                skin(&result.solution.dataset, &stress).to_string(),
            ),
        ];
        let data = &result.solution.dataset;
        let model = crate::solid_analysis::SolidModel::new(case, solid);
        let energies = crate::local_refinement::strain_energies(data, model.elastic_of_cells())?;
        let mut sampling = crate::MeshSampling::displacement(
            data,
            evidence["maximum_displacement_m"]
                .as_f64()
                .ok_or_else(|| SolveError::InvalidCase("Missing peak displacement".into()))?,
            &energies,
        )?;
        let mut nearness = vec![0_f64; data.points.len()];
        for item in &judged {
            let name = item.quantity.as_str();
            match name {
                MASS | "maximum_displacement_m" => {
                    sampling.values.insert(name.into(), item.value);
                }
                STRESS_OUTSIDE_SUPPORTS => {
                    near_peak(&mut nearness, &stress, item.value);
                    sampling.add(name, data, &[site].into(), item.value)?;
                }
                "maximum_von_mises_stress_pa" => {
                    let peak = (0..stress.len())
                        .max_by(|&a, &b| stress[a].total_cmp(&stress[b]))
                        .ok_or_else(|| SolveError::InvalidMesh("Missing stress".into()))?;
                    near_peak(&mut nearness, &stress, item.value);
                    sampling.add(name, data, &[peak].into(), item.value)?;
                }
                _ => {
                    let nodes =
                        crate::local_refinement::output_nodes(&model, name, data, item.value)?;
                    for &node in &nodes {
                        nearness[node] = 1.;
                    }
                    sampling.add(name, data, &nodes, item.value)?;
                }
            }
        }
        Ok(Analysed {
            sampling,
            refinement: refined_places::measured(data, &energies, &nearness)?,
            refined_places: request.refined_places.clone(),
            cells: result.solution.dataset.cells.types.len(),
            solver,
            result,
            judged,
            worst,
            evidence,
            mesh_size_mm,
            mesh_check: None,
            repaired_cells: mesh.repaired_cells,
            straight_edges: mesh.straight_edges,
            files,
            failed_checks,
        })
    }
}

pub(super) fn judge(
    requirements: &[NamedRequirement],
    mass_kg: f64,
    solved: Option<(&Value, f64)>,
) -> Result<Vec<Judged>, SolveError> {
    let empty = Value::Null;
    let (evidence, stress_pa) = solved.map_or((&empty, None), |(evidence, stress)| {
        (evidence, Some(stress))
    });
    requirements
        .iter()
        .filter(|named| solved.is_some() || named.requirement.quantity == MASS)
        .map(|NamedRequirement { id, requirement }| {
            let (value, unit) = match requirement.quantity.as_str() {
                STRESS_OUTSIDE_SUPPORTS => (stress_pa, Some("Pa")),
                MASS => (Some(mass_kg), Some("kg")),
                quantity => (
                    evidence
                        .pointer(&format!("/{quantity}"))
                        .and_then(Value::as_f64),
                    unit_of(quantity, evidence),
                ),
            };
            let value = value.filter(|value| value.is_finite()).ok_or_else(|| {
                SolveError::InvalidCase(format!(
                    "the result has no quantity {}, which {id} limits. Use {MASS}, {STRESS_OUTSIDE_SUPPORTS}, maximum_displacement_m, maximum_von_mises_stress_pa or outputs/<name>/value",
                    requirement.quantity
                ))
            })?;
            let unit = unit.ok_or_else(|| {
                SolveError::InvalidCase(format!(
                    "the unit of {} is not known, so {id} cannot be judged. Use {MASS}, {STRESS_OUTSIDE_SUPPORTS}, maximum_displacement_m, maximum_von_mises_stress_pa or outputs/<name>/value",
                    requirement.quantity
                ))
            })?;
            if unit != requirement.unit {
                return Err(SolveError::InvalidCase(format!(
                    "{id} is given in {}, and {} is in {unit}",
                    requirement.unit, requirement.quantity
                )));
            }
            let (crate::Limit::AtMost(limit) | crate::Limit::AtLeast(limit)) = requirement.limit;
            Ok(Judged {
                id: id.clone(),
                quantity: requirement.quantity.clone(),
                unit: requirement.unit.clone(),
                value,
                limit,
                safety_factor: requirement.safety_factor,
                allowed: requirement.allowed(),
                margin: requirement.margin(value),
            })
        })
        .collect()
}

fn unit_of<'a>(quantity: &str, evidence: &'a Value) -> Option<&'a str> {
    match quantity {
        "maximum_displacement_m" => Some("m"),
        "maximum_von_mises_stress_pa" => Some("Pa"),
        _ => {
            let name = quantity.strip_prefix("outputs/")?.strip_suffix("/value")?;
            evidence["outputs"][name]["unit"].as_str()
        }
    }
}

fn node_stress(dataset: &Dataset) -> Result<Vec<f64>, SolveError> {
    let field = calculix::point_field(dataset, "stress_pa", 6)?;
    Ok((0..dataset.points.len())
        .map(|node| {
            von_mises(std::array::from_fn(|component| {
                field
                    .values
                    .value_f64(6 * node + component)
                    .unwrap_or(f64::NAN)
            }))
        })
        .collect())
}

fn skin(dataset: &Dataset, stress: &[f64]) -> Value {
    let mut sides = BTreeMap::new();
    let mut first = 0;
    for &end in dataset.cells.offsets.iter() {
        let nodes = &dataset.cells.connectivity[first..end as usize];
        first = end as usize;
        if !matches!(nodes.len(), 4 | 10) {
            continue;
        }
        for side in [[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]] {
            let corners = side.map(|at| nodes[at]);
            let mut key = corners;
            key.sort_unstable();
            if sides.remove(&key).is_none() {
                sides.insert(key, corners);
            }
        }
    }
    let mut numbers = BTreeMap::new();
    let mut points = Vec::new();
    let mut values = Vec::new();
    let triangles: Vec<[usize; 3]> = sides
        .into_values()
        .map(|corners| {
            corners.map(|node| {
                *numbers.entry(node).or_insert_with(|| {
                    points.push(dataset.points[node as usize]);
                    values.push(stress[node as usize]);
                    points.len() - 1
                })
            })
        })
        .collect();
    json!({"points_m": points, "triangles": triangles, "von_mises_pa": values})
}

fn find_worst(
    stress: &[f64],
    mesh: &SolidMesh,
    built: &BuiltPart,
    setup: &Setup,
    case: &GeneralCase,
    size_m: f64,
) -> Result<(Worst, usize), SolveError> {
    let mut held = BTreeSet::new();
    for region in held_regions(case) {
        held.extend(
            mesh.surfaces
                .iter()
                .filter(|surface| surface.name.as_str() == region)
                .flat_map(|surface| surface.measure.nodes.iter().copied()),
        );
    }
    let zone = setup.support_zone_mm * 1e-3;
    let is_outside = |node: usize| {
        held.iter()
            .all(|&other| norm(subtract(mesh.points[node], mesh.points[other])) >= zone)
    };
    let mut order: Vec<usize> = (0..stress.len()).collect();
    order.sort_by(|&a, &b| stress[b].total_cmp(&stress[a]));
    let node = order.into_iter().find(|&node| is_outside(node)).ok_or_else(|| {
        SolveError::InvalidCase(format!(
            "the whole part lies within {} mm of a support, so no stress can be judged. Use a smaller support_zone_mm",
            setup.support_zone_mm
        ))
    })?;
    if !stress[node].is_finite() {
        return Err(SolveError::Failed("the stress field has a gap".into()));
    }
    Ok((
        explain(built, mesh.points[node], stress[node], size_m),
        node,
    ))
}

fn maker(built: &BuiltPart, id: &FaceId) -> Option<String> {
    let document = &built.geometry.document;
    if document.bodies.len() > 1 {
        let owner = &document.face(id)?.body;
        let body = document.bodies.iter().find(|body| body.id == *owner)?;
        return Some(document.part(&body.part)?.name.clone());
    }
    let origin = built.origins.get(id)?;
    Some(origin.split('/').next().unwrap_or(origin).to_owned())
}

pub(super) fn shortest_edge(built: &BuiltPart) -> Option<Value> {
    let edge = built
        .geometry
        .document
        .edges
        .iter()
        .filter(|edge| edge.length_m > 0.)
        .min_by(|a, b| a.length_m.total_cmp(&b.length_m))?;
    let near: BTreeSet<_> = edge
        .faces
        .iter()
        .filter_map(|face| maker(built, face))
        .collect();
    Some(json!({
        "length_mm": edge.length_m * 1e3,
        "at_mm": edge.centre_m.map(|value| value * 1e3),
        "features": near,
    }))
}

fn around(built: &BuiltPart, point: Vector, tolerance: f64) -> (Vec<FaceId>, Vec<String>) {
    let document = &built.geometry.document;
    let faces: Vec<FaceId> = document
        .faces
        .iter()
        .filter(|face| {
            lies_on(
                &face.surface,
                face.normal,
                face.centre_m,
                &face.bounds,
                point,
                tolerance,
            )
        })
        .map(|face| face.id.clone())
        .collect();
    let features: BTreeSet<String> = faces.iter().filter_map(|face| maker(built, face)).collect();
    (faces, features.into_iter().collect())
}

fn too_large(error: SolveError, cells: usize, size_mm: f64, limits: SolveLimits) -> SolveError {
    let what = match error {
        SolveError::Budget(what) => what,
        SolveError::Failed(log) if log.contains("Killed") => {
            "the memory of Docker, which stopped the solver".into()
        }
        other => return other,
    };
    SolveError::Budget(format!(
        "{what}. The mesh with a size of {size_mm:.2} mm has {cells} cells, and a solve may use at most {} MiB. Choose a larger mesh_size_mm, fewer edges_per_turn for holes and roundings, or remove small ones",
        limits.memory_bytes.get() >> 20
    ))
}

fn place_of(built: &BuiltPart, point: Vector, size_m: f64) -> String {
    let (_, features) = around(built, point, size_m);
    let near = match &features[..] {
        [] => String::new(),
        names => format!(", near {}", names.join(" and ")),
    };
    format!(
        "The worst cell is at {}{near}. ",
        shown(point.map(|value| value * 1e3))
    )
}

fn sharp_corner_near<'a>(
    edges: &'a [Edge],
    view: &GeometryView,
    point: Vector,
    reach: f64,
) -> Option<&'a Edge> {
    edges
        .iter()
        .filter(|edge| edge.join == EdgeJoin::Concave)
        .find(|edge| on_edge(edge, view, point, reach))
}

fn explain(built: &BuiltPart, point: Vector, von_mises_pa: f64, size_m: f64) -> Worst {
    let document = &built.geometry.document;
    let view = &built.geometry.view;
    let tolerance = diagonal(document) * 1e-3 * SURFACE_TOLERANCE;
    let (faces, features) = around(built, point, tolerance);
    let edge = document
        .edges
        .iter()
        .find(|edge| on_edge(edge, view, point, tolerance));
    let sharp = sharp_corner_near(
        &document.edges,
        view,
        point,
        tolerance.max(size_m * CORNER_REACH),
    );
    let round = faces
        .iter()
        .filter_map(|id| document.face(id))
        .find_map(|face| match face.surface {
            Surface::Cylinder {
                radius_m, hollow, ..
            } => Some((radius_m, hollow)),
            Surface::Torus { minor_radius_m, .. } => Some((minor_radius_m, true)),
            _ => None,
        });
    let made_by = match &features[..] {
        [] => "the part".to_owned(),
        names => names.join(" and "),
    };
    let cause = if sharp.is_some() {
        format!(
            "in or right beside a sharp inner corner of {made_by}. The stress there grows without limit when the mesh gets finer, so its value is not reliable. Add a fillet, then judge the stress again"
        )
    } else if let Some((radius, true)) = round {
        format!(
            "on a hollow round face of {made_by} with a radius of {:.2} mm. A larger radius, more thickness beside it, or a shorter lever lowers it",
            radius * 1e3
        )
    } else if faces.is_empty() {
        "inside the material, away from every face".to_owned()
    } else if edge.is_some() {
        format!(
            "on an edge of {made_by}. Bending is the likely cause. More height in the direction of the load, a rib or a shorter lever lowers it"
        )
    } else {
        format!(
            "on a face of {made_by}. Bending is the likely cause. More height in the direction of the load, a rib or a shorter lever lowers it"
        )
    };
    let at_mm = point.map(|value| value * 1e3);
    Worst {
        von_mises_pa,
        at_mm,
        why: format!(
            "Away from the supports, the highest stress is {:.1} MPa at {}, {cause}.",
            von_mises_pa / 1e6,
            shown(at_mm)
        ),
        sharp_corner: sharp.map(|edge| edge.id.clone()),
        faces,
        features,
    }
}

fn lies_on(
    surface: &Surface,
    normal: Vector,
    centre: Vector,
    bounds: &Bounds,
    point: Vector,
    tolerance: f64,
) -> bool {
    let inside = (0..3).all(|axis| {
        (bounds.minimum_m[axis] - tolerance..=bounds.maximum_m[axis] + tolerance)
            .contains(&point[axis])
    });
    inside
        && match surface {
            Surface::Plane {} => dot(subtract(point, centre), normal).abs() <= tolerance,
            Surface::Cylinder {
                axis,
                origin_m,
                radius_m,
                ..
            } => (from_axis(point, *origin_m, *axis) - radius_m).abs() <= tolerance,
            Surface::Sphere {
                origin_m, radius_m, ..
            } => (norm(subtract(point, *origin_m)) - radius_m).abs() <= tolerance,
            Surface::Torus {
                axis,
                origin_m,
                major_radius_m,
                minor_radius_m,
                ..
            } => {
                let along = dot(subtract(point, *origin_m), *axis);
                let away = from_axis(point, *origin_m, *axis) - major_radius_m;
                (along.hypot(away) - minor_radius_m).abs() <= tolerance
            }
            Surface::Cone { .. } | Surface::Freeform { .. } => true,
        }
}

fn from_axis(point: Vector, origin: Vector, axis: Vector) -> f64 {
    let arm = subtract(point, origin);
    let along = dot(arm, axis);
    norm(std::array::from_fn(|i| arm[i] - along * axis[i]))
}

fn from_segment(point: Vector, a: Vector, b: Vector) -> f64 {
    let along = subtract(b, a);
    let length = dot(along, along);
    let share = if length > 0. {
        (dot(subtract(point, a), along) / length).clamp(0., 1.)
    } else {
        0.
    };
    norm(subtract(
        point,
        std::array::from_fn(|i| a[i] + share * along[i]),
    ))
}

fn on_edge(edge: &Edge, view: &GeometryView, point: Vector, tolerance: f64) -> bool {
    let near_drawn_edge = || {
        view.edges
            .iter()
            .filter(|drawn| drawn.edge == edge.id)
            .flat_map(|drawn| drawn.points_m.windows(2))
            .any(|pair| from_segment(point, pair[0], pair[1]) <= tolerance + view.deviation_m)
    };
    match &edge.curve {
        Curve::Line { .. } => edge
            .ends_m
            .is_some_and(|[a, b]| from_segment(point, a, b) <= tolerance),
        Curve::Circle {
            axis,
            origin_m,
            radius_m,
        } => {
            let height = dot(subtract(point, *origin_m), *axis);
            height.hypot(from_axis(point, *origin_m, *axis) - radius_m) <= tolerance
                && (edge.ends_m.is_none() || near_drawn_edge())
        }
        Curve::Freeform { .. } => near_drawn_edge(),
    }
}

fn solving_time(limit: Duration, elapsed: Duration) -> Option<Duration> {
    let left = (limit - limit / TIME_TO_STORE).saturating_sub(elapsed);
    (!left.is_zero()).then_some(left)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BodyId;

    fn view(edges: Vec<crate::EdgeView>) -> GeometryView {
        GeometryView {
            version: 1,
            source_sha256: String::new(),
            deviation_m: 1e-5,
            faces: vec![],
            edges,
        }
    }

    #[test]
    fn a_solve_ends_before_the_time_limit_so_that_an_earlier_result_can_be_stored() {
        let seconds = Duration::from_secs;
        let limit = seconds(600);
        assert_eq!(solving_time(limit, seconds(0)), Some(seconds(540)));
        assert_eq!(solving_time(limit, seconds(500)), Some(seconds(40)));
        assert_eq!(solving_time(limit, seconds(540)), None);
        assert_eq!(solving_time(limit, seconds(700)), None);
    }

    #[test]
    fn a_peak_on_an_open_arc_or_a_free_form_inner_edge_is_on_a_sharp_corner() {
        let on_arc = |degrees: f64| {
            let (sine, cosine) = degrees.to_radians().sin_cos();
            [0.02 * cosine, 0.02 * sine, 0.]
        };
        let mut edges = [Edge {
            id: EdgeId("boss".into()),
            body: BodyId("bracket".into()),
            curve: Curve::Circle {
                axis: [0., 0., 1.],
                origin_m: [0.; 3],
                radius_m: 0.02,
            },
            length_m: 0.02 * std::f64::consts::PI,
            ends_m: Some([on_arc(0.), on_arc(180.)]),
            centre_m: on_arc(90.),
            join: EdgeJoin::Concave,
            faces: vec![],
        }];
        let view = view(vec![crate::EdgeView {
            edge: EdgeId("boss".into()),
            points_m: (0..=60).map(|step| on_arc(3. * f64::from(step))).collect(),
        }]);
        for curve in [
            edges[0].curve.clone(),
            Curve::Freeform {
                kernel_type: "bspline".into(),
            },
        ] {
            edges[0].curve = curve;
            assert!(sharp_corner_near(&edges, &view, on_arc(64.5), 1e-6).is_some());
            assert!(sharp_corner_near(&edges, &view, on_arc(270.), 1e-3).is_none());
        }
    }

    #[test]
    fn a_peak_within_a_third_of_a_cell_of_an_inner_edge_is_on_a_sharp_corner() {
        let mut edges = [Edge {
            id: EdgeId("rib-end".into()),
            body: BodyId("bracket".into()),
            curve: Curve::Line {
                direction: [0., 1., 0.],
            },
            length_m: 0.003,
            ends_m: Some([[0.073, -0.0015, 0.005], [0.073, 0.0015, 0.005]]),
            centre_m: [0.073, 0., 0.005],
            join: EdgeJoin::Concave,
            faces: vec![],
        }];
        let peak = [0.073, -0.00075, 0.004];
        assert!(sharp_corner_near(&edges, &view(vec![]), peak, 0.004 * CORNER_REACH).is_some());
        assert!(sharp_corner_near(&edges, &view(vec![]), peak, 0.002 * CORNER_REACH).is_none());
        edges[0].join = EdgeJoin::Convex;
        assert!(sharp_corner_near(&edges, &view(vec![]), peak, 0.004 * CORNER_REACH).is_none());
    }

    #[test]
    fn a_requirement_is_judged_only_in_the_unit_of_the_measured_value() {
        let evidence = json!({
            "force_scale_n": 5.,
            "outputs": {"tip": {"unit": "m", "value": 0.002, "relative_accuracy": 0.01}},
        });
        let judged = |quantity: &str, unit: &str| {
            let requirement = crate::Requirement {
                quantity: quantity.into(),
                unit: unit.into(),
                limit: crate::Limit::AtMost(1.),
                load_case: "pull".into(),
                safety_factor: 1.,
                source: "request".into(),
            };
            let id = "requirement-1".into();
            judge(
                &[NamedRequirement { id, requirement }],
                1.,
                Some((&evidence, 1.)),
            )
        };
        assert!(judged("outputs/tip/value", "m").unwrap()[0].margin > 0.);
        let error = judged("outputs/tip/value", "mm").unwrap_err().to_string();
        assert!(error.contains("is in m"), "{error}");
        for quantity in ["outputs/tip/relative_accuracy", "force_scale_n"] {
            let error = judged(quantity, "N").unwrap_err().to_string();
            assert!(error.contains("unit"), "{error}");
        }
    }
}
