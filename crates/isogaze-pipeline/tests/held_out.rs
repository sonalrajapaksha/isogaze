use isogaze_core::graph::CancellationToken;
use isogaze_pipeline::{
    CaseDocument, Docker, Evidence, MeshJob, PreparedCase, SolveError, SolveLimits, SolveResult,
    Solver, Template,
};
use serde_json::{Value, json};
use std::{f64::consts::PI, fs, time::Duration};

const EDGES_PER_TURN: f64 = 56.;
const DIAMETERS_PER_LAYER_TIMES_EDGES: f64 = 25.;
const TETRAHEDRA_ACROSS_DIAMETER: f64 = 16.;
const ITERATIONS: u32 = 400;
const FAST_ITERATIONS: u32 = 600;
const FAST_REYNOLDS: f64 = 400.;
const ELEMENTS_THROUGH_THINNEST_SIDE: f64 = 2.;
const SQUARE_DUCT_GRADIENT: f64 = 28.454;
const DEVELOPED: std::ops::Range<f64> = 0.7..0.95;
const LIMITS: SolveLimits = SolveLimits {
    wall_time: Duration::from_secs(1200),
    ..SolveLimits::DEFAULT
};

type Vector = [f64; 3];

fn iterations(reynolds: f64) -> u32 {
    if reynolds > FAST_REYNOLDS {
        FAST_ITERATIONS
    } else {
        ITERATIONS
    }
}

fn slope(samples: &[(f64, f64)]) -> f64 {
    let count = samples.len() as f64;
    let mean_x = samples.iter().map(|(x, _)| x).sum::<f64>() / count;
    let mean_y = samples.iter().map(|(_, y)| y).sum::<f64>() / count;
    let rise: f64 = samples
        .iter()
        .map(|(x, y)| (x - mean_x) * (y - mean_y))
        .sum();
    rise / samples
        .iter()
        .map(|(x, _)| (x - mean_x).powi(2))
        .sum::<f64>()
}

fn pressures(result: &SolveResult) -> Vec<(Vector, f64)> {
    let dataset = &result.solution.dataset;
    let pressure = dataset
        .fields
        .iter()
        .find(|field| field.name == "p")
        .unwrap();
    let mut start = 0;
    dataset
        .cells
        .offsets
        .iter()
        .enumerate()
        .map(|(cell, &end)| {
            let nodes = &dataset.cells.connectivity[start as usize..end as usize];
            start = end;
            let sum = nodes.iter().fold([0.; 3], |sum, &node| {
                let point = dataset.points[node as usize];
                std::array::from_fn(|axis| sum[axis] + point[axis])
            });
            (
                sum.map(|value| value / nodes.len() as f64),
                pressure.values.value_f64(cell).unwrap(),
            )
        })
        .collect()
}

fn dot(a: Vector, b: Vector) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn unit(a: Vector) -> Vector {
    a.map(|value| value / dot(a, a).sqrt())
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Circle,
    Square,
}

#[derive(Clone, Copy, PartialEq)]
enum Cells {
    Swept,
    Tetrahedra,
}

#[derive(Clone, Copy)]
struct Duct {
    name: &'static str,
    section: Section,
    cells: Cells,
    uniform_inlet: bool,
    half_width: f64,
    slenderness: f64,
    reynolds: f64,
    density: f64,
    viscosity: f64,
    axis: Vector,
}

struct Bend {
    name: &'static str,
    radius: f64,
    bend_radius: f64,
    reynolds: f64,
    density: f64,
    viscosity: f64,
    fitted_turn: std::ops::Range<f64>,
}

#[derive(Clone, Copy)]
struct Beam {
    name: &'static str,
    length: f64,
    width: f64,
    height: f64,
    young: f64,
    poisson: f64,
    force: f64,
    turn_axis: Vector,
    turn: f64,
    three_dimensional: f64,
}

