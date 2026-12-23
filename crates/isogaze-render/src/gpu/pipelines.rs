use wgpu::{
    BlendComponent, BlendFactor, BlendOperation, BlendState, CompareFunction, ShaderStages,
    TextureFormat,
};

pub(super) struct Pipelines {
    pub(super) scene_layout: wgpu::BindGroupLayout,
    pub(super) layer_layout: wgpu::BindGroupLayout,
    pub(super) source_layout: wgpu::BindGroupLayout,
    pub(super) volume_layout: wgpu::BindGroupLayout,
    pub(super) between_layout: wgpu::BindGroupLayout,
    pub(super) march_to_layer: wgpu::RenderPipeline,
    pub(super) lights_layout: wgpu::BindGroupLayout,
    pub(super) depths_layout: wgpu::BindGroupLayout,
    pub(super) shade: wgpu::RenderPipeline,
    pub(super) cast_shadows: wgpu::RenderPipeline,
    pub(super) march_to_end: wgpu::RenderPipeline,
    pub(super) solid_triangles: wgpu::RenderPipeline,
    pub(super) solid_lines: wgpu::RenderPipeline,
    pub(super) solid_points: wgpu::RenderPipeline,
    pub(super) peel_triangles: wgpu::RenderPipeline,
    pub(super) peel_lines: wgpu::RenderPipeline,
    pub(super) peel_points: wgpu::RenderPipeline,
    pub(super) pick_triangles: wgpu::RenderPipeline,
    pub(super) pick_points: wgpu::RenderPipeline,
    pub(super) axes: wgpu::RenderPipeline,
    pub(super) copy: wgpu::RenderPipeline,
    pub(super) add_to_average: wgpu::RenderPipeline,
    pub(super) blend_behind: wgpu::RenderPipeline,
    pub(super) blend_in_front: wgpu::RenderPipeline,
}

const SOLID: f64 = 0.0;
const SEE_THROUGH: f64 = 1.0;
const ANY: f64 = 2.0;

struct Recipe<'a> {
    layout: &'a wgpu::PipelineLayout,
    shader: &'a wgpu::ShaderModule,
    vertex: &'a str,
    fragment: &'a str,
    constant: Option<(&'static str, f64)>,
    formats: &'a [TextureFormat],
    blend: Option<BlendState>,
    depth: Option<CompareFunction>,
}

