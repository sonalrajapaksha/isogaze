use super::CaseError;
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use std::{collections::BTreeSet, fmt};

#[derive(Debug, Clone)]
pub(super) enum Node {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<Node>),
    Object(Vec<(String, Node)>),
}

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct NodeVisitor;
        impl<'de> Visitor<'de> for NodeVisitor {
            type Value = Node;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a JSON value")
            }

            fn visit_unit<E: de::Error>(self) -> Result<Node, E> {
                Ok(Node::Null)
            }

            fn visit_bool<E: de::Error>(self, value: bool) -> Result<Node, E> {
                Ok(Node::Bool(value))
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Node, E> {
                Ok(Node::Number(value as f64))
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Node, E> {
                Ok(Node::Number(value as f64))
            }

            fn visit_f64<E: de::Error>(self, value: f64) -> Result<Node, E> {
                Ok(Node::Number(value))
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Node, E> {
                Ok(Node::Text(value.into()))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Node, A::Error> {
                let mut list = Vec::new();
                while let Some(item) = items.next_element()? {
                    list.push(item);
                }
                Ok(Node::List(list))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<Node, A::Error> {
                let mut object = Vec::new();
                while let Some(entry) = entries.next_entry()? {
                    object.push(entry);
                }
                Ok(Node::Object(object))
            }
        }
        deserializer.deserialize_any(NodeVisitor)
    }
}

pub(super) struct Value {
    path: String,
    node: Node,
}

pub(super) struct Fields {
    path: String,
    entries: Vec<(String, Node)>,
    requested: Vec<&'static str>,
}

impl Value {
    pub(super) fn parse(bytes: &[u8]) -> Result<Self, CaseError> {
        Ok(Self {
            path: String::new(),
            node: serde_json::from_slice(bytes)
                .map_err(|error| CaseError::Malformed(error.to_string()))?,
        })
    }

    pub(super) fn path(&self) -> &str {
        &self.path
    }

    fn wrong_type(self, expected: &'static str) -> CaseError {
        CaseError::WrongType {
            field: if self.path.is_empty() {
                "document".into()
            } else {
                self.path
            },
            expected,
        }
    }

    pub(super) fn fields(self) -> Result<Fields, CaseError> {
        let Node::Object(entries) = self.node else {
            return Err(self.wrong_type("an object"));
        };
        let fields = Fields {
            path: self.path,
            entries,
            requested: Vec::new(),
        };
        let mut seen = BTreeSet::new();
        if let Some((name, _)) = fields.entries.iter().find(|(name, _)| !seen.insert(name)) {
            return Err(CaseError::DuplicateField {
                field: fields.join(name),
            });
        }
        Ok(fields)
    }

    pub(super) fn list(self) -> Result<Vec<Value>, CaseError> {
        let Node::List(items) = self.node else {
            return Err(self.wrong_type("a list"));
        };
        Ok(items
            .into_iter()
            .enumerate()
            .map(|(index, node)| Value {
                path: format!("{}[{index}]", self.path),
                node,
            })
            .collect())
    }

    pub(super) fn is_null(&self) -> bool {
        matches!(self.node, Node::Null)
    }

    pub(super) fn flag(self) -> Result<bool, CaseError> {
        match self.node {
            Node::Bool(flag) => Ok(flag),
            _ => Err(self.wrong_type("true or false")),
        }
    }

    pub(super) fn text(self) -> Result<String, CaseError> {
        match self.node {
            Node::Text(text) => Ok(text),
            _ => Err(self.wrong_type("a string")),
        }
    }

    pub(super) fn number(self) -> Result<f64, CaseError> {
        match self.node {
            Node::Number(number) if number.is_finite() => Ok(number),
            _ => Err(self.wrong_type("a finite number")),
        }
    }

    pub(super) fn within(self, low: f64, high: f64) -> Result<f64, CaseError> {
        let path = self.path.clone();
        let value = self.number()?;
        if (low..=high).contains(&value) {
            Ok(value)
        } else {
            Err(CaseError::OutOfRange {
                field: path,
                value,
                range: format!("{low:e} to {high:e}"),
            })
        }
    }

    pub(super) fn between(self, low: f64, high: f64) -> Result<f64, CaseError> {
        let path = self.path.clone();
        let value = self.number()?;
        if value > low && value < high {
            Ok(value)
        } else {
            Err(CaseError::OutOfRange {
                field: path,
                value,
                range: format!("between {low} and {high}, exclusive"),
            })
        }
    }

    pub(super) fn integer(self, low: u32, high: u32) -> Result<u32, CaseError> {
        let path = self.path.clone();
        let value = self.within(f64::from(low), f64::from(high))?;
        if value.fract() == 0. {
            Ok(value as u32)
        } else {
            Err(CaseError::WrongType {
                field: path,
                expected: "a whole number",
            })
        }
    }

    pub(super) fn choice<T: Copy>(self, choices: &[(&str, T)]) -> Result<T, CaseError> {
        let path = self.path.clone();
        let text = self.text()?;
        choices
            .iter()
            .find(|(name, _)| *name == text)
            .map(|(_, value)| *value)
            .ok_or_else(|| CaseError::UnsupportedValue {
                field: path,
                value: text,
                expected: choices
                    .iter()
                    .map(|(name, _)| *name)
                    .collect::<Vec<_>>()
                    .join(", "),
            })
    }
}

impl Fields {
    fn join(&self, name: &str) -> String {
        if self.path.is_empty() {
            name.into()
        } else {
            format!("{}.{name}", self.path)
        }
    }

    pub(super) fn optional(&mut self, name: &'static str) -> Option<Value> {
        self.requested.push(name);
        let index = self.entries.iter().position(|(key, _)| key == name)?;
        Some(Value {
            path: self.join(name),
            node: self.entries.remove(index).1,
        })
    }

    pub(super) fn required(&mut self, name: &'static str) -> Result<Value, CaseError> {
        if let Some(value) = self.optional(name) {
            return Ok(value);
        }
        if let Some((found, _)) = self
            .entries
            .iter()
            .find(|(key, _)| shares_quantity(key, name))
        {
            return Err(CaseError::WrongUnit {
                field: self.join(found),
                expected: name.into(),
            });
        }
        Err(CaseError::MissingField {
            field: self.join(name),
        })
    }

    pub(super) fn finish(self) -> Result<(), CaseError> {
        let Some((name, _)) = self.entries.first() else {
            return Ok(());
        };
        let field = self.join(name);
        match self
            .requested
            .iter()
            .find(|known| shares_quantity(name, known))
        {
            Some(expected) => Err(CaseError::WrongUnit {
                field,
                expected: (*expected).into(),
            }),
            None => Err(CaseError::UnknownField { field }),
        }
    }
}

const UNIT_SUFFIXES: [&str; 17] = [
    "_kg_m3", "_m2_s", "_m_s2", "_m_s", "_w_m2_k", "_w_m_k", "_j_kg_k", "_per_k", "_w_m2", "_w_m3",
    "_hz", "_pa", "_m", "_n", "_k", "_s", "_w",
];

fn shares_quantity(found: &str, known: &str) -> bool {
    UNIT_SUFFIXES
        .iter()
        .find_map(|suffix| known.strip_suffix(suffix))
        .is_some_and(|quantity| {
            found
                .strip_prefix(quantity)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('_'))
        })
}
