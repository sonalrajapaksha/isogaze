use super::{DesignDocument, ProposalError};
use crate::{engineer_override::alters_display, gmsh::geo::named_numbers};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Number, Value};
use std::fmt;

const PARAMETER_BYTES: usize = 256;
const UNITS: [(&str, &str); 6] = [
    ("_kg_m3", "kg/m³"),
    ("_m2_s", "m²/s"),
    ("_m_s", "m/s"),
    ("_pa", "Pa"),
    ("_m", "m"),
    ("_n", "N"),
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ParameterValue {
    Absent,
    Number(Number),
    Text(String),
    Numbers(Vec<Number>),
    Texts(Vec<String>),
}

impl fmt::Display for ParameterValue {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Absent => formatter.write_str("absent"),
            value => formatter.write_str(&serde_json::to_string(value).map_err(|_| fmt::Error)?),
        }
    }
}

impl ParameterValue {
    fn of(value: Option<&Value>) -> Option<Self> {
        match value {
            None => Some(Self::Absent),
            Some(Value::Null | Value::Bool(_) | Value::Object(_)) => None,
            Some(value) => Self::deserialize(value).ok(),
        }
    }

    fn alters_display(&self) -> bool {
        match self {
            Self::Text(text) => text.chars().any(alters_display),
            Self::Texts(texts) => texts
                .iter()
                .flat_map(|text| text.chars())
                .any(alters_display),
            _ => false,
        }
    }

