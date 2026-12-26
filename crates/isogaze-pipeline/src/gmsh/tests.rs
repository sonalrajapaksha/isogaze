use super::{MeshJob, MeshProgress, MeshRequest, MeshResult, ProgressParser, msh};
use crate::{
    CellFace, Docker, Element, MeshQuality, SolveError, SolveLimits, Solver, VolumeMesh, calculix,
    docker::{ContainerJob, ContainerRun, Staging},
    solid::Elements,
    write_calculix_mesh, write_poly_mesh,
};
use isogaze_core::graph::{CancellationToken, StageOperation};
use isogaze_verify::FeaMeshQuality;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase07/mesh")
}

fn installed(
    label: &str,
    discover: impl FnOnce(&Docker) -> Result<(), SolveError>,
) -> Option<Docker> {
    match Docker::local().and_then(|docker| {
        discover(&docker)?;
        Ok(docker)
    }) {
        Ok(docker) => Some(docker),
        Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
            isogaze_test_support::skip(format!("{label}: {error}"));
            None
        }
        Err(error) => panic!("{error}"),
    }
}

fn gmsh() -> Option<Docker> {
    installed("gmsh", |docker| {
        docker
            .discover_gmsh(&CancellationToken::default())
            .map(drop)
    })
}

fn gmsh_and(solver: Solver) -> Option<Docker> {
    installed("gmsh with a solver", |docker| {
        let token = CancellationToken::default();
        docker.discover_gmsh(&token)?;
        docker.discover(solver, &token).map(drop)
    })
}

fn run(docker: &Docker, job: &MeshJob) -> Result<MeshResult, SolveError> {
    docker.mesh(
        &job.stage()?,
        job,
        &fixtures(),
        SolveLimits::default(),
        &CancellationToken::default(),
    )
}

fn fixture(docker: &Docker, name: &str) -> MeshResult {
    let result = run(docker, &MeshJob::read(&fixtures().join(name)).unwrap()).unwrap();
    println!(
        "{name}: {} points, {} elements, {:?}, {:?}, mesher {} ms, connector {} ms, container peak {:?}",
        result.mesh.points().len(),
        result.mesh.cells().len(),
        result.quality,
        result.mesh.regions(),
        result.provenance.mesher_wall_ms,
        result.provenance.connector_wall_ms,
        result.provenance.container_peak_bytes,
    );
    result
}

fn in_solver(
    docker: &Docker,
    solver: Solver,
    script: &str,
    prepare: impl FnOnce(&Path),
) -> (ContainerRun, Staging) {
    let token = CancellationToken::default();
    let staging = Staging::new(&fixtures(), "isogaze-mesh-test-").unwrap();
    prepare(&staging.input());
    let run = docker
        .run_container(
            &ContainerJob {
                image: solver.image(),
                version: solver.version(),
                platform: crate::docker::platform(solver),
                script,
                staging: &staging,
                runtime: None,
                packages: None,
                started: Instant::now(),
                limits: SolveLimits::default(),
            },
            &token,
            |_| None::<()>,
            |()| {},
        )
        .unwrap();
    (run, staging)
}

fn measure(mesh: &VolumeMesh, name: &str) -> f64 {
    mesh.regions()
        .into_iter()
        .find(|region| region.name == name)
        .unwrap()
        .measure
}

#[test]
fn step_pipe_exports_a_poly_mesh_that_check_mesh_accepts() {
    require_accepted_pipe("pipe.json", Element::Tetrahedron4, "tetrahedra:");
}

#[test]
fn swept_step_pipe_exports_prisms_that_check_mesh_accepts() {
    require_accepted_pipe("pipe-swept.json", Element::Wedge6, "prisms:");
}

fn require_accepted_pipe(request: &str, element: Element, cell_count: &str) {
    let Some(docker) = gmsh_and(Solver::OpenFoam) else {
        return;
    };
    let result = fixture(&docker, request);
    let mesh = &result.mesh;
    let disc = std::f64::consts::PI * 0.005_f64.powi(2);
    assert_eq!(mesh.element(), element);
    assert!(mesh.unassigned_faces().is_empty());
    for (name, exact) in [
        ("inlet", disc),
        ("outlet", disc),
        ("wall", 2. * std::f64::consts::PI * 0.005 * 0.1),
        ("fluid", disc * 0.1),
    ] {
        assert!((measure(mesh, name) / exact - 1.).abs() < 0.02, "{name}");
    }

    let script = r#"
set +e
source /usr/lib/openfoam/openfoam2412/etc/bashrc
set -e
cp -R /input/. /work/
checkMesh -constant
"#;
    let (run, _staging) = in_solver(&docker, Solver::OpenFoam, script, |input| {
        write_poly_mesh(mesh, &["wall".into()], input).unwrap();
        fs::create_dir(input.join("system")).unwrap();
        for (object, body) in [
            (
                "controlDict",
                "startFrom startTime; startTime 0; stopAt endTime; endTime 1; deltaT 1; writeInterval 1;",
            ),
            (
                "fvSchemes",
                "gradSchemes { default Gauss linear; } divSchemes {} laplacianSchemes {}",
            ),
            ("fvSolution", "solvers {}"),
        ] {
            fs::write(
                input.join("system").join(object),
                format!("FoamFile {{ version 2.0; format ascii; class dictionary; object {object}; }}\n{body}\n"),
            )
            .unwrap();
        }
    });
    println!("{}", run.log);
    assert_eq!(run.exit_code, 0);
    assert!(run.log.contains("Mesh OK."));
    let count = |label: &str| -> usize {
        run.log
            .lines()
            .find_map(|line| line.trim().strip_prefix(label)?.trim().parse().ok())
            .unwrap()
    };
    assert_eq!(count("points:"), mesh.points().len());
    assert_eq!(count("cells:"), mesh.cells().len());
    assert_eq!(count(cell_count), mesh.cells().len());
    for region in mesh.boundaries() {
        assert!(run.log.lines().any(|line| {
            let columns: Vec<_> = line.split_whitespace().collect();
            columns.first() == Some(&region.name.as_str())
                && columns.get(1) == Some(&region.faces.len().to_string().as_str())
        }));
    }
    let checked = crate::openfoam::mesh_quality(&run.log).unwrap();
    let MeshQuality::OpenFoam(ours) = result.quality else {
        panic!()
    };
    println!("checkMesh {checked:?}\nisogaze   {ours:?}");
    for (ours, theirs) in [
        (ours.minimum_volume_m3, checked.minimum_volume_m3),
        (
            ours.maximum_non_orthogonality_deg,
            checked.maximum_non_orthogonality_deg,
        ),
        (ours.maximum_skewness, checked.maximum_skewness),
        (ours.maximum_aspect_ratio, checked.maximum_aspect_ratio),
    ] {
        assert!((ours / theirs - 1.).abs() < 1e-4, "{ours} versus {theirs}");
    }
}

