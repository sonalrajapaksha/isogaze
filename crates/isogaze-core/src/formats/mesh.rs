use std::collections::HashMap;
use std::str::FromStr;

use crate::{Association, Field, NumericBuffer};

use super::{FormatError, MAX_POINTS, Mesh};

const TOKEN: FormatError = FormatError::Malformed("missing or invalid numeric value");
const INDEX: FormatError = FormatError::Malformed("unknown point index");

fn value<T: FromStr>(tokens: &mut dyn Iterator<Item = &str>) -> Result<T, FormatError> {
    tokens.next().ok_or(TOKEN)?.parse().map_err(|_| TOKEN)
}

fn xyz(tokens: &mut dyn Iterator<Item = &str>) -> Result<[f64; 3], FormatError> {
    Ok([value(tokens)?, value(tokens)?, value(tokens)?])
}

fn no_extra(tokens: &mut dyn Iterator<Item = &str>) -> Result<(), FormatError> {
    if tokens.next().is_some() {
        return Err(FormatError::Malformed("unexpected extra values"));
    }
    Ok(())
}

fn text_lines(input: &str) -> impl Iterator<Item = &str> {
    input
        .lines()
        .map(|line| line.split('#').next().unwrap_or("").trim())
        .filter(|line| !line.is_empty())
}

pub(super) fn obj(input: &str) -> Result<Mesh, FormatError> {
    let mut mesh = Mesh::default();
    for line in text_lines(input) {
        let mut items = line.split_ascii_whitespace();
        match items.next().unwrap_or("") {
            "v" => {
                mesh.point(xyz(&mut items)?)?;
                no_extra(&mut items)?;
            }
            "f" | "l" | "p" => {
                let kind = line.as_bytes()[0];
                let mut indices = Vec::new();
                for token in items {
                    if indices.len() == MAX_POINTS {
                        return Err(FormatError::Limit);
                    }
                    let index = token
                        .split('/')
                        .next()
                        .unwrap_or("")
                        .parse::<i64>()
                        .map_err(|_| INDEX)?;
                    let count = mesh.points.len() as i64;
                    let index = if index < 0 { count + index } else { index - 1 };
                    if !(0..count).contains(&index) {
                        return Err(INDEX);
                    }
                    indices.push(index as u64);
                }
                match kind {
                    b'f' => mesh.face(&indices)?,
                    b'l' => mesh.cell(4, &indices)?,
                    _ => {
                        for index in indices {
                            mesh.cell(1, &[index])?;
                        }
                    }
                }
            }
            "vn" | "vt" | "o" | "g" | "s" | "mtllib" | "usemtl" => {}
            _ => {
                return Err(FormatError::Unsupported(
                    "OBJ statement outside the supported geometry subset",
                ));
            }
        }
    }
    if mesh.points.is_empty() {
        return Err(FormatError::Malformed("OBJ contains no vertices"));
    }
    Ok(mesh)
}

pub(super) fn off(input: &str) -> Result<Mesh, FormatError> {
    let mut tokens = text_lines(input).flat_map(str::split_ascii_whitespace);
    if tokens.next() != Some("OFF") {
        return Err(FormatError::Unsupported("expected plain ASCII OFF"));
    }
    let points = value::<usize>(&mut tokens)?;
    let faces = value::<usize>(&mut tokens)?;
    let _: usize = value(&mut tokens)?;
    let mut mesh = Mesh::default();
    for _ in 0..points {
        mesh.point(xyz(&mut tokens)?)?;
    }
    for _ in 0..faces {
        let count: usize = value(&mut tokens)?;
        read_face(&mut mesh, count, &mut tokens)?;
    }
    no_extra(&mut tokens)?;
    Ok(mesh)
}

fn read_face(
    mesh: &mut Mesh,
    count: usize,
    tokens: &mut dyn Iterator<Item = &str>,
) -> Result<(), FormatError> {
    if !(3..=4).contains(&count) {
        return Err(FormatError::Unsupported(
            "expected a triangle or quadrilateral",
        ));
    }
    let mut indices = [0; 4];
    for index in &mut indices[..count] {
        *index = value(tokens)?;
    }
    mesh.face(&indices[..count])
}

