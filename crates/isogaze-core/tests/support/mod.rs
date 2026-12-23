#![allow(dead_code)]

use isogaze_core::{Association, CellBlock, Dataset, Field, NumericBuffer};

pub const KINDS: [u8; 4] = [10, 12, 13, 14];
pub const SIZES: [f64; 3] = [1e-6, 1.0, 1e3];

pub type Shear = fn([f64; 3]) -> [f64; 3];

pub fn straight(point: [f64; 3]) -> [f64; 3] {
    point
}

pub fn skewed([x, y, z]: [f64; 3]) -> [f64; 3] {
    [x + 0.4 * y + 0.2 * z, y + 0.3 * z, z - 0.1 * x]
}

pub fn linear([x, y, z]: [f64; 3]) -> f64 {
    3.0 + 10.0 * x - 4.0 * y + 7.0 * z
}

pub fn grid(kind: u8, across: usize, size: f64, shape: Shear) -> Dataset {
    let side = across + 1;
    let id = |x: usize, y: usize, z: usize| (x + side * (y + side * z)) as u64;
    let mut points = Vec::new();
    for z in 0..side {
        for y in 0..side {
            for x in 0..side {
                points.push([x, y, z].map(|part| part as f64 / across as f64));
            }
        }
    }
    let mut cells: Vec<Vec<u64>> = Vec::new();
    for z in 0..across {
        for y in 0..across {
            for x in 0..across {
                let c = [
                    id(x, y, z),
                    id(x + 1, y, z),
                    id(x + 1, y + 1, z),
                    id(x, y + 1, z),
                    id(x, y, z + 1),
                    id(x + 1, y, z + 1),
                    id(x + 1, y + 1, z + 1),
                    id(x, y + 1, z + 1),
                ];
                let pick =
                    |indices: &[usize]| -> Vec<u64> { indices.iter().map(|&i| c[i]).collect() };
                match kind {
                    10 => cells.extend(
                        [
                            [0, 1, 2, 6],
                            [0, 2, 3, 6],
                            [0, 3, 7, 6],
                            [0, 7, 4, 6],
                            [0, 4, 5, 6],
                            [0, 5, 1, 6],
                        ]
                        .map(|corners| pick(&corners)),
                    ),
                    12 => cells.push(pick(&[0, 1, 2, 3, 4, 5, 6, 7])),
                    13 => cells.extend([[0, 1, 2, 4, 5, 6], [0, 2, 3, 4, 6, 7]].map(|w| pick(&w))),
                    _ => {
                        let center = points.len() as u64;
                        points.push([x, y, z].map(|part| (part as f64 + 0.5) / across as f64));
                        for base in [
                            [0, 1, 2, 3],
                            [4, 7, 6, 5],
                            [0, 4, 5, 1],
                            [1, 5, 6, 2],
                            [2, 6, 7, 3],
                            [3, 7, 4, 0],
                        ] {
                            let mut pyramid = pick(&base);
                            pyramid.push(center);
                            cells.push(pyramid);
                        }
                    }
                }
            }
        }
    }
    let points = points
        .into_iter()
        .map(|point| shape(point).map(|part| part * size))
        .collect();
    let cells: Vec<(u8, Vec<u64>)> = cells.into_iter().map(|cell| (kind, cell)).collect();
    dataset(points, &cells, size)
}

pub fn dataset(points: Vec<[f64; 3]>, cells: &[(u8, Vec<u64>)], size: f64) -> Dataset {
    let scaled = |point: &[f64; 3]| point.map(|part| part / size);
    let mut end = 0;
    let block = CellBlock {
        types: cells.iter().map(|(kind, _)| *kind).collect(),
        offsets: cells
            .iter()
            .map(|(_, corners)| {
                end += corners.len() as u64;
                end
            })
            .collect(),
        connectivity: cells
            .iter()
            .flat_map(|(_, corners)| corners.iter().copied())
            .collect(),
    };
    let speed: Vec<f64> = points.iter().map(|point| linear(scaled(point))).collect();
    let flow: Vec<f64> = points.iter().flat_map(scaled).collect();
    let number: Vec<i32> = (0..cells.len() as i32).collect();
    let field = |name: &str, association, components, values| Field {
        name: name.into(),
        association,
        components,
        values,
    };
    Dataset::new(
        1,
        points,
        block,
        vec![
            field(
                "speed",
                Association::Point,
                1,
                NumericBuffer::F64(speed.into()),
            ),
            field(
                "place",
                Association::Point,
                3,
                NumericBuffer::F64(flow.into()),
            ),
            field(
                "number",
                Association::Cell,
                1,
                NumericBuffer::I32(number.into()),
            ),
        ],
    )
    .unwrap()
}

pub fn corners(dataset: &Dataset, cell: usize) -> Vec<[f64; 3]> {
    let start = if cell == 0 {
        0
    } else {
        dataset.cells.offsets[cell - 1] as usize
    };
    dataset.cells.connectivity[start..dataset.cells.offsets[cell] as usize]
        .iter()
        .map(|&id| dataset.points[id as usize])
        .collect()
}

pub fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

pub fn length(dataset: &Dataset) -> f64 {
    (0..dataset.cells.types.len())
        .map(|cell| {
            corners(dataset, cell)
                .windows(2)
                .map(|ends| norm(sub(ends[1], ends[0])))
                .sum::<f64>()
        })
        .sum()
}

pub fn area(dataset: &Dataset) -> f64 {
    (0..dataset.cells.types.len())
        .map(|cell| {
            let ring = corners(dataset, cell);
            (2..ring.len())
                .map(|last| {
                    0.5 * norm(cross(
                        sub(ring[last - 1], ring[0]),
                        sub(ring[last], ring[0]),
                    ))
                })
                .sum::<f64>()
        })
        .sum()
}

pub fn assert_close(actual: f64, expected: f64, what: &str) {
    let scale = expected.abs().max(f64::MIN_POSITIVE);
    assert!(
        (actual - expected).abs() <= 1e-9 * scale,
        "{what}: {actual} is not {expected}"
    );
}

pub fn assert_linear_fields(dataset: &Dataset, size: f64) {
    let speed = dataset.field(Association::Point, "speed").unwrap();
    let place = dataset.field(Association::Point, "place").unwrap();
    for (index, point) in dataset.points.iter().enumerate() {
        let point = point.map(|part| part / size);
        assert!((speed.values.value_f64(index).unwrap() - linear(point)).abs() < 1e-8);
        for (axis, part) in point.into_iter().enumerate() {
            assert!((place.values.value_f64(3 * index + axis).unwrap() - part).abs() < 1e-9);
        }
    }
}
