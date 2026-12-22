//! Third-order motion profiles and coordinated motion paths ported from
//! `org.openpnp.model.MotionProfile` and `org.openpnp.model.AbstractMotionPath`.
//!
//! The port keeps the Java solver structure and tolerance constants. The
//! saved `<motion-planner>` configuration of `NullMotionPlanner` and
//! `ReferenceAdvancedMotionPlanner` is parsed into a typed model so legacy
//! machine configurations stay readable after the Java planner classes are
//! retired.

#![allow(clippy::too_many_arguments)]

use std::path::Path;
use std::time::Instant;

use anyhow::{Context, Result, bail, ensure};

use crate::model::{DriverMotionControlType, LengthUnit};
use crate::xml::{self, Element};

pub const SEGMENTS: usize = 7;
const ITERATIONS: u32 = 80;
pub(crate) const VTOL: f64 = 2.0;
pub(crate) const ATOL: f64 = VTOL * 2.0;
const JTOL: f64 = ATOL * 4.0;
const TTOL: f64 = 0.000001;
pub(crate) const EPS: f64 = 1e-8;
const APPROXIMATION: f64 = 0.75;
const PATH_ITERATIONS: usize = 3;

#[inline]
fn signum(value: f64) -> f64 {
    if value.is_nan() {
        f64::NAN
    } else if value > 0.0 {
        1.0
    } else if value < 0.0 {
        -1.0
    } else {
        0.0
    }
}

#[inline]
fn sq(value: f64) -> f64 {
    value * value
}

#[inline]
fn cube(value: f64) -> f64 {
    value * value * value
}

/// Bit flags matching `MotionProfile.ProfileOption` ordinal positions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileOption {
    Coordinated,
    SynchronizeEarlyBird,
    SynchronizeLastMinute,
    SynchronizeStraighten,
    Jog,
    RestrictToCoordinated,
    SimplifiedSCurve,
    UnconstrainedExit,
    UnconstrainedEntry,
    CroppedEntry,
    CroppedExit,
    Solved,
}

impl ProfileOption {
    pub const fn flag(self) -> u32 {
        1 << self as u32
    }
}

/// Error classification matching `MotionProfile.ErrorState`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ErrorState {
    SolutionNotFinite,
    NegativeSegmentTime,
    TimeSumMismatch,
    LocationDiscontinuity,
    VelocityDiscontinuity,
    AccelerationDiscontinuity,
    MinTimeViolated,
    MaxTimeViolated,
    MinLocationViolated,
    MaxLocationViolated,
    MaxVelocityViolated,
    MaxAccelerationViolated,
    MaxJerkViolated,
}

impl ErrorState {
    pub fn is_consistent(self) -> bool {
        self > Self::AccelerationDiscontinuity
    }

    pub fn is_coordinated(self) -> bool {
        self > Self::MaxTimeViolated
    }

    pub fn is_safe(self) -> bool {
        self > Self::MaxLocationViolated
    }

    pub fn is_constrained(self) -> bool {
        self > Self::MaxJerkViolated
    }
}

/// Motion profile with seven cubic (or lower order) segments.
#[derive(Clone, Debug)]
pub struct MotionProfile {
    s: [f64; SEGMENTS + 1],
    a: [f64; SEGMENTS + 1],
    v: [f64; SEGMENTS + 1],
    j: [f64; SEGMENTS + 1],
    t: [f64; SEGMENTS + 2],
    s_min: f64,
    s_max: f64,
    v_max: f64,
    a_max_entry: f64,
    a_max_exit: f64,
    j_max: f64,
    t_min: f64,
    t_max: f64,
    initial_time: f64,
    s_entry_control: f64,
    s_exit_control: f64,
    t_entry_control: f64,
    t_exit_control: f64,
    eval: u32,
    time: f64,
    solving_time: f64,
    s_bound0: f64,
    s_bound1: f64,
    t_s_bound0: f64,
    t_s_bound1: f64,
    v_bound0: f64,
    t_v_bound0: f64,
    v_bound1: f64,
    t_v_bound1: f64,
    a_bound0: f64,
    t_a_bound0: f64,
    a_bound1: f64,
    t_a_bound1: f64,
    profile_options: u32,
}

impl MotionProfile {
    pub fn new(
        s0: f64,
        s1: f64,
        v0: f64,
        v1: f64,
        a0: f64,
        a1: f64,
        s_min: f64,
        s_max: f64,
        v_max: f64,
        a_max_entry: f64,
        a_max_exit: f64,
        j_max: f64,
        t_min: f64,
        t_max: f64,
        profile_options: u32,
    ) -> Self {
        let mut profile = Self {
            s: [0.0; SEGMENTS + 1],
            a: [0.0; SEGMENTS + 1],
            v: [0.0; SEGMENTS + 1],
            j: [0.0; SEGMENTS + 1],
            t: [0.0; SEGMENTS + 2],
            s_min,
            s_max,
            v_max,
            a_max_entry,
            a_max_exit,
            j_max,
            t_min,
            t_max,
            initial_time: 0.0,
            s_entry_control: 0.0,
            s_exit_control: 0.0,
            t_entry_control: 0.0,
            t_exit_control: 0.0,
            eval: 0,
            time: 0.0,
            solving_time: 0.0,
            s_bound0: 0.0,
            s_bound1: 0.0,
            t_s_bound0: 0.0,
            t_s_bound1: 0.0,
            v_bound0: 0.0,
            t_v_bound0: 0.0,
            v_bound1: 0.0,
            t_v_bound1: 0.0,
            a_bound0: 0.0,
            t_a_bound0: 0.0,
            a_bound1: 0.0,
            t_a_bound1: 0.0,
            profile_options,
        };
        profile.s[0] = s0;
        profile.s[SEGMENTS] = s1;
        profile.v[0] = v0;
        profile.v[SEGMENTS] = v1;
        profile.a[0] = a0;
        profile.a[SEGMENTS] = a1;
        profile
    }

    pub fn from_template(template: &MotionProfile) -> Self {
        Self::new(
            template.s[0],
            template.s[SEGMENTS],
            template.v[0],
            template.v[SEGMENTS],
            template.a[0],
            template.a[SEGMENTS],
            template.s_min,
            template.s_max,
            template.v_max,
            template.a_max_entry,
            template.a_max_exit,
            template.j_max,
            template.t_min,
            template.t_max,
            template.profile_options,
        )
    }

    pub fn location(&self, segment: usize) -> f64 {
        self.s[segment]
    }

    pub fn velocity(&self, segment: usize) -> f64 {
        self.v[segment]
    }

    pub fn acceleration(&self, segment: usize) -> f64 {
        self.a[segment]
    }

    pub fn jerk(&self, segment: usize) -> f64 {
        self.j[segment]
    }

    /// Sum of segment durations up to `segment` (Java's recursive method).
    pub fn segment_begin_time(&self, segment: usize) -> f64 {
        let mut sum = 0.0;
        for i in 1..=segment.min(SEGMENTS) {
            sum += self.t[i];
        }
        sum
    }

    pub fn location_min(&self) -> f64 {
        self.s_min
    }

    pub fn set_location_min(&mut self, value: f64) {
        self.s_min = value;
    }

    pub fn location_max(&self) -> f64 {
        self.s_max
    }

    pub fn set_location_max(&mut self, value: f64) {
        self.s_max = value;
    }

    pub fn velocity_max(&self) -> f64 {
        self.v_max
    }

    pub fn set_velocity_max(&mut self, value: f64) {
        self.v_max = value;
    }

    pub fn entry_acceleration_max(&self) -> f64 {
        self.a_max_entry
    }

    pub fn set_entry_acceleration_max(&mut self, value: f64) {
        self.a_max_entry = value;
    }

    pub fn exit_acceleration_max(&self) -> f64 {
        self.a_max_exit
    }

    pub fn set_exit_acceleration_max(&mut self, value: f64) {
        self.a_max_exit = value;
    }

    pub fn acceleration_max(&self) -> f64 {
        self.a_max_entry.max(self.a_max_exit)
    }

    pub fn jerk_max(&self) -> f64 {
        self.j_max
    }

    pub fn set_jerk_max(&mut self, value: f64) {
        self.j_max = value;
    }

    pub fn time_min(&self) -> f64 {
        self.t_min
    }

    pub fn set_time_min(&mut self, value: f64) {
        self.t_min = value;
    }

    pub fn time_max(&self) -> f64 {
        self.t_max
    }

    pub fn set_time_max(&mut self, value: f64) {
        self.t_max = value;
    }

    pub fn solving_time(&self) -> f64 {
        self.solving_time
    }

    pub fn lower_s_boundary(&self) -> f64 {
        self.s_bound0
    }

    pub fn higher_s_boundary(&self) -> f64 {
        self.s_bound1
    }

    pub fn lower_s_boundary_time(&self) -> f64 {
        self.t_s_bound0
    }

    pub fn higher_s_boundary_time(&self) -> f64 {
        self.t_s_bound1
    }

    pub fn lower_v_boundary(&self) -> f64 {
        self.v_bound0
    }

    pub fn higher_v_boundary(&self) -> f64 {
        self.v_bound1
    }

    pub fn lower_v_boundary_time(&self) -> f64 {
        self.t_v_bound0
    }

    pub fn higher_v_boundary_time(&self) -> f64 {
        self.t_v_bound1
    }

    pub fn lower_a_boundary(&self) -> f64 {
        self.a_bound0
    }

    pub fn higher_a_boundary(&self) -> f64 {
        self.a_bound1
    }

    pub fn lower_a_boundary_time(&self) -> f64 {
        self.t_a_bound0
    }

    pub fn higher_a_boundary_time(&self) -> f64 {
        self.t_a_bound1
    }

    pub fn is_solved(&self) -> bool {
        self.has_option(ProfileOption::Solved)
    }

    pub fn is_empty(&self) -> bool {
        self.s[0] == self.s[SEGMENTS]
            && self.v[0] == 0.0
            && self.v[SEGMENTS] == 0.0
            && self.a[0] == 0.0
            && self.a[SEGMENTS] == 0.0
    }

    pub fn has_option(&self, option: ProfileOption) -> bool {
        (self.profile_options & option.flag()) != 0
    }

    pub fn set_option(&mut self, option: ProfileOption) {
        self.profile_options |= option.flag();
    }

    pub fn clear_option(&mut self, option: ProfileOption) {
        self.profile_options &= !option.flag();
    }

    pub fn options(&self) -> u32 {
        self.profile_options
    }

    pub fn profile_velocity(&self, motion_control_type: DriverMotionControlType) -> f64 {
        if motion_control_type == DriverMotionControlType::EuclideanAxisLimits {
            self.v_max
        } else {
            self.v_bound0.abs().max(self.v_bound1.abs())
        }
    }

    pub fn profile_acceleration(&self, motion_control_type: DriverMotionControlType) -> f64 {
        if motion_control_type == DriverMotionControlType::EuclideanAxisLimits {
            self.a_max_entry.max(self.a_max_exit)
        } else {
            self.a_bound0.abs().max(self.a_bound1.abs())
        }
    }

    pub fn profile_jerk(&self, motion_control_type: DriverMotionControlType) -> f64 {
        if motion_control_type == DriverMotionControlType::EuclideanAxisLimits {
            self.j_max
        } else {
            self.j[0].abs().max(self.j[6].abs())
        }
    }

    pub fn time(&self) -> f64 {
        self.time
    }

    fn momentary<F>(&self, ts: f64, f0: f64, f7: f64, f: F) -> f64
    where
        F: Fn(usize, f64) -> f64,
    {
        if ts <= self.t[0] {
            return f0;
        }
        let mut ts = ts - self.t[0];
        if ts >= self.time {
            return f7;
        }
        for i in 1..=SEGMENTS {
            if ts < self.t[i] {
                return f(i, ts);
            }
            ts -= self.t[i];
        }
        f7
    }

    pub fn momentary_location(&self, time: f64) -> f64 {
        self.momentary(time, self.s[0], self.s[SEGMENTS], |i, ts| {
            self.s[i - 1]
                + self.v[i - 1] * ts
                + 0.5 * self.a[i - 1] * sq(ts)
                + (1.0 / 6.0) * self.j[i - 1] * cube(ts)
        })
    }

    pub fn momentary_velocity(&self, time: f64) -> f64 {
        self.momentary(time, self.v[0], self.v[SEGMENTS], |i, ts| {
            self.v[i - 1] + self.a[i - 1] * ts + 0.5 * self.j[i - 1] * sq(ts)
        })
    }

    pub fn momentary_acceleration(&self, time: f64) -> f64 {
        let f7 = if self.is_constant_acceleration() {
            0.0
        } else {
            self.a[SEGMENTS]
        };
        self.momentary(time, self.a[0], f7, |i, ts| {
            self.a[i - 1] + self.j[i - 1] * ts
        })
    }

