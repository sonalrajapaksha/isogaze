use super::{Card, ImportedElement, ImportedNode};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Default, Debug, Serialize)]
pub struct Geometry {
    pub nodes: Vec<ImportedNode>,
    pub elements: Vec<ImportedElement>,
    pub material_by_element: BTreeMap<u64, u64>,
    pub components: BTreeMap<String, Vec<i64>>,
    pub material_properties: BTreeMap<String, BTreeMap<String, f64>>,
}

fn width(format: &str, code: char) -> Option<usize> {
    let format = format.to_ascii_lowercase();
    let after = format.split_once(code)?.1;
    let digits = after.bytes().take_while(u8::is_ascii_digit).count();
    after[..digits]
        .parse::<usize>()
        .ok()
        .filter(|&value| (1..=64).contains(&value))
}

fn number(s: &str) -> Option<f64> {
    s.trim()
        .replace(['D', 'd'], "E")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

fn fields(record: &str, size: usize) -> impl Iterator<Item = &str> {
    record
        .as_bytes()
        .chunks(size)
        .filter_map(|v| std::str::from_utf8(v).ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

fn nodes(card: &Card, geometry: &mut Geometry) -> Result<(), String> {
    let (format, data) = card.records.split_first().ok_or("NBLOCK without format")?;
    let size = width(format, 'i').ok_or("Missing integer width in NBLOCK")?;
    let real = width(format, 'e')
        .or_else(|| width(format, 'd'))
        .ok_or("Missing coordinate width")?;
    let columns = if card.header.to_ascii_uppercase().contains("SOLID") {
        3
    } else {
        1
    };
    let mut offset = 0usize;
    let mut remaining = columns;
    for descriptor in format
        .to_ascii_lowercase()
        .trim_matches(['(', ')'])
        .split(',')
    {
        let Some((repeat, _)) = descriptor.trim().split_once('i') else {
            break;
        };
        let repeat = if repeat.is_empty() {
            1
        } else {
            repeat
                .parse::<usize>()
                .map_err(|_| "Bad integer repeat in NBLOCK")?
        };
        let consumed = remaining.min(repeat);
        offset += consumed * width(descriptor, 'i').ok_or("Bad integer descriptor in NBLOCK")?;
        remaining -= consumed;
        if remaining == 0 {
            break;
        }
    }
    if remaining != 0 {
        return Err("Missing NBLOCK integer columns".into());
    }
    for row in data {
        if row.trim_start().starts_with("-1") {
            break;
        }
        let node = row
            .get(..size)
            .and_then(|s| s.trim().parse::<u64>().ok())
            .filter(|id| *id > 0)
            .ok_or("Invalid NBLOCK label")?;
        let coords = row.get(offset..).ok_or("Short NBLOCK record")?;
        let mut point = [0.; 3];
        for (axis, field) in coords.as_bytes().chunks(real).take(3).enumerate() {
            let field = std::str::from_utf8(field).map_err(|_| "Invalid fixed-width coordinate")?;
            if !field.trim().is_empty() {
                point[axis] = number(field).ok_or("Invalid coordinate in NBLOCK")?;
            }
        }
        geometry.nodes.push(ImportedNode {
            id: node,
            coords: point,
        });
    }
    Ok(())
}

fn elements(
    card: &Card,
    geometry: &mut Geometry,
    types: &BTreeMap<u64, String>,
) -> Result<(), String> {
    if !card.header.to_ascii_uppercase().contains("SOLID") {
        return Err("The element archive uses a non-solid EBLOCK layout".into());
    }
    let (format, data) = card.records.split_first().ok_or("EBLOCK without format")?;
    let size = width(format, 'i').ok_or("Missing integer width in EBLOCK")?;
    let mut pending = Vec::new();
    for row in data {
        if row.trim_start().starts_with("-1") {
            break;
        }
        for field in fields(row, size) {
            pending.push(
                field
                    .parse::<u64>()
                    .map_err(|_| "Malformed element record")?,
            );
        }
        if pending.len() < 11 {
            return Err("Short EBLOCK header".into());
        }
        let length = usize::try_from(pending[8])
            .ok()
            .filter(|&n| (1..=512).contains(&n))
            .ok_or("Unsupported element node count")?;
        if pending.len() < 11 + length {
            continue;
        }
        if pending.len() != 11 + length {
            return Err("Element connectivity exceeds the EBLOCK node count".into());
        }
        let id = pending[10];
        let element_type = types
            .get(&pending[1])
            .cloned()
            .unwrap_or_else(|| format!("ET_{}", pending[1]));
        geometry.material_by_element.insert(id, pending[0]);
        geometry.elements.push(ImportedElement {
            id,
            element_type,
            nodes: pending[11..].to_vec(),
        });
        pending.clear();
    }
    if !pending.is_empty() {
        return Err("Incomplete EBLOCK continuation".into());
    }
    Ok(())
}

pub(super) fn decode(cards: &[Card], warnings: &mut Vec<String>) -> Geometry {
    let mut geometry = Geometry::default();
    let mut types = BTreeMap::new();
    for card in cards {
        let words: Vec<_> = card.header.split(',').map(str::trim).collect();
        match card.keyword.as_str() {
            "ET" if words.len() >= 3 => {
                if let Ok(key) = words[1].parse() {
                    types.insert(key, words[2].to_string());
                }
            }
            "NBLOCK" => {
                if let Err(error) = nodes(card, &mut geometry) {
                    warnings.push(format!("Line {}: {error}", card.line));
                }
            }
            "EBLOCK" => {
                if let Err(error) = elements(card, &mut geometry, &types) {
                    warnings.push(format!("Line {}: {error}", card.line));
                }
            }
            "CMBLOCK" if words.len() >= 4 => {
                let name = format!("{}:{}", words[2], words[1]);
                let Some(size) = card.records.first().and_then(|line| width(line, 'i')) else {
                    warnings.push(format!("Line {}: unknown component layout", card.line));
                    continue;
                };
                let members = card
                    .records
                    .iter()
                    .skip(1)
                    .flat_map(|line| fields(line, size))
                    .filter_map(|v| v.parse::<i64>().ok())
                    .collect::<Vec<_>>();
                if words[3].parse::<usize>().ok() != Some(members.len()) {
                    warnings.push(format!("Line {}: component length mismatch", card.line));
                }
                geometry.components.entry(name).or_default().extend(members);
            }
            "MPDATA" if words.len() > 6 => {
                if let Some(value) = number(words[6]) {
                    geometry
                        .material_properties
                        .entry(words[4].into())
                        .or_default()
                        .insert(format!("{}:{}", words[3], words[5]), value);
                }
            }
            "MP" if words.len() > 3 => {
                if let Some(value) = number(words[3]) {
                    geometry
                        .material_properties
                        .entry(words[2].into())
                        .or_default()
                        .insert(words[1].into(), value);
                }
            }
            _ => {}
        }
    }
    geometry
}

pub(super) fn abaqus(cards: &[Card], warnings: &mut Vec<String>) -> Geometry {
    let mut geometry = Geometry::default();
    for card in cards {
        let property = |key: &str| {
            card.header
                .split(',')
                .skip(1)
                .filter_map(|v| v.split_once('='))
                .find(|(k, _)| k.trim().eq_ignore_ascii_case(key))
                .map(|(_, v)| v.trim().to_ascii_uppercase())
        };
        match card.keyword.as_str() {
            "*NODE" => {
                let set = property("NSET");
                for (row, record) in card.records.iter().enumerate() {
                    let data: Vec<_> = record.split(',').map(str::trim).collect();
                    if let [n, x, y, z, ..] = data[..]
                        && let (Ok(id), Some(x), Some(y), Some(z)) =
                            (n.parse::<u64>(), number(x), number(y), number(z))
                    {
                        geometry.nodes.push(ImportedNode {
                            id,
                            coords: [x, y, z],
                        });
                        if let Some(name) = &set {
                            geometry
                                .components
                                .entry(format!("NODE:{name}"))
                                .or_default()
                                .push(id as i64);
                        }
                    } else {
                        warnings.push(format!(
                            "Line {} node record {} needs three Cartesian coordinates",
                            card.line,
                            row + 1
                        ));
                    }
                }
            }
            "*ELEMENT" => {
                let element_type = property("TYPE").unwrap_or_default();
                let set = property("ELSET");
                let mut pending = Vec::new();
                for record in &card.records {
                    for field in record.trim_end_matches(',').split(',') {
                        if let Ok(label) = field.trim().parse::<u64>() {
                            pending.push(label);
                        } else {
                            warnings
                                .push(format!("Line {}: invalid connectivity label", card.line));
                            pending.clear();
                            break;
                        }
                    }
                    if pending.len() > 513 {
                        warnings.push(format!("Line {}: overlong connectivity", card.line));
                        pending.clear();
                        break;
                    }
                    if record.ends_with(',') {
                        continue;
                    }
                    if let [id, nodes @ ..] = pending.as_slice()
                        && !nodes.is_empty()
                    {
                        geometry.elements.push(ImportedElement {
                            id: *id,
                            element_type: element_type.clone(),
                            nodes: nodes.to_vec(),
                        });
                        if let Some(name) = &set {
                            geometry
                                .components
                                .entry(format!("ELEM:{name}"))
                                .or_default()
                                .push(*id as i64);
                        }
                    }
                    pending.clear();
                }
                if !pending.is_empty() {
                    warnings.push(format!("Line {}: incomplete connectivity", card.line));
                }
            }
            "*NSET" | "*ELSET" => {
                if let Some(name) = property(&card.keyword[1..]) {
                    let kind = if card.keyword == "*NSET" {
                        "NODE"
                    } else {
                        "ELEM"
                    };
                    let key = format!("{kind}:{name}");
                    let generate = card
                        .header
                        .split(',')
                        .any(|v| v.trim().eq_ignore_ascii_case("generate"));
                    match super::convert::labels(card, generate) {
                        Ok(values) => geometry
                            .components
                            .entry(key)
                            .or_default()
                            .extend(values.into_iter().map(|v| v as i64)),
                        Err(reason) => warnings.push(format!("Line {}: {reason}", card.line)),
                    }
                }
            }
            _ => {}
        }
    }
    geometry
}
