#![cfg(feature = "controller")]

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    thread,
    time::Duration,
};

use openpnp::controller::ControllerQuery;

const MACHINE: &str = include_str!("../src/test/resources/config/SampleJobTest/machine.xml");

#[test]
fn queries_a_controller_with_inline_and_delayed_position_reports() {
    for reply in [
        "ok C: X:101.0000 Y:42.0000 Z:0.0000 C:-90.0000\r\n",
        "ok\r\nX:101.0000 Y:42.0000 Z:0.0000 C:-90.0000\r\n",
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let firmware = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(stream);
            let mut command = String::new();
            reader.read_line(&mut command).unwrap();
            assert_eq!(command, "M114\n");
            reader.get_mut().write_all(reply.as_bytes()).unwrap();
        });

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("machine.xml");
        let config = MACHINE.replace(
            "ip-address=\"GcodeServer\" port=\"23\"",
            &format!("ip-address=\"127.0.0.1\" port=\"{port}\""),
        );
        fs::write(&path, config).unwrap();
        let status = ControllerQuery::load(path, "DRV165852d288e966d4")
            .unwrap()
            .read_position(None)
            .unwrap();
        let values = status
            .axes
            .iter()
            .map(|axis| (axis.letter.as_str(), axis.coordinate))
            .collect::<Vec<_>>();
        assert_eq!(
            values,
            vec![("X", 101.0), ("Y", 42.0), ("Z", 0.0), ("C", -90.0)]
        );
        firmware.join().unwrap();
    }
}
