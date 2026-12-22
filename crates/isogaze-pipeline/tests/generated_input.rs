mod support;

use isogaze_pipeline::{CaseDocument, CaseError, PreparedCase, SolveError, Template};
use std::{collections::BTreeMap, fs, path::Path};

const NAMES: [&str; 3] = ["inlet", "outlet", "wall"];

fn prepare(document: &str, mesh: &Path) -> Result<PreparedCase, SolveError> {
    PreparedCase::new(CaseDocument::parse(document.as_bytes())?, Some(mesh))
}

fn refusal(document: &str, mesh: &Path) -> CaseError {
    match prepare(document, mesh).unwrap_err() {
        SolveError::Case(error) => error,
        error => panic!("{error}"),
    }
}

fn small_pipe(root: &Path) -> std::path::PathBuf {
    support::write_poly_mesh(
        &support::pipe(0.005, 0.03, 3, 6),
        root,
        NAMES,
        "fluid",
        support::end_or_side(0.03),
    )
}

fn small_beam(file: &Path, mesh: &support::Tets) {
    support::write_deck_mesh(
        mesh,
        file,
        ["root", "tip", "sides"],
        "beam",
        support::end_or_side(1.),
    );
}

fn deck_block<'a>(deck: &'a str, card: &str) -> Vec<&'a str> {
    deck.lines()
        .skip_while(|line| *line != card)
        .skip(1)
        .take_while(|line| !line.starts_with('*'))
        .collect()
}

fn numbers(line: &str) -> Vec<f64> {
    line.split(',')
        .map(|value| value.parse().unwrap())
        .collect()
}

#[test]
fn quadratic_faces_receive_consistent_nodal_loads() {
    let root = tempfile::tempdir().unwrap();
    let mesh = root.path().join("mesh.inp");
    small_beam(&mesh, &support::beam(1., 0.04, 0.04, 3, 30));
    let case = prepare(Template::LinearCantilever.document(), &mesh).unwrap();
    let output = root.path().join("input");
    case.write_input(&output).unwrap();
    let deck = fs::read_to_string(output.join("beam.inp")).unwrap();

    let nodes: BTreeMap<u64, [f64; 3]> = deck_block(&deck, "*NODE")
        .into_iter()
        .map(|line| {
            let row = numbers(line);
            (row[0] as u64, [row[1], row[2], row[3]])
        })
        .collect();
    let grid = 0.04 / 3.;
    let on_grid = |value: f64| {
        let cell = (value + 0.02) / grid;
        (cell - cell.round()).abs() < 1e-6
    };
    let (mut total, mut moment, mut corners, mut middles) = (0., [0.; 2], 0, 0);
    for line in deck_block(&deck, "*CLOAD") {
        let row = numbers(line);
        assert_eq!(row[1], 3.);
        let [x, y, z] = nodes[&(row[0] as u64)];
        assert!((x - 1.).abs() < 1e-9);
        total += row[2];
        moment[0] += y * row[2];
        moment[1] += z * row[2];
        if on_grid(y) && on_grid(z) {
            corners += 1;
            assert!(row[2].abs() < 1e-9, "corner load {}", row[2]);
        } else {
            middles += 1;
            assert!(row[2] < -1.8, "mid-side load {}", row[2]);
        }
    }
    assert_eq!(middles, 33);
    assert!(corners <= 16);
    assert!((total + 100.).abs() < 1e-8, "{total}");
    assert!(moment.iter().all(|value| value.abs() < 1e-9), "{moment:?}");
    for card in [
        "*MATERIAL,",
        "*BOUNDARY",
        "*STATIC,SOLVER=SPOOLES",
        "*NODE FILE",
    ] {
        assert!(deck.contains(card), "{card}");
    }
    assert_eq!(
        deck_block(&deck, "*BOUNDARY"),
        ["root,1,1", "root,2,2", "root,3,3"]
    );
}

