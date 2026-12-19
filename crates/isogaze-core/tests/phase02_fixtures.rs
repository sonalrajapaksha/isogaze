use isogaze_core::{Association, Dataset, VtkDtype, vtk_xml::parse_vtu_ascii};

const F_MESH: &str = include_str!("../../../fixtures/phase-02/f-mesh.vtu");
const F_CUBE: &str = include_str!("../../../fixtures/phase-02/f-cube.vtu");

#[test]
fn f_mesh_preserves_connectivity_associations_dtypes_and_tuple_shapes() {
    let data = parse_vtu_ascii(F_MESH, 1).unwrap();
    assert_eq!(data.points.len(), 6);
    assert_eq!(data.cells.types.as_ref(), &[9, 5, 10]);
    assert_eq!(data.cells.offsets.as_ref(), &[4, 7, 11]);
    assert_eq!(
        data.cells.connectivity.as_ref(),
        &[0, 1, 2, 3, 1, 5, 2, 0, 1, 3, 4]
    );

    let bounds = bounds(&data);
    assert_eq!(bounds, [[0.0, 3.0], [0.0, 1.0], [0.0, 1.5]]);
    let expected = [
        (Association::Point, "pressure", VtkDtype::Float64, 1, 6),
        (Association::Point, "velocity", VtkDtype::Float32, 3, 6),
        (Association::Point, "node_id", VtkDtype::UInt64, 1, 6),
        (Association::Point, "boundary_tag", VtkDtype::UInt16, 1, 6),
        (Association::Cell, "material_id", VtkDtype::Int32, 1, 3),
        (Association::Cell, "region_flag", VtkDtype::UInt8, 1, 3),
        (Association::Cell, "heat_flux", VtkDtype::Int16, 2, 3),
        (Association::Cell, "stress_sym", VtkDtype::Float64, 6, 3),
    ];
    for (association, name, dtype, components, tuples) in expected {
        let field = data
            .field(association, name)
            .unwrap_or_else(|| panic!("missing field {name}"));
        assert_eq!(field.values.dtype(), dtype, "{name}");
        assert_eq!(field.components, components, "{name}");
        assert_eq!(field.values.len() / field.components, tuples, "{name}");
    }
    let node_id = data.field(Association::Point, "node_id").unwrap();
    assert_eq!(node_id.values.value_f64(0), Some(5_000_000_001.0));
    let pressure = data.field(Association::Point, "pressure").unwrap();
    assert_eq!(pressure.values.value_f64(0), Some(100.0));
    assert_eq!(pressure.values.value_f64(5), Some(104.5));
}

#[test]
fn f_cube_matches_independent_geometry_and_linear_pressure_references() {
    let data = parse_vtu_ascii(F_CUBE, 9).unwrap();
    assert_eq!(data.schema_version, 1);
    assert_eq!(data.source_generation, 9);
    assert_eq!(data.cells.types.as_ref(), &[12]);
    assert_eq!(bounds(&data), [[0.0, 1.0], [0.0, 1.0], [0.0, 1.0]]);

    let volume = cube_volume(&data);
    assert!((volume - 1.0).abs() <= 1e-14);
    let area = cube_surface_area(&data);
    assert!((area - 6.0).abs() <= 1e-14);

    let point_pressure = data.field(Association::Point, "pressure").unwrap();
    let vertex_values: Vec<_> = (0..data.points.len())
        .map(|index| point_pressure.values.value_f64(index).unwrap())
        .collect();
    let center_probe = trilinear_hex(&vertex_values, [0.5, 0.5, 0.5]);
    assert!((center_probe - 135.0).abs() <= 1e-14);
    let cell_pressure = data.field(Association::Cell, "pressure").unwrap();
    assert!((cell_pressure.values.value_f64(0).unwrap() - center_probe).abs() <= 1e-14);
    assert!((center_probe * volume - 135.0).abs() <= 1e-12);
}

fn bounds(data: &Dataset) -> [[f64; 2]; 3] {
    let first = data.points[0];
    let mut result = [
        [first[0], first[0]],
        [first[1], first[1]],
        [first[2], first[2]],
    ];
    for point in data.points.iter().skip(1) {
        for axis in 0..3 {
            result[axis][0] = result[axis][0].min(point[axis]);
            result[axis][1] = result[axis][1].max(point[axis]);
        }
    }
    result
}

fn cube_volume(data: &Dataset) -> f64 {
    let ids = [
        [0, 1, 2, 6],
        [0, 2, 3, 6],
        [0, 3, 7, 6],
        [0, 7, 4, 6],
        [0, 4, 5, 6],
        [0, 5, 1, 6],
    ];
    ids.iter()
        .map(|tet| {
            let a = data.points[tet[0]];
            let b = sub(data.points[tet[1]], a);
            let c = sub(data.points[tet[2]], a);
            let d = sub(data.points[tet[3]], a);
            dot(cross(b, c), d).abs() / 6.0
        })
        .sum()
}

fn cube_surface_area(data: &Dataset) -> f64 {
    let faces = [
        [0, 3, 2, 1],
        [4, 5, 6, 7],
        [0, 1, 5, 4],
        [3, 7, 6, 2],
        [0, 4, 7, 3],
        [1, 2, 6, 5],
    ];
    faces
        .iter()
        .map(|face| {
            let origin = data.points[face[0]];
            let a = sub(data.points[face[1]], origin);
            let b = sub(data.points[face[2]], origin);
            let c = sub(data.points[face[3]], origin);
            norm(cross(a, b)) / 2.0 + norm(cross(b, c)) / 2.0
        })
        .sum()
}

fn trilinear_hex(values: &[f64], point: [f64; 3]) -> f64 {
    const WEIGHTS: [[f64; 3]; 8] = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
        [1.0, 1.0, 1.0],
        [0.0, 1.0, 1.0],
    ];
    values
        .iter()
        .zip(WEIGHTS)
        .map(|(value, [x, y, z])| {
            value
                * if x == 0.0 { 1.0 - point[0] } else { point[0] }
                * if y == 0.0 { 1.0 - point[1] } else { point[1] }
                * if z == 0.0 { 1.0 - point[2] } else { point[2] }
        })
        .sum()
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}
