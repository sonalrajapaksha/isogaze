use std::fmt;

use crate::sketch::{Constraint, Curve, Operation, Sketch};

const CLOSE_MM: f64 = 1e-7;
const RANK: f64 = 1e-7;
const MOST_STEPS: usize = 100;
const MOST_POINTS: usize = 400;

#[derive(Debug, Clone, PartialEq)]
pub struct Solved {
    pub points_mm: Vec<[f64; 2]>,
    pub free_directions: usize,
    pub redundant: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SketchError {
    UnknownPoint { point: usize },
    NotFinite,
    TooLarge { points: usize },
    BadDistance { constraint: usize },
    Conflict { constraint: usize },
    NoProfile,
    OpenProfile { point: usize },
    FlatArc { curve: usize },
    BadSize,
    CrossesAxis,
}

impl std::error::Error for SketchError {}

impl fmt::Display for SketchError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownPoint { point } => {
                write!(formatter, "The sketch uses point {point}, which it does not have.")
            }
            Self::NotFinite => formatter.write_str("The sketch holds a value that is not a number."),
            Self::TooLarge { points } => write!(
                formatter,
                "The sketch has {points} points. At most {MOST_POINTS} are supported."
            ),
            Self::BadDistance { constraint } => write!(
                formatter,
                "The distance in constraint {constraint} must be larger than zero."
            ),
            Self::Conflict { constraint } => write!(
                formatter,
                "The sketch is over-constrained. Constraint {constraint} contradicts the others. Remove it or change it."
            ),
            Self::NoProfile => {
                formatter.write_str("Draw a closed outline first. The sketch has no curves.")
            }
            Self::OpenProfile { point } => write!(
                formatter,
                "The outline is not closed at point {point}. Exactly two curves must meet there."
            ),
            Self::FlatArc { curve } => write!(
                formatter,
                "Curve {curve} is an arc whose three points lie on one line. Move its middle point."
            ),
            Self::BadSize => formatter.write_str(
                "The depth must be larger than zero, and an angle at most 360 degrees.",
            ),
            Self::CrossesAxis => formatter.write_str(
                "The outline crosses the vertical axis of the sketch. A revolved outline must stay on one side of it.",
            ),
        }
    }
}

pub fn solve(sketch: &Sketch) -> Result<Solved, SketchError> {
    check(sketch)?;
    let start = &sketch.points_mm;
    let all = &sketch.constraints;
    let Some(points) = settle(all, start, start.clone()) else {
        let constraint = (0..all.len())
            .find(|&last| settle(&all[..=last], start, start.clone()).is_none())
            .unwrap_or(all.len() - 1);
        return Err(SketchError::Conflict { constraint });
    };
    let mut basis = Vec::new();
    let redundant = all
        .iter()
        .enumerate()
        .filter(|(_, constraint)| !extend(&mut basis, rows(constraint, &points, start)))
        .map(|(index, _)| index)
        .collect();
    Ok(Solved {
        free_directions: 2 * points.len() - basis.len(),
        points_mm: points,
        redundant,
    })
}

pub fn check_profile(sketch: &Sketch) -> Result<(), SketchError> {
    check(sketch)?;
    if sketch.curves.is_empty() {
        return Err(SketchError::NoProfile);
    }
    let points = &sketch.points_mm;
    let mut meets = vec![0; points.len()];
    let same = |a: usize, b: usize| {
        (points[a][0] - points[b][0]).hypot(points[a][1] - points[b][1]) < 1e-6
    };
    for (index, curve) in sketch.curves.iter().enumerate() {
        let ends = match *curve {
            Curve::Line([a, b]) => [a, b],
            Curve::Arc([start, through, end]) => {
                let [a, b, c] = [start, through, end].map(|at| points[at]);
                let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
                if area.abs() < 1e-9 {
                    return Err(SketchError::FlatArc { curve: index });
                }
                [start, end]
            }
            Curve::Circle { .. } => continue,
        };
        for end in ends {
            for (point, count) in meets.iter_mut().enumerate() {
                *count += usize::from(same(point, end));
            }
        }
    }
    if let Some(point) = meets.iter().position(|&count| count != 0 && count != 2) {
        return Err(SketchError::OpenProfile { point });
    }
    match sketch.operation {
        Operation::ExtrudeMm(size) | Operation::CutMm(size) if size > 0. => Ok(()),
        Operation::RevolveDegrees(angle) if angle > 0. && angle <= 360. => {
            stays_on_one_side(sketch)
        }
        _ => Err(SketchError::BadSize),
    }
}

