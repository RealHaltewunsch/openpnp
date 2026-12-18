#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    use image::{Rgb, RgbImage};
    use std::{env, fs, process::Command};

    let exe = env::current_exe()?;
    if exe.file_name().unwrap() == "ffmpeg.exe" {
        let args: Vec<_> = env::args().skip(1).collect();
        assert!(args.windows(2).any(|p| p == ["-f", "dshow"]));
        if args.windows(2).any(|p| p == ["-list_devices", "true"]) {
            eprintln!(r#"[dshow @ 0001] "USB Camera (Top)" (video)"#);
            eprintln!(r#"[dshow @ 0001] Alternative name "@device_pnp_mock-one""#);
            eprintln!(r#"[dshow @ 0001] "USB Camera (Top)" (video)"#);
            eprintln!(r#"[dshow @ 0001] Alternative name "@device_pnp_mock-two""#);
            eprintln!(r#"[dshow @ 0001] "Microphone" (audio)"#);
            // FFmpeg exits unsuccessfully after printing its device list.
            std::process::exit(1);
        }
        if args.windows(2).any(|p| p == ["-i", "video=Busy"]) {
            eprintln!("Camera in use");
            std::process::exit(9);
        }
        assert!(
            args.windows(2)
                .any(|p| p == ["-i", "video=@device_pnp_mock-one"])
        );
        assert!(args.windows(2).any(|p| p == ["-frames:v", "1"]));
        fs::copy(
            env::var_os("MOCK_CAPTURE_FRAME").unwrap(),
            args.last().unwrap(),
        )?;
        return Ok(());
    }

    // Keep the mock outside the application directory and PATH so only the
    // configured executable can handle the capture request.
    let dir = tempfile::tempdir()?;
    let raw = dir.path().join("Prüfbild oben.png");
    RgbImage::from_pixel(8, 6, Rgb([80, 40, 20])).save(&raw)?;
    let cli = dir.path().join("openpnp.exe");
    fs::copy(env!("CARGO_BIN_EXE_openpnp"), &cli)?;
    let tools = dir.path().join("Camera tools");
    fs::create_dir(&tools)?;
    let ffmpeg = tools.join("ffmpeg.exe");
    fs::copy(exe, &ffmpeg)?;
    let run = |args: &[&str]| {
        Command::new(&cli)
            .env("PATH", dir.path())
            .env("OPENPNP_FFMPEG", &ffmpeg)
            .env("MOCK_CAPTURE_FRAME", &raw)
            .args(args)
            .output()
    };
    let success = |output: std::process::Output| -> anyhow::Result<Vec<u8>> {
        anyhow::ensure!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(output.stdout)
    };
    let listing = run(&["camera-devices"])?;
    let devices: serde_json::Value = serde_json::from_slice(&success(listing)?)?;
    assert_eq!(devices["backend"], "dshow");
    assert_eq!(devices["devices"].as_array().unwrap().len(), 2);
    let machine = dir.path().join("machine.xml");
    fs::write(
        &machine,
        r#"<openpnp-machine><machine><cameras>
          <camera class="org.openpnp.machine.reference.camera.OpenPnpCaptureCamera"
            id="top" name="Top" looking="Down" unique-id="USB Camera (Top) MOCK-TWO"/>
          <camera class="org.openpnp.machine.reference.camera.OpenPnpCaptureCamera"
            id="old" name="Old" unique-id="USB Camera (Top) unplugged"/>
        </cameras></machine></openpnp-machine>"#,
    )?;
    let profiles = success(run(&[
        "camera-devices",
        "--machine",
        machine.to_str().unwrap(),
    ])?)?;
    let profiles: serde_json::Value = serde_json::from_slice(&profiles)?;
    assert_eq!(profiles["configured"][0]["device"], "@device_pnp_mock-two");
    assert!(profiles["configured"][1]["device"].is_null());
    let capture = |device: &str| {
        run(&[
            "camera-capture",
            "--device",
            device,
            "--machine",
            "tests/fixtures/image-camera.xml",
            "--camera",
            "crop",
        ])
    };
    let device = devices["devices"][0]["device"].as_str().unwrap();
    let png = success(capture(device)?)?;
    let frame = image::load_from_memory_with_format(&png, image::ImageFormat::Png)?.to_rgb8();
    assert_eq!(frame.dimensions(), (3, 2));
    assert_eq!(frame.get_pixel(1, 1).0, [160, 40, 20]);

    let failed = capture("Busy")?;
    assert!(!failed.status.success());
    assert!(failed.stdout.is_empty());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("Camera in use"));

    // Redirect stdout to a native file handle, bypassing shell text conversion.
    let prepared = dir.path().join("prepared.png");
    let transform = || {
        Command::new(&cli)
            .arg("camera-frame")
            .arg(&raw)
            .args([
                "--machine",
                "tests/fixtures/image-camera.xml",
                "--camera",
                "crop",
            ])
            .stdout(fs::File::create(&prepared)?)
            .output()
    };
    success(transform()?)?;
    assert_eq!(fs::read(&prepared)?, png);

    fs::write(&raw, b"invalid image")?;
    let failed = transform()?;
    assert!(!failed.status.success());
    assert_eq!(fs::metadata(&prepared)?.len(), 0);
    assert!(String::from_utf8_lossy(&failed.stderr).contains("Prüfbild oben.png"));
    Ok(())
}
