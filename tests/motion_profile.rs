//! Rust replacement for `AdvancedMotionTest.java` and compatibility tests for
//! the saved `<motion-planner>` configuration.

use openpnp::model::DriverMotionControlType;
use openpnp::motion_profile::{
    ErrorState, MotionPath, MotionPlannerConfig, MotionPlannerKind, MotionProfile, ProfileOption,
    legacy_planner_class_names, path_profile_errors, solve_path, validate_path,
};

#[allow(clippy::too_many_arguments)]
fn profile(
    s0: f64,
    s1: f64,
    v0: f64,
    v1: f64,
    a0: f64,
    a1: f64,
    t_min: f64,
    options: u32,
) -> MotionProfile {
    MotionProfile::new(
        s0,
        s1,
        v0,
        v1,
        a0,
        a1,
        0.0,
        1000.0,
        700.0,
        2000.0,
        2000.0,
        15000.0,
        t_min,
        f64::INFINITY,
        options,
    )
}

fn test_profile_case(
    message: &str,
    profile: &mut MotionProfile,
    expected_error: Option<ErrorState>,
) -> Option<ErrorState> {
    profile.solve();
    let error = profile.check_validity();
    if let Some(error) = error {
        assert_eq!(
            Some(error),
            expected_error,
            "{message} has error {error:?}, expected {expected_error:?}; profile: {profile:?}"
        );
    }
    error
}

fn test_profile(message: &str, profile: &mut MotionProfile, expected_error: Option<ErrorState>) {
    let reverse = MotionProfile::new(
        profile.location(7),
        profile.location(0),
        -profile.velocity(7),
        -profile.velocity(0),
        profile.acceleration(7),
        profile.acceleration(0),
        profile.location_min(),
        profile.location_max(),
        profile.velocity_max(),
        profile.entry_acceleration_max(),
        profile.exit_acceleration_max(),
        profile.jerk_max(),
        profile.time_min(),
        profile.time_max(),
        profile.options(),
    );
    let constant_acceleration = MotionProfile::new(
        profile.location(0),
        profile.location(7),
        profile.velocity(0),
        profile.velocity(7),
        0.0,
        0.0,
        profile.location_min(),
        profile.location_max(),
        profile.velocity_max(),
        profile.entry_acceleration_max(),
        profile.exit_acceleration_max(),
        0.0,
        profile.time_min(),
        profile.time_max(),
        profile.options(),
    );
    let simple_s_curve = MotionProfile::new(
        profile.location(0),
        profile.location(7),
        profile.velocity(0),
        profile.velocity(7),
        0.0,
        0.0,
        profile.location_min(),
        profile.location_max(),
        profile.velocity_max(),
        profile.entry_acceleration_max(),
        profile.exit_acceleration_max(),
        profile.jerk_max(),
        profile.time_min(),
        profile.time_max(),
        profile.options() | ProfileOption::SimplifiedSCurve.flag(),
    );

    let primary = test_profile_case(message, profile, expected_error);
    if let Some(expected) = expected_error {
        assert_eq!(primary, Some(expected), "{message}: primary error");
    }
    test_profile_case(
        &format!("{message} (reverse)"),
        &mut reverse.clone(),
        expected_error,
    );
    test_profile_case(
        &format!("{message} (constant acceleration)"),
        &mut constant_acceleration.clone(),
        expected_error,
    );
    test_profile_case(
        &format!("{message} (simplified S-Curve)"),
        &mut simple_s_curve.clone(),
        expected_error,
    );
}

