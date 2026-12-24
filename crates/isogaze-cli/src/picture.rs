use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use isogaze_core::{
    Association, Dataset,
    admission::{AdmissionError, ProductBudgets, SourceAdmission},
    export::OverwritePolicy,
    formats::{DECODE_RESERVATION, Format, is_extended_vtu, read_frd_file_admitted},
    graph::{CancellationToken, NodeId},
    project::PreviewProject,
    publication::GraphOutputs,
    resources::{Lease, Resources},
    workflow::{
        OpenedSource, WorkflowError, execute_workflow, open_source_admitted,
        run_project_file_admitted,
    },
};
use isogaze_render::{
    Camera, CameraMode, ColorMap, ColorTransfer, DEFAULT_MOVIE_FPS, DEFAULT_MOVIE_SECONDS,
    Lighting, Movie, MovieFormat, Opacities, OpacityCurve, OutlineCache, Painter, Particles,
    PictureError, PictureRequest, RangeMode, RenderQuality, RenderSnapshot, RepresentationMode,
    TimeStep, VectorDisplay, ViewStyle, VolumeGrid, VolumeRequest,
    appearance::{DARK_VIEWPORT, LIGHT_GRAY_VIEWPORT, LIGHT_VIEWPORT},
    default_field_choice, find_ffmpeg, opacity_around_particles, orbit, step_at, whole_range,
    write_picture,
};
use serde_json::json;

use crate::{
    CliError, EXIT_CANCELLED, EXIT_RUNTIME_IO, EXIT_UNSUPPORTED, file_formats, parse_f64_arg,
    parse_u32_arg, parse_usize_arg, picture_memory::PictureMemory, product_budgets, take_value,
};

fn picture_error(error: PictureError) -> CliError {
    let code = match error {
        PictureError::Export(error) => return CliError::from_export(error),
        PictureError::Cancelled => EXIT_CANCELLED,
        PictureError::NoFfmpeg | PictureError::Ffmpeg { .. } => EXIT_UNSUPPORTED,
        PictureError::Encoding(_) | PictureError::Frame { .. } => EXIT_RUNTIME_IO,
        _ => return CliError::invalid(error.to_string()),
    };
    CliError {
        code,
        message: error.to_string(),
    }
}

type HeldSnapshot = (Arc<RenderSnapshot>, Vec<Lease>);

struct Loaded {
    frames: Vec<TimeStep>,
    chosen: usize,
    outputs: Option<GraphOutputs>,
    project: Option<(PreviewProject, OpenedSource)>,
    _admission: Vec<SourceAdmission>,
}

fn load(path: &str, budgets: &ProductBudgets) -> Result<Loaded, CliError> {
    let source = Path::new(path);
    let extension = source.extension().and_then(|end| end.to_str());
    if extension.is_some_and(|end| end.eq_ignore_ascii_case("json")) {
        let (project, source, outputs, admission) =
            run_project_file_admitted(path, 1, true, &CancellationToken::default(), budgets)
                .map_err(CliError::from_workflow)?;
        let frames = steps_of(&source);
        let dataset = frames
            .get(outputs.frame_index)
            .ok_or_else(|| CliError::invalid("the project has no selected frame"))?;
        let graph = outputs.graph_outputs(Arc::clone(&dataset.1));
        return Ok(Loaded {
            frames,
            chosen: outputs.frame_index,
            outputs: Some(graph),
            project: Some((project.project, source)),
            _admission: vec![admission],
        });
    }
    let format =
        Format::detect(source).ok_or_else(|| CliError::invalid("unknown source extension"))?;
    if format.is_native_mesh() {
        return load_mesh(source, format, budgets);
    }
    let (source, admission) = match open_source_admitted(source, budgets) {
        Err(WorkflowError::Admission(AdmissionError::Vtu(error)))
            if format == Format::Vtu && is_extended_vtu(&error) =>
        {
            return load_mesh(source, format, budgets);
        }
        opened => opened.map_err(CliError::from_workflow)?,
    };
    Ok(Loaded {
        frames: steps_of(&source),
        chosen: 0,
        outputs: None,
        project: None,
        _admission: vec![admission],
    })
}

