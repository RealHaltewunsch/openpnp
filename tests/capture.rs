#![cfg(unix)]

use image::{Rgb, RgbImage};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};

const DEVICE: &str = if cfg!(target_os = "linux") {
    "/dev/video0"
} else {
    "0"
};

fn capture_command(dir: &Path, script: &str) -> Command {
    let stub = dir.join("ffmpeg");
    fs::write(&stub, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_openpnp"));
    command.env("PATH", dir);
    command
}

fn raw_input(dir: &Path, frame: &RgbImage) -> Command {
    let raw = dir.join("input.png");
    frame.save(&raw).unwrap();
    let mut command = capture_command(dir, "for dest do :; done\n/bin/cp \"$RAW_FRAME\" \"$dest\"");
    command.env("RAW_FRAME", raw);
    command
}

fn success(output: Output) -> Vec<u8> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

#[test]
fn capture_applies_saved_camera_transform() {
    let dir = tempfile::tempdir().unwrap();
    let raw = RgbImage::from_pixel(8, 6, Rgb([80, 40, 20]));
    let output = raw_input(dir.path(), &raw)
        .args([
            "camera-capture",
            "--device",
            DEVICE,
            "--machine",
            "tests/fixtures/image-camera.xml",
            "--camera",
            "crop",
        ])
        .output()
        .unwrap();
    let frame = image::load_from_memory_with_format(&success(output), image::ImageFormat::Png)
        .unwrap()
        .to_rgb8();
    assert_eq!(frame.dimensions(), (3, 2));
    assert_eq!(frame.get_pixel(1, 1).0, [160, 40, 20]);
}

#[test]
fn failed_capture_reports_error_without_png() {
    let dir = tempfile::tempdir().unwrap();
    let out = capture_command(dir.path(), "echo busy >&2\nexit 9")
        .args([
            "camera-capture",
            "--device",
            DEVICE,
            "--machine",
            "tests/fixtures/image-camera.xml",
            "--camera",
            "crop",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        error.contains("busy") && error.contains("ffmpeg capture failed"),
        "{error}"
    );
}

#[test]
fn live_nozzle_focus_matches_saved_image() {
    let dir = tempfile::tempdir().unwrap();
    let raw = RgbImage::from_fn(160, 160, |x, y| {
        let inside = (f64::from(x) - 80.0).hypot(f64::from(y) - 80.0) < 10.0;
        Rgb([if inside { 0 } else { 255 }; 3])
    });
    let args = ["nozzle-focus", "--tip", "N045"];
    let live = raw_input(dir.path(), &raw)
        .args(args)
        .args([
            "--device",
            DEVICE,
            "--machine",
            "tests/fixtures/depth-camera.xml",
            "--camera",
            "C1",
        ])
        .output()
        .unwrap();
    let saved = Command::new(env!("CARGO_BIN_EXE_openpnp"))
        .args(args)
        .arg(dir.path().join("input.png"))
        .output()
        .unwrap();
    let report = |out| {
        serde_json::from_slice::<serde_json::Value>(&success(out)).unwrap()[0]["inspection"].clone()
    };
    let live = report(live);
    assert_eq!(live["status"], "accepted");
    assert_eq!(live, report(saved));
}

#[test]
fn live_tape_uses_camera_scale_and_matches_explicit_saved_scale() {
    let dir = tempfile::tempdir().unwrap();
    let raw = RgbImage::from_fn(400, 320, |x, y| {
        let inside = (f64::from(x) - 144.0).hypot(f64::from(y % 64) - 32.0) < 12.0;
        Rgb([if inside { 0 } else { 255 }; 3])
    });
    let machine = dir.path().join("machine.xml");
    fs::write(
        &machine,
        r#"<openpnp-machine><machine><cameras><camera id="C1">
        <units-per-pixel units="Millimeters" x="0.0625" y="0.0625" z="0"/>
        <head-offsets units="Millimeters" z="0"/>
        </camera></cameras></machine></openpnp-machine>"#,
    )
    .unwrap();
    let live = raw_input(dir.path(), &raw)
        .args([
            "tape-vision",
            "--device",
            DEVICE,
            "--camera",
            "C1",
            "--machine",
        ])
        .arg(&machine)
        .output()
        .unwrap();
    let saved = Command::new(env!("CARGO_BIN_EXE_openpnp"))
        .args([
            "tape-vision",
            "--mm-per-pixel-x",
            "0.0625",
            "--mm-per-pixel-y",
            "0.0625",
        ])
        .arg(dir.path().join("input.png"))
        .output()
        .unwrap();
    let live = success(live);
    let json: serde_json::Value = serde_json::from_slice(&live).unwrap();
    assert_eq!(json["last_index"], 4);
    assert_eq!(live, success(saved));
}

#[test]
fn rejects_missing_or_conflicting_input_before_capture() {
    for args in [
        &["nozzle-focus", "--tip", "N045", "--device", DEVICE][..],
        &[
            "nozzle-focus",
            "--tip",
            "N045",
            "image.png",
            "--device",
            DEVICE,
            "--machine",
            "missing.xml",
            "--camera",
            "C1",
        ],
        &["tape-vision", "input.png", "--mm-per-pixel-x", "0.05"],
        &[
            "tape-vision",
            "input.png",
            "--machine",
            "missing.xml",
            "--camera",
            "C1",
            "--mm-per-pixel-x",
            "0.05",
        ],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_openpnp"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn discovery_accepts_ffmpeg_listing_exit_code_and_uses_stderr() {
    let dir = tempfile::tempdir().unwrap();
    let result = capture_command(
        dir.path(),
        r#"
[ "$*" = "-nostdin -hide_banner -f avfoundation -list_devices true -i dummy" ] || exit 3
echo '[AVFoundation indev @ 0x1] AVFoundation video devices:' >&2
echo '[AVFoundation indev @ 0x1] [1] USB camera' >&2
exit 1"#,
    )
    .arg("camera-devices")
    .output()
    .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&success(result)).unwrap();
    assert_eq!(
        json,
        serde_json::json!({"backend":"avfoundation","devices":[{"device":"1","name":"USB camera"}]})
    );
}
