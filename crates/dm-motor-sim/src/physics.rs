//! Single-axis rigid-body motor dynamics, 7-mode controllers, and thermal model.
//!
//! Kept free of `Instant` and CAN framing so unit tests can advance time
//! deterministically and verify convergence, wrapping, coasting, and guards.

/// Default full-scale position limit (rad, RID 21 `PMAX`).
pub const DEFAULT_PMAX: f32 = 12.5;
/// Default full-scale velocity limit (rad/s, RID 22 `VMAX`).
pub const DEFAULT_VMAX: f32 = 30.0;
/// Default full-scale torque limit (N·m, RID 23 `TMAX`).
pub const DEFAULT_TMAX: f32 = 10.0;
/// Default MIT Kp upper bound when RID 39 (`KP_MAX`) is unset or non-positive.
pub const DEFAULT_KP_MAX: f32 = 500.0;
/// Default MIT Kd upper bound when RID 40 (`KD_MAX`) is unset or non-positive.
pub const DEFAULT_KD_MAX: f32 = 5.0;
/// Default viscous damping coefficient (N·m·s/rad, RID 11 `Damp`).
pub const DEFAULT_DAMP: f32 = 0.005;
/// Default rotor/output equivalent inertia (kg·m², RID 12 `Inertia`).
pub const DEFAULT_INERTIA: f32 = 0.002;
/// Default acceleration limit (rad/s², RID 4 `ACC`).
pub const DEFAULT_ACC: f32 = 50.0;
/// Default deceleration limit (rad/s², RID 5 `DEC`, negative by register spec).
pub const DEFAULT_DEC: f32 = -50.0;
/// Default speed limit (rad/s, RID 6 `MAX_SPD`).
pub const DEFAULT_MAX_SPD: f32 = 30.0;
/// Default velocity loop proportional gain (RID 25 `KP_ASR`).
pub const DEFAULT_KP_ASR: f32 = 0.5;
/// Default velocity loop integral gain (RID 26 `KI_ASR`).
pub const DEFAULT_KI_ASR: f32 = 2.0;
/// Default position loop proportional gain (RID 27 `KP_APR`).
pub const DEFAULT_KP_APR: f32 = 8.0;
/// Default position loop integral gain (RID 28 `KI_APR`).
pub const DEFAULT_KI_APR: f32 = 0.0;
/// Default gear ratio (RID 20 `Gr`) for a motor without a reduction stage.
pub const DEFAULT_GEAR: f32 = 1.0;

/// Maximum fixed substep for numerical integration (1 ms).
const MAX_SUBSTEP_S: f32 = 0.001;
/// Upper cap on a single `step` call to prevent runaway catch-up after long pauses.
const MAX_ELAPSED_S: f32 = 0.25;
/// Minimum effective inertia to keep integration well-conditioned.
const MIN_INERTIA: f32 = 1e-4;
/// Ambient temperature baseline (°C).
const AMBIENT_C: f32 = 25.0;
/// Thermal time constants (s) and steady-state gain (°C / (N·m)²).
const TAU_MOS_S: f32 = 12.0;
const TAU_WINDING_S: f32 = 20.0;
const K_MOS_C_PER_NM2: f32 = 0.25;
const K_WINDING_C_PER_NM2: f32 = 0.35;

