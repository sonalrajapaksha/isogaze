use crate::{
    SolveError,
    mesh::{CellFace, Element, VolumeMesh},
};
use std::{
    collections::BTreeSet,
    fmt::Display,
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::Path,
};

const SET_ITEMS_PER_LINE: usize = 8;

pub fn write_poly_mesh(mesh: &VolumeMesh, walls: &[String], case: &Path) -> Result<(), SolveError> {
    if mesh.element().order() != 1 {
        return Err(SolveError::Unsupported(
            "an OpenFOAM polyMesh needs a mesh generated for open_foam, with linear elements"
                .into(),
        ));
    }
    if !mesh.unassigned_faces().is_empty() {
        return Err(SolveError::InvalidMesh(format!(
            "{} boundary faces belong to no region, so they would have no patch",
            mesh.unassigned_faces().len()
        )));
    }
    if let Some(wall) = walls
        .iter()
        .find(|wall| !mesh.boundaries().iter().any(|region| region.name == **wall))
    {
        return Err(SolveError::InvalidMesh(format!(
            "wall {wall} is not a boundary region of this mesh"
        )));
    }

    let root = case.join("constant/polyMesh");
    fs::create_dir_all(&root)?;
    let internal = mesh.internal_faces();
    let boundary = || mesh.boundaries().iter().flat_map(|region| &region.faces);
    let faces: Vec<_> = internal
        .iter()
        .map(|face| CellFace(face.owner, face.face))
        .chain(boundary().copied())
        .collect();
    let note = format!(
        "nPoints:{} nCells:{} nFaces:{} nInternalFaces:{}",
        mesh.points().len(),
        mesh.cells().len(),
        faces.len(),
        internal.len()
    );

    foam_list(
        &root,
        "points",
        "vectorField",
        "",
        mesh.points()
            .iter()
            .map(|[x, y, z]| format!("({x:e} {y:e} {z:e})")),
    )?;
    foam_list(
        &root,
        "faces",
        "faceList",
        "",
        faces.iter().map(|&face| {
            let corners: Vec<_> = mesh.face_corners(face).iter().map(u32::to_string).collect();
            format!("{}({})", corners.len(), corners.join(" "))
        }),
    )?;
    foam_list(
        &root,
        "owner",
        "labelList",
        &note,
        faces.iter().map(|face| face.0),
    )?;
    foam_list(
        &root,
        "neighbour",
        "labelList",
        &note,
        internal.iter().map(|face| face.neighbour),
    )?;
    let mut start = internal.len();
    foam_list(
        &root,
        "boundary",
        "polyBoundaryMesh",
        "",
        mesh.boundaries().iter().map(|region| {
            let kind = if walls.contains(&region.name) {
                "wall"
            } else {
                "patch"
            };
            let count = region.faces.len();
            let entry = format!(
                "{} {{ type {kind}; nFaces {count}; startFace {start}; }}",
                region.name
            );
            start += count;
            entry
        }),
    )?;
    foam_list(
        &root,
        "cellZones",
        "regIOobject",
        "",
        mesh.volumes().iter().map(|region| {
            let cells: Vec<_> = region.cells.iter().map(u32::to_string).collect();
            format!(
                "{} {{ type cellZone; cellLabels List<label> {}({}); }}",
                region.name,
                cells.len(),
                cells.join("\n")
            )
        }),
    )
}

fn foam_list(
    root: &Path,
    object: &str,
    class: &str,
    note: &str,
    items: impl ExactSizeIterator<Item = impl Display>,
) -> Result<(), SolveError> {
    let mut file = BufWriter::new(File::create_new(root.join(object))?);
    writeln!(
        file,
        "FoamFile {{ version 2.0; format ascii; class {class}; note \"{note}\"; location \"constant/polyMesh\"; object {object}; }}\n{}\n(",
        items.len()
    )?;
    for item in items {
        writeln!(file, "{item}")?;
    }
    writeln!(file, ")")?;
    file.flush()?;
    Ok(())
}

pub fn write_calculix_mesh(mesh: &VolumeMesh, path: &Path) -> Result<(), SolveError> {
    if mesh.element() != Element::Tetrahedron10 {
        return Err(SolveError::Unsupported(
            "a CalculiX mesh needs a mesh generated for calculix, with second-order tetrahedra"
                .into(),
        ));
    }
    let mut file = BufWriter::new(File::create_new(path)?);
    writeln!(file, "*NODE")?;
    for (index, [x, y, z]) in mesh.points().iter().enumerate() {
        writeln!(file, "{},{x:.12e},{y:.12e},{z:.12e}", index + 1)?;
    }
    writeln!(file, "*ELEMENT, TYPE=C3D10")?;
    for (index, cell) in mesh.cells().enumerate() {
        write!(file, "{}", index + 1)?;
        for node in cell {
            write!(file, ",{}", node + 1)?;
        }
        writeln!(file)?;
    }
    for region in mesh.volumes() {
        writeln!(file, "*ELSET, ELSET={}", region.name)?;
        set_members(&mut file, region.cells.iter().copied())?;
    }
    for region in mesh.boundaries() {
        let name = &region.name;
        writeln!(file, "*NSET, NSET={name}")?;
        let nodes: BTreeSet<_> = mesh.boundary_nodes(region);
        set_members(&mut file, nodes.into_iter())?;
        writeln!(file, "*SURFACE, NAME={name}, TYPE=ELEMENT")?;
        for &CellFace(cell, face) in &region.faces {
            writeln!(file, "{},S{}", cell + 1, face + 1)?;
        }
    }
    file.flush()?;
    Ok(())
}

fn set_members(file: &mut impl Write, members: impl Iterator<Item = u32>) -> io::Result<()> {
    let members: Vec<_> = members.map(|member| (member + 1).to_string()).collect();
    for line in members.chunks(SET_ITEMS_PER_LINE) {
        writeln!(file, "{}", line.join(","))?;
    }
    Ok(())
}
