use super::{
    OperatorError,
    filter::{FilterOutput, component, find_field, keep_going, measure, with_field},
    quadrature::cell_centre,
};
use crate::{
    Association, Dataset, Field,
    execution::FilterResult,
    formula::{Formula, Names, Place},
    graph::CancellationToken,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, JsonSchema, Serialize, Deserialize)]
pub struct Calculator {
    pub name: String,
    pub association: Association,
    pub formula: String,
}

struct FieldsOf<'a> {
    dataset: &'a Dataset,
    association: Association,
}

impl Names for FieldsOf<'_> {
    fn components(&self, field: &str) -> Option<usize> {
        self.dataset
            .field(self.association, field)
            .map(|field| field.components)
    }
}

struct Tuple<'a> {
    fields: &'a [&'a Field],
    index: usize,
    position: [f64; 3],
}

impl Place for Tuple<'_> {
    fn position(&self) -> [f64; 3] {
        self.position
    }

    fn part(&self, field: usize, part: usize) -> f64 {
        component(self.fields[field], self.index, part)
    }
}

impl Calculator {
    pub fn validate(&self) -> Result<(), OperatorError> {
        if self.name.trim().is_empty() {
            return Err(OperatorError::EmptyFieldName);
        }
        Ok(Formula::check_words(&self.formula)?)
    }

    pub fn problem(&self, dataset: &Dataset) -> Option<String> {
        let names = FieldsOf {
            dataset,
            association: self.association,
        };
        Formula::parse(&self.formula, &names)
            .err()
            .map(|error| error.to_string())
    }

    pub fn apply(&self, dataset: &Dataset, stop: &CancellationToken) -> FilterOutput {
        self.validate()?;
        let formula = Formula::parse(
            &self.formula,
            &FieldsOf {
                dataset,
                association: self.association,
            },
        )?;
        let fields = formula
            .fields()
            .iter()
            .map(|name| find_field(dataset, self.association, name))
            .collect::<Result<Vec<_>, _>>()?;
        let components = formula.shape().components();
        let count = match self.association {
            Association::Point => dataset.points.len(),
            Association::Cell => dataset.cells.types.len(),
        };
        let mut values = Vec::with_capacity(count * components);
        for index in 0..count {
            keep_going(index, stop)?;
            let place = Tuple {
                fields: &fields,
                index,
                position: match self.association {
                    Association::Point => dataset.points[index],
                    Association::Cell => cell_centre(dataset, index),
                },
            };
            values.extend_from_slice(formula.evaluate(&place).parts());
        }
        let undefined = values.iter().filter(|value| !value.is_finite()).count();
        let output = with_field(dataset, &self.name, self.association, components, values)?;
        let result = FilterResult {
            filter: "calculator",
            measures: vec![measure("values that are not finite", [undefined as f64])],
        };
        Ok((result, output))
    }
}