    pub fn momentary_jerk(&self, time: f64) -> f64 {
        self.momentary(time, self.j[0], 0.0, |i, _| self.j[i - 1])
    }

    /// Check hard continuity/time constraints and soft limit constraints.
    pub fn check_validity(&self) -> Option<ErrorState> {
        let mut t_sum = 0.0;
        for i in 0..=SEGMENTS {
            if !(self.t[i].is_finite()
                && self.s[i].is_finite()
                && self.v[i].is_finite()
                && self.a[i].is_finite()
                && self.j[i].is_finite())
            {
                return Some(ErrorState::SolutionNotFinite);
            }
            if self.t[i] < if i == 4 { -TTOL } else { -EPS } {
                return Some(ErrorState::NegativeSegmentTime);
            }
            t_sum += self.t[i];
            if i > 0 {
                if Self::mismatch(
                    self.s[i],
                    self.s[i - 1]
                        + self.v[i - 1] * self.t[i]
                        + 0.5 * self.a[i - 1] * sq(self.t[i])
                        + (1.0 / 6.0) * self.j[i - 1] * cube(self.t[i]),
                    EPS,
                ) {
                    return Some(ErrorState::LocationDiscontinuity);
                }
                if Self::mismatch(
                    self.v[i],
                    self.v[i - 1] + self.a[i - 1] * self.t[i] + 0.5 * self.j[i - 1] * sq(self.t[i]),
                    EPS,
                ) {
                    return Some(ErrorState::VelocityDiscontinuity);
                }
                if !self.is_constant_acceleration()
                    && Self::mismatch(self.a[i], self.a[i - 1] + self.j[i - 1] * self.t[i], EPS)
                {
                    return Some(ErrorState::AccelerationDiscontinuity);
                }
            }
        }
        t_sum += self.t[SEGMENTS + 1];
        if self.t[0] > EPS && self.v[0] != 0.0 {
            return Some(ErrorState::VelocityDiscontinuity);
        }
        if self.t[SEGMENTS + 1] > EPS && self.v[SEGMENTS] != 0.0 {
            return Some(ErrorState::VelocityDiscontinuity);
        }
        if !self.is_constant_acceleration() {
            if self.t[0] > EPS && self.a[0] != 0.0 {
                return Some(ErrorState::AccelerationDiscontinuity);
            }
            if self.t[SEGMENTS + 1] > EPS && self.a[SEGMENTS] != 0.0 {
                return Some(ErrorState::AccelerationDiscontinuity);
            }
        }
        if Self::mismatch(t_sum, self.time, EPS) {
            return Some(ErrorState::TimeSumMismatch);
        }
        if t_sum < self.t_min - EPS {
            return Some(ErrorState::MinTimeViolated);
        }
        if t_sum > self.t_max + EPS {
            return Some(ErrorState::MaxTimeViolated);
        }
        if self.s_bound0 < self.s_min - EPS {
            return Some(ErrorState::MinLocationViolated);
        }
        if self.s_bound1 > self.s_max + EPS {
            return Some(ErrorState::MaxLocationViolated);
        }
        for i in 0..=SEGMENTS {
            if i < SEGMENTS && self.s[i] < self.s_min - EPS {
                return Some(ErrorState::MinLocationViolated);
            }
            if i < SEGMENTS && self.s[i] > self.s_max + EPS {
                return Some(ErrorState::MaxLocationViolated);
            }
            if i < SEGMENTS && self.v[i].abs() > self.v_max + VTOL {
                return Some(ErrorState::MaxVelocityViolated);
            }
            if i <= SEGMENTS / 2 && self.a[i].abs() > self.a_max_entry + ATOL {
                return Some(ErrorState::MaxAccelerationViolated);
            }
            if i > SEGMENTS / 2 && i < SEGMENTS && self.a[i].abs() > self.a_max_exit + ATOL {
                return Some(ErrorState::MaxAccelerationViolated);
            }
            if self.j[i].abs() > self.j_max + JTOL {
                return Some(ErrorState::MaxJerkViolated);
            }
        }
        None
    }

    pub(crate) fn mismatch(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() > tol
    }

    pub fn solve(&mut self) {
        let magnitude = EPS.max(
            0.01 * ((self.s[0] - self.s[SEGMENTS]).abs()
                + self.v[0].abs()
                + self.v[SEGMENTS].abs()
                + self.a[0].abs()
                + self.a[SEGMENTS].abs())
            .min(1.0),
        );
        self.solve_with(ITERATIONS, VTOL * magnitude.sqrt(), TTOL * magnitude.sqrt());
    }

    pub fn solve_with(&mut self, iterations: u32, vtol: f64, ttol: f64) {
        let start = Instant::now();
        self.solve_for_velocity(iterations, vtol, ttol);
        self.solving_time = start.elapsed().as_secs_f64();
        self.set_option(ProfileOption::Solved);
    }

    pub fn is_constant_acceleration(&self) -> bool {
        self.j_max == 0.0 || self.j_max.is_infinite()
    }

    pub fn solve_for_velocity(&mut self, iterations: u32, vtol: f64, ttol: f64) -> bool {
        if self.solve_if_null_move() {
            return true;
        }
        let v_eff_entry = self.get_effective_entry_velocity(self.j_max);
        let v_eff_exit = self.get_effective_exit_velocity(self.j_max);
        let signum_value = self.profile_signum(v_eff_entry, v_eff_exit);
        self.compute_profile(
            signum_value * self.v_max,
            v_eff_entry,
            v_eff_exit,
            self.t_min,
        );
        if self.t_min == 0.0
            && self.t[4] >= 0.0
            && self.v[0] == self.v[SEGMENTS]
            && self.a[0] == 0.0
            && self.a[SEGMENTS] == 0.0
        {
            return true;
        }

        let mut best_time = f64::INFINITY;
        let mut best_velocity = f64::NAN;

        let borders = [
            -self.v_max,
            -0.0,
            0.0,
            0.0,
            self.v_max,
            (-self.v_max).max(self.v_max.min(v_eff_entry)),
            (-self.v_max).max(self.v_max.min(v_eff_exit)),
        ];
        let mut borders = borders.to_vec();
        borders.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mut regions: Vec<(usize, usize)> = Vec::new();
        let mut border_s_result = vec![f64::NAN; borders.len()];
        let mut border_t_result = vec![f64::NAN; borders.len()];
        let mut i0 = 0usize;
        let mut i_vmax: Option<usize> = None;
        for i in 1..borders.len() {
            if borders[i0] < borders[i] {
                regions.push((i0, i));
                i0 = i;
                if borders[i] == self.v[4] {
                    i_vmax = Some(i);
                }
            }
        }
        if let Some(index) = i_vmax {
            border_s_result[index] = self.s[4] - self.s[3];
            border_t_result[index] = self.time;
        }

        let vttol = ttol.sqrt();
        let stol = ttol;

        let mut v_initial_guess = f64::NAN;
        if self.t_min == 0.0 && self.s[0] != self.s[SEGMENTS] {
            if self.is_constant_acceleration() {
                if self.a_max_entry == self.a_max_exit {
                    let sd = signum_value * (self.s[SEGMENTS] - self.s[0]);
                    v_initial_guess = signum_value
                        * (self.a_max_entry * sd + 0.5 * sq(self.v[0]) + self.v[0] * self.v[7]
                            - 0.5 * sq(self.v[7]))
                        .sqrt();
                }
            } else if !self.has_option(ProfileOption::SimplifiedSCurve) {
                let half_profile = !(self.has_option(ProfileOption::UnconstrainedEntry)
                    || self.has_option(ProfileOption::UnconstrainedExit));
                if self.t[2] > (-self.t[4] * 0.25) {
                    let s3 = (if half_profile {
                        (self.s[4] + self.s[3]) * 0.5
                    } else {
                        self.s[4]
                    }) - self.s[1];
                    v_initial_guess = -(1.0 / 6.0)
                        * (3.0 * sq(self.a[1])
                            - 2.0
                                * (3.0 * self.a[1].powi(4)
                                    + 18.0 * self.a[1] * sq(self.j[0]) * s3
                                    + 9.0 * sq(self.j[0]) * sq(self.v[1]))
                                .sqrt())
                        / self.j[0];
                } else if self.t[5] > (-self.t[4] * 0.25) {
                    let s4 = self.s[6]
                        - if half_profile {
                            (self.s[4] + self.s[3]) * 0.5
                        } else {
                            self.s[3]
                        };
                    v_initial_guess = -(1.0 / 6.0)
                        * (3.0 * sq(self.a[6])
                            - 2.0
                                * (3.0 * self.a[6].powi(4)
                                    - 18.0 * self.a[6] * sq(self.j[6]) * s4
                                    + 9.0 * sq(self.j[6]) * sq(self.v[6]))
                                .sqrt())
                        / self.j[6];
                }
            }
            if v_initial_guess.is_finite()
                && v_initial_guess.abs() > 0.0
                && v_initial_guess.abs() <= self.v_max
            {
                self.compute_profile(v_initial_guess, v_eff_entry, v_eff_exit, self.t_min);
                if self.t[4] >= -ttol && self.t[4] < vttol {
                    return true;
                }
            }
        }

        for i in 0..borders.len() {
            if i == 0 || borders[i - 1] < borders[i] {
                let v_peak = borders[i];
                if border_s_result[i].is_nan() {
                    self.compute_profile(v_peak, v_eff_entry, v_eff_exit, self.t_min);
                    border_s_result[i] = self.s[4] - self.s[3];
                    border_t_result[i] = self.time;
                }
                let sign = signum(v_peak);
                let s_result = if sign == 0.0 {
                    -border_s_result[i].abs()
                } else {
                    sign * border_s_result[i]
                };
                let t_result = border_t_result[i];
                if !t_result.is_infinite()
                    && s_result >= -stol
                    && (self.t_min == 0.0 || t_result >= self.t_min - ttol)
                    && t_result < best_time
                {
                    best_velocity = v_peak;
                    best_time = t_result;
                }
            }
        }

        let region_order: Vec<usize> = if signum_value >= 0.0 {
            (0..regions.len()).rev().collect()
        } else {
            (0..regions.len()).collect()
        };
        for region_index in region_order {
            let (border0, border1) = regions[region_index];
            let v_peak0 = borders[border0];
            let v_peak1 = borders[border1];
            let sign = signum(v_peak0 + v_peak1);

            let s_result0 = sign * border_s_result[border0];
            let s_result1 = sign * border_s_result[border1];
            let s_valid0 = s_result0 >= -stol;
            let s_valid1 = s_result1 >= -stol;
            if !(s_valid0 || s_valid1) {
                continue;
            }

            let t_result0 = if border_t_result[border0].is_infinite() {
                if s_result0 > 0.0 {
                    f64::INFINITY
                } else {
                    f64::NEG_INFINITY
                }
            } else {
                border_t_result[border0]
            };
            let t_result1 = if border_t_result[border1].is_infinite() {
                if s_result1 > 0.0 {
                    f64::INFINITY
                } else {
                    f64::NEG_INFINITY
                }
            } else {
                border_t_result[border1]
            };

            let t_valid0 = self.t_min == 0.0 || t_result0 >= self.t_min - ttol;
            let t_valid1 = self.t_min == 0.0 || t_result1 >= self.t_min - ttol;
            if !(t_valid0 || t_valid1) {
                continue;
            }
            if t_result0.min(t_result1) >= best_time {
                continue;
            }

            if s_valid0
                && s_valid1
                && v_eff_entry.min(v_eff_exit) <= v_peak0
                && v_eff_entry.max(v_eff_exit) >= v_peak1
            {
                let v_search0 = v_peak0;
                let v_search1 = v_peak1;
                let mut v_secant = if sign > 0.0 { v_peak0 } else { v_peak1 };
                let mut s_secant = if sign > 0.0 { s_result0 } else { s_result1 };
                let mut v_search = (v_peak0 + v_peak1) * 0.5;
                let mut s_result;
                let mut t_result;
                loop {
                    self.compute_profile(v_search, v_eff_entry, v_eff_exit, self.t_min);
                    s_result = sign * (self.s[4] - self.s[3]);
                    t_result = self.time;
                    if s_result < 0.0 {
                        break;
                    }
                    if s_result > s_secant {
                        break;
                    }
                    let gradient = (s_result - s_secant) / (v_secant - v_search);
                    if gradient.abs() < vttol {
                        break;
                    }
                    let delta = -s_result / gradient;
                    v_secant = v_search;
                    s_secant = s_result;
                    v_search = v_search0.max(v_search1.min(v_search + delta));
                }
                if s_result < 0.0 {
                    if let Some(v_solved) = self.solve_region(
                        v_peak0,
                        v_search,
                        s_result0,
                        s_result,
                        t_result0,
                        t_result,
                        v_eff_entry,
                        v_eff_exit,
                        best_time,
                        iterations,
                        stol,
                        vtol,
                        ttol,
                    ) {
                        t_result = self.time;
                        if t_result < best_time {
                            best_velocity = v_solved;
                            best_time = t_result;
                        }
                    }
                    if let Some(v_solved) = self.solve_region(
                        v_search,
                        v_peak1,
                        s_result,
                        s_result1,
                        t_result,
                        t_result1,
                        v_eff_entry,
                        v_eff_exit,
                        best_time,
                        iterations,
                        stol,
                        vtol,
                        ttol,
                    ) {
                        t_result = self.time;
                        if t_result < best_time {
                            best_velocity = v_solved;
                            best_time = t_result;
                        }
                    }
                } else if let Some(v_solved) = self.solve_region(
                    v_peak0,
                    v_peak1,
                    s_result0,
                    s_result1,
                    t_result0,
                    t_result1,
                    v_eff_entry,
                    v_eff_exit,
                    best_time,
                    iterations,
                    stol,
                    vtol,
                    ttol,
                ) {
                    t_result = self.time;
                    if t_result < best_time {
                        best_velocity = v_solved;
                        best_time = t_result;
                    }
                }
            } else if let Some(v_solved) = self.solve_region(
                v_peak0,
                v_peak1,
                s_result0,
                s_result1,
                t_result0,
                t_result1,
                v_eff_entry,
                v_eff_exit,
                best_time,
                iterations,
                stol,
                vtol,
                ttol,
            ) {
                let t_result = self.time;
                if t_result < best_time {
                    best_velocity = v_solved;
                    best_time = t_result;
                }
            }
        }
        // Re-establish the winning velocity limit. Using the velocity limit
        // (not the fused segment velocity v[4]) also handles S-curve and
        // sign-reversal profiles where fusion changes v[4].
        self.compute_profile(best_velocity, v_eff_entry, v_eff_exit, self.t_min);
        if self.t_min > 0.0
            && self.t_min != self.time
            && (self.time / self.t_min - 1.0).abs() < 0.001
        {
            self.retime_profile();
        }
        true
    }

