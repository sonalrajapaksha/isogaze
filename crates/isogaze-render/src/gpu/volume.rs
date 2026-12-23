use super::GpuError;
use crate::{Volume, volume::COLOR_STEPS};
use wgpu::util::DeviceExt;

pub(super) struct GpuVolume {
    pub(super) group: wgpu::BindGroup,
    pub(super) bytes: u64,
}

fn half_bits(value: f32) -> u16 {
    if value < 6.2e-5 {
        return (value * 16_777_216.0).round() as u16;
    }
    let rounded = value.min(1.0).to_bits() + 0x1000;
    ((rounded >> 13) - (112 << 10)) as u16
}

impl GpuVolume {
    pub(super) fn upload(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        frame: &wgpu::Buffer,
        volume: &Volume,
    ) -> Result<Self, GpuError> {
        let size = volume.grid.size;
        let padded = size.map(|side| side + 2);
        let most = device.limits().max_texture_dimension_3d as usize;
        if padded.iter().any(|&side| side > most) {
            return Err(GpuError::Unsupported(format!(
                "it allows {most} samples along a volume, and this one has {}",
                padded.iter().max().unwrap_or(&0)
            )));
        }
        let mut texels = vec![[0_u16; 2]; padded.iter().product()];
        for (index, sample) in volume.samples.iter().enumerate() {
            let (x, rest) = (index % size[0], index / size[0]);
            let (y, z) = (rest % size[1], rest / size[1]);
            texels[x + 1 + padded[0] * (y + 1 + padded[1] * (z + 1))] = sample.map(half_bits);
        }
        let samples = device.create_texture_with_data(
            queue,
            &texture(
                padded.map(|side| side as u32),
                wgpu::TextureDimension::D3,
                wgpu::TextureFormat::Rg16Float,
            ),
            wgpu::util::TextureDataOrder::LayerMajor,
            bytemuck::cast_slice(&texels),
        );
        let colors = device.create_texture_with_data(
            queue,
            &texture(
                [COLOR_STEPS as u32, 1, 1],
                wgpu::TextureDimension::D2,
                wgpu::TextureFormat::Rgba32Float,
            ),
            wgpu::util::TextureDataOrder::LayerMajor,
            bytemuck::cast_slice(&volume.colors),
        );
        let [x, y, z] = volume.origin;
        let [across, upward, deep] = size.map(|side| side as f32);
        let grid = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("volume grid"),
            contents: bytemuck::cast_slice(&[
                [x, y, z, volume.spacing],
                [across, upward, deep, 0.0],
            ]),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let samples = samples.create_view(&Default::default());
        let colors = colors.create_view(&Default::default());
        let resources = [
            frame.as_entire_binding(),
            grid.as_entire_binding(),
            wgpu::BindingResource::TextureView(&samples),
            wgpu::BindingResource::Sampler(&sampler),
            wgpu::BindingResource::TextureView(&colors),
        ]
        .into_iter()
        .enumerate()
        .map(|(binding, resource)| wgpu::BindGroupEntry {
            binding: binding as u32,
            resource,
        })
        .collect::<Vec<_>>();
        Ok(Self {
            group: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("volume"),
                layout,
                entries: &resources,
            }),
            bytes: (texels.len() * size_of::<[u16; 2]>()) as u64,
        })
    }
}

fn texture(
    [width, height, depth_or_array_layers]: [u32; 3],
    dimension: wgpu::TextureDimension,
    format: wgpu::TextureFormat,
) -> wgpu::TextureDescriptor<'static> {
    wgpu::TextureDescriptor {
        label: Some("volume"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::half_bits;

    #[test]
    fn half_floats_hold_shares_within_their_precision() {
        for (value, bits) in [
            (0.0, 0),
            (1.0, 0x3c00),
            (0.5, 0x3800),
            (0.25, 0x3400),
            (0.75, 0x3a00),
        ] {
            assert_eq!(half_bits(value), bits);
        }
        for step in 1..5000 {
            let value = step as f32 / 5000.0;
            let bits = half_bits(value);
            let (exponent, fraction) = (i32::from(bits >> 10), f32::from(bits & 0x3ff) / 1024.0);
            let back = (1.0 + fraction) * 2.0_f32.powi(exponent - 15);
            assert!((back - value).abs() <= value / 2000.0, "{value} {back}");
        }
    }
}
