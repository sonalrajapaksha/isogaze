use super::results;
use crate::{SolveError, geometry::*, solid::Elements};
use isogaze_core::Field;
use std::{fs, ops::Range, path::Path};

const PRINTED_VALUE: Range<usize> = 5..17;

const HEXAHEDRON_EDGES: [[usize; 3]; 12] = [
    [0, 1, 8],
    [1, 2, 9],
    [2, 3, 10],
    [3, 0, 11],
    [4, 5, 12],
    [5, 6, 13],
    [6, 7, 14],
    [7, 4, 15],
    [0, 4, 16],
    [1, 5, 17],
    [2, 6, 18],
    [3, 7, 19],
];
const TETRAHEDRON_EDGES: [[usize; 3]; 6] = [
    [0, 1, 4],
    [1, 2, 5],
    [2, 0, 6],
    [0, 3, 7],
    [1, 3, 8],
    [2, 3, 9],
];

#[derive(Debug, PartialEq)]
pub(crate) struct ModeTable {
    pub(crate) frequencies_hz: Vec<f64>,
    pub(crate) effective_mass_kg: Vec<Vector>,
    pub(crate) moving_mass_kg: Vector,
}

impl ModeTable {
    pub(crate) fn with_more_digits(mut self, shapes: &[ModeShape]) -> Result<Self, SolveError> {
        for (frequency, shape) in self.frequencies_hz.iter_mut().zip(shapes) {
            if *frequency > 0. {
                if (shape.printed_value / *frequency - 1.).abs() > 1e-5 {
                    return Err(malformed());
                }
                *frequency = shape.printed_value;
            }
        }
        Ok(self)
    }

    pub(crate) fn read(work: &Path, modes: usize) -> Result<Self, SolveError> {
        Self::parse(&fs::read_to_string(work.join("beam.dat"))?, modes)
    }

    pub(crate) fn read_frequencies_only(
        work: &Path,
        modes: usize,
        shapes: &[ModeShape],
    ) -> Result<Self, SolveError> {
        let text = fs::read_to_string(work.join("beam.dat"))?;
        let frequencies_hz = numbered(section(&text, "E I G E N V A L U E   O U T P U T")?, modes)?
            .into_iter()
            .map(|row| match row[..] {
                [_, _, cycles, growth] => Ok(if growth == 0. {
                    cycles
                } else {
                    -growth.abs() / std::f64::consts::TAU
                }),
                [_, _, _, cycles, growth] => Ok(if growth == 0. {
                    cycles
                } else {
                    -growth.abs() / std::f64::consts::TAU
                }),
                _ => Err(malformed()),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let table = Self {
            frequencies_hz,
            effective_mass_kg: vec![[0.0; 3]; modes],
            moving_mass_kg: [0.0; 3],
        };
        table.with_more_digits(shapes)
    }

    pub(crate) fn read_participation(work: &Path, modes: usize) -> Result<Vec<Vector>, SolveError> {
        let text = fs::read_to_string(work.join("beam.dat"))?;
        numbered(
            section(&text, "P A R T I C I P A T I O N   F A C T O R S")?,
            modes,
        )?
        .iter()
        .map(|row| first_three(row))
        .collect()
    }

    fn parse(text: &str, modes: usize) -> Result<Self, SolveError> {
        let frequencies_hz = numbered(section(text, "E I G E N V A L U E   O U T P U T")?, modes)?
            .into_iter()
            .map(|row| match row[..] {
                [_, _, cycles, growth] => Ok(if growth == 0. {
                    cycles
                } else {
                    -growth.abs() / std::f64::consts::TAU
                }),
                _ => Err(malformed()),
            })
            .collect::<Result<_, _>>()?;
        let effective_mass_kg = numbered(
            section(text, "E F F E C T I V E   M O D A L   M A S S")?,
            modes,
        )?
        .iter()
        .map(|row| first_three(row))
        .collect::<Result<_, _>>()?;
        let moving_mass_kg = section(text, "T O T A L   E F F E C T I V E   M A S S")?
            .lines()
            .find_map(numbers)
            .ok_or_else(malformed)
            .and_then(|row| first_three(&row))?;
        Ok(Self {
            frequencies_hz,
            effective_mass_kg,
            moving_mass_kg,
        })
    }
}

fn malformed() -> SolveError {
    SolveError::Failed("malformed CalculiX table of modes".into())
}

fn section<'a>(text: &'a str, title: &str) -> Result<&'a str, SolveError> {
    text.lines()
        .position(|line| line.trim() == title)
        .and_then(|_| text.split_once(title))
        .map(|(_, rest)| rest)
        .ok_or_else(malformed)
}