#[test]
fn motion_profiles_match_java_reference_cases() {
    let mut p = profile(0.0, 600.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0);
    test_profile("Long move from/to still-stand", &mut p, None);

    let mut p = profile(0.0, 200.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0);
    test_profile("Short move from/to still-stand", &mut p, None);

    let mut p = MotionProfile::new(
        0.0,
        200.0,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        1000.0,
        100.0,
        2000.0,
        2000.0,
        15000.0,
        0.0,
        f64::INFINITY,
        0,
    );
    test_profile("Low feed-rate from/to still-stand", &mut p, None);

    let mut p = profile(0.0, 10.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0);
    test_profile("Tiny move from/to still-stand", &mut p, None);

    let mut p = profile(0.0, 0.0001, 0.0, 0.0, 0.0, 0.0, 0.0, 0);
    test_profile("Micro move from/to still-stand", &mut p, None);

    let mut p = profile(
        0.0,
        100.0,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        ProfileOption::UnconstrainedExit.flag(),
    );
    test_profile("Short move with unconstrained exit", &mut p, None);

    let mut p = profile(
        0.0,
        100.0,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        ProfileOption::UnconstrainedEntry.flag(),
    );
    test_profile("Short move with unconstrained entry", &mut p, None);

    let mut p = profile(
        0.0,
        10.0,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        ProfileOption::UnconstrainedExit.flag(),
    );
    test_profile("Tiny move with unconstrained exit", &mut p, None);

    let mut p = profile(
        0.0,
        10.0,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        ProfileOption::UnconstrainedEntry.flag(),
    );
    test_profile("Tiny move with unconstrained entry", &mut p, None);

    let mut p = profile(0.0, 100.0, 700.0, 700.0, 0.0, 0.0, 0.0, 0);
    test_profile("Move with max entry/exit velocity", &mut p, None);

    let mut p = profile(0.0, 100.0, 200.0, 200.0, 0.0, 0.0, 0.0, 0);
    test_profile("Move with lower entry/exit velocity", &mut p, None);

    let mut p = profile(0.0, 400.0, 500.0, 300.0, 0.0, 0.0, 2.0, 0);
    test_profile("Move with entry/exit velocity and min time", &mut p, None);

    let mut p = profile(0.0, 400.0, 700.0, -700.0, 2000.0, 2000.0, 0.0, 0);
    test_profile(
        "Move with entry/exit velocity/acceleration",
        &mut p,
        Some(ErrorState::MaxVelocityViolated),
    );

    let mut p = profile(100.0, 110.0, 200.0, 200.0, 2000.0, 2000.0, 0.0, 0);
    test_profile(
        "Problem move with entry/exit velocity/acceleration",
        &mut p,
        None,
    );

    let mut p = profile(
        100.0,
        110.0,
        200.0,
        200.0,
        2000.0,
        2000.0,
        p.time() + 0.1,
        0,
    );
    test_profile(
        "Problem move with entry/exit velocity/acceleration and min-time",
        &mut p,
        None,
    );

    let mut p = profile(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0);
    test_profile("Still-stand", &mut p, None);

    let mut p = profile(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 4.0, 0);
    test_profile("Still-stand with min-time", &mut p, None);

    let mut p = profile(0.0, 0.0, 700.0, 700.0, 2000.0, 2000.0, 0.0, 0);
    test_profile(
        "Zero displacement move with entry/exit velocity/acceleration",
        &mut p,
        None,
    );

    let mut p = profile(0.0, 0.0, 700.0, -700.0, 2000.0, 2000.0, 0.0, 0);
    test_profile("Overshoot", &mut p, None);

    let mut p = profile(0.0, 0.0, 700.0, -700.0, 2000.0, 2000.0, p.time() + 0.01, 0);
    test_profile("Overshoot slightly prolonged", &mut p, None);

    let mut p = profile(0.0, 0.0, 200.0, -200.0, 2000.0, 2000.0, 4.0, 0);
    test_profile("Z axis safe Z with min time", &mut p, None);

    let mut p = MotionProfile::new(
        0.0,
        0.0,
        200.0,
        -100.0,
        1000.0,
        1750.0,
        0.0,
        1000.0,
        700.0,
        2000.0,
        2000.0,
        15000.0,
        4.0,
        f64::INFINITY,
        0,
    );
    test_profile("Asymmetric safe Z with min time", &mut p, None);

    let mut p = MotionProfile::new(
        0.0,
        0.0,
        200.0,
        -50.0,
        1000.0,
        500.0,
        0.0,
        1000.0,
        700.0,
        2000.0,
        2000.0,
        15000.0,
        4.0,
        f64::INFINITY,
        0,
    );
    test_profile("More asymmetric safe Z with min time", &mut p, None);

    let mut p = profile(0.0, 0.0, 500.0, 500.0, 0.0, 0.0, 4.0, 0);
    test_profile(
        "Twisted curve (min-time)",
        &mut p,
        Some(ErrorState::MinLocationViolated),
    );

    let mut p = profile(0.0, 10.0, 500.0, 500.0, 0.0, 0.0, 4.0, 0);
    test_profile(
        "Twisted curve (min-time) with delta",
        &mut p,
        Some(ErrorState::MinLocationViolated),
    );

    let mut p = profile(0.0, 400.0, 0.0, -20.0, 0.0, -100.0, 4.0, 0);
    test_profile("Complex move with min-time", &mut p, None);

    let mut p2 = MotionProfile::new(
        0.0,
        400.0,
        0.0,
        -20.0,
        0.0,
        -100.0,
        0.0,
        1000.0,
        p.profile_velocity(DriverMotionControlType::Full3rdOrderControl),
        p.profile_acceleration(DriverMotionControlType::Full3rdOrderControl),
        p.profile_acceleration(DriverMotionControlType::Full3rdOrderControl),
        p.profile_jerk(DriverMotionControlType::Full3rdOrderControl),
        0.0,
        f64::INFINITY,
        0,
    );
    test_profile("recheck solution", &mut p2, None);
}

