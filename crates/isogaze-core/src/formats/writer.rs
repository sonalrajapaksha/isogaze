use std::io::{self, BufWriter, Write};
use std::path::Path;

use crate::{Association, Dataset, NumericBuffer, VtkDtype, sidecar::write_atomic_with};

use super::{Format, FormatError};

pub fn write_dataset(path: &Path, format: Format, dataset: &Dataset) -> Result<(), FormatError> {
    match format {
        Format::Vtu | Format::Csv => {}
        Format::Vtp
            if dataset
                .cells
                .types
                .iter()
                .all(|&kind| matches!(kind, 1 | 3 | 4 | 5 | 9)) => {}
        Format::Stl if dataset.cells.types.iter().all(|&kind| kind == 5) => {}
        Format::Ply
            if dataset
                .cells
                .types
                .iter()
                .all(|&kind| matches!(kind, 5 | 9)) => {}
        Format::Vtp | Format::Stl | Format::Ply => {
            return Err(FormatError::Unsupported(
                "destination format cannot represent these cells",
            ));
        }
        _ => return Err(FormatError::Unsupported("no writer for this format")),
    }
    write_atomic_with(path, |file| {
        let mut output = BufWriter::new(file);
        match format {
            Format::Vtu => write_vtu(&mut output, dataset)?,
            Format::Vtp => vtp(&mut output, dataset)?,
            Format::Stl => stl(&mut output, dataset)?,
            Format::Ply => ply(&mut output, dataset)?,
            Format::Csv => csv(&mut output, dataset)?,
            _ => unreachable!(),
        }
        output.flush()
    })?;
    Ok(())
}

fn vtk_type(dtype: VtkDtype) -> &'static str {
    match dtype {
        VtkDtype::Float32 => "Float32",
        VtkDtype::Float64 => "Float64",
        VtkDtype::Int8 => "Int8",
        VtkDtype::UInt8 => "UInt8",
        VtkDtype::Int16 => "Int16",
        VtkDtype::UInt16 => "UInt16",
        VtkDtype::Int32 => "Int32",
        VtkDtype::UInt32 => "UInt32",
        VtkDtype::Int64 => "Int64",
        VtkDtype::UInt64 => "UInt64",
    }
}

fn numbers(output: &mut impl Write, values: &[impl std::fmt::Display]) -> io::Result<()> {
    for value in values {
        write!(output, "{value} ")?;
    }
    Ok(())
}

fn field_values(
    output: &mut impl Write,
    values: &NumericBuffer,
    components: usize,
    order: Option<&[usize]>,
) -> io::Result<()> {
    fn write_values(
        output: &mut impl Write,
        values: &[impl std::fmt::Display],
        components: usize,
        order: Option<&[usize]>,
    ) -> io::Result<()> {
        if let Some(order) = order {
            for &index in order {
                numbers(
                    output,
                    &values[index * components..(index + 1) * components],
                )?;
            }
            Ok(())
        } else {
            numbers(output, values)
        }
    }

    macro_rules! values {
        ($($kind:ident),*) => {
            match values {
                $(NumericBuffer::$kind(v) => write_values(output, v, components, order),)*
            }
        }
    }
    values!(I8, U8, I16, U16, I32, U32, I64, U64, F32, F64)
}

pub fn write_vtu(output: &mut impl Write, dataset: &Dataset) -> io::Result<()> {
    writeln!(output, "<?xml version=\"1.0\"?>")?;
    writeln!(
        output,
        "<VTKFile type=\"UnstructuredGrid\" version=\"1.0\" byte_order=\"LittleEndian\"><UnstructuredGrid>"
    )?;
    writeln!(
        output,
        "<Piece NumberOfPoints=\"{}\" NumberOfCells=\"{}\">",
        dataset.points.len(),
        dataset.cells.types.len()
    )?;
    fields(output, dataset, None)?;
    points(output, dataset)?;
    writeln!(output, "<Cells>")?;
    for (tag, values) in [
        ("connectivity", &dataset.cells.connectivity),
        ("offsets", &dataset.cells.offsets),
    ] {
        writeln!(
            output,
            "<DataArray type=\"Int64\" Name=\"{tag}\" format=\"ascii\">"
        )?;
        numbers(output, values)?;
        writeln!(output, "</DataArray>")?;
    }
    writeln!(
        output,
        "<DataArray type=\"UInt8\" Name=\"types\" format=\"ascii\">"
    )?;
    numbers(output, &dataset.cells.types)?;
    writeln!(
        output,
        "</DataArray></Cells></Piece></UnstructuredGrid></VTKFile>"
    )
}

fn fields(
    output: &mut impl Write,
    dataset: &Dataset,
    cell_order: Option<&[usize]>,
) -> io::Result<()> {
    for (association, tag) in [
        (Association::Point, "PointData"),
        (Association::Cell, "CellData"),
    ] {
        writeln!(output, "<{tag}>")?;
        for field in dataset
            .fields
            .iter()
            .filter(|field| field.association == association)
        {
            let name = quick_xml::escape::escape(&field.name);
            writeln!(
                output,
                "<DataArray type=\"{}\" Name=\"{name}\" NumberOfComponents=\"{}\" format=\"ascii\">",
                vtk_type(field.values.dtype()),
                field.components
            )?;
            let order = (association == Association::Cell)
                .then_some(cell_order)
                .flatten();
            field_values(output, &field.values, field.components, order)?;
            writeln!(output, "</DataArray>")?;
        }
        writeln!(output, "</{tag}>")?;
    }
    Ok(())
}