pub(super) fn ply(mut input: &[u8]) -> Result<Mesh, FormatError> {
    fn line<'a>(input: &mut &'a [u8]) -> Result<&'a str, FormatError> {
        let end =
            memchr::memchr(b'\n', input).ok_or(FormatError::Malformed("truncated PLY header"))?;
        let line = std::str::from_utf8(input[..end].trim_ascii()).map_err(|_| TOKEN)?;
        *input = &input[end + 1..];
        Ok(line)
    }

    if line(&mut input)? != "ply" {
        return Err(FormatError::Malformed("missing PLY header"));
    }
    let byte_order = match line(&mut input)? {
        "format ascii 1.0" => None,
        "format binary_little_endian 1.0" => Some(false),
        "format binary_big_endian 1.0" => Some(true),
        _ => return Err(FormatError::Unsupported("expected PLY version 1.0")),
    };
    let mut points = None;
    let mut faces = None;
    let mut coordinates = Vec::with_capacity(3);
    let mut face_property = None;
    loop {
        let row = line(&mut input)?;
        let mut parts = row.split_ascii_whitespace();
        match parts.next() {
            Some("comment" | "obj_info") => continue,
            Some("end_header") => break,
            Some("element") => match parts.next() {
                Some("vertex") if points.is_none() => points = Some(value::<usize>(&mut parts)?),
                Some("face") if coordinates.len() == 3 && faces.is_none() => {
                    faces = Some(value::<usize>(&mut parts)?)
                }
                _ => {
                    return Err(FormatError::Unsupported(
                        "PLY element outside the geometry subset",
                    ));
                }
            },
            Some("property") if points.is_some() && faces.is_none() && coordinates.len() < 3 => {
                let size = match parts.next() {
                    Some("float" | "float32") => 4,
                    Some("double" | "float64") => 8,
                    _ => {
                        return Err(FormatError::Unsupported(
                            "PLY coordinates require float or double properties",
                        ));
                    }
                };
                if parts.next() != Some(["x", "y", "z"][coordinates.len()]) {
                    return Err(FormatError::Unsupported(
                        "PLY vertex properties must be x, y, z in order",
                    ));
                }
                coordinates.push(size);
            }
            Some("property") if faces.is_some() && face_property.is_none() => {
                if parts.next() != Some("list") || !matches!(parts.next(), Some("uchar" | "uint8"))
                {
                    return Err(FormatError::Unsupported("unsupported PLY face list type"));
                }
                let signed = match parts.next() {
                    Some("int" | "int32") => true,
                    Some("uint" | "uint32") => false,
                    _ => return Err(FormatError::Unsupported("unsupported PLY face index type")),
                };
                if !matches!(parts.next(), Some("vertex_indices" | "vertex_index")) {
                    return Err(FormatError::Unsupported("unsupported PLY face property"));
                }
                face_property = Some(signed);
            }
            _ => return Err(FormatError::Unsupported("unsupported PLY header")),
        }
        no_extra(&mut parts)?;
    }
    if coordinates.len() != 3 || (faces.unwrap_or(0) > 0 && face_property.is_none()) {
        return Err(FormatError::Malformed("missing PLY geometry properties"));
    }
    let points = points.ok_or(TOKEN)?;
    let faces = faces.unwrap_or(0);
    if let Some(big) = byte_order {
        let mut mesh = Mesh::default();
        for _ in 0..points {
            let mut xyz = [0.0; 3];
            for (coordinate, &size) in xyz.iter_mut().zip(&coordinates) {
                let (bytes, remaining) = input.split_at_checked(size).ok_or(TOKEN)?;
                input = remaining;
                *coordinate = if size == 4 {
                    let bytes = bytes.try_into().unwrap();
                    f64::from(if big {
                        f32::from_be_bytes(bytes)
                    } else {
                        f32::from_le_bytes(bytes)
                    })
                } else {
                    let bytes = bytes.try_into().unwrap();
                    if big {
                        f64::from_be_bytes(bytes)
                    } else {
                        f64::from_le_bytes(bytes)
                    }
                };
            }
            mesh.point(xyz)?;
        }
        for _ in 0..faces {
            let (&count, remaining) = input.split_first().ok_or(TOKEN)?;
            input = remaining;
            if !matches!(count, 3 | 4) {
                return Err(FormatError::Unsupported(
                    "expected a triangle or quadrilateral",
                ));
            }
            let mut indices = [0; 4];
            for index in &mut indices[..count as usize] {
                let (bytes, remaining) = input.split_first_chunk::<4>().ok_or(TOKEN)?;
                input = remaining;
                let value = if big {
                    u32::from_be_bytes(*bytes)
                } else {
                    u32::from_le_bytes(*bytes)
                };
                if face_property == Some(true) && value > i32::MAX as u32 {
                    return Err(INDEX);
                }
                *index = u64::from(value);
            }
            mesh.face(&indices[..count as usize])?;
        }
        if !input.is_empty() {
            return Err(FormatError::Malformed("extra PLY data"));
        }
        return Ok(mesh);
    }

    let mut lines = std::str::from_utf8(input)
        .map_err(|_| TOKEN)?
        .lines()
        .map(str::trim);
    let mut mesh = Mesh::default();
    for _ in 0..points {
        let mut tokens = lines.next().ok_or(TOKEN)?.split_ascii_whitespace();
        mesh.point(xyz(&mut tokens)?)?;
        no_extra(&mut tokens)?;
    }
    for _ in 0..faces {
        let mut tokens = lines.next().ok_or(TOKEN)?.split_ascii_whitespace();
        let count = value(&mut tokens)?;
        read_face(&mut mesh, count, &mut tokens)?;
        no_extra(&mut tokens)?;
    }
    if lines.any(|line| !line.is_empty()) {
        return Err(FormatError::Malformed("extra PLY data"));
    }
    Ok(mesh)
}