const SAFE_Z: f64 = -7.0;

struct PlannerPath {
    path: Vec<Vec<MotionProfile>>,
    jerk: f64,
    s_curves: bool,
    x0: Option<f64>,
    y0: Option<f64>,
    z0: Option<f64>,
}

impl PlannerPath {
    fn new(jerk: f64, s_curves: bool) -> Self {
        Self {
            path: Vec::new(),
            jerk,
            s_curves,
            x0: None,
            y0: None,
            z0: None,
        }
    }

    fn add(&mut self, profiles: Vec<MotionProfile>) {
        self.path.push(profiles);
    }

    fn move_to(&mut self, x: f64, y: f64, z: f64, nozzle: i32) {
        if let (Some(x0), Some(y0), Some(z0)) = (self.x0, self.y0, self.z0) {
            let mut options = if self.s_curves {
                ProfileOption::SimplifiedSCurve.flag()
            } else {
                0
            };
            let in_safe_zone = (SAFE_Z..=-SAFE_Z).contains(&z0) && (SAFE_Z..=-SAFE_Z).contains(&z);
            let (mut z_min, mut z_max) = if nozzle == 1 {
                (-20.0, 5.0)
            } else {
                (-5.0, 20.0)
            };
            if in_safe_zone && nozzle != 0 {
                z_min = SAFE_Z;
                z_max = -SAFE_Z;
                options |= ProfileOption::SynchronizeStraighten.flag()
                    | ProfileOption::SynchronizeEarlyBird.flag()
                    | ProfileOption::SynchronizeLastMinute.flag();
            } else {
                options |= ProfileOption::Coordinated.flag();
            }
            let profiles = vec![
                MotionProfile::new(
                    x0,
                    x,
                    0.0,
                    0.0,
                    0.0,
                    0.0,
                    0.0,
                    1000.0,
                    700.0,
                    2000.0,
                    2000.0,
                    self.jerk,
                    0.0,
                    f64::INFINITY,
                    options,
                ),
                MotionProfile::new(
                    y0,
                    y,
                    0.0,
                    0.0,
                    0.0,
                    0.0,
                    0.0,
                    500.0,
                    700.0,
                    1000.0,
                    1000.0,
                    self.jerk,
                    0.0,
                    f64::INFINITY,
                    options,
                ),
                MotionProfile::new(
                    z0,
                    z,
                    0.0,
                    0.0,
                    0.0,
                    0.0,
                    z_min,
                    z_max,
                    700.0,
                    2000.0,
                    2000.0,
                    self.jerk,
                    0.0,
                    f64::INFINITY,
                    options,
                ),
            ];
            let mut profiles = profiles;
            let unit_vector = MotionProfile::get_unit_vector(&profiles);
            let lead_axis = MotionProfile::get_lead_axis_index(&unit_vector);
            profiles[lead_axis].solve();
            MotionProfile::coordinate_profiles(&mut profiles);
            self.add(profiles);
        }
        self.x0 = Some(x);
        self.y0 = Some(y);
        self.z0 = Some(z);
    }

