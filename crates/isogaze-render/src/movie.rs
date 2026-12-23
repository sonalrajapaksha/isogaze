use crate::{
    Camera, Painter, PictureError, PictureRequest, RenderSnapshot,
    encode::{Gif, is_png, opaque, png_bytes},
    painter::Picture,
};
use isogaze_core::{
    export::{ExportError, OverwritePolicy, commit_file},
    graph::CancellationToken,
};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Arc,
};

const MOST_FRAMES: usize = 10_000;

pub const DEFAULT_MOVIE_FPS: u32 = 30;
pub const DEFAULT_MOVIE_SECONDS: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovieFormat {
    Folder,
    Gif,
    Mp4,
}

impl MovieFormat {
    pub fn of(path: &Path) -> Option<Self> {
        match path.extension().and_then(|end| end.to_str()) {
            None => Some(Self::Folder),
            Some(end) if end.eq_ignore_ascii_case("gif") => Some(Self::Gif),
            Some(end) if end.eq_ignore_ascii_case("mp4") => Some(Self::Mp4),
            Some(_) => None,
        }
    }
}

pub struct Movie<'a> {
    pub frames: usize,
    pub frames_per_second: u32,
    pub picture: PictureRequest,
    pub format: MovieFormat,
    pub destination: &'a Path,
    pub overwrite: OverwritePolicy,
    pub ffmpeg: PathBuf,
}

pub fn find_ffmpeg() -> PathBuf {
    let name = format!("ffmpeg{}", std::env::consts::EXE_SUFFIX);
    let searched = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&searched)
        .chain(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from))
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(&name))
        .find(|program| program.is_file())
        .unwrap_or_else(|| name.into())
}

pub type Scene = (Arc<RenderSnapshot>, Camera);

struct StagingFolder(PathBuf);

impl StagingFolder {
    fn beside(destination: &Path) -> Result<Self, PictureError> {
        let parent = destination
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let name = destination.file_name().unwrap_or_default();
        let path = parent.join(format!(
            ".{}.isogaze.frames.{}",
            name.to_string_lossy(),
            std::process::id()
        ));
        std::fs::create_dir_all(parent).map_err(|error| failed(parent, error))?;
        std::fs::create_dir(&path).map_err(|error| failed(&path, error))?;
        Ok(Self(path))
    }
}

impl Drop for StagingFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn failed(path: &Path, source: std::io::Error) -> PictureError {
    PictureError::Export(ExportError::Io {
        path: path.to_path_buf(),
        source,
    })
}

fn frame_name(index: usize) -> String {
    format!("frame_{:05}.png", index + 1)
}

enum Output {
    Folder(StagingFolder),
    Gif(Gif),
    Mp4(Encoder),
}

struct Encoder {
    child: Child,
    program: PathBuf,
    staging: StagingFolder,
}

impl Drop for Encoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn first_line(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("it gave no reason")
        .chars()
        .take(300)
        .collect()
}

impl Encoder {
    fn start(movie: &Movie<'_>) -> Result<Self, PictureError> {
        let program = movie.ffmpeg.clone();
        let broken = |reason: String| PictureError::Ffmpeg {
            path: program.clone(),
            reason,
        };
        let version = Command::new(&program)
            .arg("-version")
            .stdin(Stdio::null())
            .output()
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => PictureError::NoFfmpeg,
                _ => broken(error.to_string()),
            })?;
        if !version.status.success() {
            return Err(broken(first_line(&version.stderr)));
        }
        let staging = StagingFolder::beside(movie.destination)?;
        let log = staging.0.join("log.txt");
        let log = std::fs::File::create(&log).map_err(|error| failed(&log, error))?;
        let [width, height] = movie.picture.size;
        let child = Command::new(&program)
            .args(["-hide_banner", "-loglevel", "error", "-nostdin"])
            .args(["-f", "rawvideo", "-pix_fmt", "rgb24"])
            .args(["-s", &format!("{width}x{height}")])
            .args(["-r", &movie.frames_per_second.to_string(), "-i", "pipe:0"])
            .args(["-vf", "scale=out_color_matrix=bt709:out_range=tv"])
            .args([
                "-colorspace",
                "bt709",
                "-color_primaries",
                "bt709",
                "-color_trc",
                "bt709",
                "-color_range",
                "tv",
            ])
            .args(["-c:v", "libx264", "-crf", "16", "-pix_fmt", "yuv420p"])
            .args([
                "-x264-params",
                "colorprim=bt709:transfer=bt709:colormatrix=bt709",
            ])
            .args(["-movflags", "+faststart+write_colr", "-f", "mp4"])
            .arg(staging.0.join("movie.mp4"))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .map_err(|error| broken(error.to_string()))?;
        Ok(Self {
            child,
            program,
            staging,
        })
    }

    fn reason(&self) -> PictureError {
        PictureError::Ffmpeg {
            path: self.program.clone(),
            reason: first_line(&std::fs::read(self.staging.0.join("log.txt")).unwrap_or_default()),
        }
    }

    fn add(&mut self, picture: &Picture) -> Result<(), PictureError> {
        let written = self
            .child
            .stdin
            .as_mut()
            .map(|pipe| pipe.write_all(&opaque(picture)));
        match written {
            Some(Ok(())) => Ok(()),
            _ => {
                let _ = self.child.wait();
                Err(self.reason())
            }
        }
    }

    fn finish(mut self) -> Result<Vec<u8>, PictureError> {
        drop(self.child.stdin.take());
        let is_done = self.child.wait().is_ok_and(|status| status.success());
        let path = self.staging.0.join("movie.mp4");
        match std::fs::read(path) {
            Ok(bytes) if is_done => Ok(bytes),
            _ => Err(self.reason()),
        }
    }
}