pub(super) fn table(input: &str, delimiter: char) -> Result<Mesh, FormatError> {
    let mut lines = input.lines().filter(|line| !line.trim().is_empty());
    let split = |c| c == delimiter;
    let names: Vec<_> = lines
        .next()
        .ok_or(TOKEN)?
        .split(split)
        .map(str::trim)
        .take(65)
        .collect();
    if names.len() > 64 {
        return Err(FormatError::Limit);
    }
    let columns =
        ["x", "y", "z"].map(|name| names.iter().position(|n| n.eq_ignore_ascii_case(name)));
    let [Some(x), Some(y), Some(z)] = columns else {
        return Err(FormatError::Malformed(
            "point table requires x, y and z headers",
        ));
    };
    let mut mesh = Mesh::default();
    let mut values = vec![Vec::new(); names.len()];
    for line in lines {
        let mut row = line.split(split).map(str::trim);
        if mesh.points.len().saturating_mul(names.len()) >= 2_000_000 {
            return Err(FormatError::Limit);
        }
        let mut point = [0.0; 3];
        for (column, series) in values.iter_mut().enumerate() {
            let scalar = value(&mut row)?;
            match column {
                column if column == x => point[0] = scalar,
                column if column == y => point[1] = scalar,
                column if column == z => point[2] = scalar,
                _ => series.push(scalar),
            }
        }
        no_extra(&mut row)?;
        let index = mesh.point(point)?;
        mesh.cell(1, &[index])?;
    }
    mesh.fields = names
        .into_iter()
        .zip(values)
        .enumerate()
        .filter_map(|(index, (name, values))| {
            (![x, y, z].contains(&index)).then(|| Field {
                name: name.into(),
                association: Association::Point,
                components: 1,
                values: NumericBuffer::F64(values.into()),
            })
        })
        .collect();
    Ok(mesh)
}