fn mesh_and_solve(
    geometry: &str,
    size: f64,
    solver: Solver,
    additions: Value,
    document: &Value,
) -> Option<(usize, SolveResult)> {
    let token = CancellationToken::default();
    let docker = match Docker::local().and_then(|docker| {
        docker.discover_gmsh(&token)?;
        docker.discover(solver, &token)?;
        Ok(docker)
    }) {
        Ok(docker) => docker,
        Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
            isogaze_test_support::skip(format!("held-out case: {error}"));
            return None;
        }
        Err(error) => panic!("{error}"),
    };
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("part.geo"), geometry).unwrap();
    let mut request = json!({
        "version": 1, "geometry": "part.geo", "solver": solver,
        "maximum_size_m": size, "boundaries": [], "volumes": []
    });
    for (key, value) in additions.as_object().unwrap() {
        request[key] = value.clone();
    }
    let path = root.path().join("request.json");
    fs::write(&path, request.to_string()).unwrap();
    let job = MeshJob::read(&path).unwrap();
    let mesh = docker
        .mesh(&job.stage().unwrap(), &job, root.path(), LIMITS, &token)
        .unwrap();
    let export = root.path().join("export");
    mesh.export(&export, &[]).unwrap();
    let file = match solver {
        Solver::OpenFoam => "constant/polyMesh",
        Solver::Calculix | Solver::Elmer | Solver::CodeAster => "mesh.inp",
    };
    let case = PreparedCase::new(
        CaseDocument::parse(document.to_string().as_bytes()).unwrap(),
        Some(&export.join(file)),
        &token,
    )
    .unwrap();
    let stage = case.stage().unwrap();
    let case = case.admit().unwrap();
    let result = docker
        .solve(&stage, &case, root.path(), LIMITS, &token, |_| {})
        .unwrap()
        .verify(&case)
        .unwrap();
    Some((mesh.mesh.cells().len(), result))
}

impl Duct {
    fn speed(&self) -> f64 {
        self.reynolds * self.viscosity / (2. * self.half_width)
    }

    fn length(&self) -> f64 {
        2. * self.half_width * self.slenderness
    }

    fn gradient(&self) -> f64 {
        let dynamic = self.density * self.viscosity * self.speed();
        match self.section {
            Section::Circle => 8. * dynamic / self.half_width.powi(2),
            Section::Square => SQUARE_DUCT_GRADIENT * dynamic / (2. * self.half_width).powi(2),
        }
    }

    fn geometry(&self) -> String {
        let axis = unit(self.axis);
        let r = self.half_width;
        let (solid, ends) = match self.section {
            Section::Circle => {
                let [x, y, z] = axis.map(|value| value * self.length());
                (
                    format!("Cylinder(1) = {{0, 0, 0, {x:e}, {y:e}, {z:e}, {r:e}}};"),
                    [3, 2, 1].map(|surface| surface.to_string()),
                )
            }
            Section::Square => {
                assert_eq!(axis, [0., 0., 1.]);
                (
                    format!(
                        "Box(1) = {{0, 0, 0, {0:e}, {0:e}, {1:e}}};",
                        2. * r,
                        self.length()
                    ),
                    ["5".into(), "6".into(), "1, 2, 3, 4".into()],
                )
            }
        };
        format!(
            "SetFactory(\"OpenCASCADE\");\n{solid}\nPhysical Surface(\"inlet\") = {{{}}};\nPhysical Surface(\"outlet\") = {{{}}};\nPhysical Surface(\"wall\") = {{{}}};\nPhysical Volume(\"fluid\") = {{1}};\n",
            ends[0], ends[1], ends[2]
        )
    }