fn print_distribution(mesh: &VolumeMesh) {
    let qualities: Vec<_> = mesh
        .cells()
        .map(|cell| {
            let cell = std::array::from_fn(|node| cell[node] as usize);
            let element = Elements::QuadraticTetrahedra(vec![cell]);
            calculix::mesh_quality(mesh.points(), &element).unwrap()
        })
        .collect();
    let percentiles = |label: &str, value: fn(&FeaMeshQuality) -> f64| {
        let mut values: Vec<_> = qualities.iter().map(value).collect();
        values.sort_by(f64::total_cmp);
        let at = |percent: usize| values[(values.len() - 1) * percent / 100];
        println!(
            "{label}: min {:.4} p5 {:.4} p50 {:.4} p95 {:.4} p99 {:.4} max {:.4}",
            at(0),
            at(5),
            at(50),
            at(95),
            at(99),
            at(100)
        );
    };
    percentiles("distortion", |element| element.maximum_distortion);
    percentiles("scaled jacobian", |element| element.minimum_scaled_jacobian);
    percentiles("aspect ratio", |element| element.maximum_aspect_ratio);
    println!(
        "distortion above 0.5: {} of {}",
        qualities
            .iter()
            .filter(|element| element.maximum_distortion > 0.5)
            .count(),
        qualities.len()
    );
}

#[test]
fn step_meshes_meet_the_verification_limits_at_three_sizes() {
    let Some(docker) = gmsh() else {
        return;
    };
    for (name, sizes) in [
        ("cantilever.json", [0.02, 0.015, 0.01]),
        ("pipe.json", [0.0016, 0.0012, 0.001]),
    ] {
        for size in sizes {
            let source = MeshJob::read(&fixtures().join(name)).unwrap();
            let mut request = source.request().clone();
            request.maximum_size_m = size;
            let result = run(&docker, &MeshJob::new(request, &fixtures()).unwrap()).unwrap();
            println!(
                "{name} at {size} m on {}: {} elements, {:?}",
                result.provenance.platform,
                result.mesh.cells().len(),
                result.quality
            );
            match result.quality {
                MeshQuality::Calculix(quality) => {
                    assert!(quality.minimum_scaled_jacobian >= 0.2);
                    assert!(quality.maximum_distortion <= 0.75);
                    assert!(quality.maximum_aspect_ratio <= 20.);
                }
                MeshQuality::OpenFoam(quality) => {
                    assert!(quality.minimum_volume_m3 > 0.);
                    assert!(quality.maximum_non_orthogonality_deg <= 70.);
                    assert!(quality.maximum_skewness <= 4.);
                    assert!(quality.maximum_aspect_ratio <= 250.);
                }
            }
        }
    }
}

#[test]
fn step_cantilever_bends_correctly_in_calculix() {
    let Some(docker) = gmsh_and(Solver::Calculix) else {
        return;
    };
    let mut request = MeshJob::read(&fixtures().join("cantilever.json"))
        .unwrap()
        .request()
        .clone();
    request.boundaries[0].select = super::BoundarySelector::CadFace {
        area_m2: 0.0016,
        centre_m: [0.; 3],
    };
    let job = MeshJob::new(request, &fixtures()).unwrap();
    let result = run(&docker, &job).unwrap();
    let mesh = &result.mesh;
    assert_eq!(mesh.element(), Element::Tetrahedron10);
    for (name, exact) in [("root", 0.0016), ("tip", 0.0016), ("beam", 0.0016)] {
        assert!((measure(mesh, name) / exact - 1.).abs() < 1e-9, "{name}");
    }
    assert!(mesh.unassigned_faces().is_empty());
    print_distribution(mesh);
    let MeshQuality::Calculix(quality) = result.quality else {
        panic!()
    };
    assert!(quality.minimum_scaled_jacobian > 0.);
    let worst = result.worst_tetrahedron().unwrap();
    assert_eq!(worst.scaled_jacobian, quality.minimum_scaled_jacobian);
    assert!(worst.cell < mesh.cells().len());
    assert!(job.clone().refine_worst(&result, 1).is_err());
    let retry = job.refine_worst(&result, 1000000).unwrap();
    let refined = run(&docker, &retry).unwrap();
    assert_eq!(refined.provenance.refinement_centre_m, Some(worst.centre_m));
    assert_ne!(
        refined.provenance.mesh_sha256,
        result.provenance.mesh_sha256
    );

    let tip = mesh
        .boundaries()
        .iter()
        .find(|region| region.name == "tip")
        .unwrap();
    let mut deck = String::from(
        "*INCLUDE, INPUT=mesh.inp\n*MATERIAL, NAME=STEEL\n*ELASTIC\n210e9,0.3\n*SOLID SECTION, ELSET=BEAM, MATERIAL=STEEL\n*BOUNDARY\nROOT,1,3\n*STEP\n*STATIC\n*CLOAD\n",
    );
    let area = measure(mesh, "tip");
    for &face in &tip.faces {
        let share = 100. * mesh.face_area(face) / area / 3.;
        for node in &mesh.face_nodes(face)[3..] {
            deck.push_str(&format!("{},3,{:.10e}\n", node + 1, -share));
        }
    }
    let printed = "*NODE PRINT, NSET=TIP\nU\n*NODE PRINT, NSET=ROOT, TOTALS=ONLY\nRF\n*END STEP\n";
    deck.push_str(printed);
    deck.push_str("*STEP\n*STATIC\n*CLOAD, OP=NEW\n*DSLOAD\nTIP,P,-1e6\n");
    deck.push_str(printed);
    let (run, staging) = in_solver(
        &docker,
        Solver::Calculix,
        "cp /input/* .\nccx -i beam",
        |input| {
            write_calculix_mesh(mesh, &input.join("mesh.inp")).unwrap();
            fs::write(input.join("beam.inp"), &deck).unwrap();
        },
    );
    println!("{}", run.log);
    assert_eq!(run.exit_code, 0);
    assert!(run.log.contains("Job finished"));
    assert!(!run.log.contains("*ERROR"));
    assert!(!run.log.contains("*WARNING"));

    let output = fs::read_to_string(staging.work().join("beam.dat")).unwrap();
    let tables: Vec<Vec<Vec<f64>>> = output
        .split(" for set ")
        .skip(1)
        .map(|table| {
            table
                .lines()
                .skip(1)
                .map(|line| {
                    line.split_whitespace()
                        .filter_map(|value| value.parse().ok())
                        .collect::<Vec<_>>()
                })
                .filter(|row| row.len() >= 3)
                .collect()
        })
        .collect();
    let [bending, shear_reaction, _, axial_reaction] = tables.as_slice() else {
        panic!("{output}")
    };
    assert_eq!(bending.len(), mesh.boundary_nodes(tip).len());
    let deflection = bending.iter().map(|row| row[3]).sum::<f64>() / bending.len() as f64;
    let expected = -100. / (3. * 210e9 * (0.04_f64.powi(4) / 12.));
    println!(
        "tip {deflection:e} m versus {expected:e} m, reactions {shear_reaction:?} {axial_reaction:?}"
    );
    assert!((deflection / expected - 1.).abs() < 0.03);
    assert!((shear_reaction[0][2] - 100.).abs() < 0.01);
    assert!((axial_reaction[0][0] + 1e6 * 0.0016).abs() < 0.1);
}

fn request(geometry: &str, boundaries: &str) -> MeshRequest {
    serde_json::from_str(&format!(
        r#"{{"version":1,"geometry":"{geometry}","solver":"open_foam","maximum_size_m":0.5,
            "boundaries":[{boundaries}],"volumes":[]}}"#
    ))
    .unwrap()
}