    fn equals(&self, other: &Self) -> bool {
        let same = |a: &Number, b: &Number| a == b || a.as_f64() == b.as_f64();
        match (self, other) {
            (Self::Number(a), Self::Number(b)) => same(a, b),
            (Self::Numbers(a), Self::Numbers(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
            }
            (a, b) => a == b,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangeRequest {
    pub document: DesignDocument,
    pub parameter: String,
    pub old: ParameterValue,
    pub new: ParameterValue,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProposedChange {
    pub document: DesignDocument,
    pub parameter: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    pub old: ParameterValue,
    pub new: ParameterValue,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DesignParameter {
    pub document: DesignDocument,
    pub parameter: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    pub value: ParameterValue,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DesignValue {
    pub document: DesignDocument,
    pub label: String,
    pub unit: Option<String>,
    pub value: Value,
}

pub(super) enum Editor {
    Geometry(String),
    Json(DesignDocument, Value),
}

impl Editor {
    pub(super) fn open(document: DesignDocument, content: &str) -> Result<Self, ProposalError> {
        if document == DesignDocument::Geometry {
            return Ok(Self::Geometry(content.into()));
        }
        serde_json::from_str(content)
            .map(|value| Self::Json(document, value))
            .map_err(|error| ProposalError::Invalid(format!("the {document} document: {error}")))
    }

    pub(super) fn text(&self) -> Result<String, ProposalError> {
        match self {
            Self::Geometry(source) => Ok(source.clone()),
            Self::Json(document, value) => serde_json::to_string_pretty(value)
                .map(|text| text + "\n")
                .map_err(|error| {
                    ProposalError::Invalid(format!("the {document} document: {error}"))
                }),
        }
    }

    fn document(&self) -> DesignDocument {
        match self {
            Self::Geometry(_) => DesignDocument::Geometry,
            Self::Json(document, _) => *document,
        }
    }

    pub(super) fn parameters(&self) -> Result<Vec<DesignParameter>, ProposalError> {
        let mut names = Vec::new();
        match self {
            Self::Geometry(source) => {
                names.extend(named_numbers(source)?.into_iter().map(|found| found.name));
            }
            Self::Json(_, value) => collect_pointers(value, "", &mut names),
        }
        names
            .into_iter()
            .filter(|name| self.is_changeable(name))
            .map(|parameter| {
                let value = self.value(&parameter)?;
                let (label, unit) = self.describe(&parameter);
                Ok(DesignParameter {
                    document: self.document(),
                    parameter,
                    label,
                    unit,
                    value,
                })
            })
            .collect()
    }

    pub(super) fn values(&self) -> Result<Vec<DesignValue>, ProposalError> {
        let mut values = Vec::new();
        match self {
            Self::Geometry(source) => {
                for found in named_numbers(source)? {
                    let value = found.number.parse().ok().and_then(Number::from_f64);
                    values.push(DesignValue {
                        document: self.document(),
                        label: found.name,
                        unit: None,
                        value: value.map_or(Value::String(found.number), Value::Number),
                    });
                }
            }
            Self::Json(_, document) => {
                let mut pointers = Vec::new();
                collect_leaves(document, "", &mut pointers);
                for pointer in pointers {
                    let (label, unit) = self.describe(&pointer);
                    values.push(DesignValue {
                        document: self.document(),
                        label,
                        unit,
                        value: document.pointer(&pointer).cloned().unwrap_or_default(),
                    });
                }
            }
        }
        Ok(values)
    }

    fn is_changeable(&self, parameter: &str) -> bool {
        let fixed: &[&str] = match self.document() {
            DesignDocument::Geometry => return true,
            DesignDocument::Mesh => &["version", "geometry", "solver"],
            DesignDocument::Case => &["version", "problem"],
        };
        parameter
            .strip_prefix('/')
            .and_then(|rest| rest.split('/').next())
            .is_some_and(|field| !field.is_empty() && !fixed.contains(&field))
    }

    fn unknown(&self, parameter: &str) -> ProposalError {
        ProposalError::UnknownParameter {
            document: self.document(),
            parameter: parameter.chars().take(PARAMETER_BYTES).collect(),
        }
    }

    fn value(&self, parameter: &str) -> Result<ParameterValue, ProposalError> {
        let unknown = || self.unknown(parameter);
        if parameter.len() > PARAMETER_BYTES || !self.is_changeable(parameter) {
            return Err(unknown());
        }
        match self {
            Self::Geometry(source) => {
                let found = named_numbers(source)?
                    .into_iter()
                    .find(|number| number.name == parameter)
                    .ok_or_else(unknown)?;
                found
                    .number
                    .parse()
                    .ok()
                    .and_then(Number::from_f64)
                    .map(ParameterValue::Number)
                    .ok_or_else(unknown)
            }
            Self::Json(_, document) => {
                let (parent, field) = parameter.rsplit_once('/').ok_or_else(unknown)?;
                let parent = document.pointer(parent).ok_or_else(unknown)?;
                let value = document.pointer(parameter);
                if field.is_empty() || (value.is_none() && !parent.is_object()) {
                    return Err(unknown());
                }
                ParameterValue::of(value).ok_or_else(unknown)
            }
        }
    }

    pub(super) fn change(
        &mut self,
        request: &ChangeRequest,
    ) -> Result<ProposedChange, ProposalError> {
        let current = self.value(&request.parameter)?;
        if current.alters_display() || request.new.alters_display() {
            return Err(ProposalError::Invalid(format!(
                "{} {} holds control or text direction characters",
                request.document, request.parameter
            )));
        }
        if !current.equals(&request.old) {
            return Err(ProposalError::OldValueMismatch {
                document: request.document,
                parameter: request.parameter.clone(),
                current: current.to_string(),
                stated: request.old.to_string(),
            });
        }
        if current.equals(&request.new) {
            return Err(ProposalError::Invalid(format!(
                "{} {} already has the new value",
                request.document, request.parameter
            )));
        }
        let (label, unit) = self.describe(&request.parameter);
        self.set(&request.parameter, &request.new)?;
        Ok(ProposedChange {
            document: request.document,
            parameter: request.parameter.clone(),
            label,
            unit,
            old: current,
            new: request.new.clone(),
        })
    }

    fn set(&mut self, parameter: &str, new: &ParameterValue) -> Result<(), ProposalError> {
        let unknown = self.unknown(parameter);
        match self {
            Self::Geometry(source) => {
                let ParameterValue::Number(number) = new else {
                    return Err(ProposalError::Invalid(format!(
                        "geometry {parameter} must stay a number"
                    )));
                };
                let found = named_numbers(source)?
                    .into_iter()
                    .find(|number| number.name == parameter)
                    .ok_or(unknown)?;
                source.replace_range(found.value, &number.to_string());
            }
            Self::Json(_, document) => {
                let Some((parent, field)) = parameter.rsplit_once('/') else {
                    return Err(unknown);
                };
                let value = serde_json::to_value(new)
                    .map_err(|error| ProposalError::Invalid(error.to_string()))?;
                match document.pointer_mut(parent) {
                    Some(Value::Object(fields)) if *new == ParameterValue::Absent => {
                        fields.remove(field);
                    }
                    Some(Value::Object(fields)) => {
                        fields.insert(field.into(), value);
                    }
                    Some(Value::Array(items)) if *new != ParameterValue::Absent => {
                        *field
                            .parse::<usize>()
                            .ok()
                            .and_then(|index| items.get_mut(index))
                            .ok_or(unknown)? = value;
                    }
                    _ => return Err(unknown),
                }
            }
        }
        Ok(())
    }

    fn describe(&self, parameter: &str) -> (String, Option<String>) {
        let Self::Json(_, document) = self else {
            return (parameter.into(), None);
        };
        let mut label = Vec::new();
        let mut quantity = "";
        let mut node = Some(document);
        for field in parameter.split('/').skip(1) {
            let inside_list = node.is_some_and(Value::is_array);
            node = node.and_then(|node| match node {
                Value::Array(items) => items.get(field.parse::<usize>().ok()?),
                node => node.get(field),
            });
            if !inside_list {
                quantity = field;
            }
            label.push(
                node.filter(|_| inside_list)
                    .and_then(name)
                    .unwrap_or(field.into()),
            );
        }
        let unit = UNITS
            .iter()
            .find(|(suffix, _)| quantity.ends_with(suffix))
            .map(|(_, unit)| (*unit).into());
        (label.join("."), unit)
    }
}

fn name(item: &Value) -> Option<String> {
    if let Some(name) = item.get("region").or_else(|| item.get("name")) {
        return name.as_str().map(str::to_owned);
    }
    let regions: Option<Vec<_>> = item
        .get("regions")?
        .as_array()?
        .iter()
        .map(Value::as_str)
        .collect();
    Some(regions?.join("+"))
}

fn collect_pointers(value: &Value, prefix: &str, found: &mut Vec<String>) {
    if !prefix.is_empty() && ParameterValue::of(Some(value)).is_some() {
        found.push(prefix.into());
        return;
    }
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                collect_pointers(value, &format!("{prefix}/{name}"), found);
            }
        }
        Value::Array(items) => {
            for (index, value) in items.iter().enumerate() {
                collect_pointers(value, &format!("{prefix}/{index}"), found);
            }
        }
        _ => {}
    }
}

fn collect_leaves(value: &Value, prefix: &str, found: &mut Vec<String>) {
    let children: Vec<(String, &Value)> = match value {
        Value::Object(fields) => fields
            .iter()
            .map(|(name, value)| (name.replace('~', "~0").replace('/', "~1"), value))
            .collect(),
        Value::Array(items) if items.iter().any(|item| item.is_object() || item.is_array()) => {
            items
                .iter()
                .enumerate()
                .map(|(index, value)| (index.to_string(), value))
                .collect()
        }
        _ => Vec::new(),
    };
    if children.is_empty() && !prefix.is_empty() {
        found.push(prefix.into());
    }
    for (name, value) in children {
        collect_leaves(value, &format!("{prefix}/{name}"), found);
    }
}
