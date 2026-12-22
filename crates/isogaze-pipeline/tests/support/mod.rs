#![allow(dead_code)]

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    f64::consts::TAU,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

type Point = [f64; 3];

pub struct Tets {
    pub points: Vec<Point>,
    pub cells: Vec<[usize; 4]>,
}

const FACES: [[usize; 3]; 4] = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [0, 3, 2]];
const EDGES: [[usize; 2]; 6] = [[0, 1], [1, 2], [0, 2], [0, 3], [1, 3], [2, 3]];
const DECK_FACES: [[usize; 3]; 4] = [[0, 1, 2], [0, 3, 1], [1, 3, 2], [2, 3, 0]];

fn subtract(a: Point, b: Point) -> Point {
    std::array::from_fn(|axis| a[axis] - b[axis])
}

pub fn signed_volume(points: [Point; 4]) -> f64 {
    let [a, b, c] = [1, 2, 3].map(|corner| subtract(points[corner], points[0]));
    (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
        + a[2] * (b[0] * c[1] - b[1] * c[0]))
        / 6.
}

fn extrude(section: &[[f64; 2]], triangles: &[[usize; 3]], length: f64, layers: usize) -> Tets {
    let points: Vec<Point> = (0..=layers)
        .flat_map(|layer| {
            let x = length * layer as f64 / layers as f64;
            section.iter().map(move |[y, z]| [x, *y, *z])
        })
        .collect();
    let mut cells = Vec::new();
    for layer in 0..layers {
        for triangle in triangles {
            let mut sorted = *triangle;
            sorted.sort_unstable();
            let [a, b, c] = sorted.map(|node| node + layer * section.len());
            let [d, e, f] = [a, b, c].map(|node| node + section.len());
            for mut cell in [[a, b, c, f], [a, b, e, f], [a, d, e, f]] {
                if signed_volume(cell.map(|node| points[node])) < 0. {
                    cell.swap(0, 1);
                }
                cells.push(cell);
            }
        }
    }
    Tets { points, cells }
}

pub fn pipe(radius: f64, length: f64, rings: usize, layers: usize) -> Tets {
    let mut section = vec![[0., 0.]];
    let mut triangles = Vec::new();
    let start = |ring: usize| {
        if ring == 0 {
            0
        } else {
            1 + 3 * ring * (ring - 1)
        }
    };
    let node = |ring: usize, index: usize| start(ring) + index % (6 * ring).max(1);
    for ring in 1..=rings {
        for index in 0..6 * ring {
            let angle = TAU * index as f64 / (6 * ring) as f64;
            let r = radius * ring as f64 / rings as f64;
            section.push([r * angle.cos(), r * angle.sin()]);
        }
        for sextant in 0..6 {
            for step in 0..ring {
                let outer = sextant * ring + step;
                let inner = sextant * (ring - 1) + step;
                triangles.push([
                    node(ring, outer),
                    node(ring, outer + 1),
                    node(ring - 1, inner),
                ]);
                if step + 1 < ring {
                    triangles.push([
                        node(ring, outer + 1),
                        node(ring - 1, inner + 1),
                        node(ring - 1, inner),
                    ]);
                }
            }
        }
    }
    extrude(&section, &triangles, length, layers)
}

pub fn prisms(mesh: &Tets) -> Vec<[usize; 6]> {
    mesh.cells
        .chunks_exact(3)
        .map(|cells| {
            let nodes: BTreeSet<_> = cells.iter().flatten().copied().collect();
            let nodes: Vec<_> = nodes.into_iter().collect();
            let [a, b, c, d, e, f] = nodes.try_into().unwrap();
            if signed_volume([a, b, c, d].map(|node| mesh.points[node])) > 0. {
                [a, c, b, d, f, e]
            } else {
                [a, b, c, d, e, f]
            }
        })
        .collect()
}