    pub fn solve_if_null_move(&mut self) -> bool {
        if self.s[0] == self.s[SEGMENTS]
            && self.v[0] == self.v[SEGMENTS]
            && (self.is_constant_acceleration() || self.a[0] == self.a[SEGMENTS])
            && (self.t_min == 0.0 || (self.v[0] == 0.0 && self.a[0] == 0.0))
        {
            self.t[0] = 0.0;
            self.j[0] = 0.0;
            for i in 1..SEGMENTS {
                self.s[i] = self.s[0];
                self.v[i] = self.v[0];
                self.a[i] = self.a[0];
                self.j[i] = self.j[0];
                self.t[i] = 0.0;
            }
            self.t[SEGMENTS] = 0.0;
            self.t[SEGMENTS + 1] = 0.0;
            self.j[SEGMENTS] = 0.0;
            self.t[4] = self.t_min;
            self.time = self.t_min;
            self.s_bound0 = self.s[0];
            self.s_bound1 = self.s[0];
            self.t_s_bound0 = 0.0;
            self.t_s_bound1 = self.t_min;
            self.v_bound0 = self.v[0];
            self.v_bound1 = self.v[0];
            self.t_v_bound0 = 0.0;
            self.t_v_bound1 = self.t_min;
            self.a_bound0 = self.a[0];
            self.a_bound1 = self.a[0];
            self.t_a_bound0 = 0.0;
            self.t_a_bound1 = self.t_min;
            return true;
        }
        false
    }

    pub fn profile_signum(&self, v_eff_entry: f64, v_eff_exit: f64) -> f64 {
        let mut signum_value = signum(self.s[SEGMENTS] - self.s[0]);
        if signum_value == 0.0 && (-v_eff_entry - v_eff_exit).abs() > EPS {
            signum_value = signum(-v_eff_entry - v_eff_exit);
        }
        signum_value
    }

    fn solve_region(
        &mut self,
        mut v_peak0: f64,
        mut v_peak1: f64,
        s_result0: f64,
        s_result1: f64,
        t_result0: f64,
        t_result1: f64,
        v_eff_entry: f64,
        v_eff_exit: f64,
        best_time: f64,
        iterations: u32,
        stol: f64,
        vtol: f64,
        ttol: f64,
    ) -> Option<f64> {
        if t_result0.min(t_result1) >= best_time || best_time == self.t_min {
            return None;
        }
        let (mut v_secant, sign) = if v_peak0.abs() < v_peak1.abs() {
            (v_peak1, 1.0)
        } else {
            (v_peak0, -1.0)
        };
        let mut v_peak = (v_peak1 + v_peak0) * 0.5;
        let mut converging = 0u32;
        let mut v_valid = f64::NAN;
        let mut has_valid = false;
        let s_ascending = s_result0 < s_result1;
        let t_ascending = t_result0 < t_result1;
        let max_magnitude = ((v_peak1 - v_peak0) * 0.00001).min(1.0);
        for _ in 0..=iterations {
            self.compute_profile(v_peak, v_eff_entry, v_eff_exit, self.t_min);
            let s_result = sign * (self.s[4] - self.s[3]);
            let t_result = self.time;
            let magnitude = EPS.max(max_magnitude.min(
                0.0001 * ((self.s[3] - self.s[0]).abs() + (self.s[SEGMENTS] - self.s[4]).abs()),
            ));
            if (v_peak - v_secant).abs() < magnitude * vtol {
                converging += 1;
            } else {
                converging = 0;
            }
            if s_result >= -stol && t_result >= self.t_min - ttol {
                if t_result < self.t_min + ttol || converging >= 2 {
                    return Some(v_peak);
                }
                v_valid = v_peak;
                has_valid = true;
            } else if converging >= 4 {
                if has_valid {
                    self.compute_profile(v_valid, v_eff_entry, v_eff_exit, self.t_min);
                    return Some(v_valid);
                }
                return None;
            }
            if s_result >= 0.0 {
                if t_ascending ^ (t_result > self.t_min) {
                    v_peak0 = v_peak;
                } else {
                    v_peak1 = v_peak;
                }
            } else if s_ascending {
                v_peak0 = v_peak;
            } else {
                v_peak1 = v_peak;
            }
            v_secant = v_peak;
            v_peak = (v_peak0 + v_peak1) * 0.5;
        }
        None
    }

    pub fn retime_profile(&mut self) -> bool {
        if self.solve_if_null_move() {
            return true;
        }
        if self.t_min != self.time && self.t_min > 0.0 && self.time > 0.0 {
            let v_factor = self.time / self.t_min;
            let a_factor = v_factor * v_factor;
            let j_factor = a_factor * v_factor;
            for i in 0..=SEGMENTS {
                self.t[i] /= v_factor;
                self.v[i] *= v_factor;
                self.a[i] *= a_factor;
                self.j[i] *= j_factor;
            }
            self.t[SEGMENTS + 1] /= v_factor;
            self.time = self.t_min;
            self.compute_bounds();
            return true;
        }
        false
    }

    pub fn assert_solved(&mut self) -> bool {
        if !self.has_option(ProfileOption::Solved) {
            self.solve();
            true
        } else {
            false
        }
    }

    pub fn coordinate_profiles(profiles: &mut [MotionProfile]) {
        let mut lead_index = None;
        let mut best_dist = f64::NEG_INFINITY;
        for (index, profile) in profiles.iter().enumerate() {
            let dist = (profile.s[SEGMENTS] - profile.s[0]).abs();
            if dist > best_dist {
                best_dist = dist;
                lead_index = Some(index);
            }
        }
        if let Some(lead_index) = lead_index {
            profiles[lead_index].assert_solved();
            Self::coordinate_profiles_to_lead(profiles, lead_index);
        }
    }

    pub fn coordinate_profiles_to_lead(profiles: &mut [MotionProfile], lead_index: usize) {
        let lead_profile = profiles[lead_index].clone();
        for (index, profile) in profiles.iter_mut().enumerate() {
            if index != lead_index {
                profile.coordinate_profile_to_lead(&lead_profile);
            }
        }
    }

    pub fn coordinate_profile_to_lead(&mut self, lead_profile: &MotionProfile) {
        let lead_dist = lead_profile.s[SEGMENTS] - lead_profile.s[0];
        let factor = if lead_dist == 0.0 {
            0.0
        } else {
            (self.s[SEGMENTS] - self.s[0]) / lead_dist
        };
        if factor == 0.0 {
            for i in 0..=SEGMENTS {
                self.t[i] = 0.0;
                self.s[i] = self.s[0];
                self.v[i] = 0.0;
                self.a[i] = 0.0;
                self.j[i] = 0.0;
            }
            self.t[4] = lead_profile.time;
        } else {
            for i in 0..=SEGMENTS {
                self.t[i] = lead_profile.t[i];
                self.s[i] = (lead_profile.s[i] - lead_profile.s[0]) * factor + self.s[0];
                self.v[i] = lead_profile.v[i] * factor;
                self.a[i] = lead_profile.a[i] * factor;
                self.j[i] = lead_profile.j[i] * factor;
            }
        }
        self.time = lead_profile.time;
        self.t_min = lead_profile.t_min;
        self.compute_bounds();
        self.eval = 0;
        self.solving_time = 0.0;
        self.set_option(ProfileOption::Solved);
    }

    pub fn synchronize_profiles(profiles: &mut [MotionProfile]) {
        let mut max_time = 0.0;
        let mut lead_index = None;
        for (index, profile) in profiles.iter_mut().enumerate() {
            profile.assert_solved();
            if profile.time > max_time {
                max_time = profile.time;
                lead_index = Some(index);
            }
        }
        let lead_profile = lead_index.map(|index| profiles[index].clone());
        loop {
            let mut restart = false;
            for profile in profiles.iter_mut() {
                profile.assert_solved();
                profile.t_min = max_time;
                if profile.time == max_time {
                    continue;
                }
                if profile.has_option(ProfileOption::SynchronizeStraighten)
                    && (profile.v[0] == 0.0 || profile.v[SEGMENTS] == 0.0)
                    && (profile.is_constant_acceleration()
                        || profile.a[0] == 0.0
                        || profile.a[SEGMENTS] == 0.0)
                {
                    if let Some(lead_profile) = &lead_profile {
                        let lead_dist = (lead_profile.s[SEGMENTS] - lead_profile.s[0]).abs();
                        if lead_dist > EPS {
                            let factor = ((profile.s[SEGMENTS] - profile.s[0]) / lead_dist).abs();
                            if factor > 0.0 {
                                let mut a_factor = factor;
                                if lead_profile.is_constant_acceleration()
                                    && !profile.is_constant_acceleration()
                                {
                                    a_factor = a_factor.sqrt();
                                } else if profile.is_constant_acceleration()
                                    && !lead_profile.is_constant_acceleration()
                                {
                                    a_factor = 0.71;
                                }
                                let mut coordinated = profile.clone();
                                if profile.v[0] == 0.0 && profile.v[SEGMENTS] == 0.0 {
                                    coordinated.set_velocity_max(lead_profile.v_max * factor);
                                }
                                if profile.is_constant_acceleration() || profile.a[0] == 0.0 {
                                    coordinated.set_entry_acceleration_max(
                                        lead_profile.a_max_entry * a_factor,
                                    );
                                }
                                if profile.is_constant_acceleration() || profile.a[SEGMENTS] == 0.0
                                {
                                    coordinated.set_exit_acceleration_max(
                                        lead_profile.a_max_exit * a_factor,
                                    );
                                }
                                if !profile.is_constant_acceleration()
                                    && !lead_profile.is_constant_acceleration()
                                {
                                    coordinated.set_jerk_max(lead_profile.j_max * factor);
                                }
                                coordinated.solve();
                                if coordinated.time <= max_time
                                    && coordinated.check_validity().is_none()
                                {
                                    profile.copy_profile_solution(&coordinated);
                                    continue;
                                }
                            }
                        }
                        let mut coordinated: Option<MotionProfile> = None;
                        if profile.v[0] == 0.0
                            && (profile.is_constant_acceleration() || profile.a[0] == 0.0)
                            && lead_profile.v[0] == 0.0
                            && (lead_profile.is_constant_acceleration() || lead_profile.a[0] == 0.0)
                        {
                            let mut time_factor =
                                profile.segment_begin_time(3) / lead_profile.segment_begin_time(3);
                            time_factor *= profile.time / max_time;
                            if time_factor > 0.0 && time_factor < 1.0 {
                                let mut candidate = profile.clone();
                                candidate.set_entry_acceleration_max(
                                    lead_profile.a_max_entry * time_factor.powf(2.0),
                                );
                                if !profile.is_constant_acceleration() {
                                    candidate
                                        .set_jerk_max(lead_profile.j_max * time_factor.powf(3.0));
                                }
                                coordinated = Some(candidate);
                            }
                        }
                        if profile.v[SEGMENTS] == 0.0
                            && (profile.is_constant_acceleration() || profile.a[SEGMENTS] == 0.0)
                            && lead_profile.v[SEGMENTS] == 0.0
                            && (lead_profile.is_constant_acceleration()
                                || lead_profile.a[SEGMENTS] == 0.0)
                        {
                            let mut time_factor = (profile.time - profile.segment_begin_time(4))
                                / (lead_profile.time - lead_profile.segment_begin_time(4));
                            time_factor *= profile.time / max_time;
                            if time_factor > 0.0 && time_factor < 1.0 {
                                let candidate = coordinated.get_or_insert_with(|| profile.clone());
                                candidate.set_exit_acceleration_max(
                                    lead_profile.a_max_exit * time_factor.powf(2.0),
                                );
                                if !profile.is_constant_acceleration() {
                                    candidate
                                        .set_jerk_max(lead_profile.j_max * time_factor.powf(3.0));
                                }
                            }
                        }
                        if let Some(mut candidate) = coordinated {
                            candidate.solve();
                            if candidate.time <= max_time && candidate.check_validity().is_none() {
                                profile.copy_profile_solution(&candidate);
                                continue;
                            }
                        }
                    }
                    if profile.v[0] == 0.0
                        && profile.v[SEGMENTS] == 0.0
                        && profile.a[0] == 0.0
                        && profile.a[SEGMENTS] == 0.0
                    {
                        profile.retime_profile();
                        continue;
                    }
                }
                if profile.has_option(ProfileOption::SynchronizeEarlyBird)
                    && profile.v[SEGMENTS] == 0.0
                    && (profile.is_constant_acceleration() || profile.a[SEGMENTS] == 0.0)
                {
                    profile.t[SEGMENTS + 1] += profile.t_min - profile.time;
                    profile.time = profile.t_min;
                    profile.compute_bounds();
                    continue;
                }
                if profile.has_option(ProfileOption::SynchronizeLastMinute)
                    && profile.v[0] == 0.0
                    && (profile.is_constant_acceleration() || profile.a[0] == 0.0)
                {
                    profile.t[0] += profile.t_min - profile.time;
                    profile.time = profile.t_min;
                    profile.compute_bounds();
                    continue;
                }
                profile.solve();
                if profile.time > max_time {
                    max_time = profile.time;
                    restart = true;
                    break;
                }
            }
            if !restart {
                break;
            }
        }
    }

