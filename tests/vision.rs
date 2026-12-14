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
    let (client, server) = mock_vision_service(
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
    let (client, server) = mock_vision_service(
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
) -> (VisionClient, thread::JoinHandle<serde_json::Value>) {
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
    (client, server)
}
