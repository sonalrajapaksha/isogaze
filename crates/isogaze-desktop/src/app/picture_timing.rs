use super::{picture_work::CameraFit, viewport_raster::GpuView, *};
use crate::app::inside::tests::opened;
use eframe::{egui_wgpu, wgpu};
use isogaze_core::{CellBlock, Field, NumericBuffer};

const WINDOW: egui::Vec2 = egui::vec2(1440.0, 900.0);

pub(super) fn sheet_or_block(cells: usize, is_shell: bool) -> Dataset {
    let side = if is_shell {
        (cells as f64).sqrt().round() as usize
    } else {
        (cells as f64).cbrt().round() as usize
    };
    let layers = if is_shell { 0 } else { side };
    let row = side + 1;
    let layer = row * row;
    let points: Vec<[f64; 3]> = (0..layer * (layers + 1))
        .map(|index| {
            let [x, y, z] = [index % row, index / row % row, index / layer]
                .map(|part| part as f64 / side as f64);
            [x, y, z + 0.1 * (9.0 * x).sin() * (7.0 * y).cos()]
        })
        .collect();
    let mut connectivity = Vec::new();
    let mut count = 0;
    for z in 0..layers.max(1) {
        for y in 0..side {
            for x in 0..side {
                let first = z * layer + y * row + x;
                let base = [first, first + 1, first + 1 + row, first + row];
                connectivity.extend(base.map(|point| point as u64));
                if !is_shell {
                    connectivity.extend(base.map(|point| (point + layer) as u64));
                }
                count += 1;
            }
        }
    }
    let corners = if is_shell { 4 } else { 8 };
    let field = |name: &str, factor: f64| Field {
        name: name.into(),
        association: Association::Point,
        components: 1,
        values: NumericBuffer::F64(
            points
                .iter()
                .map(|[x, y, z]| factor * (x * y + z))
                .collect(),
        ),
    };
    let fields = vec![field("pressure", 1.0), field("temperature", -3.0)];
    Dataset::new(
        99,
        points,
        CellBlock {
            types: vec![if is_shell { 9 } else { 12 }; count].into(),
            offsets: (1..=count as u64).map(|cell| cell * corners).collect(),
            connectivity: connectivity.into(),
        },
        fields,
    )
    .unwrap()
}

fn window() -> egui_wgpu::RenderState {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (device, queue) = pollster::block_on(
        adapter.request_device(&isogaze_render::gpu::device_descriptor(&adapter)),
    )
    .unwrap();
    let format = wgpu::TextureFormat::Bgra8Unorm;
    let renderer = egui_wgpu::Renderer::new(&device, format, Default::default());
    egui_wgpu::RenderState {
        adapter,
        available_adapters: Vec::new(),
        instance,
        device,
        queue,
        target_format: format,
        renderer: Arc::new(egui::mutex::RwLock::new(renderer)),
    }
}

struct Holds {
    context: egui::Context,
    window: egui_wgpu::RenderState,
    frame: eframe::Frame,
}

impl Holds {
    fn frame(&mut self, app: &mut DesktopApp) -> Duration {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW)),
            ..Default::default()
        };
        let started = Instant::now();
        let frame = &mut self.frame;
        self.context
            .run_ui(input, |ui| eframe::App::ui(app, ui, frame))
            .textures_delta
            .clear();
        self.window
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        started.elapsed()
    }

    fn until_shown(&mut self, app: &mut DesktopApp, step: &str, act: impl FnOnce(&mut DesktopApp)) {
        let started = Instant::now();
        act(app);
        let asked = started.elapsed();
        let mut frames = vec![asked];
        while app.picture_work.is_busy() {
            frames.push(self.frame(app));
            std::thread::sleep(Duration::from_millis(4));
        }
        let shown = started.elapsed();
        frames.extend((0..30).map(|_| self.frame(app)));
        let turned: Vec<_> = (0..30)
            .map(|_| {
                app.camera.orbit(0.05, 0.01);
                app.viewport_raster.last_motion = Some(Instant::now());
                app.render_dirty = true;
                self.frame(app)
            })
            .collect();
        let longest = |frames: &[Duration]| {
            frames
                .iter()
                .max()
                .copied()
                .unwrap_or_default()
                .as_secs_f64()
                * 1000.0
        };
        println!(
            "{step}: request {:.1} ms, shown after {:.0} ms, longest hold {:.1} ms, while turning {:.1} ms",
            asked.as_secs_f64() * 1000.0,
            shown.as_secs_f64() * 1000.0,
            longest(&frames),
            longest(&turned),
        );
    }
}

#[test]
#[ignore = "measures time; run it alone with --release"]
fn how_long_the_window_is_held_by_large_models() {
    let millions: f64 = std::env::var("ISOGAZE_TEST_MILLION_CELLS")
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(1.0);
    for is_shell in [false, true] {
        let mut app = opened("f-cube.vtu");
        let window = window();
        app.use_graphics_card(GpuView::new(&window).unwrap());
        let mut holds = Holds {
            context: egui::Context::default(),
            window,
            frame: eframe::Frame::_new_kittest(),
        };
        for _ in 0..5 {
            holds.frame(&mut app);
        }
        let dataset = Arc::new(sheet_or_block((millions * 1e6) as usize, is_shell));
        println!(
            "{} of {} cells",
            if is_shell { "shell" } else { "solid" },
            dataset.cells.types.len()
        );
        holds.until_shown(&mut app, "open", |app| {
            app.committed_outputs = None;
            app.active_dataset = Some(dataset);
            app.order_picture(CameraFit {
                wanted: true,
                ..CameraFit::default()
            });
        });
        holds.until_shown(&mut app, "another field", |app| {
            app.active_field = Some((Association::Point, "temperature".into()));
            app.rebuild_render_snapshot();
        });
        holds.until_shown(&mut app, "surface and edges", |app| {
            app.representation = RepresentationMode::SurfaceWithEdges;
            app.render_dirty = true;
        });
        assert_eq!(app.picture_work.state(), None);
        assert!(app.viewport_raster.software_reason.is_none());
    }
}
