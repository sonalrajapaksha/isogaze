//! Native OS file open picker, source format classification, and recent-file tracking.
//!
//! Uses OS-native file dialogs (`osascript` on macOS, `zenity`/`kdialog` on Linux, PowerShell
//! `OpenFileDialog` on Windows) on a background thread so the UI never freezes and the crate adds
//! zero extra native toolkit/GTK dependencies.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::thread;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    VtuAscii,
    PvdCollection,
    VtmMultiblock,
    OpenFoam,
    VtkHdf,
    Exodus,
    SolverResult,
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
        }
    }
}

/// Classifies a local dataset path by extension and returns an actionable mismatch error otherwise.
pub fn classify_source_path(path: &Path) -> Result<SourceKind, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("vtu") => Ok(SourceKind::VtuAscii),
        Some("pvd") => Ok(SourceKind::PvdCollection),
        Some("vtm") => Ok(SourceKind::VtmMultiblock),
        Some("foam") => Ok(SourceKind::OpenFoam),
        Some("vtkhdf") => Ok(SourceKind::VtkHdf),
        Some("e" | "exo" | "ex2") => Ok(SourceKind::Exodus),
        Some("json") => Ok(SourceKind::SolverResult),
        Some(other) => Err(format!(
            "Unsupported format '.{other}' for '{}'; supported formats are .vtu, .pvd, .vtm, .foam, .vtkhdf, .e/.exo/.ex2, and .json",
            path.display()
        )),
        None => Err(format!(
            "Cannot detect format for '{}'; expected .vtu, .pvd, .vtm, .foam, .vtkhdf, .e/.exo/.ex2, or .json",
            path.display()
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
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("isogaze-native-open".to_string())
        .spawn(move || {
            let result = run_native_file_dialog(initial_dir.as_deref());
            let _ = tx.send(result);
        })
        .expect("failed to spawn native open dialog thread");
    rx
}

/// Tracks recent source paths and detects missing locations (`docs/design/workspace.md`).
#[derive(Debug, Clone, Default)]
pub struct RecentSources {
    entries: Vec<PathBuf>,
}

impl RecentSources {
    pub fn push(&mut self, path: PathBuf) {
        self.entries.retain(|existing| existing != &path);
        self.entries.insert(0, path);
        self.entries.truncate(12);
    }

    pub fn remove(&mut self, path: &Path) {
        self.entries.retain(|existing| existing != path);
    }

    pub fn entries(&self) -> &[PathBuf] {
        &self.entries
    }
}

pub fn discover_workspace_fixtures() -> Vec<PathBuf> {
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
fn run_native_file_dialog(initial_dir: Option<&Path>) -> NativeOpenResult {
    let mut script = String::from(
        "try\nset chosen to choose file of type {\"vtu\", \"pvd\", \"vtm\", \"foam\", \"vtkhdf\", \"e\", \"exo\", \"ex2\", \"json\"} with prompt \"Open Isogaze dataset (.vtu, .pvd, .vtm, .foam, .vtkhdf, .e, .json)\"",
    );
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

#[cfg(target_os = "linux")]
fn run_native_file_dialog(initial_dir: Option<&Path>) -> NativeOpenResult {
    let mut zenity = Command::new("zenity");
    zenity
        .arg("--file-selection")
        .arg("--title=Open Isogaze Dataset (.vtu / .pvd / .vtm / .foam / .vtkhdf / .e / .json)")
        .arg(
            "--file-filter=Supported datasets | *.vtu *.pvd *.vtm *.foam *.vtkhdf *.e *.exo *.ex2 *.json",
        );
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
    kdialog.arg("*.vtu *.pvd *.vtm *.foam *.vtkhdf *.e *.exo *.ex2 *.json | Supported datasets");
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
fn run_native_file_dialog(initial_dir: Option<&Path>) -> NativeOpenResult {
    let init_line = initial_dir
        .filter(|d| d.is_dir())
        .map(|d| {
            let escaped = d.display().to_string().replace('\'', "''");
            format!("$d.InitialDirectory = '{escaped}';")
        })
        .unwrap_or_default();
    let ps = format!(
        "Add-Type -AssemblyName System.Windows.Forms; \
         $d = New-Object System.Windows.Forms.OpenFileDialog; \
         $d.Title = 'Open Isogaze Dataset'; \
         $d.Filter = 'Supported Datasets (*.vtu;*.pvd;*.vtm;*.foam;*.vtkhdf;*.e;*.exo;*.ex2;*.json)|*.vtu;*.pvd;*.vtm;*.foam;*.vtkhdf;*.e;*.exo;*.ex2;*.json|All files (*.*)|*.*'; \
         {init_line} \
         if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ Write-Output $d.FileName }}"
    );
    match Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", &ps])
        .output()
    {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if text.is_empty() {
                NativeOpenResult::Cancelled
            } else {
                NativeOpenResult::Selected(PathBuf::from(text))
            }
        }
        Ok(out) => NativeOpenResult::Unavailable(format!(
            "Windows OpenFileDialog failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )),
        Err(err) => NativeOpenResult::Unavailable(format!("powershell unavailable: {err}")),
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn run_native_file_dialog(_initial_dir: Option<&Path>) -> NativeOpenResult {
    NativeOpenResult::Unavailable("Native open dialog is unsupported on this OS".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(classify_source_path(Path::new("case/mesh.cgns")).is_err());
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