pub fn beam(length: f64, width: f64, height: f64, across: usize, layers: usize) -> Tets {
    let mut section = Vec::new();
    let mut triangles = Vec::new();
    let row = across + 1;
    for j in 0..=across {
        for k in 0..=across {
            section.push([
                width * (j as f64 / across as f64 - 0.5),
                height * (k as f64 / across as f64 - 0.5),
            ]);
        }
    }
    for j in 0..across {
        for k in 0..across {
            let a = j * row + k;
            triangles.push([a, a + row, a + row + 1]);
            triangles.push([a, a + row + 1, a + 1]);
        }
    }
    extrude(&section, &triangles, length, layers)
}

pub fn annulus(
    inner: f64,
    outer: f64,
    length: f64,
    around: usize,
    through: usize,
    layers: usize,
) -> Tets {
    let mut section = Vec::new();
    let mut triangles = Vec::new();
    for step in 0..around {
        let angle = TAU * step as f64 / around as f64;
        for ring in 0..=through {
            let radius = inner + (outer - inner) * ring as f64 / through as f64;
            section.push([radius * angle.cos(), radius * angle.sin()]);
        }
        for ring in 0..through {
            let near = step * (through + 1) + ring;
            let far = (step + 1) % around * (through + 1) + ring;
            triangles.push([near, near + 1, far + 1]);
            triangles.push([near, far + 1, far]);
        }
    }
    extrude(&section, &triangles, length, layers)
}

pub fn end_or_side(length: f64) -> impl Fn([Point; 3]) -> usize {
    move |corners| {
        let at = |x: f64| {
            corners
                .iter()
                .all(|point| (point[0] - x).abs() < 1e-9 * length)
        };
        if at(0.) {
            0
        } else if at(length) {
            1
        } else {
            2
        }
    }
}

fn header(class: &str, object: &str) -> String {
    format!(
        "/* generated fixture */\nFoamFile\n{{\n    version 2.0;\n    format ascii;\n    arch \"LSB;label=32;scalar=64\";\n    class {class};\n    location \"constant/polyMesh\";\n    object {object};\n}}\n// * * * //\n"
    )
}

fn labels(values: impl ExactSizeIterator<Item = usize>) -> String {
    let mut text = format!("{}\n(\n", values.len());
    for value in values {
        writeln!(text, "{value}").unwrap();
    }
    text + ")\n"
}

pub fn write_poly_mesh(
    mesh: &Tets,
    directory: &Path,
    patches: [&str; 3],
    zone: &str,
    classify: impl Fn([Point; 3]) -> usize,
) -> PathBuf {
    let mut sides = BTreeMap::<[usize; 3], Vec<(usize, [usize; 3])>>::new();
    for (index, cell) in mesh.cells.iter().enumerate() {
        for face in FACES {
            let face = face.map(|corner| cell[corner]);
            let mut key = face;
            key.sort_unstable();
            sides.entry(key).or_default().push((index, face));
        }
    }
    let mut internal = Vec::new();
    let mut boundary: [Vec<(usize, [usize; 3])>; 3] = Default::default();
    for uses in sides.values() {
        match uses.as_slice() {
            [(owner, face), (neighbour, _)] => internal.push((*owner, *neighbour, *face)),
            [(owner, face)] => {
                boundary[classify(face.map(|node| mesh.points[node]))].push((*owner, *face));
            }
            _ => panic!("a face has more than two cells"),
        }
    }
    internal.sort_unstable();
    let faces: Vec<_> = internal
        .iter()
        .map(|(_, _, face)| *face)
        .chain(boundary.iter().flatten().map(|(_, face)| *face))
        .collect();
    let owners: Vec<_> = internal
        .iter()
        .map(|(owner, _, _)| *owner)
        .chain(boundary.iter().flatten().map(|(owner, _)| *owner))
        .collect();

    let root = directory.join("polyMesh");
    fs::create_dir(&root).unwrap();
    let save = |file: &str, class: &str, body: String| {
        fs::write(root.join(file), header(class, file) + &body).unwrap();
    };
    let mut body = format!("{}\n(\n", mesh.points.len());
    for [x, y, z] in &mesh.points {
        writeln!(body, "({x} {y} {z})").unwrap();
    }
    save("points", "vectorField", body + ")\n");
    let mut body = format!("{}\n(\n", faces.len());
    for [a, b, c] in &faces {
        writeln!(body, "3({a} {b} {c})").unwrap();
    }
    save("faces", "faceList", body + ")\n");
    save("owner", "labelList", labels(owners.into_iter()));
    save(
        "neighbour",
        "labelList",
        labels(internal.iter().map(|(_, neighbour, _)| *neighbour)),
    );
    let mut body = "3\n(\n".to_owned();
    let mut first = internal.len();
    for (name, faces) in patches.iter().zip(&boundary) {
        writeln!(
            body,
            "    {name}\n    {{\n        type patch;\n        nFaces {};\n        startFace {first};\n    }}",
            faces.len()
        )
        .unwrap();
        first += faces.len();
    }
    save("boundary", "polyBoundaryMesh", body + ")\n");
    save(
        "cellZones",
        "regIOobject",
        format!(
            "1\n(\n{zone}\n{{\n    type cellZone;\n    cellLabels List<label>\n{};\n}}\n)\n",
            labels(0..mesh.cells.len()).trim_end()
        ),
    );
    root
}

