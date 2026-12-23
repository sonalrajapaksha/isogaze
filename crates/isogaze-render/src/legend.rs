use crate::{
    Association, Camera, RenderSnapshot, ViewStyle,
    appearance::{DARK_PANEL, LIGHT_PANEL},
    axis_markers, field_unit,
    painter::Picture,
    text::{label_width, text_width},
};

const LETTER: f32 = 14.0;
const BAR_STEPS: usize = 256;

fn number(value: f64) -> String {
    let size = value.abs();
    if value == 0.0 {
        "0".into()
    } else if (1e-3..1e5).contains(&size) {
        let places = (3 - size.log10().floor() as i32).clamp(0, 6) as usize;
        let text = format!("{value:.places$}");
        if text.contains('.') {
            text.trim_end_matches('0').trim_end_matches('.').into()
        } else {
            text
        }
    } else {
        format!("{value:.3e}")
    }
}

pub(crate) fn scale_of(size: [usize; 2]) -> f32 {
    (size[0].min(size[1]) as f32 / 900.0).max(0.6)
}

fn field_title(name: &str) -> String {
    let unit = field_unit(name);
    let name = name.rsplit('.').next().unwrap_or(name);
    let base = match name {
        "U" => "Velocity".into(),
        "p" => "Pressure".into(),
        "mag(U)" => "Speed".into(),
        _ => {
            let suffix = unit.map(|unit| {
                format!(
                    "_{}",
                    unit.to_lowercase()
                        .replace(['/', '·'], "_")
                        .replace('²', "2")
                        .replace('³', "3")
                )
            });
            let base = suffix
                .as_deref()
                .and_then(|suffix| name.strip_suffix(suffix))
                .unwrap_or(name);
            let text = base.replace(['_', '-'], " ");
            let mut chars = text.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            })
        }
    };
    unit.map_or_else(|| base.clone(), |unit| format!("{base} ({unit})"))
}

fn rounded_panel(
    picture: &mut Picture,
    [left, top]: [f32; 2],
    [width, height]: [f32; 2],
    radius: f32,
    color: [u8; 3],
) {
    let radius = radius.ceil() as usize;
    picture.fill(
        [left, top + radius as f32],
        [width, height - 2.0 * radius as f32],
        color,
    );
    for row in 0..radius {
        let rise = radius as f32 - row as f32 - 0.5;
        let inset = radius as f32 - ((radius as f32).powi(2) - rise.powi(2)).sqrt();
        picture.fill(
            [left + inset, top + row as f32],
            [width - 2.0 * inset, 1.0],
            color,
        );
        picture.fill(
            [left + inset, top + height - row as f32 - 1.0],
            [width - 2.0 * inset, 1.0],
            color,
        );
    }
}