/// Physical, scaling, and controller parameters read from motor registers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub pmax: f32,
    pub vmax: f32,
    pub tmax: f32,
    pub kp_max: f32,
    pub kd_max: f32,
    pub damp: f32,
    pub inertia: f32,
    pub acc: f32,
    /// Positive deceleration magnitude derived from negative `DEC`.
    pub dec_mag: f32,
    pub max_spd: f32,
    pub kp_asr: f32,
    pub ki_asr: f32,
    pub kp_apr: f32,
    pub ki_apr: f32,
    /// Gear ratio `Gr`: motor-side angle advances `gear` times the output-shaft angle.
    pub gear: f32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            pmax: DEFAULT_PMAX,
            vmax: DEFAULT_VMAX,
            tmax: DEFAULT_TMAX,
            kp_max: DEFAULT_KP_MAX,
            kd_max: DEFAULT_KD_MAX,
            damp: DEFAULT_DAMP,
            inertia: DEFAULT_INERTIA,
            acc: DEFAULT_ACC,
            dec_mag: -DEFAULT_DEC,
            max_spd: DEFAULT_MAX_SPD,
            kp_asr: DEFAULT_KP_ASR,
            ki_asr: DEFAULT_KI_ASR,
            kp_apr: DEFAULT_KP_APR,
            ki_apr: DEFAULT_KI_APR,
            gear: DEFAULT_GEAR,
        }
    }
}

impl Params {
    /// Sanitize raw register values so non-finite or out-of-domain numbers never
    /// destabilize the integrator or produce NaN feedback.
    pub fn sanitized(mut self, raw_dec: f32) -> Self {
        let positive = |v: f32, fallback: f32| {
            if v.is_finite() && v > 0.0 {
                v
            } else {
                fallback
            }
        };
        let non_negative = |v: f32, fallback: f32| {
            if v.is_finite() && v >= 0.0 {
                v
            } else {
                fallback
            }
        };
        self.pmax = positive(self.pmax, DEFAULT_PMAX);
        self.vmax = positive(self.vmax, DEFAULT_VMAX);
        self.tmax = positive(self.tmax, DEFAULT_TMAX);
        self.kp_max = positive(self.kp_max, DEFAULT_KP_MAX);
        self.kd_max = positive(self.kd_max, DEFAULT_KD_MAX);
        self.damp = non_negative(self.damp, 0.0);
        self.inertia = if self.inertia.is_finite() && self.inertia >= MIN_INERTIA {
            self.inertia
        } else {
            MIN_INERTIA
        };
        self.acc = positive(self.acc, DEFAULT_ACC);
        self.dec_mag = if raw_dec.is_finite() && raw_dec < 0.0 {
            -raw_dec
        } else {
            -DEFAULT_DEC
        };
        self.max_spd = positive(self.max_spd, self.vmax).min(self.vmax);
        self.kp_asr = non_negative(self.kp_asr, 0.0);
        self.ki_asr = non_negative(self.ki_asr, 0.0);
        self.kp_apr = non_negative(self.kp_apr, 0.0);
        self.ki_apr = non_negative(self.ki_apr, 0.0);
        self.gear = positive(self.gear, DEFAULT_GEAR);
        self
    }
}

/// Active drive command held by the motor between CAN frames.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Command {
    #[default]
    None,
    Mit {
        position: f32,
        velocity: f32,
        kp: f32,
        kd: f32,
        torque: f32,
    },
    PositionVelocity {
        position: f32,
        max_speed: f32,
    },
    Velocity {
        velocity: f32,
    },
    Pvt {
        position: f32,
        max_speed: f32,
        torque_fraction: f32,
    },
    Torque {
        torque: f32,
    },
}

/// Wrap a motor-side position continuously into `[-pmax, +pmax)`.
pub fn wrap_position(pos: f32, pmax: f32) -> f32 {
    if !pos.is_finite() || !pmax.is_finite() || pmax <= 0.0 {
        return 0.0;
    }
    let span = 2.0 * pmax;
    let wrapped = (pos + pmax).rem_euclid(span) - pmax;
    if wrapped.is_finite() { wrapped } else { 0.0 }
}

/// Physical and thermal state of one simulated motor shaft.
///
/// DAMIAO の実機に合わせ、位置はモーター側（減速前）の軸の角度で持ち、
/// 速度・トルクは出力軸の値で持つ。位置の変化率は速度の `Gr` 倍になる。
#[derive(Clone, Debug)]
pub struct Physics {
    /// Motor-side angle, wrapped into `[-PMAX, +PMAX)`.
    position: f32,
    velocity: f32,
    torque: f32,
    mos_c: f32,
    winding_c: f32,
    command: Command,
    vel_ramp: f32,
    vel_integral: f32,
    pos_integral: f32,
}

