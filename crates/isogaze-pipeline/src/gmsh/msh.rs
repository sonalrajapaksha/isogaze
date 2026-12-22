use crate::{
    SolveError,
    mesh::{BoundaryRegion, Element, MeshParts, VolumeMesh, VolumeRegion, face_key, topology},
};
use std::{collections::HashMap, str::FromStr};

const GMSH_TO_VTK: [usize; 10] = [0, 1, 2, 3, 4, 5, 6, 7, 9, 8];

const fn element_codes(element: Element) -> (u32, usize, u32) {
    match element {
        Element::Tetrahedron4 => (2, 3, 4),
        Element::Tetrahedron10 => (9, 6, 11),
    }
}

pub(super) fn read(
    text: &str,
    element: Element,
    boundary_names: &[String],
    volume_names: &[String],
) -> Result<VolumeMesh, SolveError> {
    let mut lines = text.lines();
    let mut next = || lines.next().ok_or_else(|| malformed("early end"));
    if next()? != "$MeshFormat" || !next()?.starts_with("2.2 0 ") || next()? != "$EndMeshFormat" {
        return Err(malformed("format header"));
    }
    while next()? != "$Nodes" {}
    let count: usize = parse(next()?)?;
    let mut nodes = HashMap::new();
    for _ in 0..count {
        let [tag, x, y, z] = fields::<4>(next()?)?;
        let point: [f64; 3] = [parse(x)?, parse(y)?, parse(z)?];
        if nodes.insert(parse::<u64>(tag)?, point).is_some() {
            return Err(malformed("repeated node"));
        }
    }
    if next()? != "$EndNodes" || next()? != "$Elements" {
        return Err(malformed("node section"));
    }

    let (triangle, triangle_nodes, tetrahedron) = element_codes(element);
    let mut triangles = Vec::new();
    let mut cells = Vec::new();
    let mut volumes: Vec<_> = volume_names
        .iter()
        .map(|name| VolumeRegion {
            name: name.clone(),
            cells: Vec::new(),
        })
        .collect();
    let mut points = Vec::new();
    let mut indices = HashMap::new();
    let count: usize = parse(next()?)?;
    for _ in 0..count {
        let line = next()?;
        let values = line
            .split_ascii_whitespace()
            .map(parse::<u64>)
            .collect::<Result<Vec<_>, _>>()?;
        let [_, code, tags, rest @ ..] = values.as_slice() else {
            return Err(malformed("element"));
        };
        let (tags, members) = usize::try_from(*tags)
            .ok()
            .and_then(|tags| rest.split_at_checked(tags))
            .ok_or_else(|| malformed("element tags"))?;
        let region = tags
            .first()
            .and_then(|tag| usize::try_from(*tag).ok()?.checked_sub(1))
            .ok_or_else(|| malformed("element region"))?;
        if *code == u64::from(triangle) && members.len() == triangle_nodes {
            triangles.push((region, [members[0], members[1], members[2]]));
        } else if *code == u64::from(tetrahedron) && members.len() == element.nodes() {
            let cell = u32::try_from(cells.len() / element.nodes())
                .map_err(|_| malformed("element count"))?;
            volumes
                .get_mut(region)
                .ok_or_else(|| malformed("volume region"))?
                .cells
                .push(cell);
            for local in GMSH_TO_VTK.iter().take(element.nodes()) {
                let tag = members[*local];
                let index = match indices.get(&tag) {
                    Some(&index) => index,
                    None => {
                        let point = nodes.get(&tag).ok_or_else(|| malformed("node"))?;
                        let index =
                            u32::try_from(points.len()).map_err(|_| malformed("node count"))?;
                        points.push(*point);
                        indices.insert(tag, index);
                        index
                    }
                };
                cells.push(index);
            }
        } else {
            return Err(malformed("element type"));
        }
    }
    if next()? != "$EndElements" {
        return Err(malformed("element section"));
    }

    let (_, open) = topology(&cells, element.nodes())?;
    let mut boundaries: Vec<_> = boundary_names
        .iter()
        .map(|name| BoundaryRegion {
            name: name.clone(),
            faces: Vec::new(),
        })
        .collect();
    for (region, corners) in triangles {
        let mut key = [0; 3];
        for (slot, tag) in key.iter_mut().zip(corners) {
            *slot = *indices
                .get(&tag)
                .ok_or_else(|| malformed("boundary node"))?;
        }
        let face = *open
            .get(&face_key(key))
            .ok_or_else(|| malformed("boundary triangle"))?;
        boundaries
            .get_mut(region)
            .ok_or_else(|| malformed("boundary region"))?
            .faces
            .push(face);
    }
    for region in &mut boundaries {
        region.faces.sort_unstable();
    }
    VolumeMesh::try_from(MeshParts {
        element,
        points,
        connectivity: cells,
        boundaries,
        volumes,
    })
}

fn malformed(part: &str) -> SolveError {
    SolveError::Failed(format!("gmsh returned a malformed mesh: {part}"))
}

fn parse<T: FromStr>(text: &str) -> Result<T, SolveError> {
    text.trim().parse().map_err(|_| malformed("number"))
}

fn fields<const N: usize>(line: &str) -> Result<[&str; N], SolveError> {
    line.split_ascii_whitespace()
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| malformed("record"))
}