    fn solve(&self) -> Option<f64> {
        let mut document: Value = serde_json::from_str(Template::LaminarPipe.document()).unwrap();
        document["fluid"]["density_kg_m3"] = self.density.into();
        document["fluid"]["kinematic_viscosity_m2_s"] = self.viscosity.into();
        document["boundaries"][0]["mean_velocity_m_s"] = self.speed().into();
        document["solver"]["iterations"] = iterations(self.reynolds).into();
        if self.uniform_inlet {
            document["boundaries"][0]["profile"] = "uniform".into();
            document.as_object_mut().unwrap().remove("reference");
        } else {
            document["reference"]["radius_m"] = self.half_width.into();
            document["reference"]["length_m"] = self.length().into();
        }
        let (size, additions) = match self.cells {
            Cells::Swept => {
                let layers = (EDGES_PER_TURN * self.slenderness / DIAMETERS_PER_LAYER_TIMES_EDGES)
                    .ceil() as u32;
                (
                    4. * PI * self.half_width / EDGES_PER_TURN,
                    json!({
                        "edges_per_turn": EDGES_PER_TURN as u32,
                        "sweep": {"from": "inlet", "to": "outlet", "layers": layers}
                    }),
                )
            }
            Cells::Tetrahedra => (2. * self.half_width / TETRAHEDRA_ACROSS_DIAMETER, json!({})),
        };
        let (cells, result) = mesh_and_solve(
            &self.geometry(),
            size,
            Solver::OpenFoam,
            additions,
            &document,
        )?;
        let Evidence::Pipe {
            pressure_drop_pa, ..
        } = result.solution.evidence
        else {
            panic!()
        };
        let gradient = self.developed_gradient(&result);
        let interior = gradient / self.gradient() - 1.;
        let measured = if self.uniform_inlet {
            interior
        } else {
            pressure_drop_pa / (self.gradient() * self.length()) - 1.
        };
        println!(
            "HELD {} cells {cells} verdict {:?} error {:+.4}% developed gradient {:+.4}% entrance total {:+.4}% solver {} ms peak {:?} MiB",
            self.name,
            result.verification_report.verdict,
            100. * measured,
            100. * interior,
            100. * (pressure_drop_pa / self.shah_and_london() - 1.),
            result.solution.provenance.solver_wall_ms,
            result
                .solution
                .provenance
                .container_peak_bytes
                .map(|bytes| bytes >> 20),
        );
        for check in &result.verification_report.checks {
            println!(
                "  {} {:?} {}",
                check.id, check.outcome.verdict, check.outcome.reason
            );
            if check.id == "cfd.convergence" {
                println!("  {:?}", check.outcome.evidence);
            }
        }
        Some(measured)
    }

    fn shah_and_london(&self) -> f64 {
        let x = self.slenderness / self.reynolds;
        let start = 3.44 / x.sqrt();
        let friction = start + (1.25 / (4. * x) + 16. - start) / (1. + 0.00021 / x.powi(2));
        2. * friction / self.reynolds * self.slenderness * self.density * self.speed().powi(2)
    }

    fn developed_gradient(&self, result: &SolveResult) -> f64 {
        let axis = unit(self.axis);
        let samples: Vec<_> = pressures(result)
            .into_iter()
            .map(|(centre, pressure)| (dot(centre, axis), pressure))
            .filter(|(along, _)| DEVELOPED.contains(&(along / self.length())))
            .collect();
        -self.density * slope(&samples)
    }
}

impl Bend {
    fn geometry(&self) -> String {
        format!(
            "SetFactory(\"OpenCASCADE\");\nTorus(1) = {{0, 0, 0, {bend:e}, {r:e}, Pi}};\nCylinder(2) = {{{bend:e}, {inlet:e}, 0, 0, {:e}, 0, {r:e}}};\nCylinder(3) = {{{:e}, {outlet:e}, 0, 0, {:e}, 0, {r:e}}};\nBooleanFragments{{ Volume{{1}}; Delete; }}{{ Volume{{2, 3}}; Delete; }}\n",
            -self.inlet_end(),
            -self.bend_radius,
            -self.outlet_end(),
            bend = self.bend_radius,
            r = self.radius,
            inlet = self.inlet_end(),
            outlet = self.outlet_end(),
        )
    }