pub(super) fn stl(input: &[u8]) -> Result<Mesh, FormatError> {
    let mut mesh = Mesh::default();
    if let Some(word) = input.get(80..84) {
        let count = u32::from_le_bytes(word.try_into().unwrap()) as usize;
        if count.checked_mul(50).and_then(|n| n.checked_add(84)) == Some(input.len()) {
            for facet in input[84..].chunks_exact(50) {
                let start = mesh.points.len() as u64;
                for vertex in facet[12..48].chunks_exact(12) {
                    let mut point = [0.0; 3];
                    for (coordinate, bytes) in point.iter_mut().zip(vertex.chunks_exact(4)) {
                        *coordinate = f32::from_le_bytes(bytes.try_into().unwrap()) as f64;
                    }
                    mesh.point(point)?;
                }
                mesh.face(&[start, start + 1, start + 2])?;
            }
            return Ok(mesh);
        }
    }
    let text = std::str::from_utf8(input)
        .map_err(|_| FormatError::Malformed("invalid binary STL length"))?;
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    if !lines
        .next()
        .is_some_and(|line| line == "solid" || line.starts_with("solid "))
    {
        return Err(FormatError::Malformed("invalid STL header"));
    }
    loop {
        let line = lines
            .next()
            .ok_or(FormatError::Malformed("missing STL endsolid"))?;
        if line == "endsolid" || line.starts_with("endsolid ") {
            break;
        }
        let mut normal = line.split_ascii_whitespace();
        if normal.next() != Some("facet") || normal.next() != Some("normal") {
            return Err(FormatError::Malformed("expected STL facet normal"));
        }
        xyz(&mut normal)?;
        no_extra(&mut normal)?;
        if lines.next() != Some("outer loop") {
            return Err(FormatError::Malformed("expected STL outer loop"));
        }
        let start = mesh.points.len() as u64;
        for _ in 0..3 {
            let mut vertex = lines.next().ok_or(TOKEN)?.split_ascii_whitespace();
            if vertex.next() != Some("vertex") {
                return Err(FormatError::Malformed("expected STL vertex"));
            }
            mesh.point(xyz(&mut vertex)?)?;
            no_extra(&mut vertex)?;
        }
        if lines.next() != Some("endloop") || lines.next() != Some("endfacet") {
            return Err(FormatError::Malformed("invalid STL facet terminator"));
        }
        mesh.face(&[start, start + 1, start + 2])?;
    }
    no_extra(&mut lines)?;
    Ok(mesh)
}

fn add_node(
    mesh: &mut Mesh,
    nodes: &mut HashMap<u64, u64>,
    tag: u64,
    point: [f64; 3],
) -> Result<(), FormatError> {
    if nodes.insert(tag, mesh.point(point)?).is_some() {
        return Err(FormatError::Malformed("duplicate node identifier"));
    }
    Ok(())
}

fn add_element(
    mesh: &mut Mesh,
    nodes: &HashMap<u64, u64>,
    (kind, count): (u8, usize),
    tokens: &mut dyn Iterator<Item = &str>,
) -> Result<(), FormatError> {
    let mut indices = [0; 8];
    for index in &mut indices[..count] {
        let tag = value(tokens)?;
        *index = *nodes.get(&tag).ok_or(INDEX)?;
    }
    mesh.cell(kind, &indices[..count])
}

fn gmsh_kind(kind: u32) -> Result<(u8, usize), FormatError> {
    Ok(match kind {
        15 => (1, 1),
        1 => (3, 2),
        2 => (5, 3),
        3 => (9, 4),
        4 => (10, 4),
        5 => (12, 8),
        6 => (13, 6),
        7 => (14, 5),
        _ => return Err(FormatError::Unsupported("unsupported Gmsh element type")),
    })
}

fn section<'a>(input: &'a str, name: &str, end: &str) -> Result<&'a str, FormatError> {
    let start = input
        .lines()
        .find(|line| line.trim() == name)
        .ok_or(TOKEN)?;
    let offset = start.as_ptr() as usize - input.as_ptr() as usize + start.len();
    let rest = &input[offset..];
    let stop = rest.lines().find(|line| line.trim() == end).ok_or(TOKEN)?;
    Ok(&rest[..stop.as_ptr() as usize - rest.as_ptr() as usize])
}