fn stays_on_one_side(sketch: &Sketch) -> Result<(), SketchError> {
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    let mut reach = |x: f64| {
        low = low.min(x);
        high = high.max(x);
    };
    for curve in &sketch.curves {
        match *curve {
            Curve::Line(ends) => ends.iter().for_each(|&at| reach(sketch.points_mm[at][0])),
            Curve::Arc(on) => {
                on.iter().for_each(|&at| reach(sketch.points_mm[at][0]));
                if let Some((centre, radius)) = circle_through(on.map(|at| sketch.points_mm[at])) {
                    for side in [-radius, radius] {
                        if arc_holds(
                            on.map(|at| sketch.points_mm[at]),
                            [centre[0] + side, centre[1]],
                        ) {
                            reach(centre[0] + side);
                        }
                    }
                }
            }
            Curve::Circle { center, radius_mm } => {
                reach(sketch.points_mm[center][0] - radius_mm);
                reach(sketch.points_mm[center][0] + radius_mm);
            }
        }
    }
    if low < -1e-6 && high > 1e-6 {
        return Err(SketchError::CrossesAxis);
    }
    Ok(())
}

pub fn circle_through([a, b, c]: [[f64; 2]; 3]) -> Option<([f64; 2], f64)> {
    let [bx, by] = [b[0] - a[0], b[1] - a[1]];
    let [cx, cy] = [c[0] - a[0], c[1] - a[1]];
    let twice = 2. * (bx * cy - by * cx);
    if twice.abs() < 1e-9 {
        return None;
    }
    let [bb, cc] = [bx * bx + by * by, cx * cx + cy * cy];
    let [x, y] = [(cy * bb - by * cc) / twice, (bx * cc - cx * bb) / twice];
    Some(([a[0] + x, a[1] + y], x.hypot(y)))
}

fn arc_holds([a, through, c]: [[f64; 2]; 3], point: [f64; 2]) -> bool {
    let side = |p: [f64; 2]| (c[0] - a[0]) * (p[1] - a[1]) - (c[1] - a[1]) * (p[0] - a[0]);
    side(through) * side(point) > 0.
}

fn check(sketch: &Sketch) -> Result<(), SketchError> {
    let count = sketch.points_mm.len();
    if count > MOST_POINTS {
        return Err(SketchError::TooLarge { points: count });
    }
    let radii = sketch.curves.iter().filter_map(|curve| match curve {
        Curve::Circle { radius_mm, .. } => Some(*radius_mm),
        _ => None,
    });
    if !sketch.points_mm.iter().flatten().all(|it| it.is_finite())
        || !radii.clone().all(f64::is_finite)
    {
        return Err(SketchError::NotFinite);
    }
    if radii.into_iter().any(|radius| radius <= 0.) {
        return Err(SketchError::BadSize);
    }
    let used = sketch
        .curves
        .iter()
        .flat_map(|curve| match *curve {
            Curve::Line(ends) => ends.to_vec(),
            Curve::Arc(points) => points.to_vec(),
            Curve::Circle { center, .. } => vec![center],
        })
        .chain(sketch.constraints.iter().flat_map(points_of));
    for point in used {
        if point >= count {
            return Err(SketchError::UnknownPoint { point });
        }
    }
    for (constraint, item) in sketch.constraints.iter().enumerate() {
        if let Constraint::Distance { mm, .. } = item
            && !(mm.is_finite() && *mm > 0.)
        {
            return Err(SketchError::BadDistance { constraint });
        }
    }
    Ok(())
}

pub fn points_of(constraint: &Constraint) -> Vec<usize> {
    match *constraint {
        Constraint::Fixed(point) => vec![point],
        Constraint::Horizontal(points)
        | Constraint::Vertical(points)
        | Constraint::Coincident(points)
        | Constraint::Distance { points, .. } => points.to_vec(),
    }
}

type Row = (Vec<f64>, f64);

fn rows(constraint: &Constraint, points: &[[f64; 2]], start: &[[f64; 2]]) -> Vec<Row> {
    let difference = |[a, b]: [usize; 2], axis: usize| {
        let mut row = vec![0.; 2 * points.len()];
        row[2 * a + axis] += 1.;
        row[2 * b + axis] -= 1.;
        (row, points[a][axis] - points[b][axis])
    };
    match *constraint {
        Constraint::Fixed(point) => [0, 1]
            .map(|axis| {
                let mut row = vec![0.; 2 * points.len()];
                row[2 * point + axis] = 1.;
                (row, points[point][axis] - start[point][axis])
            })
            .into(),
        Constraint::Horizontal(pair) => vec![difference(pair, 1)],
        Constraint::Vertical(pair) => vec![difference(pair, 0)],
        Constraint::Coincident(pair) => [0, 1].map(|axis| difference(pair, axis)).into(),
        Constraint::Distance { points: pair, mm } => {
            let [(across, x), (up, y)] = [0, 1].map(|axis| difference(pair, axis));
            let length = x.hypot(y);
            let [x_share, y_share] = if length > CLOSE_MM {
                [x / length, y / length]
            } else {
                [1., 0.]
            };
            let row = across
                .iter()
                .zip(&up)
                .map(|(x, y)| x * x_share + y * y_share)
                .collect();
            vec![(row, length - mm)]
        }
    }
}

