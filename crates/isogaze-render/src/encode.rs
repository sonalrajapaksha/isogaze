use crate::painter::{Picture, PictureError};

pub fn png_bytes(picture: &Picture) -> Result<Vec<u8>, PictureError> {
    let is_opaque = picture.rgba.chunks(4).all(|pixel| pixel[3] == u8::MAX);
    let mut bytes = Vec::new();
    let failed = |error: png::EncodingError| PictureError::Encoding(error.to_string());
    let [width, height] = picture.size.map(|side| side as u32);
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    encoder.set_color(if is_opaque {
        png::ColorType::Rgb
    } else {
        png::ColorType::Rgba
    });
    encoder
        .add_text_chunk(
            "Software".into(),
            concat!("isogaze ", env!("CARGO_PKG_VERSION")).into(),
        )
        .map_err(failed)?;
    let mut writer = encoder.write_header().map_err(failed)?;
    if is_opaque {
        writer.write_image_data(&opaque(picture)).map_err(failed)?;
    } else {
        writer.write_image_data(&picture.rgba).map_err(failed)?;
    }
    writer.finish().map_err(failed)?;
    Ok(bytes)
}

pub(crate) fn opaque(picture: &Picture) -> Vec<u8> {
    picture
        .rgba
        .chunks(4)
        .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
        .collect()
}

pub(crate) fn is_png(bytes: &[u8]) -> Result<(), String> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .map_err(|error| error.to_string())?;
    while reader
        .next_row()
        .map_err(|error| error.to_string())?
        .is_some()
    {}
    Ok(())
}

const CLEAR: usize = 255;
const BUCKETS: usize = 32 * 32 * 32;

pub(crate) struct Gif {
    size: [usize; 2],
    frame: u32,
    rate: u32,
    bytes: Vec<u8>,
}

fn bucket(pixel: &[u8]) -> usize {
    usize::from(pixel[0] >> 3) << 10 | usize::from(pixel[1] >> 3) << 5 | usize::from(pixel[2] >> 3)
}

#[derive(Clone, Copy, Default)]
struct Tally {
    count: u64,
    sums: [u64; 3],
}

impl Tally {
    fn mean(&self) -> [u8; 3] {
        self.sums
            .map(|sum| ((sum + self.count / 2) / self.count.max(1)) as u8)
    }
}

fn palette_of(pixels: &[u8]) -> (Vec<[u8; 3]>, Vec<u8>) {
    let mut tallies = vec![Tally::default(); BUCKETS];
    for pixel in pixels.chunks(4).filter(|pixel| pixel[3] >= 128) {
        let tally = &mut tallies[bucket(pixel)];
        tally.count += 1;
        for (sum, &channel) in tally.sums.iter_mut().zip(pixel) {
            *sum += u64::from(channel);
        }
    }
    let used: Vec<usize> = (0..BUCKETS)
        .filter(|&index| tallies[index].count > 0)
        .collect();
    let mut boxes = vec![used];
    while boxes.len() < CLEAR {
        let spread = |group: &Vec<usize>| {
            (0..3)
                .map(|axis| {
                    let colors = group.iter().map(|&index| tallies[index].mean()[axis]);
                    let low = colors.clone().min().unwrap_or(0);
                    (u64::from(colors.max().unwrap_or(0) - low), axis)
                })
                .max()
                .unwrap_or((0, 0))
        };
        let weight = |group: &Vec<usize>| {
            let count: u64 = group.iter().map(|&index| tallies[index].count).sum();
            spread(group).0.pow(2) * (count as f64).sqrt() as u64
        };
        let Some((widest, _)) = boxes
            .iter()
            .enumerate()
            .filter(|(_, group)| group.len() > 1)
            .max_by_key(|(_, group)| weight(group))
        else {
            break;
        };
        let mut group = boxes.swap_remove(widest);
        let (_, axis) = spread(&group);
        group.sort_by_key(|&index| tallies[index].mean()[axis]);
        let ends = [group[0], group[group.len() - 1]].map(|index| tallies[index].mean()[axis]);
        let middle = ends[0].midpoint(ends[1]);
        let at = group
            .partition_point(|&index| tallies[index].mean()[axis] <= middle)
            .clamp(1, group.len() - 1);
        let rest = group.split_off(at);
        boxes.extend([group, rest]);
    }
    let mut place = vec![0; BUCKETS];
    let colors = boxes
        .iter()
        .enumerate()
        .map(|(index, group)| {
            let mut all = Tally::default();
            for &bucket in group {
                place[bucket] = index as u8;
                all.count += tallies[bucket].count;
                for (sum, part) in all.sums.iter_mut().zip(tallies[bucket].sums) {
                    *sum += part;
                }
            }
            all.mean()
        })
        .collect();
    (colors, place)
}

impl Gif {
    pub(crate) fn new(size: [usize; 2], frames_per_second: u32) -> Self {
        let mut bytes = b"GIF89a".to_vec();
        for side in size {
            bytes.extend((side as u16).to_le_bytes());
        }
        bytes.extend([0x70, 0, 0]);
        bytes.extend(b"\x21\xff\x0bNETSCAPE2.0\x03\x01\x00\x00\x00");
        Self {
            size,
            frame: 0,
            rate: frames_per_second.clamp(1, 50),
            bytes,
        }
    }