#[test]
fn openfoam_input_takes_patch_types_and_profile_from_the_case() {
    let root = tempfile::tempdir().unwrap();
    let case = prepare(Template::LaminarPipe.document(), &small_pipe(root.path())).unwrap();
    let output = root.path().join("input");
    case.write_input(&output).unwrap();
    let read = |file: &str| fs::read_to_string(output.join(file)).unwrap();

    let boundary = read("constant/polyMesh/boundary");
    assert!(boundary.contains("wall { type wall;"));
    assert!(boundary.contains("inlet { type patch;"));
    assert!(!output.join("system/blockMeshDict").exists());
    let velocity = read("0/U");
    assert!(velocity.contains("wall { type noSlip; }"));
    let speeds: Vec<f64> = velocity
        .lines()
        .skip_while(|line| !line.contains("nonuniform"))
        .skip(2)
        .map_while(|line| line.strip_prefix('(')?.split(' ').next()?.parse().ok())
        .collect();
    let quadrangles = 3 * 54;
    assert_eq!(speeds.len(), quadrangles);
    let mean = speeds.iter().sum::<f64>() / quadrangles as f64;
    let peak = speeds.iter().copied().fold(0., f64::max);
    assert!(speeds.iter().all(|speed| *speed > 0.));
    assert!((1.6..2.2).contains(&(peak / mean)), "{peak} {mean}");
    assert!(read("0/p").contains("outlet { type fixedValue; value uniform 0e0; }"));
    assert!(read("system/fvSolution").contains("nNonOrthogonalCorrectors 1;"));
    let schemes = read("system/fvSchemes");
    assert!(schemes.contains("gradSchemes { default pointCellsLeastSquares; }"));
    assert!(schemes.contains("interpolationSchemes { default skewCorrected linear; }"));

    let error = case.write_input(&output).unwrap_err();
    assert!(matches!(error, SolveError::Io(_)), "{error}");
}

#[test]
fn mesh_text_cannot_carry_solver_directives() {
    let root = tempfile::tempdir().unwrap();
    let mesh = small_pipe(root.path());
    let document = Template::LaminarPipe.document();
    let edit = |file: &str, from: &str, to: &str| {
        let path = mesh.join(file);
        let original = fs::read_to_string(&path).unwrap();
        let changed = original.replacen(from, to, 1);
        assert_ne!(original, changed);
        fs::write(&path, changed).unwrap();
        let error = refusal(document, &mesh);
        fs::write(&path, original).unwrap();
        error
    };
    for (file, from, to) in [
        (
            "boundary",
            "type patch;",
            "#include \"/etc/passwd\" type patch;",
        ),
        ("boundary", "type patch;", "type $kind;"),
        ("points", "version 2.0;", "version #calc \"system(1)\";"),
        ("points", "(0 0 0)", "(0 0 nan)"),
        ("owner", "class labelList;", "class dictionary;"),
        ("cellZones", "0\n", ""),
        ("faces", "3(", "4("),
    ] {
        let error = edit(file, from, to);
        assert!(
            matches!(&error, CaseError::InvalidMesh { file: named, .. } if named == file),
            "{file}: {error}"
        );
    }
    assert!(matches!(
        edit("boundary", "    inlet\n", "    in.*let\n"),
        CaseError::InvalidRegionName { .. }
    ));
    assert_eq!(
        edit("boundary", "    inlet\n", "    entry\n"),
        CaseError::UnknownRegion {
            region: "inlet".into()
        }
    );

    let deck = root.path().join("mesh.inp");
    small_beam(&deck, &support::beam(1., 0.04, 0.04, 1, 10));
    let clean = fs::read_to_string(&deck).unwrap();
    let document = Template::LinearCantilever.document();
    prepare(document, &deck).unwrap();
    for (from, to, detail) in [
        (
            "*NODE\n",
            "*INCLUDE, INPUT=/etc/passwd\n*NODE\n",
            "not a mesh card",
        ),
        ("*NODE\n", "*NODE, FREQUENCY=1\n", "does not accept"),
        ("TYPE=C3D10", "TYPE=C3D4", "not C3D10"),
        ("\n2, ", "\n2002, ", "node 2 is not defined"),
        ("1001, S", "1001, S9", "unknown tetrahedron face"),
    ] {
        let changed = clean.replacen(from, to, 1);
        assert_ne!(clean, changed);
        fs::write(&deck, changed).unwrap();
        let error = refusal(document, &deck);
        assert!(error.to_string().contains(detail), "{detail}: {error}");
    }
}

#[test]
fn gmsh_node_order_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let mesh = root.path().join("mesh.inp");
    small_beam(&mesh, &support::beam(1., 0.04, 0.04, 1, 10));
    let mut elements = false;
    let swapped: String = fs::read_to_string(&mesh)
        .unwrap()
        .lines()
        .map(|line| {
            if line.starts_with('*') {
                elements = line.starts_with("*ELEMENT");
            } else if elements {
                let mut nodes: Vec<_> = line.split(',').collect();
                nodes.swap(9, 10);
                return nodes.join(",") + "\n";
            }
            line.to_owned() + "\n"
        })
        .collect();
    fs::write(&mesh, swapped).unwrap();
    let error = refusal(Template::LinearCantilever.document(), &mesh);
    assert!(error.to_string().contains("CalculiX order"), "{error}");
}

