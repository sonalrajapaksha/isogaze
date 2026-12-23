use super::locator::{Point, add, norm, scale, sub};
use super::{StopReason, TraceOptions, TracePoint};

const A: [&[f64]; 7] = [
    &[],
    &[1.0 / 5.0],
    &[3.0 / 40.0, 9.0 / 40.0],
    &[44.0 / 45.0, -56.0 / 15.0, 32.0 / 9.0],
    &[
        19372.0 / 6561.0,
        -25360.0 / 2187.0,
        64448.0 / 6561.0,
        -212.0 / 729.0,
    ],
    &[
        9017.0 / 3168.0,
        -355.0 / 33.0,
        46732.0 / 5247.0,
        49.0 / 176.0,
        -5103.0 / 18656.0,
    ],
    &[
        35.0 / 384.0,
        0.0,
        500.0 / 1113.0,
        125.0 / 192.0,
        -2187.0 / 6784.0,
        11.0 / 84.0,
    ],
];

const C: [f64; 7] = [0.0, 1.0 / 5.0, 3.0 / 10.0, 4.0 / 5.0, 8.0 / 9.0, 1.0, 1.0];
const B4: [f64; 7] = [
    5179.0 / 57600.0,
    0.0,
    7571.0 / 16695.0,
    393.0 / 640.0,
    -92097.0 / 339200.0,
    187.0 / 2100.0,
    1.0 / 40.0,
];

fn increment(stages: &[Point], weights: &[f64], dt: f64) -> Point {
    scale(
        stages
            .iter()
            .zip(weights)
            .fold([0.0; 3], |sum, (&v, &w)| add(sum, scale(v, w))),
        dt,
    )
}

struct Step {
    position: Point,
    speed: f64,
    error: f64,
    distance: f64,
}

fn trial(
    velocity: &impl Fn(Point, f64) -> Result<Point, StopReason>,
    point: TracePoint,
    dt: f64,
) -> Result<Step, StopReason> {
    let mut stages = [[0.0; 3]; 7];
    for i in 0..7 {
        let position = add(point.position, increment(&stages, A[i], dt));
        stages[i] = velocity(position, point.time + C[i] * dt)?;
    }
    let fifth = increment(&stages, A[6], dt);
    let fourth = increment(&stages, &B4, dt);
    let distance = dt.abs()
        * stages
            .iter()
            .zip(A[6])
            .map(|(&v, &w)| w * norm(v))
            .sum::<f64>();
    Ok(Step {
        position: add(point.position, fifth),
        speed: norm(stages[6]),
        error: norm(sub(fifth, fourth)),
        distance,
    })
}

pub(super) fn integrate(
    velocity: impl Fn(Point, f64) -> Result<Point, StopReason>,
    seed: Point,
    start: f64,
    end: f64,
    options: TraceOptions,
    scale: f64,
    cancelled: &impl Fn() -> bool,
) -> (Vec<TracePoint>, StopReason) {
    let speed = match velocity(seed, start) {
        Ok(value) => norm(value),
        Err(reason) => return (Vec::new(), reason),
    };
    let mut point = TracePoint {
        position: seed,
        time: start,
        speed,
    };
    let mut points = vec![point];
    let mut distance = 0.0;
    let mut dt = options.max_step.min(scale * 0.01 / speed);
    let direction = (end - start).signum();
    let mut rejected = 0;
    while points.len() <= options.max_steps {
        if cancelled() {
            return (points, StopReason::Cancelled);
        }
        let remaining = (end - point.time).abs();
        if remaining == 0.0 {
            return (points, StopReason::TooLong);
        }
        if point.speed <= options.min_speed {
            return (points, StopReason::TooSlow);
        }
        let dt_cap = (scale * 0.025 / point.speed)
            .min(options.max_step)
            .min(remaining);
        dt = dt.min(dt_cap);
        let next_time = point.time + direction * dt;
        if next_time == point.time {
            return (points, StopReason::StepUnderflow);
        }
        match trial(&velocity, point, direction * dt) {
            Ok(step) => {
                let tolerance = scale * options.tolerance
                    + norm(sub(step.position, point.position)) * options.tolerance;
                if step.error <= tolerance
                    && step.distance >= 0.0
                    && distance + step.distance <= options.max_length * (1.0 + 1e-12)
                {
                    distance += step.distance;
                    point = TracePoint {
                        position: step.position,
                        time: if dt == remaining { end } else { next_time },
                        speed: step.speed,
                    };
                    points.push(point);
                    if distance >= options.max_length * (1.0 - 1e-10) || point.time == end {
                        return (points, StopReason::TooLong);
                    }
                    rejected = 0;
                    dt *= (0.9 * (tolerance / step.error).powf(0.2)).clamp(0.2, 5.0);
                } else {
                    rejected += 1;
                    if rejected >= 40 {
                        let reason = if distance + step.distance > options.max_length {
                            StopReason::TooLong
                        } else {
                            StopReason::StepUnderflow
                        };
                        return (points, reason);
                    }
                    dt *= if distance + step.distance > options.max_length {
                        ((options.max_length - distance) / step.distance).clamp(0.1, 0.95)
                    } else {
                        (0.9 * (tolerance / step.error).powf(0.2)).clamp(0.1, 0.5)
                    };
                }
            }
            Err(reason) => {
                rejected += 1;
                if rejected >= 40 || dt <= dt_cap * 1e-9 {
                    return (points, reason);
                }
                dt *= 0.5;
            }
        }
    }
    (points, StopReason::TooManySteps)
}
