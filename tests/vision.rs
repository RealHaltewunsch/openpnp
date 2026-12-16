use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread,
    time::Duration,
};

use openpnp::{
    camera::CameraFrame,
    vision::{DetectionStatus, VisionClient, VisionHints, VisionTask},
};

const PNG: &[u8] = include_bytes!("../vision-service/tests/images/fixture.png");

#[test]
fn sends_a_png_and_decodes_the_service_result() {
    let (client, _, server) = mock_vision_service(
        200,
        r#"{"task":"bottom-vision","status":"DETECTED","confidence":0.9,
             "model_version":"mock-1","center_px":[160.0,120.0],"size_px":[80.0,60.0],
             "angle_deg":12.5,"ambiguity":"none"}"#,
    );
    let hints = VisionHints {
        housing_px: Some([80.0, 60.0]),
        search_area_px: None,
    };
    let detection = client.infer(VisionTask::BottomVision, PNG, &hints).unwrap();

    assert_eq!(detection.status, DetectionStatus::Detected);
    assert_eq!(detection.center_px, Some([160.0, 120.0]));
    let frame = CameraFrame::new(detection.image_size_px(), [0.01; 2]).unwrap();
    let measurement = frame.project_detection(&detection).unwrap().unwrap();
    assert_eq!(measurement.center_offset_mm, [0.0, 0.0]);
    assert_eq!(measurement.rotation_deg, Some(-12.5));
    let request = server.join().unwrap();
    assert_eq!(request["task"], "bottom-vision");
    assert_eq!(request["expected_housing"]["width_px"], 80.0);
    assert!(
        request["image_png_base64"]
            .as_str()
            .unwrap()
            .starts_with("iVBORw0KGgo")
    );
}

#[test]
fn propagates_structured_inference_errors() {
    let (client, _, server) = mock_vision_service(
        409,
        r#"{"status":"ERROR","error":{"code":"HEAD_UNAVAILABLE","detail":"no weights"}}"#,
    );
    let error = client
        .infer(VisionTask::BottomVision, PNG, &VisionHints::default())
        .unwrap_err();
    assert!(format!("{error:#}").contains("(HEAD_UNAVAILABLE) no weights"));
    server.join().unwrap();
}

fn mock_vision_service(
    status: u16,
    body: &'static str,
) -> (VisionClient, u16, thread::JoinHandle<serde_json::Value>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut reader = BufReader::new(&mut stream);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert!(line.starts_with("POST /v1/infer "));
        let mut length: usize = 0;
        loop {
            line.clear();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" {
                break;
            }
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
        }
        let mut request = vec![0; length];
        reader.read_exact(&mut request).unwrap();
        write!(stream, "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        serde_json::from_slice(&request).unwrap()
    });
    let client = VisionClient::new(port, Duration::from_secs(3)).unwrap();
    (client, port, server)
}

#[test]
fn infer_requires_one_source_and_config_for_capture() {
    for args in [
        &[][..],
        &["--device", "0"],
        &[
            "image.png",
            "--device",
            "0",
            "--camera",
            "C1",
            "--machine",
            "machine.xml",
        ],
    ] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_openpnp"))
            .args(["vision", "infer", "--task", "homing"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2));
    }
}

#[test]
fn measures_the_configured_homing_fiducial_from_a_prepared_frame() {
    let dir = tempfile::tempdir().unwrap();
    let machine = dir.path().join("machine.xml");
    let image = dir.path().join("image.png");
    std::fs::write(&image, PNG).unwrap();
    std::fs::write(
        &machine,
        r#"<openpnp-machine><machine><heads>
            <head id="H1" visual-homing-method="ResetToFiducialLocation">
                <cameras><camera id="C1"><units-per-pixel units="Millimeters" x="0.1" y="0.2"/></camera></cameras>
                <homing-fiducial-location units="Millimeters" x="12" y="15"/>
            </head>
        </heads></machine></openpnp-machine>"#,
    )
    .unwrap();
    let (_, port, server) = mock_vision_service(
        200,
        r#"{"task":"homing","status":"DETECTED","confidence":0.95,"model_version":"mock-1","visibility":0.95,"center_px":[170,125]}"#,
    );
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_openpnp"))
        .args(["vision", "--port", &port.to_string(), "homing-measurement"])
        .arg(&image)
        .arg("--machine")
        .arg(&machine)
        .args(["--camera-x-mm", "10", "--camera-y-mm", "17"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["camera_id"], "C1");
    assert_eq!(report["nominal_xy_mm"], serde_json::json!([12.0, 15.0]));
    assert_eq!(report["measured_xy_mm"], serde_json::json!([11.0, 16.0]));
    assert_eq!(
        report["coordinate_shift_mm"],
        serde_json::json!([1.0, -1.0])
    );
    assert_eq!(server.join().unwrap()["task"], "homing");
}

#[cfg(unix)]
#[test]
fn infer_captures_and_calibrates_one_transformed_frame() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = tempfile::tempdir().unwrap();
    let stub = dir.path().join("ffmpeg");
    fs::write(&stub, "#!/bin/sh\nfor dest do :; done\n/bin/cp vision-service/tests/images/fixture.png \"$dest\"\n").unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    let machine = dir.path().join("machine.xml");
    fs::write(
        &machine,
        include_str!("fixtures/depth-camera.xml").replace(
            "id=\"C1\"",
            "id=\"C1\" crop-width=\"100\" crop-height=\"80\"",
        ),
    )
    .unwrap();
    let (_, port, server) = mock_vision_service(
        200,
        r#"{"task":"homing","status":"DETECTED","confidence":0.95,"model_version":"mock-1","visibility":0.95,"center_px":[50,40]}"#,
    );
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_openpnp"))
        .env("PATH", dir.path())
        .args([
            "vision",
            "--port",
            &port.to_string(),
            "infer",
            "--task",
            "homing",
            "--device",
            if cfg!(target_os = "linux") {
                "/dev/video0"
            } else {
                "0"
            },
            "--camera",
            "C1",
            "--machine",
        ])
        .arg(machine)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["frame"]["image_size_px"], serde_json::json!([100, 80]));
    assert_eq!(
        json["camera_measurement"]["center_offset_mm"],
        serde_json::json!([0.0, 0.0])
    );
    assert_eq!(server.join().unwrap()["task"], "homing");
}

#[test]
fn sends_full_rgb_pixels_and_projects_homing_offsets() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let (client, _, server) = mock_vision_service(
        200,
        r#"{"task":"homing","status":"DETECTED","confidence":0.8,"model_version":"mock-1","visibility":0.85,"center_px":[805,460],"angle_deg":900,"size_px":[-5,6]}"#,
    );
    let frame = image::RgbImage::from_pixel(1610, 900, image::Rgb([7, 82, 190]));
    let detection = client
        .infer_rgb(VisionTask::Homing, &frame, &VisionHints::default())
        .unwrap();
    let request = server.join().unwrap();
    assert_eq!(detection.angle_deg, None);
    assert_eq!(detection.size_px, None);
    let encoded = STANDARD
        .decode(request["image_png_base64"].as_str().unwrap())
        .unwrap();
    assert_eq!(image::load_from_memory(&encoded).unwrap().to_rgb8(), frame);
    let camera = CameraFrame::new(detection.image_size_px(), [0.01, 0.02]).unwrap();
    let measurement = camera.project_detection(&detection).unwrap().unwrap();
    assert_eq!(measurement.center_offset_mm, [0.0, -0.2]);
}
