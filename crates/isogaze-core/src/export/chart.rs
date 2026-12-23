use super::*;
use crate::chart::{Chart, Marks};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartFormat {
    Csv,
    Svg,
    Png,
}

impl ChartFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Svg => "svg",
            Self::Png => "png",
        }
    }
}

pub struct ChartExport<'a> {
    pub chart: &'a Chart,
    pub spec: &'a FigureSpec,
    pub log_axes: [bool; 2],
    pub source_path: &'a Path,
    pub source_sha256: &'a str,
}

pub fn export_chart(
    input: ChartExport<'_>,
    format: ChartFormat,
    dest: impl AsRef<Path>,
    cancellation: &CancellationToken,
) -> Result<ExportArtifact, ExportError> {
    let ChartExport {
        chart,
        spec,
        log_axes,
        source_path,
        source_sha256,
    } = input;
    let format_id = match format {
        ChartFormat::Csv => ExportFormat::ChartCsv,
        ChartFormat::Svg => ExportFormat::ChartSvg,
        ChartFormat::Png => ExportFormat::ChartPng,
    };
    if cancellation.is_cancelled() {
        return Err(ExportError::Cancelled);
    }
    let sample_count = chart.series.iter().map(|series| series.samples.len()).sum();
    if sample_count == 0 {
        return Err(ExportError::EmptyData { kind: "chart" });
    }

    let figure = format != ChartFormat::Csv;
    if figure {
        spec.validate()?;
    }
    let provenance = ExportProvenance {
        software_version: env!("CARGO_PKG_VERSION").to_owned(),
        schema_version: SCHEMA_VERSION,
        source_path: source_path.display().to_string(),
        source_sha256: source_sha256.to_owned(),
        revision: 0,
        graph_signature: 0,
        field: chart
            .series
            .iter()
            .map(|series| series.name.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        association: "chart",
        dtype: "Float64".into(),
        precision: "f64",
        backend: "cpu",
        requested_quality: "exact",
        effective_quality: "exact",
        resolution: figure.then_some([spec.width, spec.height]),
        dpi: figure.then_some(spec.dpi),
        sample_count,
        warnings: Vec::new(),
    };

    let bytes = if format == ChartFormat::Csv {
        let mut csv =
            String::from("series,x,y,bar_width,time,tuple,position_x,position_y,position_z\n");
        for series in &chart.series {
            let name = csv_escape(&series.name);
            for (index, sample) in series.samples.iter().enumerate() {
                if index.is_multiple_of(256) && cancellation.is_cancelled() {
                    return Err(ExportError::Cancelled);
                }
                let [x, y, z] = sample
                    .position
                    .map(|p| p.map(fmt_csv_f64))
                    .unwrap_or_default();
                let _ = writeln!(
                    csv,
                    "{},{},{},{},{},{},{},{},{}",
                    name,
                    fmt_csv_f64(sample.x),
                    fmt_csv_f64(sample.y),
                    fmt_csv_f64(sample.width),
                    sample.time.map(fmt_csv_f64).unwrap_or_default(),
                    sample
                        .tuple
                        .map(|tuple| tuple.to_string())
                        .unwrap_or_default(),
                    x,
                    y,
                    z
                );
            }
        }
        csv.into_bytes()
    } else {
        figure_bytes(chart, spec, log_axes, format, &provenance, cancellation)?
    };
    stage_verify_and_commit(
        dest.as_ref(),
        format_id,
        &bytes,
        provenance,
        OverwritePolicy::FailIfExists,
        cancellation,
    )
}

fn figure_bytes(
    chart: &Chart,
    spec: &FigureSpec,
    [log_x, log_y]: [bool; 2],
    format: ChartFormat,
    provenance: &ExportProvenance,
    cancellation: &CancellationToken,
) -> Result<Vec<u8>, ExportError> {
    let [x_axis, y_axis] =
        chart
            .axes(log_x, log_y)
            .map_err(|error| ExportError::InvalidFigureSpec {
                reason: error.to_string(),
            })?;
    let [w, h] = [spec.width as usize, spec.height as usize];
    let [left, right] = [(w / 8).max(20), w - (w / 20).max(8)];
    let [top, bottom] = [(h / 8).max(15), h - (h / 6).max(18)];
    let rgb = |[r, g, b]: [u8; 3]| format!("#{r:02x}{g:02x}{b:02x}");
    let mut canvas =
        (format == ChartFormat::Png).then(|| RgbCanvas::new(w, h, spec.background_rgb));
    let mut svg = String::new();
    if canvas.is_none() {
        let _ = write!(
            svg,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">\n<rect width=\"100%\" height=\"100%\" fill=\"{}\"/>\n",
            rgb(spec.background_rgb)
        );
    }
    let project = |x: f64, y: f64| {
        [
            (left as f64 + x_axis.fraction(x).clamp(0.0, 1.0) * (right - left) as f64).round()
                as i32,
            (bottom as f64 - y_axis.fraction(y).clamp(0.0, 1.0) * (bottom - top) as f64).round()
                as i32,
        ]
    };
    let mut line = |[x1, y1]: [i32; 2], [x2, y2]: [i32; 2], color| {
        if let Some(canvas) = &mut canvas {
            canvas.draw_line(x1, y1, x2, y2, color);
        } else {
            let _ = writeln!(
                svg,
                "<line x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\" stroke=\"{}\"/>",
                rgb(color)
            );
        }
    };
    let ink = [34, 43, 57];
    for i in 0..=4 {
        let x = (left + (right - left) * i / 4) as i32;
        let y = (top + (bottom - top) * i / 4) as i32;
        let color = if i == 0 || i == 4 {
            ink
        } else {
            [221, 226, 235]
        };
        line([x, top as i32], [x, bottom as i32], color);
        line([left as i32, y], [right as i32, y], color);
    }

    for series in &chart.series {
        let mut previous = None;
        for (index, sample) in series.samples.iter().enumerate() {
            if index.is_multiple_of(256) && cancellation.is_cancelled() {
                return Err(ExportError::Cancelled);
            }
            if !sample.x.is_finite() || !sample.y.is_finite() {
                previous = None;
                continue;
            }
            let [x, y] = project(sample.x, sample.y);
            match chart.marks {
                Marks::Line => {
                    if let Some(previous) = previous {
                        line(previous, [x, y], series.color);
                    } else {
                        line([x - 1, y], [x + 1, y], series.color);
                    }
                    previous = Some([x, y]);
                }
                Marks::Points => {
                    line([x - 2, y], [x + 2, y], series.color);
                    line([x, y - 2], [x, y + 2], series.color);
                }
                Marks::Bars => {
                    let width = sample.width * 0.45;
                    let [lo, _] = project(sample.x - width, sample.y);
                    let [hi, _] = project(sample.x + width, sample.y);
                    let [_, end] = project(sample.x, if log_y { y_axis.value(0.0) } else { 0.0 });
                    line([lo, end], [lo, y], series.color);
                    line([lo, y], [hi, y], series.color);
                    line([hi, y], [hi, end], series.color);
                }
            }
        }
    }
    if let Some(mut canvas) = canvas {
        let label = |canvas: &mut RgbCanvas, x: usize, y: usize, text: &str, color| {
            bitmap_text(canvas, [x as i32, y as i32], text, color);
        };
        label(&mut canvas, left, 4, &spec.title, ink);
        label(&mut canvas, 3, top.saturating_sub(9), &spec.y_label, ink);
        label(&mut canvas, left, h.saturating_sub(10), &spec.x_label, ink);
        for i in 0..=4 {
            label(
                &mut canvas,
                left + (right - left) * i / 4,
                bottom + 4,
                &format!("{:.2e}", x_axis.value(i as f64 / 4.0)),
                ink,
            );
            label(
                &mut canvas,
                3,
                bottom - (bottom - top) * i / 4,
                &format!("{:.2e}", y_axis.value(i as f64 / 4.0)),
                ink,
            );
        }
        for (index, series) in chart.series.iter().enumerate() {
            label(
                &mut canvas,
                left + (right - left) / 2,
                top + 9 * (index + 1),
                &series.name,
                series.color,
            );
        }
        return Ok(encode_png_with_labels(
            spec.width,
            spec.height,
            spec.dpi,
            &canvas.rgb,
            provenance,
            Some([&spec.title, &spec.x_label, &spec.y_label]),
        ));
    }
    let mut text = |x: usize, y: usize, content: &str, size: usize, color| {
        let _ = writeln!(
            svg,
            "<text x=\"{x}\" y=\"{y}\" font-family=\"sans-serif\" font-size=\"{size}\" fill=\"{}\">{}</text>",
            rgb(color),
            xml_escape(content)
        );
    };
    text(left, top.saturating_sub(8), &spec.title, 16, ink);
    text(left, h.saturating_sub(7), &spec.x_label, 12, ink);
    text(3, top.saturating_sub(3), &spec.y_label, 10, ink);
    for i in 0..=4 {
        text(
            left + (right - left) * i / 4,
            bottom + 12,
            &format!("{:.3e}", x_axis.value(i as f64 / 4.0)),
            10,
            ink,
        );
        text(
            3,
            bottom - (bottom - top) * i / 4,
            &format!("{:.3e}", y_axis.value(i as f64 / 4.0)),
            10,
            ink,
        );
    }
    for (index, series) in chart.series.iter().enumerate() {
        text(
            left + (right - left) / 2,
            top + 12 * (index + 1),
            &series.name,
            11,
            series.color,
        );
    }
    svg.push_str("</svg>\n");
    Ok(svg.into_bytes())
}

fn bitmap_text(canvas: &mut RgbCanvas, [x, y]: [i32; 2], text: &str, color: [u8; 3]) {
    for (i, character) in text.chars().enumerate().take(256) {
        let glyph: [u8; 7] = match character.to_ascii_uppercase() {
            'A' => [14, 17, 17, 31, 17, 17, 17],
            'B' => [30, 17, 17, 30, 17, 17, 30],
            'C' => [14, 17, 16, 16, 16, 17, 14],
            'D' => [30, 17, 17, 17, 17, 17, 30],
            'E' => [31, 16, 16, 30, 16, 16, 31],
            'F' => [31, 16, 16, 30, 16, 16, 16],
            'G' => [14, 17, 16, 23, 17, 17, 15],
            'H' => [17, 17, 17, 31, 17, 17, 17],
            'I' => [14, 4, 4, 4, 4, 4, 14],
            'J' => [7, 2, 2, 2, 2, 18, 12],
            'K' => [17, 18, 20, 24, 20, 18, 17],
            'L' => [16, 16, 16, 16, 16, 16, 31],
            'M' => [17, 27, 21, 21, 17, 17, 17],
            'N' => [17, 25, 21, 19, 17, 17, 17],
            'O' => [14, 17, 17, 17, 17, 17, 14],
            'P' => [30, 17, 17, 30, 16, 16, 16],
            'Q' => [14, 17, 17, 17, 21, 18, 13],
            'R' => [30, 17, 17, 30, 20, 18, 17],
            'S' => [15, 16, 16, 14, 1, 1, 30],
            'T' => [31, 4, 4, 4, 4, 4, 4],
            'U' => [17, 17, 17, 17, 17, 17, 14],
            'V' => [17, 17, 17, 17, 17, 10, 4],
            'W' => [17, 17, 17, 21, 21, 27, 17],
            'X' => [17, 17, 10, 4, 10, 17, 17],
            'Y' => [17, 17, 10, 4, 4, 4, 4],
            'Z' => [31, 1, 2, 4, 8, 16, 31],
            '0' => [14, 17, 19, 21, 25, 17, 14],
            '1' => [4, 12, 4, 4, 4, 4, 14],
            '2' | '²' => [14, 17, 1, 2, 4, 8, 31],
            '3' | '³' => [30, 1, 1, 14, 1, 1, 30],
            '4' => [2, 6, 10, 18, 31, 2, 2],
            '5' => [31, 16, 16, 30, 1, 1, 30],
            '6' => [14, 16, 16, 30, 17, 17, 14],
            '7' => [31, 1, 2, 4, 4, 4, 4],
            '8' => [14, 17, 17, 14, 17, 17, 14],
            '9' => [14, 17, 17, 15, 1, 1, 14],
            '-' => [0, 0, 0, 31, 0, 0, 0],
            '+' => [0, 4, 4, 31, 4, 4, 0],
            '.' => [0, 0, 0, 0, 0, 4, 4],
            '_' => [0, 0, 0, 0, 0, 0, 31],
            '/' => [1, 1, 2, 4, 8, 16, 16],
            '(' => [2, 4, 8, 8, 8, 4, 2],
            ')' => [8, 4, 2, 2, 2, 4, 8],
            ' ' => [0; 7],
            _ => [14, 17, 1, 2, 4, 0, 4],
        };
        for (row, mask) in glyph.into_iter().enumerate() {
            for column in 0..5 {
                if mask & (1 << (4 - column)) != 0 {
                    canvas.set_pixel(x + 6 * i as i32 + column, y + row as i32, color);
                }
            }
        }
    }
}
