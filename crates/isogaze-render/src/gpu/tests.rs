use super::*;
use crate::{ColorMap, Framebuffer, RenderQuality, VectorDisplay, draw_axes, render_view};
use isogaze_core::{Association, vtk_xml::parse_vtu_ascii};

const F_MESH: &str = include_str!("../../../../fixtures/phase-02/f-mesh.vtu");
const F_CUBE: &str = include_str!("../../../../fixtures/phase-02/f-cube.vtu");

pub(crate) fn device() -> Option<GpuRenderer> {
    match GpuRenderer::without_window() {
        Ok(renderer) => Some(renderer),
        Err(error) => {
            isogaze_test_support::skip(format!("a graphics card test: {error}"));
            None
        }
    }
}

fn snapshot(fixture: &str, glyphs: bool) -> Arc<RenderSnapshot> {
    RenderSnapshot::build(
        Arc::new(parse_vtu_ascii(fixture, 1).unwrap()),
        None,
        1,
        RenderQuality::Exact,
        Some((Association::Point, "pressure".into())),
        VectorDisplay::Magnitude,
        ColorMap::Viridis,
        glyphs,
    )
}

fn different_share(software: &Framebuffer, pixels: &[u8], tolerance: u8) -> f64 {
    let different = software
        .rgb
        .chunks(3)
        .zip(pixels.chunks(4))
        .filter(|(a, b)| {
            a.iter()
                .zip(b.iter())
                .any(|(a, b)| a.abs_diff(*b) > tolerance)
        })
        .count();
    different as f64 / (software.width * software.height) as f64
}

#[test]
fn both_paths_draw_the_same_picture() {
    let Some(mut renderer) = device() else {
        return;
    };
    let size = [320, 240];
    let mut software = Framebuffer::new(size[0], size[1]);
    for fixture in [F_MESH, F_CUBE] {
        for mode in [CameraMode::Perspective, CameraMode::Orthographic] {
            for (representation, opacity, most_different) in [
                (RepresentationMode::Surface, 1.0, 0.004),
                (RepresentationMode::SurfaceWithEdges, 1.0, 0.02),
                (RepresentationMode::Wireframe, 1.0, 0.02),
                (RepresentationMode::Points, 1.0, 0.01),
                (RepresentationMode::Surface, 0.4, 0.008),
                (RepresentationMode::SurfaceWithEdges, 0.4, 0.03),
            ] {
                for background in [[18, 22, 28, 255], [240, 240, 236, 255]] {
                    let snapshot = snapshot(fixture, representation == RepresentationMode::Points);
                    let mut camera = Camera {
                        mode,
                        ..Camera::default()
                    };
                    camera.reset_to_bounds(snapshot.radius);
                    let style = ViewStyle {
                        representation,
                        opacity,
                        background,
                        ..ViewStyle::default()
                    };
                    renderer
                        .draw(&snapshot, &camera, &style, size, 0..1)
                        .unwrap();
                    render_view(&snapshot, &camera, &style, &mut software);
                    draw_axes(&mut software, &camera, style.has_light_background());
                    let share = different_share(&software, &renderer.read_pixels().unwrap(), 3);
                    assert!(
                        share <= most_different,
                        "{representation:?} {mode:?} {opacity}: {share}"
                    );
                }
            }
        }
    }
}

#[test]
fn both_paths_pick_the_same_cell() {
    let Some(mut renderer) = device() else {
        return;
    };
    let size = [160, 120];
    let mut software = Framebuffer::new(size[0], size[1]);
    for opacity in [1.0, 0.5] {
        for representation in [RepresentationMode::Surface, RepresentationMode::Points] {
            let snapshot = snapshot(F_MESH, true);
            let mut camera = Camera::default();
            camera.reset_to_bounds(snapshot.radius);
            let style = ViewStyle {
                representation,
                opacity,
                ..ViewStyle::default()
            };
            render_view(&snapshot, &camera, &style, &mut software);
            let mut different = 0;
            let mut hits = 0;
            for y in (3..size[1]).step_by(4) {
                for x in (3..size[0]).step_by(4) {
                    let found = renderer
                        .pick(&snapshot, &camera, &style, size, [x, y])
                        .unwrap();
                    hits += usize::from(found.is_some());
                    different += usize::from(found != software.primitive_at(x, y));
                }
            }
            assert!(different <= 12, "{representation:?} {different}");
            assert!(hits > 5);
        }
    }
}

#[test]
fn a_clear_background_stays_clear() {
    let Some(mut renderer) = device() else {
        return;
    };
    let snapshot = snapshot(F_CUBE, false);
    let mut camera = Camera::default();
    camera.reset_to_bounds(snapshot.radius);
    let style = ViewStyle {
        background: [0; 4],
        ..ViewStyle::default()
    };
    renderer
        .draw(&snapshot, &camera, &style, [90, 90], 0..8)
        .unwrap();
    let pixels = renderer.read_pixels().unwrap();
    assert_eq!(pixels[3], 0);
    assert_eq!(pixels[(45 * 90 + 45) * 4 + 3], 255);
    let partly = pixels
        .chunks(4)
        .filter(|pixel| (1..255).contains(&pixel[3]));
    assert!(partly.count() > 20);
}

#[test]
fn a_destroyed_device_reports_a_loss() {
    let Some(mut renderer) = device() else {
        return;
    };
    let snapshot = snapshot(F_CUBE, false);
    let camera = Camera::default();
    renderer.device().destroy();
    let _ = renderer.wait();
    let result = renderer.draw(&snapshot, &camera, &ViewStyle::default(), [64, 64], 0..1);
    assert!(result.is_err());
}

fn with_volume(opacity: f32) -> Arc<RenderSnapshot> {
    let snapshot = snapshot(F_MESH, false);
    let grid = crate::VolumeGrid::resample(
        &snapshot.dataset,
        &crate::VolumeRequest {
            association: Association::Point,
            name: "pressure".into(),
            display: VectorDisplay::Magnitude,
            samples: 48,
        },
        &Default::default(),
    )
    .unwrap();
    snapshot
        .with_opacities(crate::Opacities {
            source: opacity,
            ..Default::default()
        })
        .with_volume(Arc::new(grid), &crate::OpacityCurve::default())
}

#[test]
fn both_paths_draw_the_same_volume() {
    let Some(mut renderer) = device() else {
        return;
    };
    let size = [240, 180];
    let mut software = Framebuffer::new(size[0], size[1]);
    let mut pictures = Vec::new();
    for opacity in [0.0, 0.4] {
        let snapshot = with_volume(opacity);
        for mode in [CameraMode::Perspective, CameraMode::Orthographic] {
            let mut camera = Camera {
                mode,
                ..Camera::default()
            };
            camera.reset_to_bounds(snapshot.radius);
            let style = ViewStyle {
                representation: RepresentationMode::Surface,
                ..ViewStyle::default()
            };
            renderer
                .draw(&snapshot, &camera, &style, size, 0..1)
                .unwrap();
            render_view(&snapshot, &camera, &style, &mut software);
            draw_axes(&mut software, &camera, style.has_light_background());
            let pixels = renderer.read_pixels().unwrap();
            let share = different_share(&software, &pixels, 3);
            assert!(share < 0.01, "{opacity} {mode:?} {share}");
            pictures.push(pixels);
        }
    }
    assert_ne!(pictures[0], pictures[2]);
    let drawn = pictures[0]
        .chunks(4)
        .filter(|pixel| pixel[..3] != pictures[0][..3])
        .count();
    assert!(drawn > 2000, "{drawn}");
}
