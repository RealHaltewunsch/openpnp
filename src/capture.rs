//! Camera discovery and single-frame acquisition using FFmpeg.

mod discovery;
#[cfg(all(windows, feature = "controller"))]
pub(crate) use discovery::check_live_devices;
pub use discovery::{CameraDevice, CameraDevices, ConfiguredCameraDevice, discover};

use crate::{
    camera_image::{CameraImageTransform, write_png},
    image_tools::load_rgb,
};
use anyhow::{Context, Result, bail, ensure};
use image::RgbImage;
use std::{
    io::{Read, Seek, Write},
    process::{Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

fn backend(os: &str) -> Result<&'static str> {
    Ok(match os {
        "macos" => "avfoundation",
        "windows" => "dshow",
        "linux" => "v4l2",
        _ => bail!("unsupported camera platform {os}"),
    })
}

fn input(os: &str, device: &str) -> Result<(&'static str, String)> {
    ensure!(!device.trim().is_empty(), "missing camera device");
    let backend = backend(os)?;
    let source = match backend {
        "avfoundation" => {
            let index = device
                .parse::<u32>()
                .context("expected AVFoundation camera index")?;
            format!("{index}:none")
        }
        "dshow" => format!("video={device}"),
        _ => device.to_owned(),
    };
    Ok((backend, source))
}

/// Capture one frame, apply the selected OpenPnP transforms and write PNG.
pub fn capture(device: &str, transform: &CameraImageTransform, writer: impl Write) -> Result<()> {
    write_png(&capture_rgb(device, transform)?, writer)
}

/// Capture one transformed RGB frame for local image analysis.
pub fn capture_rgb(device: &str, transform: &CameraImageTransform) -> Result<RgbImage> {
    transform.transform(capture_raw_rgb(device)?)
}

/// Capture one raw RGB frame without applying an OpenPnP camera profile.
pub fn capture_raw_rgb(device: &str) -> Result<RgbImage> {
    let (backend, source) = input(std::env::consts::OS, device)?;
    let dir = tempfile::tempdir()?;
    let frame = dir.path().join("frame.png");
    let mut log = tempfile::tempfile()?;
    let mut ffmpeg = ffmpeg_command()?;
    ffmpeg.args(["-nostdin", "-loglevel", "error", "-f", backend]);
    if backend == "avfoundation" {
        ffmpeg.args(["-framerate", "30"]);
    }
    ffmpeg
        .args(["-i", &source, "-frames:v", "1", "-update", "1"])
        .arg(&frame)
        .stdout(Stdio::null())
        .stderr(log.try_clone()?);
    let status = run(&mut ffmpeg, Duration::from_secs(10))?;
    if !status.success() || !frame.is_file() {
        // GUI applications may have no console. Include FFmpeg's own reason,
        // keeping a bounded diagnostic even for a noisy backend.
        log.rewind()?;
        let mut bytes = Vec::new();
        log.take(8192).read_to_end(&mut bytes)?;
        let message = String::from_utf8_lossy(&bytes);
        bail!(
            "ffmpeg capture failed ({status}): {}",
            if message.trim().is_empty() {
                "no usable camera frame"
            } else {
                message.trim()
            }
        );
    }
    load_rgb(&frame)
}

fn ffmpeg_command() -> Result<Command> {
    if let Some(executable) = std::env::var_os("OPENPNP_FFMPEG") {
        let path = std::path::PathBuf::from(executable);
        ensure!(
            path.is_absolute() && path.is_file(),
            "OPENPNP_FFMPEG must point to an existing executable file: {}",
            path.display()
        );
        return Ok(Command::new(path));
    }
    let mut command = Command::new("ffmpeg");
    if cfg!(target_os = "macos") {
        use std::{env, path::PathBuf};
        // Finder-launched applications may lack Homebrew's binary directories.
        // Preserve PATH priority, including custom tools used from a shell.
        let path = env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
        let additions = [
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ];
        if let Ok(path) = env::join_paths(env::split_paths(&path).chain(additions)) {
            command.env("PATH", path);
        }
    }
    Ok(command)
}

fn run(command: &mut Command, timeout: Duration) -> Result<ExitStatus> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW avoids a console flash on each desktop snapshot.
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().with_context(|| {
        format!(
            "starting {} for camera access; install FFmpeg or set OPENPNP_FFMPEG",
            command.get_program().to_string_lossy()
        )
    })?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(20)),
            result => {
                let _ = child.kill();
                let _ = child.wait();
                result.context("checking ffmpeg status")?;
                bail!("ffmpeg camera operation timed out");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_video_only() {
        assert_eq!(
            input("macos", "2").unwrap(),
            ("avfoundation", "2:none".into())
        );
        assert!(input("macos", "0:0").is_err());
        assert_eq!(
            input("windows", "USB Cam").unwrap(),
            ("dshow", "video=USB Cam".into())
        );
        assert_eq!(
            input("linux", "/dev/video0").unwrap(),
            ("v4l2", "/dev/video0".into())
        );
        assert!(input("linux", "").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn stops_stalled_capture() {
        let err = run(Command::new("sleep").arg("3"), Duration::ZERO).unwrap_err();
        assert!(err.to_string().contains("timed out"));
    }
}
