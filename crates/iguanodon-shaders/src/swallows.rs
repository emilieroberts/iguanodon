// Copyright 2026 Emilie Roberts
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
//
// SPDX-License-Identifier: Apache-2.0

//! CPU simulation and reference mirror of the `GlobalSwallows` (`mat == 25`) material in
//! `shaders/sdf_uber.frag`.
//!
//! Simulates a cohesive boid-inspired flock of barn swallows (`Hirundo rustica`) that sweeps
//! across the screen from time to time along 3D banking & looping aerial trajectories. Each bird
//! maintains an exact orthonormal 3D flight frame `(R, U, F) in SO(3)` driven by its 3D velocity,
//! centripetal turn banking acceleration, and agile barrel-twist maneuvers, alternating rapid
//! swept-wing bursts with streamlined crescent glides.

use crate::{
    pack_material_border_and_rot, BorderShaderEffect, SdfPrimitiveInstance, ShaderMaterialId,
};

/// Maximum number of swallows in a flock.
pub const MAX_BIRDS: usize = 36;
/// Maximum number of pose records uploaded per frame.
pub const MAX_POSES: usize = MAX_BIRDS;
/// Marker stored in the overlay instance's `shadow_color.y` when swallow pose records precede it.
pub const POSE_MAGIC: f32 = 25.0;

const TAU: f32 = std::f32::consts::TAU;

/// Parameters for [`evaluate_global_swallows_seeded`] and [`pose_instances_seeded`] (`mat == 25`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SwallowParams {
    /// Flight speed slider (`0.15..1.00`).
    pub speed: f32,
    /// Flock spatial tightness / density (`0.10..1.00`: `0.10` = loose spread, `1.00` = tight cluster).
    pub flock_density: f32,
    /// Frequency of the flock's appearance (`0.00..1.00`: `0.00` = rare visits, `1.00` = continuous).
    pub frequency: f32,
    /// Bird count scale slider (`0.50..1.70` -> `5..36` swallows).
    pub bird_count_scale: f32,
}