    fn inlet_end(&self) -> f64 {
        -4. * self.radius
    }

    fn outlet_end(&self) -> f64 {
        -6. * self.radius
    }

    fn request(&self) -> Value {
        json!({
            "boundaries": [
                {"name": "inlet", "select": {"by": "plane", "axis": "y", "at_m": self.inlet_end()}},
                {"name": "outlet", "select": {"by": "plane", "axis": "y", "at_m": self.outlet_end()}},
                {"name": "wall", "select": {"by": "remaining"}}
            ],
            "volumes": [{"name": "fluid", "select": {"by": "remaining"}}]
        })
    }

    fn ito_gradient(&self) -> f64 {
        let dean = self.reynolds * (self.radius / self.bend_radius).sqrt();
        let speed = self.reynolds * self.viscosity / (2. * self.radius);
        let straight = 8. * self.density * self.viscosity * speed / self.radius.powi(2);
        straight * 21.5 * dean / (1.56 + dean.log10()).powf(5.73)
    }

    fn solve(&self, across_diameter: f64) -> Option<(f64, f64)> {
        let mut document: Value = serde_json::from_str(Template::LaminarPipe.document()).unwrap();
        document["fluid"]["density_kg_m3"] = self.density.into();
        document["fluid"]["kinematic_viscosity_m2_s"] = self.viscosity.into();
        document["boundaries"][0]["mean_velocity_m_s"] =
            (self.reynolds * self.viscosity / (2. * self.radius)).into();
        document["solver"]["iterations"] = iterations(self.reynolds).into();
        document.as_object_mut().unwrap().remove("reference");
        let (cells, result) = mesh_and_solve(
            &self.geometry(),
            2. * self.radius / across_diameter,
            Solver::OpenFoam,
            self.request(),
            &document,
        )?;
        let Evidence::Pipe {
            pressure_drop_pa, ..
        } = result.solution.evidence
        else {
            panic!()
        };
        let samples: Vec<_> = pressures(&result)
            .into_iter()
            .map(|([x, y, _], pressure)| (y.atan2(x), pressure))
            .filter(|(turn, _)| self.fitted_turn.contains(turn))
            .map(|(turn, pressure)| (turn * self.bend_radius, pressure))
            .collect();
        let gradient = -self.density * slope(&samples);
        println!(
            "HELD {} across {across_diameter} cells {cells} verdict {:?} total {pressure_drop_pa:.6} Pa bend gradient against Ito {:+.3}% solver {} ms peak {:?} MiB",
            self.name,
            result.verification_report.verdict,
            100. * (gradient / self.ito_gradient() - 1.),
            result.solution.provenance.solver_wall_ms,
            result
                .solution
                .provenance
                .container_peak_bytes
                .map(|bytes| bytes >> 20),
        );
        for check in &result.verification_report.checks {
            println!(
                "  {} {:?} {}",
                check.id, check.outcome.verdict, check.outcome.reason
            );
        }
        Some((pressure_drop_pa, gradient))
    }
}

impl Beam {
    fn turned(&self, vector: Vector) -> Vector {
        let axis = unit(self.turn_axis);
        let (sine, cosine) = self.turn.sin_cos();
        let along = dot(axis, vector) * (1. - cosine);
        let [ax, ay, az] = axis;
        let [x, y, z] = vector;
        let across = [ay * z - az * y, az * x - ax * z, ax * y - ay * x];
        std::array::from_fn(|i| vector[i] * cosine + across[i] * sine + axis[i] * along)
    }