    fn overall_time(&self) -> f64 {
        self.path.iter().map(|profiles| profiles[0].time()).sum()
    }
}

impl MotionPath for PlannerPath {
    fn size(&self) -> usize {
        self.path.len()
    }

    fn profiles(&self, index: usize) -> &[MotionProfile] {
        &self.path[index]
    }

    fn profiles_mut(&mut self, index: usize) -> &mut [MotionProfile] {
        &mut self.path[index]
    }
}

fn add_test_moves(path: &mut PlannerPath) {
    let za = -15.0;
    let zb = -13.0;
    // pick & place, one nozzle, symmetric
    path.move_to(0.0, 0.0, SAFE_Z, 1);
    path.move_to(0.0, 0.0, za, 1);
    path.move_to(0.0, 0.0, SAFE_Z, 1);
    path.move_to(100.0, 0.0, SAFE_Z, 1);
    path.move_to(100.0, 0.0, za, 1);
    path.move_to(100.0, 0.0, SAFE_Z, 1);
    path.move_to(120.0, 0.0, SAFE_Z, 1);
    path.move_to(120.0, 0.0, za, 1);
    path.move_to(120.0, 0.0, SAFE_Z, 1);
    path.move_to(124.0, 0.0, SAFE_Z, 1);
    path.move_to(124.0, 0.0, za, 1);
    path.move_to(124.0, 0.0, SAFE_Z, 1);
    path.move_to(125.0, 0.0, SAFE_Z, 1);
    path.move_to(125.0, 0.0, za, 1);
    path.move_to(125.0, 0.0, SAFE_Z, 1);

    // pick & place, one nozzle, asymmetric
    path.move_to(0.0, 50.0, SAFE_Z, 1);
    path.move_to(0.0, 50.0, zb, 1);
    path.move_to(0.0, 50.0, SAFE_Z, 1);
    path.move_to(100.0, 50.0, SAFE_Z, 1);
    path.move_to(100.0, 50.0, za, 1);
    path.move_to(100.0, 50.0, SAFE_Z, 1);
    path.move_to(120.0, 50.0, SAFE_Z, 1);
    path.move_to(120.0, 50.0, zb, 1);
    path.move_to(120.0, 50.0, SAFE_Z, 1);
    path.move_to(124.0, 50.0, SAFE_Z, 1);
    path.move_to(124.0, 50.0, za, 1);
    path.move_to(124.0, 50.0, SAFE_Z, 1);
    path.move_to(125.0, 50.0, SAFE_Z, 1);
    path.move_to(125.0, 50.0, zb, 1);
    path.move_to(125.0, 50.0, SAFE_Z, 1);

    // pick & place, dual nozzle, symmetric
    path.move_to(0.0, 100.0, SAFE_Z, 1);
    path.move_to(0.0, 100.0, za, 1);
    path.move_to(0.0, 100.0, SAFE_Z, 1);
    path.move_to(100.0, 100.0, -SAFE_Z, 2);
    path.move_to(100.0, 100.0, 15.0, 2);
    path.move_to(100.0, 100.0, -SAFE_Z, 2);
    path.move_to(120.0, 100.0, SAFE_Z, 1);
    path.move_to(120.0, 100.0, za, 1);
    path.move_to(120.0, 100.0, SAFE_Z, 1);
    path.move_to(124.0, 100.0, -SAFE_Z, 2);
    path.move_to(124.0, 100.0, 15.0, 2);
    path.move_to(124.0, 100.0, -SAFE_Z, 2);
    path.move_to(125.0, 100.0, SAFE_Z, 1);
    path.move_to(125.0, 100.0, za, 1);
    path.move_to(125.0, 100.0, SAFE_Z, 1);

    // pick & place, dual nozzle, asymmetric
    path.move_to(0.0, 150.0, SAFE_Z, 1);
    path.move_to(0.0, 150.0, za, 1);
    path.move_to(0.0, 150.0, SAFE_Z, 1);
    path.move_to(100.0, 150.0, -SAFE_Z, 2);
    path.move_to(100.0, 150.0, 15.0, 2);
    path.move_to(100.0, 150.0, -SAFE_Z, 2);
    path.move_to(120.0, 150.0, SAFE_Z, 1);
    path.move_to(120.0, 150.0, zb, 1);
    path.move_to(120.0, 150.0, SAFE_Z, 1);
    path.move_to(124.0, 150.0, -SAFE_Z, 2);
    path.move_to(124.0, 150.0, 15.0, 2);
    path.move_to(124.0, 150.0, -SAFE_Z, 2);
    path.move_to(125.0, 150.0, SAFE_Z, 1);
    path.move_to(125.0, 150.0, zb, 1);
    path.move_to(125.0, 150.0, SAFE_Z, 1);

    // move to push/pull feeder
    path.move_to(200.0, 50.0, SAFE_Z, 1);
    path.move_to(220.0, 50.0, SAFE_Z - 5.0, 1);
    path.move_to(220.0, 50.0, SAFE_Z, 1);
    path.move_to(200.0, 80.0, SAFE_Z, 1);
    path.move_to(190.0, 100.0, SAFE_Z, 1);
    path.move_to(190.0, 120.0, SAFE_Z, 1);
    path.move_to(300.0, 120.0, za, 1);
    path.move_to(300.0, 150.0, za, 1);
    path.move_to(280.0, 150.0, za, 1);
    path.move_to(279.0, 150.0, za, 1);
    path.move_to(275.0, 150.0, za, 1);
    path.move_to(275.0, 150.0, SAFE_Z, 1);
}