    pub fn solve_by_expansion(&mut self, signum_value: f64, expand_entry: bool, expand_exit: bool) {
        self.compute_profile(
            signum_value * self.v_max,
            self.get_effective_entry_velocity(self.j_max),
            self.get_effective_exit_velocity(self.j_max),
            self.t_min,
        );
        if expand_entry {
            let overlap = if expand_exit {
                0.0
            } else {
                signum_value * (signum_value * (self.s[0] - self.s[4])).max(0.0)
            };
            let entry_expansion = self.s[3] - self.s[0] + overlap;
            self.s[0] -= entry_expansion;
            self.s[1] -= entry_expansion;
            self.s[2] -= entry_expansion;
            self.s[3] -= entry_expansion;
        }
        if expand_exit {
            let overlap = if expand_entry {
                0.0
            } else {
                signum_value * (signum_value * (self.s[3] - self.s[SEGMENTS])).max(0.0)
            };
            let exit_expansion = self.s[SEGMENTS] - self.s[4] + overlap;
            self.s[7] += exit_expansion;
            self.s[6] += exit_expansion;
            self.s[5] += exit_expansion;
            self.s[4] += exit_expansion;
        }
        self.compute_time(self.t_min);
        self.compute_bounds();
        self.set_option(ProfileOption::Solved);
    }

    pub fn extract_profile_section_from(
        &mut self,
        solved_profile: &MotionProfile,
        t0: f64,
        t7: f64,
    ) {
        if t0 == 0.0 && t7 == solved_profile.time {
            self.copy_profile_solution(solved_profile);
            return;
        }
        debug_assert!(
            (solved_profile.momentary_location(t0) - self.s[0]).abs() < EPS,
            "profile section entry location mismatch"
        );
        debug_assert!(
            (solved_profile.momentary_location(t7) - self.s[7]).abs() < EPS,
            "profile section exit location mismatch"
        );
        debug_assert!(self.t[0] == 0.0);
        debug_assert!(self.t[SEGMENTS + 1] == 0.0);
        let v0 = solved_profile.momentary_velocity(t0);
        let a0 = solved_profile.momentary_acceleration(t0);
        let v7 = solved_profile.momentary_velocity(t7);
        let a7 = solved_profile.momentary_acceleration(t7);
        let mut t_seg = 0.0;
        let mut t_entry_slack = 0.0;
        let mut t_exit_slack = 0.0;
        for seg in 0..=SEGMENTS {
            let t_seg_end = t_seg + solved_profile.t[seg];
            if t_seg_end <= t0 {
                self.s[seg] = self.s[0];
                self.v[seg] = v0;
                self.a[seg] = if solved_profile.is_constant_acceleration() {
                    solved_profile.a[seg]
                } else {
                    a0
                };
                self.j[seg] = solved_profile.j[seg];
                self.t[seg] = 0.0;
                if seg == 4 {
                    t_entry_slack += solved_profile.t[seg];
                }
            } else if t_seg_end >= t7 {
                self.s[seg] = self.s[7];
                self.v[seg] = v7;
                self.a[seg] = a7;
                self.t[seg] =
                    (solved_profile.t[seg] - 0f64.max(t0 - t_seg) - (t_seg_end - t7)).max(0.0);
                self.j[seg] = 0.0;
                if seg == 4 {
                    t_exit_slack += solved_profile.t[seg] - self.t[seg];
                }
            } else {
                self.s[seg] = solved_profile.s[seg];
                self.v[seg] = solved_profile.v[seg];
                self.a[seg] = solved_profile.a[seg];
                self.j[seg] = solved_profile.j[seg];
                self.t[seg] = solved_profile.t[seg] - 0f64.max(t0 - t_seg);
                if seg == 4 {
                    t_entry_slack += solved_profile.t[seg] - self.t[seg];
                }
            }
            t_seg = t_seg_end;
        }
        self.time = t7 - t0;
        self.compute_bounds();
        self.set_option(ProfileOption::Solved);
        if t0 == 0.0 {
            if solved_profile.has_option(ProfileOption::UnconstrainedEntry) {
                self.set_option(ProfileOption::UnconstrainedEntry);
            }
        } else {
            self.set_option(ProfileOption::CroppedEntry);
            let s_slack = solved_profile.v[4] * t_entry_slack;
            self.s_entry_control = solved_profile.s[0] + s_slack;
            self.t_entry_control = t0 - t_entry_slack;
        }
        if t7 == solved_profile.time {
            if solved_profile.has_option(ProfileOption::UnconstrainedExit) {
                self.set_option(ProfileOption::UnconstrainedExit);
            }
        } else {
            self.set_option(ProfileOption::CroppedExit);
            let s_slack = solved_profile.v[4] * t_exit_slack;
            self.s_exit_control = solved_profile.s[SEGMENTS] - s_slack;
            self.t_exit_control = solved_profile.time - t7 - t_exit_slack;
        }
    }

    pub fn copy_profile_solution(&mut self, template: &MotionProfile) {
        for seg in 0..=SEGMENTS {
            self.s[seg] = template.s[seg];
            self.v[seg] = template.v[seg];
            self.a[seg] = template.a[seg];
            self.j[seg] = template.j[seg];
            self.t[seg] = template.t[seg];
        }
        self.time = template.time;
        self.s_bound0 = template.s_bound0;
        self.s_bound1 = template.s_bound1;
        self.t_s_bound0 = template.t_s_bound0;
        self.t_s_bound1 = template.t_s_bound1;
        self.v_bound0 = template.v_bound0;
        self.v_bound1 = template.v_bound1;
        self.t_v_bound0 = template.t_v_bound0;
        self.t_v_bound1 = template.t_v_bound1;
        self.a_bound0 = template.a_bound0;
        self.a_bound1 = template.a_bound1;
        self.t_a_bound0 = template.t_a_bound0;
        self.t_a_bound1 = template.t_a_bound1;
        if template.has_option(ProfileOption::UnconstrainedEntry) {
            self.set_option(ProfileOption::UnconstrainedEntry);
        }
        if template.has_option(ProfileOption::UnconstrainedExit) {
            self.set_option(ProfileOption::UnconstrainedExit);
        }
        if template.has_option(ProfileOption::Solved) {
            self.set_option(ProfileOption::Solved);
        }
    }

    pub fn get_lead_axis_index(vector: &[f64]) -> usize {
        let mut distance = 0.0;
        let mut lead = 0;
        for (index, value) in vector.iter().enumerate() {
            if value.abs() > distance {
                distance = value.abs();
                lead = index;
            }
        }
        lead
    }

    pub fn get_lead_axis_index_for(profiles: &[MotionProfile]) -> usize {
        Self::get_lead_axis_index(&Self::get_unit_vector(profiles))
    }

    pub fn dot_product(unit_vector1: &[f64], unit_vector2: &[f64]) -> f64 {
        let mut dot = 0.0;
        for i in 0..unit_vector1.len() {
            dot += unit_vector1[i] * unit_vector2[i];
        }
        dot
    }

    pub fn get_unit_vector(profiles: &[MotionProfile]) -> Vec<f64> {
        let mut unit_vector = vec![0.0; profiles.len()];
        let mut sum_sq = 0.0;
        for (i, profile) in profiles.iter().enumerate() {
            let distance = profile.s[SEGMENTS] - profile.s[0];
            unit_vector[i] = distance;
            sum_sq += distance * distance;
        }
        let norm = sum_sq.sqrt();
        if norm > 0.0 {
            for value in &mut unit_vector {
                *value /= norm;
            }
        } else {
            unit_vector.fill(0.0);
        }
        unit_vector
    }

    pub fn is_coordinated(profiles: &[MotionProfile]) -> bool {
        profiles
            .first()
            .is_some_and(|profile| profile.has_option(ProfileOption::Coordinated))
    }

