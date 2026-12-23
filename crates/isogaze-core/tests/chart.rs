use std::{
    fs,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use isogaze_core::{
    Association,
    chart::{ChartField, ChartKind, build_chart},
    export::{ChartExport, ChartFormat, FigureSpec, export_chart},
    graph::CancellationToken,
    synthetic::unit_cube_pressure,
    vtk_series::{Frame, TimeSeries},
};

fn pressure(association: Association) -> ChartField {
    ChartField {
        association,
        name: "pressure".into(),
    }
}

#[test]
fn line_and_time_charts_preserve_exact_values_and_source_links() {
    let mesh = Arc::new(unit_cube_pressure(1).unwrap());
    let chart = build_chart(
        ChartKind::Line {
            start: [0.0; 3],
            end: [1.0; 3],
            count: 5,
        },
        &mesh,
        None,
        None,
        &[pressure(Association::Point), pressure(Association::Cell)],
        || false,
    )
    .unwrap();
    assert_eq!(chart.series[0].samples[2].position, Some([0.5; 3]));
    for (i, sample) in chart.series[0].samples.iter().enumerate() {
        assert!((sample.y - (100.0 + 70.0 * i as f64 / 4.0)).abs() < 1e-12);
    }
    assert_eq!(chart.series[1].samples[0].y, 135.0);
    assert!(chart.axes(true, false).is_err());
    let frames = [0.0, 0.1, 1.3]
        .into_iter()
        .map(|time| Frame {
            time,
            dataset: Arc::clone(&mesh),
        })
        .collect();
    let series = TimeSeries { frames };
    let history = build_chart(
        ChartKind::Time {
            point: [0.5; 3],
            cell: Some(0),
        },
        &mesh,
        Some(&series),
        None,
        &[pressure(Association::Cell)],
        || false,
    )
    .unwrap();
    assert_eq!(history.series[0].samples[2].x, 1.3);
    assert_eq!(history.series[0].samples[2].time, Some(1.3));
    assert_eq!(history.series[0].samples[2].y, 135.0);
}

#[test]
fn histogram_counts_and_scatter_exports_keep_all_samples() {
    let mesh = unit_cube_pressure(1).unwrap();
    let field = pressure(Association::Point);
    let histogram = build_chart(
        ChartKind::Histogram { bins: 4 },
        &mesh,
        None,
        None,
        std::slice::from_ref(&field),
        || false,
    )
    .unwrap();
    assert_eq!(
        histogram.series[0]
            .samples
            .iter()
            .map(|sample| sample.y)
            .sum::<f64>(),
        8.0
    );
    let chart = build_chart(
        ChartKind::Scatter,
        &mesh,
        None,
        Some(&field),
        std::slice::from_ref(&field),
        || false,
    )
    .unwrap();
    let spec = FigureSpec::default_history("pressure");
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let directory =
        std::env::temp_dir().join(format!("isogaze-chart-{}-{suffix}", std::process::id()));
    for format in [ChartFormat::Csv, ChartFormat::Svg, ChartFormat::Png] {
        let path = directory.join(format!("plot.{}", format.extension()));
        let artifact = export_chart(
            ChartExport {
                chart: &chart,
                spec: &spec,
                log_axes: [false, true],
                source_path: "test.vtu".as_ref(),
                source_sha256: "",
            },
            format,
            &path,
            &CancellationToken::default(),
        )
        .unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(artifact.provenance.sample_count, 8);
        match format {
            ChartFormat::Csv => assert_eq!(String::from_utf8(bytes).unwrap().lines().count(), 9),
            ChartFormat::Svg => assert!(String::from_utf8(bytes).unwrap().contains("<svg")),
            ChartFormat::Png => assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n"),
        }
        fs::remove_file(path).unwrap();
    }
    fs::remove_dir(directory).unwrap();
}
