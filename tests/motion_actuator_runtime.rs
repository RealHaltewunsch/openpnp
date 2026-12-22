use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use openpnp::{
    model::{
        ActuatorInterlockType, ActuatorProfileValue, ActuatorState, ActuatorValueType,
        ReferenceActuator,
    },
    routes::{
        JobProcessorState,
        actuator_runtime::{
            HttpActuatorClient, HttpValue, ProfileValue, evaluate_interlock, read_thermistor,
            require_script_support, resolve_actuator_profile, resolve_sound_path, signaler_actions,
            signaler_sounds, substitute_http_var, thermistor_linearize, typed_profile_value,
        },
        parse_signalers_xml,
    },
};

struct TestHttpServer {
    port: u16,
    requests: Arc<Mutex<Vec<String>>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl TestHttpServer {
    fn start(expected: usize, respond: impl Fn(&str) -> (u16, String) + Send + 'static) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = requests.clone();
        let handle = thread::spawn(move || {
            for _ in 0..expected {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut buffer = Vec::new();
                let mut chunk = [0u8; 1024];
                loop {
                    let count = stream.read(&mut chunk).unwrap_or(0);
                    if count == 0 {
                        break;
                    }
                    buffer.extend_from_slice(&chunk[..count]);
                    if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
                        break;
                    }
                }
                let request = String::from_utf8_lossy(&buffer);
                let target = request
                    .lines()
                    .next()
                    .unwrap_or("")
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("")
                    .to_owned();
                recorded.lock().unwrap().push(target.clone());
                let (status, body) = respond(&target);
                let response = format!(
                    "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\nContent-Type: text/plain\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
            }
        });
        Self {
            port,
            requests,
            handle: Some(handle),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{}", self.port, path)
    }

    fn finish(mut self) -> Vec<String> {
        self.handle.take().unwrap().join().unwrap();
        Arc::try_unwrap(self.requests)
            .unwrap()
            .into_inner()
            .unwrap()
    }
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn http_actuator(read_url: &str, regex: &str) -> ReferenceActuator {
    ReferenceActuator::from_xml(&format!(
        r#"<actuator class="org.openpnp.machine.reference.HttpActuator" id="H" name="HTTP" value-type="String">
            <read-url>{}</read-url>
            <regex>{}</regex>
        </actuator>"#,
        xml_escape(read_url),
        xml_escape(regex)
    ))
    .unwrap()
}

#[test]
fn http_actuator_read_matches_java_offset_test() {
    let server = TestHttpServer::start(1, |target| {
        assert_eq!(target, "/msr");
        (200, "read:42".to_owned())
    });
    let actuator = http_actuator(&server.url("/msr"), r"read:(?<Value>-?\d+)");
    let mut client = HttpActuatorClient::new();
    assert_eq!(client.read(&actuator).unwrap(), "42");
    assert_eq!(server.finish(), ["/msr".to_owned()]);
}

#[test]
fn http_actuator_boolean_actuation_uses_on_off_urls_and_dedupes() {
    let server = TestHttpServer::start(2, |_| (200, "ok".to_owned()));
    let actuator = ReferenceActuator::from_xml(&format!(
        r#"<actuator class="org.openpnp.machine.reference.HttpActuator" id="H">
            <on-url>{}</on-url>
            <off-url>{}</off-url>
        </actuator>"#,
        server.url("/on"),
        server.url("/off")
    ))
    .unwrap();
    let mut client = HttpActuatorClient::new();
    client.actuate_boolean(&actuator, true).unwrap();
    client.actuate_boolean(&actuator, true).unwrap();
    assert_eq!(
        client.last_actuation_url(),
        Some(server.url("/on").as_str())
    );
    client.actuate_boolean(&actuator, false).unwrap();
    assert_eq!(server.finish(), ["/on".to_owned(), "/off".to_owned()]);
}

#[test]
fn http_actuator_boolean_falls_back_to_param_url_and_formats_values() {
    let server = TestHttpServer::start(3, |_| (200, "ok".to_owned()));
    let base = server.url("");
    let actuator = ReferenceActuator::from_xml(&format!(
        r#"<actuator class="HttpActuator" id="H">
            <param-url>{base}/set?value={{Val}}</param-url>
        </actuator>"#
    ))
    .unwrap();
    let mut client = HttpActuatorClient::new();
    client.actuate_boolean(&actuator, true).unwrap();
    client.actuate_string(&actuator, "white").unwrap();
    let numeric = ReferenceActuator::from_xml(&format!(
        r#"<actuator class="HttpActuator" id="N">
            <param-url>{base}/set?value={{Val:%.2f}}</param-url>
        </actuator>"#
    ))
    .unwrap();
    client.actuate_double(&numeric, 2.5).unwrap();
    assert_eq!(
        server.finish(),
        [
            "/set?value=1".to_owned(),
            "/set?value=white".to_owned(),
            "/set?value=2.50".to_owned()
        ]
    );
}

#[test]
fn http_actuator_substitution_matches_text_utils() {
    assert_eq!(
        substitute_http_var("http://x/{Val}/{Other}", "val", HttpValue::Text("a")),
        "http://x/a/{Other}"
    );
    assert_eq!(
        substitute_http_var("http://x/{val}/{Other}", "val", HttpValue::Text("a")),
        "http://x/a/{Other}"
    );
    assert_eq!(
        substitute_http_var("http://x/{Val}/{Other}", "Val", HttpValue::Text("a")),
        "http://x/a/{Other}"
    );
    assert_eq!(
        substitute_http_var("http://x/{Val:%.2f}", "Val", HttpValue::Number(1.5)),
        "http://x/1.50"
    );
    assert_eq!(
        substitute_http_var("http://x/{Val:%08.2f}", "Val", HttpValue::Number(1.5)),
        "http://x/00001.50"
    );
    assert_eq!(
        substitute_http_var("http://x/{Val}", "Val", HttpValue::Text("<((nested))>")),
        "http://x/{nested}"
    );
    assert_eq!(
        substitute_http_var("http://x/{Val}", "Val", HttpValue::Number(42.0)),
        "http://x/42.0"
    );
}

#[test]
fn http_actuator_read_handles_regex_matches_and_errors() {
    let server = TestHttpServer::start(1, |_| (200, "other\nread:7\nnoise".to_owned()));
    let actuator = http_actuator(&server.url("/msr"), r"read:(?<Value>\d+)");
    let mut client = HttpActuatorClient::new();
    assert_eq!(client.read(&actuator).unwrap(), "7");
    server.finish();

    let server = TestHttpServer::start(1, |_| (200, "nothing".to_owned()));
    let actuator = http_actuator(&server.url("/msr"), r"read:(?<Value>\d+)");
    let mut client = HttpActuatorClient::new();
    assert_eq!(client.read(&actuator).unwrap(), "");
    server.finish();

    let server = TestHttpServer::start(1, |_| (200, "line one\nline two".to_owned()));
    let actuator = http_actuator(&server.url("/msr"), "");
    let mut client = HttpActuatorClient::new();
    assert_eq!(client.read(&actuator).unwrap(), "line oneline two");
    server.finish();

    let server = TestHttpServer::start(1, |_| (200, "read:1".to_owned()));
    let actuator = http_actuator(&server.url("/msr"), r"read:\d+");
    let mut client = HttpActuatorClient::new();
    let error = client.read(&actuator).unwrap_err();
    assert!(
        format!("{error:#}").contains("named group Value"),
        "{error:#}"
    );
    server.finish();

    let server = TestHttpServer::start(1, |_| (500, "failed".to_owned()));
    let actuator = http_actuator(&server.url("/msr"), "");
    let mut client = HttpActuatorClient::new();
    let error = client.read(&actuator).unwrap_err();
    assert!(format!("{error:#}").contains("HTTP 500"), "{error:#}");
    server.finish();

    // The invalid regex is checked after the response; use a local server so the
    // request succeeds and the regex error is reported.
    let server = TestHttpServer::start(1, |_| (200, "x".to_owned()));
    let actuator = http_actuator(&server.url("/msr"), "(");
    let mut client = HttpActuatorClient::new();
    let error = client.read(&actuator).unwrap_err();
    assert!(format!("{error:#}").contains("invalid HttpActuator regex"));
    server.finish();

    let actuator = ReferenceActuator::from_xml(
        r#"<actuator class="HttpActuator" id="H"><regex>x</regex></actuator>"#,
    )
    .unwrap();
    let mut client = HttpActuatorClient::new();
    let error = client.read(&actuator).unwrap_err();
    assert!(format!("{error:#}").contains("requires read-url"));
}

#[test]
fn thermistor_actuator_linearizes_temperature_readings() {
    let actuator = ReferenceActuator::from_xml(
        r#"<actuator class="org.openpnp.machine.reference.actuator.ThermistorToLinearSensorActuator" id="T"/>"#,
    )
    .unwrap();
    let expected = 3.1518624641833832;
    assert!((thermistor_linearize(&actuator, 25.0) - expected).abs() < 1e-12);
    assert!((thermistor_linearize(&actuator, 100.0) - 1.900893498681852).abs() < 1e-12);
    assert!((thermistor_linearize(&actuator, -20.0) - 3.2842885090845657).abs() < 1e-12);
    let value: f64 = read_thermistor(&actuator, || Ok("25.0".to_owned()))
        .unwrap()
        .parse()
        .unwrap();
    assert!((value - expected).abs() < 1e-12);

    let scaled = ReferenceActuator::from_xml(
        r#"<actuator class="ThermistorToLinearSensorActuator" id="T2" scale="2.0" offset="-0.5"/>"#,
    )
    .unwrap();
    let plain = thermistor_linearize(&actuator, 25.0);
    assert!((thermistor_linearize(&scaled, 25.0) - (plain * 2.0 - 0.5)).abs() < 1e-12);

    let error = read_thermistor(&actuator, || Ok("warm".to_owned())).unwrap_err();
    assert!(format!("{error:#}").contains("not a number"));
    let error = read_thermistor(
        &ReferenceActuator::from_xml(r#"<actuator class="ReferenceActuator" id="R"/>"#).unwrap(),
        || Ok("25".to_owned()),
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("not a ThermistorToLinearSensorActuator"));
}

#[test]
fn script_actuator_requires_unported_java_scripting() {
    let actuator = ReferenceActuator::from_xml(
        r#"<actuator class="org.openpnp.machine.reference.ScriptActuator" id="S">
            <script-name>light.js</script-name>
        </actuator>"#,
    )
    .unwrap();
    let error = require_script_support(&actuator).unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("Java scripting engine"), "{message}");
    assert!(message.contains("light.js"), "{message}");
}

#[test]
fn actuator_profiles_resolve_named_and_default_profiles() {
    let owner = ReferenceActuator::from_xml(
        r#"<actuator class="org.openpnp.machine.reference.ReferenceActuator" id="P" name="Profile" value-type="Profile">
            <actuator-profiles actuator1-id="A1" actuator2-id="A2" actuator3-id="A3">
              <profiles>
                <profile name="Bright" default-on="true">
                  <value1 class="java.lang.Boolean">true</value1>
                  <value2 class="java.lang.Double">2.5</value2>
                  <value3 class="java.lang.String">white</value3>
                </profile>
                <profile name="Dim" default-off="true">
                  <value1 class="java.lang.Boolean">false</value1>
                  <value2 class="java.lang.String">dim</value2>
                </profile>
              </profiles>
            </actuator-profiles>
          </actuator>"#,
    )
    .unwrap();
    let bool_target = ReferenceActuator::from_xml(
        r#"<actuator class="ReferenceActuator" id="A1" value-type="Boolean" default-on-string="on" default-off-string="off"/>"#,
    )
    .unwrap();
    let double_target = ReferenceActuator::from_xml(
        r#"<actuator class="ReferenceActuator" id="A2" value-type="Double" default-on-double="7.0" default-off-double="-1.0"/>"#,
    )
    .unwrap();
    let string_target = ReferenceActuator::from_xml(
        r#"<actuator class="ReferenceActuator" id="A3" value-type="String" default-on-string="on" default-off-string="off"/>"#,
    )
    .unwrap();
    let linked = [&bool_target, &double_target, &string_target];
    let profiles = owner.actuator_profiles.as_ref().unwrap();

    let (name, actions) =
        resolve_actuator_profile(profiles, Some("Bright"), None, &linked).unwrap();
    assert_eq!(name, "Bright");
    assert_eq!(
        actions,
        [
            openpnp::routes::actuator_runtime::ProfileActuation {
                actuator_id: "A1".into(),
                value: ProfileValue::Boolean(true),
            },
            openpnp::routes::actuator_runtime::ProfileActuation {
                actuator_id: "A2".into(),
                value: ProfileValue::Double(2.5),
            },
            openpnp::routes::actuator_runtime::ProfileActuation {
                actuator_id: "A3".into(),
                value: ProfileValue::String("white".into()),
            },
        ]
    );
    let (name, actions) = resolve_actuator_profile(profiles, None, Some(true), &linked).unwrap();
    assert_eq!(name, "Bright");
    assert_eq!(actions.len(), 3);
    let (name, actions) = resolve_actuator_profile(profiles, None, Some(false), &linked).unwrap();
    assert_eq!(name, "Dim");
    assert_eq!(actions.len(), 2);
    assert_eq!(actions[0].value, ProfileValue::Boolean(false));
    // A numeric-looking String value is converted to the target type's
    // tolerant default (dim -> default off double).
    assert_eq!(actions[1].value, ProfileValue::Double(-1.0));

    let error = resolve_actuator_profile(profiles, Some("Missing"), None, &linked).unwrap_err();
    assert!(format!("{error:#}").contains("profile Missing not found"));
    let (_, no_linked) = resolve_actuator_profile(profiles, None, Some(true), &[]).unwrap();
    assert!(no_linked.is_empty());
    let error = resolve_actuator_profile(profiles, None, None, &linked).unwrap_err();
    assert!(format!("{error:#}").contains("required"));

    assert_eq!(bool_target.value_type, ActuatorValueType::Boolean);
    let numeric_bool = typed_profile_value(
        &bool_target,
        &ActuatorProfileValue {
            class_name: Some("java.lang.Double".into()),
            value: "1.0".into(),
        },
    );
    assert_eq!(numeric_bool, ProfileValue::Boolean(true));
    let boolean_double = typed_profile_value(
        &double_target,
        &ActuatorProfileValue {
            class_name: Some("java.lang.Boolean".into()),
            value: "true".into(),
        },
    );
    assert_eq!(boolean_double, ProfileValue::Double(7.0));
    let boolean_string = typed_profile_value(
        &string_target,
        &ActuatorProfileValue {
            class_name: Some("java.lang.Boolean".into()),
            value: "false".into(),
        },
    );
    assert_eq!(boolean_string, ProfileValue::String("off".into()));
}

fn interlock_actuator(monitor_attrs: &str, monitor_body: &str) -> ReferenceActuator {
    ReferenceActuator::from_xml(&format!(
        r#"<actuator class="ReferenceActuator" id="I" name="Guard" value-type="Boolean">
            <interlock-monitor {monitor_attrs}>{monitor_body}</interlock-monitor>
          </actuator>"#
    ))
    .unwrap()
}

#[test]
fn interlock_monitor_confirms_range_and_pattern() {
    let actuator = interlock_actuator(
        r#"interlock-type="ConfirmInRangeBeforeAxesMove" confirmation-good-min="1" confirmation-good-max="5" conditional-speed-min="0" conditional-speed-max="1""#,
        "",
    );
    let monitor = actuator.interlock_monitor.as_ref().unwrap();
    let mut last = None;
    let mut inside = || -> anyhow::Result<String> { Ok("3".to_owned()) };
    let result = evaluate_interlock(
        monitor,
        "Guard",
        true,
        true,
        1.0,
        None,
        &mut last,
        false,
        false,
        &mut inside,
    )
    .unwrap();
    assert_eq!(result, None);

    let mut low = || -> anyhow::Result<String> { Ok("0.5".to_owned()) };
    let error = evaluate_interlock(
        monitor, "Guard", true, true, 1.0, None, &mut last, false, false, &mut low,
    )
    .unwrap_err();
    assert!(
        format!("{error:#}").contains("below good range"),
        "{error:#}"
    );

    let mut high = || -> anyhow::Result<String> { Ok("6".to_owned()) };
    let error = evaluate_interlock(
        monitor, "Guard", true, true, 1.0, None, &mut last, false, false, &mut high,
    )
    .unwrap_err();
    assert!(
        format!("{error:#}").contains("above good range"),
        "{error:#}"
    );

    // After-move confirmation does not read before the move and is skipped
    // when no interlock axis moved or the speed is outside the range.
    let after = interlock_actuator(
        r#"interlock-type="ConfirmInRangeAfterAxesMove" confirmation-good-min="1" confirmation-good-max="5""#,
        "",
    );
    let monitor = after.interlock_monitor.as_ref().unwrap();
    let mut never =
        || -> anyhow::Result<String> { panic!("confirmation must not be read before the move") };
    let result = evaluate_interlock(
        monitor, "Guard", true, true, 1.0, None, &mut last, false, false, &mut never,
    )
    .unwrap();
    assert_eq!(result, None);
    let result = evaluate_interlock(
        monitor, "Guard", false, false, 1.0, None, &mut last, false, false, &mut never,
    )
    .unwrap();
    assert_eq!(result, None);
    let result = evaluate_interlock(
        monitor, "Guard", true, false, 2.0, None, &mut last, false, false, &mut never,
    )
    .unwrap();
    assert_eq!(result, None);

    let match_actuator = interlock_actuator(
        r#"interlock-type="ConfirmMatchAfterAxesMove" confirmation-by-regex="true" conditional-actuator-id="COND" conditional-actuator-state="SwitchedOn""#,
        "<confirmation-pattern>OK.*</confirmation-pattern>",
    );
    let monitor = match_actuator.interlock_monitor.as_ref().unwrap();
    let mut last = Some(true);
    let mut ok = || -> anyhow::Result<String> { Ok("OK ready".to_owned()) };
    let result = evaluate_interlock(
        monitor,
        "Guard",
        true,
        false,
        0.5,
        Some(true),
        &mut last,
        false,
        false,
        &mut ok,
    )
    .unwrap();
    assert_eq!(result, None);
    assert_eq!(last, Some(true));
    let mut bad = || -> anyhow::Result<String> { Ok("BAD".to_owned()) };
    let error = evaluate_interlock(
        monitor,
        "Guard",
        true,
        false,
        0.5,
        Some(true),
        &mut last,
        false,
        false,
        &mut bad,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("does not match"), "{error:#}");
    assert_eq!(last, None);
}

#[test]
fn interlock_monitor_signals_axes_and_masks_conditional_actuator() {
    let moving = interlock_actuator(
        r#"interlock-type="SignalAxesMoving" conditional-speed-min="0.25" conditional-speed-max="0.75""#,
        "",
    );
    let monitor = moving.interlock_monitor.as_ref().unwrap();
    let mut last = None;
    let mut never = || -> anyhow::Result<String> { panic!("no read expected") };
    assert_eq!(
        evaluate_interlock(
            monitor, "Guard", true, true, 0.5, None, &mut last, false, false, &mut never
        )
        .unwrap(),
        Some(true)
    );
    assert_eq!(
        evaluate_interlock(
            monitor, "Guard", true, false, 0.5, None, &mut last, false, false, &mut never
        )
        .unwrap(),
        Some(false)
    );
    assert_eq!(
        evaluate_interlock(
            monitor, "Guard", true, true, 0.1, None, &mut last, false, false, &mut never
        )
        .unwrap(),
        None
    );
    assert_eq!(
        evaluate_interlock(
            monitor, "Guard", false, true, 0.5, None, &mut last, false, false, &mut never
        )
        .unwrap(),
        None
    );

    let standing = interlock_actuator(
        r#"interlock-type="SignalAxesStandingStill" conditional-speed-min="0" conditional-speed-max="1""#,
        "",
    );
    let monitor = standing.interlock_monitor.as_ref().unwrap();
    assert_eq!(
        evaluate_interlock(
            monitor, "Guard", true, true, 1.0, None, &mut last, false, false, &mut never
        )
        .unwrap(),
        Some(false)
    );
    assert_eq!(
        evaluate_interlock(
            monitor, "Guard", true, false, 1.0, None, &mut last, false, false, &mut never
        )
        .unwrap(),
        Some(true)
    );

    let inside = interlock_actuator(
        r#"interlock-type="SignalAxesInsideSafeZone" conditional-speed-min="0" conditional-speed-max="1""#,
        "",
    );
    let monitor = inside.interlock_monitor.as_ref().unwrap();
    assert_eq!(
        evaluate_interlock(
            monitor, "Guard", true, true, 1.0, None, &mut last, true, false, &mut never
        )
        .unwrap(),
        Some(true)
    );
    assert_eq!(
        evaluate_interlock(
            monitor, "Guard", true, true, 1.0, None, &mut last, false, false, &mut never
        )
        .unwrap(),
        None
    );
    assert_eq!(
        evaluate_interlock(
            monitor, "Guard", true, false, 1.0, None, &mut last, false, false, &mut never
        )
        .unwrap(),
        Some(false)
    );
    let outside = interlock_actuator(
        r#"interlock-type="SignalAxesOutsideSafeZone" conditional-speed-min="0" conditional-speed-max="1""#,
        "",
    );
    let monitor = outside.interlock_monitor.as_ref().unwrap();
    assert_eq!(
        evaluate_interlock(
            monitor, "Guard", true, true, 1.0, None, &mut last, false, false, &mut never
        )
        .unwrap(),
        None
    );
    assert_eq!(
        evaluate_interlock(
            monitor, "Guard", true, false, 1.0, None, &mut last, false, false, &mut never
        )
        .unwrap(),
        Some(true)
    );

    let parked = interlock_actuator(
        r#"interlock-type="SignalAxesParked" conditional-speed-min="0" conditional-speed-max="1""#,
        "",
    );
    let monitor = parked.interlock_monitor.as_ref().unwrap();
    assert_eq!(
        evaluate_interlock(
            monitor, "Guard", true, true, 1.0, None, &mut last, false, true, &mut never
        )
        .unwrap(),
        None
    );
    assert_eq!(
        evaluate_interlock(
            monitor, "Guard", true, false, 1.0, None, &mut last, false, true, &mut never
        )
        .unwrap(),
        Some(true)
    );
    assert_eq!(
        evaluate_interlock(
            monitor, "Guard", true, true, 1.0, None, &mut last, false, false, &mut never
        )
        .unwrap(),
        Some(false)
    );

    let conditional = interlock_actuator(
        r#"interlock-type="SignalAxesMoving" conditional-speed-min="0" conditional-speed-max="1" conditional-actuator-id="COND" conditional-actuator-state="SwitchedJustOn""#,
        "",
    );
    let monitor = conditional.interlock_monitor.as_ref().unwrap();
    let mut last = None;
    assert_eq!(
        monitor.conditional_actuator_state,
        ActuatorState::SwitchedJustOn
    );
    assert!(monitor.conditional_actuator_state.just_changed());
    assert_eq!(
        evaluate_interlock(
            monitor,
            "Guard",
            true,
            true,
            1.0,
            Some(true),
            &mut last,
            false,
            false,
            &mut never
        )
        .unwrap(),
        Some(true)
    );
    assert_eq!(last, Some(true));
    // Unchanged conditional actuator masks a just-changed interlock.
    assert_eq!(
        evaluate_interlock(
            monitor,
            "Guard",
            true,
            true,
            1.0,
            Some(true),
            &mut last,
            false,
            false,
            &mut never
        )
        .unwrap(),
        None
    );
    // A known-state condition masks on a mismatching conditional actuator.
    let known = interlock_actuator(
        r#"interlock-type="SignalAxesMoving" conditional-speed-min="0" conditional-speed-max="1" conditional-actuator-id="COND" conditional-actuator-state="SwitchedOn""#,
        "",
    );
    let monitor = known.interlock_monitor.as_ref().unwrap();
    let mut last = None;
    assert_eq!(
        evaluate_interlock(
            monitor,
            "Guard",
            true,
            true,
            1.0,
            Some(false),
            &mut last,
            false,
            false,
            &mut never
        )
        .unwrap(),
        None
    );
    assert_eq!(
        evaluate_interlock(
            monitor, "Guard", true, true, 1.0, None, &mut last, false, false, &mut never
        )
        .unwrap(),
        None
    );
    assert_eq!(
        monitor.interlock_type,
        Some(ActuatorInterlockType::SignalAxesMoving)
    );
}

#[test]
fn signalers_emit_actuator_changes_and_sounds_for_job_states() {
    let source = r#"<openpnp-machine><machine><signalers>
        <signaler class="org.openpnp.machine.reference.signaler.ActuatorSignaler" id="SIG1" name="Lamp" actuator-id="A1" job-state="FINISHED"/>
        <signaler class="org.openpnp.machine.reference.signaler.ActuatorSignaler" id="SIG2" name="Alarm" actuator-id="A2" job-state="ERROR"/>
        <signaler class="org.openpnp.machine.reference.signaler.SoundSignaler" id="SIG3" name="Sound" enable-error-sound="true" enable-finished-sound="true"/>
        <signaler class="org.example.OtherSignaler" id="SIG4"/>
      </signalers></machine></openpnp-machine>"#;
    let signalers = parse_signalers_xml(source).unwrap();
    assert_eq!(signalers.len(), 4);

    let mut known = HashMap::new();
    let finished = signaler_actions(&signalers, JobProcessorState::Finished, &mut known);
    assert_eq!(
        finished,
        [("A1".to_owned(), true), ("A2".to_owned(), false)]
    );
    // Repeating the same state does not actuate unchanged outputs again.
    assert!(signaler_actions(&signalers, JobProcessorState::Finished, &mut known).is_empty());
    let running = signaler_actions(&signalers, JobProcessorState::Running, &mut known);
    assert_eq!(running, [("A1".to_owned(), false)]);
    let error = signaler_actions(&signalers, JobProcessorState::Error, &mut known);
    assert_eq!(error, [("A2".to_owned(), true)]);

    assert_eq!(
        signaler_sounds(&signalers, JobProcessorState::Finished),
        ["sounds/success.wav"]
    );
    assert_eq!(
        signaler_sounds(&signalers, JobProcessorState::Error),
        ["sounds/error.wav"]
    );
    assert!(signaler_sounds(&signalers, JobProcessorState::Running).is_empty());
    assert!(signaler_sounds(&signalers, JobProcessorState::Stopped).is_empty());

    let directory = tempfile::tempdir().unwrap();
    let bundled = resolve_sound_path(directory.path(), "sounds/error.wav").unwrap();
    assert!(bundled.ends_with("src/main/resources/sounds/error.wav"));
    fs::create_dir_all(directory.path().join("sounds")).unwrap();
    fs::write(directory.path().join("sounds/success.wav"), b"wav").unwrap();
    let override_path = resolve_sound_path(directory.path(), "sounds/success.wav").unwrap();
    assert_eq!(override_path, directory.path().join("sounds/success.wav"));
    assert!(resolve_sound_path(directory.path(), "sounds/missing.wav").is_none());
}