    pub fn compute_profile(&mut self, v_peak: f64, v_eff_entry: f64, v_eff_exit: f64, t_min: f64) {
        let mut signum_entry = signum(v_peak - v_eff_entry);
        let mut signum_exit = signum(v_peak - v_eff_exit);
        if signum_entry == 0.0 {
            signum_entry = if signum_exit == 0.0 { 1.0 } else { signum_exit };
        }
        if signum_exit == 0.0 {
            signum_exit = signum_entry;
        }
        let dv_entry = v_peak - self.v[0];
        let dv_exit = self.v[7] - v_peak;
        self.t[0] = 0.0;
        self.t[SEGMENTS + 1] = 0.0;

        if self.is_constant_acceleration() {
            self.j[0] = 0.0;
            self.a[0] = signum_entry * self.a_max_entry;
            let t_accel_entry = dv_entry / self.a[0];
            self.t[1] = 0.0;
            self.v[1] = self.v[0];
            self.s[1] = self.s[0];
            self.t[2] = t_accel_entry;
            self.j[2] = 0.0;
            self.a[1] = self.a[0];
            self.v[2] = v_peak;
            self.s[2] = self.s[1] + self.v[1] * self.t[2] + 0.5 * self.a[1] * sq(self.t[2]);
            self.t[3] = 0.0;
            self.j[3] = 0.0;
            self.a[2] = self.a[1];
            self.v[3] = v_peak;
            self.s[3] = self.s[2];
            self.a[3] = 0.0;
            self.j[6] = 0.0;
            self.a[6] = -signum_exit * self.a_max_exit;
            let t_accel_exit = dv_exit / self.a[6];
            self.t[7] = 0.0;
            self.v[6] = self.v[7];
            self.s[6] = self.s[7];
            self.t[6] = t_accel_exit;
            self.j[5] = 0.0;
            self.a[5] = self.a[6];
            self.v[5] = v_peak;
            self.s[5] = self.s[6] - self.v[6] * self.t[6] + 0.5 * self.a[6] * sq(self.t[6]);
            self.t[5] = 0.0;
            self.j[4] = 0.0;
            self.a[4] = self.a[5];
            self.v[4] = v_peak;
            self.s[4] = self.s[5];
        } else if self.has_option(ProfileOption::SimplifiedSCurve) {
            let mut a_max_entry = self.a_max_entry;
            if dv_entry.abs() < EPS {
                a_max_entry = 0.0;
                self.j[0] = signum_entry * self.j_max;
            } else {
                if signum_entry * a_max_entry * a_max_entry / dv_entry > self.j_max {
                    a_max_entry = (dv_entry * self.j_max).abs().sqrt();
                }
                self.j[0] = a_max_entry * a_max_entry / dv_entry;
            }
            self.a[0] = 0.0;
            self.a[1] = signum_entry * a_max_entry;
            self.t[1] = self.a[1] / self.j[0];
            self.s[1] =
                self.s[0] + self.v[0] * self.t[1] + (1.0 / 6.0) * self.j[0] * cube(self.t[1]);
            self.v[1] = self.v[0] + 0.5 * self.j[0] * sq(self.t[1]);

            self.j[1] = 0.0;
            self.t[2] = 0.0;
            self.a[2] = self.a[1];
            self.v[2] = self.v[1];
            self.s[2] = self.s[1];

            self.j[2] = -self.j[0];
            self.t[3] = self.t[1];
            self.a[3] = 0.0;
            self.v[3] = v_peak;
            self.s[3] = self.s[2]
                + self.v[2] * self.t[3]
                + 0.5 * self.a[2] * sq(self.t[3])
                + (1.0 / 6.0) * self.j[2] * cube(self.t[3]);

            let mut a_max_exit = self.a_max_exit;
            if dv_exit.abs() < EPS {
                a_max_exit = 0.0;
                self.j[6] = signum_exit * self.j_max;
            } else {
                if -signum_exit * a_max_exit * a_max_exit / dv_exit > self.j_max {
                    a_max_exit = (dv_exit * self.j_max).abs().sqrt();
                }
                self.j[6] = -a_max_exit * a_max_exit / dv_exit;
            }
            self.a[7] = 0.0;
            self.a[6] = -signum_exit * a_max_exit;
            self.t[7] = -self.a[6] / self.j[6];
            self.v[6] = self.v[7] + 0.5 * self.j[6] * sq(self.t[7]);
            self.s[6] =
                self.s[7] - self.v[7] * self.t[7] - (1.0 / 6.0) * self.j[6] * cube(self.t[7]);

            self.j[5] = 0.0;
            self.t[6] = 0.0;
            self.a[5] = self.a[6];
            self.v[5] = self.v[6];
            self.s[5] = self.s[6];

            self.j[4] = -self.j[6];
            self.t[5] = self.t[7];
            self.a[4] = 0.0;
            self.v[4] = v_peak;
            self.s[4] = self.s[5] - self.v[5] * self.t[5] + 0.5 * self.a[5] * sq(self.t[5])
                - (1.0 / 6.0) * self.j[4] * cube(self.t[5]);
        } else {
            if !self.has_option(ProfileOption::UnconstrainedEntry) {
                let j0 = signum_entry * self.j_max;
                let t0_early = self.a[0] / j0;
                let v0_early = self.v[0] - self.a[0] * t0_early + 0.5 * j0 * sq(t0_early);
                let t1 = ((v_peak - v0_early) / j0).max(0.0).sqrt();
                let a1 = t1 * j0;
                let mut a_max_entry = self.a_max_entry;
                if a1.abs() < a_max_entry {
                    a_max_entry = a1.abs();
                }
                self.j[0] = j0;
                self.t[1] = (signum_entry * a_max_entry / j0 - t0_early).max(0.0);
                self.a[1] = self.a[0] + self.j[0] * self.t[1];
                self.s[1] = self.s[0]
                    + self.v[0] * self.t[1]
                    + 0.5 * self.a[0] * sq(self.t[1])
                    + (1.0 / 6.0) * self.j[0] * cube(self.t[1]);
                self.v[1] = self.v[0] + self.a[0] * self.t[1] + 0.5 * self.j[0] * sq(self.t[1]);

                self.a[2] = self.a[1];
                self.j[1] = 0.0;
                self.j[2] = -j0;
                self.t[3] = (0.0 - self.a[2]) / self.j[2];
                self.v[2] = v_peak + 0.5 * self.j[2] * sq(self.t[3]);
                self.t[2] = if self.a[2] == 0.0 {
                    0.0
                } else {
                    (self.v[2] - self.v[1]) / self.a[2]
                };
                self.s[2] = self.s[1] + self.v[1] * self.t[2] + 0.5 * self.a[1] * sq(self.t[2]);

                self.v[3] = v_peak;
                self.a[3] = 0.0;
                self.s[3] = self.s[2]
                    + self.v[2] * self.t[3]
                    + 0.5 * self.a[2] * sq(self.t[3])
                    + (1.0 / 6.0) * self.j[2] * cube(self.t[3]);
            }
            self.j[3] = 0.0;
            if !self.has_option(ProfileOption::UnconstrainedExit) {
                self.v[4] = v_peak;
                self.a[4] = 0.0;
                let j6 = signum_exit * self.j_max;
                let t7_late = -self.a[7] / j6;
                let v7_late = self.v[7] + self.a[7] * t7_late + 0.5 * j6 * sq(t7_late);
                let t6 = ((v_peak - v7_late) / j6).max(0.0).sqrt();
                let a6 = -t6 * j6;
                let mut a_max_exit = self.a_max_exit;
                if a6.abs() < a_max_exit {
                    a_max_exit = a6.abs();
                }
                self.j[4] = -j6;
                self.j[6] = j6;
                self.t[7] = (signum_exit * a_max_exit / self.j[6] - t7_late).max(0.0);
                self.a[6] = self.a[7] - self.j[6] * self.t[7];

                self.a[5] = self.a[6];
                self.t[5] = self.a[5] / self.j[4];
                self.v[5] = self.v[4] + 0.5 * self.j[4] * sq(self.t[5]);

                self.j[5] = 0.0;
                self.v[6] = self.v[7] - self.a[7] * self.t[7] + 0.5 * self.j[6] * sq(self.t[7]);
                self.t[6] = if self.a[6] == 0.0 {
                    0.0
                } else {
                    (self.v[6] - self.v[5]) / self.a[6]
                };

                self.s[6] = self.s[7] - self.v[7] * self.t[7] + 0.5 * self.a[7] * sq(self.t[7])
                    - (1.0 / 6.0) * self.j[6] * cube(self.t[7]);
                self.s[5] = self.s[6] - self.v[6] * self.t[6] + 0.5 * self.a[6] * sq(self.t[6]);
                self.s[4] = self.s[5] - self.v[5] * self.t[5] + 0.5 * self.a[5] * sq(self.t[5])
                    - (1.0 / 6.0) * self.j[4] * cube(self.t[5]);
            }
        }

        if self.has_option(ProfileOption::UnconstrainedEntry) {
            self.s[3] = self.s[0];
            self.v[3] = self.v[4];
            self.a[3] = 0.0;
            self.j[3] = 0.0;
            self.t[3] = 0.0;
            self.s[2] = self.s[0];
            self.v[2] = self.v[4];
            self.a[2] = 0.0;
            self.j[2] = 0.0;
            self.t[2] = 0.0;
            self.s[1] = self.s[0];
            self.v[1] = self.v[4];
            self.a[1] = 0.0;
            self.j[1] = 0.0;
            self.t[1] = 0.0;
            self.v[0] = self.v[4];
            self.a[0] = 0.0;
            self.j[0] = 0.0;
        }
        if self.has_option(ProfileOption::UnconstrainedExit) {
            self.s[4] = self.s[7];
            self.v[4] = self.v[3];
            self.a[4] = 0.0;
            self.j[4] = 0.0;
            self.s[5] = self.s[7];
            self.v[5] = self.v[3];
            self.a[5] = 0.0;
            self.j[5] = 0.0;
            self.t[5] = 0.0;
            self.s[6] = self.s[7];
            self.v[6] = self.v[3];
            self.a[6] = 0.0;
            self.j[6] = 0.0;
            self.t[6] = 0.0;
            self.v[7] = self.v[3];
            self.a[7] = 0.0;
            self.j[7] = 0.0;
            self.t[7] = 0.0;
        }

        if t_min > 0.0
            && self.v[4] == 0.0
            && self.s[4] != self.s[3]
            && (self.s[4] - self.s[3]).abs() < VTOL * 5.0 * t_min
            && !self.has_option(ProfileOption::SimplifiedSCurve)
        {
            if self.j[0] != 0.0 && self.j[1] == 0.0 {
                let t2 = self.t[2];
                let vm = self.v[1] + self.a[1] * t2 * 0.5;
                let dt = (self.s[4] - self.s[3]) / vm;
                if dt > 0.0 && dt < t_min {
                    let js = self.j[0];
                    let a_s = self.a[2];
                    let sqrt_term = (sq(dt) * sq(js)
                        + 2.0 * dt * sq(js) * t2
                        + sq(js) * sq(t2)
                        + 4.0 * a_s * dt * js)
                        .sqrt();
                    let t_s = [-(dt * js + sqrt_term) / js, -(dt * js - sqrt_term) / js];
                    for ts in t_s {
                        let dth = (ts - t2) / 2.0;
                        if dth > 0.0 && dth < self.t[1] + EPS && dth < self.t[3] + EPS {
                            self.t[1] -= dth;
                            self.a[1] = self.a[0] + self.j[0] * self.t[1];
                            self.v[1] =
                                self.v[0] + self.a[0] * self.t[1] + 0.5 * self.j[0] * sq(self.t[1]);
                            self.s[1] = self.s[0]
                                + self.v[0] * self.t[1]
                                + 0.5 * self.a[0] * sq(self.t[1])
                                + (1.0 / 6.0) * self.j[0] * cube(self.t[1]);

                            self.t[3] -= dth;
                            self.s[3] = self.s[4];
                            self.a[2] = self.a[3] - self.j[2] * self.t[3];
                            self.v[2] =
                                self.v[3] - self.a[3] * self.t[3] + 0.5 * self.j[2] * sq(self.t[3]);
                            self.s[2] = self.s[3] - self.v[3] * self.t[3]
                                + 0.5 * self.a[3] * sq(self.t[3])
                                - (1.0 / 6.0) * self.j[2] * cube(self.t[3]);

                            self.t[2] = (self.v[2] - self.v[1]) / self.a[1];
                        }
                    }
                }
            } else if self.is_constant_acceleration() {
                let mut ts = self.t[1] + self.t[2] + self.t[3];
                if ts > EPS {
                    let vm = (self.s[3] - self.s[0]) / ts;
                    let dt = (self.s[4] - self.s[3]) / vm;
                    if dt > 0.0 && dt < t_min {
                        ts += dt;
                        let a_s = (self.v[3] - self.v[0]) / ts;
                        self.a[0] = a_s;
                        self.t[1] = 0.0;
                        self.a[1] = a_s;
                        self.v[1] = self.v[0];
                        self.s[1] = self.s[0];
                        self.t[2] = ts;
                        self.a[2] = a_s;
                        self.v[2] = self.v[3];
                        self.s[2] = self.s[4];
                        self.t[3] = 0.0;
                        self.a[3] = 0.0;
                        self.s[3] = self.s[4];
                    }
                }
            }
            if self.s[4] != self.s[3] {
                if self.j[6] != 0.0 && self.j[5] == 0.0 {
                    let t6 = self.t[6];
                    let vm = self.v[5] + self.a[5] * t6 * 0.5;
                    let dt = (self.s[4] - self.s[3]) / vm;
                    if dt > 0.0 && dt < t_min {
                        let js = self.j[6];
                        let a_s = -self.a[6];
                        let sqrt_term = (sq(dt) * sq(js)
                            + 2.0 * dt * sq(js) * t6
                            + sq(js) * sq(t6)
                            + 4.0 * a_s * dt * js)
                            .sqrt();
                        let t_s = [-(dt * js + sqrt_term) / js, -(dt * js - sqrt_term) / js];
                        for ts in t_s {
                            let dth = (ts - t6) / 2.0;
                            if dth > 0.0 && dth < self.t[7] + EPS && dth < self.t[5] + EPS {
                                self.t[7] -= dth;
                                self.a[6] = self.a[7] - self.j[6] * self.t[7];
                                self.v[6] = self.v[7] - self.a[7] * self.t[7]
                                    + 0.5 * self.j[6] * sq(self.t[7]);
                                self.s[6] = self.s[7] - self.v[7] * self.t[7]
                                    + 0.5 * self.a[7] * sq(self.t[7])
                                    - (1.0 / 6.0) * self.j[6] * cube(self.t[7]);

                                self.t[5] -= dth;
                                self.s[4] = self.s[3];
                                self.a[5] = self.a[4] + self.j[4] * self.t[5];
                                self.v[5] = self.v[4]
                                    + self.a[4] * self.t[5]
                                    + 0.5 * self.j[4] * sq(self.t[5]);
                                self.s[5] = self.s[4]
                                    + self.v[4] * self.t[5]
                                    + 0.5 * self.a[4] * sq(self.t[5])
                                    + (1.0 / 6.0) * self.j[4] * cube(self.t[5]);

                                self.t[6] = (self.v[6] - self.v[5]) / self.a[5];
                            }
                        }
                    }
                } else if self.is_constant_acceleration() {
                    let mut ts = self.t[7] + self.t[6] + self.t[5];
                    if ts > EPS {
                        let vm = (self.s[7] - self.s[4]) / ts;
                        let dt = (self.s[4] - self.s[3]) / vm;
                        if dt > 0.0 && dt < t_min {
                            ts += dt;
                            let a_s = (self.v[7] - self.v[4]) / ts;
                            self.t[7] = 0.0;
                            self.a[6] = a_s;
                            self.v[6] = self.v[7];
                            self.s[6] = self.s[7];
                            self.t[6] = ts;
                            self.a[5] = a_s;
                            self.v[5] = self.v[4];
                            self.s[5] = self.s[3];
                            self.t[5] = 0.0;
                            self.a[4] = a_s;
                            self.s[4] = self.s[3];
                        }
                    }
                }
            }
        }

        if !(self.has_option(ProfileOption::UnconstrainedEntry)
            || self.has_option(ProfileOption::UnconstrainedExit)
            || self.has_option(ProfileOption::SimplifiedSCurve)
            || self.is_constant_acceleration())
            && signum(self.j[2]) != signum(self.j[4])
        {
            {
                let t_overlap;
                if self.v[4] == 0.0 && (self.s[3] - self.s[4]).abs() < EPS {
                    self.t[4] = 0.0;
                    let mut overlap = self.t[3].min(self.t[5]);
                    if t_min > 0.0 {
                        self.time = self.t.iter().sum();
                        overlap = overlap.min(self.time - t_min);
                    }
                    t_overlap = overlap;
                } else {
                    self.t[4] = (self.s[4] - self.s[3]) / self.v[4];
                    t_overlap = -self.t[4];
                }
                if t_overlap > 0.0
                    && t_overlap.is_finite()
                    && self.t[3] + EPS > t_overlap
                    && self.t[5] + EPS > t_overlap
                {
                    {
                        self.t[3] -= t_overlap;
                        self.j[3] = 0.0;
                        self.a[3] = self.a[2] + self.j[2] * self.t[3];
                        self.v[3] =
                            self.v[2] + self.a[2] * self.t[3] + 0.5 * self.j[2] * sq(self.t[3]);
                        self.s[3] = self.s[2]
                            + self.v[2] * self.t[3]
                            + 0.5 * self.a[2] * sq(self.t[3])
                            + (1.0 / 6.0) * self.j[2] * cube(self.t[3]);

                        self.t[4] = t_overlap;
                        self.a[4] = self.a[3];
                        self.v[4] = self.v[3] + self.a[3] * self.t[4];
                        self.s[4] =
                            self.s[3] + self.v[3] * self.t[4] + 0.5 * self.a[3] * sq(self.t[4]);

                        self.t[5] -= t_overlap;
                    }
                }
            }
        }

        self.compute_time(t_min);
        self.compute_bounds();
        self.eval += 1;
    }