impl Default for SwallowParams {
    fn default() -> Self {
        Self {
            speed: 0.45,
            flock_density: 0.58,
            frequency: 0.55,
            bird_count_scale: 1.00,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct V2(f32, f32);

impl V2 {
    #[inline]
    fn sub(self, o: V2) -> V2 {
        V2(self.0 - o.0, self.1 - o.1)
    }
    #[inline]
    fn dot(self, o: V2) -> f32 {
        self.0 * o.0 + self.1 * o.1
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct V3(f32, f32, f32);

impl V3 {
    #[inline]
    fn add(self, o: V3) -> V3 {
        V3(self.0 + o.0, self.1 + o.1, self.2 + o.2)
    }
    #[inline]
    fn sub(self, o: V3) -> V3 {
        V3(self.0 - o.0, self.1 - o.1, self.2 - o.2)
    }
    #[inline]
    fn mul(self, k: f32) -> V3 {
        V3(self.0 * k, self.1 * k, self.2 * k)
    }
    #[inline]
    fn dot(self, o: V3) -> f32 {
        self.0 * o.0 + self.1 * o.1 + self.2 * o.2
    }
    #[inline]
    fn cross(self, o: V3) -> V3 {
        V3(
            self.1 * o.2 - self.2 * o.1,
            self.2 * o.0 - self.0 * o.2,
            self.0 * o.1 - self.1 * o.0,
        )
    }
    #[inline]
    fn len(self) -> f32 {
        self.dot(self).sqrt()
    }
    #[inline]
    fn norm_or(self, fallback: V3) -> V3 {
        let l = self.len();
        if l > 1e-5 {
            self.mul(1.0 / l)
        } else {
            fallback
        }
    }
    #[inline]
    fn xy(self) -> V2 {
        V2(self.0, self.1)
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct SwallowPose {
    pos: V2,
    scale: f32,
    flap: f32,
    right: V3,
    up: V3,
    fwd: V3,
    tuck: f32,
    tail_spread: f32,
    haze: f32,
    alpha: f32,
    seed: u32,
}

#[inline]
fn hash_u(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

#[inline]
fn hash01(a: u32, b: u32, seed: u32) -> f32 {
    let h = hash_u(
        a.wrapping_mul(0x9e37_79b9)
            .wrapping_add(hash_u(b ^ seed.wrapping_mul(0x85eb_ca6b))),
    );
    (h & 0x00ff_ffff) as f32 * (1.0 / 16_777_215.0)
}

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0).max(1e-5)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Maps `bird_count_scale` (`0.50..1.70`) to `5..=MAX_BIRDS` swallows.
#[inline]
pub fn active_swallow_count(bird_count_scale: f32) -> usize {
    let t = ((bird_count_scale.clamp(0.50, 1.70) - 0.50) / 1.20).clamp(0.0, 1.0);
    (5.0 + t * (MAX_BIRDS as f32 - 5.0)).round() as usize
}

/// Maps `speed` (`0.15..1.00`) to flight velocity multiplier (`0.55..4.25`, up to 2.5x the 1.70 baseline max).
#[inline]
pub fn flight_speed_multiplier(speed: f32) -> f32 {
    let t = ((speed.clamp(0.15, 1.0) - 0.15) / 0.85).clamp(0.0, 1.0);
    0.55 + 3.70 * t.powf(1.20)
}

/// On-screen visit duration (seconds) of each swallow flock appearance episode (2x extended wheeling pass).
#[inline]
pub fn flock_pass_duration_seconds(speed: f32) -> f32 {
    let spd_mul = flight_speed_multiplier(speed);
    14.8 / spd_mul.powf(0.70)
}

/// Number of 3D wheeling loops executed inside the viewport during a pass, scaling as `spd_mul^0.30`
/// so instantaneous bird speed scales linearly (`spd_mul^0.30 / spd_mul^-0.70 == spd_mul^1.0`) up to 2.5x!
#[inline]
fn flock_wheeling_loops(speed: f32) -> f32 {
    let spd_mul = flight_speed_multiplier(speed);
    1.75 * spd_mul.powf(0.30)
}

/// Quiet sky pause duration (seconds) between flock passes for `frequency` in `0.0..1.0`.
#[inline]
pub fn flock_gap_seconds(frequency: f32) -> f32 {
    let f = frequency.clamp(0.0, 1.0);
    21.5 * (1.0 - f).powf(1.65) + 0.35
}

/// Returns `Some(episode_index)` when a swallow flock pass is currently active at `t_sec`,
/// or `None` during the quiet off-screen pause between flock visits.
#[inline]
pub fn current_swallow_episode(t_sec: f32, params: &SwallowParams) -> Option<u32> {
    let pass_dur = flock_pass_duration_seconds(params.speed);
    let gap_dur = flock_gap_seconds(params.frequency);
    let cycle_dur = pass_dur + gap_dur;
    let t_shifted = t_sec.max(0.0) + 0.14 * pass_dur;
    let episode = (t_shifted / cycle_dur).floor() as u32;
    let ep_t = t_shifted - (episode as f32) * cycle_dur;
    if ep_t > pass_dur * 1.12 {
        None
    } else {
        Some(episode)
    }
}

fn cubic_bezier(p0: V3, p1: V3, p2: V3, p3: V3, u: f32) -> V3 {
    let om = 1.0 - u;
    let b0 = om * om * om;
    let b1 = 3.0 * om * om * u;
    let b2 = 3.0 * om * u * u;
    let b3 = u * u * u;
    p0.mul(b0).add(p1.mul(b1)).add(p2.mul(b2)).add(p3.mul(b3))
}

/// Evaluates the 3D acrobatic leader spline for `episode` at normalized pass progress `u`.
/// The carrier spline enters from off-screen, lingers across the interior while the 3D wheeling
/// murmuration orbit loops around the screen for 2x duration, and then peels off to exit.
fn leader_spline_3d(
    episode: u32,
    flock_seed: u32,
    u: f32,
    loops: f32,
    w: f32,
    h: f32,
) -> V3 {
    let min_d = w.min(h).max(280.0);
    let z_span = 0.44 * min_d;
    let arch = (episode.wrapping_add(flock_seed)) % 4;
    let j1 = (hash01(episode, 1, flock_seed) - 0.5) * 0.16;
    let j2 = (hash01(episode, 2, flock_seed) - 0.5) * 0.16;
    let dir_sgn = if (episode & 1) == 0 { 1.0 } else { -1.0 };

    let (p0, p1, p2, p3) = match arch {
        0 => (
            V3(-0.26 * w, (0.68 + j1) * h, -0.55 * z_span),
            V3(0.36 * w, (0.60 + j2) * h, 0.55 * z_span),
            V3(0.64 * w, (0.38 + j1) * h, 0.35 * z_span),
            V3(1.26 * w, (0.26 + j2) * h, -0.60 * z_span),
        ),
        1 => (
            V3(1.26 * w, (0.24 + j1) * h, -0.50 * z_span),
            V3(0.64 * w, (0.58 + j2) * h, 0.60 * z_span),
            V3(0.36 * w, (0.44 + j1) * h, 0.30 * z_span),
            V3(-0.26 * w, (0.22 + j2) * h, -0.45 * z_span),
        ),
        2 => (
            V3(-0.26 * w, (0.26 + j1) * h, -0.45 * z_span),
            V3(0.62 * w, (0.36 + j2) * h, 0.58 * z_span),
            V3(0.38 * w, (0.66 + j1) * h, -0.25 * z_span),
            V3(1.26 * w, (0.74 + j2) * h, 0.50 * z_span),
        ),
        _ => (
            V3(1.26 * w, (0.76 + j1) * h, -0.60 * z_span),
            V3(0.38 * w, (0.62 + j2) * h, 0.55 * z_span),
            V3(0.62 * w, (0.36 + j1) * h, 0.40 * z_span),
            V3(-0.26 * w, (0.20 + j2) * h, -0.50 * z_span),
        ),
    };

    let uc = u.clamp(-0.25, 1.25);
    // Smooth cubic carrier progression that enters/exits briskly at u=0 and u=1 while lingering on-screen in between
    let centered = (2.0 * uc - 1.0).clamp(-1.35, 1.35);
    let s_carrier = 0.5 + 0.5 * (0.44 * centered + 0.56 * centered * centered * centered);
    let base = cubic_bezier(p0, p1, p2, p3, s_carrier);

    // Smooth C^2 sin^2 window (0 at entry/exit, 1 across the on-screen visit) driving 3D wheeling loops
    let win_sin = (uc.clamp(0.0, 1.0) * std::f32::consts::PI).sin();
    let wheel_env = win_sin * win_sin;
    let theta = uc * TAU * loops + j1 * 11.0;
    let orbit_x = 0.25 * w * (theta * dir_sgn).cos() + 0.09 * w * (2.0 * theta + 0.7).sin();
    let orbit_y =
        0.23 * h * (theta * 1.18 + j2 * 8.0).sin() + 0.08 * h * (2.0 * theta * dir_sgn).cos();
    let orbit_z = 0.62 * z_span * (theta + 0.85).cos();

    V3(
        base.0 + wheel_env * orbit_x,
        base.1 + wheel_env * orbit_y,
        base.2 + wheel_env * orbit_z,
    )
}

#[allow(clippy::too_many_arguments)]
fn bird_position_3d(
    bird_idx: u32,
    total_birds: usize,
    episode: u32,
    flock_seed: u32,
    ep_t: f32,
    pass_dur: f32,
    loops: f32,
    spread_px: f32,
    spd_mul: f32,
    w: f32,
    h: f32,
) -> V3 {
    let h1 = hash01(bird_idx, 10, flock_seed ^ episode);
    let h4 = hash01(bird_idx, 13, flock_seed);
    let n_f = (total_birds.max(1)) as f32;
    // Golden-angle phyllotaxis formation prevents ugly bird-on-bird clumping even in dense 36-bird flocks
    let rank_t = (bird_idx as f32 + 0.5) / n_f;
    let golden_ang = (bird_idx as f32) * 2.399_963_2 + hash01(episode, 31, flock_seed) * TAU;

    // Streamwise echelon lag scales gently with flock size so larger flocks form a flowing aerial ribbon
    let count_stretch = (n_f / 16.0).sqrt().clamp(0.75, 1.55);
    let lag_span = (0.10 + 0.08 * (spread_px / w.min(h).max(280.0))) * count_stretch;
    let lag_u = (rank_t - 0.52 + (h1 - 0.5) * 0.22) * lag_span;
    let u = ep_t / pass_dur.max(1.0) + lag_u;
    let center = leader_spline_3d(episode, flock_seed, u, loops, w, h);

    // Individual boid 3D weaving & insect-hawking micro-darts within the flock
    let rad_1 = (0.22 + 0.78 * rank_t.sqrt()) * spread_px;
    let weave_w = (1.25 + 0.95 * h4) * spd_mul.powf(0.80);
    let ph = ep_t * weave_w + h1 * TAU;

    let ox = rad_1 * golden_ang.cos() + spread_px * 0.22 * ph.sin();
    let oy = rad_1 * 0.74 * golden_ang.sin() + spread_px * 0.18 * (ph * 1.27 + 1.1).cos();
    let oz = (h4 - 0.5) * spread_px * 1.05 + spread_px * 0.22 * (ph * 0.83 + 2.4).sin();

    center.add(V3(ox, oy, oz))
}

fn simulate_flock_poses(
    w: f32,
    h: f32,
    t_sec: f32,
    params: &SwallowParams,
    flock_seed: u32,
) -> Vec<SwallowPose> {
    simulate_flock_poses_window(w, h, t_sec, params, flock_seed, 0.0, w)
}

fn simulate_flock_poses_window(
    w: f32,
    h: f32,
    t_sec: f32,
    params: &SwallowParams,
    flock_seed: u32,
    win_min_x: f32,
    win_max_x: f32,
) -> Vec<SwallowPose> {
    let min_d = w.min(h).max(280.0);
    let spd_mul = flight_speed_multiplier(params.speed);
    let pass_dur = flock_pass_duration_seconds(params.speed);
    let loops = flock_wheeling_loops(params.speed);
    let gap_dur = flock_gap_seconds(params.frequency);
    let cycle_dur = pass_dur + gap_dur;

    // Start 14% into episode 0 at t_sec = 0 so the flock is immediately sweeping onto screen
    let t_shifted = t_sec.max(0.0) + 0.14 * pass_dur;
    let episode = (t_shifted / cycle_dur).floor() as u32;
    let ep_t = t_shifted - (episode as f32) * cycle_dur;

    // Allow small tail margin after pass_dur for trailing birds to clear the edge
    if ep_t > pass_dur * 1.12 {
        return Vec::new();
    }

    let count = active_swallow_count(params.bird_count_scale);
    let dens = params.flock_density.clamp(0.10, 1.0);
    let spread_px = mix(0.38, 0.095, dens) * min_d * (count as f32 / 14.0).sqrt().clamp(0.82, 1.35);
    let z_span = (0.44 * min_d).max(1.0);
    let base_bird_px = (0.042 * min_d).clamp(12.5, 32.0);

    let dt = (0.032 / spd_mul.sqrt()).clamp(0.012, 0.034);
    let mut poses = Vec::with_capacity(count);

    for i in 0..count {
        let bi = i as u32;
        let p_prev = bird_position_3d(bi, count, episode, flock_seed, ep_t - dt, pass_dur, loops, spread_px, spd_mul, w, h);
        let p_curr = bird_position_3d(bi, count, episode, flock_seed, ep_t, pass_dur, loops, spread_px, spd_mul, w, h);
        let p_next = bird_position_3d(bi, count, episode, flock_seed, ep_t + dt, pass_dur, loops, spread_px, spd_mul, w, h);

        let vel = p_next.sub(p_prev).mul(0.5 / dt);
        let acc = p_next.sub(p_curr.mul(2.0)).add(p_prev).mul(1.0 / (dt * dt));

        let fwd = vel.norm_or(V3(1.0, 0.0, 0.0));
        // Centripetal turn acceleration perpendicular to 3D heading drives realistic 3D bank/roll!
        let acc_perp = acc.sub(fwd.mul(acc.dot(fwd)));
        // Screen -Y is skyward up; scale centripetal banking so tight turns bank 55..88 degrees
        let g_eff = (0.34 * min_d * spd_mul * spd_mul).max(40.0);
        let bank_gain = 1.25 * spd_mul.powf(0.14);
        let aero_up = V3(0.0, -1.0, 0.14).add(acc_perp.mul(bank_gain / g_eff));

        let right_base = fwd.cross(aero_up).norm_or(V3(0.0, 0.0, 1.0));
        let up_base = right_base.cross(fwd).norm_or(V3(0.0, -1.0, 0.0));

        // Agile individual 3D barrel-twist wave around the bird's forward axis `fwd`
        let h_tw = hash01(bi, 21, flock_seed ^ episode);
        let h_ph = hash01(bi, 22, flock_seed);
        let turn_load = (acc_perp.len() / g_eff).clamp(0.0, 1.8);
        let twist_rad = (0.32 + 0.44 * turn_load)
            * (ep_t * (2.2 + 1.3 * h_tw) * spd_mul.powf(0.75) + h_ph * TAU).sin();
        let ct = twist_rad.cos();
        let st = twist_rad.sin();
        let right = right_base.mul(ct).add(up_base.mul(st));
        let up = up_base.mul(ct).sub(right_base.mul(st));

        // Perspective depth scaling: z_norm in [-1, 1] (+1 closest to viewer)
        let z_norm = (p_curr.2 / z_span).clamp(-0.95, 0.95);
        let persp = (1.0 / (1.0 - 0.38 * z_norm).max(0.54)).clamp(0.66, 1.68);
        let scale = base_bird_px * persp * (0.90 + 0.18 * hash01(bi, 23, flock_seed));

        // Cull birds completely outside the target page's horizontal window `[win_min_x..win_max_x]` + wingspan margin
        let margin = scale * 1.8 + 8.0;
        if p_curr.0 < win_min_x - margin
            || p_curr.0 > win_max_x + margin
            || p_curr.1 < -margin
            || p_curr.1 > h + margin
        {
            continue;
        }

        // Characteristic swallow flap-and-glide rhythm (3-4 brisk beats -> streamlined crescent glide)
        let bout_period = (1.05 + 0.35 * h_tw) / spd_mul.powf(0.65);
        let bout_t = (ep_t + h_ph * 3.7) % bout_period;
        let flap_frac = bout_t / bout_period;
        // Diving downward (fwd.1 > 0.20) encourages fast bullet/crescent gliding
        let dive_glide = smoothstep(0.18, 0.62, fwd.1);
        let active_duty = mix(0.62, 0.32, dive_glide);

        let (flap, tuck) = if flap_frac < active_duty {
            let beat_u = flap_frac / active_duty.max(0.1);
            let env = (beat_u * std::f32::consts::PI).sin();
            // 3.5 rapid wingbeats within each flapping burst
            let wave = (beat_u * TAU * 3.5).sin();
            (0.76 * wave * (0.35 + 0.65 * env), 0.06)
        } else {
            // Streamlined swept glide with slight dihedral & gentle aero tremor
            let glide_u = (flap_frac - active_duty) / (1.0 - active_duty).max(0.1);
            let dihedral = 0.14 + 0.06 * (glide_u * std::f32::consts::PI).sin();
            (dihedral * (1.0 - 0.5 * dive_glide), 0.20 + 0.26 * dive_glide)
        };

        let tail_spread = (0.25 + 0.65 * turn_load * (1.0 - tuck)).clamp(0.10, 0.95);
        let haze = ((1.0 - z_norm) * 0.5).clamp(0.0, 1.0);

        poses.push(SwallowPose {
            pos: V2(p_curr.0, p_curr.1),
            scale,
            flap,
            right,
            up,
            fwd,
            tuck,
            tail_spread,
            haze,
            alpha: 1.0,
            seed: bi.wrapping_add(1),
        });
    }

    // Painter's order: draw farther birds (higher haze) first so nearer swallows occlude cleanly
    poses.sort_by(|a, b| b.haze.partial_cmp(&a.haze).unwrap_or(std::cmp::Ordering::Equal));
    poses
}

fn pack_pose(p: &SwallowPose, origin: [f32; 2]) -> SdfPrimitiveInstance {
    let mat_id = ShaderMaterialId::GlobalSwallows as u32 as f32;
    SdfPrimitiveInstance {
        rect: [0.0; 4],
        corner_radii: [p.pos.0 + origin[0], p.pos.1 + origin[1], p.scale, p.flap],
        clip_rect: [0.0; 4],
        fill_color_start: [p.right.0, p.right.1, p.right.2, p.tuck],
        fill_color_end: [p.up.0, p.up.1, p.up.2, p.tail_spread],
        border_color: [p.fwd.0, p.fwd.1, p.fwd.2, p.haze],
        shadow_color: [p.alpha, p.seed as f32, 0.0, 0.0],
        params: [0.0, 0.0, 0.0, mat_id],
    }
}

#[inline]
fn sd_segment(p: V2, a: V2, b: V2) -> (f32, f32) {
    let pa = p.sub(a);
    let ba = b.sub(a);
    let denom = ba.dot(ba).max(1e-6);
    let h = (pa.dot(ba) / denom).clamp(0.0, 1.0);
    let dx = pa.0 - ba.0 * h;
    let dy = pa.1 - ba.1 * h;
    ((dx * dx + dy * dy).sqrt(), h)
}

#[inline]
fn sd_triangle(p: V2, p0: V2, p1: V2, p2: V2) -> f32 {
    let e0 = p1.sub(p0);
    let e1 = p2.sub(p1);
    let e2 = p0.sub(p2);
    let v0 = p.sub(p0);
    let v1 = p.sub(p1);
    let v2 = p.sub(p2);

    let pq0_t = (v0.dot(e0) / e0.dot(e0).max(1e-6)).clamp(0.0, 1.0);
    let pq1_t = (v1.dot(e1) / e1.dot(e1).max(1e-6)).clamp(0.0, 1.0);
    let pq2_t = (v2.dot(e2) / e2.dot(e2).max(1e-6)).clamp(0.0, 1.0);

    let d0x = v0.0 - e0.0 * pq0_t;
    let d0y = v0.1 - e0.1 * pq0_t;
    let d1x = v1.0 - e1.0 * pq1_t;
    let d1y = v1.1 - e1.1 * pq1_t;
    let d2x = v2.0 - e2.0 * pq2_t;
    let d2y = v2.1 - e2.1 * pq2_t;

    let s = (e0.0 * e2.1 - e0.1 * e2.0).signum();
    let s_safe = if s == 0.0 { 1.0 } else { s };

    let c0 = s_safe * (v0.0 * e0.1 - v0.1 * e0.0);
    let c1 = s_safe * (v1.0 * e1.1 - v1.1 * e1.0);
    let c2 = s_safe * (v2.0 * e2.1 - v2.1 * e2.0);

    let min_d2 = (d0x * d0x + d0y * d0y)
        .min(d1x * d1x + d1y * d1y)
        .min(d2x * d2x + d2y * d2y);
    let min_c = c0.min(c1).min(c2);
    -min_d2.sqrt() * min_c.signum()
}

#[inline]
fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = (0.5 + 0.5 * (b - a) / k.max(1e-4)).clamp(0.0, 1.0);
    mix(b, a, h) - k * h * (1.0 - h)
}

fn eval_swallow_wing_3d(
    q: V2,
    sgn: f32,
    p: &SwallowPose,
    aa: f32,
    sun: V3,
) -> ([f32; 4], f32) {
    let rs = p.right.mul(sgn);
    let a_in = p.flap;
    let a_out = p.flap * 1.28 - 0.14;
    let c_in = a_in.cos();
    let s_in = a_in.sin();
    let c_out = a_out.cos();
    let s_out = a_out.sin();

    let w_in = rs.mul(c_in).add(p.up.mul(s_in));
    let w_out = rs.mul(c_out).add(p.up.mul(s_out));
    let n_wing = p.up.mul(c_in).sub(rs.mul(s_in));

    let camber = 0.18 + 0.82 * n_wing.2.abs();
    let p0 = rs.mul(0.055).add(p.up.mul(0.015)).add(p.fwd.mul(0.11));
    let p1 = p0
        .add(w_in.mul(0.44 - 0.05 * p.tuck))
        .add(p.fwd.mul(0.05 - 0.07 * p.tuck));
    let p2 = p1
        .add(w_out.mul(0.74 - 0.07 * p.tuck))
        .sub(p.fwd.mul(0.50 + 0.24 * p.tuck));
    let p3 = rs.mul(0.045).sub(p.up.mul(0.01)).sub(p.fwd.mul(0.22));
    let p4 = p1
        .sub(p.fwd.mul(0.26 * camber + 0.04))
        .sub(w_in.mul(0.05))
        .sub(p.up.mul(0.015));

    let d_arm1 = sd_triangle(q, p0.xy(), p1.xy(), p4.xy());
    let d_arm2 = sd_triangle(q, p0.xy(), p4.xy(), p3.xy());
    let d_prim = sd_triangle(q, p1.xy(), p2.xy(), p4.xy());
    // Leading-edge camber thickness prevents razor vanishing at 90-degree knife-edge 3D roll
    let (d_le1, _) = sd_segment(q, p0.xy(), p1.xy());
    let (d_le2, h_le2) = sd_segment(q, p1.xy(), p2.xy());
    let d_camber = (d_le1 - 0.025).min(d_le2 - mix(0.023, 0.008, h_le2));

    let d_wing = smin(d_arm1.min(d_arm2), d_prim, 0.024).min(d_camber) - 0.007;
    let z_mean = (p0.2 + p1.2 + p2.2) * (1.0 / 3.0);
    if d_wing > aa {
        return ([0.0; 4], z_mean);
    }

    let cov = 1.0 - smoothstep(-aa * 0.45, aa, d_wing);
    // Dorsal vs ventral wing face in 3D camera space (`n_wing.2 > 0` = viewing glossy indigo upper wing)
    let dorsal_vis = smoothstep(-0.14, 0.14, n_wing.2);
    let n_vis = if n_wing.2 >= 0.0 {
        n_wing
    } else {
        n_wing.mul(-1.0)
    };
    let diff = n_vis.dot(sun).clamp(0.0, 1.0);
    let spec = diff.powf(5.0) * dorsal_vis;

    // Span gradient darkens toward outer primary tips
    let tip_t = ((q.sub(p0.xy()).dot(p2.xy().sub(p0.xy())))
        / (p2.xy().sub(p0.xy()).dot(p2.xy().sub(p0.xy()))).max(0.05))
    .clamp(0.0, 1.0);

    // Dorsal: iridescent midnight steel-indigo; Ventral: warm buff-grey underwing coverts + slate primaries
    let dor_r = mix(0.11, 0.06, tip_t) + 0.14 * diff + 0.20 * spec;
    let dor_g = mix(0.18, 0.09, tip_t) + 0.18 * diff + 0.30 * spec;
    let dor_b = mix(0.34, 0.18, tip_t) + 0.28 * diff + 0.44 * spec;

    let ven_r = mix(0.66, 0.28, tip_t) * (0.68 + 0.36 * diff);
    let ven_g = mix(0.62, 0.27, tip_t) * (0.68 + 0.36 * diff);
    let ven_b = mix(0.57, 0.30, tip_t) * (0.68 + 0.36 * diff);

    let wr = mix(ven_r, dor_r, dorsal_vis).clamp(0.0, 1.0);
    let wg = mix(ven_g, dor_g, dorsal_vis).clamp(0.0, 1.0);
    let wb = mix(ven_b, dor_b, dorsal_vis).clamp(0.0, 1.0);
    ([wr * cov, wg * cov, wb * cov, cov], z_mean)
}

fn eval_swallow_body_and_tail_3d(q: V2, p: &SwallowPose, aa: f32, sun: V3) -> [f32; 4] {
    // 1. Deeply forked swallowtail streamers + inner tail fan
    let tail_root = p.fwd.mul(-0.28);
    let spread = 0.11 + 0.11 * p.tail_spread;
    let streamer_l = p.fwd.mul(-0.96).sub(p.right.mul(spread)).sub(p.up.mul(0.02));
    let streamer_r = p.fwd.mul(-0.96).add(p.right.mul(spread)).sub(p.up.mul(0.02));
    let fan_l = p.fwd.mul(-0.54).sub(p.right.mul(spread * 0.62));
    let fan_r = p.fwd.mul(-0.54).add(p.right.mul(spread * 0.62));

    let (d_sl, hl) = sd_segment(q, tail_root.xy(), streamer_l.xy());
    let (d_sr, hr) = sd_segment(q, tail_root.xy(), streamer_r.xy());
    let d_fan = sd_triangle(q, tail_root.xy(), fan_l.xy(), fan_r.xy());
    let d_tail = (d_sl - mix(0.030, 0.009, hl))
        .min(d_sr - mix(0.030, 0.009, hr))
        .min(d_fan - 0.006);

    let mut acc = [0.0_f32; 4];
    if d_tail < aa {
        let t_cov = 1.0 - smoothstep(-aa * 0.4, aa, d_tail);
        let dor_vis = smoothstep(-0.2, 0.2, p.up.2);
        let tr = mix(0.24, 0.09, dor_vis);
        let tg = mix(0.24, 0.13, dor_vis);
        let tb = mix(0.27, 0.24, dor_vis);
        acc = [tr * t_cov, tg * t_cov, tb * t_cov, t_cov];
    }

    // 2. Streamlined 3D torpedo fuselage + head + rufous throat
    let nose = p.fwd.mul(0.35);
    let rump = p.fwd.mul(-0.34);
    let (d_axis, h_body) = sd_segment(q, rump.xy(), nose.xy());
    // Spindle profile: widest across chest (h_body ~ 0.66), tapering to tail & pointed bill
    let prof = (1.0 - ((h_body - 0.60) / 0.62).powi(2)).max(0.0).sqrt();
    let rad_body = 0.022 + 0.098 * prof;
    let d_body = d_axis - rad_body;

    if d_body < aa {
        let b_cov = 1.0 - smoothstep(-aa * 0.45, aa, d_body);
        // Reconstruct approximate 3D surface normal on the cylindrical spindle
        let axis_pt = V2(
            rump.0 + (nose.0 - rump.0) * h_body,
            rump.1 + (nose.1 - rump.1) * h_body,
        );
        let lat_x = (q.0 - axis_pt.0) / rad_body.max(0.02);
        let lat_y = (q.1 - axis_pt.1) / rad_body.max(0.02);
        let nz = (1.0 - (lat_x * lat_x + lat_y * lat_y).min(0.96)).sqrt();
        let n_surf = V3(lat_x, lat_y, nz).norm_or(V3(0.0, 0.0, 1.0));

        // `dorsal_k`: +1 on back/crown, -1 on belly/throat (reacts dynamically to 3D roll & pitch!)
        let dorsal_k = n_surf.dot(p.up);
        let dor_mask = smoothstep(-0.08, 0.22, dorsal_k);
        let diff = n_surf.dot(sun).clamp(0.0, 1.0);
        let spec = diff.powf(6.0) * dor_mask;

        // Dorsal iridescent midnight steel-blue
        let dor_r = 0.08 + 0.14 * diff + 0.22 * spec;
        let dor_g = 0.14 + 0.20 * diff + 0.34 * spec;
        let dor_b = 0.29 + 0.30 * diff + 0.48 * spec;

        // Ventral warm cream-buff belly + dark collar + barn swallow rufous-chestnut throat
        let throat_zone = smoothstep(0.68, 0.84, h_body);
        let collar_zone = smoothstep(0.56, 0.66, h_body) * (1.0 - throat_zone);
        let mut ven_r = mix(0.92, 0.72, throat_zone);
        let mut ven_g = mix(0.87, 0.25, throat_zone);
        let mut ven_b = mix(0.79, 0.15, throat_zone);
        ven_r = mix(ven_r, 0.12, collar_zone * 0.75) * (0.66 + 0.38 * diff);
        ven_g = mix(ven_g, 0.15, collar_zone * 0.75) * (0.66 + 0.38 * diff);
        ven_b = mix(ven_b, 0.24, collar_zone * 0.75) * (0.66 + 0.38 * diff);

        // Tiny dark beak tip at h_body > 0.92
        let beak = smoothstep(0.91, 0.98, h_body);
        let br = mix(mix(ven_r, dor_r, dor_mask), 0.08, beak).clamp(0.0, 1.0);
        let bg = mix(mix(ven_g, dor_g, dor_mask), 0.08, beak).clamp(0.0, 1.0);
        let bb = mix(mix(ven_b, dor_b, dor_mask), 0.10, beak).clamp(0.0, 1.0);

        acc[0] = br * b_cov + acc[0] * (1.0 - b_cov);
        acc[1] = bg * b_cov + acc[1] * (1.0 - b_cov);
        acc[2] = bb * b_cov + acc[2] * (1.0 - b_cov);
        acc[3] = b_cov + acc[3] * (1.0 - b_cov);
    }

    acc
}

fn premul_over(top: [f32; 4], bot: [f32; 4]) -> [f32; 4] {
    if top[3] <= 0.0005 {
        return bot;
    }
    let om = 1.0 - top[3];
    [
        top[0] + bot[0] * om,
        top[1] + bot[1] * om,
        top[2] + bot[2] * om,
        top[3] + bot[3] * om,
    ]
}

fn render_swallow_pose(px: [f32; 2], p: &SwallowPose) -> [f32; 4] {
    if p.alpha <= 0.003 {
        return [0.0; 4];
    }
    let s = p.scale.max(4.0);
    let q = V2((px[0] - p.pos.0) / s, (px[1] - p.pos.1) / s);
    if q.dot(q) > 1.52 * 1.52 {
        return [0.0; 4];
    }

    let aa = (1.25 / s).clamp(0.025, 0.14);
    let sun = V3(-0.38, -0.62, 0.68).norm_or(V3(0.0, -0.7, 0.7));

    let (w_left, z_left) = eval_swallow_wing_3d(q, -1.0, p, aa, sun);
    let (w_right, z_right) = eval_swallow_wing_3d(q, 1.0, p, aa, sun);
    let body = eval_swallow_body_and_tail_3d(q, p, aa, sun);

    // True 3D back-to-front wing/body occlusion
    let (far_w, near_w) = if z_left <= z_right {
        (w_left, w_right)
    } else {
        (w_right, w_left)
    };
    let mut comp = premul_over(near_w, premul_over(body, far_w));
    if comp[3] <= 0.001 {
        return [0.0; 4];
    }

    // Subtle atmospheric aerial perspective on distant swallows
    let haze_k = p.haze * 0.24;
    let inv_a = 1.0 / comp[3];
    let r = mix(comp[0] * inv_a, 0.62, haze_k);
    let g = mix(comp[1] * inv_a, 0.70, haze_k);
    let b = mix(comp[2] * inv_a, 0.84, haze_k);
    let a = comp[3] * p.alpha * mix(1.0, 0.80, p.haze);
    comp = [r * a, g * a, b * a, a];
    comp
}

/// Simulates the swallow flock at `t_sec` and returns one zero-area pose record per visible bird.
pub fn pose_instances_seeded(
    overlay_rect: [f32; 4],
    t_sec: f32,
    params: SwallowParams,
    flock_seed: u32,
) -> Vec<SdfPrimitiveInstance> {
    let origin = [overlay_rect[0], overlay_rect[1]];
    let poses = simulate_flock_poses(
        overlay_rect[2].max(1.0),
        overlay_rect[3].max(1.0),
        t_sec,
        &params,
        flock_seed,
    );
    let mut out = Vec::with_capacity(poses.len().min(MAX_POSES));
    for p in poses.iter().take(MAX_POSES) {
        out.push(pack_pose(p, origin));
    }
    out
}

/// Emits one tight bounding quad `SdfPrimitiveInstance` per visible swallow (sorted back-to-front),
/// eliminating full-screen overdraw and dynamic SSBO loops in `sdf_uber.frag`.
#[allow(clippy::too_many_arguments)]
pub fn emit_swallow_quads_seeded(
    overlay_rect: [f32; 4],
    clip_rect: [f32; 4],
    t_sec: f32,
    params: SwallowParams,
    flock_seed: u32,
    eff_alpha: f32,
    rot_y: f32,
    rot_z: f32,
    out: &mut Vec<SdfPrimitiveInstance>,
) {
    emit_swallow_quads_for_page(
        overlay_rect,
        clip_rect,
        t_sec,
        params,
        flock_seed,
        0,
        eff_alpha,
        rot_y,
        rot_z,
        out,
    );
}

/// Emits tight swallow quads for a Home Screen page offset by `page_delta_screens`
/// (`page_index - anchor_page_index`) relative to the flock's anchored page:
/// - On the anchored page (`page_delta_screens == 0`), renders the flock pinned to that page.
/// - On neighboring pages (`page_delta_screens == +-1`, etc.), the sky stays empty except for any
///   swallows whose aerial trajectory crosses the page boundary (`x < 0` or `x > w`), which glide
///   seamlessly across the seam onto the neighboring page!
#[allow(clippy::too_many_arguments)]
pub fn emit_swallow_quads_for_page(
    overlay_rect: [f32; 4],
    clip_rect: [f32; 4],
    t_sec: f32,
    params: SwallowParams,
    flock_seed: u32,
    page_delta_screens: i32,
    eff_alpha: f32,
    rot_y: f32,
    rot_z: f32,
    out: &mut Vec<SdfPrimitiveInstance>,
) {
    if eff_alpha <= 0.003 || page_delta_screens.abs() > 3 {
        return;
    }
    let ox = overlay_rect[0];
    let oy = overlay_rect[1];
    let w = overlay_rect[2].max(1.0);
    let h = overlay_rect[3].max(1.0);
    let x_shift = (page_delta_screens as f32) * w;
    let poses = simulate_flock_poses_window(w, h, t_sec, &params, flock_seed, x_shift, x_shift + w);
    if poses.is_empty() {
        return;
    }
    let packed_mat = pack_material_border_and_rot(
        ShaderMaterialId::GlobalSwallows,
        BorderShaderEffect::None,
        rot_y,
        rot_z,
    );
    let has_3d_or_wheel = rot_y.abs() >= 0.0005 || rot_z.abs() >= 0.0005;
    // Clip each bird quad cleanly to this page's own boundaries so boundary-straddling swallows
    // split seamlessly across adjacent 2D or 3D-rotated page faces without double-draw or gaps.
    let page_clip = if has_3d_or_wheel {
        overlay_rect
    } else {
        let cx0 = ox.max(clip_rect[0]);
        let cy0 = oy.max(clip_rect[1]);
        let cx1 = (ox + w).min(clip_rect[0] + clip_rect[2]);
        let cy1 = (oy + h).min(clip_rect[1] + clip_rect[3]);
        if cx1 <= cx0 + 0.5 || cy1 <= cy0 + 0.5 {
            return;
        }
        [cx0, cy0, cx1 - cx0, cy1 - cy0]
    };

    for p in poses.iter().take(MAX_POSES) {
        let reach = p.scale * 1.56 + 2.0;
        let local_x = p.pos.0 - x_shift;
        let cx = ox + local_x;
        let cy = oy + p.pos.1;
        if cx + reach < page_clip[0]
            || cx - reach > page_clip[0] + page_clip[2]
            || cy + reach < page_clip[1]
            || cy - reach > page_clip[1] + page_clip[3]
        {
            continue;
        }
        out.push(SdfPrimitiveInstance {
            rect: [cx - reach, cy - reach, reach * 2.0, reach * 2.0],
            corner_radii: [cx, cy, p.scale, p.flap],
            clip_rect: page_clip,
            fill_color_start: [p.right.0, p.right.1, p.right.2, p.tuck],
            fill_color_end: [p.up.0, p.up.1, p.up.2, p.tail_spread],
            border_color: [p.fwd.0, p.fwd.1, p.fwd.2, p.haze],
            shadow_color: [(p.alpha * eff_alpha).clamp(0.0, 1.0), p.seed as f32, 0.0, POSE_MAGIC],
            params: [0.0, 0.0, 2.0, packed_mat],
        });
    }
}

/// Evaluates a single tight swallow quad `SdfPrimitiveInstance` at `(px, py)`, returning straight-alpha `[r, g, b, a]`.
pub fn evaluate_swallow_quad_pixel(px: f32, py: f32, inst: &SdfPrimitiveInstance) -> [f32; 4] {
    let p = SwallowPose {
        pos: V2(inst.corner_radii[0], inst.corner_radii[1]),
        scale: inst.corner_radii[2],
        flap: inst.corner_radii[3],
        right: V3(
            inst.fill_color_start[0],
            inst.fill_color_start[1],
            inst.fill_color_start[2],
        ),
        tuck: inst.fill_color_start[3],
        up: V3(
            inst.fill_color_end[0],
            inst.fill_color_end[1],
            inst.fill_color_end[2],
        ),
        tail_spread: inst.fill_color_end[3],
        fwd: V3(
            inst.border_color[0],
            inst.border_color[1],
            inst.border_color[2],
        ),
        haze: inst.border_color[3],
        alpha: inst.shadow_color[0],
        seed: inst.shadow_color[1].round().max(0.0) as u32,
    };
    let c = render_swallow_pose([px, py], &p);
    if c[3] <= 0.0015 {
        return [0.0; 4];
    }
    [
        (c[0] / c[3]).clamp(0.0, 1.0),
        (c[1] / c[3]).clamp(0.0, 1.0),
        (c[2] / c[3]).clamp(0.0, 1.0),
        c[3].clamp(0.0, 1.0),
    ]
}

/// CPU reference evaluator for `GlobalSwallows` (`mat == 25`), returning straight-alpha `[r, g, b, a]`.
pub fn evaluate_global_swallows_seeded(
    lx: f32,
    ly: f32,
    w: f32,
    h: f32,
    t_sec: f32,
    params: SwallowParams,
    flock_seed: u32,
) -> [f32; 4] {
    let poses = simulate_flock_poses(w.max(1.0), h.max(1.0), t_sec, &params, flock_seed);
    if poses.is_empty() {
        return [0.0; 4];
    }
    let mut acc = [0.0_f32; 4];
    for p in &poses {
        let c = render_swallow_pose([lx, ly], p);
        acc = premul_over(c, acc);
    }
    if acc[3] <= 0.0015 {
        return [0.0; 4];
    }
    [
        (acc[0] / acc[3]).clamp(0.0, 1.0),
        (acc[1] / acc[3]).clamp(0.0, 1.0),
        (acc[2] / acc[3]).clamp(0.0, 1.0),
        acc[3].clamp(0.0, 1.0),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swallows_flock_intermittently_and_twist_in_3d() {
        let params = SwallowParams {
            speed: 0.65,
            flock_density: 0.60,
            frequency: 0.45,
            bird_count_scale: 1.10,
        };
        // At t = 1.2s (during initial pass), multiple swallows are visible on screen
        let active_poses = simulate_flock_poses(540.0, 1160.0, 1.2, &params, 0);
        assert!(
            active_poses.len() >= 10,
            "expected visible swallow flock during pass, got {}",
            active_poses.len()
        );

        // Verify 3D banking/rolling varies `up.2` across the pass and preserves SO(3) orthonormality
        let mut min_up_z = 1.0_f32;
        let mut max_up_z = -1.0_f32;
        for step in 0..25 {
            let ps = simulate_flock_poses(540.0, 1160.0, step as f32 * 0.22, &params, 0);
            for p in &ps {
                assert!((p.right.len() - 1.0).abs() < 1e-3);
                assert!((p.up.len() - 1.0).abs() < 1e-3);
                assert!((p.fwd.len() - 1.0).abs() < 1e-3);
                assert!(p.right.dot(p.fwd).abs() < 1e-3);
                min_up_z = min_up_z.min(p.up.2);
                max_up_z = max_up_z.max(p.up.2);
            }
        }
        assert!(
            max_up_z - min_up_z > 0.45,
            "swallows must roll and twist in 3D (up.z span = {}..{})",
            min_up_z,
            max_up_z
        );

        // During the quiet gap between passes, 0 pose instances are emitted
        let pass_dur = flock_pass_duration_seconds(params.speed);
        let quiet_t = pass_dur * 1.05; // shifted by +0.14*pass_dur => 1.19*pass_dur (inside gap)
        let quiet_poses = simulate_flock_poses(540.0, 1160.0, quiet_t, &params, 0);
        assert!(quiet_poses.is_empty(), "sky must be quiet between intermittent flock visits");
    }

    #[test]
    fn swallow_count_density_speed_and_frequency_controls_scale_properly() {
        assert_eq!(active_swallow_count(0.50), 5);
        assert_eq!(active_swallow_count(1.70), MAX_BIRDS);
        // Max speed is 4.25 (2.5x the previous 1.70 max, > 7.5x the 0.55 gentle minimum)
        assert!((flight_speed_multiplier(1.0) - 4.25).abs() < 1e-3);
        assert!(flight_speed_multiplier(1.0) > flight_speed_multiplier(0.15) * 7.5);
        // Extended 2x on-screen wheeling duration (~11-15s at moderate speeds)
        assert!(flock_pass_duration_seconds(0.45) > 10.5);
        assert!(flock_gap_seconds(0.0) > flock_gap_seconds(1.0) * 20.0);

        let p = &simulate_flock_poses(540.0, 1160.0, 1.8, &SwallowParams::default(), 0)[0];
        let body_px = render_swallow_pose([p.pos.0, p.pos.1], p);
        assert!(body_px[3] > 0.75, "swallow body center must render crisply");
    }

    #[test]
    fn swallows_stay_pinned_to_anchor_page_and_cross_boundary_onto_adjacent_page() {
        let params = SwallowParams {
            speed: 0.50,
            flock_density: 0.35,
            frequency: 0.55,
            bird_count_scale: 1.25,
        };
        let rect = [0.0, 0.0, 540.0, 1160.0];
        assert_eq!(current_swallow_episode(2.5, &params), Some(0));

        // Mid-wheeling inside the anchor page (`t = 3.2s`): anchor page has the flock, while
        // a page 2 screens away (`page_delta = +2`) is completely empty sky!
        let mut anchor_quads = Vec::new();
        let mut far_page_quads = Vec::new();
        emit_swallow_quads_for_page(rect, rect, 3.2, params, 0, 0, 1.0, 0.0, 0.0, &mut anchor_quads);
        emit_swallow_quads_for_page(rect, rect, 3.2, params, 0, 2, 1.0, 0.0, 0.0, &mut far_page_quads);
        assert!(!anchor_quads.is_empty(), "anchor page must contain the pinned swallow flock");
        assert!(far_page_quads.is_empty(), "unreached distant page must remain empty sky");

        // As episode 0 exits rightward across `x = w` (`arch == 0`), birds cross the boundary
        // onto `page_delta = +1` (the right neighbor page)!
        let pass_dur = flock_pass_duration_seconds(params.speed);
        let mut saw_boundary_crossing = false;
        for step in 0..40 {
            let t = pass_dur * (0.72 + step as f32 * 0.01);
            let mut right_neighbor = Vec::new();
            emit_swallow_quads_for_page(rect, rect, t, params, 0, 1, 1.0, 0.0, 0.0, &mut right_neighbor);
            if !right_neighbor.is_empty() {
                saw_boundary_crossing = true;
                break;
            }
        }
        assert!(
            saw_boundary_crossing,
            "swallows crossing x > w must appear seamlessly on the adjacent right page (page_delta = +1)"
        );
    }
}