fn load_mesh(source: &Path, format: Format, budgets: &ProductBudgets) -> Result<Loaded, CliError> {
    if let Some((dataset, admission)) = file_formats::read_streamed(source, format, budgets)? {
        return Ok(Loaded {
            frames: vec![(0.0, Arc::new(dataset))],
            chosen: 0,
            outputs: None,
            project: None,
            _admission: vec![admission],
        });
    }
    if format == Format::Frd {
        let (frames, admission) = read_frd_file_admitted(
            source,
            1,
            budgets,
            &CancellationToken::default(),
            &mut |_| {},
        )
        .map_err(file_formats::format_error)?;
        return Ok(Loaded {
            frames: frames
                .into_iter()
                .map(|frame| (frame.time, frame.dataset))
                .collect(),
            chosen: 0,
            outputs: None,
            project: None,
            _admission: vec![admission],
        });
    }
    let admission = budgets
        .admit_resources(
            Resources {
                memory: DECODE_RESERVATION,
                ..Resources::default()
            },
            &source.display().to_string(),
        )
        .map_err(CliError::from_admission)?;
    let frames = vec![(0.0, Arc::new(file_formats::read(source, format)?))];
    Ok(Loaded {
        frames,
        chosen: 0,
        outputs: None,
        project: None,
        _admission: vec![admission],
    })
}

fn steps_of(source: &OpenedSource) -> Vec<TimeStep> {
    let times = source.times();
    (0..source.frame_count())
        .filter_map(|index| {
            let time = times.get(index).copied().unwrap_or(index as f64);
            Some((time, source.frame_dataset(index)?))
        })
        .collect()
}

impl Loaded {
    fn picture_memory<'a>(&self, budgets: &'a ProductBudgets, copies: u64) -> PictureMemory<'a> {
        PictureMemory {
            budgets,
            source_share: self
                ._admission
                .iter()
                .map(|admission| admission.reserved.shared)
                .sum(),
            copies,
        }
    }

    fn choose(&mut self, time: f64) -> Result<(), CliError> {
        self.chosen = nearest(&self.frames, time)?;
        self.outputs = self.outputs_at(self.chosen)?;
        Ok(())
    }

    fn outputs_at(&self, step: usize) -> Result<Option<GraphOutputs>, CliError> {
        let Some((project, source)) = &self.project else {
            return Ok(None);
        };
        let mut project = project.clone();
        project.selected_frame_index = step;
        project.selected_time = source.frame_time(step);
        let outputs = execute_workflow(&project, source, 1, &CancellationToken::default())
            .map_err(CliError::from_workflow)?;
        Ok(Some(
            outputs.graph_outputs(Arc::clone(&self.frames[step].1)),
        ))
    }
}

#[derive(Default)]
enum Motion {
    #[default]
    Orbit,
    TimeSteps,
    Particles(String),
}

struct Options {
    source: String,
    out: Option<PathBuf>,
    request: PictureRequest,
    field: Option<String>,
    association: Option<Association>,
    component: VectorDisplay,
    colors: ColorTransfer,
    camera: Option<[f32; 3]>,
    is_orthographic: bool,
    opacities: Opacities,
    volume: Option<usize>,
    is_smooth: bool,
    time: Option<f64>,
    uses_processor: bool,
    overwrite: OverwritePolicy,
    motion: Option<Motion>,
    frames: Option<usize>,
    frames_per_second: u32,
}

fn choice<T: Copy>(raw: &str, flag: &str, choices: &[(&str, T)]) -> Result<T, CliError> {
    choices
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(raw))
        .map(|&(_, value)| value)
        .ok_or_else(|| {
            let names: Vec<_> = choices.iter().map(|(name, _)| *name).collect();
            CliError::invalid(format!("{flag} takes one of: {}", names.join(", ")))
        })
}