pub(crate) fn draw_legend(picture: &mut Picture, snapshot: &RenderSnapshot, style: &ViewStyle) {
    let [width, height] = picture.size.map(|side| side as f32);
    if width < 80.0 || height < 60.0 {
        return;
    }
    let scale = scale_of(picture.size)
        .min(width / 270.0)
        .min(height / 208.0);
    let letter = LETTER * scale;
    let caption = 11.0 * scale;
    let colors = if style.has_light_background() || style.background[3] == 0 {
        LIGHT_PANEL
    } else {
        DARK_PANEL
    };
    let mut notes = Vec::new();
    if let Some(volume) = &snapshot.volume {
        notes.push(format!("{} (approximate)", volume.grid.label()));
    }
    if snapshot.decimation_stride > 1 {
        notes.push("Preview, not every cell is shown".into());
    }
    let margin = 16.0 * scale;
    let border = scale.max(1.0);
    for (index, note) in notes.iter().enumerate() {
        let top = margin + 1.8 * letter * index as f32;
        let wide = label_width(note, caption) + 12.0 * scale;
        rounded_panel(
            picture,
            [margin, top],
            [wide, 1.6 * letter],
            4.0 * scale,
            colors.panel,
        );
        let baseline = [margin + 6.0 * scale, top + 1.05 * letter];
        picture.write_label(note, caption, baseline, colors.secondary);
    }
    let Some(stats) = &snapshot.field_stats else {
        return;
    };
    let domain = snapshot.color_domain;
    let title = field_title(&stats.field_name);
    let values = match stats.association {
        Association::Point => "point values",
        Association::Cell => "cell values",
    };
    let scale_type = if domain.log {
        "Log scale"
    } else {
        "Linear scale"
    };
    let subtitle = format!("{scale_type}  ·  {values}");
    let labels = [0.0, 0.5, 1.0].map(|share| number(domain.value(share)));
    let label_widths: f32 = labels.iter().map(|label| text_width(label, caption)).sum();
    let bar = label_width(&title, letter)
        .max(label_width(&subtitle, caption))
        .max(label_widths + 2.0 * caption)
        .max(204.0 * scale);
    let pad = 10.0 * scale;
    let size = [bar + 2.0 * pad, 4.15 * letter + 2.0 * pad];
    let corner = [width - size[0] - margin, height - size[1] - margin];
    let radius = 4.0 * scale;
    rounded_panel(picture, corner, size, radius, colors.divider);
    rounded_panel(
        picture,
        corner.map(|side| side + border),
        size.map(|side| side - 2.0 * border),
        (radius - border).max(0.0),
        colors.panel,
    );
    let left = corner[0] + pad;
    let top = corner[1] + pad;
    picture.write_label(&title, letter, [left, top + letter], colors.ink);
    picture.write_label(
        &subtitle,
        caption,
        [left, top + 2.0 * letter],
        colors.secondary,
    );
    let bar_top = top + 2.45 * letter;
    for step in 0..BAR_STEPS {
        let share = step as f64 / (BAR_STEPS - 1) as f64;
        let color = snapshot.scalar_color(domain.value(share));
        let from = (left + bar * step as f32 / BAR_STEPS as f32).round();
        let to = (left + bar * (step + 1) as f32 / BAR_STEPS as f32).round();
        picture.fill(
            [from, bar_top.round()],
            [to - from, (0.72 * letter).round()],
            color,
        );
    }
    for (share, label) in [0.0, 0.5, 1.0].into_iter().zip(&labels) {
        let at = left + share * (bar - text_width(label, caption));
        picture.write(label, caption, [at, top + 4.03 * letter], colors.ink);
    }
}

pub(crate) fn draw_axis_marks(picture: &mut Picture, camera: &Camera, style: &ViewStyle) {
    mark_axes(picture, camera, style, true);
}

pub fn draw_axis_lines(picture: &mut Picture, camera: &Camera, style: &ViewStyle) {
    mark_axes(picture, camera, style, false);
}

fn mark_axes(picture: &mut Picture, camera: &Camera, style: &ViewStyle, has_letters: bool) {
    let [width, height] = picture.size;
    if width < 80 || height < 80 {
        return;
    }
    let light = style.has_light_background() || style.background[3] == 0;
    let (start, axes) = axis_markers(camera, width, height, light);
    let scale = scale_of(picture.size);
    for (name, (end, color)) in ["X", "Y", "Z"].into_iter().zip(axes) {
        let along = [end[0] - start[0], end[1] - start[1]];
        let steps = (2.0 * along[0].hypot(along[1])).ceil().max(1.0) as usize;
        for step in 0..=steps {
            let share = step as f32 / steps as f32;
            let half = 0.75 * scale;
            picture.fill(
                [
                    start[0] + share * along[0] - half,
                    start[1] + share * along[1] - half,
                ],
                [2.0 * half; 2],
                color,
            );
        }
        if !has_letters {
            continue;
        }
        let letter = LETTER * scale;
        let place = [end[0] - 0.3 * letter, end[1] - 0.3 * letter];
        picture.write(name, letter, place, color);
    }
}

#[cfg(test)]
mod tests {
    use super::{field_title, number};

    #[test]
    fn known_fields_show_their_units() {
        assert_eq!(field_title("speed_m_s"), "Speed (m/s)");
        assert_eq!(field_title("pressure_pa"), "Pressure (Pa)");
        assert_eq!(field_title("velocity_m_s2"), "Velocity (m/s²)");
    }

    #[test]
    fn numbers_keep_four_digits() {
        for (value, text) in [
            (0.0, "0"),
            (1.5, "1.5"),
            (101325.0, "1.013e5"),
            (1234.56, "1235"),
            (0.012345, "0.01235"),
            (-2e-7, "-2.000e-7"),
            (1000.0, "1000"),
        ] {
            assert_eq!(number(value), text);
        }
    }
}
