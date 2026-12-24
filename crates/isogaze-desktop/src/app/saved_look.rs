use super::*;
use crate::project_persistence::DESKTOP_VIEW_EXTENSION;
use crate::render::{OpacityCurve, RangeMode};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct SavedCamera {
    yaw: f32,
    pitch: f32,
    distance: f32,
    fov_y_rad: f32,
    screen_offset: [f32; 2],
    orthographic: bool,
}

impl From<Camera> for SavedCamera {
    fn from(camera: Camera) -> Self {
        Self {
            yaw: camera.yaw,
            pitch: camera.pitch,
            distance: camera.distance,
            fov_y_rad: camera.fov_y_rad,
            screen_offset: camera.screen_offset,
            orthographic: camera.mode == CameraMode::Orthographic,
        }
    }
}

impl SavedCamera {
    fn camera(self) -> Option<Camera> {
        if !(-1.57..=1.57).contains(&self.pitch)
            || self.distance <= 0.0
            || !(0.01..3.13).contains(&self.fov_y_rad)
        {
            return None;
        }
        Some(Camera {
            yaw: self.yaw,
            pitch: self.pitch,
            distance: self.distance,
            fov_y_rad: self.fov_y_rad,
            screen_offset: self.screen_offset,
            mode: if self.orthographic {
                CameraMode::Orthographic
            } else {
                CameraMode::Perspective
            },
        })
    }
}

#[derive(Serialize, Deserialize)]
struct SavedLook {
    colors: serde_json::Value,
    range_mode: String,
    range: [f64; 2],
    log: bool,
    vector_display: String,
    representation: String,
    glyphs: bool,
    cut_open: bool,
    contours_inside: bool,
    streamlines_inside: bool,
    whole_opacity: f32,
    source_opacity: f32,
    layer_opacities: BTreeMap<u64, f32>,
    volume: bool,
    volume_samples: usize,
    opacity_curve: Vec<[f32; 2]>,
    smooth: bool,
    occlusion: bool,
    shadows: bool,
    camera: Option<SavedCamera>,
}

impl SavedLook {
    fn read(project: &PreviewProject) -> Option<Self> {
        serde_json::from_str(&project.extensions.get(DESKTOP_VIEW_EXTENSION)?).ok()
    }
}

impl DesktopApp {
    pub(super) fn store_look(&self, project: &mut PreviewProject) -> Result<(), String> {
        let look = SavedLook {
            colors: serde_json::from_str(&self.colormap.json())
                .map_err(|error| error.to_string())?,
            range_mode: self.colormap.range_mode.label().into(),
            range: self.colormap.custom_range,
            log: self.colormap.log,
            vector_display: self.vector_display.label().into(),
            representation: self.representation.label().into(),
            glyphs: self.show_velocity_glyphs,
            cut_open: self.cut_open,
            contours_inside: self.contours_inside,
            streamlines_inside: self.streamlines_inside,
            whole_opacity: self.inside.whole,
            source_opacity: self.inside.opacities.source,
            layer_opacities: self
                .inside
                .opacities
                .nodes
                .iter()
                .map(|(id, &value)| (id.0, value))
                .collect(),
            volume: self.inside.shows_volume,
            volume_samples: self.inside.samples,
            opacity_curve: self.inside.curve.points().to_vec(),
            smooth: self.picture_view.is_smooth,
            occlusion: self.picture_view.lighting.occlusion,
            shadows: self.picture_view.lighting.shadows,
            camera: (self.stores_camera() && !self.camera_is_not_fitted_yet())
                .then(|| self.camera.into()),
        };
        let json = serde_json::to_string(&look).map_err(|error| error.to_string())?;
        project
            .extensions
            .insert(DESKTOP_VIEW_EXTENSION, &json)
            .map_err(|error| error.to_string())
    }

    pub(super) fn restore_look(&mut self, project: &PreviewProject) -> bool {
        let Some(look) = SavedLook::read(project) else {
            return false;
        };
        let mut colormap = ColorTransfer::default();
        if colormap.load_json(&look.colors.to_string()).is_ok() {
            colormap.range_mode = RangeMode::ALL
                .into_iter()
                .find(|mode| mode.label() == look.range_mode)
                .unwrap_or_default();
            colormap.custom_range = look.range;
            colormap.log = look.log;
            self.colormap = colormap;
        }
        self.vector_display = [
            VectorDisplay::Magnitude,
            VectorDisplay::X,
            VectorDisplay::Y,
            VectorDisplay::Z,
        ]
        .into_iter()
        .find(|mode| mode.label() == look.vector_display)
        .unwrap_or(VectorDisplay::Magnitude);
        self.representation = [
            RepresentationMode::Surface,
            RepresentationMode::SurfaceWithEdges,
            RepresentationMode::Wireframe,
            RepresentationMode::Points,
        ]
        .into_iter()
        .find(|mode| mode.label() == look.representation)
        .unwrap_or(RepresentationMode::SurfaceWithEdges);
        self.show_velocity_glyphs = look.glyphs;
        self.cut_open = look.cut_open;
        self.contours_inside = look.contours_inside;
        self.streamlines_inside = look.streamlines_inside;
        self.inside.whole = look.whole_opacity.clamp(0.0, 1.0);
        self.inside.opacities.source = look.source_opacity.clamp(0.0, 1.0);
        self.inside.opacities.nodes = look
            .layer_opacities
            .into_iter()
            .map(|(id, value)| (NodeId(id), value.clamp(0.0, 1.0)))
            .collect();
        self.inside.shows_volume = look.volume;
        self.inside.samples = look.volume_samples.clamp(16, crate::render::MOST_SAMPLES);
        self.inside.curve = OpacityCurve::new(look.opacity_curve).unwrap_or_default();
        self.picture_view.is_smooth = look.smooth;
        self.picture_view.lighting.occlusion = look.occlusion;
        self.picture_view.lighting.shadows = look.shadows;
        if let Some(camera) = look.camera.and_then(SavedCamera::camera) {
            self.camera = camera;
            true
        } else {
            false
        }
    }

    fn stores_camera(&self) -> bool {
        self.shown_run.is_some()
            || self.workflow_project.as_ref().is_some_and(|project| {
                project.source_kind == isogaze_core::project::SourceKind::Imported
            })
    }

    pub(super) fn has_saved_camera(&self) -> bool {
        self.stores_camera()
            && self
                .workflow_project
                .as_ref()
                .and_then(SavedLook::read)
                .and_then(|look| look.camera)
                .and_then(SavedCamera::camera)
                .is_some()
    }
}