fn numbers<const N: usize>(raw: &str, flag: &str) -> Result<[f64; N], CliError> {
    let parts: Vec<f64> = raw
        .split(',')
        .map(|part| parse_f64_arg(part.trim(), flag))
        .collect::<Result<_, _>>()?;
    parts
        .try_into()
        .map_err(|_| CliError::invalid(format!("{flag} needs {N} numbers with commas between")))
}

fn share(raw: &str, flag: &str) -> Result<f32, CliError> {
    parse_f64_arg(raw, flag)
        .ok()
        .filter(|value| (0.0..=1.0).contains(value))
        .map(|value| value as f32)
        .ok_or_else(|| CliError::invalid(format!("{flag} needs a number from 0 to 1")))
}

pub(super) fn background(raw: &str) -> Result<[u8; 4], CliError> {
    match raw {
        "light" => return Ok(LIGHT_VIEWPORT),
        "gray" => return Ok(LIGHT_GRAY_VIEWPORT),
        "dark" => return Ok(DARK_VIEWPORT),
        "white" => return Ok([255; 4]),
        "black" => return Ok([0, 0, 0, 255]),
        "clear" | "transparent" => return Ok([0; 4]),
        _ => {}
    }
    let digits = raw
        .strip_prefix('#')
        .filter(|digits| digits.len() == 6 && digits.is_ascii())
        .and_then(|digits| u32::from_str_radix(digits, 16).ok())
        .ok_or_else(|| {
            CliError::invalid(
                "--background takes gray, light, dark, white, black, transparent, or #rrggbb",
            )
        })?;
    let [_, red, green, blue] = digits.to_be_bytes();
    Ok([red, green, blue, 255])
}

fn color_map(raw: &str) -> Result<ColorMap, CliError> {
    let names: Vec<(String, ColorMap)> = ColorMap::ALL
        .into_iter()
        .map(|map| (format!("{map:?}").to_lowercase(), map))
        .collect();
    let choices: Vec<_> = names.iter().map(|(name, map)| (&**name, *map)).collect();
    choice(raw, "--color-map", &choices)
}

fn size(raw: &str) -> Result<[usize; 2], CliError> {
    raw.split_once(['x', 'X'])
        .and_then(|(width, height)| Some([width.parse().ok()?, height.parse().ok()?]))
        .ok_or_else(|| CliError::invalid("--size needs a width and a height, such as 1920x1080"))
}

fn node_opacity(raw: &str) -> Result<(NodeId, f32), CliError> {
    let (node, value) = raw
        .split_once('=')
        .ok_or_else(|| CliError::invalid("--node-opacity needs <id>=<0..1>"))?;
    let node = node
        .parse()
        .map_err(|_| CliError::invalid("--node-opacity needs the number of a filter"))?;
    Ok((NodeId(node), share(value, "--node-opacity")?))
}

