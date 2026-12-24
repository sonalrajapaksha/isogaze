//! Native OS file open picker, source format classification, and recent-file tracking.
//!
//! Uses OS-native file dialogs (`osascript` on macOS, `zenity`/`kdialog` on Linux, PowerShell
//! `OpenFileDialog` on Windows) on a background thread so the UI never freezes and the crate adds
//! zero extra native toolkit/GTK dependencies.

use isogaze_core::formats::{Format, extensions, supported_extensions};

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    VtuAscii,
    PvdCollection,
    VtmMultiblock,
    OpenFoam,
    VtkHdf,
    Exodus,
    SolverResult,
    NativeMesh(Format),
    VtkCompatibility(Format),
}

impl SourceKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::VtuAscii => "VTK XML UnstructuredGrid (.vtu ASCII)",
            Self::PvdCollection => "ParaView Collection (.pvd Time Series)",
            Self::VtmMultiblock => "VTK XML MultiBlock (.vtm Hierarchy)",
            Self::OpenFoam => "OpenFOAM Case (.foam via VTK adapter)",
            Self::VtkHdf => "VTKHDF Dataset (.vtkhdf via VTK adapter)",
            Self::Exodus => "Exodus II Dataset (.e/.exo via VTK adapter)",
            Self::SolverResult => "Isogaze project or solver result (.json)",
            Self::NativeMesh(format) | Self::VtkCompatibility(format) => format.label(),
        }
    }
}

/// Classifies a local dataset path by extension and returns an actionable mismatch error otherwise.
pub fn classify_source_path(path: &Path) -> Result<SourceKind, String> {
    match Format::detect(path) {
        Some(Format::Vtu) => Ok(SourceKind::VtuAscii),
        Some(Format::Pvd) => Ok(SourceKind::PvdCollection),
        Some(Format::Vtm) => Ok(SourceKind::VtmMultiblock),
        Some(Format::OpenFoam) => Ok(SourceKind::OpenFoam),
        Some(Format::VtkHdf) => Ok(SourceKind::VtkHdf),
        Some(Format::Exodus) => Ok(SourceKind::Exodus),
        Some(Format::Json) => Ok(SourceKind::SolverResult),
        Some(format) if format.adapter_name().is_some() => Ok(SourceKind::VtkCompatibility(format)),
        Some(format) => Ok(SourceKind::NativeMesh(format)),
        None => Err(format!(
            "Unsupported format for '{}'. Supported formats: {}",
            path.display(),
            supported_extensions()
        )),
    }
}

/// Result returned asynchronously by [`open_dataset_dialog_async`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeOpenResult {
    Selected(PathBuf),
    Cancelled,
    Unavailable(String),
}

/// Launches the OS-native open file dialog on a background thread and returns a one-shot receiver.
pub fn open_dataset_dialog_async(initial_dir: Option<PathBuf>) -> Receiver<NativeOpenResult> {
    open_dialog_async(initial_dir, "Open Isogaze dataset", extensions().collect())
}

pub fn open_dialog_async(
    initial_dir: Option<PathBuf>,
    title: &'static str,
    types: Vec<&'static str>,
) -> Receiver<NativeOpenResult> {
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("isogaze-native-open".to_string())
        .spawn(move || {
            let result = run_native_file_dialog(initial_dir.as_deref(), title, &types);
            let _ = tx.send(result);
        })
        .expect("failed to spawn native open dialog thread");
    rx
}

#[derive(Debug, Clone, Default)]
pub struct RecentSources {
    entries: Vec<PathBuf>,
    opened_at_ms: Vec<u64>,
}

impl RecentSources {
    pub fn push(&mut self, path: PathBuf) {
        self.push_at(path, now_ms());
    }

    pub fn push_at(&mut self, path: PathBuf, opened_at_ms: u64) {
        if let Some(pos) = self.entries.iter().position(|existing| existing == &path) {
            self.entries.remove(pos);
            if pos < self.opened_at_ms.len() {
                self.opened_at_ms.remove(pos);
            }
        }
        self.entries.insert(0, path);
        self.opened_at_ms.insert(0, opened_at_ms);
        self.entries.truncate(12);
        self.opened_at_ms.truncate(12);
    }

    pub fn remove(&mut self, path: &Path) {
        if let Some(pos) = self.entries.iter().position(|existing| existing == path) {
            self.entries.remove(pos);
            if pos < self.opened_at_ms.len() {
                self.opened_at_ms.remove(pos);
            }
        }
    }

    pub fn entries(&self) -> &[PathBuf] {
        &self.entries
    }