    fn compute_time(&mut self, t_min: f64) {
        let mut adjust_min_time = false;
        if self.a[3] == 0.0 {
            if self.v[4] == 0.0 && (self.s[3] - self.s[4]).abs() < EPS {
                self.t[4] = 0.0;
                adjust_min_time = true;
            } else {
                self.t[4] = (self.s[4] - self.s[3]) / self.v[4];
            }
        }
        self.time = self.t.iter().sum();
        if adjust_min_time && t_min > self.time {
            self.t[4] = t_min - self.time;
            self.time = t_min;
        }
    }

    pub fn get_forward_crossing_time(&self, s_cross: f64, half_profile: bool) -> Option<f64> {
        let mut t_seg = self.t[0];
        if half_profile {
            let signum_value = signum(self.v[4]);
            if signum_value * s_cross >= signum_value * self.s[3] {
                for i in 1..=3 {
                    t_seg += self.t[i];
                }
                return Some(t_seg);
            }
        }
        for i in 1..=(if half_profile { 3 } else { SEGMENTS }) {
            if let Some(ts) = self.get_segment_crossing_time(s_cross, t_seg, i, true) {
                return Some(ts);
            }
            t_seg += self.t[i];
        }
        None
    }

    pub fn get_backward_crossing_time(&self, s_cross: f64, half_profile: bool) -> Option<f64> {
        let mut t_seg = self.time - self.t[SEGMENTS + 1];
        if half_profile {
            let signum_value = signum(self.v[4]);
            if signum_value * s_cross <= signum_value * self.s[4] {
                for i in (5..=SEGMENTS).rev() {
                    t_seg -= self.t[i];
                }
                return Some(t_seg);
            }
        }
        for i in (if half_profile { 4 } else { 1 }..=SEGMENTS).rev() {
            t_seg -= self.t[i];
            if let Some(ts) = self.get_segment_crossing_time(s_cross, t_seg, i, false) {
                return Some(ts);
            }
        }
        None
    }

    fn get_segment_crossing_time(
        &self,
        s_cross: f64,
        t_seg: f64,
        i: usize,
        forward: bool,
    ) -> Option<f64> {
        let ti = self.t[i];
        let j = self.j[i - 1];
        if !forward && (self.s[i] - s_cross).abs() < EPS {
            if i == SEGMENTS {
                return Some(self.time);
            }
            return Some(t_seg + ti);
        } else if (self.s[i - 1] - s_cross).abs() < EPS {
            if i == 1 {
                return Some(0.0);
            }
            return Some(t_seg);
        } else if forward && (self.s[i] - s_cross).abs() < EPS {
            if i == SEGMENTS {
                return Some(self.time);
            }
            return Some(t_seg + ti);
        } else if j != 0.0 {
            let s0 = self.s[i - 1];
            let ds = s_cross - s0;
            let v0 = self.v[i - 1];
            let a0 = self.a[i - 1];
            let a02 = a0 * a0;
            let mut sq_arg = a02 - 2.0 * j * v0;
            if sq_arg < 0.0 && sq_arg > -EPS {
                sq_arg = 0.0;
            }
            let s_term = sq_arg.sqrt();
            let ti0: f64 = 0.0;
            let ti1 = ti0.max(ti.min(-(a0 + s_term) / j));
            let ti2 = ti0.max(ti.min(-(a0 - s_term) / j));
            let f = |t: f64| -ds + v0 * t + 0.5 * a0 * sq(t) + (1.0 / 6.0) * j * cube(t);
            let g = |t: f64| v0 + a0 * t + 0.5 * j * sq(t);
            let (ti1, ti2) = if ti1 > ti2 { (ti2, ti1) } else { (ti1, ti2) };
            let intervals: [(f64, f64); 3] = if forward {
                [(ti0, ti1), (ti1, ti2), (ti2, ti)]
            } else {
                [(ti2, ti), (ti1, ti2), (ti0, ti1)]
            };
            for (start, end) in intervals {
                if start < end {
                    if let Some(ts) = newton_solve(start, end, f, g, true) {
                        return Some(ts + t_seg);
                    }
                }
            }
        } else if self.a[i - 1] != 0.0 {
            let ds = s_cross - self.s[i - 1];
            let v0 = self.v[i - 1];
            let v02 = v0 * v0;
            let a0 = self.a[i - 1];
            let r_term = 2.0 * a0 * ds + v02;
            if r_term >= 0.0 {
                let s_term = (2.0 * a0 * ds + v02).sqrt();
                let mut ts1 = -(v0 + s_term) / a0;
                let mut ts2 = -(v0 - s_term) / a0;
                if (ts1 > ts2) ^ forward {
                    std::mem::swap(&mut ts1, &mut ts2);
                }
                if ts1 >= 0.0 && ts1 < ti {
                    return Some(ts1 + t_seg);
                } else if ts2 >= 0.0 && ts2 < ti {
                    return Some(ts2 + t_seg);
                }
            }
        } else if self.v[i - 1] != 0.0 {
            let ds = s_cross - self.s[i - 1];
            let v0 = self.v[i - 1];
            let ts = ds / v0;
            if ts > 0.0 && ts < ti {
                return Some(ts + t_seg);
            }
        }
        None
    }

    pub fn compute_bounds(&mut self) {
        if self.s[0] <= self.s[SEGMENTS] {
            self.s_bound0 = self.s[0];
            self.t_s_bound0 = 0.0;
            self.s_bound1 = self.s[SEGMENTS];
            self.t_s_bound1 = self.time;
        } else {
            self.s_bound0 = self.s[SEGMENTS];
            self.t_s_bound0 = self.time;
            self.s_bound1 = self.s[0];
            self.t_s_bound1 = 0.0;
        }
        self.v_bound0 = self.v[0];
        self.v_bound1 = self.v[0];
        self.t_v_bound0 = 0.0;
        self.t_v_bound1 = 0.0;
        self.a_bound0 = self.a[0];
        self.a_bound1 = self.a[0];
        self.t_a_bound0 = 0.0;
        self.t_a_bound1 = 0.0;

        let mut t_seg = self.t[0];
        for i in 1..=SEGMENTS {
            if self.j[i - 1] != 0.0 {
                let dt = (sq(self.a[i - 1]) - 2.0 * self.v[i - 1] * self.j[i - 1]).sqrt();
                for t_cross in [
                    -(self.a[i - 1] + dt) / self.j[i - 1],
                    -(self.a[i - 1] - dt) / self.j[i - 1],
                ] {
                    if t_cross >= 0.0 && t_cross <= self.t[i] {
                        let s_extreme = self.s[i - 1]
                            + self.v[i - 1] * t_cross
                            + 0.5 * self.a[i - 1] * sq(t_cross)
                            + (1.0 / 6.0) * self.j[i - 1] * cube(t_cross);
                        if s_extreme < self.s_bound0 {
                            self.s_bound0 = s_extreme;
                            self.t_s_bound0 = t_seg + t_cross;
                        }
                        if s_extreme > self.s_bound1 {
                            self.s_bound1 = s_extreme;
                            self.t_s_bound1 = t_seg + t_cross;
                        }
                    }
                }
                let t_cross = -self.a[i - 1] / self.j[i - 1];
                if t_cross >= 0.0 && t_cross <= self.t[i] {
                    let v_extreme =
                        self.v[i - 1] + self.a[i - 1] * t_cross + 0.5 * self.j[i - 1] * sq(t_cross);
                    if v_extreme < self.v_bound0 {
                        self.v_bound0 = v_extreme;
                        self.t_v_bound0 = t_seg + t_cross;
                    }
                    if v_extreme > self.v_bound1 {
                        self.v_bound1 = v_extreme;
                        self.t_v_bound1 = t_seg + t_cross;
                    }
                }
            } else if self.a[i] != 0.0 {
                let t_cross = -self.v[i - 1] / self.a[i - 1];
                if t_cross >= 0.0 && t_cross <= self.t[i] {
                    let s_extreme =
                        self.s[i - 1] + self.v[i - 1] * t_cross + 0.5 * self.a[i - 1] * sq(t_cross);
                    if s_extreme < self.s_bound0 {
                        self.s_bound0 = s_extreme;
                        self.t_s_bound0 = t_seg + t_cross;
                    }
                    if s_extreme > self.s_bound1 {
                        self.s_bound1 = s_extreme;
                        self.t_s_bound1 = t_seg + t_cross;
                    }
                }
            }
            t_seg += self.t[i];
            if self.s[i] < self.s_bound0 {
                self.s_bound0 = self.s[i];
                self.t_s_bound0 = t_seg;
            }
            if self.s[i] > self.s_bound1 {
                self.s_bound1 = self.s[i];
                self.t_s_bound1 = t_seg;
            }
            if self.v[i] < self.v_bound0 {
                self.v_bound0 = self.v[i];
                self.t_v_bound0 = t_seg;
            }
            if self.v[i] > self.v_bound1 {
                self.v_bound1 = self.v[i];
                self.t_v_bound1 = t_seg;
            }
            if self.a[i] < self.a_bound0 {
                self.a_bound0 = self.a[i];
                self.t_a_bound0 = t_seg;
            }
            if self.a[i] > self.a_bound1 {
                self.a_bound1 = self.a[i];
                self.t_a_bound1 = t_seg;
            }
        }
    }

    pub fn get_effective_entry_velocity(&self, j_max: f64) -> f64 {
        if self.has_option(ProfileOption::UnconstrainedEntry) {
            0.0
        } else if self.is_constant_acceleration() {
            self.v[0]
        } else {
            let j_entry = if self.a[0] == 0.0 {
                1.0
            } else {
                -signum(self.a[0])
            } * j_max;
            let t_entry = -self.a[0] / j_entry;
            self.v[0] + self.a[0] * t_entry + 0.5 * j_entry * sq(t_entry)
        }
    }

