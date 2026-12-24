use std::collections::HashMap;
use std::str::FromStr;

use crate::{Association, Field, NumericBuffer};

use super::{FormatError, MAX_POINTS, Mesh, without_mark};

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

pub(super) struct PlyHeader {
    pub(super) order: Option<bool>,
    pub(super) points: usize,
    pub(super) faces: usize,
    pub(super) coordinates: [usize; 3],
    pub(super) signed: bool,
}

pub(super) fn ply_header(input: &mut &[u8]) -> Result<PlyHeader, FormatError> {
    fn line<'a>(input: &mut &'a [u8]) -> Result<&'a str, FormatError> {
        let end =
            memchr::memchr(b'\n', input).ok_or(FormatError::Malformed("truncated PLY header"))?;
        let line = std::str::from_utf8(input[..end].trim_ascii()).map_err(|_| TOKEN)?;
        *input = &input[end + 1..];
        Ok(line)
    }

    if line(input)? != "ply" {
        return Err(FormatError::Malformed("missing PLY header"));
    }
    let byte_order = match line(input)? {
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
        let row = line(input)?;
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
    Ok(PlyHeader {
        order: byte_order,
        points,
        faces,
        coordinates: coordinates.try_into().map_err(|_| TOKEN)?,
        signed: face_property.unwrap_or(false),
    })
}

pub(super) fn ply_point(
    reader: &mut impl std::io::Read,
    coordinates: [usize; 3],
    big: bool,
) -> Result<[f64; 3], FormatError> {
    let mut xyz = [0.0; 3];
    for (coordinate, size) in xyz.iter_mut().zip(coordinates) {
        *coordinate = if size == 4 {
            let mut bytes = [0; 4];
            reader.read_exact(&mut bytes).map_err(|_| TOKEN)?;
            f64::from(if big {
                f32::from_be_bytes(bytes)
            } else {
                f32::from_le_bytes(bytes)
            })
        } else {
            let mut bytes = [0; 8];
            reader.read_exact(&mut bytes).map_err(|_| TOKEN)?;
            if big {
                f64::from_be_bytes(bytes)
            } else {
                f64::from_le_bytes(bytes)
            }
        };
    }
    Ok(xyz)
}

pub(super) fn ply_face(
    reader: &mut impl std::io::Read,
    signed: bool,
    big: bool,
) -> Result<([u64; 4], usize), FormatError> {
    let mut count = [0; 1];
    reader.read_exact(&mut count).map_err(|_| TOKEN)?;
    let count = usize::from(count[0]);
    if !matches!(count, 3 | 4) {
        return Err(FormatError::Unsupported(
            "expected a triangle or quadrilateral",
        ));
    }
    let mut indices = [0; 4];
    for index in &mut indices[..count] {
        let mut bytes = [0; 4];
        reader.read_exact(&mut bytes).map_err(|_| TOKEN)?;
        let value = if big {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        };
        if signed && value > i32::MAX as u32 {
            return Err(INDEX);
        }
        *index = u64::from(value);
    }
    Ok((indices, count))
}

