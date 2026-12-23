use crate::{SolveError, mesh::require_region_names};
use std::{collections::BTreeSet, ops::Range};

const COMMANDS: &[&str] = &[
    "BSpline",
    "Bezier",
    "BooleanDifference",
    "BooleanFragments",
    "BooleanIntersection",
    "BooleanUnion",
    "Box",
    "Circle",
    "Coherence",
    "Cone",
    "Curve",
    "Cylinder",
    "Delete",
    "Dilate",
    "Disk",
    "Duplicata",
    "Ellipse",
    "Extrude",
    "Line",
    "Loop",
    "Physical",
    "Plane",
    "Point",
    "Rectangle",
    "Recursive",
    "Rotate",
    "SetFactory",
    "Sphere",
    "Spline",
    "Surface",
    "Symmetry",
    "Torus",
    "Translate",
    "Volume",
    "Wedge",
    "Wire",
];

const FUNCTIONS: &[&str] = &[
    "Acos", "Asin", "Atan", "Atan2", "Cos", "Fabs", "Hypot", "Pi", "Sin", "Sqrt", "Tan",
];

const FACTORIES: &[&str] = &["OpenCASCADE", "Built-in"];

#[derive(Debug, PartialEq, Eq)]
pub(super) struct GeoGeometry {
    pub text: String,
    pub boundaries: BTreeSet<String>,
    pub volumes: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token<'a> {
    Name(&'a str),
    Number(&'a str),
    Text(&'a str),
    Symbol(&'a str),
}

pub(super) fn accept(source: &str) -> Result<GeoGeometry, SolveError> {
    let tokens = tokenize(source)?;
    let mut accepted = GeoGeometry {
        text: String::with_capacity(source.len()),
        boundaries: BTreeSet::new(),
        volumes: BTreeSet::new(),
    };
    for (index, &(line, token)) in tokens.iter().enumerate() {
        let next = |offset: usize| tokens.get(index + offset).map(|&(_, token)| token);
        match token {
            Token::Name(name) => {
                let known = COMMANDS.contains(&name) || FUNCTIONS.contains(&name);
                if !known && !name.starts_with(|first: char| first.is_ascii_lowercase()) {
                    return Err(refuse(
                        line,
                        format!("{name} is outside the accepted geometry commands"),
                    ));
                }
                if name == "Physical" {
                    let (
                        Some(Token::Name(kind)),
                        Some(Token::Symbol("(")),
                        Some(Token::Text(region)),
                    ) = (next(1), next(2), next(3))
                    else {
                        return Err(refuse(
                            line,
                            "a physical group needs a quoted name, as in Physical Surface(\"inlet\")"
                                .into(),
                        ));
                    };
                    let names = match kind {
                        "Surface" => &mut accepted.boundaries,
                        "Volume" => &mut accepted.volumes,
                        _ => {
                            return Err(refuse(
                                line,
                                format!("Physical {kind} is not a boundary or volume region"),
                            ));
                        }
                    };
                    if !names.insert(region.into()) {
                        return Err(refuse(
                            line,
                            format!("physical group {region} is defined twice"),
                        ));
                    }
                }
                accepted.text.push_str(name);
            }
            Token::Text(text) => {
                let before =
                    |offset: usize| index.checked_sub(offset).map(|position| tokens[position].1);
                let factory = before(1) == Some(Token::Symbol("("))
                    && before(2) == Some(Token::Name("SetFactory"))
                    && FACTORIES.contains(&text);
                let group = before(1) == Some(Token::Symbol("("))
                    && before(3) == Some(Token::Name("Physical"));
                if !factory && !group {
                    return Err(refuse(
                        line,
                        "quoted text is accepted only as a physical group name or geometry factory"
                            .into(),
                    ));
                }
                accepted.text.push('"');
                accepted.text.push_str(text);
                accepted.text.push('"');
            }
            Token::Number(text) | Token::Symbol(text) => accepted.text.push_str(text),
        }
        accepted.text.push(if token == Token::Symbol(";") {
            '\n'
        } else {
            ' '
        });
    }
    require_region_names(
        accepted
            .boundaries
            .iter()
            .chain(&accepted.volumes)
            .map(String::as_str),
    )?;
    Ok(accepted)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NamedNumber {
    pub name: String,
    pub number: String,
    pub value: Range<usize>,
}

pub(crate) fn named_numbers(source: &str) -> Result<Vec<NamedNumber>, SolveError> {
    let tokens = tokenize(source)?;
    let token = |index: usize| tokens.get(index).map(|&(_, token)| token);
    let offset = |text: &str| text.as_ptr() as usize - source.as_ptr() as usize;
    let mut found = Vec::new();
    let mut assigned: Vec<&str> = Vec::new();
    let mut depth = 0_usize;
    let mut starts_statement = true;
    for (index, &(_, current)) in tokens.iter().enumerate() {
        match current {
            Token::Symbol("{" | "(" | "[") => depth += 1,
            Token::Symbol("}" | ")" | "]") => depth = depth.saturating_sub(1),
            Token::Name(name)
                if matches!(
                    token(index + 1),
                    Some(Token::Symbol("=" | "+=" | "[" | "("))
                ) =>
            {
                assigned.push(name);
                let sign = match token(index + 2) {
                    Some(Token::Symbol(sign @ "-")) => Some(sign),
                    _ => None,
                };
                let number = index + 2 + usize::from(sign.is_some());
                if starts_statement
                    && depth == 0
                    && token(index + 1) == Some(Token::Symbol("="))
                    && let Some(Token::Number(text)) = token(number)
                    && token(number + 1) == Some(Token::Symbol(";"))
                {
                    found.push(NamedNumber {
                        name: name.into(),
                        number: format!("{}{text}", sign.unwrap_or_default()),
                        value: offset(sign.unwrap_or(text))..offset(text) + text.len(),
                    });
                }
            }
            _ => {}
        }
        starts_statement = depth == 0 && matches!(current, Token::Symbol(";" | "}"));
    }
    found.retain(|number| assigned.iter().filter(|name| **name == number.name).count() == 1);
    Ok(found)
}

fn refuse(line: usize, reason: String) -> SolveError {
    SolveError::InvalidMesh(format!("gmsh geometry line {line}: {reason}"))
}

fn tokenize(source: &str) -> Result<Vec<(usize, Token<'_>)>, SolveError> {
    let mut tokens = Vec::new();
    let mut rest = source;
    let mut line = 1;
    while let Some(first) = rest.chars().next() {
        let (length, token) = if first.is_ascii_whitespace() {
            (1, None)
        } else if rest.starts_with("//") {
            (rest.find('\n').unwrap_or(rest.len()), None)
        } else if let Some(comment) = rest.strip_prefix("/*") {
            let end = comment
                .find("*/")
                .ok_or_else(|| refuse(line, "comment has no end".into()))?;
            (end + 4, None)
        } else if first.is_ascii_alphabetic() {
            let end = span(rest, |letter| {
                letter.is_ascii_alphanumeric() || letter == '_'
            });
            (end, Some(Token::Name(&rest[..end])))
        } else if first.is_ascii_digit() || first == '.' {
            let end = number(rest).ok_or_else(|| refuse(line, "malformed number".into()))?;
            (end, Some(Token::Number(&rest[..end])))
        } else if first == '"' {
            let end = span(&rest[1..], |letter| letter != '"' && letter != '\n');
            if !rest[1 + end..].starts_with('"') {
                return Err(refuse(line, "quoted text has no end".into()));
            }
            (end + 2, Some(Token::Text(&rest[1..=end])))
        } else if rest.starts_with("+=") {
            (2, Some(Token::Symbol(&rest[..2])))
        } else if "(){}[],;:=+-*/^".contains(first) {
            (1, Some(Token::Symbol(&rest[..1])))
        } else {
            return Err(refuse(line, format!("character {first:?} is not accepted")));
        };
        if let Some(token) = token {
            tokens.push((line, token));
        }
        line += rest[..length].matches('\n').count();
        rest = &rest[length..];
    }
    Ok(tokens)
}

fn span(text: &str, accepted: impl Fn(char) -> bool) -> usize {
    text.find(|letter| !accepted(letter)).unwrap_or(text.len())
}

fn number(text: &str) -> Option<usize> {
    let digits = |from: usize| span(&text[from..], |letter| letter.is_ascii_digit());
    let whole = digits(0);
    let mut end = whole;
    if text[end..].starts_with('.') {
        let fraction = digits(end + 1);
        if whole + fraction == 0 {
            return None;
        }
        end += 1 + fraction;
    }
    if text[end..].starts_with(['e', 'E']) {
        let sign = usize::from(text[end + 1..].starts_with(['+', '-']));
        let exponent = digits(end + 1 + sign);
        if exponent == 0 {
            return None;
        }
        end += 1 + sign + exponent;
    }
    Some(end)
}

#[cfg(test)]
mod tests {
    use super::{accept, named_numbers};
    use crate::SolveError;

    #[test]
    fn hostile_statements_are_refused_with_their_line() {
        for statement in [
            "SystemCall \"id > /work/owned\";",
            "System \"id\";",
            "NonBlockingSystemCall \"id\";",
            "Exec \"id\";",
            "Include \"/etc/passwd\";",
            "Merge \"/etc/passwd\";",
            "Merge '/etc/passwd';",
            "ShapeFromFile(\"/etc/passwd\");",
            "x() = ListFromFile(\"/etc/passwd\");",
            "x = GetEnv(\"HOME\");",
            "x = GetNumber(\"a\");",
            "Printf(\"leak\") > \"/work/out\";",
            "Save \"/work/out.msh\";",
            "Print \"/work/out.png\";",
            "OnelabRun(\"client\", \"id\");",
            "Plugin(MathEval).Run;",
            "General.ExecutableFileName = 1;",
            "Mesh 3;",
            "Mesh.MshFileVersion = 1;",
            "Macro a",
            "For i In {1:10}",
            "If(1)",
            "Exit;",
            "systemCall \"id\";",
            "s = \"text\";",
            "SetFactory(\"/etc/passwd\");",
            "x~{1} = 2;",
            "#include",
            "x = 1 \\ 2;",
            "Physical Surface(\"unterminated",
            "/* unterminated",
        ] {
            let error = accept(&format!("Point(1) = {{0, 0, 0}};\n{statement}")).unwrap_err();
            assert!(
                matches!(&error, SolveError::InvalidMesh(message) if message.contains("line 2")),
                "{statement}: {error}"
            );
        }
    }

    #[test]
    fn unusable_physical_groups_are_refused() {
        for statement in [
            "Physical Surface(5) = {1};",
            "Physical Curve(\"edge\") = {1};",
            "Physical Point(\"corner\") = {1};",
            "Physical Surface(\"a\") = {1}; Physical Surface(\"a\") += {2};",
            "Physical Surface(\"a\") = {1}; Physical Volume(\"A\") = {1};",
            "Physical Surface(\"9a\") = {1};",
            "Physical Surface(\"in;let\") = {1};",
        ] {
            assert!(accept(statement).is_err(), "{statement}");
        }
    }

    #[test]
    fn accepted_geometry_is_rebuilt_from_its_tokens() {
        let accepted = accept(
            "// SystemCall \"id\";\nSetFactory(\"OpenCASCADE\"); /* Merge \"x\"; */\n\
             r = .5e-2; Cylinder(1) = {0,0,0, 1.,0,0, r*Cos(Pi/4)};\n\
             Physical Surface(\"inlet\", 7) = {3}; Physical Volume(\"fluid\") = {1};\n\
             out[] = Extrude {0, 0, -1} { Surface{1}; }; x += 1;",
        )
        .unwrap();

        assert!(!accepted.text.contains("SystemCall"));
        assert!(!accepted.text.contains("Merge"));
        assert!(accepted.text.contains("SetFactory ( \"OpenCASCADE\" ) ;"));
        assert!(accepted.text.contains("r = .5e-2 ;"));
        assert!(accepted.text.contains("x += 1 ;"));
        assert_eq!(
            accepted.boundaries.into_iter().collect::<Vec<_>>(),
            ["inlet"]
        );
        assert_eq!(accepted.volumes.into_iter().collect::<Vec<_>>(), ["fluid"]);
    }

    #[test]
    fn only_numbers_assigned_once_by_name_are_parameters() {
        let source = "radius = 5e-3; // length = 9;\nlength=0.03;\ndepth = -1.5;\n\
             twice = 1; twice = 2; grown = 1; grown += 2; derived = 2*radius; list[] = {1};\n\
             list = 4; Point(1) = {inner = 3, 0, 0};\nCylinder(1) = {0,0,0, length,0,0, radius};";
        let found: Vec<_> = named_numbers(source)
            .unwrap()
            .into_iter()
            .map(|number| (number.name, source[number.value].to_owned()))
            .collect();
        assert_eq!(
            found,
            [("radius", "5e-3"), ("length", "0.03"), ("depth", "-1.5")]
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
        );
    }
}