    pub fn entries_with_times(&self) -> Vec<(&PathBuf, u64)> {
        self.entries
            .iter()
            .enumerate()
            .map(|(i, p)| (p, self.opened_at_ms.get(i).copied().unwrap_or(0)))
            .collect()
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

pub fn opened_age_label(opened_at_ms: u64) -> String {
    if opened_at_ms == 0 {
        return String::new();
    }
    let now = now_ms();
    let minutes = now.saturating_sub(opened_at_ms) / 60_000;
    match minutes {
        0 => "Just now".to_owned(),
        1 => "1 min ago".to_owned(),
        2..=59 => format!("{minutes} min ago"),
        60..=119 => "1 hr ago".to_owned(),
        120..=1439 => format!("{} hr ago", minutes / 60),
        1440..=2879 => "Yesterday".to_owned(),
        _ => format!("{} days ago", minutes / 1440),
    }
}

pub fn is_project_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    lower == "project.json"
        || lower.ends_with(".isogaze.json")
        || (lower.ends_with(".json") && lower.contains("project"))
}

pub fn file_display_parts(path: &Path) -> (String, String) {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let folder = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|parent| {
            let raw = parent.display().to_string();
            if let Ok(home) = std::env::var("HOME")
                && !home.is_empty()
                && let Some(rest) = raw.strip_prefix(&home)
            {
                return format!("~{rest}");
            }
            raw
        })
        .unwrap_or_default();
    (name, folder)
}

pub fn discover_workspace_fixtures() -> Vec<PathBuf> {
    if !cfg!(debug_assertions) {
        return Vec::new();
    }
    let candidates = [
        "fixtures/phase-03/openfoam-channel/channel.pvd",
        "fixtures/phase-02/f-mesh.vtu",
        "fixtures/phase-02/f-cube.vtu",
        "fixtures/phase-02/time-series/f-time.pvd",
        "fixtures/phase-04/openfoam-cube/case.foam",
        "fixtures/phase-04/openfoam-decomposed/case.foam",
        "fixtures/phase-04/cube.vtkhdf",
        "fixtures/phase-04/cube-time.e",
    ];
    let mut found = Vec::new();
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let roots = [
        cwd.clone(),
        cwd.parent().map(Path::to_path_buf).unwrap_or_default(),
        cwd.parent()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .unwrap_or_default(),
    ];
    for rel in candidates {
        for root in &roots {
            if root.as_os_str().is_empty() {
                continue;
            }
            let full = root.join(rel);
            if full.is_file() {
                if !found.contains(&full) {
                    found.push(full);
                }
                break;
            }
        }
    }
    found
}