    fn solve(&self) -> Option<(f64, f64)> {
        let [ax, ay, az] = self.turn_axis;
        let geometry = format!(
            "SetFactory(\"OpenCASCADE\");\nBox(1) = {{0, {:e}, {:e}, {:e}, {:e}, {:e}}};\nRotate {{{{{ax}, {ay}, {az}}}, {{0, 0, 0}}, {:e}}} {{ Volume{{1}}; }}\nPhysical Surface(\"root\") = {{1}};\nPhysical Surface(\"tip\") = {{2}};\nPhysical Surface(\"sides\") = {{3, 4, 5, 6}};\nPhysical Volume(\"beam\") = {{1}};\n",
            -self.width / 2.,
            -self.height / 2.,
            self.length,
            self.width,
            self.height,
            self.turn,
        );
        let mut document: Value =
            serde_json::from_str(Template::LinearCantilever.document()).unwrap();
        document["materials"][0]["young_modulus_pa"] = self.young.into();
        document["materials"][0]["poisson_ratio"] = self.poisson.into();
        document["boundaries"][1]["force_n"] = json!(self.turned([0., 0., -self.force]));
        document["reference"]["length_m"] = self.length.into();
        document["reference"]["width_m"] = self.width.into();
        document["reference"]["height_m"] = self.height.into();
        let (cells, result) = mesh_and_solve(
            &geometry,
            self.width.min(self.height) / ELEMENTS_THROUGH_THINNEST_SIDE,
            Solver::Calculix,
            json!({}),
            &document,
        )?;
        let Evidence::Cantilever {
            tip_displacement_m, ..
        } = result.solution.evidence
        else {
            panic!()
        };
        let bending =
            4. * self.force * self.length.powi(3) / (self.young * self.width * self.height.powi(3));
        let errors = (
            tip_displacement_m.abs() / self.three_dimensional - 1.,
            tip_displacement_m.abs() / bending - 1.,
        );
        println!(
            "HELD {} cells {cells} verdict {:?} against 3D {:+.4}% against Euler-Bernoulli {:+.4}% solver {} ms peak {:?} MiB",
            self.name,
            result.verification_report.verdict,
            100. * errors.0,
            100. * errors.1,
            result.solution.provenance.solver_wall_ms,
            result
                .solution
                .provenance
                .container_peak_bytes
                .map(|bytes| bytes >> 20),
        );
        for check in &result.verification_report.checks {
            println!(
                "  {} {:?} {}",
                check.id, check.outcome.verdict, check.outcome.reason
            );
        }
        Some(errors)
    }
}

const REFERENCE_PIPE: Duct = Duct {
    name: "reference-pipe",
    section: Section::Circle,
    cells: Cells::Swept,
    uniform_inlet: false,
    half_width: 0.005,
    slenderness: 10.,
    reynolds: 20.,
    density: 1000.,
    viscosity: 1e-6,
    axis: [1., 0., 0.],
};

const REFERENCE_BEAM: Beam = Beam {
    name: "reference-beam",
    length: 1.,
    width: 0.04,
    height: 0.04,
    young: 210e9,
    poisson: 0.3,
    force: 100.,
    turn_axis: [0., 0., 1.],
    turn: 0.,
    three_dimensional: 7.429573e-4,
};

#[test]
fn reference_pipe_agrees_with_theory() {
    let Some(error) = REFERENCE_PIPE.solve() else {
        return;
    };
    assert!(error.abs() < 0.002);
}

#[test]
fn reference_beam_agrees_with_the_three_dimensional_solution() {
    let Some((error, _)) = REFERENCE_BEAM.solve() else {
        return;
    };
    assert!(error.abs() < 0.002);
}

const OBLIQUE: Vector = [1., 2., 2.];

const VISCOUS_PIPE: Duct = Duct {
    name: "viscous-pipe",
    half_width: 0.002,
    slenderness: 20.,
    reynolds: 1.,
    density: 1260.,
    viscosity: 1.1e-3,
    axis: OBLIQUE,
    ..REFERENCE_PIPE
};

const SHORT_AIR_PIPE: Duct = Duct {
    name: "short-air-pipe",
    half_width: 0.02,
    slenderness: 5.,
    reynolds: 200.,
    density: 1.2,
    viscosity: 1.5e-5,
    axis: [0., 1., 0.],
    ..REFERENCE_PIPE
};

