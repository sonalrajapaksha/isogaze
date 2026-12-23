use isogaze_core::{Association, CellBlock, Dataset, Field, NumericBuffer};
use isogaze_render::{
    Camera, ColorMap, Framebuffer, RenderQuality, RenderSnapshot, RepresentationMode,
    VectorDisplay, ViewStyle, gpu::GpuRenderer, render_view,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const SIZE: [usize; 2] = [1920, 1080];
const TURNS: usize = 60;

fn grid(counts: [usize; 3]) -> Dataset {
    let [nx, ny, nz] = counts;
    let row = nx + 1;
    let layer = row * (ny + 1);
    let is_shell = nz == 0;
    let mut points = Vec::with_capacity(layer * (nz + 1));
    let longest = nx.max(ny).max(nz) as f64;
    for k in 0..=nz {
        for j in 0..=ny {
            for i in 0..=nx {
                let [x, y, z] = [i, j, k].map(|n| n as f64 / longest);
                let wave = 0.1 * (9.0 * x).sin() * (7.0 * y).cos();
                points.push([x, y, z + wave]);
            }
        }
    }
    let cells = nx * ny * nz.max(1);
    let corners = if is_shell { 4 } else { 8 };
    let mut connectivity = Vec::with_capacity(cells * corners);
    for k in 0..nz.max(1) {
        for j in 0..ny {
            for i in 0..nx {
                let a = k * layer + j * row + i;
                let base = [a, a + 1, a + 1 + row, a + row];
                connectivity.extend(base.map(|point| point as u64));
                if !is_shell {
                    connectivity.extend(base.map(|point| (point + layer) as u64));
                }
            }
        }
    }
    let values: Vec<f64> = points.iter().map(|[x, y, z]| x * y + z).collect();
    Dataset::new(
        1,
        points,
        CellBlock {
            types: vec![if is_shell { 9 } else { 12 }; cells].into(),
            offsets: (1..=cells).map(|cell| (cell * corners) as u64).collect(),
            connectivity: connectivity.into(),
        },
        vec![Field {
            name: "value".into(),
            association: Association::Point,
            components: 1,
            values: NumericBuffer::F64(values.into()),
        }],
    )
    .expect("the grid is valid")
}

fn milliseconds(time: Duration) -> f64 {
    1000.0 * time.as_secs_f64()
}

fn main() {
    let mut arguments = std::env::args().skip(1);
    let kind = arguments.next().unwrap_or_else(|| "solid".into());
    let millions: usize = arguments
        .next()
        .and_then(|count| count.parse().ok())
        .unwrap_or(1);
    let cells = millions * 1_000_000;
    let counts = if kind == "shell" {
        let side = (cells as f64).sqrt().round() as usize;
        [side, side, 0]
    } else {
        let side = (cells as f64).cbrt().round() as usize;
        [side; 3]
    };
    let dataset = Arc::new(grid(counts));
    println!("{kind}: {} cells", dataset.cells.types.len());
    let started = Instant::now();
    let snapshot = RenderSnapshot::build(
        dataset,
        None,
        1,
        RenderQuality::Exact,
        Some((Association::Point, "value".into())),
        VectorDisplay::Magnitude,
        ColorMap::Viridis,
        false,
    );
    println!(
        "prepare once: {:.0} ms, {} triangles, {} MB",
        milliseconds(started.elapsed()),
        snapshot.triangles.len(),
        snapshot.estimated_bytes / 1_000_000,
    );
    let mut camera = Camera::default();
    camera.reset_to_bounds(snapshot.radius);
    let style = |representation, moving| ViewStyle {
        representation,
        moving,
        ..ViewStyle::default()
    };
    match GpuRenderer::without_window() {
        Err(error) => println!("no graphics card: {error}"),
        Ok(mut gpu) => {
            let started = Instant::now();
            let surface = style(RepresentationMode::Surface, true);
            gpu.draw(&snapshot, &camera, &surface, SIZE, 0..1).unwrap();
            gpu.wait().unwrap();
            println!("first frame: {:.0} ms", milliseconds(started.elapsed()));
            for (name, representation, moving) in [
                ("surface", RepresentationMode::Surface, true),
                (
                    "surface and edges",
                    RepresentationMode::SurfaceWithEdges,
                    true,
                ),
            ] {
                let style = style(representation, moving);
                let mut times: Vec<f64> = (0..TURNS)
                    .map(|_| {
                        camera.yaw += 0.05;
                        let started = Instant::now();
                        gpu.draw(&snapshot, &camera, &style, SIZE, 0..1).unwrap();
                        gpu.wait().unwrap();
                        milliseconds(started.elapsed())
                    })
                    .collect();
                times.sort_by(f64::total_cmp);
                println!(
                    "graphics card, {name}: median {:.1} ms, slowest {:.1} ms",
                    times[TURNS / 2],
                    times[TURNS - 1],
                );
            }
        }
    }
    let mut fb = Framebuffer::new(SIZE[0], SIZE[1]);
    let surface = style(RepresentationMode::Surface, false);
    let started = Instant::now();
    for _ in 0..3 {
        camera.yaw += 0.05;
        render_view(&snapshot, &camera, &surface, &mut fb);
    }
    println!(
        "processor, surface: {:.0} ms",
        milliseconds(started.elapsed()) / 3.0
    );
}