pub(super) fn ply(mut input: &[u8]) -> Result<Mesh, FormatError> {
    let PlyHeader {
        order,
        points,
        faces,
        coordinates,
        signed,
    } = ply_header(&mut input)?;
    if let Some(big) = order {
        let mut mesh = Mesh::default();
        for _ in 0..points {
            mesh.point(ply_point(&mut input, coordinates, big)?)?;
        }
        for _ in 0..faces {
            let (indices, count) = ply_face(&mut input, signed, big)?;
            mesh.face(&indices[..count])?;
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

pub(super) fn stl_points(facet: &[u8; 50]) -> [[f64; 3]; 3] {
    std::array::from_fn(|vertex| {
        std::array::from_fn(|axis| {
            let start = 12 + vertex * 12 + axis * 4;
            f32::from_le_bytes(facet[start..start + 4].try_into().unwrap()) as f64
        })
    })
}

pub(super) fn stl(input: &[u8]) -> Result<Mesh, FormatError> {
    let mut mesh = Mesh::default();
    if let Some(word) = input.get(80..84) {
        let count = u32::from_le_bytes(word.try_into().unwrap()) as usize;
        if count.checked_mul(50).and_then(|n| n.checked_add(84)) == Some(input.len()) {
            for facet in input[84..].chunks_exact(50) {
                let start = mesh.points.len() as u64;
                for point in stl_points(facet.try_into().unwrap()) {
                    mesh.point(point)?;
                }
                mesh.face(&[start, start + 1, start + 2])?;
            }
            return Ok(mesh);
        }
    }
    let text = std::str::from_utf8(without_mark(input))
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
    layout: super::element_order::ElementLayout,
    tokens: &mut dyn Iterator<Item = &str>,
) -> Result<(), FormatError> {
    let mut indices = [0; crate::shape::MAX_NODES];
    let indices = &mut indices[..layout.count()];
    for index in &mut *indices {
        let tag = value(tokens)?;
        *index = *nodes.get(&tag).ok_or(INDEX)?;
    }
    layout.append(mesh, indices)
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
    let collect_cell_tags = input.lines().any(|line| line.trim() == "$ElementData");
    let mut cell_tags = HashMap::new();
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
                let tag: u64 = value(&mut row)?;
                if collect_cell_tags && cell_tags.insert(tag, mesh.types.len() as u64).is_some() {
                    return Err(FormatError::Malformed("duplicate Gmsh element identifier"));
                }
                let kind = super::element_order::gmsh(value(&mut row)?)?;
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
                let kind = super::element_order::gmsh(value(&mut elements)?)?;
                for _ in 0..value::<usize>(&mut elements)? {
                    let tag: u64 = value(&mut elements)?;
                    if collect_cell_tags && cell_tags.insert(tag, mesh.types.len() as u64).is_some()
                    {
                        return Err(FormatError::Malformed("duplicate Gmsh element identifier"));
                    }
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
    mesh.fields = super::gmsh_results::fields(input, &nodes, &cell_tags)?;
    Ok(mesh)
}

pub(super) fn inp(input: &str) -> Result<Mesh, FormatError> {
    enum Section {
        Other,
        Nodes,
        Elements(super::element_order::ElementLayout),
    }
    let mut mesh = Mesh::default();
    let mut nodes = HashMap::new();
    let mut section = Section::Other;
    let mut pending = Vec::new();
    for line in input
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("**"))
    {
        let mut row = line.split(',').map(str::trim);
        if line.starts_with('*') {
            if !pending.is_empty() {
                return Err(TOKEN);
            }
            section = match row.next().unwrap_or("").to_ascii_uppercase().as_str() {
                "*NODE" => {
                    let names_a_set = |attribute: &str| {
                        attribute
                            .split_once('=')
                            .is_some_and(|(name, _)| name.trim().eq_ignore_ascii_case("NSET"))
                    };
                    if !row.all(|attribute| attribute.is_empty() || names_a_set(attribute)) {
                        return Err(FormatError::Unsupported(
                            "external or parameterized INP node sections",
                        ));
                    }
                    Section::Nodes
                }
                "*ELEMENT" => {
                    let mut kind = None;
                    for attribute in row {
                        let (name, value) = attribute.split_once('=').ok_or(TOKEN)?;
                        match name.trim().to_ascii_uppercase().as_str() {
                            "TYPE" => {
                                kind = Some(super::element_order::inp(
                                    &value.trim().to_ascii_uppercase(),
                                )?);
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
                let [x, y] = [value(&mut row)?, value(&mut row)?];
                let z = match row.next() {
                    None | Some("") => 0.0,
                    Some(token) => token.parse().map_err(|_| TOKEN)?,
                };
                add_node(&mut mesh, &mut nodes, tag, [x, y, z])?;
            }
            Section::Elements(layout) => {
                let continues = line.ends_with(',');
                row = line
                    .strip_suffix(',')
                    .unwrap_or(line)
                    .split(',')
                    .map(str::trim);
                if pending.is_empty() {
                    let _: u64 = value(&mut row)?;
                }
                for token in row.by_ref() {
                    if token.is_empty() || pending.len() == layout.count() {
                        return Err(TOKEN);
                    }
                    let tag = token.parse::<u64>().map_err(|_| INDEX)?;
                    pending.push(*nodes.get(&tag).ok_or(INDEX)?);
                }
                if pending.len() == layout.count() {
                    layout.append(&mut mesh, &pending)?;
                    pending.clear();
                } else if !continues || pending.is_empty() {
                    return Err(TOKEN);
                }
            }
        }
        no_extra(&mut row)?;
    }
    if !pending.is_empty() {
        return Err(TOKEN);
    }
    if mesh.points.is_empty() {
        return Err(FormatError::Malformed("INP contains no explicit nodes"));
    }
    Ok(mesh)
}