impl Options {
    fn parse(args: &[String], is_movie: bool) -> Result<Self, CliError> {
        let mut options = Self {
            source: args[0].clone(),
            out: None,
            request: PictureRequest {
                samples: if is_movie { 4 } else { 16 },
                style: ViewStyle {
                    background: background("light")?,
                    ..ViewStyle::default()
                },
                ..PictureRequest::default()
            },
            field: None,
            association: None,
            component: VectorDisplay::Magnitude,
            colors: ColorTransfer::default(),
            camera: None,
            is_orthographic: false,
            opacities: Opacities::default(),
            volume: None,
            is_smooth: false,
            time: None,
            uses_processor: false,
            overwrite: OverwritePolicy::FailIfExists,
            motion: None,
            frames: None,
            frames_per_second: DEFAULT_MOVIE_FPS,
        };
        let mut samples = None;
        let mut i = 1;
        while i < args.len() {
            let flag = args[i].as_str();
            let mut value = || take_value(args, &mut i, flag);
            let style = &mut options.request.style;
            match flag {
                "--out" => options.out = Some(PathBuf::from(value()?)),
                "--size" => options.request.size = size(value()?)?,
                "--field" => options.field = Some(value()?.to_owned()),
                "--association" => {
                    options.association = Some(choice(
                        value()?,
                        flag,
                        &[("point", Association::Point), ("cell", Association::Cell)],
                    )?);
                }
                "--component" => {
                    options.component = choice(
                        value()?,
                        flag,
                        &[
                            ("magnitude", VectorDisplay::Magnitude),
                            ("x", VectorDisplay::X),
                            ("y", VectorDisplay::Y),
                            ("z", VectorDisplay::Z),
                        ],
                    )?;
                }
                "--color-map" => options.colors.preset = color_map(value()?)?,
                "--log-scale" => options.colors.log = true,
                "--range" => {
                    let [low, high] = numbers(value()?, flag)?;
                    if low > high {
                        return Err(CliError::invalid(
                            "--range needs the minimum first, and it cannot be above the maximum",
                        ));
                    }
                    options.colors.custom_range = [low, high];
                    options.colors.range_mode = RangeMode::Custom;
                }
                "--background" => style.background = background(value()?)?,
                "--show" => {
                    style.representation = choice(
                        value()?,
                        flag,
                        &[
                            ("surface", RepresentationMode::Surface),
                            ("edges", RepresentationMode::SurfaceWithEdges),
                            ("wireframe", RepresentationMode::Wireframe),
                            ("points", RepresentationMode::Points),
                        ],
                    )?;
                }
                "--camera" => {
                    options.camera =
                        Some(numbers::<3>(value()?, flag)?.map(|number| number as f32));
                }
                "--orthographic" => options.is_orthographic = true,
                "--opacity" => options.opacities.source = share(value()?, flag)?,
                "--node-opacity" => {
                    let (node, opacity) = node_opacity(value()?)?;
                    options.opacities.nodes.insert(node, opacity);
                }
                "--volume" => options.volume = Some(parse_usize_arg(value()?, flag)?),
                "--smooth" => options.is_smooth = true,
                "--occlusion" => style.lighting.occlusion = true,
                "--shadows" => style.lighting.shadows = true,
                "--traced" => {
                    options.request.is_traced = true;
                    style.lighting = Lighting {
                        occlusion: true,
                        shadows: true,
                    };
                }
                "--samples" => samples = Some(parse_u32_arg(value()?, flag)?),
                "--time" => options.time = Some(parse_f64_arg(value()?, flag)?),
                "--no-legend" => options.request.shows_legend = false,
                "--no-axes" => options.request.shows_axes = false,
                "--processor" => options.uses_processor = true,
                "--overwrite" => options.overwrite = OverwritePolicy::Overwrite,
                "--orbit" if is_movie => options.motion = Some(Motion::Orbit),
                "--time-steps" if is_movie => options.motion = Some(Motion::TimeSteps),
                "--particles" if is_movie => {
                    options.motion = Some(Motion::Particles(value()?.to_owned()));
                }
                "--frames" if is_movie => {
                    options.frames = Some(parse_usize_arg(value()?, flag)?);
                }
                "--fps" if is_movie => options.frames_per_second = parse_u32_arg(value()?, flag)?,
                _ => return Err(CliError::invalid(format!("unknown flag '{flag}'"))),
            }
            i += 1;
        }
        if let Some(samples) = samples {
            options.request.samples = samples;
        } else if options.request.is_traced {
            options.request.samples = 64;
        }
        options.request.check().map_err(picture_error)?;
        Ok(options)
    }

    fn out(&self) -> Result<&Path, CliError> {
        self.out
            .as_deref()
            .ok_or_else(|| CliError::invalid("--out needs the file or folder to write"))
    }

    fn painter(&self) -> Painter {
        if self.uses_processor {
            Painter::with_processor()
        } else {
            Painter::new()
        }
    }