impl Default for Physics {
    fn default() -> Self {
        Self {
            position: 0.0,
            velocity: 0.0,
            torque: 0.0,
            mos_c: AMBIENT_C,
            winding_c: AMBIENT_C,
            command: Command::None,
            vel_ramp: 0.0,
            vel_integral: 0.0,
            pos_integral: 0.0,
        }
    }
}

impl Physics {
    pub fn position(&self) -> f32 {
        self.position
    }

    pub fn velocity(&self) -> f32 {
        self.velocity
    }

    pub fn torque(&self) -> f32 {
        self.torque
    }

    pub fn mos_celsius(&self) -> u8 {
        self.mos_c.round().clamp(0.0, 255.0) as u8
    }

    pub fn winding_celsius(&self) -> u8 {
        self.winding_c.round().clamp(0.0, 255.0) as u8
    }

    #[cfg(test)]
    pub fn mos_celsius_f32(&self) -> f32 {
        self.mos_c
    }

    #[cfg(test)]
    pub fn winding_celsius_f32(&self) -> f32 {
        self.winding_c
    }

    pub fn set_command(&mut self, command: Command) {
        self.command = command;
    }

    /// Clear held command and controller internal states (called on `CTRL_MODE` change).
    pub fn clear_command(&mut self) {
        self.command = Command::None;
        self.reset_controllers();
    }

    /// Reset internal integrators and align the speed ramp to current shaft speed.
    pub fn reset_controllers(&mut self) {
        self.vel_ramp = self.velocity;
        self.vel_integral = 0.0;
        self.pos_integral = 0.0;
    }

    /// Reset the motor-side position to zero (`0xFE` Set zero position).
    pub fn set_zero_position(&mut self) {
        self.position = 0.0;
        self.pos_integral = 0.0;
        if matches!(
            self.command,
            Command::PositionVelocity { .. } | Command::Pvt { .. } | Command::Mit { .. }
        ) {
            self.command = Command::None;
            self.vel_integral = 0.0;
            self.vel_ramp = self.velocity;
        }
    }

    /// Advance mechanical and thermal dynamics by `dt` seconds using fixed 1 ms substeps.
    pub fn step(&mut self, dt: f32, enabled: bool, params: &Params) {
        if !dt.is_finite() || dt <= 0.0 {
            if !enabled {
                self.torque = 0.0;
            }
            return;
        }
        let clamped_dt = dt.min(MAX_ELAPSED_S);
        let steps = (clamped_dt / MAX_SUBSTEP_S).ceil().max(1.0) as u32;
        let sub_dt = clamped_dt / steps as f32;
        for _ in 0..steps {
            self.substep(sub_dt, enabled, params);
        }
    }

