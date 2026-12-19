#!/usr/bin/env python3
"""Build, package, and verify portable Phase 03 developer preview archives.

Produces an unsigned portable archive (.tar.gz on macOS/Linux, .zip on Windows)
containing the `isogaze` CLI, `isogaze-desktop` GUI, bundled Phase 02 & Phase 03
fixtures, `PREVIEW.md`, `MANIFEST.json`, and `SHA256SUMS.txt`, plus a sidecar
`<archive>.sha256` digest file.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PREVIEW_DOC = ROOT / "docs/delivery/developer-preview.md"

BUNDLED_FIXTURES = [
    "fixtures/phase-02/f-mesh.vtu",
    "fixtures/phase-02/f-cube.vtu",
    "fixtures/phase-02/time-series/f-time.pvd",
    "fixtures/phase-02/time-series/f-time-000.vtu",
    "fixtures/phase-02/time-series/f-time-001.vtu",
    "fixtures/phase-02/time-series/f-time-002.vtu",
    "fixtures/phase-03/openfoam-channel/channel.pvd",
    "fixtures/phase-03/openfoam-channel/channel_0000.vtu",
    "fixtures/phase-03/openfoam-channel/channel_0001.vtu",
    "fixtures/phase-03/openfoam-channel/channel_0002.vtu",
    "fixtures/phase-03/openfoam-channel/channel_0003.vtu",
]


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def detect_target_triple() -> str:
    proc = subprocess.run(
        ["rustc", "-vV"],
        check=True,
        capture_output=True,
        text=True,
    )
    for line in proc.stdout.splitlines():
        if line.startswith("host: "):
            return line.split("host: ", 1)[1].strip()
    raise RuntimeError("Could not determine rustc host target triple")


def detect_git_commit() -> str:
    env_sha = os.environ.get("GITHUB_SHA", "").strip()
    if env_sha:
        return env_sha[:12]
    proc = subprocess.run(
        ["git", "rev-parse", "--short=12", "HEAD"],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    if proc.returncode == 0 and proc.stdout.strip():
        return proc.stdout.strip()
    return "unknown"


def read_workspace_metadata() -> tuple[str, str]:
    with (ROOT / "Cargo.toml").open("rb") as f:
        cargo = tomllib.load(f)
    version = cargo["workspace"]["package"]["version"]
    with (ROOT / "rust-toolchain.toml").open("rb") as f:
        toolchain = tomllib.load(f)
    rust_channel = toolchain["toolchain"]["channel"]
    return version, rust_channel


def run_release_build() -> None:
    subprocess.run(
        ["cargo", "build", "--workspace", "--release", "--locked"],
        cwd=ROOT,
        check=True,
    )


def copy_file(src: Path, dst: Path, executable: bool = False) -> None:
    dst.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(src, dst)
    if executable and os.name != "nt":
        dst.chmod(0o755)


def collect_file_entries(stage_dir: Path) -> list[dict[str, object]]:
    entries: list[dict[str, object]] = []
    for path in sorted(stage_dir.rglob("*")):
        if not path.is_file():
            continue
        rel = path.relative_to(stage_dir).as_posix()
        entries.append(
            {
                "path": rel,
                "bytes": path.stat().st_size,
                "sha256": sha256_file(path),
            }
        )
    return entries


def create_archive(stage_dir: Path, out_dir: Path, is_windows: bool) -> Path:
    out_dir.mkdir(parents=True, exist_ok=True)
    bundle_name = stage_dir.name
    if is_windows:
        archive_path = out_dir / f"{bundle_name}.zip"
        with zipfile.ZipFile(archive_path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
            for path in sorted(stage_dir.rglob("*")):
                if path.is_file():
                    arcname = f"{bundle_name}/{path.relative_to(stage_dir).as_posix()}"
                    zf.write(path, arcname)
        return archive_path

    archive_path = out_dir / f"{bundle_name}.tar.gz"
    with tarfile.open(archive_path, "w:gz") as tf:
        for path in sorted(stage_dir.rglob("*")):
            if not path.is_file():
                continue
            arcname = f"{bundle_name}/{path.relative_to(stage_dir).as_posix()}"
            info = tf.gettarinfo(path, arcname=arcname)
            info.uid = 0
            info.gid = 0
            info.uname = ""
            info.gname = ""
            is_bin = path.relative_to(stage_dir).parts[0] == "bin"
            info.mode = 0o755 if is_bin else 0o644
            with path.open("rb") as f:
                tf.addfile(info, f)
    return archive_path


def verify_archive(
    archive_path: Path,
    sha256_path: Path,
    run_desktop_smoke: bool,
) -> dict[str, object]:
    expected_line = sha256_path.read_text(encoding="utf-8").strip()
    expected_digest, expected_name = expected_line.split("  ", 1)
    assert expected_name == archive_path.name, (
        f"Sidecar filename mismatch: {expected_name} != {archive_path.name}"
    )
    actual_digest = sha256_file(archive_path)
    assert actual_digest == expected_digest, (
        f"Archive SHA-256 mismatch: {actual_digest} != {expected_digest}"
    )

    with tempfile.TemporaryDirectory(prefix="isogaze-preview-verify-") as tmp:
        unpack_root = Path(tmp)
        if archive_path.suffix == ".zip":
            with zipfile.ZipFile(archive_path, "r") as zf:
                zf.extractall(unpack_root)
            bundle_name = archive_path.stem
        else:
            with tarfile.open(archive_path, "r:gz") as tf:
                tf.extractall(unpack_root, filter="data")
            bundle_name = archive_path.name.removesuffix(".tar.gz")

        bundle_dir = unpack_root / bundle_name
        assert bundle_dir.is_dir(), f"Missing unpacked bundle directory {bundle_dir}"

        # Verify every SHA-256 entry in SHA256SUMS.txt.
        sums_lines = [
            line.strip()
            for line in (bundle_dir / "SHA256SUMS.txt").read_text(encoding="utf-8").splitlines()
            if line.strip()
        ]
        assert sums_lines, "SHA256SUMS.txt is empty"
        for line in sums_lines:
            digest, rel = line.split("  ", 1)
            target = bundle_dir / rel
            assert target.is_file(), f"Missing file listed in SHA256SUMS.txt: {rel}"
            assert sha256_file(target) == digest, f"Checksum mismatch for {rel}"

        manifest = json.loads((bundle_dir / "MANIFEST.json").read_text(encoding="utf-8"))
        assert manifest["channel"] == "developer-preview"
        assert manifest["signing"] == "unsigned-ci-artifact"

        exe_ext = ".exe" if os.name == "nt" else ""
        cli_bin = bundle_dir / "bin" / f"isogaze{exe_ext}"
        desktop_bin = bundle_dir / "bin" / f"isogaze-desktop{exe_ext}"
        assert cli_bin.is_file() and cli_bin.stat().st_size > 0
        assert desktop_bin.is_file() and desktop_bin.stat().st_size > 0
        if os.name != "nt":
            assert cli_bin.stat().st_mode & stat.S_IXUSR
            assert desktop_bin.stat().st_mode & stat.S_IXUSR

        # Exercise unpacked portable CLI against bundled OpenFOAM-derived VTK fixture.
        pvd = "fixtures/phase-03/openfoam-channel/channel.pvd"
        work_out = unpack_root / "smoke-out"
        work_out.mkdir()
        proj_file = work_out / "review.isogaze.json"
        hist_csv = work_out / "history.csv"
        slice_csv = work_out / "slice.csv"
        fig_svg = work_out / "history.svg"
        fig_png = work_out / "history.png"

        inspect_out = subprocess.run(
            [str(cli_bin), "inspect", pvd],
            cwd=bundle_dir,
            check=True,
            capture_output=True,
            text=True,
        )
        inspect_json = json.loads(inspect_out.stdout)
        assert inspect_json["frame_count"] == 4
        assert inspect_json["cell_count"] == 16

        subprocess.run(
            [
                str(cli_bin),
                "save-project",
                pvd,
                "--out",
                str(proj_file),
                "--time",
                "0.75",
                "--field",
                "p",
                "--slice-field",
                "p",
                "--slice-normal",
                "0,0,1",
                "--slice-offset",
                "0.5",
                "--contour-field",
                "p",
                "--contour-value",
                "128",
                "--threshold-field",
                "p",
                "--threshold-min",
                "120",
                "--threshold-max",
                "140",
                "--probe",
                "2,0.5,0.5",
                "--history-field",
                "p",
            ],
            cwd=bundle_dir,
            check=True,
            capture_output=True,
            text=True,
        )

        exec_out = subprocess.run(
            [str(cli_bin), "execute", str(proj_file)],
            cwd=bundle_dir,
            check=True,
            capture_output=True,
            text=True,
        )
        exec_json = json.loads(exec_out.stdout)
        assert exec_json["outputs"]["surface"]["area"] == 18
        assert exec_json["outputs"]["slice"]["area"] == 4
        assert exec_json["outputs"]["history"]["sample_mean"] == 119.75
        assert exec_json["outputs"]["history"]["time_weighted_mean"] == 121.75

        export_out = subprocess.run(
            [
                str(cli_bin),
                "export",
                str(proj_file),
                "--history-csv",
                str(hist_csv),
                "--slice-csv",
                str(slice_csv),
                "--figure-svg",
                str(fig_svg),
                "--figure-png",
                str(fig_png),
                "--width",
                "640",
                "--height",
                "360",
                "--dpi",
                "150",
            ],
            cwd=bundle_dir,
            check=True,
            capture_output=True,
            text=True,
        )
        export_json = json.loads(export_out.stdout)
        assert len(export_json["artifacts"]) == 4
        for art in export_json["artifacts"]:
            assert sha256_file(Path(art["path"])) == art["sha256"]

        bench_out = subprocess.run(
            [str(cli_bin), "benchmark", pvd, "--trials", "5"],
            cwd=bundle_dir,
            check=True,
            capture_output=True,
            text=True,
        )
        bench_json = json.loads(bench_out.stdout)
        assert bench_json["b02_catalog_subset"]["gate_p95_le_100ms"] is True
        assert bench_json["b09_cancel_subset"]["prior_output_preserved"] is True

        desktop_smoke_status = "skipped-headless"
        if run_desktop_smoke:
            subprocess.run(
                [str(desktop_bin), "--smoke"],
                cwd=bundle_dir,
                check=True,
                capture_output=True,
                text=True,
            )
            desktop_smoke_status = "passed"

        return {
            "verified_files": len(sums_lines),
            "cli_smoke": "passed",
            "desktop_binary_present": True,
            "desktop_smoke": desktop_smoke_status,
            "b02_p95_ms": bench_json["b02_catalog_subset"]["p95_ms"],
            "b09_p95_ms": bench_json["b09_cancel_subset"]["p95_ms"],
        }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--out-dir",
        type=Path,
        default=ROOT / "dist/preview",
        help="Output directory for portable archive and .sha256 file",
    )
    parser.add_argument(
        "--bin-dir",
        type=Path,
        default=ROOT / "target/release",
        help="Directory containing compiled isogaze and isogaze-desktop binaries",
    )
    parser.add_argument(
        "--target",
        type=str,
        default=None,
        help="Target triple label (defaults to rustc -vV host)",
    )
    parser.add_argument(
        "--build",
        action="store_true",
        help="Run `cargo build --workspace --release --locked` before packaging",
    )
    parser.add_argument(
        "--verify",
        action="store_true",
        help="Unpack the generated archive into a temp dir and run checksum + CLI smoke checks",
    )
    parser.add_argument(
        "--run-desktop-smoke",
        action="store_true",
        help="Also run unpacked `isogaze-desktop --smoke` during --verify (requires GPU/display)",
    )
    args = parser.parse_args()

    if args.build:
        run_release_build()

    version, rust_channel = read_workspace_metadata()
    target = args.target or detect_target_triple()
    git_commit = detect_git_commit()
    is_windows = "windows" in target or os.name == "nt"
    exe_ext = ".exe" if is_windows else ""

    cli_src = args.bin_dir / f"isogaze{exe_ext}"
    desktop_src = args.bin_dir / f"isogaze-desktop{exe_ext}"
    for binary in (cli_src, desktop_src):
        if not binary.is_file():
            raise FileNotFoundError(
                f"Expected release binary at {binary}. Run with --build or `cargo build --workspace --release --locked`."
            )
    if not PREVIEW_DOC.is_file():
        raise FileNotFoundError(f"Missing preview guide at {PREVIEW_DOC}")

    bundle_name = f"isogaze-preview-{version}-{target}"
    with tempfile.TemporaryDirectory(prefix="isogaze-preview-stage-") as tmp:
        stage_dir = Path(tmp) / bundle_name
        stage_dir.mkdir(parents=True)

        copy_file(cli_src, stage_dir / "bin" / cli_src.name, executable=True)
        copy_file(desktop_src, stage_dir / "bin" / desktop_src.name, executable=True)
        copy_file(PREVIEW_DOC, stage_dir / "PREVIEW.md")

        for rel in BUNDLED_FIXTURES:
            src = ROOT / rel
            if not src.is_file():
                raise FileNotFoundError(f"Missing bundled fixture {src}")
            copy_file(src, stage_dir / rel)

        content_entries = collect_file_entries(stage_dir)
        manifest = {
            "package": "isogaze-developer-preview",
            "version": version,
            "channel": "developer-preview",
            "signing": "unsigned-ci-artifact",
            "target": target,
            "host_os": platform.system(),
            "host_arch": platform.machine(),
            "rust_toolchain": rust_channel,
            "git_commit": git_commit,
            "binaries": [f"bin/isogaze{exe_ext}", f"bin/isogaze-desktop{exe_ext}"],
            "runtime_prerequisites": {
                "macos": "Apple Silicon macOS with Metal GPU; unsigned CI artifact requires local Gatekeeper approval.",
                "linux": "Wayland or X11 session, libxkbcommon (plus libxkbcommon-x11 / libxkbcommon-x11-0 on Debian/Ubuntu for X11 sessions), and a Vulkan or EGL/OpenGL GPU driver; AT-SPI D-Bus for accessibility.",
                "windows": "Windows x86-64 with Direct3D 12 or Vulkan GPU driver; unsigned CI artifact triggers SmartScreen prompt.",
            },
            "known_limits": [
                "Phase 03 developer preview only: serial uncompressed ASCII .vtu and local single-part .pvd.",
                "Surface/slice/contour/probe support canonical axis-aligned VTK_HEXAHEDRON meshes; non-hex, skewed, and non-linear contour cases fail with typed errors.",
                "Unsigned portable archive; no OS installer, notarization, auto-updater, or binary/compressed/decomposed OpenFOAM support (deferred to Phases 04-07).",
                "Withdraw or roll back by discarding this archive and unpacking a prior archive; saved .isogaze.json projects are unaffected.",
            ],
            "files": content_entries,
        }
        manifest_path = stage_dir / "MANIFEST.json"
        manifest_path.write_text(
            json.dumps(manifest, indent=2) + "\n",
            encoding="utf-8",
        )

        all_entries = collect_file_entries(stage_dir)
        sums_text = "".join(f"{e['sha256']}  {e['path']}\n" for e in all_entries)
        (stage_dir / "SHA256SUMS.txt").write_text(sums_text, encoding="utf-8")

        archive_path = create_archive(stage_dir, args.out_dir, is_windows=is_windows)
        archive_sha = sha256_file(archive_path)
        sha_path = Path(f"{archive_path}.sha256")
        sha_path.write_text(f"{archive_sha}  {archive_path.name}\n", encoding="utf-8")

    summary: dict[str, object] = {
        "status": "packaged",
        "archive": str(archive_path),
        "sha256_file": str(sha_path),
        "sha256": archive_sha,
        "bytes": archive_path.stat().st_size,
        "target": target,
        "version": version,
        "rust_toolchain": rust_channel,
        "git_commit": git_commit,
    }
    if args.verify:
        summary["verification"] = verify_archive(
            archive_path,
            sha_path,
            run_desktop_smoke=args.run_desktop_smoke,
        )

    print(json.dumps(summary, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