const GEO: &str = "SetFactory(\"OpenCASCADE\");\nBox(1) = {0, 0, 0, 1, 1, 1};\nBox(2) = {1, 0, 0, 1, 1, 1};\nCoherence;\nPhysical Volume(\"left\") = {1};\nPhysical Volume(\"right\") = {2};\n";

#[test]
fn local_sizing_cannot_coarsen_a_remote_curved_wall() {
    let Some(docker) = gmsh() else {
        return;
    };
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("bore.geo"),
        r#"SetFactory("OpenCASCADE");
Cylinder(1)={0,0,0,0.03,0,0,0.002};
"#,
    )
    .unwrap();
    let mut job = request(
        "bore.geo",
        r#"{"name":"end","select":{"by":"plane","axis":"x","at_m":0.03}},{"name":"rest","select":{"by":"remaining"}}"#,
    );
    job.maximum_size_m = 0.01;
    job.volumes =
        serde_json::from_str(r#"[{"name":"solid","select":{"by":"remaining"}}]"#).unwrap();
    job.edges_per_turn = Some(24);
    job.region_sizes_m.insert("end".into(), 0.005);
    let mesh = run(&docker, &MeshJob::new(job, root.path()).unwrap())
        .unwrap()
        .mesh;
    let ring = mesh
        .points()
        .iter()
        .filter(|p| p[0].abs() < 1e-8 && (p[1].hypot(p[2]) - 0.002).abs() < 1e-8)
        .count();
    assert!(ring >= 23, "only {ring} vertices around the bore");
}

#[test]
fn geo_groups_and_selections_name_the_regions_together() {
    let Some(docker) = gmsh() else {
        return;
    };
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("boxes.geo"), GEO).unwrap();
    let request = request(
        "boxes.geo",
        r#"{"name":"inlet","select":{"by":"box","minimum_m":[0,0,0],"maximum_m":[0,1,1]}},
           {"name":"rest","select":{"by":"remaining"}}"#,
    );
    let result = run(&docker, &MeshJob::new(request, root.path()).unwrap()).unwrap();
    for (name, exact) in [("inlet", 1.), ("rest", 9.), ("left", 1.), ("right", 1.)] {
        assert!((measure(&result.mesh, name) - exact).abs() < 1e-9, "{name}");
    }
    assert!(
        result
            .progress
            .contains(&MeshProgress::Dimension { dimension: 3 })
    );
    let dataset = result.mesh.dataset(1).unwrap();
    assert_eq!(dataset.points.len(), result.mesh.points().len());
    assert_eq!(dataset.cells.types.len(), result.mesh.cells().len());

    let path = root.path().join("mesh.json");
    let token = CancellationToken::default();
    result.publish(&path, &token).unwrap();
    assert_eq!(
        MeshResult::read(&path).unwrap().mesh.regions(),
        result.mesh.regions()
    );
    assert!(result.publish(&path, &token).is_err());
}

#[test]
fn a_face_under_another_body_keeps_its_free_part_when_bodies_are_joined() {
    let Some(docker) = gmsh() else {
        return;
    };
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("stand.geo"),
        "SetFactory(\"OpenCASCADE\"); Box(1) = {-2,-2,-1,4,4,1}; Box(2) = {-0.5,-0.5,0,1,1,1};",
    )
    .unwrap();
    let meshed = |area: f64, foot: f64| {
        let mut request = request(
            "stand.geo",
            &format!(
                r#"{{"name":"load","select":{{"by":"faces","faces":[{{"area_m2":{area},"centre_m":[0,0,0]}}]}}}},
                   {{"name":"foot","select":{{"by":"faces","faces":[{{"area_m2":{foot},"centre_m":[0,0,-1]}}]}}}},
                   {{"name":"rest","select":{{"by":"remaining"}}}}"#
            ),
        );
        request.joins_bodies = true;
        request.volumes =
            serde_json::from_str(r#"[{"name":"both","select":{"by":"remaining"}}]"#).unwrap();
        run(&docker, &MeshJob::new(request, root.path()).unwrap())
    };
    let result = meshed(16., 16.).unwrap();
    for (name, exact) in [("load", 15.), ("foot", 16.), ("rest", 21.), ("both", 17.)] {
        let found = measure(&result.mesh, name);
        assert!((found - exact).abs() < 1e-9, "{name}: {found}");
    }
    let ring = meshed(15., 16.).unwrap();
    for (name, exact) in [("load", 15.), ("foot", 16.), ("rest", 21.)] {
        let found = measure(&ring.mesh, name);
        assert!((found - exact).abs() < 1e-9, "{name}: {found}");
    }
    let covered = meshed(1., 16.).unwrap_err().to_string();
    assert!(covered.contains("region load is covered"), "{covered}");
    fs::write(
        root.path().join("stand.geo"),
        r#"SetFactory("OpenCASCADE"); Box(1) = {-0.8,-0.625,-1,1.6,1.25,1}; Box(2) = {-0.5,-0.5,0,1,1,1};"#,
    )
    .unwrap();
    let covered = meshed(1., 2.).unwrap_err().to_string();
    assert!(covered.contains("region load is covered"), "{covered}");
}

#[test]
fn joined_scripts_define_every_function_once() {
    for scripts in [&super::MESHER[..], &super::solids::PROGRAMS[..]] {
        let mut names = std::collections::BTreeSet::new();
        for line in scripts.iter().flat_map(|script| script.lines()) {
            if let Some(rest) = line.strip_prefix("def ") {
                let name = rest.split('(').next().unwrap();
                assert!(names.insert(name), "{name} is defined twice");
            }
        }
    }
}

