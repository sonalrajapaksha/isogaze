use super::{
    OperatorError,
    filter::{FilterOutput, component, find_field, measure, needs_components, vector},
    norm, scale, sub,
};
use crate::{Association, Dataset, execution::FilterResult};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const AUTOMATIC_SHARE: f64 = 0.1;

#[derive(Debug, Clone, PartialEq, JsonSchema, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WarpBy {
    Vector { field: String },
    Scalar { field: String, direction: [f64; 3] },
}

#[derive(Debug, Clone, PartialEq, JsonSchema, Serialize, Deserialize)]
pub struct Warp {
    pub by: WarpBy,
    #[serde(default)]
    pub scale: Option<f64>,
}

impl Warp {
    pub fn validate(&self) -> Result<(), OperatorError> {
        if self.scale.is_some_and(|scale| !scale.is_finite()) {
            return Err(OperatorError::NonFiniteParameter { parameter: "scale" });
        }
        match &self.by {
            WarpBy::Scalar { direction, .. }
                if direction.iter().any(|part| !part.is_finite()) || norm(*direction) == 0.0 =>
            {
                Err(OperatorError::InvalidShape(
                    "the direction of the shift must not be zero",
                ))
            }
            _ => Ok(()),
        }
    }

    pub fn apply(&self, dataset: &Dataset) -> FilterOutput {
        self.validate()?;
        let (name, direction) = match &self.by {
            WarpBy::Vector { field } => (field, None),
            WarpBy::Scalar { field, direction } => {
                (field, Some(scale(*direction, 1.0 / norm(*direction))))
            }
        };
        let field = find_field(dataset, Association::Point, name)?;
        needs_components(field, if direction.is_some() { &[1] } else { &[3] })?;
        let mut shifts = Vec::with_capacity(dataset.points.len());
        let mut largest = 0.0_f64;
        for point in 0..dataset.points.len() {
            let shift = match direction {
                Some(direction) => scale(direction, component(field, point, 0)),
                None => vector(field, point),
            };
            if shift.iter().any(|part| !part.is_finite()) {
                return Err(OperatorError::NonFiniteFieldValue {
                    association: Association::Point,
                    name: name.clone(),
                    index: point,
                });
            }
            largest = largest.max(norm(shift));
            shifts.push(shift);
        }
        let factor = self
            .scale
            .unwrap_or_else(|| automatic_scale(dataset, largest));
        let points = dataset
            .points
            .iter()
            .zip(&shifts)
            .map(|(point, shift)| std::array::from_fn(|axis| point[axis] + factor * shift[axis]))
            .collect();
        let output = Dataset::new(
            dataset.source_generation,
            points,
            dataset.cells.clone(),
            dataset.fields.to_vec(),
        )?
        .with_pieces_of(dataset.pieces_of.clone());
        let result = FilterResult {
            filter: "warp",
            measures: vec![
                measure("scale factor", [factor]),
                measure("largest shift before scaling", [largest]),
            ],
        };
        Ok((result, output))
    }
}

fn automatic_scale(dataset: &Dataset, largest: f64) -> f64 {
    let size = dataset.bounds().map_or(0.0, |bounds| {
        norm(sub(
            bounds.map(|[_, high]| high),
            bounds.map(|[low, _]| low),
        ))
    });
    let factor = AUTOMATIC_SHARE * size / largest;
    if factor.is_finite() && factor > 0.0 {
        factor
    } else {
        1.0
    }
}
