//! Small, repeatable Phase 04 smoke harness. See phase-04-resource-evidence.md for limits.
use isogaze_core::{
    graph::CancellationToken,
    resources::{Budget, Resources, supervise_adapter},
    vtk_series::read_selected_vtu_frame_admitted,
};
use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    path::PathBuf,
    process::Command,
    thread,
    time::{Duration, Instant},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let logical_bytes: u64 = args.get(1).ok_or("supply sparse logical bytes")?.parse()?;
    let trials: usize = args.get(2).map_or(Ok(10), |v| v.parse())?;
    if trials == 0 {
        return Err("trials must be positive".into());
    }
    let dir = std::env::temp_dir().join(format!("isogaze-phase04-bench-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let sparse = File::create(dir.join("unselected.vtu"))?;
        sparse.set_len(logical_bytes)?;
        let fixture =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
        fs::copy(fixture, dir.join("selected.vtu"))?;
        println!(
            "kind,entries,trial,elapsed_us,manifest_bytes,frame_bytes,opened,logical_unselected_bytes,result"
        );
        for entries in [900, 30_000, 160_000] {
            let manifest = dir.join("series.pvd");
            let mut out = BufWriter::new(File::create(&manifest)?);
            write!(out, "<VTKFile type=\"Collection\"><Collection>")?;
            for i in 0..entries {
                let file = if i + 1 == entries {
                    "selected.vtu"
                } else {
                    "unselected.vtu"
                };
                write!(out, "<DataSet timestep=\"{i}\" file=\"{file}\"/>")?;
            }
            write!(out, "</Collection></VTKFile>")?;
            out.flush()?;
            let budget = Budget::new(Resources {
                memory: 128 * 1024 * 1024,
                disk: 0,
                ..Resources::default()
            });
            for trial in 0..trials {
                let start = Instant::now();
                let frame = read_selected_vtu_frame_admitted(
                    &manifest,
                    entries - 1,
                    1,
                    &budget,
                    Resources {
                        memory: 128 * 1024 * 1024,
                        disk: 0,
                        ..Resources::default()
                    },
                    &CancellationToken::default(),
                )?;
                let elapsed = start.elapsed().as_micros();
                let good = frame.selected.frame_files_opened == 1
                    && frame.selected.frame.dataset.points.len() == 8
                    && frame.selected.frame.time == (entries - 1) as f64;
                println!(
                    "pvd_flat,{entries},{trial},{elapsed},{},{},{},{},{}",
                    frame.selected.manifest_bytes_read,
                    frame.selected.frame_bytes_read,
                    frame.selected.frame_files_opened,
                    logical_bytes,
                    if good { "ok" } else { "bad" }
                );
                if !good {
                    return Err("wrong selected frame".into());
                }
            }
        }
        #[cfg(unix)]
        for trial in 0..trials {
            let ready = dir.join(format!("ready-{trial}"));
            let ready_child = ready.clone();
            let token = CancellationToken::default();
            let worker_token = token.clone();
            let worker = thread::spawn(move || {
                supervise_adapter(
                    Command::new("sh")
                        .arg("-c")
                        .arg("touch \"$1\"; exec sleep 30")
                        .arg("adapter")
                        .arg(ready_child),
                    &worker_token,
                )
            });
            let deadline = Instant::now() + Duration::from_secs(5);
            while !ready.exists() {
                if Instant::now() >= deadline {
                    token.cancel();
                    let _ = worker.join();
                    return Err("adapter did not start".into());
                }
                thread::sleep(Duration::from_millis(1));
            }
            let start = Instant::now();
            token.cancel();
            let result = worker.join().map_err(|_| "adapter thread panicked")??;
            println!(
                "adapter_cancel,0,{trial},{},0,0,0,0,{}",
                start.elapsed().as_micros(),
                if result.is_none() { "ok" } else { "bad" }
            );
            if result.is_some() {
                return Err("adapter exited before cancellation".into());
            }
        }
        Ok(())
    })();
    fs::remove_dir_all(&dir)?;
    result
}