fn build(device: &wgpu::Device, recipe: Recipe<'_>) -> wgpu::RenderPipeline {
    let constants: Vec<(&str, f64)> = recipe.constant.into_iter().collect();
    let targets: Vec<_> = recipe
        .formats
        .iter()
        .map(|&format| {
            Some(wgpu::ColorTargetState {
                format,
                blend: recipe.blend,
                write_mask: wgpu::ColorWrites::ALL,
            })
        })
        .collect();
    let compilation_options = wgpu::PipelineCompilationOptions {
        constants: &constants,
        ..Default::default()
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(recipe.fragment),
        layout: Some(recipe.layout),
        vertex: wgpu::VertexState {
            module: recipe.shader,
            entry_point: Some(recipe.vertex),
            compilation_options: compilation_options.clone(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: recipe.depth.map(|compare| wgpu::DepthStencilState {
            format: TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(compare),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: recipe.shader,
            entry_point: Some(recipe.fragment),
            compilation_options,
            targets: &targets,
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn layout(
    device: &wgpu::Device,
    visibility: ShaderStages,
    kinds: &[wgpu::BindingType],
) -> wgpu::BindGroupLayout {
    let entries: Vec<_> = kinds
        .iter()
        .enumerate()
        .map(|(binding, &ty)| wgpu::BindGroupLayoutEntry {
            binding: binding as u32,
            visibility,
            ty,
            count: None,
        })
        .collect();
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &entries,
    })
}

fn picture(sample_type: wgpu::TextureSampleType) -> wgpu::BindingType {
    wgpu::BindingType::Texture {
        sample_type,
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    }
}

const PLAIN: wgpu::TextureSampleType = wgpu::TextureSampleType::Float { filterable: false };

const fn blend(src_factor: BlendFactor, dst_factor: BlendFactor) -> BlendState {
    let component = BlendComponent {
        src_factor,
        dst_factor,
        operation: BlendOperation::Add,
    };
    BlendState {
        color: component,
        alpha: component,
    }
}

impl Pipelines {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let buffer = |ty| wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let stored = buffer(wgpu::BufferBindingType::Storage { read_only: true });
        let scene_layout = layout(
            device,
            ShaderStages::VERTEX,
            &[
                buffer(wgpu::BufferBindingType::Uniform),
                stored,
                stored,
                stored,
                stored,
                stored,
            ],
        );
        let layer_layout = layout(
            device,
            ShaderStages::FRAGMENT,
            &[
                picture(wgpu::TextureSampleType::Depth),
                picture(PLAIN),
                picture(wgpu::TextureSampleType::Uint),
            ],
        );
        let volume_layout = layout(
            device,
            ShaderStages::FRAGMENT,
            &[
                buffer(wgpu::BufferBindingType::Uniform),
                buffer(wgpu::BufferBindingType::Uniform),
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D3,
                    multisampled: false,
                },
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                picture(PLAIN),
            ],
        );
        let between_layout = layout(
            device,
            ShaderStages::FRAGMENT,
            &[
                picture(wgpu::TextureSampleType::Depth),
                picture(PLAIN),
                picture(PLAIN),
            ],
        );
        let uniform = buffer(wgpu::BufferBindingType::Uniform);
        let lights_layout = layout(device, ShaderStages::FRAGMENT, &[uniform, uniform]);
        let depth_picture = picture(wgpu::TextureSampleType::Depth);
        let depths_layout = layout(
            device,
            ShaderStages::FRAGMENT,
            &[depth_picture, depth_picture],
        );
        let source_layout = layout(device, ShaderStages::FRAGMENT, &[picture(PLAIN)]);
        let joined = |groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let on_scene = joined(&[Some(&scene_layout)]);
        let on_layers = joined(&[Some(&scene_layout), Some(&layer_layout)]);
        let on_source = joined(&[Some(&source_layout)]);
        let on_volume = joined(&[Some(&volume_layout), Some(&between_layout)]);
        let shader = |label, source: &'static str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        };
        let on_depths = joined(&[Some(&lights_layout), Some(&depths_layout)]);
        let shade = shader(
            "shade",
            concat!(include_str!("frame.wgsl"), include_str!("shade.wgsl")),
        );
        let scene = shader(
            "scene",
            concat!(include_str!("frame.wgsl"), include_str!("scene.wgsl")),
        );
        let volume = shader(
            "volume",
            concat!(include_str!("frame.wgsl"), include_str!("volume.wgsl")),
        );
        let screen = device.create_shader_module(wgpu::include_wgsl!("screen.wgsl"));
        let solid = |vertex, fragment, compare| {
            build(
                device,
                Recipe {
                    layout: &on_scene,
                    shader: &scene,
                    vertex,
                    fragment,
                    constant: Some(("WANTED", SOLID)),
                    formats: &[TextureFormat::Rgba8Unorm],
                    blend: None,
                    depth: Some(compare),
                },
            )
        };
        let peel = |vertex, fragment| {
            build(
                device,
                Recipe {
                    layout: &on_layers,
                    shader: &scene,
                    vertex,
                    fragment,
                    constant: Some(("WANTED", SEE_THROUGH)),
                    formats: &[
                        TextureFormat::Rgba8Unorm,
                        TextureFormat::R32Float,
                        TextureFormat::R32Uint,
                    ],
                    blend: None,
                    depth: Some(CompareFunction::Greater),
                },
            )
        };
        let pick = |vertex, compare| {
            build(
                device,
                Recipe {
                    layout: &on_scene,
                    shader: &scene,
                    vertex,
                    fragment: "picked",
                    constant: Some(("WANTED", ANY)),
                    formats: &[TextureFormat::R32Uint],
                    blend: None,
                    depth: Some(compare),
                },
            )
        };
        let whole = |format, blend| {
            build(
                device,
                Recipe {
                    layout: &on_source,
                    shader: &screen,
                    vertex: "whole_screen",
                    fragment: "copy",
                    constant: None,
                    formats: &[format],
                    blend,
                    depth: None,
                },
            )
        };
        let march = |to_layer: bool| {
            build(
                device,
                Recipe {
                    layout: &on_volume,
                    shader: &volume,
                    vertex: "whole_screen",
                    fragment: "march",
                    constant: Some(("TO_LAYER", f64::from(u8::from(to_layer)))),
                    formats: &[TextureFormat::Rgba16Float],
                    blend: Some(blend(BlendFactor::OneMinusDstAlpha, BlendFactor::One)),
                    depth: None,
                },
            )
        };
        Self {
            march_to_layer: march(true),
            march_to_end: march(false),
            volume_layout,
            shade: build(
                device,
                Recipe {
                    layout: &on_depths,
                    shader: &shade,
                    vertex: "whole_screen",
                    fragment: "shade",
                    constant: None,
                    formats: &[TextureFormat::Rgba8Unorm],
                    blend: Some(blend(BlendFactor::Zero, BlendFactor::Src)),
                    depth: None,
                },
            ),
            cast_shadows: build(
                device,
                Recipe {
                    layout: &on_scene,
                    shader: &scene,
                    vertex: "triangle_vertex",
                    fragment: "depth_only",
                    constant: Some(("WANTED", SOLID)),
                    formats: &[],
                    blend: None,
                    depth: Some(CompareFunction::Greater),
                },
            ),
            lights_layout,
            depths_layout,
            between_layout,
            solid_triangles: solid(
                "triangle_vertex",
                "solid_triangle",
                CompareFunction::Greater,
            ),
            solid_lines: solid("line_vertex", "solid_plain", CompareFunction::GreaterEqual),
            solid_points: solid("point_vertex", "solid_plain", CompareFunction::GreaterEqual),
            peel_triangles: peel("triangle_vertex", "peel_triangle"),
            peel_lines: peel("line_vertex", "peel_plain"),
            peel_points: peel("point_vertex", "peel_plain"),
            pick_triangles: pick("triangle_vertex", CompareFunction::Greater),
            pick_points: pick("point_vertex", CompareFunction::GreaterEqual),
            axes: build(
                device,
                Recipe {
                    layout: &on_scene,
                    shader: &scene,
                    vertex: "axis_vertex",
                    fragment: "solid_plain",
                    constant: Some(("WANTED", SOLID)),
                    formats: &[TextureFormat::Rgba8Unorm],
                    blend: None,
                    depth: None,
                },
            ),
            copy: whole(TextureFormat::Rgba8Unorm, None),
            add_to_average: whole(
                TextureFormat::Rgba16Float,
                Some(blend(BlendFactor::Constant, BlendFactor::OneMinusConstant)),
            ),
            blend_behind: whole(
                TextureFormat::Rgba16Float,
                Some(blend(BlendFactor::OneMinusDstAlpha, BlendFactor::One)),
            ),
            blend_in_front: whole(
                TextureFormat::Rgba8Unorm,
                Some(blend(BlendFactor::One, BlendFactor::OneMinusSrcAlpha)),
            ),
            scene_layout,
            layer_layout,
            source_layout,
        }
    }
}