fn numbered(section: &str, modes: usize) -> Result<Vec<Vec<f64>>, SolveError> {
    let rows: Vec<_> = section
        .lines()
        .skip_while(|line| numbers(line).is_none())
        .map_while(numbers)
        .collect();
    let in_order = rows
        .iter()
        .enumerate()
        .all(|(index, row)| row[0] == (index + 1) as f64);
    if rows.len() != modes || !in_order {
        return Err(SolveError::Failed(format!(
            "CalculiX gave {} modes and {modes} were requested",
            rows.len()
        )));
    }
    Ok(rows.into_iter().map(|row| row[1..].to_vec()).collect())
}

fn numbers(line: &str) -> Option<Vec<f64>> {
    let row: Option<Vec<_>> = line.split_whitespace().map(number).collect();
    row.filter(|row| !row.is_empty())
}

fn number(text: &str) -> Option<f64> {
    text.parse()
        .ok()
        .or_else(|| {
            let sign = text.rfind(['+', '-']).filter(|&at| at > 0)?;
            format!("{}E{}", &text[..sign], &text[sign..]).parse().ok()
        })
        .filter(|value: &f64| value.is_finite())
}

fn first_three(row: &[f64]) -> Result<Vector, SolveError> {
    match row {
        [x, y, z, ..] => Ok([*x, *y, *z]),
        _ => Err(malformed()),
    }
}

#[derive(Debug)]
pub(crate) struct ModeShape {
    pub(crate) printed_value: f64,
    pub(crate) movement: Vec<Vector>,
}

impl ModeShape {
    pub(crate) fn scaled_to_one(&self) -> Vec<Vector> {
        let largest = self.movement.iter().map(|&u| norm(u)).fold(0., f64::max);
        self.movement
            .iter()
            .map(|&u| scale(u, 1. / largest))
            .collect()
    }
}

pub(crate) fn printed_value(block: &str) -> Result<f64, SolveError> {
    block
        .get(PRINTED_VALUE)
        .and_then(|text| number(text.trim()))
        .ok_or_else(malformed)
}

pub(crate) struct Blocks(String);

impl Blocks {
    pub(crate) fn read(work: &Path) -> Result<Self, SolveError> {
        Ok(Self(fs::read_to_string(work.join("beam.frd"))?))
    }

    pub(crate) fn of_first_nodes(self, points: usize) -> Self {
        let is_kept = |line: &&str| {
            !line.starts_with(" -1")
                || line
                    .get(3..13)
                    .and_then(|node| node.trim().parse::<usize>().ok())
                    .is_none_or(|node| node <= points)
        };
        let mut kept = String::with_capacity(self.0.len());
        for line in self.0.lines().filter(is_kept) {
            kept.push_str(line);
            kept.push('\n');
        }
        Self(kept)
    }

    pub(crate) fn of<'a>(&'a self, field: &'a str) -> impl Iterator<Item = &'a str> {
        self.0.split("\n  100CL").skip(1).filter(move |block| {
            block.lines().any(|line| {
                line.strip_prefix(" -4")
                    .is_some_and(|header| header.split_whitespace().next() == Some(field))
            })
        })
    }

    pub(crate) fn vectors(&self, points: usize) -> Result<Vec<ModeShape>, SolveError> {
        self.of("DISP")
            .map(|block| {
                Ok(ModeShape {
                    printed_value: printed_value(block)?,
                    movement: results::vectors(block, "DISP", points)?,
                })
            })
            .collect()
    }

    pub(crate) fn nth<'a>(&'a self, field: &'a str, index: usize) -> Result<&'a str, SolveError> {
        self.of(field).nth(index).ok_or_else(malformed)
    }

    pub(crate) fn first_stress(&self, points: usize) -> Result<Vec<[f64; 6]>, SolveError> {
        results::tensors(self.nth("STRESS", 0)?, points)
    }

    pub(crate) fn stresses(&self, points: usize) -> Result<Vec<Vec<[f64; 6]>>, SolveError> {
        self.of("STRESS")
            .map(|block| results::tensors(block, points))
            .collect()
    }
}

pub(crate) fn shape_fields(shapes: &[Vec<Vector>]) -> Vec<Field> {
    shapes
        .iter()
        .enumerate()
        .map(|(mode, shape)| results::point_field(format!("mode_{:03}_shape", mode + 1), shape))
        .collect()
}

pub(crate) fn edges(elements: &Elements) -> impl Iterator<Item = [usize; 3]> {
    let edges: &'static [[usize; 3]] = match elements {
        Elements::QuadraticHexahedra(_) => &HEXAHEDRON_EDGES,
        Elements::QuadraticTetrahedra(_) => &TETRAHEDRON_EDGES,
        Elements::Hexahedra(_) => &[],
    };
    elements.iter().flat_map(move |element| {
        edges
            .iter()
            .map(move |edge| edge.map(|local| element[local]))
    })
}

pub(crate) fn midside_deviation(elements: &Elements, shape: &[Vector]) -> f64 {
    edges(elements)
        .map(|[start, end, middle]| {
            norm(subtract(shape[middle], midpoint(shape[start], shape[end])))
        })
        .fold(0., f64::max)
}