    pub(crate) fn add(&mut self, picture: &Picture) -> Result<(), PictureError> {
        let (colors, place) = palette_of(&picture.rgba);
        self.bytes.extend([0x21, 0xf9, 4, 0b0000_1001]);
        let tick = |frame| (frame * 100 + self.rate / 2) / self.rate;
        let delay = tick(self.frame + 1) - tick(self.frame);
        self.frame += 1;
        self.bytes.extend((delay as u16).to_le_bytes());
        self.bytes.extend([CLEAR as u8, 0, 0x2c, 0, 0, 0, 0]);
        for side in self.size {
            self.bytes.extend((side as u16).to_le_bytes());
        }
        self.bytes.push(0b1000_0111);
        for index in 0..=CLEAR {
            self.bytes
                .extend(colors.get(index).copied().unwrap_or_default());
        }
        let indices: Vec<u8> = picture
            .rgba
            .chunks(4)
            .map(|pixel| {
                if pixel[3] < 128 {
                    CLEAR as u8
                } else {
                    place[bucket(pixel)]
                }
            })
            .collect();
        let packed = weezl::encode::Encoder::new(weezl::BitOrder::Lsb, 8)
            .encode(&indices)
            .map_err(|error| PictureError::Encoding(error.to_string()))?;
        self.bytes.push(8);
        for block in packed.chunks(255) {
            self.bytes.push(block.len() as u8);
            self.bytes.extend(block);
        }
        self.bytes.push(0);
        Ok(())
    }

    pub(crate) fn finish(mut self) -> Vec<u8> {
        self.bytes.push(0x3b);
        self.bytes
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn frames_in(gif: &[u8]) -> Vec<Vec<[u8; 4]>> {
        assert!(gif.starts_with(b"GIF89a"));
        let mut at = 13;
        let mut frames = Vec::new();
        loop {
            match gif[at] {
                0x21 => {
                    at += 2;
                    while gif[at] != 0 {
                        at += 1 + usize::from(gif[at]);
                    }
                    at += 1;
                }
                0x2c => {
                    let palette = &gif[at + 10..at + 10 + 768];
                    at += 10 + 768;
                    assert_eq!(gif[at], 8);
                    at += 1;
                    let mut packed = Vec::new();
                    while gif[at] != 0 {
                        let count = usize::from(gif[at]);
                        packed.extend(&gif[at + 1..at + 1 + count]);
                        at += 1 + count;
                    }
                    at += 1;
                    let indices = weezl::decode::Decoder::new(weezl::BitOrder::Lsb, 8)
                        .decode(&packed)
                        .unwrap();
                    frames.push(
                        indices
                            .into_iter()
                            .map(|index| {
                                let color = &palette[3 * usize::from(index)..][..3];
                                let alpha = if usize::from(index) == CLEAR { 0 } else { 255 };
                                [color[0], color[1], color[2], alpha]
                            })
                            .collect(),
                    );
                }
                0x3b => return frames,
                other => panic!("{other}"),
            }
        }
    }

    #[test]
    fn a_gif_gives_back_its_frames() {
        let picture = |shift: usize| Picture {
            size: [64, 40],
            rgba: (0..64 * 40)
                .flat_map(|index| {
                    let share = ((index + shift) % 64 * 4) as u8;
                    [
                        share,
                        255 - share,
                        (index / 64 * 6) as u8,
                        if index < 64 { 0 } else { 255 },
                    ]
                })
                .collect(),
        };
        let mut gif = Gif::new([64, 40], 20);
        for shift in 0..3 {
            gif.add(&picture(shift)).unwrap();
        }
        let frames = frames_in(&gif.finish());
        assert_eq!(frames.len(), 3);
        for (shift, frame) in frames.iter().enumerate() {
            for (found, wanted) in frame.iter().zip(picture(shift).rgba.chunks(4)) {
                assert_eq!(found[3], wanted[3]);
                let is_close = (0..3).all(|part| found[part].abs_diff(wanted[part]) <= 24);
                assert!(found[3] == 0 || is_close, "{found:?} {wanted:?}");
            }
        }
    }

    #[test]
    fn thirty_fps_gif_preserves_five_seconds() {
        let picture = Picture {
            size: [1, 1],
            rgba: vec![200, 202, 205, 255],
        };
        let mut gif = Gif::new(picture.size, 30);
        let mut duration = 0;
        for _ in 0..150 {
            let start = gif.bytes.len();
            gif.add(&picture).unwrap();
            let delay = u16::from_le_bytes(gif.bytes[start + 4..start + 6].try_into().unwrap());
            assert!((3..=4).contains(&delay));
            duration += delay;
        }
        assert_eq!(duration, 500);
    }

    #[test]
    fn a_png_gives_back_its_pixels() {
        let picture = Picture {
            size: [3, 2],
            rgba: (0..24).collect(),
        };
        let bytes = png_bytes(&picture).unwrap();
        is_png(&bytes).unwrap();
        assert!(is_png(&bytes[..bytes.len() / 2]).is_err());
        let mut reader = png::Decoder::new(std::io::Cursor::new(&bytes))
            .read_info()
            .unwrap();
        let mut back = vec![0; 24];
        reader.next_frame(&mut back).unwrap();
        assert_eq!(back, picture.rgba);
    }
}