pub(super) fn gmsh(input: &str) -> Result<Mesh, FormatError> {
    let mut header = section(input, "$MeshFormat", "$EndMeshFormat")?.split_ascii_whitespace();
    let version = header.next().ok_or(TOKEN)?;
    if header.next() != Some("0") || header.next() != Some("8") {
        return Err(FormatError::Unsupported(
            "expected ASCII Gmsh MSH with 8-byte reals",
        ));
    }
    let mut mesh = Mesh::default();
    let mut nodes = HashMap::new();
    let mut vertices = section(input, "$Nodes", "$EndNodes")?.split_ascii_whitespace();
    let elements = section(input, "$Elements", "$EndElements")?;
    match version {
        "2.2" => {
            for _ in 0..value::<usize>(&mut vertices)? {
                let tag = value(&mut vertices)?;
                add_node(&mut mesh, &mut nodes, tag, xyz(&mut vertices)?)?;
            }
            let mut lines = elements.lines().filter(|line| !line.trim().is_empty());
            let count: usize = lines
                .next()
                .ok_or(TOKEN)?
                .trim()
                .parse()
                .map_err(|_| TOKEN)?;
            for _ in 0..count {
                let mut row = lines.next().ok_or(TOKEN)?.split_ascii_whitespace();
                let _: u64 = value(&mut row)?;
                let kind = gmsh_kind(value(&mut row)?)?;
                let tags = value::<usize>(&mut row)?;
                if tags > 0 {
                    row.nth(tags - 1).ok_or(TOKEN)?;
                }
                add_element(&mut mesh, &nodes, kind, &mut row)?;
                no_extra(&mut row)?;
            }
            no_extra(&mut lines)?;
        }
        "4.1" => {
            let blocks = value::<usize>(&mut vertices)?;
            let count = value::<usize>(&mut vertices)?;
            if count > MAX_POINTS {
                return Err(FormatError::Limit);
            }
            for _ in 0..2 {
                let _: u64 = value(&mut vertices)?;
            }
            for _ in 0..blocks {
                let _: u32 = value(&mut vertices)?;
                let _: i32 = value(&mut vertices)?;
                if value::<u8>(&mut vertices)? != 0 {
                    return Err(FormatError::Unsupported(
                        "Gmsh parametric nodes are unsupported",
                    ));
                }
                let size = value::<usize>(&mut vertices)?;
                if size > count - mesh.points.len() {
                    return Err(FormatError::Malformed("Gmsh node count mismatch"));
                }
                let tags: Vec<u64> = (0..size)
                    .map(|_| value(&mut vertices))
                    .collect::<Result<_, _>>()?;
                for tag in tags {
                    add_node(&mut mesh, &mut nodes, tag, xyz(&mut vertices)?)?;
                }
            }
            if mesh.points.len() != count {
                return Err(FormatError::Malformed("Gmsh node count mismatch"));
            }
            let mut elements = elements.split_ascii_whitespace();
            let blocks = value::<usize>(&mut elements)?;
            let count = value::<usize>(&mut elements)?;
            for _ in 0..2 {
                let _: u64 = value(&mut elements)?;
            }
            for _ in 0..blocks {
                let _: u32 = value(&mut elements)?;
                let _: i32 = value(&mut elements)?;
                let kind = gmsh_kind(value(&mut elements)?)?;
                for _ in 0..value::<usize>(&mut elements)? {
                    let _: u64 = value(&mut elements)?;
                    add_element(&mut mesh, &nodes, kind, &mut elements)?;
                }
            }
            if mesh.types.len() != count {
                return Err(FormatError::Malformed("Gmsh element count mismatch"));
            }
            no_extra(&mut elements)?;
        }
        _ => {
            return Err(FormatError::Unsupported(
                "Gmsh versions 2.2 and 4.1 are supported",
            ));
        }
    }
    no_extra(&mut vertices)?;
    Ok(mesh)
}

pub(super) fn inp(input: &str) -> Result<Mesh, FormatError> {
    enum Section {
        Other,
        Nodes,
        Elements((u8, usize)),
    }
    let mut mesh = Mesh::default();
    let mut nodes = HashMap::new();
    let mut section = Section::Other;
    for line in input
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("**"))
    {
        let mut row = line.split(',').map(str::trim);
        if line.starts_with('*') {
            section = match row.next().unwrap_or("").to_ascii_uppercase().as_str() {
                "*NODE" if !line.contains('=') => Section::Nodes,
                "*NODE" => {
                    return Err(FormatError::Unsupported(
                        "external or parameterized INP node sections",
                    ));
                }
                "*ELEMENT" => {
                    let mut kind = None;
                    for attribute in row {
                        let (name, value) = attribute.split_once('=').ok_or(TOKEN)?;
                        match name.trim().to_ascii_uppercase().as_str() {
                            "TYPE" => {
                                kind = Some(match value.trim().to_ascii_uppercase().as_str() {
                                    "C3D4" => (10, 4),
                                    "C3D8" | "C3D8R" => (12, 8),
                                    "C3D6" => (13, 6),
                                    "C3D5" => (14, 5),
                                    "S3" | "CPS3" | "CPE3" => (5, 3),
                                    "S4" | "S4R" | "CPS4" | "CPE4" => (9, 4),
                                    "T3D2" => (3, 2),
                                    _ => {
                                        return Err(FormatError::Unsupported(
                                            "unsupported INP element type",
                                        ));
                                    }
                                })
                            }
                            "ELSET" => {}
                            _ => {
                                return Err(FormatError::Unsupported(
                                    "unsupported INP element attribute",
                                ));
                            }
                        }
                    }
                    Section::Elements(kind.ok_or(TOKEN)?)
                }
                "*INCLUDE" | "*PART" | "*INSTANCE" | "*ASSEMBLY" | "*SYSTEM" | "*NGEN"
                | "*ELGEN" | "*NCOPY" | "*ELCOPY" => {
                    return Err(FormatError::Unsupported(
                        "INP requires explicit nodes and elements in a flat mesh",
                    ));
                }
                _ => Section::Other,
            };
            continue;
        }
        match section {
            Section::Other => continue,
            Section::Nodes => {
                let tag = value(&mut row)?;
                add_node(&mut mesh, &mut nodes, tag, xyz(&mut row)?)?;
            }
            Section::Elements(kind) => {
                let _: u64 = value(&mut row)?;
                add_element(&mut mesh, &nodes, kind, &mut row)?;
            }
        }
        no_extra(&mut row)?;
    }
    if mesh.points.is_empty() {
        return Err(FormatError::Malformed("INP contains no explicit nodes"));
    }
    Ok(mesh)
}