#[test]
fn an_unsupported_second_body_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let mesh = root.path().join("mesh.inp");
    let mut bodies = support::beam(1., 0.04, 0.04, 1, 10);
    let first = bodies.points.len();
    let second = support::beam(0.5, 0.04, 0.04, 1, 5);
    bodies
        .points
        .extend(second.points.iter().map(|[x, y, z]| [x + 0.2, y + 1., *z]));
    bodies.cells.extend(
        second
            .cells
            .iter()
            .map(|cell| cell.map(|node| node + first)),
    );
    small_beam(&mesh, &bodies);
    let error = refusal(Template::LinearCantilever.document(), &mesh);
    assert!(
        matches!(&error, CaseError::UnderConstrained { detail } if detail.contains("0 of 6")),
        "{error}"
    );
}

#[test]
fn a_reference_that_does_not_describe_the_mesh_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let pipe = small_pipe(root.path());
    let beam = root.path().join("mesh.inp");
    small_beam(&beam, &support::beam(1., 0.04, 0.02, 1, 20));
    let pipe_case = Template::LaminarPipe.document();
    let beam_case = Template::LinearCantilever.document();
    let matching = beam_case.replace("\"height_m\": 0.04", "\"height_m\": 0.02");
    prepare(&matching, &beam).unwrap();
    let rotated = matching.replace("[0.0, 0.0, -100.0]", "[0.0, -100.0, 0.0]");
    let axial = matching.replace("[0.0, 0.0, -100.0]", "[100.0, 0.0, 0.0]");
    for (document, mesh, expected) in [
        (
            pipe_case.replace("\"length_m\": 0.03", "\"length_m\": 30"),
            &pipe,
            "reference.length_m",
        ),
        (
            pipe_case.replace("\"radius_m\": 0.005", "\"radius_m\": 0.01"),
            &pipe,
            "reference.radius_m",
        ),
        (
            pipe_case.replace("\"radius_m\": 0.005", "\"radius_m\": 0.00478"),
            &pipe,
            "reference.radius_m",
        ),
        (
            pipe_case.replace("\"radius_m\": 0.005", "\"radius_m\": 0.00525"),
            &pipe,
            "reference.radius_m",
        ),
        (
            pipe_case.replace("\"length_m\": 0.03", "\"length_m\": 0.0301"),
            &pipe,
            "reference.length_m",
        ),
        (
            matching.replace("\"length_m\": 1.0", "\"length_m\": 1.005"),
            &beam,
            "reference.length_m",
        ),
        (beam_case.to_owned(), &beam, "reference.height_m"),
        (rotated, &beam, "reference.height_m"),
        (axial, &beam, "reference.formula"),
    ] {
        let error = refusal(&document, mesh);
        assert!(
            matches!(&error, CaseError::InconsistentReference { field, .. } if *field == expected),
            "{expected}: {error}"
        );
    }
}

#[test]
fn the_stage_signature_follows_the_mesh() {
    let root = tempfile::tempdir().unwrap();
    let mesh = small_pipe(root.path());
    let document = Template::LaminarPipe.document();
    let first = prepare(document, &mesh).unwrap().stage().unwrap();
    assert_eq!(first, prepare(document, &mesh).unwrap().stage().unwrap());
    let points = mesh.join("points");
    let moved = fs::read_to_string(&points).unwrap() + "\n// revised\n";
    fs::write(&points, moved).unwrap();
    assert_ne!(first, prepare(document, &mesh).unwrap().stage().unwrap());
}

#[test]
fn mesh_sets_are_expanded_and_checked_against_surfaces() {
    let root = tempfile::tempdir().unwrap();
    let mesh = root.path().join("mesh.inp");
    small_beam(&mesh, &support::beam(1., 0.04, 0.04, 1, 10));
    let document = Template::LinearCantilever.document();
    let written = |name: &str| {
        let output = root.path().join(name);
        prepare(document, &mesh)
            .unwrap()
            .write_input(&output)
            .unwrap();
        fs::read_to_string(output.join("beam.inp")).unwrap()
    };
    let direct = written("direct");
    let ranged = fs::read_to_string(&mesh)
        .unwrap()
        .replacen(", ELSET=beam", "", 1)
        + "*ELSET, ELSET=beam, GENERATE\n1001, 1060\n";
    fs::write(&mesh, &ranged).unwrap();
    assert_eq!(direct, written("ranged"));

    for (cards, detail) in [
        ("*NSET, NSET=root\n1, 2\n", "does not match the nodes"),
        (
            "*ELSET, ELSET=core\n1001\n",
            "in volume regions beam and core",
        ),
        (
            "*ELSET, ELSET=core, GENERATE\n1060, 18446744073709551615\n",
            "set member 1061 is not defined",
        ),
        (
            "*SURFACE, NAME=other, TYPE=ELEMENT\n1001, S1\n1001, S2\n1001, S3\n1001, S4\n",
            "face",
        ),
    ] {
        fs::write(&mesh, format!("{ranged}{cards}")).unwrap();
        let error = refusal(document, &mesh);
        assert!(error.to_string().contains(detail), "{detail}: {error}");
    }
}
