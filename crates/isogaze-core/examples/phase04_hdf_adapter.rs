//! Production adapter ROI read: `phase04_hdf_adapter <source.vtkhdf> <x0 x1 y0 y1 z0 z1> <expected_cells> <expected_sum>`.
//! Prints `elapsed_us,cells,output_bytes` after verifying cell count and the exact sum of `pressure`.
use isogaze_core::{
    Association,
    adapter::{AdapterConfig, AdapterRequest, read_adapter},
    graph::CancellationToken,
    resources::{Budget, Resources},
    vtk_series::SourceGeneration,
};
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let mut extent = [0i64; 6];
    for (slot, value) in extent.iter_mut().zip(&args[2..8]) {
        *slot = value.parse()?;
    }
    let expected_cells: usize = args[8].parse()?;
    let expected_sum: f64 = args[9].parse()?;
    let mut config = AdapterConfig::discover_default()?;
    config.output_limit = 256 * 1024 * 1024;
    config.memory_reservation = 256 * 1024 * 1024;
    let budget = Budget::new(Resources {
        memory: config.memory_reservation,
        disk: config.output_limit * 2 + 1024 * 1024,
        shared: 0,
    });
    let authority = SourceGeneration::default();
    let request = AdapterRequest {
        format: "vtkhdf".into(),
        source: args[1].clone().into(),
        block: None,
        object_kind: None,
        time: None,
        fields: Some(vec![(Association::Cell, "pressure".into())]),
        extent: Some(extent),
    };
    let start = Instant::now();
    let result = read_adapter(
        &config,
        &request,
        &budget,
        &CancellationToken::default(),
        &authority,
        authority.current(),
    )?;
    let elapsed = start.elapsed().as_micros();
    let field = result
        .dataset
        .field(Association::Cell, "pressure")
        .ok_or("pressure missing")?;
    let cells = result.dataset.cells.types.len();
    let sum: f64 = (0..cells)
        .map(|i| field.values.value_f64(i).unwrap_or(f64::NAN))
        .sum();
    let expected_bounds = [
        [extent[0] as f64, extent[1] as f64],
        [extent[2] as f64, extent[3] as f64],
        [extent[4] as f64, extent[5] as f64],
    ];
    if result.dataset.bounds() != Some(expected_bounds) {
        return Err(format!("ROI bounds mismatch: {:?}", result.dataset.bounds()).into());
    }
    if cells != expected_cells || sum != expected_sum {
        return Err(format!("ROI mismatch: {cells} cells, sum {sum}").into());
    }
    println!("{elapsed},{cells},{}", result.output_bytes);
    Ok(())
}