#[test]
fn equal_touching_faces_are_told_apart_by_their_body() {
    let Some(docker) = gmsh() else { return };
    let root = tempfile::tempdir().unwrap();
    let meshed = |boxes: &str, bodies: [&str; 2], joins_bodies: bool| {
        fs::write(
            root.path().join("plates.geo"),
            format!("SetFactory(\"OpenCASCADE\"); {boxes}"),
        )
        .unwrap();
        let face = |name: &str, body: &str| {
            format!(
                r#"{{"name":"{name}","select":{{"by":"faces","faces":[{{"area_m2":1,"centre_m":[0.5,0.5,1]{body}}}]}}}}"#
            )
        };
        let mut request = request(
            "plates.geo",
            &[
                face("under", bodies[0]),
                face("over", bodies[1]),
                r#"{"name":"rest","select":{"by":"remaining"}}"#.into(),
            ]
            .join(","),
        );
        request.joins_bodies = joins_bodies;
        request.volumes =
            serde_json::from_str(r#"[{"name":"both","select":{"by":"remaining"}}]"#).unwrap();
        run(&docker, &MeshJob::new(request, root.path())?)
    };
    let stacked = "Box(1) = {0,0,0,1,1,1}; Box(2) = {0,0,1,1,1,2};";
    let lower = r#","body":{"volume_m3":1,"centre_m":[0.5,0.5,0.5]}"#;
    let upper = r#","body":{"volume_m3":2,"centre_m":[0.5,0.5,2]}"#;
    let refused =
        |boxes: &str, bodies, joins| meshed(boxes, bodies, joins).unwrap_err().to_string();
    assert!(refused(stacked, [lower, upper], false).contains("2 disconnected bodies"));
    assert!(refused(stacked, [lower, lower], false).contains("belongs to both under and over"));
    assert!(refused(stacked, ["", ""], false).contains("fits 2 surfaces"));
    assert!(refused(stacked, [lower, upper], true).contains("joins_bodies: false"));
    let wide = "Box(1) = {0,0,0,1,1,1}; Box(2) = {0,0,1,2,1,2};";
    let other = r#","body":{"volume_m3":4,"centre_m":[1,0.5,2]}"#;
    assert!(refused(wide, [other, lower], false).contains("region under fits 0 surfaces"));
    assert!(refused(wide, [lower, other], false).contains("region over fits 0 surfaces"));
    let equal = "Box(1) = {0,0,0,1,1,1}; Box(2) = {0,0,0,1,1,1};";
    assert!(refused(equal, [lower, lower], false).contains("fits 2 volumes"));
}

#[test]
fn a_round_face_that_another_body_partly_covers_keeps_its_free_part() {
    let Some(docker) = gmsh() else {
        return;
    };
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("lug.geo"),
        r#"SetFactory("OpenCASCADE"); Cylinder(1) = {0,0,0,0,0,3,1}; Cylinder(2) = {0,0,1.5,2,0,0,0.6};
           BooleanDifference(3) = { Volume{2}; Delete; }{ Volume{1}; };"#,
    )
    .unwrap();
    let side = 6. * std::f64::consts::PI;
    let mut request = request(
        "lug.geo",
        &format!(
            r#"{{"name":"load","select":{{"by":"faces","faces":[{{"area_m2":{side},"centre_m":[0,0,1.5]}}]}}}},
               {{"name":"rest","select":{{"by":"remaining"}}}}"#
        ),
    );
    request.joins_bodies = true;
    request.volumes =
        serde_json::from_str(r#"[{"name":"both","select":{"by":"remaining"}}]"#).unwrap();
    let result = run(&docker, &MeshJob::new(request, root.path()).unwrap()).unwrap();
    let steps = 20_000;
    let covered: f64 = (0..steps)
        .map(|step| 0.6 * (2. * (f64::from(step) + 0.5) / f64::from(steps) - 1.))
        .map(|y| 2. * ((0.36 - y * y) / (1. - y * y)).sqrt() * 1.2 / f64::from(steps))
        .sum();
    let free = side - covered;
    let found = measure(&result.mesh, "load");
    assert!((found - free).abs() < 0.05 * free, "{found} of {free}");
}

#[test]
fn joined_bodies_keep_their_regions_on_the_named_faces() {
    let Some(docker) = gmsh() else {
        return;
    };
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("stack.geo"),
        "SetFactory(\"OpenCASCADE\"); Box(1) = {-1,-1,0,2,2,3}; Box(2) = {-1,-1,3,2,2,3};",
    )
    .unwrap();
    let mut request = request(
        "stack.geo",
        r#"{"name":"foot","select":{"by":"faces","faces":[{"area_m2":4,"centre_m":[0,0,0]}]}},
           {"name":"head","select":{"by":"faces","faces":[{"area_m2":4,"centre_m":[0,0,6]}]}},
           {"name":"rest","select":{"by":"remaining"}}"#,
    );
    request.joins_bodies = true;
    request.volumes =
        serde_json::from_str(r#"[{"name":"both","select":{"by":"remaining"}}]"#).unwrap();
    let result = run(&docker, &MeshJob::new(request, root.path()).unwrap()).unwrap();
    for (name, exact) in [("foot", 4.), ("head", 4.), ("rest", 48.), ("both", 24.)] {
        let found = measure(&result.mesh, name);
        assert!((found - exact).abs() < 1e-9, "{name}: {found}");
    }
}

#[test]
fn ambiguous_or_incomplete_selections_are_refused() {
    let Some(docker) = gmsh() else {
        return;
    };
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("boxes.geo"), GEO).unwrap();
    fs::write(
        root.path().join("apart.geo"),
        "SetFactory(\"OpenCASCADE\"); Box(1) = {0,0,0,1,1,1}; Box(2) = {1,0,0,1,1,1}; Physical Volume(\"both\") = {1,2};",
    )
    .unwrap();
    let low = r#"{"name":"low","select":{"by":"plane","axis":"x","at_m":0}}"#;
    let everything = r#"{"name":"all","select":{"by":"remaining"}}"#;
    for (geometry, boundaries, reason) in [
        ("boxes.geo", low.to_string(), "surfaces without a region"),
        (
            "boxes.geo",
            format!("{low},{}", low.replace("low", "again")),
            "belongs to both",
        ),
        (
            "boxes.geo",
            format!(
                r#"{{"name":"off","select":{{"by":"plane","axis":"y","at_m":5}}}},{everything}"#
            ),
            "region off selects no surface",
        ),
        (
            "boxes.geo",
            format!(
                r#"{{"name":"shared","select":{{"by":"plane","axis":"x","at_m":1}}}},{everything}"#
            ),
            "region shared selects no surface",
        ),
        ("apart.geo", everything.to_string(), "2 disconnected bodies"),
    ] {
        let job = MeshJob::new(request(geometry, &boundaries), root.path()).unwrap();
        let error = run(&docker, &job).unwrap_err();
        assert!(
            matches!(&error, SolveError::InvalidMesh(message) if message.contains(reason)),
            "{reason}: {error}"
        );
    }
}

#[test]
fn a_volume_that_is_not_a_straight_sweep_is_refused() {
    let Some(docker) = gmsh() else {
        return;
    };
    let mut request = MeshJob::read(&fixtures().join("pipe-swept.json"))
        .unwrap()
        .request()
        .clone();
    request.sweep.as_mut().unwrap().to = "wall".into();
    let error = run(&docker, &MeshJob::new(request, &fixtures()).unwrap()).unwrap_err();
    assert!(
        matches!(&error, SolveError::InvalidMesh(message) if message.contains("does not reproduce it")),
        "{error}"
    );
}

#[test]
fn a_sweep_without_layers_needs_a_density_to_set_them() {
    let mut request = MeshJob::read(&fixtures().join("pipe-swept.json"))
        .unwrap()
        .request()
        .clone();
    request.sweep.as_mut().unwrap().layers = None;
    assert!(MeshJob::new(request.clone(), &fixtures()).is_ok());
    request.edges_per_turn = None;
    let error = MeshJob::new(request, &fixtures()).unwrap_err();
    assert!(error.to_string().contains("edges_per_turn"), "{error}");
}