    fn shown_field(&self, dataset: &Dataset) -> Result<Option<(Association, String)>, CliError> {
        let Some(name) = &self.field else {
            return Ok(default_field_choice(dataset));
        };
        if name == "none" {
            return Ok(None);
        }
        let found = dataset.fields.iter().find(|field| {
            field.name == *name
                && self
                    .association
                    .is_none_or(|kind| kind == field.association)
        });
        let field = found
            .ok_or_else(|| CliError::invalid(format!("the dataset has no field named '{name}'")))?;
        if field.components > 1 && !self.component.fits(field.components) {
            return Err(CliError::invalid(format!(
                "the field '{name}' has only two components, so --component takes magnitude, x, or y"
            )));
        }
        Ok(Some((field.association, field.name.clone())))
    }

    fn snapshot(
        &self,
        dataset: &Arc<Dataset>,
        outputs: Option<&GraphOutputs>,
        colors: &ColorTransfer,
        memory: &PictureMemory,
        is_particle_shell: bool,
    ) -> Result<HeldSnapshot, CliError> {
        let shown = self.shown_field(dataset)?;
        if colors.log && !is_particle_shell {
            let range = shown
                .as_ref()
                .and_then(|(association, name)| dataset.field(*association, name))
                .map(|field| isogaze_render::field_stats(field, self.component))
                .filter(|stats| stats.finite_count > 0)
                .map(|stats| [stats.min, stats.max]);
            colors
                .validate_picture_log(range)
                .map_err(CliError::invalid)?;
        }
        let expected = memory.before_building(dataset)?;
        let mut snapshot = RenderSnapshot::build(
            Arc::clone(dataset),
            outputs,
            1,
            RenderQuality::Exact,
            shown.clone(),
            self.component,
            colors.clone(),
            false,
        );
        if shown.is_none() {
            snapshot = snapshot.without_field();
        }
        let mut opacities = self.opacities.clone();
        if self.volume.is_some() && opacities.source == 1.0 {
            opacities.source = 0.0;
        }
        let hides_model = opacities.source == 0.0;
        snapshot = snapshot.with_opacities(opacities);
        let mut outlines = OutlineCache::default();
        if let Some(outputs) = outputs {
            snapshot = snapshot
                .cut_open(outputs)
                .show_contours(outputs, &mut outlines)
                .show_streamlines(outputs, &mut outlines, false)
                .with_filter_outputs(outputs);
        }
        if hides_model {
            snapshot = snapshot.with_model_outline(&mut outlines);
        }
        let smooth_normals = if self.needs_smooth_normals() {
            (snapshot.triangles.len() * size_of::<[u32; 3]>()) as u64
        } else {
            0
        };
        let more = memory.after_building(snapshot.memory() + smooth_normals, &expected)?;
        let mut held = vec![expected, more];
        if let Some(samples) = self.volume {
            let (association, name) =
                shown.ok_or_else(|| CliError::invalid("--volume needs a field to show"))?;
            let request = VolumeRequest {
                association,
                name,
                display: self.component,
                samples,
            };
            held.push(
                memory
                    .budgets
                    .reserve(
                        Resources {
                            memory: request.most_bytes(),
                            ..Resources::default()
                        },
                        "the volume",
                    )
                    .map_err(CliError::from_admission)?,
            );
            let grid = VolumeGrid::resample(dataset, &request, &CancellationToken::default())
                .map_err(|error| CliError {
                    code: EXIT_UNSUPPORTED,
                    message: error.to_string(),
                })?;
            snapshot = snapshot.with_volume(Arc::new(grid), &OpacityCurve::default());
        }
        Ok((snapshot, held))
    }

    fn needs_smooth_normals(&self) -> bool {
        self.is_smooth || self.request.is_traced
    }

    fn finish(&self, snapshot: Arc<RenderSnapshot>) -> Arc<RenderSnapshot> {
        if self.needs_smooth_normals() {
            snapshot.with_smooth_normals()
        } else {
            snapshot
        }
    }

