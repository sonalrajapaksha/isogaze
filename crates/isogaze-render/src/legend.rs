use crate::{
    Association, Camera, RenderSnapshot, ViewStyle, axis_markers, field_unit, painter::Picture,
    text::text_width,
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

pub(crate) fn draw_legend(picture: &mut Picture, snapshot: &RenderSnapshot, style: &ViewStyle) {
    let scale = scale_of(picture.size);
    let letter = LETTER * scale;
    let [width, height] = picture.size.map(|side| side as f32);
    let (ink, panel) = if style.has_light_background() || style.background[3] == 0 {
        ([34, 34, 31], [248, 246, 239])
    } else {
        ([241, 238, 228], [34, 35, 31])
    };
    let mut notes = Vec::new();
    if let Some(volume) = &snapshot.volume {
        notes.push(format!("{} (approximate)", volume.grid.label()));
    }
    if snapshot.decimation_stride > 1 {
        notes.push("Preview, not every cell is shown".into());
    }
    let margin = 16.0 * scale;
    for (index, note) in notes.iter().enumerate() {
        let top = margin + 1.8 * letter * index as f32;
        let wide = text_width(note, letter) + 12.0 * scale;
        picture.fill([margin, top], [wide, 1.6 * letter], panel);
        let baseline = [margin + 6.0 * scale, top + 1.15 * letter];
        picture.write(note, letter, baseline, ink);
    }
    let Some(stats) = &snapshot.field_stats else {
        return;
    };
    let domain = snapshot.color_domain;
    let unit = field_unit(&stats.field_name).unwrap_or(match stats.association {
        Association::Point => "point values",
        Association::Cell => "cell values",
    });
    let kind = if domain.log { "log" } else { "linear" };
    let title = format!("{} [{unit}, {kind}]", stats.field_name);
    let labels = [0.0, 0.5, 1.0].map(|share| number(domain.value(share)));
    let label_widths: f32 = labels.iter().map(|label| text_width(label, letter)).sum();
    let bar = text_width(&title, letter)
        .max(label_widths + 2.0 * letter)
        .max(240.0 * scale);
    let pad = 10.0 * scale;
    let size = [bar + 2.0 * pad, 4.4 * letter + 2.0 * pad];
    let corner = [width - size[0] - margin, height - size[1] - margin];
    picture.fill(corner, size, panel);
    let left = corner[0] + pad;
    let top = corner[1] + pad;
    picture.write(&title, letter, [left, top + letter], ink);
    let bar_top = top + 1.6 * letter;
    for step in 0..BAR_STEPS {
        let share = step as f64 / (BAR_STEPS - 1) as f64;
        let color = snapshot.scalar_color(domain.value(share));
        let from = (left + bar * step as f32 / BAR_STEPS as f32).round();
        let to = (left + bar * (step + 1) as f32 / BAR_STEPS as f32).round();
        picture.fill([from, bar_top.round()], [to - from, letter.round()], color);
    }
    for (share, label) in [0.0, 0.5, 1.0].into_iter().zip(&labels) {
        let at = left + share * (bar - text_width(label, letter));
        picture.write(label, letter, [at, bar_top + 2.3 * letter], ink);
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
    use super::number;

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
