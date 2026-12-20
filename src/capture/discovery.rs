use std::{
    fs,
    io::{Read, Seek},
    path::Path,
    process::Stdio,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use serde::Serialize;

use super::{backend, ffmpeg_command, run};

#[derive(Debug, Serialize)]
pub struct CameraDevices {
    pub backend: &'static str,
    pub devices: Vec<CameraDevice>,
}

#[derive(Debug, Serialize)]
pub struct CameraDevice {
    /// Pass this value directly to capture or the CLI's --device option.
    pub device: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
pub struct ConfiguredCameraDevice {
    pub camera_id: String,
    pub name: String,
    pub looking: String,
    pub device: Option<String>,
}

impl CameraDevices {
    /// Match saved OpenPnP Capture camera identities to DirectShow device paths.
    pub fn match_directshow_profiles(
        &self,
        machine_xml: &Path,
    ) -> Result<Vec<ConfiguredCameraDevice>> {
        ensure!(
            self.backend == "dshow",
            "matching saved DirectShow cameras requires Windows"
        );
        crate::xml::read(machine_xml, "openpnp-machine", |root| {
            use crate::model::ReferenceCamera;
            use crate::xml;
            let machine = xml::child(root, "machine").context("missing machine definition")?;
            let cameras = std::iter::once(machine)
                .chain(xml::elements(machine, "heads"))
                .flat_map(|owner| xml::elements(owner, "cameras"));
            let mut configured = Vec::new();
            for camera in cameras {
                if camera.attribute("class")
                    != Some("org.openpnp.machine.reference.camera.OpenPnpCaptureCamera")
                {
                    continue;
                }
                let model = ReferenceCamera::parse(camera, None)?;
                let device = model.unique_id.as_deref().and_then(|saved| {
                    let mut matches = self.devices.iter().filter(|device| {
                        let Some(path) = device.device.strip_prefix("@device_pnp_") else {
                            return false;
                        };
                        saved
                            .strip_prefix(&device.name)
                            .and_then(|suffix| suffix.strip_prefix(' '))
                            .is_some_and(|suffix| suffix.eq_ignore_ascii_case(path))
                    });
                    let candidate = matches.next()?;
                    matches.next().is_none().then(|| candidate.device.clone())
                });
                configured.push(ConfiguredCameraDevice {
                    camera_id: model.id.clone(),
                    name: model.name.unwrap_or_else(|| model.id.clone()),
                    looking: model.looking.as_str().to_owned(),
                    device,
                });
            }
            Ok(configured)
        })
    }
}

#[cfg(all(windows, feature = "controller"))]
pub(crate) fn check_live_devices(devices: &[(&str, &str)]) -> Result<()> {
    if devices.is_empty() {
        return Ok(());
    }
    let cameras = discover().context("listing DirectShow cameras before the live job")?;
    for (role, requested) in devices {
        if cameras
            .devices
            .iter()
            .any(|camera| camera.device == *requested && camera.device != camera.name)
        {
            continue;
        }
        let matches = cameras
            .devices
            .iter()
            .filter(|camera| camera.name == *requested)
            .count();
        ensure!(
            matches != 0,
            "{role} camera {requested:?} was not found in DirectShow"
        );
        ensure!(
            matches == 1,
            "{role} camera name {requested:?} is ambiguous in DirectShow. Select its device ID."
        );
    }
    Ok(())
}

/// List candidate inputs without taking a frame.
pub fn discover() -> Result<CameraDevices> {
    let backend = backend(std::env::consts::OS)?;
    let devices = if backend == "v4l2" {
        video_nodes(Path::new("/sys/class/video4linux"), Path::new("/dev"))?
    } else {
        ffmpeg_devices(backend)?
    };
    Ok(CameraDevices { backend, devices })
}

fn video_nodes(class: &Path, dev: &Path) -> Result<Vec<CameraDevice>> {
    if !class.try_exists()? {
        return Ok(Vec::new());
    }
    let mut devices = Vec::new();
    for entry in fs::read_dir(class).context("listing Video4Linux devices")? {
        let entry = entry?;
        let node = entry.file_name().to_string_lossy().into_owned();
        let Some(index) = node
            .strip_prefix("video")
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let path = dev.join(&node);
        if path.try_exists()? {
            let name = fs::read_to_string(entry.path().join("name"))
                .map(|s| s.trim().to_owned())
                .unwrap_or(node);
            devices.push((
                index,
                CameraDevice {
                    device: path.display().to_string(),
                    name,
                },
            ));
        }
    }
    devices.sort_by_key(|(index, _)| *index);
    Ok(devices.into_iter().map(|(_, camera)| camera).collect())
}

fn ffmpeg_devices(backend: &str) -> Result<Vec<CameraDevice>> {
    // Listing writes diagnostics to stderr and normally exits nonzero. A file
    // avoids blocking on a full pipe while the parent enforces the timeout.
    let mut log = tempfile::tempfile()?;
    let mut ffmpeg = ffmpeg_command()?;
    ffmpeg
        .args([
            "-nostdin",
            "-hide_banner",
            "-f",
            backend,
            "-list_devices",
            "true",
            "-i",
            "dummy",
        ])
        .stderr(log.try_clone()?)
        .stdout(Stdio::null());
    let status = run(&mut ffmpeg, Duration::from_secs(10))?;
    log.rewind()?;
    let mut bytes = Vec::new();
    log.take(1024 * 1024).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    let list = if backend == "avfoundation" {
        avfoundation(&text)
    } else {
        dshow(&text)
    };
    list.with_context(|| {
        format!(
            "ffmpeg could not list {backend} cameras ({status}): {}",
            text.trim()
        )
    })
}

fn message(line: &str) -> &str {
    match line.split_once("] ") {
        Some((tag, msg)) if tag.contains(" @ ") => msg.trim(),
        _ => line.trim(),
    }
}

fn avfoundation(text: &str) -> Result<Vec<CameraDevice>> {
    let mut lines = text.lines().map(message);
    ensure!(
        lines.any(|s| s == "AVFoundation video devices:"),
        "missing AVFoundation device list"
    );
    let mut cameras: Vec<CameraDevice> = Vec::new();
    for line in lines.take_while(|line| *line != "AVFoundation audio devices:") {
        let Some((index, name)) = line.strip_prefix('[').and_then(|s| s.split_once("] ")) else {
            continue;
        };
        if index.parse::<u32>().is_ok() && !name.starts_with("Capture screen ") {
            cameras.push(CameraDevice {
                device: index.to_owned(),
                name: name.to_owned(),
            });
        }
    }
    Ok(cameras)
}

fn dshow(text: &str) -> Result<Vec<CameraDevice>> {
    let mut cameras: Vec<CameraDevice> = Vec::new();
    let mut video_section = false;
    let mut recognized = false;
    let mut previous_video = false;
    for line in text.lines().map(message) {
        // DirectShow may expose identical friendly names. Its alternate
        // device path identifies one camera, and follows that entry directly.
        if previous_video {
            previous_video = false;
            if let Some(id) = line
                .strip_prefix("Alternative name \"")
                .and_then(|id| id.strip_suffix('"'))
            {
                if let Some(camera) = cameras.last_mut() {
                    camera.device = id.to_owned();
                }
                continue;
            }
        }
        if line.starts_with("DirectShow video devices")
            || line.contains("Could not enumerate video devices (or none found)")
        {
            recognized = true;
            video_section = true;
        } else if line.starts_with("DirectShow audio devices") {
            video_section = false;
        } else if let Some((name, kind)) = line.strip_prefix('"').and_then(|s| s.rsplit_once('"')) {
            if kind.trim() == "(video)" || (video_section && kind.is_empty()) {
                recognized = true;
                previous_video = true;
                cameras.push(CameraDevice {
                    device: name.to_owned(),
                    name: name.to_owned(),
                });
            }
        }
    }
    ensure!(recognized, "missing DirectShow device list");
    Ok(cameras)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_keeps_real_video_indices_and_skips_audio_and_screens() {
        let cameras = avfoundation(
            r#"
[AVFoundation indev @ 0x1234] AVFoundation video devices:
[AVFoundation indev @ 0x1234] [0] FaceTime HD Camera
[AVFoundation indev @ 0x1234] [1] Capture screen 0
[AVFoundation indev @ 0x1234] [2] USB-Kamera [extern]
[AVFoundation indev @ 0x1234] AVFoundation audio devices:
[AVFoundation indev @ 0x1234] [0] Microphone
Error opening input file dummy."#,
        )
        .unwrap();
        assert_eq!(cameras.len(), 2);
        assert_eq!(cameras[1].device, "2");
        assert_eq!(cameras[1].name, "USB-Kamera [extern]");
    }

    #[test]
    fn directshow_distinguishes_duplicate_names_and_ignores_audio() {
        let cameras = dshow(
            r#"
[dshow @ 0001] "USB camera" (video)
[dshow @ 0001]   Alternative name "@device_pnp_A"
[dshow @ 0001] "USB camera" (video)
[dshow @ 0001]   Alternative name "@device_pnp_B"
[dshow @ 0001] "Virtual camera" (video)
[dshow @ 0001] "Microphone" (audio)
[dshow @ 0001]   Alternative name "@device_audio"
Error opening input file dummy."#,
        )
        .unwrap();
        assert_eq!(cameras.len(), 3);
        assert_eq!(cameras[0].device, "@device_pnp_A");
        assert_eq!(cameras[1].device, "@device_pnp_B");
        assert_eq!(cameras[2].device, "Virtual camera");
        let legacy = dshow(
            r#"
[dshow @ 0001] DirectShow video devices (some may be both video and audio devices)
[dshow @ 0001]  "USB video"
[dshow @ 0001] DirectShow audio devices
[dshow @ 0001]  "Microphone"
"#,
        )
        .unwrap();
        assert_eq!(legacy.len(), 1);
        assert_eq!(legacy[0].device, "USB video");
    }

    #[test]
    fn failed_backend_is_distinct_from_an_empty_list() {
        assert!(avfoundation("Unknown input format: avfoundation").is_err());
        assert!(dshow("Unknown input format: dshow").is_err());
        assert!(
            avfoundation("AVFoundation video devices:\nAVFoundation audio devices:")
                .unwrap()
                .is_empty()
        );
        assert!(
            dshow("Could not enumerate video devices (or none found).")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn linux_filters_absent_nodes_and_sorts_by_index() {
        let root = tempfile::tempdir().unwrap();
        let sys = root.path().join("sys");
        let dev = root.path().join("dev");
        fs::create_dir(&dev).unwrap();
        for node in ["video10", "video2", "vbi0", "video1"] {
            fs::create_dir_all(sys.join(node)).unwrap();
            fs::write(sys.join(node).join("name"), format!("USB {node}\n")).unwrap();
            if node != "video1" {
                fs::write(dev.join(node), []).unwrap();
            }
        }
        let cameras = video_nodes(&sys, &dev).unwrap();
        assert_eq!(cameras.len(), 2);
        assert_eq!(cameras[0].name, "USB video2");
        assert_eq!(cameras[1].device, dev.join("video10").to_string_lossy());
    }
}