fn swept_faces_and_layers(docker: &Docker, solid: &str, ends: [&str; 3]) -> [usize; 2] {
    let root = tempfile::tempdir().unwrap();
    let [inlet, outlet, wall] = ends;
    fs::write(
        root.path().join("part.geo"),
        format!(
            "SetFactory(\"OpenCASCADE\");\n{solid}\nPhysical Surface(\"inlet\") = {{{inlet}}};\nPhysical Surface(\"outlet\") = {{{outlet}}};\nPhysical Surface(\"wall\") = {{{wall}}};\nPhysical Volume(\"fluid\") = {{1}};\n"
        ),
    )
    .unwrap();
    let request: MeshRequest = serde_json::from_value(serde_json::json!({
        "version": 1, "geometry": "part.geo", "solver": "open_foam",
        "maximum_size_m": 0.5, "edges_per_turn": 20,
        "sweep": {"from": "inlet", "to": "outlet"}
    }))
    .unwrap();
    let result = run(docker, &MeshJob::new(request, root.path()).unwrap()).unwrap();
    let faces = result
        .mesh
        .regions()
        .into_iter()
        .find(|region| region.name == "inlet")
        .unwrap()
        .elements;
    [faces, result.mesh.cells().len() / faces]
}

#[test]
fn swept_sections_get_the_density_of_a_circle_with_their_hydraulic_diameter() {
    let Some(docker) = gmsh() else {
        return;
    };
    let box_ends = ["5", "6", "1, 2, 3, 4"];
    let faces_and_layers = |solid: &str, ends| swept_faces_and_layers(&docker, solid, ends);
    let circle = faces_and_layers("Cylinder(1) = {0, 0, 0, 0, 0, 5, 0.5};", ["3", "2", "1"]);
    let square = faces_and_layers("Box(1) = {0, 0, 0, 1, 1, 5};", box_ends);
    let flat = faces_and_layers("Box(1) = {0, 0, 0, 3, 0.6, 5};", box_ends);
    assert_eq!([circle[1], square[1], flat[1]], [4, 4, 4]);
    let edge = std::f64::consts::PI / 20.;
    let expected = |area: f64| area / (3_f64.sqrt() / 4. * edge.powi(2));
    for (faces, area) in [
        (circle[0], std::f64::consts::PI / 4.),
        (square[0], 1.),
        (flat[0], 1.8),
    ] {
        let ratio = faces as f64 / expected(area);
        assert!((0.9..1.5).contains(&ratio), "{faces} faces, ratio {ratio}");
    }
}

#[test]
fn cancellation_and_wall_time_stop_the_mesher_and_clean_up() {
    let Some(docker) = gmsh() else {
        return;
    };
    let mut request = MeshJob::read(&fixtures().join("pipe.json"))
        .unwrap()
        .request()
        .clone();
    request.maximum_size_m = 0.0003;
    let job = MeshJob::new(request, &fixtures()).unwrap();
    let staging = tempfile::tempdir().unwrap();
    let token = CancellationToken::default();
    let mut cancelled_at = None;
    let error = docker
        .mesh_with_progress(
            &job.stage().unwrap(),
            &job,
            staging.path(),
            SolveLimits::default(),
            &token,
            |_| {
                cancelled_at.get_or_insert_with(Instant::now);
                token.cancel();
            },
        )
        .unwrap_err();
    let stopped = cancelled_at
        .unwrap_or_else(|| panic!("no live progress before {error}"))
        .elapsed();
    println!("stopped {stopped:?} after cancellation");
    assert!(matches!(error, SolveError::Cancelled), "{error}");
    assert!(stopped < Duration::from_secs(5));
    assert_eq!(fs::read_dir(staging.path()).unwrap().count(), 0);

    let error = docker
        .mesh(
            &job.stage().unwrap(),
            &job,
            staging.path(),
            SolveLimits {
                wall_time: Duration::from_millis(1500),
                ..SolveLimits::default()
            },
            &CancellationToken::default(),
        )
        .unwrap_err();
    assert!(
        matches!(error, SolveError::WallTimeExceeded { .. }),
        "{error}"
    );
    assert_eq!(fs::read_dir(staging.path()).unwrap().count(), 0);
}

#[test]
fn requests_outside_the_contract_are_refused_before_launch() {
    let root = tempfile::tempdir().unwrap();
    let inside = root.path().join("inside");
    fs::create_dir(&inside).unwrap();
    fs::copy(fixtures().join("pipe.step"), root.path().join("pipe.step")).unwrap();
    fs::copy(fixtures().join("pipe.step"), inside.join("pipe.step")).unwrap();
    fs::write(inside.join("fake.step"), "Point(1) = {0,0,0};").unwrap();
    fs::write(inside.join("pipe.brep"), "x").unwrap();
    fs::write(inside.join("shell.geo"), "SystemCall \"id\";").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.path().join("pipe.step"), inside.join("link.step")).unwrap();
    let valid = serde_json::json!({
        "version": 1, "geometry": "pipe.step", "solver": "open_foam", "maximum_size_m": 0.001,
        "boundaries": [{"name": "wall", "select": {"by": "remaining"}}],
        "volumes": [{"name": "fluid", "select": {"by": "remaining"}}]
    });
    let read = |field: &str, value: serde_json::Value| {
        let mut changed = valid.clone();
        changed[field] = value;
        let path = inside.join("request.json");
        fs::write(&path, changed.to_string()).unwrap();
        MeshJob::read(&path)
    };
    assert!(read("version", 1.into()).is_ok());
    for (field, value) in [
        ("version", 2.into()),
        ("geometry", "../pipe.step".into()),
        (
            "geometry",
            root.path().join("pipe.step").to_str().unwrap().into(),
        ),
        #[cfg(unix)]
        ("geometry", "link.step".into()),
        ("geometry", "fake.step".into()),
        ("geometry", "pipe.brep".into()),
        ("geometry", "shell.geo".into()),
        ("solver", "gmsh".into()),
        ("maximum_size_m", 0.into()),
        ("selection_tolerance_m", (-1).into()),
        ("command", "id".into()),
        ("edges_per_turn", 5.into()),
        (
            "sweep",
            serde_json::json!({"from": "wall", "to": "wall", "layers": 4}),
        ),
        (
            "sweep",
            serde_json::json!({"from": "wall", "to": "outlet", "layers": 4}),
        ),
        ("volumes", serde_json::json!([])),
        (
            "volumes",
            serde_json::json!([{"name": "WALL", "select": {"by": "remaining"}}]),
        ),
        (
            "volumes",
            serde_json::json!([{"name": "a b", "select": {"by": "remaining"}}]),
        ),
        (
            "volumes",
            serde_json::json!([{"name": "a", "select": {"by": "plane", "axis": "x", "at_m": 0}}]),
        ),
        (
            "boundaries",
            serde_json::json!([{"name": "a", "select": {"by": "remaining"}}, {"name": "b", "select": {"by": "remaining"}}]),
        ),
        (
            "boundaries",
            serde_json::json!([{"name": "a", "select": {"by": "box", "minimum_m": [1, 0, 0], "maximum_m": [0, 1, 1]}}]),
        ),
    ] {
        let error = read(field, value.clone()).map(drop).unwrap_err();
        assert!(
            matches!(
                error,
                SolveError::InvalidMesh(_) | SolveError::Unsupported(_)
            ),
            "{field} {value}: {error}"
        );
    }
}

