use eframe::egui;
use isogaze_core::graph::{NodeId, Operation};
use isogaze_core::operators::ClipShape;

use super::wording;
use crate::design::Palette;
use crate::outline::PipelineOutline;
use crate::render::{Camera, RenderSnapshot, world_projection};

const SHORTEST_STEP_PIXELS: f32 = 8.0;

#[derive(Default)]
pub(crate) struct SliceDragState {
    dragging: Option<ActivePlaneDrag>,
}

enum PlaneTarget {
    Slice { field: String },
    ClipPlane,
}

struct ActivePlaneDrag {
    node_id: NodeId,
    start_pointer: egui::Pos2,
    start_offset: f64,
    pixels_per_unit: f64,
    screen_dir: egui::Vec2,
    normal: [f64; 3],
    target: PlaneTarget,
    dirty_preview: bool,
}

pub(crate) enum SliceHandleEvent {
    None,
    DraggingPreview,
    CommittedExact,
}

impl SliceDragState {
    pub(crate) fn is_dragging(&self) -> bool {
        self.dragging.is_some()
    }

    pub(crate) fn interact_and_paint(
        &mut self,
        ui: &egui::Ui,
        rect: egui::Rect,
        camera: Camera,
        snapshot: &RenderSnapshot,
        outline: &mut PipelineOutline,
        palette: Palette,
    ) -> SliceHandleEvent {
        let Some(selected) = outline.selected_node_ref().cloned() else {
            self.dragging = None;
            return SliceHandleEvent::None;
        };
        let (normal, offset, target) = match &selected.operation {
            Operation::Slice {
                field,
                normal,
                offset,
            } => (
                *normal,
                *offset,
                PlaneTarget::Slice {
                    field: field.clone(),
                },
            ),
            Operation::Clip(clip) => match clip.shape {
                ClipShape::Plane { normal, offset } => (normal, offset, PlaneTarget::ClipPlane),
                _ => {
                    self.dragging = None;
                    return SliceHandleEvent::None;
                }
            },
            _ => {
                self.dragging = None;
                return SliceHandleEvent::None;
            }
        };

        let norm_len =
            (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
        if !norm_len.is_finite() || norm_len <= 1e-12 {
            self.dragging = None;
            return SliceHandleEvent::None;
        }
        let unit_n = [
            normal[0] / norm_len,
            normal[1] / norm_len,
            normal[2] / norm_len,
        ];

        let distance = offset / norm_len;

        let bounds = isogaze_render::dataset_bounds(&snapshot.dataset);
        let centroid = bounds.map_or([0.0; 3], |b| b.centroid);
        let current_proj =
            centroid[0] * unit_n[0] + centroid[1] * unit_n[1] + centroid[2] * unit_n[2];
        let plane_center = [
            centroid[0] + (distance - current_proj) * unit_n[0],
            centroid[1] + (distance - current_proj) * unit_n[1],
            centroid[2] + (distance - current_proj) * unit_n[2],
        ];
        let step = f64::from(snapshot.radius).max(1e-6) * 0.25;
        let tip_world = [
            plane_center[0] + unit_n[0] * step,
            plane_center[1] + unit_n[1] * step,
            plane_center[2] + unit_n[2] * step,
        ];

        let project = world_projection(&camera, snapshot, [rect.width(), rect.height()]);
        let (Some([cx, cy]), Some([tx, ty])) = (project(plane_center), project(tip_world)) else {
            return SliceHandleEvent::None;
        };
        let center_pos = rect.min + egui::vec2(cx, cy);
        let tip_pos = rect.min + egui::vec2(tx, ty);
        let delta = tip_pos - center_pos;
        let pixel_len = delta.length();
        let screen_dir = if pixel_len > 1.0 {
            delta / pixel_len
        } else {
            egui::vec2(1.0, 0.0)
        };
        let handle_pos = if pixel_len >= 24.0 {
            tip_pos
        } else {
            center_pos + screen_dir * 32.0
        };
        let pixels_per_unit = f64::from(pixel_len.max(SHORTEST_STEP_PIXELS)) / step;

        let painter = ui.painter_at(rect);
        let pointer_pos = ui.input(|i| i.pointer.hover_pos());
        let primary_pressed = ui.input(|i| i.pointer.primary_pressed());
        let primary_down = ui.input(|i| i.pointer.primary_down());

        let hovered = pointer_pos
            .is_some_and(|p| p.distance(handle_pos) <= 14.0 || p.distance(center_pos) <= 10.0);

        if self.dragging.is_none()
            && hovered
            && primary_pressed
            && let Some(pos) = pointer_pos
        {
            self.dragging = Some(ActivePlaneDrag {
                node_id: selected.id,
                start_pointer: pos,
                start_offset: distance,
                pixels_per_unit,
                screen_dir,
                normal: unit_n,
                target,
                dirty_preview: false,
            });
        }

        let mut event = SliceHandleEvent::None;
        if let Some(drag) = &mut self.dragging {
            if drag.node_id != selected.id {
                self.dragging = None;
            } else if primary_down {
                if let Some(pos) = pointer_pos {
                    let moved = pos - drag.start_pointer;
                    let along_px = moved.dot(drag.screen_dir) as f64;
                    let new_offset = drag.start_offset + along_px / drag.pixels_per_unit;
                    if (new_offset - distance).abs() > 1e-9 * step {
                        let mut updated = selected.clone();
                        match &drag.target {
                            PlaneTarget::Slice { field } => {
                                updated.operation = Operation::Slice {
                                    field: field.clone(),
                                    normal: drag.normal,
                                    offset: new_offset,
                                };
                            }
                            PlaneTarget::ClipPlane => {
                                if let Operation::Clip(clip) = &mut updated.operation {
                                    clip.shape = ClipShape::Plane {
                                        normal: drag.normal,
                                        offset: new_offset,
                                    };
                                }
                            }
                        }
                        let _ = outline.update_node(updated);
                        drag.dirty_preview = true;
                        event = SliceHandleEvent::DraggingPreview;
                    }
                }
            } else {
                let committed = drag.dirty_preview;
                self.dragging = None;
                if committed {
                    event = SliceHandleEvent::CommittedExact;
                }
            }
        }

        let active = self.dragging.is_some() || hovered;
        let stroke_color = if active { palette.accent } else { palette.edge };
        painter.line_segment([center_pos, handle_pos], (1.0, stroke_color));
        painter.circle_filled(center_pos, 2.5, stroke_color);
        painter.circle_filled(handle_pos, if active { 5.5 } else { 4.5 }, palette.field);
        painter.circle_stroke(
            handle_pos,
            if active { 5.5 } else { 4.5 },
            (1.5, stroke_color),
        );

        let label = wording::format_with_unit(distance, Some("m"));
        let font = egui::TextStyle::Small.resolve(ui.style());
        let galley = painter.layout_no_wrap(label, font, palette.ink);
        let pill_pos = handle_pos + egui::vec2(10.0, -galley.size().y * 0.5 - 3.0);
        let pill_rect = egui::Rect::from_min_size(pill_pos, galley.size() + egui::vec2(10.0, 6.0));
        painter.rect_filled(pill_rect, 3.0, palette.panel);
        painter.rect_stroke(
            pill_rect,
            3.0,
            (
                1.0,
                if active {
                    palette.accent
                } else {
                    palette.divider
                },
            ),
            egui::StrokeKind::Inside,
        );
        painter.galley(pill_pos + egui::vec2(5.0, 3.0), galley, palette.ink);

        event
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_core::{CellBlock, Dataset};

    fn tetra(scale: f64) -> RenderSnapshot {
        let points = [
            [-1.0, -1.0, -1.0],
            [1.0, -1.0, 1.0],
            [-1.0, 1.0, 1.0],
            [1.0, 1.0, -1.0],
        ];
        let dataset = Dataset::new(
            1,
            points.map(|point| point.map(|part| part * scale)).to_vec(),
            CellBlock {
                types: vec![10].into(),
                offsets: vec![4].into(),
                connectivity: vec![0, 1, 2, 3].into(),
            },
            vec![],
        )
        .unwrap();
        let snapshot = RenderSnapshot::build(
            std::sync::Arc::new(dataset),
            None,
            1,
            crate::render::RenderQuality::Exact,
            None,
            crate::render::VectorDisplay::Magnitude,
            crate::render::ColorTransfer::default(),
            false,
        );
        (*snapshot).clone()
    }

    struct Drag {
        pressed: ([f64; 3], f64),
        moved: ([f64; 3], f64),
        expected: f64,
    }

    fn plane_of(outline: &PipelineOutline) -> ([f64; 3], f64) {
        match &outline.selected_node_ref().unwrap().operation {
            Operation::Slice { normal, offset, .. } => (*normal, *offset),
            Operation::Clip(clip) => match clip.shape {
                ClipShape::Plane { normal, offset } => (normal, offset),
                _ => unreachable!(),
            },
            _ => unreachable!(),
        }
    }

    fn drag(scale: f64, normal: [f64; 3], offset: f64, is_clip: bool) -> Drag {
        let snapshot = tetra(scale);
        let mut outline = PipelineOutline::new();
        outline.sync_source_generation(1);
        let operation = if is_clip {
            Operation::Clip(isogaze_core::operators::Clip {
                shape: ClipShape::Plane { normal, offset },
                side: isogaze_core::operators::ClipSide::Inside,
                whole_cells: false,
            })
        } else {
            Operation::Slice {
                field: "p".into(),
                normal,
                offset,
            }
        };
        outline.add_filter(operation).unwrap();
        let mut camera = Camera::default();
        camera.reset_to_bounds(snapshot.radius);
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let length = normal.iter().map(|part| part * part).sum::<f64>().sqrt();
        let unit = normal.map(|part| part / length);
        let project = world_projection(&camera, &snapshot, [800.0, 600.0]);
        let at = |distance: f64| {
            let [x, y] = project(unit.map(|part| part * distance)).unwrap();
            egui::pos2(x, y)
        };
        let start = at(offset / length);
        let tip = at(offset / length + 0.25 * f64::from(snapshot.radius));
        let step = tip - start;
        let context = egui::Context::default();
        let mut state = SliceDragState::default();
        let mut frame = |events: Vec<egui::Event>, outline: &mut PipelineOutline| {
            let input = egui::RawInput {
                screen_rect: Some(rect),
                events,
                ..egui::RawInput::default()
            };
            let mut output = context.run_ui(input, |ui| {
                state.interact_and_paint(
                    ui,
                    rect,
                    camera,
                    &snapshot,
                    outline,
                    crate::design::Theme::Light.palette(),
                );
            });
            output.textures_delta.clear();
        };
        frame(vec![egui::Event::PointerMoved(start)], &mut outline);
        frame(
            vec![egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            &mut outline,
        );
        let pressed = plane_of(&outline);
        frame(
            vec![egui::Event::PointerMoved(start + 2.0 * step)],
            &mut outline,
        );
        Drag {
            pressed,
            moved: plane_of(&outline),
            expected: offset / length + 0.5 * f64::from(snapshot.radius),
        }
    }

    fn distance(([x, y, z], offset): ([f64; 3], f64)) -> f64 {
        offset / (x * x + y * y + z * z).sqrt()
    }

    #[test]
    fn a_plane_with_a_long_normal_is_grabbed_where_it_is_and_does_not_jump() {
        for is_clip in [false, true] {
            let drag = drag(1.0, [1.0, 1.0, 0.0], 1.0, is_clip);
            assert!((distance(drag.pressed) - 0.5_f64.sqrt()).abs() < 1e-9);
            assert!((distance(drag.moved) - drag.expected).abs() < 1e-3);
        }
    }

    #[test]
    fn the_plane_follows_the_pointer_at_every_model_size() {
        for scale in [1e-6, 1.0, 100.0, 1e3] {
            let drag = drag(scale, [0.0, 1.0, 0.0], 0.1 * scale, false);
            let moved = distance(drag.moved);
            assert!(
                (moved - drag.expected).abs() < 1e-3 * scale,
                "{scale}: {moved} is not {}",
                drag.expected
            );
        }
    }
}