    pub fn get_effective_exit_velocity(&self, j_max: f64) -> f64 {
        if self.has_option(ProfileOption::UnconstrainedExit) {
            0.0
        } else if self.is_constant_acceleration() {
            self.v[SEGMENTS]
        } else {
            let j_exit = if self.a[SEGMENTS] == 0.0 {
                1.0
            } else {
                signum(self.a[SEGMENTS])
            } * j_max;
            let t_exit = -self.a[SEGMENTS] / j_exit;
            self.v[SEGMENTS] + self.a[SEGMENTS] * t_exit + 0.5 * j_exit * sq(t_exit)
        }
    }

    pub fn is_supporting_uncoordinated(&self) -> bool {
        !(self.has_option(ProfileOption::SimplifiedSCurve)
            || self.has_option(ProfileOption::RestrictToCoordinated))
    }
}

fn newton_solve<F, G>(x0: f64, x1: f64, f: F, g: G, zeroes: bool) -> Option<f64>
where
    F: Fn(f64) -> f64,
    G: Fn(f64) -> f64,
{
    let mut x = (x0 + x1) * 0.5;
    let mut escape_neg = 0u32;
    let mut escape_pos = 0u32;
    for _ in 0..ITERATIONS {
        let y = f(x);
        let dydt = g(x);
        if dydt.abs() < TTOL {
            return None;
        }
        let xn = x0.max(x1.min(x - y / dydt));
        if xn <= x0 {
            escape_neg += 1;
            if escape_neg > 1 {
                return None;
            }
            escape_pos = 0;
        } else if xn >= x1 {
            escape_pos += 1;
            if escape_pos > 1 {
                return None;
            }
            escape_neg = 0;
        } else {
            escape_neg = 0;
            escape_pos = 0;
            if zeroes {
                if y.abs() <= TTOL {
                    x = xn;
                    break;
                }
            } else if (xn - x).abs() <= TTOL {
                x = xn;
                break;
            }
        }
        x = xn;
    }
    Some(x)
}

/// A path of coordinated motion-profile moves, mirroring `AbstractMotionPath`.
pub trait MotionPath {
    fn size(&self) -> usize;
    fn profiles(&self, index: usize) -> &[MotionProfile];
    fn profiles_mut(&mut self, index: usize) -> &mut [MotionProfile];
}

/// Solve and optimize a motion path with Java's default heuristics.
pub fn solve_path(path: &mut impl MotionPath) -> Result<()> {
    solve_path_with(path, APPROXIMATION, PATH_ITERATIONS)
}

/// Solve and optimize a motion path.
pub fn solve_path_with(
    path: &mut impl MotionPath,
    approximation: f64,
    iterations: usize,
) -> Result<()> {
    let size = path.size();
    if size == 0 {
        return Ok(());
    }
    let last = size - 1;
    let mut lead_axis = vec![0usize; size];
    let mut unit_vector: Vec<Vec<f64>> = vec![Vec::new(); size];
    let mut colinear_with_prev = vec![0i32; size];
    let mut simplified = vec![false; size];
    let mut prev_profiles0: Option<Vec<MotionProfile>> = None;

    for i in 0..size {
        let current = path.profiles(i).to_vec();
        if current.is_empty() {
            return Ok(());
        }
        let uv = MotionProfile::get_unit_vector(&current);
        lead_axis[i] = MotionProfile::get_lead_axis_index(&uv);
        let mut is_simplified = false;
        for profile in &current {
            if !profile.is_empty() {
                is_simplified |= !profile.is_supporting_uncoordinated();
            }
        }
        simplified[i] = is_simplified;
        if i > 0 {
            let prev = prev_profiles0.as_ref().unwrap();
            let junction_cosine = MotionProfile::dot_product(&unit_vector[i - 1], &uv);
            let lead = lead_axis[i];
            if lead == lead_axis[i - 1]
                && simplified[i] == simplified[i - 1]
                && (current[lead].velocity_max() - prev[lead].velocity_max()).abs() < VTOL
                && (current[lead].entry_acceleration_max() - prev[lead].entry_acceleration_max())
                    .abs()
                    < ATOL
                && (current[lead].exit_acceleration_max() - prev[lead].exit_acceleration_max())
                    .abs()
                    < ATOL
            {
                colinear_with_prev[i] = if junction_cosine >= 1.0 - EPS {
                    1
                } else if junction_cosine <= -1.0 + EPS {
                    -1
                } else {
                    0
                };
            }
        }
        unit_vector[i] = uv;
        {
            let profiles = path.profiles_mut(i);
            if MotionProfile::is_coordinated(profiles) {
                let lead = lead_axis[i];
                if profiles[lead].assert_solved() {
                    MotionProfile::coordinate_profiles(profiles);
                }
            } else {
                let mut sync = false;
                for profile in profiles.iter_mut() {
                    sync = profile.assert_solved() || sync;
                }
                if sync {
                    MotionProfile::synchronize_profiles(profiles);
                }
            }
            for profile in profiles.iter_mut() {
                profile.initial_time = profile.time;
            }
        }
        prev_profiles0 = Some(path.profiles(i).to_vec());
    }

    for iteration in 0..iterations {
        let mut i_next;
        let mut has_uncoordinated = false;
        let mut i = 0;
        while i <= last {
            i_next = i + 1;
            let profiles_i = path.profiles(i).to_vec();
            if simplified[i] {
                let lead = lead_axis[i];
                let profiles = path.profiles_mut(i);
                if profiles[lead].assert_solved() {
                    MotionProfile::coordinate_profiles(profiles);
                }
            } else if MotionProfile::is_coordinated(&profiles_i) {
                let lead = lead_axis[i];
                let mut solver_profile = profiles_i[lead].clone();
                let mut exit_profiles = profiles_i.clone();
                for (j, colinear) in colinear_with_prev
                    .iter()
                    .enumerate()
                    .skip(i + 1)
                    .take(last - i)
                {
                    let seq_profiles = path.profiles(j).to_vec();
                    if !(MotionProfile::is_coordinated(&seq_profiles) && *colinear == 1) {
                        break;
                    }
                    solver_profile.s[SEGMENTS] = seq_profiles[lead].s[SEGMENTS];
                    solver_profile.v[SEGMENTS] = seq_profiles[lead].v[SEGMENTS];
                    solver_profile.a[SEGMENTS] = seq_profiles[lead].a[SEGMENTS];
                    i_next = j + 1;
                    exit_profiles = seq_profiles;
                }
                let prev_profiles = if i > 0 {
                    Some(path.profiles(i - 1).to_vec())
                } else {
                    None
                };
                let next_profiles = if i_next <= last {
                    Some(path.profiles(i_next).to_vec())
                } else {
                    None
                };
                if iteration > 0 {
                    control_overshoot(
                        prev_profiles.as_deref(),
                        &profiles_i,
                        &exit_profiles,
                        next_profiles.as_deref(),
                        lead,
                        &mut solver_profile,
                        approximation,
                    );
                } else {
                    let mut expand_entry = false;
                    let mut expand_exit = false;
                    if let Some(prev) = &prev_profiles {
                        if !MotionProfile::is_coordinated(prev) {
                            if unit_vector[i][lead] > 0.0 {
                                if prev[lead].s_min.is_finite() {
                                    solver_profile.s[0] = prev[lead].s_min;
                                } else {
                                    expand_entry = true;
                                }
                            } else if prev[lead].s_max.is_finite() {
                                solver_profile.s[0] = prev[lead].s_max;
                            } else {
                                expand_entry = true;
                            }
                        }
                        solver_profile.v[0] = 0.0;
                        solver_profile.a[0] = 0.0;
                    }
                    if let Some(next) = &next_profiles {
                        if !MotionProfile::is_coordinated(next) {
                            if unit_vector[i][lead] < 0.0 {
                                if next[lead].s_min.is_finite() {
                                    solver_profile.s[SEGMENTS] = next[lead].s_min;
                                } else {
                                    expand_exit = true;
                                }
                            } else if next[lead].s_max.is_finite() {
                                solver_profile.s[SEGMENTS] = next[lead].s_max;
                            } else {
                                expand_exit = true;
                            }
                        }
                        solver_profile.v[SEGMENTS] = 0.0;
                        solver_profile.a[SEGMENTS] = 0.0;
                    }
                    if i_next > last && solver_profile.has_option(ProfileOption::Jog) {
                        expand_exit = true;
                        solver_profile.v[SEGMENTS] = 0.0;
                        solver_profile.a[SEGMENTS] = 0.0;
                    }
                    if expand_entry || expand_exit {
                        solver_profile.solve_by_expansion(
                            signum(unit_vector[i][lead]),
                            expand_entry,
                            expand_exit,
                        );
                    } else {
                        solver_profile.solve();
                    }
                }
                let mut t0 = solver_profile
                    .get_forward_crossing_time(profiles_i[lead].s[0], false)
                    .context("motion path entry crossing time missing")?;
                for j in i..i_next {
                    let seq_profiles = path.profiles(j).to_vec();
                    let t1 = solver_profile
                        .get_forward_crossing_time(seq_profiles[lead].s[SEGMENTS], false)
                        .context("motion path exit crossing time missing")?;
                    let seq = path.profiles_mut(j);
                    seq[lead].extract_profile_section_from(&solver_profile, t0, t1);
                    MotionProfile::coordinate_profiles_to_lead(seq, lead);
                    t0 = t1;
                }
            } else {
                let profiles = path.profiles_mut(i);
                for profile in profiles.iter_mut() {
                    profile.clear_option(ProfileOption::Solved);
                    profile.set_time_min(0.0);
                }
                has_uncoordinated = true;
            }
            i = i_next;
        }

        while has_uncoordinated {
            has_uncoordinated = false;
            for i in 0..size {
                let profiles_i = path.profiles(i).to_vec();
                if MotionProfile::is_coordinated(&profiles_i) {
                    continue;
                }
                let prev_profiles = if i > 0 {
                    Some(path.profiles(i - 1).to_vec())
                } else {
                    None
                };
                let next_profiles = if i < last {
                    Some(path.profiles(i + 1).to_vec())
                } else {
                    None
                };
                let mut has_solved = false;
                {
                    let profiles = path.profiles_mut(i);
                    for axis in 0..profiles.len() {
                        if !profiles[axis].has_option(ProfileOption::Solved) {
                            let mut solve = false;
                            if let Some(prev) = &prev_profiles {
                                if prev[axis].has_option(ProfileOption::Solved) {
                                    profiles[axis].v[0] = prev[axis].v[SEGMENTS];
                                    profiles[axis].a[0] = prev[axis].a[SEGMENTS];
                                    solve = true;
                                }
                            } else {
                                solve = true;
                            }
                            if let Some(next) = &next_profiles {
                                if next[axis].has_option(ProfileOption::Solved) {
                                    profiles[axis].v[SEGMENTS] = next[axis].v[0];
                                    profiles[axis].a[SEGMENTS] = next[axis].a[0];
                                    solve = true;
                                }
                            } else {
                                solve = true;
                            }
                            if solve {
                                profiles[axis].solve();
                                has_solved = true;
                            } else {
                                has_uncoordinated = true;
                            }
                        }
                    }
                    if has_solved {
                        MotionProfile::synchronize_profiles(profiles);
                    }
                }
            }
        }
    }
    Ok(())
}

fn control_overshoot(
    prev_profiles: Option<&[MotionProfile]>,
    entry_profiles: &[MotionProfile],
    exit_profiles: &[MotionProfile],
    next_profiles: Option<&[MotionProfile]>,
    axis: usize,
    solver_profile: &mut MotionProfile,
    approximation: f64,
) -> bool {
    let mut changed = false;
    let minf: f64 = 0.0;
    if entry_profiles[axis].has_option(ProfileOption::CroppedEntry) {
        solver_profile.s[0] = entry_profiles[axis].s_entry_control;
        if let Some(prev) = prev_profiles {
            if !MotionProfile::is_coordinated(prev) {
                let t_delta_outer = prev[axis].time - prev[axis].initial_time;
                let t_control = entry_profiles[axis].t_entry_control;
                if t_control != 0.0 {
                    let factor = minf.max(
                        ((t_control - t_delta_outer * approximation * 0.5) / t_control).min(1.0),
                    );
                    let s_control = entry_profiles[axis].s_entry_control - prev[axis].s[SEGMENTS];
                    solver_profile.s[0] = prev[axis].s[SEGMENTS] + s_control * factor * factor;
                    changed = true;
                }
            }
        }
        solver_profile.v[0] = 0.0;
        solver_profile.a[0] = 0.0;
    }
    if exit_profiles[axis].has_option(ProfileOption::CroppedExit) {
        solver_profile.s[SEGMENTS] = exit_profiles[axis].s_exit_control;
        if let Some(next) = next_profiles {
            if !MotionProfile::is_coordinated(next) {
                let t_delta_outer = next[axis].time - next[axis].initial_time;
                let t_control = exit_profiles[axis].t_exit_control;
                if t_control != 0.0 {
                    let factor = minf.max(
                        ((t_control - t_delta_outer * approximation * 0.5) / t_control).min(1.0),
                    );
                    let s_control = exit_profiles[axis].s_exit_control - next[axis].s[0];
                    solver_profile.s[SEGMENTS] = next[axis].s[0] + s_control * factor * factor;
                    changed = true;
                }
            }
        }
        solver_profile.v[SEGMENTS] = 0.0;
        solver_profile.a[SEGMENTS] = 0.0;
    }
    solver_profile.solve();
    changed
}

