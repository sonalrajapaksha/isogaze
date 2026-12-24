use std::collections::HashMap;

use crate::{Association, Field, NumericBuffer};

use super::FormatError;

const INVALID: FormatError = FormatError::Malformed("invalid Gmsh result data");
const MAX_VALUES: usize = 2_000_000;

fn number<T: std::str::FromStr>(token: Option<&str>) -> Result<T, FormatError> {
    token.ok_or(INVALID)?.parse().map_err(|_| INVALID)
}

pub(super) fn fields(
    input: &str,
    nodes: &HashMap<u64, u64>,
    cells: &HashMap<u64, u64>,
) -> Result<Vec<Field>, FormatError> {
    let mut sections = input.lines().map(str::trim).filter(|line| !line.is_empty());
    let mut fields = Vec::new();
    let mut first_frame = None;
    let mut remaining = MAX_VALUES;
    while let Some(section) = sections.next() {
        let (association, tags, end) = match section {
            "$NodeData" => (Association::Point, nodes, "$EndNodeData"),
            "$ElementData" => (Association::Cell, cells, "$EndElementData"),
            _ => continue,
        };
        let mut ended = false;
        let mut rows = sections.by_ref().take_while(|line| {
            ended = *line == end;
            !ended
        });
        let strings: usize = number(rows.next())?;
        let name = rows.next().filter(|_| strings > 0).ok_or(INVALID)?;
        let name = name
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .ok_or(INVALID)?;
        let mut rows = rows.skip(strings - 1);
        let reals: usize = number(rows.next())?;
        let time: f64 = if reals == 0 {
            0.0
        } else {
            number(rows.next())?
        };
        if !time.is_finite() {
            return Err(INVALID);
        }
        let mut rows = rows.skip(reals.saturating_sub(1));
        let integers: usize = number(rows.next())?;
        if integers < 3 {
            return Err(INVALID);
        }
        let step: u64 = number(rows.next())?;
        let components: usize = number(rows.next())?;
        let count: usize = number(rows.next())?;
        let mut rows = rows.skip(integers - 3);
        if *first_frame.get_or_insert((step, time)) != (step, time) {
            rows.for_each(drop);
            if !ended {
                return Err(INVALID);
            }
            continue;
        }
        if !matches!(components, 1 | 3 | 9) || count > tags.len() {
            return Err(INVALID);
        }
        let size = tags
            .len()
            .checked_mul(components)
            .ok_or(FormatError::Limit)?;
        remaining = remaining.checked_sub(size).ok_or(FormatError::Limit)?;
        let mut values = vec![f64::NAN; size];
        let mut seen = vec![false; tags.len()];
        for _ in 0..count {
            let mut row = rows.next().ok_or(INVALID)?.split_ascii_whitespace();
            let tag: u64 = number(row.next())?;
            let index = *tags.get(&tag).ok_or(INVALID)? as usize;
            if std::mem::replace(&mut seen[index], true) {
                return Err(INVALID);
            }
            for value in &mut values[index * components..(index + 1) * components] {
                *value = number(row.next())?;
            }
            if row.next().is_some() {
                return Err(INVALID);
            }
        }
        if rows.next().is_some() || !ended {
            return Err(INVALID);
        }
        fields.push(Field {
            name: name.into(),
            association,
            components,
            values: NumericBuffer::F64(values.into()),
        });
    }
    Ok(fields)
}