fn settle(
    constraints: &[Constraint],
    start: &[[f64; 2]],
    mut points: Vec<[f64; 2]>,
) -> Option<Vec<[f64; 2]>> {
    for _ in 0..MOST_STEPS {
        let rows: Vec<Row> = constraints
            .iter()
            .flat_map(|constraint| rows(constraint, &points, start))
            .collect();
        if rows.iter().all(|(_, miss)| miss.abs() < CLOSE_MM) {
            return Some(points);
        }
        let mut independent: Vec<Row> = Vec::new();
        for (mut row, mut miss) in rows {
            for (other, other_miss) in &independent {
                let share = dot(&row, other);
                for (value, other) in row.iter_mut().zip(other) {
                    *value -= share * other;
                }
                miss -= share * other_miss;
            }
            let length = dot(&row, &row).sqrt();
            if length > RANK {
                row.iter_mut().for_each(|value| *value /= length);
                independent.push((row, miss / length));
            }
        }
        for (row, miss) in &independent {
            for (point, slope) in points.iter_mut().zip(row.chunks(2)) {
                point[0] -= miss * slope[0];
                point[1] -= miss * slope[1];
            }
        }
        if !points.iter().flatten().all(|value| value.is_finite()) {
            return None;
        }
    }
    None
}

fn extend(basis: &mut Vec<Vec<f64>>, rows: Vec<Row>) -> bool {
    let mut grew = false;
    for (mut row, _) in rows {
        for other in basis.iter() {
            let share = dot(&row, other);
            for (value, other) in row.iter_mut().zip(other) {
                *value -= share * other;
            }
        }
        let length = dot(&row, &row).sqrt();
        if length > RANK {
            row.iter_mut().for_each(|value| *value /= length);
            basis.push(row);
            grew = true;
        }
    }
    grew
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rectangle() -> Sketch {
        Sketch {
            plane: Default::default(),
            points_mm: vec![[0., 0.], [19., 1.], [21., 11.], [-1., 9.]],
            curves: vec![
                Curve::Line([0, 1]),
                Curve::Line([1, 2]),
                Curve::Line([2, 3]),
                Curve::Line([3, 0]),
            ],
            constraints: vec![
                Constraint::Fixed(0),
                Constraint::Horizontal([0, 1]),
                Constraint::Vertical([1, 2]),
                Constraint::Horizontal([2, 3]),
                Constraint::Vertical([3, 0]),
            ],
            operation: Operation::ExtrudeMm(5.),
        }
    }

    fn distance(points: [usize; 2], mm: f64) -> Constraint {
        Constraint::Distance { points, mm }
    }

    #[test]
    fn dimensions_take_away_the_free_directions_of_a_rectangle() {
        let mut sketch = rectangle();
        assert_eq!(solve(&sketch).unwrap().free_directions, 2);
        sketch.constraints.push(distance([0, 1], 40.));
        sketch.constraints.push(distance([1, 2], 25.));
        let solved = solve(&sketch).unwrap();
        assert_eq!(solved.free_directions, 0);
        assert!(solved.redundant.is_empty());
        for (found, wanted) in
            solved
                .points_mm
                .iter()
                .zip([[0., 0.], [40., 0.], [40., 25.], [0., 25.]])
        {
            assert!((found[0] - wanted[0]).abs() < 1e-6 && (found[1] - wanted[1]).abs() < 1e-6);
        }
    }

    #[test]
    fn a_repeated_dimension_is_redundant_and_a_different_one_conflicts() {
        let mut sketch = rectangle();
        sketch.constraints.push(distance([0, 1], 40.));
        sketch.constraints.push(distance([2, 3], 40.));
        assert_eq!(solve(&sketch).unwrap().redundant, [6]);
        sketch.constraints[6] = distance([2, 3], 41.);
        assert_eq!(solve(&sketch), Err(SketchError::Conflict { constraint: 6 }));
    }

    #[test]
    fn a_profile_must_be_closed_and_stay_on_one_side_of_the_axis() {
        let mut sketch = rectangle();
        assert_eq!(check_profile(&sketch), Ok(()));
        sketch.operation = Operation::RevolveDegrees(360.);
        assert_eq!(check_profile(&sketch), Err(SketchError::CrossesAxis));
        sketch.points_mm[3][0] = 0.;
        assert_eq!(check_profile(&sketch), Ok(()));
        sketch.curves.pop();
        assert!(matches!(
            check_profile(&sketch),
            Err(SketchError::OpenProfile { .. })
        ));
        sketch.curves.push(Curve::Line([3, 9]));
        assert_eq!(solve(&sketch), Err(SketchError::UnknownPoint { point: 9 }));
    }

    #[test]
    fn the_bulge_of_an_arc_counts_when_it_crosses_the_axis() {
        let sketch = Sketch {
            plane: Default::default(),
            points_mm: vec![[1., 0.], [-1., 1.], [1., 2.]],
            curves: vec![Curve::Arc([0, 1, 2]), Curve::Line([2, 0])],
            constraints: vec![],
            operation: Operation::RevolveDegrees(180.),
        };
        assert_eq!(check_profile(&sketch), Err(SketchError::CrossesAxis));
    }
}