    fn camera(&self, snapshot: &RenderSnapshot, turns: bool) -> Result<Camera, CliError> {
        let mut camera = Camera::default();
        camera.reset_to_bounds(snapshot.radius);
        if self.is_orthographic {
            camera.mode = CameraMode::Orthographic;
        }
        if let Some([yaw, pitch, zoom]) = self.camera {
            if !(-89.0..=89.0).contains(&pitch) || !(0.05..=50.0).contains(&zoom) {
                return Err(CliError::invalid(
                    "--camera needs yaw and pitch in degrees, pitch from -89 to 89, and a zoom from 0.05 to 50",
                ));
            }
            camera.yaw = yaw.to_radians();
            camera.pitch = pitch.to_radians();
        }
        camera.frame_picture(snapshot, self.request.size, turns);
        if let Some([_, _, zoom]) = self.camera {
            camera.distance /= zoom;
            camera.center_picture(snapshot, self.request.size);
        }
        Ok(camera)
    }

    fn reserve(
        &self,
        snapshot: &RenderSnapshot,
        budgets: &ProductBudgets,
    ) -> Result<Lease, CliError> {
        budgets
            .reserve(
                Resources {
                    memory: self.request.most_bytes(snapshot),
                    ..Resources::default()
                },
                "the picture",
            )
            .map_err(CliError::from_admission)
    }
}

pub(super) fn picture(args: &[String]) -> Result<(), CliError> {
    let options = Options::parse(args, false)?;
    let out = options.out()?;
    let is_png = out
        .extension()
        .is_some_and(|end| end.eq_ignore_ascii_case("png"));
    if !is_png {
        return Err(CliError::invalid(
            "--out needs a file name that ends in .png",
        ));
    }
    let budgets = product_budgets()?;
    let mut loaded = load(&options.source, &budgets)?;
    if let Some(time) = options.time {
        loaded.choose(time)?;
    }
    let mut painter = options.painter();
    let memory = loaded.picture_memory(&budgets, painter.copies_of_the_model(&options.request));
    let (time, dataset) = &loaded.frames[loaded.chosen];
    let (snapshot, _memory) = options.snapshot(
        dataset,
        loaded.outputs.as_ref(),
        &options.colors,
        &memory,
        false,
    )?;
    let snapshot = options.finish(snapshot);
    let _held = options.reserve(&snapshot, &budgets)?;
    let running = CancellationToken::default();
    let picture = painter
        .draw(
            &snapshot,
            &options.camera(&snapshot, false)?,
            &options.request,
            &running,
        )
        .map_err(picture_error)?;
    write_picture(&picture, out, options.overwrite, &running).map_err(picture_error)?;
    println!(
        "{}",
        json!({
            "file": out,
            "size": options.request.size,
            "samples": options.request.effective_samples(),
            "time": time,
            "field": snapshot.active_field.as_ref().map(|(_, name)| name),
            "volume": snapshot.volume.as_ref().map(|volume| volume.grid.label()),
            "path": painter.path_for(&options.request),
        })
    );
    Ok(())
}

fn nearest(frames: &[TimeStep], time: f64) -> Result<usize, CliError> {
    frames
        .iter()
        .position(|(at, _)| (at - time).abs() <= 1e-9 * at.abs().max(1.0))
        .ok_or_else(|| {
            let times: Vec<_> = frames.iter().map(|(at, _)| at.to_string()).collect();
            CliError::invalid(format!(
                "there is no time step at {time}. The steps are {}",
                times.join(", ")
            ))
        })
}

fn velocity_of(dataset: &Dataset, options: &Options, name: &str) -> Result<Association, CliError> {
    dataset
        .fields
        .iter()
        .find(|field| {
            field.name == name
                && field.components == 3
                && options
                    .association
                    .is_none_or(|kind| kind == field.association)
        })
        .map(|field| field.association)
        .ok_or_else(|| {
            CliError::invalid(format!(
                "the dataset has no field named '{name}' with three components"
            ))
        })
}