#[test]
fn stage_signature_follows_the_geometry_and_request() {
    let root = tempfile::tempdir().unwrap();
    let step = fs::read(fixtures().join("pipe.step")).unwrap();
    let request = MeshJob::read(&fixtures().join("pipe.json"))
        .unwrap()
        .request()
        .clone();
    let signature = |request: &MeshRequest, geometry: &[u8]| {
        fs::write(root.path().join("pipe.step"), geometry).unwrap();
        let stage = MeshJob::new(request.clone(), root.path())
            .unwrap()
            .stage()
            .unwrap();
        assert!(matches!(stage, StageOperation::Mesh(_)));
        stage.content_signature()
    };
    let original = signature(&request, &step);
    assert_eq!(original, signature(&request, &step));
    assert_ne!(original, signature(&request, &[&step[..], b"\n"].concat()));
    let mut finer = request.clone();
    finer.maximum_size_m /= 2.;
    assert_ne!(original, signature(&finer, &step));
}

const TWO_TETRAHEDRA: &str = "$MeshFormat\n2.2 0 8\n$EndMeshFormat\n$Nodes\n5\n3 0 0 0\n4 1 0 0\n5 0 1 0\n6 0 0 1\n9 1 1 1\n$EndNodes\n$Elements\n4\n1 2 2 1 1 3 5 4\n2 2 2 2 2 4 5 9\n3 4 2 1 1 3 4 5 6\n4 4 2 2 2 4 9 5 6\n$EndElements\n";

fn two_tetrahedra(text: &str) -> Result<VolumeMesh, SolveError> {
    let names = |names: [&str; 2]| names.map(String::from);
    msh::read(
        text,
        Element::Tetrahedron4,
        &names(["floor", "side"]),
        &names(["near", "far"]),
    )
}

#[test]
fn msh_read_back_keeps_region_names_on_element_faces() {
    let mesh = two_tetrahedra(TWO_TETRAHEDRA).unwrap();
    assert_eq!(mesh.points().len(), 5);
    assert_eq!(mesh.boundaries()[0].name, "floor");
    assert_eq!(mesh.boundaries()[0].faces, [CellFace(0, 0)]);
    assert_eq!(mesh.boundaries()[1].faces, [CellFace(1, 0)]);
    assert_eq!(mesh.volumes()[1].cells, [1]);
    assert_eq!(mesh.unassigned_faces().len(), 4);

    for (from, to) in [
        ("$Nodes\n5", "$Nodes\n99999999999"),
        ("3 0 0 0", "3 0 nan 0"),
        ("4 1 0 0", "3 1 0 0"),
        ("1 2 2 1 1 3 5 4", "1 2 2 7 1 3 5 4"),
        ("1 2 2 1 1 3 5 4", "1 2 2 0 1 3 5 4"),
        ("1 2 2 1 1 3 5 4", "1 2 9999999999 1 1 3 5 4"),
        ("1 2 2 1 1 3 5 4", "1 2 2 1 1 4 5 6"),
        ("1 2 2 1 1 3 5 4", "1 3 2 1 1 3 5 4 6"),
        ("4 4 2 2 2 4 9 5 6", "4 4 2 2 2 9 4 5 6"),
        ("4 4 2 2 2 4 9 5 6", "4 4 2 2 2 4 88 5 6"),
        ("$EndElements\n", ""),
    ] {
        assert!(
            two_tetrahedra(&TWO_TETRAHEDRA.replacen(from, to, 1)).is_err(),
            "{to}"
        );
    }
}

#[test]
fn exports_refuse_a_mesh_made_for_the_other_solver() {
    let root = tempfile::tempdir().unwrap();
    let mesh = two_tetrahedra(TWO_TETRAHEDRA).unwrap();
    assert!(matches!(
        write_calculix_mesh(&mesh, &root.path().join("mesh.inp")),
        Err(SolveError::Unsupported(_))
    ));
    assert!(matches!(
        write_poly_mesh(&mesh, &[], root.path()),
        Err(SolveError::InvalidMesh(message)) if message.contains("4 boundary faces")
    ));
}

#[test]
fn log_text_becomes_typed_progress_only() {
    let mut parser = ProgressParser::default();
    let events: Vec<_> = [
        "Info    : [ 10%] Meshing curve 1 (Line)",
        "Info    : Meshing 2D...\n",
        "Info    : [ 40%] Meshing surface 2 (Plane)\n",
        "Info    : Meshing 9D...",
        "Info    : 8104 nodes 45661 elements",
        "Warning : Meshing 3D...",
        "rm -rf /",
    ]
    .into_iter()
    .filter_map(|line| parser.line(line))
    .collect();
    assert_eq!(
        events,
        [
            MeshProgress::Dimension { dimension: 2 },
            MeshProgress::Percent {
                dimension: 2,
                percent: 40
            },
            MeshProgress::Generated {
                nodes: 8104,
                elements: 45661
            },
        ]
    );
}

const CUSP: &str = "SetFactory(\"OpenCASCADE\");\nPoint(1) = {0, 0, 0};\nPoint(2) = {1, 0, 0};\nPoint(3) = {1, 1, 0};\nPoint(4) = {0, 1, 0};\nLine(1) = {1, 2};\nLine(2) = {2, 3};\nCircle(3) = {3, 4, 1};\nCurve Loop(1) = {1, 2, 3};\nPlane Surface(1) = {1};\nExtrude {0, 0, 0.3} { Surface{1}; }\n";

#[test]
fn an_arc_that_touches_a_line_gets_straight_edges_and_says_so() {
    let Some(docker) = gmsh() else { return };
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("cusp.geo"), CUSP).unwrap();
    let request = serde_json::from_str(
        r#"{"version":1,"geometry":"cusp.geo","solver":"calculix","maximum_size_m":0.15,
            "boundaries":[],"volumes":[{"name":"part","select":{"by":"remaining"}}],
            "edges_per_turn":24}"#,
    )
    .unwrap();
    let mut job = MeshJob::new(request, root.path()).unwrap();
    job.solid_quality = Some([0.05, 50.]);
    let straight = run(&docker, &job).unwrap().straight_edges.unwrap();
    let sagitta = 1. - 7.5_f64.to_radians().cos();
    assert!(straight.edges > 0);
    assert!(straight.largest_move_m > 0. && straight.largest_move_m <= sagitta * 1.01);
}

const TINY_CHAMFER: &str = "SetFactory(\"OpenCASCADE\");\nPoint(1) = {0, 0, 0};\nPoint(2) = {1, 0, 0};\nPoint(3) = {1, 0.9995, 0};\nPoint(4) = {0.9995, 1, 0};\nPoint(5) = {0, 1, 0};\nLine(1) = {1, 2};\nLine(2) = {2, 3};\nLine(3) = {3, 4};\nLine(4) = {4, 5};\nLine(5) = {5, 1};\nCurve Loop(1) = {1, 2, 3, 4, 5};\nPlane Surface(1) = {1};\nExtrude {0, 0, 0.3} { Surface{1}; }\n";