#[test]
fn motion_paths_match_java_optimizer_scenarios() {
    for (jerk, s_curves) in [
        (90000.0, false),
        (90000.0, true),
        (30000.0, false),
        (30000.0, true),
        (0.0, false),
        (0.0, true),
    ] {
        let mut path = PlannerPath::new(jerk, s_curves);
        add_test_moves(&mut path);
        let unoptimized = path.overall_time();
        solve_path(&mut path).unwrap();
        let title = format!("jerk {jerk} mm/s^3, simplified S-curves {}", s_curves);
        validate_path(&path, &title).unwrap();
        let errors = path_profile_errors(&path);
        assert!(errors.is_empty(), "{title}: profile errors {errors:?}");
        let optimized = path.overall_time();
        assert!(
            optimized.is_finite() && optimized > 0.0,
            "{title}: invalid overall time {optimized} (unoptimized {unoptimized})"
        );
        for (index, profiles) in path.path.iter().enumerate() {
            assert_eq!(profiles.len(), 3, "{title}: move {index}");
            let unit = MotionProfile::get_unit_vector(profiles);
            let norm = unit.iter().map(|value| value * value).sum::<f64>().sqrt();
            if norm > 0.0 {
                assert!(
                    (norm - 1.0).abs() < 1e-9,
                    "{title}: unit vector move {index}"
                );
            }
        }
    }
}

