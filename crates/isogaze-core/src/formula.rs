use std::f64::consts::{E, PI};
use thiserror::Error;

const LONGEST: usize = 4096;
const DEEPEST: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{message} at character {position}")]
pub struct FormulaError {
    pub position: usize,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Number,
    Vector,
}

impl Shape {
    pub fn components(self) -> usize {
        match self {
            Self::Number => 1,
            Self::Vector => 3,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Number => "a number",
            Self::Vector => "a vector",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    Number(f64),
    Vector([f64; 3]),
}

impl Value {
    pub fn parts(&self) -> &[f64] {
        match self {
            Self::Number(number) => std::slice::from_ref(number),
            Self::Vector(vector) => vector,
        }
    }

    fn number(self) -> f64 {
        match self {
            Self::Number(number) => number,
            Self::Vector(_) => f64::NAN,
        }
    }

    fn vector(self) -> [f64; 3] {
        match self {
            Self::Number(_) => [f64::NAN; 3],
            Self::Vector(vector) => vector,
        }
    }
}

pub trait Names {
    fn components(&self, field: &str) -> Option<usize>;
}

pub trait Place {
    fn position(&self) -> [f64; 3];
    fn part(&self, field: usize, component: usize) -> f64;
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Binary {
    Add,
    Subtract,
    Multiply,
    Divide,
    Power,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    Equal,
    NotEqual,
    And,
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Of1 {
    Sqrt,
    Abs,
    Exp,
    Ln,
    Log10,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Sinh,
    Cosh,
    Tanh,
    Floor,
    Ceil,
    Round,
    Sign,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Of2 {
    Min,
    Max,
    Atan2,
    Power,
}

#[derive(Debug, Clone, PartialEq)]
enum Term {
    Constant(f64),
    Position,
    Coordinate(usize),
    Field { field: usize, shape: Shape },
    Component { field: usize, component: usize },
    Part(Box<Term>, usize),
    Negate(Box<Term>),
    Not(Box<Term>),
    Binary(Binary, Box<[Term; 2]>),
    Of1(Of1, Box<Term>),
    Of2(Of2, Box<[Term; 2]>),
    If(Box<[Term; 3]>),
    Vector(Box<[Term; 3]>),
    Dot(Box<[Term; 2]>),
    Cross(Box<[Term; 2]>),
    Magnitude(Box<Term>),
    Unit(Box<Term>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Formula {
    term: Term,
    shape: Shape,
    fields: Vec<String>,
}

impl Formula {
    pub fn parse(text: &str, names: &impl Names) -> Result<Self, FormulaError> {
        if text.chars().count() > LONGEST {
            return Err(FormulaError {
                position: LONGEST + 1,
                message: format!("the formula is longer than {LONGEST} characters"),
            });
        }
        let mut parser = Parser {
            tokens: tokens(text)?,
            next: 0,
            end: text.chars().count() + 1,
            depth: 0,
            names,
            fields: Vec::new(),
        };
        let (term, shape) = parser.expression(0)?;
        if let Some((position, token)) = parser.peek() {
            return Err(FormulaError {
                position: *position,
                message: format!("expected an operator, found {}", token.text()),
            });
        }
        Ok(Self {
            term,
            shape,
            fields: parser.fields,
        })
    }

    pub fn check_words(text: &str) -> Result<(), FormulaError> {
        struct Anything;
        impl Names for Anything {
            fn components(&self, _: &str) -> Option<usize> {
                None
            }
        }
        match Self::parse(text, &Anything) {
            Err(error) if !error.message.starts_with(UNKNOWN) => Err(error),
            _ => Ok(()),
        }
    }

    pub fn shape(&self) -> Shape {
        self.shape
    }

    pub fn fields(&self) -> &[String] {
        &self.fields
    }

    pub fn evaluate(&self, place: &impl Place) -> Value {
        evaluate(&self.term, place)
    }
}

const UNKNOWN: &str = "there is no field or function named";

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    Word(String),
    Quoted(String),
    Symbol(&'static str),
}

impl Token {
    fn text(&self) -> String {
        match self {
            Self::Number(number) => format!("{number}"),
            Self::Word(word) => format!("'{word}'"),
            Self::Quoted(name) => format!("\"{name}\""),
            Self::Symbol(symbol) => format!("'{symbol}'"),
        }
    }
}

const SYMBOLS: [&str; 19] = [
    "<=", ">=", "==", "!=", "&&", "||", "+", "-", "*", "/", "^", "(", ")", ",", "<", ">", "!", ".",
    "=",
];

fn tokens(text: &str) -> Result<Vec<(usize, Token)>, FormulaError> {
    let characters: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at < characters.len() {
        let position = at + 1;
        let first = characters[at];
        if first.is_whitespace() {
            at += 1;
        } else if first.is_ascii_digit()
            || (first == '.'
                && characters.get(at + 1).is_some_and(char::is_ascii_digit)
                && !matches!(
                    found.last(),
                    Some((_, Token::Word(_) | Token::Quoted(_) | Token::Symbol(")")))
                ))
        {
            let start = at;
            let follows_a_dot = matches!(found.last(), Some((_, Token::Symbol("."))));
            let digits = |at: &mut usize| {
                while characters.get(*at).is_some_and(char::is_ascii_digit) {
                    *at += 1;
                }
            };
            digits(&mut at);
            if !follows_a_dot {
                if characters.get(at) == Some(&'.') {
                    at += 1;
                    digits(&mut at);
                }
                if matches!(characters.get(at), Some('e' | 'E')) {
                    let signed = matches!(characters.get(at + 1), Some('+' | '-'));
                    let exponent = at + 1 + usize::from(signed);
                    if characters.get(exponent).is_some_and(char::is_ascii_digit) {
                        at = exponent;
                        digits(&mut at);
                    }
                }
            }
            let digits: String = characters[start..at].iter().collect();
            let number = digits.parse().map_err(|_| FormulaError {
                position,
                message: format!("'{digits}' is not a number"),
            })?;
            found.push((position, Token::Number(number)));
        } else if first.is_alphabetic() || first == '_' {
            let start = at;
            while characters
                .get(at)
                .is_some_and(|next| next.is_alphanumeric() || *next == '_')
            {
                at += 1;
            }
            found.push((
                position,
                Token::Word(characters[start..at].iter().collect()),
            ));
        } else if first == '"' {
            let start = at + 1;
            let length = characters[start..]
                .iter()
                .position(|next| *next == '"')
                .ok_or_else(|| FormulaError {
                    position,
                    message: "the closing quotation mark is missing".into(),
                })?;
            at = start + length + 1;
            found.push((
                position,
                Token::Quoted(characters[start..start + length].iter().collect()),
            ));
        } else {
            let symbol = SYMBOLS
                .into_iter()
                .find(|symbol| {
                    symbol
                        .chars()
                        .enumerate()
                        .all(|(ahead, part)| characters.get(at + ahead) == Some(&part))
                })
                .ok_or_else(|| FormulaError {
                    position,
                    message: format!("'{first}' has no meaning here"),
                })?;
            if symbol == "=" {
                return Err(FormulaError {
                    position,
                    message: "use '==' to compare".into(),
                });
            }
            at += symbol.len();
            found.push((position, Token::Symbol(symbol)));
        }
    }
    Ok(found)
}

struct Parser<'a, N> {
    tokens: Vec<(usize, Token)>,
    next: usize,
    end: usize,
    depth: usize,
    names: &'a N,
    fields: Vec<String>,
}

type Parsed = Result<(Term, Shape), FormulaError>;

fn binary(symbol: &str) -> Option<(Binary, u8, u8)> {
    Some(match symbol {
        "||" => (Binary::Or, 1, 2),
        "&&" => (Binary::And, 3, 4),
        "<" => (Binary::Less, 5, 6),
        "<=" => (Binary::LessOrEqual, 5, 6),
        ">" => (Binary::Greater, 5, 6),
        ">=" => (Binary::GreaterOrEqual, 5, 6),
        "==" => (Binary::Equal, 5, 6),
        "!=" => (Binary::NotEqual, 5, 6),
        "+" => (Binary::Add, 7, 8),
        "-" => (Binary::Subtract, 7, 8),
        "*" => (Binary::Multiply, 9, 10),
        "/" => (Binary::Divide, 9, 10),
        "^" => (Binary::Power, 14, 13),
        _ => return None,
    })
}

const SIGN_STRENGTH: u8 = 11;

impl<N: Names> Parser<'_, N> {
    fn peek(&self) -> Option<&(usize, Token)> {
        self.tokens.get(self.next)
    }

    fn position(&self) -> usize {
        self.peek().map_or(self.end, |(position, _)| *position)
    }

    fn fail<T>(&self, position: usize, message: impl Into<String>) -> Result<T, FormulaError> {
        Err(FormulaError {
            position,
            message: message.into(),
        })
    }

    fn take(&mut self, symbol: &str) -> bool {
        let is_next = matches!(self.peek(), Some((_, Token::Symbol(next))) if *next == symbol);
        self.next += usize::from(is_next);
        is_next
    }

    fn expect(&mut self, symbol: &str) -> Result<(), FormulaError> {
        if self.take(symbol) {
            return Ok(());
        }
        let found = self
            .peek()
            .map_or("the end of the formula".to_owned(), |(_, token)| {
                token.text()
            });
        self.fail(
            self.position(),
            format!("expected '{symbol}', found {found}"),
        )
    }

    fn expression(&mut self, weakest: u8) -> Parsed {
        self.depth += 1;
        if self.depth > DEEPEST {
            return self.fail(self.position(), "the formula is nested too deeply");
        }
        let mut left = self.operand()?;
        let mut links = 0;
        while let Some((position, Token::Symbol(symbol))) = self.peek() {
            let position = *position;
            let Some((operator, before, after)) = binary(symbol) else {
                break;
            };
            if before < weakest {
                break;
            }
            links += 1;
            if links + self.depth > DEEPEST * 4 {
                return self.fail(position, "the formula has too many operators in one row");
            }
            self.next += 1;
            let right = self.expression(after)?;
            left = self.combine(position, operator, left, right)?;
        }
        self.depth -= 1;
        Ok(left)
    }

    fn combine(
        &self,
        position: usize,
        operator: Binary,
        (left, left_shape): (Term, Shape),
        (right, right_shape): (Term, Shape),
    ) -> Parsed {
        use Shape::{Number, Vector};
        let shape = match (operator, left_shape, right_shape) {
            (_, Number, Number) => Number,
            (Binary::Add | Binary::Subtract, Vector, Vector)
            | (Binary::Multiply | Binary::Divide, Vector, Number)
            | (Binary::Multiply, Number, Vector) => Vector,
            (Binary::Multiply, Vector, Vector) => {
                return self.fail(position, "use dot or cross to multiply two vectors");
            }
            _ => {
                return self.fail(
                    position,
                    format!(
                        "this operator cannot join {} and {}",
                        left_shape.name(),
                        right_shape.name()
                    ),
                );
            }
        };
        Ok((Term::Binary(operator, Box::new([left, right])), shape))
    }

    fn operand(&mut self) -> Parsed {
        let position = self.position();
        for (symbol, is_not) in [("-", false), ("!", true)] {
            if self.take(symbol) {
                let (term, shape) = self.expression(SIGN_STRENGTH)?;
                if is_not {
                    if shape == Shape::Vector {
                        return self.fail(position, "'!' needs a number, not a vector");
                    }
                    return Ok((Term::Not(Box::new(term)), shape));
                }
                return Ok((Term::Negate(Box::new(term)), shape));
            }
        }
        if self.take("+") {
            return self.expression(SIGN_STRENGTH);
        }
        let mut found = self.atom()?;
        while self.take(".") {
            found = self.part_of(found)?;
        }
        Ok(found)
    }

    fn part_of(&mut self, (term, shape): (Term, Shape)) -> Parsed {
        let position = self.position();
        let component = match self.peek() {
            Some((_, Token::Word(word))) => match word.as_str() {
                "x" | "X" => Some(0),
                "y" | "Y" => Some(1),
                "z" | "Z" => Some(2),
                _ => None,
            },
            Some((_, Token::Number(number))) if number.fract() == 0.0 => Some(*number as usize),
            _ => None,
        };
        let Some(component) = component else {
            return self.fail(position, "expected x, y, z or a component number after '.'");
        };
        if shape != Shape::Vector || component > 2 {
            return self.fail(position, "only a vector has the components x, y and z");
        }
        self.next += 1;
        Ok((Term::Part(Box::new(term), component), Shape::Number))
    }

    fn atom(&mut self) -> Parsed {
        let position = self.position();
        let Some((_, token)) = self.peek().cloned() else {
            return self.fail(position, "the formula ends too early");
        };
        self.next += 1;
        match token {
            Token::Number(number) => Ok((Term::Constant(number), Shape::Number)),
            Token::Symbol("(") => {
                let inside = self.expression(0)?;
                self.expect(")")?;
                Ok(inside)
            }
            Token::Symbol(symbol) => {
                self.fail(position, format!("expected a value, found '{symbol}'"))
            }
            Token::Quoted(name) => self.field(position, &name),
            Token::Word(word) => {
                if self.take("(") {
                    return self.call(position, &word);
                }
                match word.as_str() {
                    "x" => Ok((Term::Coordinate(0), Shape::Number)),
                    "y" => Ok((Term::Coordinate(1), Shape::Number)),
                    "z" => Ok((Term::Coordinate(2), Shape::Number)),
                    "coords" => Ok((Term::Position, Shape::Vector)),
                    "pi" => Ok((Term::Constant(PI), Shape::Number)),
                    "e" if self.names.components("e").is_none() => {
                        Ok((Term::Constant(E), Shape::Number))
                    }
                    _ => self.field(position, &word),
                }
            }
        }
    }

    fn field(&mut self, position: usize, name: &str) -> Parsed {
        let Some(components) = self.names.components(name) else {
            return self.fail(position, format!("{UNKNOWN} '{name}'"));
        };
        let field = self
            .fields
            .iter()
            .position(|known| known == name)
            .unwrap_or_else(|| {
                self.fields.push(name.to_owned());
                self.fields.len() - 1
            });
        match components {
            1 => Ok((
                Term::Field {
                    field,
                    shape: Shape::Number,
                },
                Shape::Number,
            )),
            3 => Ok((
                Term::Field {
                    field,
                    shape: Shape::Vector,
                },
                Shape::Vector,
            )),
            _ => {
                let chosen = if self.take(".") {
                    match self.peek() {
                        Some((_, Token::Number(number)))
                            if number.fract() == 0.0 && (*number as usize) < components =>
                        {
                            Some(*number as usize)
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                let Some(component) = chosen else {
                    return self.fail(
                        position,
                        format!(
                            "'{name}' has {components} components; choose one with .0 to .{}",
                            components - 1
                        ),
                    );
                };
                self.next += 1;
                Ok((Term::Component { field, component }, Shape::Number))
            }
        }
    }

    fn call(&mut self, position: usize, name: &str) -> Parsed {
        let mut given = Vec::new();
        if !self.take(")") {
            loop {
                given.push((self.position(), self.expression(0)?));
                if !self.take(",") {
                    break;
                }
            }
            self.expect(")")?;
        }
        let of1 = |function| Some(Term::Of1(function, Box::new(Term::Constant(0.0))));
        let simple = match name {
            "sqrt" => of1(Of1::Sqrt),
            "abs" => of1(Of1::Abs),
            "exp" => of1(Of1::Exp),
            "ln" => of1(Of1::Ln),
            "log10" => of1(Of1::Log10),
            "sin" => of1(Of1::Sin),
            "cos" => of1(Of1::Cos),
            "tan" => of1(Of1::Tan),
            "asin" => of1(Of1::Asin),
            "acos" => of1(Of1::Acos),
            "atan" => of1(Of1::Atan),
            "sinh" => of1(Of1::Sinh),
            "cosh" => of1(Of1::Cosh),
            "tanh" => of1(Of1::Tanh),
            "floor" => of1(Of1::Floor),
            "ceil" => of1(Of1::Ceil),
            "round" => of1(Of1::Round),
            "sign" => of1(Of1::Sign),
            _ => None,
        };
        use Shape::{Number, Vector};
        if let Some(Term::Of1(function, _)) = simple {
            let [term] = self.arguments(position, name, given, [Number])?;
            return Ok((Term::Of1(function, Box::new(term)), Number));
        }
        let of2 = match name {
            "min" => Some(Of2::Min),
            "max" => Some(Of2::Max),
            "atan2" => Some(Of2::Atan2),
            "pow" => Some(Of2::Power),
            _ => None,
        };
        if let Some(function) = of2 {
            let terms = self.arguments(position, name, given, [Number; 2])?;
            return Ok((Term::Of2(function, Box::new(terms)), Number));
        }
        match name {
            "mag" => {
                let [term] = self.arguments(position, name, given, [Vector])?;
                Ok((Term::Magnitude(Box::new(term)), Number))
            }
            "unit" => {
                let [term] = self.arguments(position, name, given, [Vector])?;
                Ok((Term::Unit(Box::new(term)), Vector))
            }
            "dot" => {
                let terms = self.arguments(position, name, given, [Vector; 2])?;
                Ok((Term::Dot(Box::new(terms)), Number))
            }
            "cross" => {
                let terms = self.arguments(position, name, given, [Vector; 2])?;
                Ok((Term::Cross(Box::new(terms)), Vector))
            }
            "vec" => {
                let terms = self.arguments(position, name, given, [Number; 3])?;
                Ok((Term::Vector(Box::new(terms)), Vector))
            }
            "if" => {
                let shape = given.get(1).map_or(Number, |(_, (_, shape))| *shape);
                let terms = self.arguments(position, name, given, [Number, shape, shape])?;
                Ok((Term::If(Box::new(terms)), shape))
            }
            _ => self.fail(position, format!("{UNKNOWN} '{name}'")),
        }
    }

    fn arguments<const COUNT: usize>(
        &self,
        position: usize,
        name: &str,
        given: Vec<(usize, (Term, Shape))>,
        needed: [Shape; COUNT],
    ) -> Result<[Term; COUNT], FormulaError> {
        if given.len() != COUNT {
            let plural = if COUNT == 1 { "" } else { "s" };
            return self.fail(
                position,
                format!("{name} needs {COUNT} value{plural}, found {}", given.len()),
            );
        }
        let mut terms = Vec::with_capacity(COUNT);
        for ((at, (term, shape)), needed) in given.into_iter().zip(needed) {
            if shape != needed {
                return self.fail(
                    at,
                    format!(
                        "{name} needs {} here, found {}",
                        needed.name(),
                        shape.name()
                    ),
                );
            }
            terms.push(term);
        }
        terms
            .try_into()
            .or_else(|_| self.fail(position, format!("{name} has the wrong number of values")))
    }
}

fn dot([a, b, c]: [f64; 3], [x, y, z]: [f64; 3]) -> f64 {
    a * x + b * y + c * z
}

fn truth(is_true: bool) -> f64 {
    f64::from(u8::from(is_true))
}

fn evaluate(term: &Term, place: &impl Place) -> Value {
    let number = |term: &Term| evaluate(term, place).number();
    let vector = |term: &Term| evaluate(term, place).vector();
    match term {
        Term::Constant(value) => Value::Number(*value),
        Term::Position => Value::Vector(place.position()),
        Term::Coordinate(axis) => Value::Number(place.position()[*axis]),
        Term::Field { field, shape } => match shape {
            Shape::Number => Value::Number(place.part(*field, 0)),
            Shape::Vector => Value::Vector(std::array::from_fn(|axis| place.part(*field, axis))),
        },
        Term::Component { field, component } => Value::Number(place.part(*field, *component)),
        Term::Part(term, component) => Value::Number(vector(term)[*component]),
        Term::Negate(term) => match evaluate(term, place) {
            Value::Number(value) => Value::Number(-value),
            Value::Vector(value) => Value::Vector(value.map(|part| -part)),
        },
        Term::Not(term) => {
            let value = number(term);
            Value::Number(if value.is_nan() {
                f64::NAN
            } else {
                truth(value == 0.0)
            })
        }
        Term::Binary(operator, terms) => {
            let [left, right] = [&terms[0], &terms[1]].map(|term| evaluate(term, place));
            join(*operator, left, right)
        }
        Term::Of1(function, term) => {
            let value = number(term);
            Value::Number(match function {
                Of1::Sqrt => value.sqrt(),
                Of1::Abs => value.abs(),
                Of1::Exp => value.exp(),
                Of1::Ln => value.ln(),
                Of1::Log10 => value.log10(),
                Of1::Sin => value.sin(),
                Of1::Cos => value.cos(),
                Of1::Tan => value.tan(),
                Of1::Asin => value.asin(),
                Of1::Acos => value.acos(),
                Of1::Atan => value.atan(),
                Of1::Sinh => value.sinh(),
                Of1::Cosh => value.cosh(),
                Of1::Tanh => value.tanh(),
                Of1::Floor => value.floor(),
                Of1::Ceil => value.ceil(),
                Of1::Round => value.round(),
                Of1::Sign if value == 0.0 => 0.0,
                Of1::Sign => value.signum(),
            })
        }
        Term::Of2(function, terms) => {
            let [a, b] = [&terms[0], &terms[1]].map(number);
            Value::Number(match function {
                _ if a.is_nan() || b.is_nan() => f64::NAN,
                Of2::Min => a.min(b),
                Of2::Max => a.max(b),
                Of2::Atan2 => a.atan2(b),
                Of2::Power => a.powf(b),
            })
        }
        Term::If(terms) => {
            let condition = number(&terms[0]);
            let chosen = evaluate(&terms[if condition != 0.0 { 1 } else { 2 }], place);
            match chosen {
                Value::Number(_) if condition.is_nan() => Value::Number(f64::NAN),
                Value::Vector(_) if condition.is_nan() => Value::Vector([f64::NAN; 3]),
                chosen => chosen,
            }
        }
        Term::Vector(terms) => Value::Vector([&terms[0], &terms[1], &terms[2]].map(number)),
        Term::Dot(terms) => Value::Number(dot(vector(&terms[0]), vector(&terms[1]))),
        Term::Cross(terms) => {
            let ([a, b, c], [x, y, z]) = (vector(&terms[0]), vector(&terms[1]));
            Value::Vector([b * z - c * y, c * x - a * z, a * y - b * x])
        }
        Term::Magnitude(term) => {
            let value = vector(term);
            Value::Number(dot(value, value).sqrt())
        }
        Term::Unit(term) => {
            let value = vector(term);
            let length = dot(value, value).sqrt();
            Value::Vector(value.map(|part| part / length))
        }
    }
}

fn join(operator: Binary, left: Value, right: Value) -> Value {
    let part = |a: f64, b: f64| match operator {
        Binary::Add => a + b,
        Binary::Subtract => a - b,
        Binary::Multiply => a * b,
        Binary::Divide => a / b,
        Binary::Power => a.powf(b),
        _ if a.is_nan() || b.is_nan() => f64::NAN,
        Binary::Less => truth(a < b),
        Binary::LessOrEqual => truth(a <= b),
        Binary::Greater => truth(a > b),
        Binary::GreaterOrEqual => truth(a >= b),
        Binary::Equal => truth(a == b),
        Binary::NotEqual => truth(a != b),
        Binary::And => truth(a != 0.0 && b != 0.0),
        Binary::Or => truth(a != 0.0 || b != 0.0),
    };
    match (left, right) {
        (Value::Number(a), Value::Number(b)) => Value::Number(part(a, b)),
        (Value::Vector(a), Value::Vector(b)) => {
            Value::Vector(std::array::from_fn(|axis| part(a[axis], b[axis])))
        }
        (Value::Vector(a), Value::Number(b)) => Value::Vector(a.map(|value| part(value, b))),
        (Value::Number(a), Value::Vector(b)) => Value::Vector(b.map(|value| part(a, value))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Sample;

    impl Names for Sample {
        fn components(&self, field: &str) -> Option<usize> {
            match field {
                "p" | "wall shear" => Some(1),
                "U" => Some(3),
                "G" => Some(9),
                _ => None,
            }
        }
    }

    struct Here<'a>(&'a Formula);

    impl Place for Here<'_> {
        fn position(&self) -> [f64; 3] {
            [1.0, 2.0, 3.0]
        }

        fn part(&self, field: usize, component: usize) -> f64 {
            match self.0.fields()[field].as_str() {
                "p" => 5.0,
                "wall shear" => 7.0,
                "U" => [3.0, 0.0, 4.0][component],
                _ => component as f64,
            }
        }
    }

    fn value(text: &str) -> Value {
        let formula =
            Formula::parse(text, &Sample).unwrap_or_else(|error| panic!("{text}: {error}"));
        formula.evaluate(&Here(&formula))
    }

    fn failure(text: &str) -> (usize, String) {
        let error = Formula::parse(text, &Sample).unwrap_err();
        (error.position, error.message)
    }

    #[test]
    fn numbers_follow_the_usual_order_of_operations() {
        for (text, expected) in [
            ("1 + 2 * 3", 7.0),
            ("(1 + 2) * 3", 9.0),
            ("2 ^ 3 ^ 2", 512.0),
            ("-2 ^ 2", -4.0),
            ("2 ^ -1", 0.5),
            ("8 / 4 / 2", 1.0),
            ("10 - 4 - 3", 3.0),
            ("1.5e2 + .5", 150.5),
            ("p > 4 && x == 1", 1.0),
            ("!(p > 4) || z < 0", 0.0),
            ("1 + 1 < 3", 1.0),
            ("if(p >= 5, 10, 20)", 10.0),
            ("min(p, 2) + max(x, z)", 5.0),
            ("sqrt(16) + abs(-1) + ln(e) + log10(100)", 8.0),
            ("cos(pi) + atan2(0, 1)", -1.0),
            ("\"wall shear\" * 2", 14.0),
            ("mag(U)", 5.0),
            ("U.x + U.2", 7.0),
            ("dot(U, coords)", 15.0),
            ("cross(U, coords).y", -5.0),
            ("G.7 + sign(-3) + round(1.6)", 8.0),
            ("mag(unit(U))", 1.0),
        ] {
            let Value::Number(found) = value(text) else {
                panic!("{text} is not a number");
            };
            assert!((found - expected).abs() < 1e-12, "{text}: {found}");
        }
        assert_eq!(
            value("2 * U + vec(1, y, 0) / 2 - -U"),
            Value::Vector([9.5, 1.0, 12.0])
        );
        assert_eq!(value("if(0, U, coords)"), Value::Vector([1.0, 2.0, 3.0]));
    }

    #[test]
    fn a_condition_that_is_not_a_number_gives_no_number() {
        for text in [
            "if(sqrt(-1), 1, 2)",
            "if(sqrt(-1) > 0, 1, 2)",
            "if(!(sqrt(-1) > 0), 1, 2)",
            "!sqrt(-1)",
            "!(0 / 0 == 1)",
        ] {
            let Value::Number(found) = value(text) else {
                panic!("{text} is not a number");
            };
            assert!(found.is_nan(), "{text}: {found}");
        }
        let Value::Vector(found) = value("if(sqrt(-1), U, coords)") else {
            panic!("the shape of the branches was lost");
        };
        assert!(found.iter().all(|part| part.is_nan()));
        assert_eq!(value("!0"), Value::Number(1.0));
        assert_eq!(value("!2"), Value::Number(0.0));
    }

    #[test]
    fn a_wrong_formula_names_the_place_and_the_reason() {
        for (text, position, words) in [
            ("", 1, "ends too early"),
            ("1 +", 4, "ends too early"),
            ("p * (x + 1", 11, "expected ')'"),
            ("2 p", 3, "expected an operator"),
            ("p + T", 5, "named 'T'"),
            ("p + U", 3, "a number and a vector"),
            ("U * U", 3, "dot or cross"),
            ("sqrt(U)", 6, "needs a number"),
            ("dot(U)", 1, "needs 2 values, found 1"),
            ("p.x", 3, "only a vector"),
            ("U.w", 3, "x, y, z"),
            ("G + 1", 1, "9 components"),
            ("p = 3", 3, "=="),
            ("p # 3", 3, "no meaning"),
            ("\"p", 1, "quotation mark"),
            ("run(\"rm\")", 1, "expected"),
        ] {
            if text.starts_with("run") {
                assert!(Formula::parse(text, &Sample).is_err());
                continue;
            }
            let (at, message) = failure(text);
            assert_eq!(at, position, "{text}: {message}");
            assert!(message.contains(words), "{text}: {message}");
        }
    }

    #[test]
    fn a_hostile_formula_is_refused_and_does_not_exhaust_the_stack() {
        for text in [
            "(".repeat(4000),
            "-".repeat(4000),
            "1^".repeat(2000),
            "1+".repeat(2000),
            "1".repeat(5000),
        ] {
            assert!(Formula::parse(&text, &Sample).is_err());
        }
    }

    #[test]
    fn unknown_fields_pass_the_check_that_has_no_dataset() {
        assert!(Formula::check_words("T * 2").is_ok());
        assert_eq!(Formula::check_words("2 *").unwrap_err().position, 4);
    }
}