fn is_mp4(bytes: &[u8]) -> Result<(), String> {
    if bytes.get(4..8) == Some(b"ftyp") {
        Ok(())
    } else {
        Err("the file is not an MP4 file".into())
    }
}

fn is_gif(bytes: &[u8]) -> Result<(), String> {
    if bytes.starts_with(b"GIF89a") && bytes.ends_with(&[0x3b]) {
        Ok(())
    } else {
        Err("the file is not a whole GIF file".into())
    }
}

pub fn write_picture(
    picture: &Picture,
    destination: &Path,
    overwrite: OverwritePolicy,
    cancellation: &CancellationToken,
) -> Result<(), PictureError> {
    commit_file(
        destination,
        &png_bytes(picture)?,
        overwrite,
        cancellation,
        is_png,
    )?;
    Ok(())
}

impl Movie<'_> {
    pub fn check(&self) -> Result<(), PictureError> {
        self.picture.check()?;
        if !(1..=MOST_FRAMES).contains(&self.frames) || !(1..=60).contains(&self.frames_per_second)
        {
            return Err(PictureError::Frames);
        }
        if self.format == MovieFormat::Mp4 && self.picture.size.iter().any(|side| side % 2 == 1) {
            return Err(PictureError::OddSize);
        }
        if self.format == MovieFormat::Mp4 && self.picture.style.background[3] != u8::MAX {
            return Err(PictureError::TransparentMp4);
        }
        if self.overwrite == OverwritePolicy::Overwrite {
            return Ok(());
        }
        let taken = match self.format {
            MovieFormat::Folder => (0..self.frames)
                .map(|index| self.destination.join(frame_name(index)))
                .find(|path| path.exists()),
            _ => Some(self.destination.to_path_buf()).filter(|path| path.exists()),
        };
        match taken {
            Some(path) => Err(ExportError::DestinationExists { path }.into()),
            None => Ok(()),
        }
    }

    pub fn write(
        &self,
        painter: &mut Painter,
        cancellation: &CancellationToken,
        mut scene: impl FnMut(usize) -> Result<Scene, String>,
        mut progress: impl FnMut(usize),
    ) -> Result<(), PictureError> {
        self.check()?;
        let mut output = match self.format {
            MovieFormat::Folder => Output::Folder(StagingFolder::beside(self.destination)?),
            MovieFormat::Gif => Output::Gif(Gif::new(self.picture.size, self.frames_per_second)),
            MovieFormat::Mp4 => Output::Mp4(Encoder::start(self)?),
        };
        for frame in 0..self.frames {
            if cancellation.is_cancelled() {
                return Err(PictureError::Cancelled);
            }
            let (snapshot, camera) =
                scene(frame).map_err(|reason| PictureError::Frame { frame, reason })?;
            let picture = painter.draw(&snapshot, &camera, &self.picture, cancellation)?;
            match &mut output {
                Output::Folder(staging) => {
                    let path = staging.0.join(frame_name(frame));
                    std::fs::write(&path, png_bytes(&picture)?)
                        .map_err(|error| failed(&path, error))?;
                }
                Output::Gif(gif) => gif.add(&picture)?,
                Output::Mp4(encoder) => encoder.add(&picture)?,
            }
            progress(frame + 1);
        }
        match output {
            Output::Folder(staging) => self.move_frames(&staging, cancellation),
            Output::Gif(gif) => self.commit(&gif.finish(), cancellation, is_gif),
            Output::Mp4(encoder) => self.commit(&encoder.finish()?, cancellation, is_mp4),
        }
    }

    fn commit(
        &self,
        bytes: &[u8],
        cancellation: &CancellationToken,
        verify: fn(&[u8]) -> Result<(), String>,
    ) -> Result<(), PictureError> {
        commit_file(
            self.destination,
            bytes,
            self.overwrite,
            cancellation,
            verify,
        )?;
        Ok(())
    }

    fn move_frames(
        &self,
        staging: &StagingFolder,
        cancellation: &CancellationToken,
    ) -> Result<(), PictureError> {
        if cancellation.is_cancelled() {
            return Err(PictureError::Cancelled);
        }
        self.check()?;
        std::fs::create_dir_all(self.destination)
            .map_err(|error| failed(self.destination, error))?;
        for index in 0..self.frames {
            let name = frame_name(index);
            let destination = self.destination.join(&name);
            std::fs::rename(staging.0.join(&name), &destination)
                .map_err(|error| failed(&destination, error))?;
        }
        Ok(())
    }
}