#[test]
fn coordinates_profiles_to_the_leading_axis() {
    let mut profiles = vec![
        profile(0.0, 100.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0),
        profile(0.0, 50.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0),
        profile(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0),
    ];
    profiles[0].solve();
    MotionProfile::coordinate_profiles(&mut profiles);
    assert!(profiles[0].is_solved());
    assert!(profiles[1].is_solved());
    assert!(profiles[2].is_solved());
    assert!((profiles[0].time() - profiles[1].time()).abs() < 1e-9);
    assert!((profiles[1].location(7) - 50.0).abs() < 1e-9);
    assert!(profiles[1].velocity(4) > 0.0);
    assert_eq!(profiles[2].location(4), 0.0);
    assert!((profiles[2].velocity(4)).abs() < 1e-12);
}

#[test]
fn planner_configuration_loads_advanced_planner_with_defaults_and_values() {
    let source = r#"<openpnp-machine>
      <machine class="org.openpnp.machine.reference.ReferenceMachine">
        <motion-planner class="org.openpnp.machine.reference.driver.ReferenceAdvancedMotionPlanner" maximum-plan-history="75.5" allow-continuous-motion="true" minimum-speed="0.2" to-mid-1-speed="0.8" start-location-enabled="true">
          <start-location units="Millimeters" x="1.0" y="2.0" z="3.0" rotation="4.0"/>
        </motion-planner>
      </machine>
    </openpnp-machine>"#;
    let config = MotionPlannerConfig::from_source(source).unwrap();
    assert!(config.is_advanced());
    assert_eq!(config.kind, MotionPlannerKind::Advanced);
    assert_eq!(config.maximum_plan_history, 75.5);
    assert!(config.allow_continuous_motion);
    assert!(!config.allow_uncoordinated);
    assert!(!config.diagnostics_enabled);
    assert!(config.interpolation_retiming);
    assert_eq!(config.minimum_speed, 0.2);
    assert!(config.show_approximation);
    assert_eq!(config.to_mid_1_speed, 0.8);
    assert_eq!(config.to_mid_2_speed, 1.0);
    assert_eq!(config.to_end_speed, 1.0);
    assert!(config.start_location_enabled);
    assert!(!config.mid_1_location_enabled);
    assert!(config.to_mid_1_safe_z);
    assert!(config.to_mid_2_safe_z);
    assert!(config.to_end_safe_z);
    assert_eq!(config.start_location.x, 1.0);
    assert_eq!(config.start_location.y, 2.0);
    assert_eq!(config.start_location.z, 3.0);
    assert_eq!(config.start_location.rotation, 4.0);
    assert_eq!(config.mid_location_1, Default::default());
    config.validate().unwrap();
    let summary = config.summary();
    assert!(summary.contains("ReferenceAdvancedMotionPlanner"));
    assert!(summary.contains("continuous motion on"));
    assert!(summary.contains("plan history 75.5 s"));
}

