pub(crate) type Vector = [f64; 3];

pub(crate) const COORDINATE_ROUNDING: f64 = 1e-5;

pub(crate) fn add(a: Vector, b: Vector) -> Vector {
    std::array::from_fn(|axis| a[axis] + b[axis])
}

pub(crate) fn subtract(a: Vector, b: Vector) -> Vector {
    std::array::from_fn(|axis| a[axis] - b[axis])
}

pub(crate) fn scale(a: Vector, factor: f64) -> Vector {
    a.map(|value| value * factor)
}

pub(crate) fn cross([ax, ay, az]: Vector, [bx, by, bz]: Vector) -> Vector {
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}

pub(crate) fn dot([ax, ay, az]: Vector, [bx, by, bz]: Vector) -> f64 {
    ax * bx + ay * by + az * bz
}

pub(crate) fn norm([x, y, z]: Vector) -> f64 {
    x.hypot(y).hypot(z)
}

pub(crate) fn unit(a: Vector) -> Option<Vector> {
    let length = norm(a);
    (length.is_finite() && length > 0.).then(|| scale(a, 1. / length))
}

pub(crate) fn bounds(points: &[Vector]) -> Option<(Vector, Vector)> {
    let first = *points.first()?;
    Some(points.iter().fold((first, first), |(low, high), point| {
        (
            std::array::from_fn(|axis| low[axis].min(point[axis])),
            std::array::from_fn(|axis| high[axis].max(point[axis])),
        )
    }))
}

pub(crate) fn midpoint(a: Vector, b: Vector) -> Vector {
    scale(add(a, b), 0.5)
}

pub(crate) fn centroid(points: impl Iterator<Item = Vector>) -> Option<Vector> {
    let (sum, count) = points.fold(([0.; 3], 0_u32), |(sum, count), point| {
        (add(sum, point), count + 1)
    });
    (count > 0).then(|| scale(sum, 1. / f64::from(count)))
}

pub(crate) fn polygon_area_and_centre(points: &[Vector]) -> (Vector, Vector) {
    let hub = centroid(points.iter().copied()).unwrap_or_default();
    let mut area = [0.; 3];
    let mut weighted = [0.; 3];
    let mut magnitude = 0.;
    for (index, &point) in points.iter().enumerate() {
        let next = points[(index + 1) % points.len()];
        let part = scale(cross(subtract(point, hub), subtract(next, hub)), 0.5);
        let size = norm(part);
        area = add(area, part);
        weighted = add(weighted, scale(add(add(point, next), hub), size / 3.));
        magnitude += size;
    }
    let centre = if magnitude > 0. {
        scale(weighted, 1. / magnitude)
    } else {
        hub
    };
    (area, centre)
}
