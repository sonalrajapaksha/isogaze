use std::{env, process::ExitCode};

use isogaze_core::{
    Association, Dataset, graph::CancellationToken, recipe::execute_f_cube_recipe,
    synthetic::unit_cube_pressure, vtk_xml::read_vtu_ascii,
};

fn main() -> ExitCode {
    match run(env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("isogaze: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Vec<String>) -> Result<(), String> {
    match args.as_slice() {
        [command] if command == "--help" || command == "-h" => {
            println!(
                "usage: isogaze demo | isogaze inspect <file.vtu> | isogaze validate <file.vtu> | isogaze recipe <f-cube.vtu> | isogaze history <series.pvd>"
            );
            Ok(())
        }
        [command] if command == "demo" => demo(),
        [command, path] if command == "inspect" => inspect(path),
        [command, path] if command == "validate" => validate(path),
        [command, path] if command == "recipe" => recipe(path),
        [command, path] if command == "history" => history(path),
        _ => Err(
            "usage: isogaze demo | isogaze inspect <file.vtu> | isogaze validate <file.vtu> | isogaze recipe <f-cube.vtu> | isogaze history <series.pvd>"
                .into(),
        ),
    }
}

fn demo() -> Result<(), String> {
    let data = unit_cube_pressure(1).map_err(|error| error.to_string())?;
    print_report("synthetic:unit-cube-pressure", &data);
    Ok(())
}

fn inspect(path: &str) -> Result<(), String> {
    let catalog =
        isogaze_core::catalog::catalog_vtu_ascii(path).map_err(|error| error.to_string())?;
    let fields = catalog.fields.iter().map(|field| {
        let association = match field.association {
            Association::Point => "point",
            Association::Cell => "cell",
        };
        format!(
            r#"{{"name":"{}","association":"{association}","dtype":"{:?}","components":{},"expected_tuples":{}}}"#,
            json_escape(&field.name), field.dtype, field.components, field.expected_tuples,
        )
    }).collect::<Vec<_>>().join(",");
    println!(
        r#"{{"point_count":{},"cell_count":{},"fields":[{fields}]}}"#,
        catalog.number_of_points, catalog.number_of_cells,
    );
    Ok(())
}

fn validate(path: &str) -> Result<(), String> {
    let data = read_vtu_ascii(path, 1).map_err(|error| error.to_string())?;
    print_report(path, &data);
    Ok(())
}

fn history(path: &str) -> Result<(), String> {
    let point = [0.5, 0.5, 0.5];
    let series =
        isogaze_core::vtk_series::read_vtu_series(path).map_err(|error| error.to_string())?;
    let history = series
        .probe_pressure_history(point)
        .map_err(|error| error.to_string())?;
    let samples = history
        .samples
        .iter()
        .map(|sample| {
            format!(
                r#"{{"time":{},"source_generation":{},"pressure":{}}}"#,
                sample.time, sample.source_generation, sample.value
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    println!(
        r#"{{"field":"pressure","association":"point","point":[0.5,0.5,0.5],"samples":[{samples}]}}"#
    );
    Ok(())
}

fn recipe(path: &str) -> Result<(), String> {
    let dataset = read_vtu_ascii(path, 1).map_err(|error| error.to_string())?;
    let report = execute_f_cube_recipe(&dataset, 1, &CancellationToken::default())
        .map_err(|error| error.to_string())?;
    println!(
        "{{\"status\":\"passed\",\"file\":\"{}\",\"revision\":{},\"graph_signature\":{},\"source_generation\":{},\"outputs\":{{\"surface\":{{\"boundary_faces\":{},\"area\":{:.17}}},\"slice\":{{\"point_count\":{},\"area\":{:.17},\"pressure_range\":{},\"pressure_area_mean\":{}}},\"contour\":{{\"point_count\":{},\"area\":{:.17},\"centroid\":{}}},\"threshold\":{{\"selected_cell_indices\":[{}]}},\"probe\":{{\"point_pressure\":{},\"cell_pressure\":{}}}}}}}",
        json_escape(path),
        report.revision,
        report.graph_signature,
        report.source_generation,
        report.surface_face_count,
        report.surface_area,
        report.slice_point_count,
        report.slice_area,
        json_optional_pair(report.slice_pressure_range),
        json_optional_f64(report.slice_pressure_area_mean),
        report.contour_point_count,
        report.contour_area,
        json_optional_point(report.contour_centroid),
        report
            .selected_cell_indices
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(","),
        json_optional_f64(report.point_probe_pressure),
        json_optional_f64(report.cell_probe_pressure),
    );
    Ok(())
}

fn json_optional_f64(value: Option<f64>) -> String {
    value.map_or_else(|| "null".into(), |number| format!("{number:.17}"))
}

fn json_optional_pair(value: Option<(f64, f64)>) -> String {
    value.map_or_else(
        || "null".into(),
        |(minimum, maximum)| format!("[{minimum:.17},{maximum:.17}]"),
    )
}

fn json_optional_point(value: Option<[f64; 3]>) -> String {
    value.map_or_else(
        || "null".into(),
        |[x, y, z]| format!("[{x:.17},{y:.17},{z:.17}]"),
    )
}

fn print_report(path: &str, data: &Dataset) {
    let bounds = bounds(&data.points);
    let mut report = String::new();
    report.push_str(&format!(
        "{{\"status\":\"passed\",\"file\":\"{}\"",
        json_escape(path)
    ));
    report.push_str(&format!(
        ",\"schema_version\":{},\"source_generation\":{},\"point_count\":{},\"cell_count\":{}",
        data.schema_version,
        data.source_generation,
        data.points.len(),
        data.cells.types.len()
    ));
    if let Some(bounds) = bounds {
        report.push_str(&format!(
            ",\"bounds\":[[{:.17},{:.17}],[{:.17},{:.17}],[{:.17},{:.17}]]",
            bounds[0][0], bounds[0][1], bounds[1][0], bounds[1][1], bounds[2][0], bounds[2][1]
        ));
    } else {
        report.push_str(",\"bounds\":null");
    }
    report.push_str(",\"fields\":[");
    for (index, field) in data.fields.iter().enumerate() {
        if index > 0 {
            report.push(',');
        }
        let association = match field.association {
            Association::Point => "point",
            Association::Cell => "cell",
        };
        let tuples = field.values.len() / field.components;
        report.push_str(&format!(
            "{{\"name\":\"{}\",\"association\":\"{}\",\"dtype\":\"{:?}\",\"components\":{},\"tuples\":{}}}",
            json_escape(&field.name), association, field.values.dtype(), field.components, tuples
        ));
    }
    report.push_str("]}");
    println!("{report}");
}

fn bounds(points: &[[f64; 3]]) -> Option<[[f64; 2]; 3]> {
    let first = points.first()?;
    let mut result = [
        [first[0], first[0]],
        [first[1], first[1]],
        [first[2], first[2]],
    ];
    for point in &points[1..] {
        for axis in 0..3 {
            result[axis][0] = result[axis][0].min(point[axis]);
            result[axis][1] = result[axis][1].max(point[axis]);
        }
    }
    Some(result)
}

fn json_escape(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            ch if ch.is_control() => escaped.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => escaped.push(ch),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_report_strings_for_json() {
        assert_eq!(json_escape("a\"b\\c\n"), "a\\\"b\\\\c\\n");
    }

    #[test]
    fn reports_bounds_for_empty_and_populated_points() {
        assert_eq!(bounds(&[]), None);
        assert_eq!(
            bounds(&[[1.0, -2.0, 3.0], [4.0, 5.0, -6.0]]),
            Some([[1.0, 4.0], [-2.0, 5.0], [-6.0, 3.0]])
        );
    }
}