pub(super) fn movie(args: &[String]) -> Result<(), CliError> {
    let mut options = Options::parse(args, true)?;
    let format = MovieFormat::of(options.out()?).ok_or_else(|| {
        CliError::invalid("--out needs a folder, or a file name that ends in .gif or .mp4")
    })?;
    let motion = options.motion.take().ok_or_else(|| {
        CliError::invalid("a movie needs --orbit, --time-steps, or --particles <velocity>")
    })?;
    let motion = &motion;
    let budgets = product_budgets()?;
    let mut loaded = load(&options.source, &budgets)?;
    if let Some(time) = options.time {
        loaded.choose(time)?;
    }
    if matches!(motion, Motion::Particles(_)) {
        let opacity = &mut options.opacities.source;
        *opacity = opacity_around_particles(*opacity, &loaded.frames[0].1);
    }
    let out = options.out()?;
    let steps = loaded.frames.len();
    let frames = match (motion, options.frames) {
        (Motion::TimeSteps, None) => steps,
        (Motion::TimeSteps, Some(_)) => {
            return Err(CliError::invalid(
                "--time-steps shows each step once, so it takes no --frames",
            ));
        }
        (_, frames) => frames
            .unwrap_or(DEFAULT_MOVIE_SECONDS.saturating_mul(options.frames_per_second) as usize),
    };
    if matches!(motion, Motion::TimeSteps) && steps < 2 {
        return Err(CliError::invalid("the dataset has only one time step"));
    }
    let movie = Movie {
        frames,
        frames_per_second: options.frames_per_second,
        picture: options.request.clone(),
        format,
        destination: out,
        overwrite: options.overwrite,
        ffmpeg: find_ffmpeg(),
    };
    movie.check().map_err(picture_error)?;
    let flow = match motion {
        Motion::Particles(name) => {
            let association = velocity_of(&loaded.frames[0].1, &options, name)?;
            let flow = Particles::trace(&loaded.frames, association, name, || false);
            Some(flow.map_err(|message| CliError {
                code: EXIT_UNSUPPORTED,
                message,
            })?)
        }
        _ => None,
    };
    if let Some(flow) = &flow {
        options
            .colors
            .validate_picture_log(Some(flow.speed_range()))
            .map_err(CliError::invalid)?;
    }
    let mut colors = options.colors.clone();
    let shows_time = steps > 1 && !matches!(motion, Motion::Orbit);
    if shows_time && colors.range_mode == RangeMode::Data {
        colors.range_mode = RangeMode::AllTime;
        colors.all_time_range =
            options
                .shown_field(&loaded.frames[0].1)?
                .and_then(|(association, name)| {
                    whole_range(&loaded.frames, association, &name, options.component)
                });
    }
    let chosen = &loaded.frames[loaded.chosen].1;
    let mut outlines = OutlineCache::default();
    let mut painter = options.painter();
    let memory = loaded.picture_memory(&budgets, painter.copies_of_the_model(&options.request));
    let (first, held) = options.snapshot(
        chosen,
        loaded.outputs.as_ref(),
        &colors,
        &memory,
        flow.is_some(),
    )?;
    let first = if flow.is_some() {
        first.particle_shell(&mut outlines)
    } else {
        first
    };
    let camera = options.camera(&first, matches!(motion, Motion::Orbit))?;
    let _held = options.reserve(&first, &budgets)?;
    let still = (flow.is_none() && !shows_time).then(|| options.finish(Arc::clone(&first)));
    let mut shown = Some((loaded.chosen, first, held));
    let mut refusal = None;
    let mut show_step = |step: usize| -> Result<Arc<RenderSnapshot>, String> {
        if shown.as_ref().is_none_or(|(at, _, _)| *at != step) {
            shown = None;
            let made = loaded.outputs_at(step).and_then(|outputs| {
                let (snapshot, held) = options.snapshot(
                    &loaded.frames[step].1,
                    outputs.as_ref(),
                    &colors,
                    &memory,
                    flow.is_some(),
                )?;
                let snapshot = if flow.is_some() {
                    snapshot.particle_shell(&mut outlines)
                } else {
                    snapshot
                };
                Ok((snapshot, held))
            });
            let (snapshot, held) = made.map_err(|error: CliError| {
                let message = error.message.clone();
                refusal = Some(error);
                message
            })?;
            shown = Some((step, snapshot, held));
        }
        shown
            .as_ref()
            .map(|(_, snapshot, _)| Arc::clone(snapshot))
            .ok_or_else(|| "the time step has no picture".to_owned())
    };
    let written = movie.write(
        &mut painter,
        &CancellationToken::default(),
        |frame| match &flow {
            Some(flow) => {
                let time = flow.time(frame, frames);
                let step = if flow.is_steady {
                    0
                } else {
                    step_at(&loaded.frames, time)
                };
                let snapshot = show_step(step)?.with_particles(flow, time)?;
                Ok((options.finish(snapshot), camera))
            }
            None => {
                let Some(still) = &still else {
                    return Ok((options.finish(show_step(frame)?), camera));
                };
                let mut camera = orbit(&camera, frame, frames);
                camera.center_picture(still, options.request.size);
                Ok((Arc::clone(still), camera))
            }
        },
        |done| {
            if done % 10 == 0 || done == frames {
                eprintln!("{done} of {frames} frames");
            }
        },
    );
    written.map_err(|error| refusal.take().unwrap_or_else(|| picture_error(error)))?;
    println!(
        "{}",
        json!({
            "file": out,
            "frames": frames,
            "frames_per_second": options.frames_per_second,
            "size": options.request.size,
            "path": painter.path_for(&options.request),
        })
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sampled_volume_stays_reserved_while_its_snapshot_lives() {
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
        let budgets = ProductBudgets::with_limits(Resources {
            memory: 1 << 30,
            disk: 1 << 30,
            shared: 1 << 30,
        });
        let args = [
            fixture.display().to_string(),
            "--volume".into(),
            "24".into(),
        ];
        let options = Options::parse(&args, false).ok().unwrap();
        let loaded = load(&options.source, &budgets).ok().unwrap();
        let before = budgets.held().memory;
        let shown = options
            .snapshot(
                &loaded.frames[0].1,
                None,
                &options.colors,
                &loaded.picture_memory(&budgets, 1),
                false,
            )
            .ok()
            .unwrap();
        assert!(budgets.held().memory > before);
        drop(shown);
        assert_eq!(budgets.held().memory, before);
    }

    fn sheet(side: usize) -> Arc<Dataset> {
        let row = side + 1;
        let points = (0..row * row)
            .map(|index| [(index % row) as f64, (index / row) as f64, 0.0])
            .collect::<Vec<_>>();
        let corners = (0..side * side).flat_map(|cell| {
            let first = (cell / side * row + cell % side) as u64;
            let row = row as u64;
            [first, first + 1, first + 1 + row, first + row]
        });
        Arc::new(
            Dataset::new(
                1,
                points,
                isogaze_core::CellBlock {
                    types: vec![9; side * side].into(),
                    offsets: (1..=side * side).map(|cell| 4 * cell as u64).collect(),
                    connectivity: corners.collect(),
                },
                Vec::new(),
            )
            .unwrap(),
        )
    }

    #[test]
    fn a_picture_that_does_not_fit_is_refused_before_it_is_built() {
        let options = Options::parse(&["model.vtu".into()], false).ok().unwrap();
        let budgets = ProductBudgets::with_limits(Resources {
            memory: 1 << 30,
            disk: 0,
            shared: 4 << 20,
        });
        let memory = PictureMemory {
            budgets: &budgets,
            source_share: 0,
            copies: 1,
        };
        let refused = options.snapshot(&sheet(300), None, &options.colors, &memory, false);
        assert_eq!(
            refused.err().map(|error| error.code),
            Some(crate::EXIT_REFUSED)
        );
        assert_eq!(budgets.held(), Resources::default());
    }
}