#[test]
fn planner_configuration_defaults_to_null_planner_and_tolerates_camel_case() {
    let missing = r#"<openpnp-machine><machine class="org.openpnp.machine.reference.ReferenceMachine"/></openpnp-machine>"#;
    let config = MotionPlannerConfig::from_source(missing).unwrap();
    assert!(config.is_null());
    assert_eq!(config.class_name, legacy_planner_class_names()[0]);
    assert_eq!(config.maximum_plan_history, 60.0);
    assert_eq!(config.minimum_speed, 0.05);
    assert_eq!(config.summary(), "NullMotionPlanner");

    let camel = r#"<openpnp-machine><machine class="org.openpnp.machine.reference.ReferenceMachine">
      <motion-planner class="org.openpnp.machine.reference.driver.ReferenceAdvancedMotionPlanner" maximumPlanHistory="30" allowUncoordinated="true" diagnosticsEnabled="true" interpolationRetiming="false" showApproximation="false" minimumSpeed="0.1" toMid1Speed="0.5" toMid2Speed="0.6" toEndSpeed="0.7" mid1LocationEnabled="true" mid2LocationEnabled="true" endLocationEnabled="true" toMid1SafeZ="false" toMid2SafeZ="false" toEndSafeZ="false">
        <midLocation1 units="Inches" x="0.5" y="0.25" z="0.125" rotation="10"/>
        <midLocation2 units="Millimeters" x="2" y="3" z="4" rotation="5"/>
        <endLocation units="Centimeters" x="1" y="2" z="3" rotation="6"/>
      </motion-planner>
    </machine></openpnp-machine>"#;
    let config = MotionPlannerConfig::from_source(camel).unwrap();
    assert!(config.is_advanced());
    assert_eq!(config.maximum_plan_history, 30.0);
    assert!(config.allow_uncoordinated);
    assert!(config.diagnostics_enabled);
    assert!(!config.interpolation_retiming);
    assert!(!config.show_approximation);
    assert_eq!(config.minimum_speed, 0.1);
    assert_eq!(config.to_mid_1_speed, 0.5);
    assert_eq!(config.to_mid_2_speed, 0.6);
    assert_eq!(config.to_end_speed, 0.7);
    assert!(config.mid_1_location_enabled);
    assert!(config.mid_2_location_enabled);
    assert!(config.end_location_enabled);
    assert!(!config.to_mid_1_safe_z);
    assert!(!config.to_mid_2_safe_z);
    assert!(!config.to_end_safe_z);
    assert_eq!(config.mid_location_1.x, 0.5);
    assert_eq!(
        config.mid_location_1.units,
        openpnp::model::LengthUnit::Inches
    );
    assert_eq!(config.mid_location_2.z, 4.0);
    assert_eq!(config.end_location.rotation, 6.0);
}

#[test]
fn planner_configuration_rejects_invalid_values_and_keeps_unknown_class_readable() {
    let invalid = r#"<openpnp-machine><machine><motion-planner class="org.openpnp.machine.reference.driver.ReferenceAdvancedMotionPlanner" maximum-plan-history="0"/></machine></openpnp-machine>"#;
    assert!(MotionPlannerConfig::from_source(invalid).is_err());

    let negative_speed = r#"<openpnp-machine><machine><motion-planner class="org.openpnp.machine.reference.driver.ReferenceAdvancedMotionPlanner" minimum-speed="-1"/></machine></openpnp-machine>"#;
    assert!(MotionPlannerConfig::from_source(negative_speed).is_err());

    let unknown = r#"<openpnp-machine><machine><motion-planner class="org.example.CustomMotionPlanner" minimum-speed="0.5"/></machine></openpnp-machine>"#;
    let config = MotionPlannerConfig::from_source(unknown).unwrap();
    assert_eq!(config.kind, MotionPlannerKind::Unknown);
    assert!(!config.is_null());
    assert!(!config.is_advanced());
    assert_eq!(config.summary(), "org.example.CustomMotionPlanner");
    assert_eq!(config.minimum_speed, 0.5);
}

#[test]
fn legacy_planner_configuration_loads_from_machine_xml_file() {
    let source =
        std::fs::read_to_string("src/test/resources/config/JobProcessorTest/machine.xml").unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    std::fs::write(&path, source).unwrap();
    let config = MotionPlannerConfig::load(&path).unwrap();
    assert!(config.is_advanced());
    assert_eq!(
        config.class_name,
        "org.openpnp.machine.reference.driver.ReferenceAdvancedMotionPlanner"
    );
    assert_eq!(config.maximum_plan_history, 60.0);
    assert!(config.allow_continuous_motion);
    assert!(!config.allow_uncoordinated);
    assert_eq!(
        config.start_location.units,
        openpnp::model::LengthUnit::Millimeters
    );
}