fn points(output: &mut impl Write, dataset: &Dataset) -> io::Result<()> {
    writeln!(
        output,
        "<Points><DataArray type=\"Float64\" NumberOfComponents=\"3\" format=\"ascii\">"
    )?;
    for point in dataset.points.iter() {
        numbers(output, point)?;
    }
    writeln!(output, "</DataArray></Points>")
}

fn vtp(output: &mut impl Write, dataset: &Dataset) -> io::Result<()> {
    let groups = [
        ("Verts", &[1][..]),
        ("Lines", &[3, 4][..]),
        ("Polys", &[5, 9][..]),
    ]
    .map(|(tag, kinds)| {
        let cells: Vec<_> = dataset
            .cells
            .types
            .iter()
            .enumerate()
            .filter_map(|(index, kind)| kinds.contains(kind).then_some(index))
            .collect();
        (tag, cells)
    });
    let order: Vec<_> = groups
        .iter()
        .flat_map(|(_, cells)| cells.iter().copied())
        .collect();
    writeln!(output, "<?xml version=\"1.0\"?>")?;
    writeln!(
        output,
        "<VTKFile type=\"PolyData\" version=\"1.0\" byte_order=\"LittleEndian\"><PolyData>"
    )?;
    writeln!(
        output,
        "<Piece NumberOfPoints=\"{}\" NumberOfVerts=\"{}\" NumberOfLines=\"{}\" NumberOfStrips=\"0\" NumberOfPolys=\"{}\">",
        dataset.points.len(),
        groups[0].1.len(),
        groups[1].1.len(),
        groups[2].1.len()
    )?;
    fields(output, dataset, Some(&order))?;
    points(output, dataset)?;
    for (tag, cells) in groups {
        writeln!(
            output,
            "<{tag}><DataArray type=\"Int64\" Name=\"connectivity\" format=\"ascii\">"
        )?;
        let mut offsets = Vec::with_capacity(cells.len());
        let mut offset = 0;
        for index in cells {
            let from = index.checked_sub(1).map_or(0, |i| dataset.cells.offsets[i]);
            let to = dataset.cells.offsets[index];
            numbers(
                output,
                &dataset.cells.connectivity[from as usize..to as usize],
            )?;
            offset += to - from;
            offsets.push(offset);
        }
        writeln!(
            output,
            "</DataArray><DataArray type=\"Int64\" Name=\"offsets\" format=\"ascii\">"
        )?;
        numbers(output, &offsets)?;
        writeln!(output, "</DataArray></{tag}>")?;
    }
    writeln!(output, "</Piece></PolyData></VTKFile>")
}

fn stl(output: &mut impl Write, dataset: &Dataset) -> io::Result<()> {
    writeln!(output, "solid isogaze")?;
    for indices in dataset.cells.connectivity.chunks_exact(3) {
        let [a, b, c] = [indices[0], indices[1], indices[2]].map(|i| dataset.points[i as usize]);
        let u = std::array::from_fn::<_, 3, _>(|i| b[i] - a[i]);
        let v = std::array::from_fn::<_, 3, _>(|i| c[i] - a[i]);
        let n = std::array::from_fn::<_, 3, _>(|i| {
            u[(i + 1) % 3] * v[(i + 2) % 3] - u[(i + 2) % 3] * v[(i + 1) % 3]
        });
        let length = n[0].hypot(n[1]).hypot(n[2]);
        let [x, y, z] = if length.is_finite() && length > 0.0 {
            n.map(|value| value / length)
        } else {
            [0.0; 3]
        };
        writeln!(output, "facet normal {x} {y} {z}\nouter loop")?;
        for [x, y, z] in [a, b, c] {
            writeln!(output, "vertex {x} {y} {z}")?;
        }
        writeln!(output, "endloop\nendfacet")?;
    }
    writeln!(output, "endsolid isogaze")
}

fn ply(output: &mut impl Write, dataset: &Dataset) -> io::Result<()> {
    writeln!(
        output,
        "ply\nformat ascii 1.0\nelement vertex {}\nproperty double x\nproperty double y\nproperty double z\nelement face {}\nproperty list uchar uint vertex_indices\nend_header",
        dataset.points.len(),
        dataset.cells.types.len()
    )?;
    for [x, y, z] in dataset.points.iter() {
        writeln!(output, "{x} {y} {z}")?;
    }
    let mut start = 0;
    for &end in dataset.cells.offsets.iter() {
        let end = end as usize;
        write!(output, "{} ", end - start)?;
        numbers(output, &dataset.cells.connectivity[start..end])?;
        writeln!(output)?;
        start = end;
    }
    Ok(())
}

fn csv(output: &mut impl Write, dataset: &Dataset) -> io::Result<()> {
    writeln!(output, "x,y,z")?;
    for [x, y, z] in dataset.points.iter() {
        writeln!(output, "{x},{y},{z}")?;
    }
    Ok(())
}