    fn substep(&mut self, dt: f32, enabled: bool, p: &Params) {
        let j = p.inertia;
        let b = p.damp;

        if !enabled {
            self.torque = 0.0;
            self.reset_controllers();
            self.velocity = semi_implicit_velocity(self.velocity, 0.0, j, b, dt);
        } else {
            match self.command {
                Command::None => {
                    self.torque = 0.0;
                    self.reset_controllers();
                    self.velocity = semi_implicit_velocity(self.velocity, 0.0, j, b, dt);
                }
                Command::Torque { torque } => {
                    let tau = finite_or_zero(torque).clamp(-p.tmax, p.tmax);
                    self.torque = tau;
                    self.vel_ramp = self.velocity;
                    self.vel_integral = 0.0;
                    self.pos_integral = 0.0;
                    self.velocity = semi_implicit_velocity(self.velocity, tau, j, b, dt);
                }
                Command::Velocity { velocity } => {
                    let v_lim = p.max_spd.min(p.vmax);
                    let target_v = finite_or_zero(velocity).clamp(-v_lim, v_lim);
                    self.pos_integral = 0.0;
                    let tau = self.step_velocity_loop(target_v, p.tmax, dt, p);
                    self.torque = tau;
                    self.velocity = semi_implicit_velocity(self.velocity, tau, j, b, dt);
                }
                Command::PositionVelocity {
                    position,
                    max_speed,
                } => {
                    let tau = self.step_position_loop(position, max_speed, p.tmax, dt, p);
                    self.torque = tau;
                    self.velocity = semi_implicit_velocity(self.velocity, tau, j, b, dt);
                }
                Command::Pvt {
                    position,
                    max_speed,
                    torque_fraction,
                } => {
                    let frac = finite_or_zero(torque_fraction).clamp(0.0, 1.0);
                    let torque_limit = p.tmax * frac;
                    let tau = if torque_limit <= 0.0 {
                        self.reset_controllers();
                        0.0
                    } else {
                        self.step_position_loop(position, max_speed, torque_limit, dt, p)
                    };
                    self.torque = tau;
                    self.velocity = semi_implicit_velocity(self.velocity, tau, j, b, dt);
                }
                Command::Mit {
                    position,
                    velocity,
                    kp,
                    kd,
                    torque,
                } => {
                    let p_ref = finite_or_zero(position);
                    let v_ref = finite_or_zero(velocity);
                    let kp = finite_or_zero(kp).max(0.0);
                    let kd = finite_or_zero(kd).max(0.0);
                    let ff = finite_or_zero(torque);
                    self.vel_ramp = self.velocity;
                    self.vel_integral = 0.0;
                    self.pos_integral = 0.0;

                    // 実機と同じく、フィードバックと同じ量（モーター側の位置・出力軸の速度）で計算する。
                    let err_p = p_ref - self.position;
                    // Evaluate semi-implicit damping first so high Kd stays unconditionally
                    // stable without false saturation on the explicit residual.
                    let num = self.velocity + (kp * err_p + kd * v_ref + ff) * (dt / j);
                    let den = 1.0 + (b + kd) * (dt / j);
                    let v_next = num / den;
                    let tau_eff = kp * err_p + kd * (v_ref - v_next) + ff;
                    if tau_eff.abs() <= p.tmax {
                        self.torque = tau_eff;
                        self.velocity = v_next;
                    } else {
                        let tau = tau_eff.clamp(-p.tmax, p.tmax);
                        self.torque = tau;
                        self.velocity = semi_implicit_velocity(self.velocity, tau, j, b, dt);
                    }
                }
            }
        }

        if !self.velocity.is_finite() {
            self.velocity = 0.0;
        }
        if !self.torque.is_finite() {
            self.torque = 0.0;
        }
        self.position = wrap_position(self.position + p.gear * self.velocity * dt, p.pmax);

        // First-order thermal model driven by resistive loss proportional to torque².
        let power = self.torque * self.torque;
        let mos_eq = AMBIENT_C + K_MOS_C_PER_NM2 * power;
        let wnd_eq = AMBIENT_C + K_WINDING_C_PER_NM2 * power;
        self.mos_c += (mos_eq - self.mos_c) * (dt / TAU_MOS_S);
        self.winding_c += (wnd_eq - self.winding_c) * (dt / TAU_WINDING_S);
        if !self.mos_c.is_finite() {
            self.mos_c = AMBIENT_C;
        }
        if !self.winding_c.is_finite() {
            self.winding_c = AMBIENT_C;
        }
    }

