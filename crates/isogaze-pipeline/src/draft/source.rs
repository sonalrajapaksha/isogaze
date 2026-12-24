use super::{Feature, Part};
use crate::{
    FaceId, FaceOrigins, SolveError,
    sketch::{Plane, Sketch},
    sketch_solver::{SketchError, check_profile, solve},
};
use std::collections::BTreeMap;

const HISTORY: &str = "from:";
const MAX_SOURCE_BYTES: usize = 256 * 1024;
const MAX_FEATURES: usize = 128;
const SKETCH: &str = "sketch";
const ASSEMBLY: &str = "Assembly(";
const RESERVED: [&str; 4] = ["part", "parameters", "regions", "math"];

#[derive(Debug)]
pub(super) struct Composed {
    pub text: String,
    pub values: BTreeMap<String, f64>,
    blocks: Vec<(usize, Option<String>)>,
}

fn is_identifier(name: &str) -> bool {
    name.len() <= 64
        && name
            .bytes()
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn json(value: &impl serde::Serialize) -> String {
    serde_json::to_string(value).expect("a sketch is plain data")
}

fn invalid(message: String) -> SolveError {
    SolveError::Geometry(message)
}

impl Part {
    pub(super) fn compose(&self) -> Result<Composed, SolveError> {
        for (name, parameter) in &self.parameters {
            if !is_identifier(name) || RESERVED.contains(&name.as_str()) {
                return Err(invalid(format!(
                    "{name} cannot name a parameter. Use letters, digits and underscores, start with a letter, and avoid {}",
                    RESERVED.join(", ")
                )));
            }
            if parameter.unit.trim().is_empty() {
                return Err(invalid(format!("parameter {name} needs a unit")));
            }
            if ![parameter.min, parameter.max, parameter.value]
                .iter()
                .all(|value| value.is_finite())
                || !(parameter.min..=parameter.max).contains(&parameter.value)
            {
                return Err(invalid(format!(
                    "parameter {name} is {} {}, outside its range from {} to {}",
                    parameter.value, parameter.unit, parameter.min, parameter.max
                )));
            }
        }
        if self.features.len() > MAX_FEATURES {
            return Err(invalid(format!(
                "a part has at most {MAX_FEATURES} features"
            )));
        }
        let mut names = std::collections::BTreeSet::new();
        for feature in &self.features {
            if !is_identifier(&feature.name) || !names.insert(&feature.name) {
                return Err(invalid(format!(
                    "{} cannot name a feature. Use letters, digits and underscores, and each name once",
                    feature.name
                )));
            }
        }
        if let Some(name) = self.regions.keys().find(|name| !is_identifier(name)) {
            return Err(invalid(format!(
                "{name} cannot name a region. Use letters, digits and underscores"
            )));
        }
        let mut composed = Composed {
            text: "from build123d import *\nimport math\n".into(),
            values: self
                .parameters
                .iter()
                .map(|(name, parameter)| (name.clone(), parameter.value))
                .collect(),
            blocks: Vec::new(),
        };
        for name in self.parameters.keys() {
            composed.push(&format!(
                "try:\n    {name}\nexcept NameError:\n    {name} = parameters[\"{name}\"]\nelse:\n    raise ValueError(\"{name} cannot name a parameter, because Python or build123d uses this name. Choose a longer one, for example {name}_size\")"
            ));
        }
        let texts = || {
            std::iter::once(&self.source).chain(self.features.iter().map(|feature| &feature.source))
        };
        if texts().any(|text| text.contains(ASSEMBLY)) {
            composed.push(include_str!("mates.py"));
        }
        composed.push("part = None\nig_history = []");
        composed.block("the source of the part", &self.source);
        composed.push("ig_history.append((\"base\", part))");
        let marked = self.features.iter().any(Feature::is_sketch);
        for feature in &self.features {
            if feature.is_sketch() {
                let sketch = self.sketch.as_ref().ok_or_else(|| {
                    invalid("the feature named sketch needs a sketch in the part".into())
                })?;
                self.compose_sketch(sketch, &mut composed)?;
                composed.push("ig_history.append((\"sketch\", part))");
                continue;
            }
            composed.block(&format!("feature {}", feature.name), &feature.source);
            composed.push(&format!("ig_history.append((\"{}\", part))", feature.name));
        }
        if let Some(sketch) = self.sketch.as_ref().filter(|_| !marked) {
            self.compose_sketch(sketch, &mut composed)?;
            composed.push("ig_history.append((\"sketch\", part))");
        }
        composed.block("the end of the part", include_str!("history.py"));
        for (name, expression) in &self.regions {
            composed.block(
                &format!("region {name}"),
                &format!("regions[\"{name}\"] = ig_faces(\n{expression}\n)"),
            );
        }
        if composed.text.len() > MAX_SOURCE_BYTES {
            return Err(invalid(format!(
                "the source of a part has at most {} KiB",
                MAX_SOURCE_BYTES / 1024
            )));
        }
        Ok(composed)
    }
}

impl Feature {
    fn is_sketch(&self) -> bool {
        self.name == SKETCH
    }
}

impl Part {
    fn compose_sketch(&self, sketch: &Sketch, composed: &mut Composed) -> Result<(), SolveError> {
        let refused = |error: SketchError| invalid(error.to_string());
        let points = solve(sketch).map_err(refused)?.points_mm;
        let solved = Sketch {
            points_mm: points,
            ..sketch.clone()
        };
        check_profile(&solved).map_err(refused)?;
        composed.push(
            "def ig_faces(value):\n    return [value] if isinstance(value, Face) else list(value)",
        );
        composed.push(include_str!("sketch.py"));
        let plane = match &solved.plane {
            Plane::Xy => "Plane.XY".into(),
            Plane::Xz => "Plane.XZ".into(),
            Plane::Yz => "Plane.YZ".into(),
            Plane::Region(region) => {
                let expression = self.regions.get(region).ok_or_else(|| {
                    invalid(format!(
                        "the sketch lies on region {region}, which the part does not name"
                    ))
                })?;
                format!("ig_region_plane(\"{region}\", ig_faces(\n{expression}\n))")
            }
        };
        composed.block(
            "the sketch",
            &format!(
                "part = ig_sketch(part, {plane}, {}, {}, {})",
                json(&solved.points_mm),
                json(&solved.curves),
                json(&solved.operation)
            ),
        );
        Ok(())
    }
}

impl Composed {
    fn push(&mut self, text: &str) {
        self.start(None);
        self.append(text);
    }

    fn start(&mut self, name: Option<&str>) {
        let first = self.text.lines().count() + 1;
        self.blocks.push((first, name.map(Into::into)));
    }

    fn append(&mut self, text: &str) {
        self.text.push_str(text);
        if !text.ends_with('\n') {
            self.text.push('\n');
        }
    }

    fn block(&mut self, name: &str, text: &str) {
        self.start(Some(name));
        self.append(text);
    }

    pub(super) fn explain(&self, message: &str) -> String {
        let Some((before, rest)) = message.split_once("line ") else {
            return message.into();
        };
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let Ok(line) = rest[..digits].parse::<usize>() else {
            return message.into();
        };
        let Some((first, Some(name))) = self.blocks.iter().rev().find(|(first, _)| *first <= line)
        else {
            let said = rest[digits..].trim_start_matches(": ");
            return format!(
                "{before}{}",
                said.strip_prefix("ValueError: ").unwrap_or(said)
            );
        };
        format!(
            "{before}line {} of {name}{}",
            line - first + 1,
            &rest[digits..]
        )
    }
}

pub(super) type NamedFaces = BTreeMap<String, Vec<FaceId>>;

pub(super) fn split_history(found: NamedFaces) -> (NamedFaces, FaceOrigins) {
    let mut origins = FaceOrigins::new();
    let mut regions = NamedFaces::new();
    for (name, faces) in found {
        match name.strip_prefix(HISTORY) {
            Some(origin) => {
                origins.extend(faces.into_iter().map(|face| (face, origin.to_owned())));
            }
            None => {
                regions.insert(name, faces);
            }
        }
    }
    (regions, origins)
}

#[cfg(test)]
mod tests {
    use super::super::Parameter;
    use super::*;

    #[test]
    fn an_error_names_the_line_of_the_feature_and_not_of_the_joined_source() {
        let mut part = Part {
            source: "part = Box(width, 2, 3)".into(),
            ..Part::default()
        };
        part.parameters.insert(
            "width".into(),
            Parameter {
                unit: "mm".into(),
                min: 1.,
                max: 9.,
                value: 4.,
            },
        );
        part.features.push(Feature {
            name: "hole".into(),
            source: "radius = 1\npart -= Cylinder(radus, 9)".into(),
        });
        let composed = part.compose().unwrap();
        let line = 1 + composed
            .text
            .lines()
            .position(|line| line.contains("radus"))
            .unwrap();
        assert_eq!(
            composed.explain(&format!("NameError in line {line}: radus is not defined")),
            "NameError in line 2 of feature hole: radus is not defined"
        );
        assert_eq!(
            composed.explain("refused: line 1: ValueError: lid and base overlap"),
            "refused: lid and base overlap"
        );
        assert_eq!(composed.values["width"], 4.);
        part.parameters.get_mut("width").unwrap().value = 10.;
        let error = part.compose().unwrap_err().to_string();
        assert!(error.contains("outside its range"), "{error}");
    }
}