#[test]
fn needle_cells_beside_a_tiny_face_are_repaired_and_named_faces_stay() {
    let Some(docker) = gmsh() else { return };
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("chamfer.geo"), TINY_CHAMFER).unwrap();
    let request = serde_json::from_str(
        r#"{"version":1,"geometry":"chamfer.geo","solver":"calculix","maximum_size_m":0.15,
            "boundaries":[{"name":"top","select":{"by":"plane","axis":"z","at_m":0.3}}],
            "volumes":[{"name":"part","select":{"by":"remaining"}}],"edges_per_turn":24}"#,
    )
    .unwrap();
    let mut job = MeshJob::new(request, root.path()).unwrap();
    job.solid_quality = Some([0.05, 50.]);
    job.size_floor_m = Some(0.1);
    let mesh = run(&docker, &job).unwrap();
    let repaired = mesh.repaired_cells.unwrap();
    assert!(
        repaired.largest_move_m <= 3e-3 * 2.09_f64.sqrt(),
        "{repaired:?}"
    );
    let MeshQuality::Calculix(quality) = mesh.quality else {
        panic!("{:?}", mesh.quality)
    };
    assert!(quality.minimum_scaled_jacobian >= 0.05, "{quality:?}");
    let top = measure(&mesh.mesh, "top");
    assert!(
        (top - 1.).abs() <= 4. * repaired.largest_move_m + 1e-6,
        "{top} {repaired:?}"
    );
}

const BOX_WITH_A_CAVITY: &str = "SetFactory(\"OpenCASCADE\");\nBox(1) = {0, 0, 0, 1, 1, 1};\nCylinder(2) = {0.5, 0.5, 0.2, 0, 0, 0.6, 0.3};\nBooleanDifference(3) = { Volume{1}; Delete; }{ Volume{2}; Delete; };\n";

#[test]
fn a_surface_that_is_too_fine_gets_fewer_cells_and_keeps_the_volume() {
    let Some(docker) = gmsh() else { return };
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("cavity.geo"), BOX_WITH_A_CAVITY).unwrap();
    let request = serde_json::from_str(
        r#"{"version":1,"geometry":"cavity.geo","solver":"calculix","maximum_size_m":0.05,
            "boundaries":[],"volumes":[{"name":"part","select":{"by":"remaining"}}],
            "edges_per_turn":24}"#,
    )
    .unwrap();
    let mut job = MeshJob::new(request, root.path()).unwrap();
    job.solid_quality = Some([0.05, 50.]);
    job.size_floor_m = Some(0.02);
    let planned = run(&docker, &job).unwrap().mesh.cells().len();
    job.aimed_cells = Some(8_000);
    let fitted = run(&docker, &job).unwrap().mesh;
    let cells = fitted.cells().len();
    assert!(cells < planned, "{cells} {planned}");
    let exact = 1. - std::f64::consts::PI * 0.3_f64.powi(2) * 0.6;
    let volume = measure(&fitted, "part");
    assert!((volume / exact - 1.).abs() < 0.02, "{volume} {exact}");
}

const SPOTFACE: &str = "SetFactory(\"OpenCASCADE\");\nBox(1) = {-0.03, -0.03, 0, 0.06, 0.06, 0.0135};\nCylinder(2) = {0, 0, 0, 0, 0, 0.0135, 0.0044};\nCylinder(3) = {0, 0, 0.0133, 0, 0, 0.0002, 0.0072};\nBooleanDifference(4) = { Volume{1}; Delete; }{ Volume{2,3}; Delete; };\n";

#[test]
fn a_step_far_smaller_than_the_elements_gets_small_elements_around_it() {
    let Some(docker) = gmsh() else { return };
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("spotface.geo"), SPOTFACE).unwrap();
    let request = serde_json::from_str(
        r#"{"version":1,"geometry":"spotface.geo","solver":"calculix","maximum_size_m":0.0147,
            "boundaries":[{"name":"seat","select":{"by":"plane","axis":"z","at_m":0.0133}}],
            "volumes":[{"name":"part","select":{"by":"remaining"}}]}"#,
    )
    .unwrap();
    let job = MeshJob::new(request, root.path()).unwrap();
    let mesh = run(&docker, &job).unwrap();
    assert!(mesh.quality.failures(mesh.mesh.element()).is_empty());
    let least_edges_per_turn = 12.;
    let circle = |radius: f64| std::f64::consts::PI * radius.powi(2);
    let polygon = |radius: f64| {
        least_edges_per_turn / 2.
            * radius.powi(2)
            * (std::f64::consts::TAU / least_edges_per_turn).sin()
    };
    let seat = measure(&mesh.mesh, "seat");
    assert!(seat >= polygon(0.0072) - circle(0.0044), "{seat}");
    assert!(seat <= circle(0.0072) - polygon(0.0044), "{seat}");
    let cells = mesh.mesh.cells().len();
    assert!(cells < 20_000, "{cells}");
}

fn drilled_plate(root: &Path, hole: &str) -> MeshJob {
    fs::write(
        root.join("drilled.geo"),
        format!("SetFactory(\"OpenCASCADE\");\nBox(1) = {{-0.015, -0.015, 0, 0.03, 0.03, 0.01}};\n{hole}\nBooleanDifference(9) = {{ Volume{{1}}; Delete; }}{{ Volume{{2,3}}; Delete; }};\n"),
    )
    .unwrap();
    let request = serde_json::from_str(
        r#"{"version":1,"geometry":"drilled.geo","solver":"calculix","maximum_size_m":0.0072,
            "boundaries":[],"volumes":[{"name":"part","select":{"by":"remaining"}}]}"#,
    )
    .unwrap();
    MeshJob::new(request, root).unwrap()
}

#[test]
fn a_blind_hole_with_a_cone_at_its_bottom_meets_the_limits_of_a_solver() {
    let Some(docker) = gmsh() else { return };
    let root = tempfile::tempdir().unwrap();
    let hole = "Cylinder(2) = {0, 0, 0.004, 0, 0, 0.006, 0.00125};\nCone(3) = {0, 0, 0.004, 0, 0, -0.00072, 0.00125, 0};";
    let mesh = run(&docker, &drilled_plate(root.path(), hole)).unwrap();
    assert!(mesh.quality.failures(mesh.mesh.element()).is_empty());
}

#[test]
fn a_step_too_narrow_for_the_elements_is_refused_with_its_width() {
    let Some(docker) = gmsh() else { return };
    let root = tempfile::tempdir().unwrap();
    let hole = "Cylinder(2) = {0, 0, 0, 0, 0, 0.005, 0.005};\nCylinder(3) = {0, 0, 0.005, 0, 0, 0.005, 0.00496};";
    let refused = run(&docker, &drilled_plate(root.path(), hole))
        .unwrap_err()
        .to_string();
    assert!(refused.contains("0.04 mm wide"), "{refused}");
}

const PLATE_WITH_HOLES: &str = "SetFactory(\"OpenCASCADE\");\nBox(1) = {0, 0, 0, 4, 2, 0.4};\nCylinder(2) = {1, 1, 0, 0, 0, 0.4, 0.3};\nCylinder(3) = {3, 1, 0, 0, 0, 0.4, 0.3};\nBooleanDifference(4) = { Volume{1}; Delete; }{ Volume{2,3}; Delete; };\n";

fn plate_job(root: &Path, more: &str) -> MeshJob {
    fs::write(root.join("plate.geo"), PLATE_WITH_HOLES).unwrap();
    let request = serde_json::from_str(&format!(
        r#"{{"version":1,"geometry":"plate.geo","solver":"calculix","maximum_size_m":0.5,
            "boundaries":[],"volumes":[{{"name":"part","select":{{"by":"remaining"}}}}],
            "edges_per_turn":8{more}}}"#,
    ))
    .unwrap();
    MeshJob::new(request, root).unwrap()
}