const FAST_WATER_PIPE: Duct = Duct {
    name: "fast-water-pipe",
    half_width: 0.003,
    slenderness: 15.,
    reynolds: 1500.,
    density: 998.,
    axis: [3., 0., 4.],
    ..REFERENCE_PIPE
};

const UNIFORM_INLET_PIPE: Duct = Duct {
    name: "uniform-inlet-pipe",
    uniform_inlet: true,
    half_width: 0.004,
    slenderness: 15.,
    reynolds: 100.,
    density: 870.,
    viscosity: 1e-5,
    axis: [0., 0., 1.],
    ..REFERENCE_PIPE
};

const SQUARE_DUCT: Duct = Duct {
    name: "square-duct",
    section: Section::Square,
    reynolds: 50.,
    ..UNIFORM_INLET_PIPE
};

const DEEP_BEAM: Beam = Beam {
    name: "deep-beam",
    length: 0.25,
    width: 0.05,
    height: 0.05,
    force: 500.,
    turn_axis: [1., 1., 0.],
    turn: 0.7,
    three_dimensional: 2.422526e-5,
    ..REFERENCE_BEAM
};

const UPRIGHT_SECTION_BEAM: Beam = Beam {
    name: "upright-section-beam",
    length: 0.6,
    width: 0.03,
    height: 0.06,
    young: 70e9,
    poisson: 0.25,
    force: 200.,
    turn_axis: [1., 0., 0.],
    turn: PI / 2.,
    three_dimensional: 3.826729e-4,
};

const FLAT_BEAM: Beam = Beam {
    name: "flat-beam",
    length: 0.4,
    width: 0.08,
    height: 0.02,
    young: 110e9,
    poisson: 0.45,
    force: 50.,
    turn_axis: [0., 1., 0.],
    turn: PI / 2.,
    three_dimensional: 1.761160e-4,
};

const SLENDER_BEAM: Beam = Beam {
    name: "slender-beam",
    length: 0.8,
    width: 0.02,
    height: 0.02,
    young: 200e9,
    poisson: 0.1,
    force: 10.,
    turn_axis: [1., 2., 3.],
    turn: 1.1,
    three_dimensional: 6.401462e-4,
};

#[test]
#[ignore = "held out"]
fn viscous_pipe() {
    VISCOUS_PIPE.solve();
}

#[test]
fn short_air_pipe() {
    let Some(error) = SHORT_AIR_PIPE.solve() else {
        return;
    };
    assert!(error.abs() < 0.005);
}

#[test]
#[ignore = "held out"]
fn fast_water_pipe() {
    FAST_WATER_PIPE.solve();
}

#[test]
#[ignore = "held out"]
fn uniform_inlet_pipe() {
    UNIFORM_INLET_PIPE.solve();
}

#[test]
#[ignore = "held out"]
fn square_duct() {
    SQUARE_DUCT.solve();
}

#[test]
#[ignore = "held out"]
fn viscous_pipe_on_tetrahedra() {
    Duct {
        name: "viscous-pipe-tetrahedra",
        cells: Cells::Tetrahedra,
        ..VISCOUS_PIPE
    }
    .solve();
}

#[test]
#[ignore = "held out"]
fn reference_pipe_on_tetrahedra() {
    Duct {
        name: "reference-pipe-tetrahedra",
        cells: Cells::Tetrahedra,
        ..REFERENCE_PIPE
    }
    .solve();
}

#[test]
#[ignore = "held out"]
fn short_air_pipe_on_tetrahedra() {
    Duct {
        name: "short-air-pipe-tetrahedra",
        cells: Cells::Tetrahedra,
        ..SHORT_AIR_PIPE
    }
    .solve();
}

#[test]
#[ignore = "held out"]
fn fast_water_pipe_on_tetrahedra() {
    Duct {
        name: "fast-water-pipe-tetrahedra",
        cells: Cells::Tetrahedra,
        ..FAST_WATER_PIPE
    }
    .solve();
}