#[cfg(target_os = "macos")]
fn run_native_file_dialog(
    initial_dir: Option<&Path>,
    title: &str,
    types: &[&str],
) -> NativeOpenResult {
    let types = types
        .iter()
        .map(|ext| format!(r#""{ext}""#))
        .collect::<Vec<_>>()
        .join(", ");
    let mut script =
        format!("try\nset chosen to choose file of type {{{types}}} with prompt \"{title}\"",);
    if let Some(dir) = initial_dir
        && dir.is_dir()
    {
        let escaped = dir.display().to_string().replace('"', "\\\"");
        script.push_str(&format!(" default location POSIX file \"{escaped}\""));
    }
    script.push_str("\nreturn POSIX path of chosen\non error number -128\nreturn \"\"\nend try");

    match Command::new("osascript").arg("-e").arg(&script).output() {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if text.is_empty() {
                NativeOpenResult::Cancelled
            } else {
                NativeOpenResult::Selected(PathBuf::from(text))
            }
        }
        Ok(out) => NativeOpenResult::Unavailable(format!(
            "macOS file picker failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )),
        Err(err) => NativeOpenResult::Unavailable(format!("osascript unavailable: {err}")),
    }
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn file_patterns(types: &[&str], separator: &str) -> String {
    types
        .iter()
        .map(|ext| format!("*.{ext}"))
        .collect::<Vec<_>>()
        .join(separator)
}

#[cfg(target_os = "linux")]
fn run_native_file_dialog(
    initial_dir: Option<&Path>,
    title: &str,
    types: &[&str],
) -> NativeOpenResult {
    let patterns = file_patterns(types, " ");
    let mut zenity = Command::new("zenity");
    zenity
        .arg("--file-selection")
        .arg(format!("--title={title}"))
        .arg(format!("--file-filter=Supported files | {patterns}"));
    if let Some(dir) = initial_dir
        && dir.is_dir()
    {
        zenity.arg(format!("--filename={}/", dir.display()));
    }
    if let Ok(out) = zenity.output() {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
            return if text.is_empty() {
                NativeOpenResult::Cancelled
            } else {
                NativeOpenResult::Selected(PathBuf::from(text))
            };
        }
        return NativeOpenResult::Cancelled;
    }

    let mut kdialog = Command::new("kdialog");
    kdialog.arg("--getopenfilename");
    kdialog.arg(
        initial_dir
            .filter(|d| d.is_dir())
            .map(|d| d.display().to_string())
            .unwrap_or_else(|| ".".to_string()),
    );
    kdialog.arg(format!("{patterns} | Supported files"));
    match kdialog.output() {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if text.is_empty() {
                NativeOpenResult::Cancelled
            } else {
                NativeOpenResult::Selected(PathBuf::from(text))
            }
        }
        Ok(_) => NativeOpenResult::Cancelled,
        Err(err) => NativeOpenResult::Unavailable(format!(
            "Native Linux dialog unavailable (install zenity or kdialog; use path input instead): {err}"
        )),
    }
}

#[cfg(target_os = "windows")]
fn run_native_file_dialog(
    initial_dir: Option<&Path>,
    title: &str,
    types: &[&str],
) -> NativeOpenResult {
    let patterns = file_patterns(types, ";");
    let ps = format!(
        "$ErrorActionPreference = 'Stop'; \
         [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false); \
         Add-Type -AssemblyName System.Windows.Forms; \
         $d = New-Object System.Windows.Forms.OpenFileDialog; \
         $d.Title = '{title}'; \
         $d.Filter = 'Supported files ({patterns})|{patterns}|All files (*.*)|*.*'; \
         if ($env:ISOGAZE_PICKER_DIRECTORY) {{ $d.InitialDirectory = $env:ISOGAZE_PICKER_DIRECTORY }}; \
         if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ [Console]::WriteLine($d.FileName) }}"
    );
    let mut command = Command::new("powershell.exe");
    command.args(["-NoProfile", "-STA", "-Command", &ps]);
    if let Some(path) = initial_dir.filter(|path| path.is_dir()) {
        command.env("ISOGAZE_PICKER_DIRECTORY", path);
    } else {
        command.env_remove("ISOGAZE_PICKER_DIRECTORY");
    }
    match command.output() {
        Ok(out) if out.status.success() => windows_picker_path(&out.stdout),
        Ok(out) => NativeOpenResult::Unavailable(format!(
            "Windows OpenFileDialog failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )),
        Err(err) => NativeOpenResult::Unavailable(format!("powershell unavailable: {err}")),
    }
}

#[cfg(any(target_os = "windows", test))]
fn windows_picker_path(output: &[u8]) -> NativeOpenResult {
    match std::str::from_utf8(output) {
        Ok(path) => {
            let path = path.trim_end_matches(['\r', '\n']);
            if path.is_empty() {
                NativeOpenResult::Cancelled
            } else {
                NativeOpenResult::Selected(PathBuf::from(path))
            }
        }
        Err(_) => NativeOpenResult::Unavailable(
            "Windows OpenFileDialog returned an invalid UTF-8 path".into(),
        ),
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn run_native_file_dialog(
    _initial_dir: Option<&Path>,
    _title: &str,
    _types: &[&str],
) -> NativeOpenResult {
    NativeOpenResult::Unavailable("Native open dialog is unsupported on this OS".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_file_picker_preserves_unicode_and_spaces() {
        let path = r"C:\Flows & strains\Écoulement-日本語\Résultat 'final'.vtu";
        let output = format!("{path}\r\n");
        assert!(
            matches!(windows_picker_path(output.as_bytes()), NativeOpenResult::Selected(found) if found.as_path() == Path::new(path))
        );
        assert!(matches!(
            windows_picker_path(b""),
            NativeOpenResult::Cancelled
        ));
        assert!(matches!(
            windows_picker_path(&[0xff]),
            NativeOpenResult::Unavailable(_)
        ));
    }

    #[test]
    fn classifies_supported_and_rejects_unknown_extensions() {
        assert_eq!(
            classify_source_path(Path::new("case/f-mesh.vtu")),
            Ok(SourceKind::VtuAscii)
        );
        assert_eq!(
            classify_source_path(Path::new("case/f-time.PVD")),
            Ok(SourceKind::PvdCollection)
        );
        assert_eq!(
            classify_source_path(Path::new("case/mesh.vtm")),
            Ok(SourceKind::VtmMultiblock)
        );
        assert_eq!(
            classify_source_path(Path::new("case/case.foam")),
            Ok(SourceKind::OpenFoam)
        );
        assert_eq!(
            classify_source_path(Path::new("case/cube.vtkhdf")),
            Ok(SourceKind::VtkHdf)
        );
        assert_eq!(
            classify_source_path(Path::new("case/cube.e")),
            Ok(SourceKind::Exodus)
        );
        assert_eq!(
            classify_source_path(Path::new("case/result.json")),
            Ok(SourceKind::SolverResult)
        );
        assert!(classify_source_path(Path::new("case/mesh.unknown")).is_err());
        assert!(classify_source_path(Path::new("case/noext")).is_err());
    }

    #[test]
    fn recent_sources_deduplicates_and_removes_missing() {
        let mut recents = RecentSources::default();
        recents.push(PathBuf::from("a.vtu"));
        recents.push(PathBuf::from("b.pvd"));
        recents.push(PathBuf::from("a.vtu"));
        assert_eq!(
            recents.entries(),
            &[PathBuf::from("a.vtu"), PathBuf::from("b.pvd")]
        );
        recents.remove(Path::new("a.vtu"));
        assert_eq!(recents.entries(), &[PathBuf::from("b.pvd")]);
    }
}