pub fn write_deck_mesh(
    mesh: &Tets,
    file: &Path,
    surfaces: [&str; 3],
    volume: &str,
    classify: impl Fn([Point; 3]) -> usize,
) {
    let mut points = mesh.points.clone();
    let mut middles = HashMap::new();
    let mut uses = HashMap::<[usize; 3], usize>::new();
    let mut deck_elements = String::new();
    for (index, cell) in mesh.cells.iter().enumerate() {
        write!(deck_elements, "{}", 1001 + index).unwrap();
        for node in cell {
            write!(deck_elements, ",{}", node + 1).unwrap();
        }
        for [a, b] in EDGES.map(|edge| edge.map(|corner| cell[corner])) {
            let middle = *middles.entry((a.min(b), a.max(b))).or_insert_with(|| {
                points.push(std::array::from_fn(|axis| {
                    (points[a][axis] + points[b][axis]) / 2.
                }));
                points.len()
            });
            write!(deck_elements, ",{middle}").unwrap();
        }
        deck_elements.push('\n');
        for face in DECK_FACES {
            let mut key = face.map(|corner| cell[corner]);
            key.sort_unstable();
            *uses.entry(key).or_default() += 1;
        }
    }
    let mut deck = "** generated fixture\n*NODE\n".to_owned();
    for (index, [x, y, z]) in points.iter().enumerate() {
        writeln!(deck, "{}, {x}, {y}, {z}", index + 1).unwrap();
    }
    writeln!(deck, "*ELEMENT, TYPE=C3D10, ELSET={volume}").unwrap();
    deck.push_str(&deck_elements);
    for (wanted, name) in surfaces.iter().enumerate() {
        writeln!(deck, "*SURFACE, NAME={name}, TYPE=ELEMENT").unwrap();
        for (index, cell) in mesh.cells.iter().enumerate() {
            for (number, face) in DECK_FACES.iter().enumerate() {
                let corners = face.map(|corner| cell[corner]);
                let mut key = corners;
                key.sort_unstable();
                if uses[&key] == 1 && classify(corners.map(|node| mesh.points[node])) == wanted {
                    writeln!(deck, "{}, S{}", 1001 + index, number + 1).unwrap();
                }
            }
        }
    }
    fs::write(file, deck).unwrap();
}

pub fn template_pipe_mesh(directory: &Path) -> PathBuf {
    write_poly_mesh(
        &pipe(0.005, 0.03, 6, 36),
        directory,
        ["inlet", "outlet", "wall"],
        "fluid",
        end_or_side(0.03),
    )
}

pub fn template_beam_mesh(directory: &Path) -> PathBuf {
    let file = directory.join("beam-mesh.inp");
    write_deck_mesh(
        &beam(1., 0.04, 0.04, 2, 40),
        &file,
        ["root", "tip", "sides"],
        "beam",
        end_or_side(1.),
    );
    file
}