#[test]
fn deep_beam() {
    let Some((error, _)) = DEEP_BEAM.solve() else {
        return;
    };
    assert!(error.abs() < 0.008);
}

#[test]
#[ignore = "held out"]
fn upright_section_beam() {
    UPRIGHT_SECTION_BEAM.solve();
}

#[test]
#[ignore = "held out"]
fn flat_beam() {
    FLAT_BEAM.solve();
}

#[test]
#[ignore = "held out"]
fn slender_beam() {
    SLENDER_BEAM.solve();
}

const THIN_OIL_PIPE: Duct = Duct {
    name: "thin-oil-pipe",
    cells: Cells::Tetrahedra,
    half_width: 0.0035,
    slenderness: 8.,
    reynolds: 60.,
    density: 850.,
    viscosity: 4e-6,
    axis: [2., -1., 2.],
    ..REFERENCE_PIPE
};

const WIDE_AIR_PIPE: Duct = Duct {
    name: "wide-air-pipe",
    cells: Cells::Tetrahedra,
    half_width: 0.012,
    slenderness: 10.,
    reynolds: 500.,
    density: 1.2,
    viscosity: 1.5e-5,
    axis: [0., 0., -1.],
    ..REFERENCE_PIPE
};

const NARROW_WATER_PIPE: Duct = Duct {
    name: "narrow-water-pipe",
    cells: Cells::Tetrahedra,
    half_width: 0.0015,
    slenderness: 12.,
    reynolds: 1200.,
    density: 998.,
    axis: [1., 1., 1.],
    ..REFERENCE_PIPE
};

const SWEPT_FAST_PIPE: Duct = Duct {
    name: "swept-fast-pipe",
    half_width: 0.0025,
    slenderness: 12.,
    reynolds: 1000.,
    density: 998.,
    axis: [1., -1., 0.],
    ..REFERENCE_PIPE
};

const SWEPT_LONG_PIPE: Duct = Duct {
    name: "swept-long-pipe",
    half_width: 0.01,
    slenderness: 30.,
    reynolds: 300.,
    density: 1.2,
    viscosity: 1.5e-5,
    axis: [0., -3., 1.],
    ..REFERENCE_PIPE
};

const U_BEND: Bend = Bend {
    name: "u-bend",
    radius: 0.004,
    bend_radius: 0.02,
    reynolds: 200.,
    density: 998.,
    viscosity: 1e-6,
    fitted_turn: 2. * PI / 3. ..11. * PI / 12.,
};

#[test]
#[ignore = "held out"]
fn thin_oil_pipe() {
    THIN_OIL_PIPE.solve();
}

#[test]
#[ignore = "held out"]
fn wide_air_pipe() {
    WIDE_AIR_PIPE.solve();
}

#[test]
#[ignore = "held out"]
fn narrow_water_pipe() {
    NARROW_WATER_PIPE.solve();
}

#[test]
fn swept_fast_pipe() {
    let Some(error) = SWEPT_FAST_PIPE.solve() else {
        return;
    };
    assert!(error.abs() < 0.005);
}

#[test]
#[ignore = "held out"]
fn swept_long_pipe() {
    SWEPT_LONG_PIPE.solve();
}

#[test]
fn u_bend_coarse() {
    let Some((_, gradient)) = U_BEND.solve(TETRAHEDRA_ACROSS_DIAMETER / 1.6) else {
        return;
    };
    assert!((gradient / U_BEND.ito_gradient() - 1.).abs() < 0.08);
}

#[test]
#[ignore = "held out"]
fn u_bend_medium() {
    U_BEND.solve(TETRAHEDRA_ACROSS_DIAMETER / 1.25);
}

#[test]
#[ignore = "held out"]
fn u_bend() {
    U_BEND.solve(TETRAHEDRA_ACROSS_DIAMETER);
}