pub(super) fn frd(input: &str) -> Result<Mesh, FormatError> {
    let mut lines = input.lines();
    let mut mesh = Mesh::default();
    let mut nodes = HashMap::new();
    let mut node_block = false;
    let mut element_block = false;
    let mut ended = false;
    while let Some(line) = lines.next() {
        match line.get(..line.len().min(6)).map(str::trim) {
            Some("2C") if !node_block && !element_block => {
                node_block = true;
                loop {
                    let line = lines.next().ok_or(TOKEN)?;
                    if line.trim() == "-3" {
                        break;
                    }
                    if !line.starts_with(" -1") {
                        return Err(FormatError::Unsupported(
                            "FRD reader expects long ASCII node records",
                        ));
                    }
                    let tag = line
                        .get(3..13)
                        .ok_or(TOKEN)?
                        .trim()
                        .parse()
                        .map_err(|_| TOKEN)?;
                    let mut point = [0.0; 3];
                    for (axis, coordinate) in point.iter_mut().enumerate() {
                        let start = 13 + axis * 12;
                        *coordinate = line
                            .get(start..start + 12)
                            .ok_or(TOKEN)?
                            .trim()
                            .parse()
                            .map_err(|_| TOKEN)?;
                    }
                    add_node(&mut mesh, &mut nodes, tag, point)?;
                }
            }
            Some("3C") if node_block && !element_block => {
                element_block = true;
                loop {
                    let line = lines.next().ok_or(TOKEN)?;
                    if line.trim() == "-3" {
                        break;
                    }
                    let mut element = line
                        .strip_prefix(" -1")
                        .ok_or(TOKEN)?
                        .split_ascii_whitespace();
                    let _: u64 = value(&mut element)?;
                    let kind = match value::<u8>(&mut element)? {
                        1 => (12, 8),
                        2 => (13, 6),
                        3 => (10, 4),
                        7 => (5, 3),
                        9 => (9, 4),
                        11 => (3, 2),
                        _ => return Err(FormatError::Unsupported("unsupported FRD element type")),
                    };
                    let mut indices = [0; 8];
                    let record = lines
                        .next()
                        .ok_or(TOKEN)?
                        .strip_prefix(" -2")
                        .ok_or(TOKEN)?;
                    for (index, slot) in indices[..kind.1].iter_mut().enumerate() {
                        let start = index * 10;
                        let node = record
                            .get(start..start + 10)
                            .ok_or(TOKEN)?
                            .trim()
                            .parse()
                            .map_err(|_| TOKEN)?;
                        *slot = *nodes.get(&node).ok_or(INDEX)?;
                    }
                    if !record
                        .get(kind.1 * 10..)
                        .is_some_and(|rest| rest.trim().is_empty())
                    {
                        return Err(FormatError::Malformed("FRD connectivity length mismatch"));
                    }
                    mesh.cell(kind.0, &indices[..kind.1])?;
                }
            }
            Some("9999") => {
                ended = true;
                break;
            }
            _ => {}
        }
    }
    if !node_block || !element_block || !ended || mesh.points.is_empty() {
        return Err(FormatError::Malformed(
            "missing FRD geometry block or terminator",
        ));
    }
    Ok(mesh)
}
