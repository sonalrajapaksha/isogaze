use crate::{ErrorCode, Show, ToolError, View};
use isogaze_core::{
    Association, CellBlock, Dataset, Field, NumericBuffer, graph::CancellationToken,
};
use isogaze_pipeline::GeometryView;
use isogaze_render::{
    Camera, CameraMode, ColorMap, Painter, Picture, PictureRequest, RenderQuality, RenderSnapshot,
    VectorDisplay, png_bytes,
};
use serde::Deserialize;
use std::{f32::consts::FRAC_PI_2, fs, path::Path, sync::Arc};

const SIDE: [usize; 2] = [560, 420];
const STRESS_MPA: &str = "von Mises stress, MPa";
const SHAPE: &str = "shape";
const LINE: u8 = 3;
const TRIANGLE: u8 = 5;

#[derive(Deserialize)]
struct Skin {
    points_m: Vec<[f64; 3]>,
    triangles: Vec<[u64; 3]>,
    von_mises_pa: Vec<f64>,
}

#[derive(Default)]
struct Model {
    points: Vec<[f64; 3]>,
    types: Vec<u8>,
    offsets: Vec<u64>,
    connectivity: Vec<u64>,
}

impl Model {
    fn push(&mut self, kind: u8, nodes: impl IntoIterator<Item = u64>) {
        self.connectivity.extend(nodes);
        self.types.push(kind);
        self.offsets.push(self.connectivity.len() as u64);
    }

    fn of_view(view: &GeometryView) -> Self {
        let mut model = Self::default();
        for face in &view.faces {
            let first = model.points.len() as u64;
            model.points.extend(&face.points_m);
            for triangle in &face.triangles {
                model.push(TRIANGLE, triangle.map(|node| first + u64::from(node)));
            }
        }
        for edge in &view.edges {
            let first = model.points.len() as u64;
            model.points.extend(&edge.points_m);
            for at in 1..edge.points_m.len() as u64 {
                model.push(LINE, [first + at - 1, first + at]);
            }
        }
        model
    }

    fn dataset(self, name: &str, values: Vec<f64>) -> Result<Dataset, ToolError> {
        let cells = CellBlock {
            types: self.types.into(),
            offsets: self.offsets.into(),
            connectivity: self.connectivity.into(),
        };
        let field = Field {
            name: name.into(),
            association: Association::Point,
            components: 1,
            values: NumericBuffer::F64(values.into()),
        };
        Dataset::new(1, self.points, cells, vec![field]).map_err(failed)
    }
}

fn failed(error: impl std::fmt::Display) -> ToolError {
    ToolError::new(ErrorCode::ToolFailed, error.to_string())
}

fn read<T: for<'a> Deserialize<'a>>(path: &Path) -> Result<T, ToolError> {
    let bytes = fs::read(path).map_err(|_| {
        ToolError::new(
            ErrorCode::InvalidInput,
            "This iteration has no such picture. It has a shape only when it was built, and stress only when it was solved",
        )
    })?;
    serde_json::from_slice(&bytes).map_err(failed)
}

pub(crate) fn sheet(
    iteration: &Path,
    show: Show,
    views: &[View],
    token: &CancellationToken,
) -> Result<Vec<u8>, ToolError> {
    let dataset = match show {
        Show::Shape => {
            let model = Model::of_view(&read(&iteration.join("view.json"))?);
            let count = model.points.len();
            model.dataset(SHAPE, vec![0.; count])?
        }
        Show::Stress => {
            let skin: Skin = read(&iteration.join("stress.json"))?;
            let mut model = Model {
                points: skin.points_m,
                ..Model::default()
            };
            for triangle in skin.triangles {
                model.push(TRIANGLE, triangle);
            }
            let values = skin.von_mises_pa.iter().map(|value| value / 1e6).collect();
            model.dataset(STRESS_MPA, values)?
        }
    };
    let snapshot = RenderSnapshot::build(
        Arc::new(dataset),
        None,
        0,
        RenderQuality::Exact,
        (show == Show::Stress).then(|| (Association::Point, STRESS_MPA.into())),
        VectorDisplay::Magnitude,
        ColorMap::default(),
        false,
    );
    let columns = views.len().clamp(1, 2);
    let rows = views.len().div_ceil(columns);
    let mut sheet = Picture {
        size: [SIDE[0] * columns, SIDE[1] * rows],
        rgba: vec![255; 4 * SIDE[0] * columns * SIDE[1] * rows],
    };
    let mut painter = Painter::with_processor();
    for (at, view) in views.iter().enumerate() {
        let (yaw, pitch) = view.angles();
        let mut camera = Camera {
            yaw,
            pitch,
            mode: CameraMode::Orthographic,
            ..Camera::default()
        };
        camera.fit_to_picture(snapshot.radius, SIDE);
        let request = PictureRequest {
            size: SIDE,
            samples: 4,
            shows_legend: show == Show::Stress,
            ..PictureRequest::default()
        };
        let picture = painter
            .draw(&snapshot, &camera, &request, token)
            .map_err(failed)?;
        let left = SIDE[0] * (at % columns);
        let top = SIDE[1] * (at / columns);
        for (row, line) in picture.rgba.chunks(4 * SIDE[0]).enumerate() {
            let start = 4 * ((top + row) * sheet.size[0] + left);
            sheet.rgba[start..start + line.len()].copy_from_slice(line);
        }
    }
    png_bytes(&sheet).map_err(failed)
}

impl View {
    pub(crate) const FOUR: [Self; 4] = [Self::Front, Self::Side, Self::Top, Self::Corner];

    fn angles(self) -> (f32, f32) {
        match self {
            Self::Front => (0., 0.),
            Self::Back => (2. * FRAC_PI_2, 0.),
            Self::Side => (-FRAC_PI_2, 0.),
            Self::OtherSide => (FRAC_PI_2, 0.),
            Self::Top => (-FRAC_PI_2, 1.55),
            Self::Bottom => (-FRAC_PI_2, -1.55),
            Self::Corner => (-0.9, 0.5),
            Self::LowCorner => (-0.9, -0.5),
        }
    }
}

pub(crate) fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let mut group = [0; 3];
        group[..chunk.len()].copy_from_slice(chunk);
        let bits = u32::from_be_bytes([0, group[0], group[1], group[2]]);
        for at in 0..4 {
            if at <= chunk.len() {
                let letter = (bits >> (18 - 6 * at)) & 63;
                text.push(char::from(LETTERS[letter as usize]));
            } else {
                text.push('=');
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::base64;

    #[test]
    fn base64_pads_short_groups() {
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
        assert_eq!(base64(b"Many"), "TWFueQ==");
    }
}