pub fn orbit(camera: &Camera, frame: usize, frames: usize) -> Camera {
    let mut camera = *camera;
    camera.yaw += std::f32::consts::TAU * frame as f32 / frames.max(1) as f32;
    camera
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        encode::tests::frames_in,
        smooth::tests::{plain, sphere},
    };

    fn movie(format: MovieFormat, destination: &Path) -> Movie<'_> {
        Movie {
            frames: 4,
            frames_per_second: 10,
            picture: PictureRequest {
                size: [96, 64],
                samples: 1,
                ..PictureRequest::default()
            },
            format,
            destination,
            overwrite: OverwritePolicy::FailIfExists,
            ffmpeg: "isogaze-no-such-ffmpeg".into(),
        }
    }

    fn write(movie: &Movie<'_>, cancellation: &CancellationToken) -> Result<(), PictureError> {
        let snapshot = plain(sphere(8, 1.0));
        let mut camera = Camera::default();
        camera.reset_to_bounds(snapshot.radius);
        movie.write(
            &mut Painter::with_processor(),
            cancellation,
            |frame| Ok((Arc::clone(&snapshot), orbit(&camera, frame, movie.frames))),
            |_| {},
        )
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_folder_and_a_gif_hold_every_frame_and_are_not_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let running = CancellationToken::default();
        let frames = folder.path().join("orbit");
        let mut sequence = movie(MovieFormat::Folder, &frames);
        write(&sequence, &running).unwrap();
        assert_eq!(names(&frames).len(), 4);
        let first = std::fs::read(frames.join("frame_00001.png")).unwrap();
        assert_ne!(
            first,
            std::fs::read(frames.join("frame_00002.png")).unwrap()
        );
        assert!(matches!(
            write(&sequence, &running),
            Err(PictureError::Export(ExportError::DestinationExists { .. }))
        ));
        std::fs::write(frames.join("notes.txt"), "mine").unwrap();
        sequence.overwrite = OverwritePolicy::Overwrite;
        write(&sequence, &running).unwrap();
        assert_eq!(names(&frames).len(), 5);
        let gif = folder.path().join("orbit.gif");
        write(&movie(MovieFormat::Gif, &gif), &running).unwrap();
        let shown = frames_in(&std::fs::read(&gif).unwrap());
        assert_eq!(shown.len(), 4);
        assert!(shown.iter().all(|frame| frame.len() == 96 * 64));
        assert_eq!(names(folder.path()), ["orbit", "orbit.gif"]);
    }

    #[test]
    fn a_cancel_leaves_nothing_behind() {
        let folder = tempfile::tempdir().unwrap();
        let stopped = CancellationToken::default();
        stopped.cancel();
        for (format, name) in [(MovieFormat::Folder, "a"), (MovieFormat::Gif, "a.gif")] {
            let path = folder.path().join(name);
            assert!(matches!(
                write(&movie(format, &path), &stopped),
                Err(PictureError::Cancelled)
            ));
        }
        assert!(names(folder.path()).is_empty());
    }

    #[test]
    fn a_missing_ffmpeg_and_an_odd_size_are_named() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.mp4");
        let running = CancellationToken::default();
        let mut mp4 = movie(MovieFormat::Mp4, &path);
        assert!(matches!(write(&mp4, &running), Err(PictureError::NoFfmpeg)));
        mp4.picture.size = [95, 64];
        assert!(matches!(write(&mp4, &running), Err(PictureError::OddSize)));
        assert!(names(folder.path()).is_empty());
    }

    #[test]
    fn mp4_keeps_the_background_and_legend_colors() {
        let ffmpeg = find_ffmpeg();
        if !ffmpeg.is_file() {
            return;
        }
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("color.mp4");
        let mut movie = movie(MovieFormat::Mp4, &path);
        movie.ffmpeg = ffmpeg.clone();
        let size = movie.picture.size;
        let colors = crate::ColorTransfer::default();
        let domain = colors.domain(Some([0.0, 1.0]), None);
        let patches = [
            [206, 206, 206],
            [51, 51, 51],
            [245, 245, 245],
            colors.lookup(0.0, domain),
            colors.lookup(0.47, domain),
            colors.lookup(1.0, domain),
        ];
        let rgb = |x: usize| patches[x * patches.len() / size[0]];
        let picture = Picture {
            size,
            rgba: (0..size[0] * size[1])
                .flat_map(|index| {
                    let [red, green, blue] = rgb(index % size[0]);
                    [red, green, blue, 255]
                })
                .collect(),
        };
        let mut encoder = Encoder::start(&movie).unwrap();
        encoder.add(&picture).unwrap();
        std::fs::write(&path, encoder.finish().unwrap()).unwrap();
        let output = Command::new(ffmpeg)
            .args(["-hide_banner", "-i"])
            .arg(&path)
            .args([
                "-vf",
                "showinfo",
                "-frames:v",
                "1",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
                "pipe:1",
            ])
            .output()
            .unwrap();
        let diagnostic = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{diagnostic}");
        for tag in [
            "color_range:tv",
            "color_space:bt709",
            "color_primaries:bt709",
            "color_trc:bt709",
        ] {
            assert!(diagnostic.contains(tag), "{diagnostic}");
        }
        assert_eq!(output.stdout.len(), 3 * size[0] * size[1]);
        for (index, original) in patches.into_iter().enumerate() {
            let x = (2 * index + 1) * size[0] / (2 * patches.len());
            let start = (size[1] / 2 * size[0] + x) * 3;
            let decoded = &output.stdout[start..start + 3];
            assert!(
                decoded
                    .iter()
                    .zip(original)
                    .all(|(&a, b)| a.abs_diff(b) <= 3),
                "{decoded:?} {original:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn frames_go_to_ffmpeg_and_its_failure_is_reported() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let running = CancellationToken::default();
        let program = |name: &str, body: &str| {
            let path = folder.path().join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        let path = folder.path().join("a.mp4");
        let mut mp4 = movie(MovieFormat::Mp4, &path);
        mp4.ffmpeg = program("broken", "echo 'a library is missing' >&2; exit 1");
        let error = write(&mp4, &running).unwrap_err().to_string();
        assert!(error.contains("a library is missing"), "{error}");
        assert!(!path.exists());
        mp4.ffmpeg = program(
            "copies",
            "[ \"$1\" = -version ] && exit 0\nfor last; do :; done\n{ printf '\\0\\0\\0\\010ftyp'; cat; } > \"$last\"",
        );
        write(&mp4, &running).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 8 + 4 * 96 * 64 * 3);
        assert_eq!(names(folder.path()), ["a.mp4", "broken", "copies"]);
    }

    #[test]
    fn an_mp4_refuses_a_transparent_background_and_a_folder_accepts_it() {
        let folder = tempfile::tempdir().unwrap();
        let mp4 = folder.path().join("turn.mp4");
        let frames = folder.path().join("turn");
        let mut refused = movie(MovieFormat::Mp4, &mp4);
        refused.picture.style.background = [0; 4];
        let error = refused.check().unwrap_err().to_string();
        assert!(error.contains("transparent"), "{error}");
        let mut accepted = movie(MovieFormat::Folder, &frames);
        accepted.picture.style.background = [0; 4];
        accepted.check().unwrap();
    }
}
