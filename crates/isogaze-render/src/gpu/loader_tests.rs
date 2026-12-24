use super::*;
use crate::smooth::tests::{plain, sphere};

fn pixels(gpu: &mut GpuRenderer, snapshot: &Arc<RenderSnapshot>) -> Vec<u8> {
    let mut camera = Camera::default();
    camera.reset_to_bounds(snapshot.radius);
    gpu.draw(snapshot, &camera, &ViewStyle::default(), [200, 160], 0..1)
        .unwrap();
    gpu.read_pixels().unwrap()
}

#[test]
fn a_model_loaded_by_a_worker_gives_the_same_picture_and_needs_no_second_upload() {
    let Ok(mut direct) = GpuRenderer::without_window() else {
        return;
    };
    let mut window = GpuRenderer::without_window().unwrap();
    for scale in [1e-6, 1.0, 1e3] {
        let ball = plain(sphere(600, scale)).with_simpler();
        let simpler = Arc::clone(ball.for_turning().unwrap());
        let mut loader = window.loader();
        let source = Arc::clone(&ball);
        let loaded = std::thread::spawn(move || {
            loader.load(&source, &CancellationToken::default()).unwrap()
        })
        .join()
        .unwrap();
        assert!(Arc::ptr_eq(loaded.snapshot(), &ball));
        window.show_loaded(loaded).unwrap();
        assert_eq!(window.scenes.len(), 2);
        assert!(pixels(&mut window, &ball) == pixels(&mut direct, &ball));
        assert!(pixels(&mut window, &simpler) == pixels(&mut direct, &simpler));
        assert_eq!(window.scenes.len(), 2);
    }
}

#[test]
fn a_cancelled_load_stops() {
    let Ok(window) = GpuRenderer::without_window() else {
        return;
    };
    let cancelled = CancellationToken::default();
    cancelled.cancel();
    let ball = plain(sphere(100, 1.0));
    assert!(matches!(
        window.loader().load(&ball, &cancelled),
        Err(GpuError::Stopped)
    ));
}

#[test]
fn a_lost_card_ends_a_load_with_an_error() {
    let Ok(window) = GpuRenderer::without_window() else {
        return;
    };
    let mut loader = window.loader();
    window.device().destroy();
    let loaded = loader.load(
        &plain(sphere(600, 1.0)).with_simpler(),
        &CancellationToken::default(),
    );
    assert!(matches!(loaded, Err(GpuError::Device(_))));
}
