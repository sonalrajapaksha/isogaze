use std::sync::Arc;

use serde_json::{Value, json};

type Rgb = [u8; 3];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorMap {
    #[default]
    Viridis,
    Cividis,
    Coolwarm,
    Plasma,
    Inferno,
    Magma,
    Gray,
    Ocean,
    Terrain,
    BlueOrange,
    PurpleGreen,
    OkabeIto,
    Tableau,
}

impl ColorMap {
    pub const ALL: [Self; 13] = [
        Self::Viridis,
        Self::Cividis,
        Self::Coolwarm,
        Self::Plasma,
        Self::Inferno,
        Self::Magma,
        Self::Gray,
        Self::Ocean,
        Self::Terrain,
        Self::BlueOrange,
        Self::PurpleGreen,
        Self::OkabeIto,
        Self::Tableau,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Viridis => "Viridis (Perceptual)",
            Self::Cividis => "Cividis (CVD-safe)",
            Self::Coolwarm => "Coolwarm (Diverging)",
            Self::Plasma => "Plasma",
            Self::Inferno => "Inferno",
            Self::Magma => "Magma",
            Self::Gray => "Gray",
            Self::Ocean => "Ocean",
            Self::Terrain => "Terrain",
            Self::BlueOrange => "Blue–orange",
            Self::PurpleGreen => "Purple–green",
            Self::OkabeIto => "Okabe–Ito (Categories)",
            Self::Tableau => "Tableau (Categories)",
        }
    }

    fn anchors(self) -> &'static [Rgb] {
        match self {
            Self::Viridis => &[
                [68, 1, 84],
                [59, 82, 139],
                [33, 145, 140],
                [94, 201, 98],
                [253, 231, 37],
            ],
            Self::Cividis => &[
                [0, 34, 78],
                [65, 77, 107],
                [125, 124, 120],
                [190, 175, 111],
                [253, 231, 55],
            ],
            Self::Coolwarm => &[
                [59, 76, 192],
                [124, 159, 249],
                [221, 221, 221],
                [244, 152, 122],
                [180, 4, 38],
            ],
            Self::Plasma => &[
                [13, 8, 135],
                [126, 3, 168],
                [204, 71, 120],
                [248, 149, 64],
                [240, 249, 33],
            ],
            Self::Inferno => &[
                [0, 0, 4],
                [87, 16, 110],
                [188, 55, 84],
                [249, 142, 8],
                [252, 255, 164],
            ],
            Self::Magma => &[
                [0, 0, 4],
                [81, 18, 124],
                [183, 55, 121],
                [252, 137, 97],
                [252, 253, 191],
            ],
            Self::Gray => &[[0, 0, 0], [255, 255, 255]],
            Self::Ocean => &[
                [9, 31, 74],
                [17, 72, 122],
                [36, 130, 160],
                [124, 200, 206],
                [232, 249, 240],
            ],
            Self::Terrain => &[
                [35, 62, 104],
                [40, 132, 121],
                [129, 171, 110],
                [184, 141, 98],
                [250, 245, 231],
            ],
            Self::BlueOrange => &[
                [22, 70, 130],
                [100, 169, 218],
                [245, 245, 245],
                [244, 163, 89],
                [153, 68, 8],
            ],
            Self::PurpleGreen => &[
                [64, 0, 75],
                [175, 141, 195],
                [247, 247, 247],
                [127, 191, 123],
                [0, 68, 27],
            ],
            Self::OkabeIto => &[
                [230, 159, 0],
                [86, 180, 233],
                [0, 158, 115],
                [240, 228, 66],
                [0, 114, 178],
                [213, 94, 0],
                [204, 121, 167],
                [0, 0, 0],
            ],
            Self::Tableau => &[
                [78, 121, 167],
                [242, 142, 43],
                [225, 87, 89],
                [118, 183, 178],
                [89, 161, 79],
                [237, 201, 72],
                [176, 122, 161],
                [255, 157, 167],
                [156, 117, 95],
                [186, 176, 172],
            ],
        }
    }

    fn categorical(self) -> bool {
        matches!(self, Self::OkabeIto | Self::Tableau)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RangeMode {
    #[default]
    Data,
    Visible,
    AllTime,
    Custom,
}

impl RangeMode {
    pub const ALL: [Self; 4] = [Self::Data, Self::Visible, Self::AllTime, Self::Custom];

    pub fn label(self) -> &'static str {
        match self {
            Self::Data => "Data",
            Self::Visible => "Retained mesh",
            Self::AllTime => "All time steps",
            Self::Custom => "Custom",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorStop {
    pub position: f64,
    pub rgb: Rgb,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ColorTransfer {
    pub preset: ColorMap,
    pub custom: Option<Arc<Vec<ColorStop>>>,
    pub reversed: bool,
    pub log: bool,
    pub steps: u16,
    pub missing: Rgb,
    pub below: Rgb,
    pub above: Rgb,
    pub range_mode: RangeMode,
    pub custom_range: [f64; 2],
    pub all_time_range: Option<[f64; 2]>,
    pub(crate) visible_cut: bool,
}

impl Default for ColorTransfer {
    fn default() -> Self {
        Self {
            preset: ColorMap::default(),
            custom: None,
            reversed: false,
            log: false,
            steps: 0,
            missing: [255, 0, 220],
            below: [32, 32, 40],
            above: [245, 246, 255],
            range_mode: RangeMode::Data,
            custom_range: [0.0, 1.0],
            all_time_range: None,
            visible_cut: false,
        }
    }
}

impl From<ColorMap> for ColorTransfer {
    fn from(preset: ColorMap) -> Self {
        Self {
            preset,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorDomain {
    pub range: [f64; 2],
    pub log: bool,
    pub ends_hold: bool,
    pub message: Option<&'static str>,
}

impl ColorDomain {
    pub fn fraction(self, value: f64) -> f64 {
        let [min, max] = self.range;
        if max == min {
            return 0.5;
        }
        if self.log {
            return (value.ln() - min.ln()) / (max.ln() - min.ln());
        }
        if (max - min).is_finite() {
            (value - min) / (max - min)
        } else {
            (value / 2.0 - min / 2.0) / (max / 2.0 - min / 2.0)
        }
    }

    pub fn value(self, fraction: f64) -> f64 {
        let [min, max] = self.range;
        if self.log {
            ((1.0 - fraction) * min.ln() + fraction * max.ln())
                .exp()
                .clamp(min, max)
        } else {
            ((1.0 - fraction) * min + fraction * max).clamp(min, max)
        }
    }
}

impl ColorTransfer {
    pub fn validate_picture_log(&self, data: Option<[f64; 2]>) -> Result<(), &'static str> {
        if !self.log {
            return Ok(());
        }
        let [lo, hi] = data
            .filter(|[lo, hi]| lo.is_finite() && hi.is_finite())
            .ok_or("A logarithmic color scale needs a field with finite values.")?;
        if lo <= 0.0 {
            return Err("A logarithmic color scale needs field values greater than zero.");
        }
        if lo >= hi {
            return Err("A logarithmic color scale cannot be used for a constant field.");
        }
        let [lo, hi] = if self.range_mode == RangeMode::Custom {
            self.custom_range
        } else {
            self.domain(data, data).range
        };
        if !lo.is_finite() || !hi.is_finite() || lo <= 0.0 || lo >= hi {
            return Err("A logarithmic color scale needs positive and increasing range bounds.");
        }
        Ok(())
    }

    pub fn with_visible_cut(mut self, cut_open: bool) -> Self {
        self.visible_cut = cut_open;
        self
    }

    pub fn domain(&self, data: Option<[f64; 2]>, visible: Option<[f64; 2]>) -> ColorDomain {
        let requested = match self.range_mode {
            RangeMode::Data => data,
            RangeMode::Visible => visible,
            RangeMode::AllTime => self.all_time_range,
            RangeMode::Custom => Some(self.custom_range),
        };
        let valid = requested.filter(|[lo, hi]| lo.is_finite() && hi.is_finite() && lo <= hi);
        let range = valid.or(data).unwrap_or([0.0, 1.0]);
        let log_refused =
            self.log && (range[0] <= 0.0 || data.is_some_and(|bounds| bounds[0] <= 0.0));
        let message = if log_refused {
            Some(
                "Log scale requires strictly positive data and range bounds. Showing linear scale.",
            )
        } else if valid.is_none() {
            Some("Requested color range is unavailable. Showing the data range.")
        } else {
            None
        };
        ColorDomain {
            range,
            log: self.log && !log_refused,
            ends_hold: false,
            message,
        }
    }

    pub(crate) fn domain_between_nodes(&self, domain: ColorDomain) -> ColorDomain {
        ColorDomain {
            ends_hold: self.range_mode != RangeMode::Custom,
            ..domain
        }
    }

    pub fn lookup(&self, value: f64, domain: ColorDomain) -> Rgb {
        let value = if domain.ends_hold && value.is_finite() {
            value.max(domain.range[0]).min(domain.range[1])
        } else {
            value
        };
        if !value.is_finite() || (domain.log && value <= 0.0) {
            return self.missing;
        }
        if value < domain.range[0] {
            return self.below;
        }
        if value > domain.range[1] {
            return self.above;
        }
        let mut t = domain.fraction(value).clamp(0.0, 1.0);
        if self.reversed {
            t = 1.0 - t;
        }
        if self.steps > 0 {
            let steps = f64::from(self.steps);
            t = if self.steps == 1 {
                0.5
            } else {
                (t * steps).floor().min(steps - 1.0) / (steps - 1.0)
            };
        }
        if let Some(stops) = &self.custom {
            let upper = stops.partition_point(|stop| stop.position < t);
            let left = stops[upper.saturating_sub(1)];
            let right = stops[upper.min(stops.len() - 1)];
            return if left.position == right.position {
                left.rgb
            } else {
                interpolate(
                    left.rgb,
                    right.rgb,
                    (t - left.position) / (right.position - left.position),
                )
            };
        }
        let anchors = self.preset.anchors();
        if self.preset.categorical() {
            return anchors[((t * anchors.len() as f64) as usize).min(anchors.len() - 1)];
        }
        let scaled = t * (anchors.len() - 1) as f64;
        let left = (scaled as usize).min(anchors.len() - 2);
        interpolate(anchors[left], anchors[left + 1], scaled - left as f64)
    }

    pub fn edit_stops(&mut self) -> &mut Vec<ColorStop> {
        Arc::make_mut(self.custom.get_or_insert_with(|| {
            let anchors = self.preset.anchors();
            Arc::new(
                anchors
                    .iter()
                    .enumerate()
                    .map(|(i, &rgb)| ColorStop {
                        position: i as f64 / (anchors.len() - 1) as f64,
                        rgb,
                    })
                    .collect(),
            )
        }))
    }

    pub fn json(&self) -> String {
        json!({
            "version": 1,
            "preset": self.preset.label(),
            "points": self.custom.as_ref().map(|stops| stops.iter().map(|stop|
                json!([stop.position, stop.rgb])).collect::<Vec<_>>()),
            "reversed": self.reversed,
            "steps": self.steps,
            "missing": self.missing,
            "below": self.below,
            "above": self.above,
        })
        .to_string()
    }

    pub fn load_json(&mut self, input: &str) -> Result<(), &'static str> {
        const INVALID: &str = "Invalid color map JSON.";
        if input.len() > 65_536 {
            return Err(INVALID);
        }
        let value: Value = serde_json::from_str(input).map_err(|_| INVALID)?;
        if value["version"].as_u64() != Some(1) {
            return Err(INVALID);
        }
        let rgb = |value: &Value| {
            let values = value
                .as_array()
                .filter(|arr| arr.len() == 3)
                .ok_or(INVALID)?;
            let component = |i: usize| {
                values[i]
                    .as_u64()
                    .and_then(|v| u8::try_from(v).ok())
                    .ok_or(INVALID)
            };
            Ok([component(0)?, component(1)?, component(2)?])
        };
        let custom = if value["points"].is_null() {
            None
        } else {
            let values = value["points"]
                .as_array()
                .filter(|arr| (2..=256).contains(&arr.len()))
                .ok_or(INVALID)?;
            let mut stops = Vec::with_capacity(values.len());
            for value in values {
                let pair = value
                    .as_array()
                    .filter(|arr| arr.len() == 2)
                    .ok_or(INVALID)?;
                let position = pair[0]
                    .as_f64()
                    .filter(|x| (0.0..=1.0).contains(x))
                    .ok_or(INVALID)?;
                let rgb = rgb(&pair[1])?;
                stops.push(ColorStop { position, rgb });
            }
            if stops
                .windows(2)
                .any(|pair| pair[0].position >= pair[1].position)
            {
                return Err("Color point positions must increase strictly.");
            }
            Some(Arc::new(stops))
        };
        let next = Self {
            preset: ColorMap::ALL
                .into_iter()
                .find(|preset| value["preset"].as_str() == Some(preset.label()))
                .ok_or(INVALID)?,
            custom,
            reversed: value["reversed"].as_bool().ok_or(INVALID)?,
            steps: value["steps"]
                .as_u64()
                .filter(|&steps| steps <= 256)
                .ok_or(INVALID)? as u16,
            missing: rgb(&value["missing"])?,
            below: rgb(&value["below"])?,
            above: rgb(&value["above"])?,
            ..self.clone()
        };
        *self = next;
        Ok(())
    }
}

fn interpolate(a: Rgb, b: Rgb, t: f64) -> Rgb {
    std::array::from_fn(|i| {
        (f64::from(a[i]) + (f64::from(b[i]) - f64::from(a[i])) * t).round() as u8
    })
}

pub use isogaze_core::chart::field_unit;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_domain_is_explicit_and_special_values_have_distinct_colors() {
        let map = ColorTransfer {
            log: true,
            ..Default::default()
        };
        let domain = map.domain(Some([1.0, 100.0]), None);
        assert!(domain.log);
        assert_eq!(domain.fraction(10.0), 0.5);
        assert_eq!(map.lookup(f64::NAN, domain), map.missing);
        assert_eq!(map.lookup(0.5, domain), map.below);
        assert_eq!(map.lookup(101.0, domain), map.above);
        let domain = map.domain(Some([0.0, 100.0]), None);
        assert!(!domain.log && domain.message.is_some());
    }

    #[test]
    fn json_round_trips_color_points_reversal_and_steps() {
        let mut map = ColorTransfer {
            reversed: true,
            steps: 2,
            ..Default::default()
        };
        map.edit_stops()[0].rgb = [1, 2, 3];
        let mut copy = ColorTransfer::default();
        copy.load_json(&map.json()).unwrap();
        assert_eq!(copy, map);
        let domain = map.domain(Some([0.0, 1.0]), None);
        assert_eq!(map.lookup(0.65, domain), [1, 2, 3]);
        assert!(copy.load_json("{}").is_err());
        assert_eq!(copy, map);
    }
}

#[cfg(test)]
mod visible_tests {
    use crate::{ColorTransfer, RangeMode, RenderQuality, RenderSnapshot, VectorDisplay};
    use isogaze_core::{Association, CellBlock, Dataset, Field, NumericBuffer};
    use std::sync::Arc;

    #[test]
    fn visible_preview_reports_sampling_and_exact_includes_an_unsampled_extremum() {
        let mesh = Arc::new(
            Dataset::new(
                1,
                vec![
                    [0.0, 0.0, 0.0],
                    [1.0, 0.0, 0.0],
                    [2.0, 0.0, 0.0],
                    [3.0, 0.0, 0.0],
                ],
                CellBlock {
                    types: vec![1; 4].into(),
                    offsets: vec![1, 2, 3, 4].into(),
                    connectivity: vec![0, 1, 2, 3].into(),
                },
                vec![Field {
                    name: "pressure_pa".into(),
                    association: Association::Point,
                    components: 1,
                    values: NumericBuffer::F64(vec![1.0, 1000.0, 3.0, 4.0].into()),
                }],
            )
            .unwrap(),
        );
        let build = |quality| {
            RenderSnapshot::build(
                Arc::clone(&mesh),
                None,
                1,
                quality,
                None,
                VectorDisplay::Magnitude,
                ColorTransfer {
                    range_mode: RangeMode::Visible,
                    ..Default::default()
                },
                false,
            )
        };
        let preview = build(RenderQuality::Preview);
        assert_eq!(preview.color_domain.range, [1.0, 3.0]);
        assert!(preview.visible_color_range_is_sampled());
        let exact = build(RenderQuality::Exact);
        assert_eq!(exact.color_domain.range, [1.0, 1000.0]);
        assert!(!exact.visible_color_range_is_sampled());
    }
}

#[cfg(test)]
mod picture_log_tests {
    use super::*;

    #[test]
    fn picture_log_checks_the_data_and_an_explicit_range() {
        let mut colors = ColorTransfer {
            log: true,
            range_mode: RangeMode::Custom,
            custom_range: [1., 10.],
            ..Default::default()
        };
        assert!(colors.validate_picture_log(Some([1., 10.])).is_ok());
        assert!(
            colors
                .validate_picture_log(Some([3., 3.]))
                .unwrap_err()
                .contains("constant")
        );
        assert!(
            colors
                .validate_picture_log(Some([0., 3.]))
                .unwrap_err()
                .contains("greater than zero")
        );
        assert!(
            colors
                .validate_picture_log(Some([-1., 3.]))
                .unwrap_err()
                .contains("greater than zero")
        );
        assert!(
            colors
                .validate_picture_log(None)
                .unwrap_err()
                .contains("finite")
        );
        colors.custom_range = [10., 1.];
        assert!(
            colors
                .validate_picture_log(Some([1., 10.]))
                .unwrap_err()
                .contains("bounds")
        );
        colors.custom_range = [0., 10.];
        assert!(
            colors
                .validate_picture_log(Some([1., 10.]))
                .unwrap_err()
                .contains("bounds")
        );
    }
}
