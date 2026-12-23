use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    thread::{self, JoinHandle},
};

use image::{ExtendedColorType, ImageEncoder, Rgb, RgbImage};
use openpnp::camera_image::CameraImageTransform;

fn encode_jpeg(image: &RgbImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 95)
        .write_image(
            image.as_raw(),
            image.width(),
            image.height(),
            ExtendedColorType::Rgb8,
        )
        .unwrap();
    bytes
}

fn serve_once(status: &str, content_type: &str, body: Vec<u8>) -> (String, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let status = status.to_owned();
    let content_type = content_type.to_owned();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = Vec::new();
        let mut chunk = [0u8; 1024];
        loop {
            let read = stream.read(&mut chunk).unwrap();
            if read == 0 {
                break;
            }
            request.extend_from_slice(&chunk[..read]);
            if request.windows(4).any(|window| window == b"\r\n\r\n") {
                break;
            }
        }
        let header = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(header.as_bytes()).unwrap();
        stream.write_all(&body).unwrap();
        stream.flush().unwrap();
    });
    (format!("http://{address}/stream"), handle)
}

fn multipart(jpeg: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(b"--frame\r\nContent-Type: image/jpeg\r\n");
    body.extend_from_slice(format!("Content-Length: {}\r\n\r\n", jpeg.len()).as_bytes());
    body.extend_from_slice(jpeg);
    body.extend_from_slice(b"\r\n--frame--\r\n");
    body
}

fn test_frame() -> RgbImage {
    // Four solid 4x4 quadrants; JPEG loss stays well inside the tolerance.
    RgbImage::from_fn(8, 8, |x, y| match (x < 4, y < 4) {
        (true, true) => Rgb([220, 20, 20]),
        (false, true) => Rgb([20, 200, 20]),
        (true, false) => Rgb([20, 20, 220]),
        (false, false) => Rgb([230, 230, 230]),
    })
}

fn close_to(actual: [u8; 3], expected: [u8; 3]) -> bool {
    actual
        .iter()
        .zip(expected)
        .all(|(actual, expected)| actual.abs_diff(expected) <= 30)
}

#[test]
fn captures_mjpeg_frame_from_http_stream() {
    let jpeg = encode_jpeg(&test_frame());
    let (url, server) = serve_once(
        "200 OK",
        "multipart/x-mixed-replace; boundary=frame",
        multipart(&jpeg),
    );
    let captured = openpnp::capture::capture_raw_rgb(&url).unwrap();
    server.join().unwrap();
    assert_eq!(captured.dimensions(), (8, 8));
    assert!(close_to(captured.get_pixel(1, 1).0, [220, 20, 20]));
    assert!(close_to(captured.get_pixel(6, 1).0, [20, 200, 20]));
    assert!(close_to(captured.get_pixel(1, 6).0, [20, 20, 220]));
    assert!(close_to(captured.get_pixel(6, 6).0, [230, 230, 230]));
}

#[test]
fn accepts_a_plain_jpeg_response_body() {
    let jpeg = encode_jpeg(&test_frame());
    let (url, server) = serve_once("200 OK", "image/jpeg", jpeg);
    let captured = openpnp::capture::capture_raw_rgb(&url).unwrap();
    server.join().unwrap();
    assert_eq!(captured.dimensions(), (8, 8));
    assert!(close_to(captured.get_pixel(1, 1).0, [220, 20, 20]));
}

#[test]
fn applies_camera_transform_to_mjpeg_frame() {
    let directory = tempfile::tempdir().unwrap();
    let machine = directory.path().join("machine.xml");
    fs::write(
        &machine,
        r#"<openpnp-machine><machine><cameras>
            <camera id="CAM" flip-x="true"/>
        </cameras></machine></openpnp-machine>"#,
    )
    .unwrap();
    let transform = CameraImageTransform::load(&machine, "CAM").unwrap();
    let jpeg = encode_jpeg(&test_frame());
    let (url, server) = serve_once(
        "200 OK",
        "multipart/x-mixed-replace; boundary=frame",
        multipart(&jpeg),
    );
    let captured = openpnp::capture::capture_rgb(&url, &transform).unwrap();
    server.join().unwrap();
    assert_eq!(captured.dimensions(), (8, 8));
    // flip-x flips vertically: the top-left pixel becomes the former
    // bottom-left quadrant.
    assert!(close_to(captured.get_pixel(1, 1).0, [20, 20, 220]));
    assert!(close_to(captured.get_pixel(1, 6).0, [220, 20, 20]));
    assert!(close_to(captured.get_pixel(6, 1).0, [230, 230, 230]));
    assert!(close_to(captured.get_pixel(6, 6).0, [20, 200, 20]));
}

#[test]
fn reports_stream_without_jpeg_frame() {
    let (url, server) = serve_once("200 OK", "text/plain", b"not an image".to_vec());
    let error = openpnp::capture::capture_raw_rgb(&url).unwrap_err();
    server.join().unwrap();
    assert!(
        format!("{error:#}").contains("JPEG"),
        "unexpected error: {error:#}"
    );
}

#[test]
fn reports_truncated_jpeg_frame() {
    let jpeg = encode_jpeg(&test_frame());
    let truncated = jpeg[..jpeg.len() / 2].to_vec();
    let (url, server) = serve_once(
        "200 OK",
        "multipart/x-mixed-replace; boundary=frame",
        multipart(&truncated),
    );
    let error = openpnp::capture::capture_raw_rgb(&url).unwrap_err();
    server.join().unwrap();
    assert!(
        format!("{error:#}").contains("JPEG"),
        "unexpected error: {error:#}"
    );
}