    fn step_position_loop(
        &mut self,
        target_pos: f32,
        cmd_max_speed: f32,
        torque_limit: f32,
        dt: f32,
        p: &Params,
    ) -> f32 {
        let p_ref = finite_or_zero(target_pos);
        let speed_cap = finite_or_zero(cmd_max_speed)
            .abs()
            .min(p.max_spd)
            .min(p.vmax);
        if speed_cap <= 0.0 {
            self.pos_integral = 0.0;
            return self.step_velocity_loop(0.0, torque_limit, dt, p);
        }
        // 目標はモーター側の角度だが、速度上限・ACC・DEC は出力軸の値なので
        // 位置誤差を出力軸の角度に直してから位置ループと制動距離に使う。
        let err_p = (p_ref - self.position) / p.gear;
        let v_pi_unsat = p.kp_apr * err_p + self.pos_integral;
        // Braking-distance envelope produces trapezoidal deceleration without overshoot.
        let v_brake = (2.0 * p.dec_mag * err_p.abs()).sqrt();
        let cap = speed_cap.min(v_brake);
        let target_v = v_pi_unsat.clamp(-cap, cap);

        // Anti-windup: integrate position error only while speed command is unsaturated
        // or moving away from saturation.
        if v_pi_unsat.abs() < cap || err_p.signum() != v_pi_unsat.signum() {
            self.pos_integral = (self.pos_integral + p.ki_apr * err_p * dt).clamp(-cap, cap);
        }
        self.step_velocity_loop(target_v, torque_limit, dt, p)
    }

    fn step_velocity_loop(&mut self, target_v: f32, torque_limit: f32, dt: f32, p: &Params) -> f32 {
        let delta = target_v - self.vel_ramp;
        // Use `acc` when speeding up in magnitude, `dec_mag` when slowing down toward 0.
        let accelerating = (self.vel_ramp + delta.signum() * 1e-6).abs() > self.vel_ramp.abs();
        let rate = if accelerating { p.acc } else { p.dec_mag };
        let max_step = rate * dt;
        self.vel_ramp += delta.clamp(-max_step, max_step);

        let err_v = self.vel_ramp - self.velocity;
        let p_term = p.kp_asr * err_v;
        let unsat = p_term + self.vel_integral;
        let tau = unsat.clamp(-torque_limit, torque_limit);

        if unsat.abs() < torque_limit || err_v.signum() != unsat.signum() {
            self.vel_integral =
                (self.vel_integral + p.ki_asr * err_v * dt).clamp(-torque_limit, torque_limit);
        }
        tau
    }
}

fn semi_implicit_velocity(v: f32, tau: f32, inertia: f32, damp: f32, dt: f32) -> f32 {
    (v + (tau / inertia) * dt) / (1.0 + (damp / inertia) * dt)
}

