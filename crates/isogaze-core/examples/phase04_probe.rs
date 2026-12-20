//! Process-isolated probes for tools/phase04_gate_bench.py.
use isogaze_core::{
    catalog::catalog_vtu_ascii,
    graph::CancellationToken,
    resources::{Budget, ResourceError, Resources, StreamError, stream_file_range},
    vtk_bounds::catalog_vtu_ascii_with_bounds,
};
use std::{fs::File, time::Instant};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let start = Instant::now();
    match args.get(1).map(String::as_str) {
        Some("catalog") => {
            let catalog = catalog_vtu_ascii(&args[2])?;
            let expected: usize = args[3].parse()?;
            if catalog.number_of_points != expected || catalog.number_of_cells != 0 {
                return Err("catalog mismatch".into());
            }
            println!(
                "{},{}",
                start.elapsed().as_micros(),
                catalog.number_of_points
            );
        }
        Some("bounds") => {
            let expected: usize = args[3].parse()?;
            let (catalog, bounds) = catalog_vtu_ascii_with_bounds(&args[2])?;
            if catalog.number_of_points != expected || bounds != Some([[0.0, 0.0]; 3]) {
                return Err("bounds mismatch".into());
            }
            println!(
                "{},{},0|0|0|0|0|0",
                start.elapsed().as_micros(),
                catalog.number_of_points
            );
        }
        Some("range") => {
            let offset: u64 = args[3].parse()?;
            let length: u64 = args[4].parse()?;
            let chunk: usize = args[5].parse()?;
            let mut file = File::open(&args[2])?;
            let budget = Budget::new(Resources {
                memory: chunk as u64,
                disk: 0,
                ..Resources::default()
            });
            let mut sum = 0u64;
            let mut observed_peak = 0;
            let bytes = stream_file_range(
                &mut file,
                offset..offset.checked_add(length).ok_or("range overflow")?,
                chunk,
                &budget,
                &CancellationToken::default(),
                |_, data| {
                    observed_peak = observed_peak.max(budget.used().memory);
                    sum += data.iter().map(|&b| b as u64).sum::<u64>();
                    Ok(())
                },
            )?;
            if bytes != length || sum != 24 || budget.used().memory != 0 {
                return Err("range verification failed".into());
            }
            println!(
                "{},{},{},{},{}",
                start.elapsed().as_micros(),
                bytes,
                sum,
                observed_peak,
                budget.used().memory
            );
        }
        Some("cancel") => {
            let offset: u64 = args[3].parse()?;
            let length: u64 = args[4].parse()?;
            let chunk: usize = args[5].parse()?;
            let mut file = File::open(&args[2])?;
            let budget = Budget::new(Resources {
                memory: chunk as u64,
                disk: 0,
                ..Resources::default()
            });
            let token = CancellationToken::default();
            let mut chunks = 0;
            let mut cancelled_at = None;
            let result = stream_file_range(
                &mut file,
                offset..offset.checked_add(length).ok_or("range overflow")?,
                chunk,
                &budget,
                &token,
                |_, _| {
                    chunks += 1;
                    if chunks == 10 {
                        cancelled_at = Some(Instant::now());
                        token.cancel();
                    }
                    Ok(())
                },
            );
            let elapsed = cancelled_at
                .ok_or("stream ended before cancellation")?
                .elapsed()
                .as_micros();
            if !matches!(result, Err(StreamError::Resource(ResourceError::Cancelled)))
                || chunks != 10
                || budget.used().memory != 0
            {
                return Err("cancellation verification failed".into());
            }
            println!("{elapsed},{chunks},{}", budget.used().memory);
        }
        _ => return Err("expected catalog or range".into()),
    }
    Ok(())
}