#[test]
fn a_coarse_plate_with_holes_meets_the_limits_of_a_solver() {
    let Some(docker) = gmsh() else { return };
    let root = tempfile::tempdir().unwrap();
    let mesh = run(&docker, &plate_job(root.path(), "")).unwrap();
    assert!(mesh.quality.failures(mesh.mesh.element()).is_empty());
    let points = mesh.mesh.points();
    for cell in mesh.mesh.cells() {
        let at = |index: usize| points[cell[index] as usize];
        for (index, [a, b]) in crate::tetmesh::EDGES.into_iter().enumerate() {
            let middle = std::array::from_fn(|axis| (at(a)[axis] + at(b)[axis]) / 2.);
            let away = crate::geometry::norm(crate::geometry::subtract(at(index + 4), middle));
            let length = crate::geometry::norm(crate::geometry::subtract(at(a), at(b)));
            assert!(away <= crate::tetmesh::MID_NODE_OFFSET * length);
        }
    }
}

#[test]
fn a_refined_place_makes_small_cells_there_and_keeps_the_others() {
    let Some(docker) = gmsh() else { return };
    let root = tempfile::tempdir().unwrap();
    let even = run(&docker, &plate_job(root.path(), "")).unwrap();
    let refined = run(
        &docker,
        &plate_job(
            root.path(),
            r#","refined_places":[{"at_m":[1.3,1.0,0.2],"reach_m":0.2,"size_m":0.06}]"#,
        ),
    )
    .unwrap();
    assert!(refined.quality.failures(refined.mesh.element()).is_empty());
    let median_edge = |mesh: &MeshResult, near: [f64; 3], reach: f64| {
        let points = mesh.mesh.points();
        let mut lengths = Vec::new();
        for cell in mesh.mesh.cells() {
            for [a, b] in crate::tetmesh::EDGES {
                let [a, b] = [a, b].map(|corner| points[cell[corner] as usize]);
                let middle = std::array::from_fn(|axis| (a[axis] + b[axis]) / 2.);
                if crate::geometry::norm(crate::geometry::subtract(middle, near)) < reach {
                    lengths.push(crate::geometry::norm(crate::geometry::subtract(a, b)));
                }
            }
        }
        lengths.sort_by(f64::total_cmp);
        lengths[lengths.len() / 2]
    };
    let at_place = [&even, &refined].map(|mesh| median_edge(mesh, [1.3, 1., 0.2], 0.3));
    let far_away = [&even, &refined].map(|mesh| median_edge(mesh, [4., 0., 0.], 0.6));
    assert!(at_place[1] < 1.5 * 0.06, "{at_place:?}");
    assert!(at_place[1] < 0.7 * at_place[0], "{at_place:?}");
    assert!(far_away[1] > 0.7 * far_away[0], "{far_away:?}");
}

#[test]
fn a_smaller_spacing_also_shrinks_the_cells_on_round_faces() {
    let root = tempfile::tempdir().unwrap();
    let finer = plate_job(root.path(), "").with_spacing(0.25).unwrap();
    assert_eq!(finer.request().edges_per_turn, Some(16));
}

#[test]
fn a_refined_place_must_have_a_size_that_fits() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("plate.geo"), PLATE_WITH_HOLES).unwrap();
    for size in ["0", "-1", "0.6"] {
        let request = serde_json::from_str(&format!(
            r#"{{"version":1,"geometry":"plate.geo","solver":"calculix","maximum_size_m":0.5,
                "boundaries":[],"volumes":[{{"name":"part","select":{{"by":"remaining"}}}}],
                "refined_places":[{{"at_m":[0,0,0],"reach_m":0.1,"size_m":{size}}}]}}"#,
        ))
        .unwrap();
        assert!(matches!(
            MeshJob::new(request, root.path()),
            Err(SolveError::InvalidMesh(_))
        ));
    }
}

#[test]
fn a_missing_runtime_reports_gmsh_unavailable() {
    let root = tempfile::tempdir().unwrap();
    let docker = Docker::new(root.path().join("absent"), root.path().join("socket"));
    let token = CancellationToken::default();
    let job = MeshJob::read(&fixtures().join("pipe.json")).unwrap();
    assert!(matches!(
        docker.discover_gmsh(&token),
        Err(SolveError::Unavailable(_))
    ));
    assert!(matches!(
        docker.mesh(
            &job.stage().unwrap(),
            &job,
            root.path(),
            SolveLimits::default(),
            &token
        ),
        Err(SolveError::Unavailable(_))
    ));
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn container_exit_reasons_are_typed() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir().unwrap();
    let executable = root.path().join("docker");
    let socket = root.path().join("socket");
    fs::write(&socket, []).unwrap();
    let job = MeshJob::read(&fixtures().join("pipe.json")).unwrap();
    let outcome = |start: &str| {
        fs::write(
            &executable,
            format!(
                "#!/bin/sh\nshift 4\ncase \"$1\" in\nimage) echo {} ;;\nstart) {start} ;;\nesac\n",
                crate::docker::native_platform()
            ),
        )
        .unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        Docker::new(executable.clone(), socket.clone())
            .mesh(
                &job.stage().unwrap(),
                &job,
                root.path(),
                SolveLimits::default(),
                &CancellationToken::default(),
            )
            .unwrap_err()
    };
    let wrong_version = outcome("exit 78");
    assert!(
        matches!(&wrong_version, SolveError::Unsupported(message) if message.contains("4.15.2")),
        "{wrong_version}"
    );
    let refused = outcome("echo '*ERROR region tip selects no surface'; exit 65");
    assert!(
        matches!(&refused, SolveError::InvalidMesh(message) if message == "region tip selects no surface"),
        "{refused}"
    );
    let out_of_memory = outcome("echo 'isogaze_container_peak_bytes 268435456'; exit 137");
    assert!(
        matches!(&out_of_memory, SolveError::Budget(message) if message.starts_with("container memory")),
        "{out_of_memory}"
    );
    let failed = outcome("echo '*ERROR gmsh: broken shell'; exit 1");
    assert!(
        matches!(&failed, SolveError::Failed(message) if message.contains("broken shell")),
        "{failed}"
    );
}

#[test]
fn wall_spacing_changes_the_swept_section_and_cache_key() {
    let job = MeshJob::read(&fixtures().join("pipe-swept.json")).unwrap();
    let signature = job.stage().unwrap();
    let wall = job.request().maximum_size_m / 8.;
    let layered = job.with_wall_spacing(wall).unwrap();
    assert_ne!(signature, layered.stage().unwrap());
    let Some(docker) = gmsh_and(Solver::OpenFoam) else {
        return;
    };
    let result = run(&docker, &layered).unwrap();
    assert_eq!(result.mesh.element(), Element::Wedge6);
    let nearest = result
        .mesh
        .points()
        .iter()
        .map(|p| 0.005 - p[1].hypot(p[2]))
        .filter(|&d| d > 1e-8)
        .fold(f64::INFINITY, f64::min);
    assert!(
        nearest <= 1.5 * wall,
        "nearest interior node {nearest}, requested {wall}"
    );
}