fn finite_or_zero(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn advance_ms(phys: &mut Physics, ms: u32, step_ms: u32, enabled: bool, params: &Params) {
        let mut remaining = ms;
        while remaining > 0 {
            let chunk = remaining.min(step_ms);
            phys.step(chunk as f32 / 1000.0, enabled, params);
            remaining -= chunk;
        }
    }

    #[test]
    fn wrap_position_wraps_continuously_around_pmax() {
        let pmax = 12.5;
        assert!((wrap_position(0.0, pmax) - 0.0).abs() < 1e-6);
        assert!((wrap_position(12.6, pmax) - (-12.4)).abs() < 1e-4);
        assert!((wrap_position(-12.6, pmax) - 12.4).abs() < 1e-4);
        assert!((wrap_position(-100.0, pmax) - 0.0).abs() < 1e-4);
        assert_eq!(wrap_position(f32::NAN, pmax), 0.0);
        assert_eq!(wrap_position(1.0, -5.0), 0.0);
    }

    #[test]
    fn coasting_decays_monotonically_with_zero_torque_when_disabled() {
        let params = Params::default();
        let mut phys = Physics::default();
        phys.set_command(Command::Velocity { velocity: 10.0 });
        advance_ms(&mut phys, 500, 10, true, &params);
        assert!((phys.velocity() - 10.0).abs() < 0.2);

        let v_before = phys.velocity();
        let p_before = phys.position();
        phys.step(0.01, false, &params);
        assert_eq!(phys.torque(), 0.0);
        assert!(phys.velocity() > 0.0 && phys.velocity() < v_before);
        assert!(phys.position() > p_before);

        advance_ms(&mut phys, 5000, 50, false, &params);
        assert!(phys.velocity().abs() < 0.05);
    }

    #[test]
    fn continuous_rotation_wraps_instead_of_clamping_and_reverses_immediately() {
        let params = Params::default();
        let mut phys = Physics::default();
        phys.set_command(Command::Velocity { velocity: -20.0 });
        // Spin well past -12.5 rad (over 20 rad traveled).
        advance_ms(&mut phys, 1500, 10, true, &params);
        assert!(phys.position() >= -params.pmax && phys.position() < params.pmax);
        let pos_after_neg = phys.position();
        assert!(
            (pos_after_neg - (-params.pmax)).abs() > 0.2,
            "position must wrap instead of sticking at -PMAX, got {pos_after_neg}"
        );

        // Reversing ramps back from -20 rad/s and crosses into positive velocity immediately
        // without having to unwind from a clamped virtual position.
        phys.set_command(Command::Velocity { velocity: 10.0 });
        advance_ms(&mut phys, 700, 10, true, &params);
        assert!(phys.velocity() > 5.0, "vel={}", phys.velocity());
    }

    #[test]
    fn thermal_model_heats_under_torque_and_cools_when_disabled() {
        let params = Params::default();
        let mut phys = Physics::default();
        // Idle at zero torque stays flat at ambient (no sawtooth drift).
        advance_ms(&mut phys, 1000, 10, true, &params);
        assert!((phys.mos_celsius_f32() - AMBIENT_C).abs() < 1e-4);
        assert!((phys.winding_celsius_f32() - AMBIENT_C).abs() < 1e-4);

        // High torque heats both MOS and winding above ambient.
        phys.set_command(Command::Torque { torque: 10.0 });
        advance_ms(&mut phys, 5000, 50, true, &params);
        let hot_mos = phys.mos_celsius_f32();
        let hot_wnd = phys.winding_celsius_f32();
        assert!(hot_mos > AMBIENT_C + 5.0, "mos={hot_mos}");
        assert!(hot_wnd > AMBIENT_C + 5.0, "wnd={hot_wnd}");

        // Disabling removes torque and cools monotonically toward ambient.
        advance_ms(&mut phys, 5000, 50, false, &params);
        assert!(phys.mos_celsius_f32() < hot_mos);
        assert!(phys.winding_celsius_f32() < hot_wnd);
    }

    #[test]
    fn mit_mode_tracks_position_damper_and_feedforward_stably() {
        let params = Params::default();
        // 1. Position tracking with Kp + Kd.
        let mut phys = Physics::default();
        phys.set_command(Command::Mit {
            position: 2.0,
            velocity: 0.0,
            kp: 10.0,
            kd: 0.4,
            torque: 0.0,
        });
        phys.step(0.005, true, &params);
        assert!(phys.position() < 1.5, "must not teleport instantly");
        assert!(phys.torque() > 0.0);
        advance_ms(&mut phys, 800, 10, true, &params);
        assert!(
            (phys.position() - 2.0).abs() < 0.05,
            "pos={}",
            phys.position()
        );
        assert!(phys.velocity().abs() < 0.1);

        // 2. Velocity damper (Kp=0, Kd>0) and extreme Kd stability.
        let mut damper = Physics::default();
        damper.set_command(Command::Mit {
            position: 0.0,
            velocity: 2.0,
            kp: 0.0,
            kd: 5.0,
            torque: 0.0,
        });
        advance_ms(&mut damper, 100, 10, true, &params);
        assert!((damper.velocity() - 2.0).abs() < 0.05);
        assert!(damper.position() > 0.15);

        // 3. Feedforward-only torque (Kp=0, Kd=0).
        let mut ff = Physics::default();
        ff.set_command(Command::Mit {
            position: 0.0,
            velocity: 0.0,
            kp: 0.0,
            kd: 0.0,
            torque: 1.5,
        });
        advance_ms(&mut ff, 50, 10, true, &params);
        assert!((ff.torque() - 1.5).abs() < 1e-4);
        assert!(ff.velocity() > 10.0);
    }

    #[test]
    fn position_velocity_and_pvt_respect_speed_and_torque_limits() {
        let params = Params::default();
        let mut phys = Physics::default();
        phys.set_command(Command::PositionVelocity {
            position: 4.0,
            max_speed: 6.0,
        });
        let mut peak_v = 0.0f32;
        for _ in 0..150 {
            phys.step(0.01, true, &params);
            peak_v = peak_v.max(phys.velocity().abs());
        }
        assert!(peak_v > 4.0 && peak_v <= 6.5, "peak_v={peak_v}");
        assert!(
            (phys.position() - 4.0).abs() < 0.05,
            "pos={}",
            phys.position()
        );
        assert!(phys.velocity().abs() < 0.1);

        // PVT with zero current fraction produces zero torque and stays still.
        let mut pvt_zero = Physics::default();
        pvt_zero.set_command(Command::Pvt {
            position: 3.0,
            max_speed: 8.0,
            torque_fraction: 0.0,
        });
        advance_ms(&mut pvt_zero, 200, 10, true, &params);
        assert_eq!(pvt_zero.torque(), 0.0);
        assert!(pvt_zero.position().abs() < 1e-6);

        // PVT with 10% torque fraction caps torque at 0.1 * TMAX.
        let mut pvt_low = Physics::default();
        pvt_low.set_command(Command::Pvt {
            position: 3.0,
            max_speed: 20.0,
            torque_fraction: 0.1,
        });
        let mut peak_t = 0.0f32;
        for _ in 0..100 {
            pvt_low.step(0.01, true, &params);
            peak_t = peak_t.max(pvt_low.torque().abs());
        }
        assert!(peak_t > 0.0 && peak_t <= params.tmax * 0.1 + 1e-4);
        assert!(pvt_low.position() > 0.5);
    }

    #[test]
    fn velocity_cst_register_changes_and_guards_behave_consistently() {
        // Velocity accelerates with positive torque, decelerates with negative torque.
        let slow_acc = Params {
            acc: 10.0,
            ..Params::default()
        };
        let fast_acc = Params {
            acc: 100.0,
            ..Params::default()
        };
        let (mut p_slow, mut p_fast) = (Physics::default(), Physics::default());
        p_slow.set_command(Command::Velocity { velocity: 10.0 });
        p_fast.set_command(Command::Velocity { velocity: 10.0 });
        advance_ms(&mut p_slow, 150, 10, true, &slow_acc);
        advance_ms(&mut p_fast, 150, 10, true, &fast_acc);
        assert!(
            p_fast.velocity() > p_slow.velocity() + 3.0,
            "fast={} slow={}",
            p_fast.velocity(),
            p_slow.velocity()
        );

        // Deceleration produces negative torque.
        p_fast.set_command(Command::Velocity { velocity: 0.0 });
        p_fast.step(0.01, true, &fast_acc);
        assert!(p_fast.torque() < 0.0);

        // CST torque drive.
        let mut cst = Physics::default();
        cst.set_command(Command::Torque { torque: 2.0 });
        advance_ms(&mut cst, 50, 5, true, &Params::default());
        assert!((cst.torque() - 2.0).abs() < 1e-4);
        assert!(cst.velocity() > 20.0);

        // Mode switch clears held command; zero position resets position.
        cst.clear_command();
        cst.step(0.01, true, &Params::default());
        assert_eq!(cst.torque(), 0.0);
        cst.set_zero_position();
        assert_eq!(cst.position(), 0.0);

        // Non-finite and invalid parameters fall back safely without NaN.
        let bad = Params {
            pmax: -1.0,
            vmax: f32::NAN,
            tmax: 0.0,
            kp_max: f32::INFINITY,
            kd_max: -3.0,
            damp: f32::NAN,
            inertia: 0.0,
            acc: -10.0,
            dec_mag: 0.0,
            max_spd: f32::NAN,
            kp_asr: f32::NEG_INFINITY,
            ki_asr: -1.0,
            kp_apr: f32::NAN,
            ki_apr: -2.0,
            gear: f32::NAN,
        }
        .sanitized(5.0);
        let mut safe = Physics::default();
        safe.set_command(Command::Mit {
            position: 5.0,
            velocity: 1.0,
            kp: 500.0,
            kd: 5.0,
            torque: f32::NAN,
        });
        safe.step(10.0, true, &bad);
        assert!(safe.position().is_finite());
        assert!(safe.velocity().is_finite());
        assert!(safe.torque().is_finite());
    }

    const DM3520_GEAR: f32 = 19.2032;

    fn geared() -> Params {
        Params {
            gear: DM3520_GEAR,
            ..Params::default()
        }
    }

    #[test]
    fn motor_side_position_advances_gear_times_output_velocity() {
        let params = geared();
        let mut phys = Physics::default();
        phys.set_command(Command::Velocity { velocity: 0.5 });
        advance_ms(&mut phys, 500, 10, true, &params);
        let (p0, v0) = (phys.position(), phys.velocity());
        phys.step(0.01, true, &params);
        let rate = (phys.position() - p0) / 0.01;
        assert!((rate - DM3520_GEAR * v0).abs() < 0.1, "rate={rate} v={v0}");

        // Invalid Gr falls back to 1: the position rate matches the velocity.
        for gear in [0.0, -3.0, f32::NAN] {
            let params = Params {
                gear,
                ..Params::default()
            }
            .sanitized(DEFAULT_DEC);
            let mut phys = Physics::default();
            phys.set_command(Command::Velocity { velocity: 0.5 });
            advance_ms(&mut phys, 500, 10, true, &params);
            let (p0, v0) = (phys.position(), phys.velocity());
            phys.step(0.01, true, &params);
            let rate = (phys.position() - p0) / 0.01;
            assert!((rate - v0).abs() < 0.01, "gear={gear} rate={rate} v={v0}");
        }
    }

    #[test]
    fn position_commands_target_the_motor_side_angle() {
        let params = geared();
        // MIT converges on the motor-side target; the output shaft turns 1/Gr of it.
        let mut mit = Physics::default();
        mit.set_command(Command::Mit {
            position: 2.0,
            velocity: 0.0,
            kp: 10.0,
            kd: 0.4,
            torque: 0.0,
        });
        let mut output_angle = 0.0;
        for _ in 0..1000 {
            mit.step(0.001, true, &params);
            output_angle += mit.velocity() * 0.001;
        }
        assert!(
            (mit.position() - 2.0).abs() < 0.05,
            "pos={}",
            mit.position()
        );
        assert!(
            (output_angle - 2.0 / DM3520_GEAR).abs() < 0.005,
            "output={output_angle}"
        );

        // Position–velocity converges on the motor-side target within the output speed cap.
        let mut pv = Physics::default();
        pv.set_command(Command::PositionVelocity {
            position: 10.0,
            max_speed: 0.5,
        });
        let mut peak_v = 0.0f32;
        for _ in 0..300 {
            pv.step(0.01, true, &params);
            peak_v = peak_v.max(pv.velocity().abs());
        }
        assert!(peak_v <= 0.55, "peak_v={peak_v}");
        assert!((pv.position() - 10.0).abs() < 0.05, "pos={}", pv.position());
        assert!(pv.velocity().abs() < 0.05);
    }
}