/// Validate path continuity and every profile's error state.
pub fn validate_path(path: &impl MotionPath, title: &str) -> Result<()> {
    let mut prev_profiles: Option<Vec<MotionProfile>> = None;
    let s_err = EPS.sqrt();
    let v_err = VTOL * 0.1;
    let a_err = ATOL * 0.1;
    for i in 0..path.size() {
        let profiles = path.profiles(i).to_vec();
        for (axis, profile) in profiles.iter().enumerate() {
            if let Some(error) = profile.check_validity() {
                bail!("{title}: axis {axis} move {i} profile error {error:?}");
            }
        }
        for axis in 0..profiles.len() {
            if let Some(prev) = &prev_profiles {
                if MotionProfile::mismatch(profiles[axis].s[0], prev[axis].s[SEGMENTS], s_err) {
                    bail!("{title}: axis {axis} location discontinuous into move {i}");
                }
                if MotionProfile::mismatch(profiles[axis].v[0], prev[axis].v[SEGMENTS], v_err) {
                    bail!("{title}: axis {axis} velocity discontinuous into move {i}");
                }
                if !profiles[axis].is_constant_acceleration()
                    && MotionProfile::mismatch(profiles[axis].a[0], prev[axis].a[SEGMENTS], a_err)
                {
                    bail!("{title}: axis {axis} acceleration discontinuous into move {i}");
                }
            } else {
                ensure!(
                    profiles[axis].v[0] == 0.0,
                    "{title}: axis {axis} v[0] is not zero"
                );
                ensure!(
                    profiles[axis].is_constant_acceleration() || profiles[axis].a[0] == 0.0,
                    "{title}: axis {axis} a[0] is not zero"
                );
            }
        }
        prev_profiles = Some(profiles);
    }
    Ok(())
}

/// Collected profile validity errors across a path.
pub fn path_profile_errors(path: &impl MotionPath) -> Vec<(usize, usize, ErrorState)> {
    let mut errors = Vec::new();
    for i in 0..path.size() {
        for (axis, profile) in path.profiles(i).iter().enumerate() {
            if let Some(error) = profile.check_validity() {
                errors.push((i, axis, error));
            }
        }
    }
    errors
}

const NULL_PLANNER_CLASS: &str = "org.openpnp.machine.reference.driver.NullMotionPlanner";
const ADVANCED_PLANNER_CLASS: &str =
    "org.openpnp.machine.reference.driver.ReferenceAdvancedMotionPlanner";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionPlannerKind {
    Null,
    Advanced,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlannerLocation {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub rotation: f64,
    pub units: LengthUnit,
}

impl Default for PlannerLocation {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            rotation: 0.0,
            units: LengthUnit::Millimeters,
        }
    }
}

impl PlannerLocation {
    fn parse(node: Element<'_, '_>) -> Result<Self> {
        let units = match node.attribute("units") {
            Some(value) => LengthUnit::parse(value)
                .with_context(|| format!("invalid motion planner location units {value:?}"))?,
            None => LengthUnit::Millimeters,
        };
        let location = Self {
            x: xml::number_attr(node, "x", 0.0)?,
            y: xml::number_attr(node, "y", 0.0)?,
            z: xml::number_attr(node, "z", 0.0)?,
            rotation: xml::number_attr(node, "rotation", 0.0)?,
            units,
        };
        location.validate()?;
        Ok(location)
    }

    fn validate(self) -> Result<()> {
        ensure!(
            self.x.is_finite()
                && self.y.is_finite()
                && self.z.is_finite()
                && self.rotation.is_finite(),
            "motion planner location is not finite"
        );
        Ok(())
    }
}

/// Typed `<motion-planner>` configuration saved in `machine.xml`.
#[derive(Clone, Debug, PartialEq)]
pub struct MotionPlannerConfig {
    pub class_name: String,
    pub kind: MotionPlannerKind,
    pub maximum_plan_history: f64,
    pub allow_continuous_motion: bool,
    pub allow_uncoordinated: bool,
    pub diagnostics_enabled: bool,
    pub interpolation_retiming: bool,
    pub minimum_speed: f64,
    pub show_approximation: bool,
    pub start_location: PlannerLocation,
    pub mid_location_1: PlannerLocation,
    pub mid_location_2: PlannerLocation,
    pub end_location: PlannerLocation,
    pub to_mid_1_speed: f64,
    pub to_mid_2_speed: f64,
    pub to_end_speed: f64,
    pub start_location_enabled: bool,
    pub mid_1_location_enabled: bool,
    pub mid_2_location_enabled: bool,
    pub end_location_enabled: bool,
    pub to_mid_1_safe_z: bool,
    pub to_mid_2_safe_z: bool,
    pub to_end_safe_z: bool,
}

impl Default for MotionPlannerConfig {
    fn default() -> Self {
        Self {
            class_name: NULL_PLANNER_CLASS.to_owned(),
            kind: MotionPlannerKind::Null,
            maximum_plan_history: 60.0,
            allow_continuous_motion: false,
            allow_uncoordinated: false,
            diagnostics_enabled: false,
            interpolation_retiming: true,
            minimum_speed: 0.05,
            show_approximation: true,
            start_location: PlannerLocation::default(),
            mid_location_1: PlannerLocation::default(),
            mid_location_2: PlannerLocation::default(),
            end_location: PlannerLocation::default(),
            to_mid_1_speed: 1.0,
            to_mid_2_speed: 1.0,
            to_end_speed: 1.0,
            start_location_enabled: false,
            mid_1_location_enabled: false,
            mid_2_location_enabled: false,
            end_location_enabled: false,
            to_mid_1_safe_z: true,
            to_mid_2_safe_z: true,
            to_end_safe_z: true,
        }
    }
}

impl MotionPlannerConfig {
    /// Load the saved planner configuration from a `machine.xml` file.
    pub fn load(machine_xml: impl AsRef<Path>) -> Result<Self> {
        xml::read(machine_xml.as_ref(), "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing <machine> element")?;
            Self::from_machine(machine)
        })
    }

    /// Parse the saved planner configuration from machine XML source.
    pub fn from_source(source: &str) -> Result<Self> {
        xml::parse_source(
            Path::new("machine.xml"),
            source,
            "openpnp-machine",
            |root| {
                let machine = xml::child(root, "machine").context("missing <machine> element")?;
                Self::from_machine(machine)
            },
        )
    }

    fn from_machine(machine: Element<'_, '_>) -> Result<Self> {
        let entry = xml::child(machine, "motion-planner");
        match entry {
            Some(entry) => Self::parse_entry(entry),
            None => Ok(Self::default()),
        }
    }

    fn parse_entry(entry: Element<'_, '_>) -> Result<Self> {
        let class_name = entry
            .attribute("class")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(NULL_PLANNER_CLASS)
            .to_owned();
        let short_name = class_name.rsplit('.').next().unwrap_or(&class_name);
        let kind = match short_name {
            "NullMotionPlanner" => MotionPlannerKind::Null,
            "ReferenceAdvancedMotionPlanner" => MotionPlannerKind::Advanced,
            _ => MotionPlannerKind::Unknown,
        };
        let bool_any = |names: &[&str], default: bool| -> Result<bool> {
            for name in names {
                if let Some(value) = entry.attribute(*name) {
                    return xml::boolean(value).with_context(|| format!("invalid {name}"));
                }
            }
            Ok(default)
        };
        let number_any = |names: &[&str], default: f64| -> Result<f64> {
            for name in names {
                if let Some(value) = entry.attribute(*name) {
                    let value = value
                        .trim()
                        .parse::<f64>()
                        .with_context(|| format!("invalid {name} {value:?}"))?;
                    ensure!(value.is_finite(), "non-finite {name}");
                    return Ok(value);
                }
            }
            Ok(default)
        };
        let location = |names: &[&str]| -> Result<PlannerLocation> {
            for name in names {
                if let Some(node) = xml::child(entry, name) {
                    return PlannerLocation::parse(node);
                }
            }
            Ok(PlannerLocation::default())
        };
        let config = Self {
            class_name,
            kind,
            maximum_plan_history: number_any(
                &["maximum-plan-history", "maximumPlanHistory"],
                60.0,
            )?,
            allow_continuous_motion: bool_any(
                &["allow-continuous-motion", "allowContinuousMotion"],
                false,
            )?,
            allow_uncoordinated: bool_any(&["allow-uncoordinated", "allowUncoordinated"], false)?,
            diagnostics_enabled: bool_any(&["diagnostics-enabled", "diagnosticsEnabled"], false)?,
            interpolation_retiming: bool_any(
                &["interpolation-retiming", "interpolationRetiming"],
                true,
            )?,
            minimum_speed: number_any(&["minimum-speed", "minimumSpeed"], 0.05)?,
            show_approximation: bool_any(&["show-approximation", "showApproximation"], true)?,
            start_location: location(&["start-location", "startLocation"])?,
            mid_location_1: location(&["mid-location-1", "midLocation1"])?,
            mid_location_2: location(&["mid-location-2", "midLocation2"])?,
            end_location: location(&["end-location", "endLocation"])?,
            to_mid_1_speed: number_any(&["to-mid-1-speed", "toMid1Speed"], 1.0)?,
            to_mid_2_speed: number_any(&["to-mid-2-speed", "toMid2Speed"], 1.0)?,
            to_end_speed: number_any(&["to-end-speed", "toEndSpeed"], 1.0)?,
            start_location_enabled: bool_any(
                &["start-location-enabled", "startLocationEnabled"],
                false,
            )?,
            mid_1_location_enabled: bool_any(
                &["mid-1-location-enabled", "mid1LocationEnabled"],
                false,
            )?,
            mid_2_location_enabled: bool_any(
                &["mid-2-location-enabled", "mid2LocationEnabled"],
                false,
            )?,
            end_location_enabled: bool_any(&["end-location-enabled", "endLocationEnabled"], false)?,
            to_mid_1_safe_z: bool_any(&["to-mid-1-safe-z", "toMid1SafeZ"], true)?,
            to_mid_2_safe_z: bool_any(&["to-mid-2-safe-z", "toMid2SafeZ"], true)?,
            to_end_safe_z: bool_any(&["to-end-safe-z", "toEndSafeZ"], true)?,
        };
        config.validate()?;
        Ok(config)
    }

    pub fn is_null(&self) -> bool {
        self.kind == MotionPlannerKind::Null
    }

    pub fn is_advanced(&self) -> bool {
        self.kind == MotionPlannerKind::Advanced
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(!self.class_name.trim().is_empty(), "planner class is empty");
        ensure!(
            self.maximum_plan_history.is_finite() && self.maximum_plan_history > 0.0,
            "maximum-plan-history must be positive"
        );
        ensure!(
            self.minimum_speed.is_finite() && self.minimum_speed >= 0.0,
            "minimum-speed must not be negative"
        );
        for (name, speed) in [
            ("to-mid-1-speed", self.to_mid_1_speed),
            ("to-mid-2-speed", self.to_mid_2_speed),
            ("to-end-speed", self.to_end_speed),
        ] {
            ensure!(
                speed.is_finite() && speed >= 0.0,
                "{name} must not be negative"
            );
        }
        self.start_location.validate()?;
        self.mid_location_1.validate()?;
        self.mid_location_2.validate()?;
        self.end_location.validate()?;
        Ok(())
    }

    /// Short human-readable summary for the desktop machine panel.
    pub fn summary(&self) -> String {
        match self.kind {
            MotionPlannerKind::Null => "NullMotionPlanner".to_owned(),
            MotionPlannerKind::Advanced => format!(
                "ReferenceAdvancedMotionPlanner (plan history {} s, continuous motion {}, uncoordinated {}, minimum speed {}, retiming {})",
                self.maximum_plan_history,
                on_off(self.allow_continuous_motion),
                on_off(self.allow_uncoordinated),
                self.minimum_speed,
                on_off(self.interpolation_retiming)
            ),
            MotionPlannerKind::Unknown => self.class_name.clone(),
        }
    }
}

fn on_off(value: bool) -> &'static str {
    if value { "on" } else { "off" }
}

/// The legacy XML class names retained for saved configurations.
pub fn legacy_planner_class_names() -> [&'static str; 2] {
    [NULL_PLANNER_CLASS, ADVANCED_PLANNER_CLASS]
}
