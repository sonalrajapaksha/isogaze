mod support;

use isogaze_pipeline::{CaseDocument, CaseError, PreparedCase, SolveError, Template};
use std::{collections::BTreeMap, fs, path::Path};

const NAMES: [&str; 3] = ["inlet", "outlet", "wall"];

fn prepare(document: &str, mesh: &Path) -> Result<PreparedCase, SolveError> {
    PreparedCase::new(
        CaseDocument::parse(document.as_bytes())?,
        Some(mesh),
        &Default::default(),
    )
}

fn refusal(document: &str, mesh: &Path) -> CaseError {
    match prepare(document, mesh) {
        Err(SolveError::Case(error)) => error,
        Err(error) => panic!("{error}"),
        Ok(_) => panic!("the mesh was accepted"),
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

fn beam_with_a_tetrahedron(corners: [[f64; 3]; 4]) -> support::Tets {
    let mut mesh = support::beam(1., 0.04, 0.04, 1, 25);
    let mut cell = corners.map(|corner| {
        let shared = mesh.points.iter().position(|point| {
            point
                .iter()
                .zip(corner)
                .all(|(at, wanted)| (at - wanted).abs() < 1e-9)
        });
        shared.unwrap_or_else(|| {
            mesh.points.push(corner);
            mesh.points.len() - 1
        })
    });
    if support::signed_volume(cell.map(|node| mesh.points[node])) < 0. {
        cell.swap(0, 1);
    }
    mesh.cells.push(cell);
    mesh
}

#[test]
fn a_body_that_can_swing_on_a_shared_node_or_edge_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let mesh = root.path().join("mesh.inp");
    let hinge = [0.48, 0.02, 0.02];
    for (second, held) in [
        ([0.52, 0.025, 0.02], "3 of 6"),
        ([0.52, 0.02, 0.02], "5 of 6"),
    ] {
        let far = [[0.5, 0.048, 0.], [0.5, 0.048, 0.04]];
        let hinged = beam_with_a_tetrahedron([hinge, second, far[0], far[1]]);
        small_beam(&mesh, &hinged);
        let error = refusal(Template::LinearCantilever.document(), &mesh);
        assert!(
            matches!(&error, CaseError::UnderConstrained { detail } if detail.contains(held)),
            "{error}"
        );
    }
}

#[test]
fn a_body_tied_by_three_shared_nodes_out_of_line_is_accepted() {
    let root = tempfile::tempdir().unwrap();
    let mesh = root.path().join("mesh.inp");
    let tied = beam_with_a_tetrahedron([
        [0.48, 0.02, -0.02],
        [0.48, 0.02, 0.02],
        [0.56, 0.02, 0.02],
        [0.5, 0.07, 0.],
    ]);
    small_beam(&mesh, &tied);
    prepare(Template::LinearCantilever.document(), &mesh).unwrap();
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
            "more than 8388608 entries",
        ),
        (
            "*ELSET, ELSET=core, GENERATE\n1060, 1061\n",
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

fn write_box(root: &Path, faces: &str, owner: &str, zones: &str) {
    for (file, class, body) in [
        (
            "points",
            "vectorField",
            "8((0 0 0)(4 0 0)(4 1 0)(0 1 0)(0 0 1)(4 0 1)(4 1 1)(0 1 1))",
        ),
        ("faces", "faceList", faces),
        ("owner", "labelList", owner),
        ("neighbour", "labelList", "0()"),
        (
            "boundary",
            "polyBoundaryMesh",
            "3(inlet { nFaces 1; startFace 0; } outlet { nFaces 1; startFace 1; } wall { nFaces 4; startFace 2; })",
        ),
        ("cellZones", "regIOobject", zones),
    ] {
        fs::write(
            root.join(file),
            format!("FoamFile {{ format ascii; class {class}; }}\n{body}\n"),
        )
        .unwrap();
    }
}

const BOX_FACES: &str = "6(4(3 0 4 7)4(1 2 6 5)4(0 3 2 1)4(4 5 6 7)4(0 1 5 4)4(2 3 7 6))";
const BOX_ZONE: &str = "1(fluid { cellLabels List<label> 1{0}; })";

#[test]
fn compact_lists_cannot_multiply_a_small_mesh_file() {
    let root = tempfile::tempdir().unwrap();
    let detail = |faces: &str, owner: &str, zones: &str| {
        write_box(root.path(), faces, owner, zones);
        refusal(Template::LaminarPipe.document(), root.path()).to_string()
    };
    let reference = detail(BOX_FACES, "6{0}", BOX_ZONE);
    assert!(reference.contains("Reynolds number"), "{reference}");

    for faces in ["4{4{0}}", "6(4{0}4{1}4{2}4{3}4{4}4{5})"] {
        let error = detail(faces, "6{0}", BOX_ZONE);
        assert!(error.contains("faces: repeated entries"), "{error}");
    }
    let zones: String = ["a", "b", "c"]
        .map(|name| format!("{name} {{ cellLabels List<label> 4000000{{0}}; }}"))
        .concat();
    let error = detail(BOX_FACES, "6{0}", &format!("3({zones})"));
    assert!(error.contains("more than 8388608 entries"), "{error}");
}

#[test]
fn generated_sets_share_one_entry_budget() {
    let root = tempfile::tempdir().unwrap();
    let mesh = root.path().join("mesh.inp");
    small_beam(&mesh, &support::beam(1., 0.04, 0.04, 1, 10));
    let clean = fs::read_to_string(&mesh).unwrap();
    let document = Template::LinearCantilever.document();
    let cards = "*NSET, NSET=all, GENERATE\n1, 100\n";
    fs::write(&mesh, clean.clone() + cards + &"1, 100\n".repeat(9)).unwrap();
    prepare(document, &mesh).unwrap();
    for lines in [
        "1, 100\n".repeat(90_000),
        "1, 18446744073709551615\n".into(),
        "1, 18446744073709551615, 9\n".into(),
    ] {
        fs::write(&mesh, clean.clone() + cards + &lines).unwrap();
        let error = refusal(document, &mesh);
        assert!(
            error.to_string().contains("more than 8388608 entries"),
            "{error}"
        );
    }
}

#[test]
fn a_face_with_many_points_is_checked_in_linear_time() {
    let root = tempfile::tempdir().unwrap();
    let count = 200_000;
    let points: String = (0..count).map(|x| format!("({x} 0 0)")).collect();
    let labels: String = (0..count).map(|point| format!("{point} ")).collect();
    let face = format!("1({count}({labels}))");
    write_box(root.path(), &face, "1{0}", BOX_ZONE);
    fs::write(
        root.path().join("points"),
        format!("FoamFile {{ format ascii; class vectorField; }}\n{count}({points})\n"),
    )
    .unwrap();
    let started = std::time::Instant::now();
    let error = refusal(Template::LaminarPipe.document(), root.path());
    assert!(error.to_string().contains("boundary"), "{error}");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn repeated_elements_and_faces_used_three_times_are_refused() {
    let root = tempfile::tempdir().unwrap();
    let mesh = root.path().join("mesh.inp");
    let document = Template::LinearCantilever.document();
    let clean = || support::beam(1., 0.04, 0.04, 1, 10);
    small_beam(&mesh, &clean());
    prepare(document, &mesh).unwrap();

    let mut repeated = clean();
    repeated.cells.push(repeated.cells[0]);
    small_beam(&mesh, &repeated);
    let error = refusal(document, &mesh).to_string();
    assert!(
        error.contains("element 1061 repeats element 1001"),
        "{error}"
    );

    let mut crowded = clean();
    let [a, b, c, d] = crowded.cells[0];
    let shared = [[a, b, c], [a, b, d], [a, c, d], [b, c, d]]
        .into_iter()
        .find(|face| {
            let holds = |cell: &&[usize; 4]| face.iter().all(|node| cell.contains(node));
            crowded.cells.iter().filter(holds).count() == 2
        })
        .unwrap();
    let far = crowded.points.len() - 1;
    let mut cell = [shared[0], shared[1], shared[2], far];
    if support::signed_volume(cell.map(|node| crowded.points[node])) < 0. {
        cell.swap(0, 1);
    }
    crowded.cells.push(cell);
    small_beam(&mesh, &crowded);
    let error = refusal(document, &mesh).to_string();
    assert!(
        error.contains("is used by more than two elements"),
        "{error}"
    );
}
