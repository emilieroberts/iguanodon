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

//! CPU multi-level depth simulation and reference mirror of the `GlobalFireflies` (`mat == 23`)
//! material in `shaders/sdf_uber.frag`.
//!
//! Small, articulated bioluminescent beetles (tiny head with delicate curved filiform antennae,
//! pinched pronotum/thorax, narrow parted elytra, whisper-faint swept-back hindwing flutter, and a
//! longer segmented oval glowing abdomen/butt) fly along curvy, meandering insect trajectories.
//! Each firefly occupies its own stratified Z depth level (`Z in 0.72..3.05`) and stays close to
//! that Z level as it roams in smooth C^2 B-spline loops, serpentine S-curves, and lazy curlicues.

use crate::{
    color_cycling_spectrum, pack_material_border_and_rot, BorderShaderEffect, SdfPrimitiveInstance,
    ShaderMaterialId,
};

/// Maximum number of simultaneously simulated fireflies (`density = 100%`).
pub const MAX_SLOTS: usize = 32;
/// Maximum number of pose records uploaded per frame.
pub const MAX_POSES: usize = MAX_SLOTS;
/// Marker stored in the overlay instance's `shadow_color.y` when pose records precede it.
pub const POSE_MAGIC: f32 = 23.0;

const TAU: f32 = std::f32::consts::TAU;
const Z_NEAR: f32 = 0.65;
const Z_FAR: f32 = 3.45;

/// Parameters for [`evaluate_global_fireflies_seeded`] and [`pose_instances_seeded`] (`mat == 23`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FireflyParams {
    /// Overall lantern brightness / opacity (`0.0..1.0`).
    pub intensity: f32,
    /// Firefly count density (`0.10..1.0` -> `4..32` bugs).
    pub density: f32,
    /// Sustained glow duration slider (`0.0..1.0` -> `0.75s..5.60s` sustained glow).
    pub glow_duration: f32,
    /// Flight speed scale (`0.50..1.70`).
    pub speed_scale: f32,
    /// User firefly size multiplier (`0.50..1.70`, default `1.00`).
    pub size_scale: f32,
    /// Primary lantern core tint RGB (`0.0..1.0`).
    pub primary_rgb: [f32; 3],
    /// Secondary outer lantern aura RGB (`0.0..1.0`).
    pub secondary_rgb: [f32; 3],
    /// When `true`, each firefly cycles gently through the bioluminescent spectrum.
    pub rainbow_cycle: bool,
}

impl Default for FireflyParams {
    fn default() -> Self {
        Self {
            intensity: 0.90,
            density: 0.55,
            glow_duration: 0.50,
            speed_scale: 1.00,
            size_scale: 1.00,
            primary_rgb: [0.78, 1.00, 0.24],
            secondary_rgb: [0.36, 0.92, 0.14],
            rainbow_cycle: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct FireflyPose {
    pos: [f32; 2],
    head: [f32; 2],
    pri_rgb: [f32; 3],
    sec_rgb: [f32; 3],
    glow: f32,
    intensity: f32,
    body_len_px: f32,
    halo_rad_px: f32,
    /// Normalized proximity (`0.0` = deepest distant background, `1.0` = closest 3D foreground).
    depth_near: f32,
    /// Camera-space depth `Z` used for strict back-to-front painter's sorting.
    z_world: f32,
    wing_phase: f32,
    /// Normalized 3D velocity Z component (`< 0` = flying toward viewer, `> 0` = flying away).
    pitch_z: f32,
    /// Centripetal 3D banking roll (`-0.85..+0.85`) tilting near vs far gossamer wings.
    bank_roll: f32,
    /// Optical Depth-of-Field blur (`0.0` = sharp focal plane, up to `0.78` for very close bokeh / far mist).
    dof_blur: f32,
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

/// Maps normalized density (`0.10..1.00`) to `4..=MAX_SLOTS` active fireflies.
#[inline]
pub fn active_firefly_count(density: f32) -> usize {
    let t = ((density.clamp(0.05, 1.0) - 0.10) / 0.90).clamp(0.0, 1.0);
    (4.0 + t * (MAX_SLOTS as f32 - 4.0)).round() as usize
}

/// Maps normalized glow duration slider (`0.0..1.0`) to sustained glow seconds (`0.75s..5.60s`).
#[inline]
pub fn sustained_glow_seconds(glow_duration: f32) -> f32 {
    let d = glow_duration.clamp(0.0, 1.0);
    0.75 + 4.85 * d.powf(1.15)
}

fn eval_closed_bspline_8<F: Fn(u32) -> [f32; 2]>(s_param: f32, wp: F) -> ([f32; 2], [f32; 2]) {
    let seg_f = s_param.rem_euclid(8.0);
    let seg_i = seg_f.floor() as u32;
    let u = seg_f - (seg_i as f32);
    let u2 = u * u;
    let u3 = u2 * u;
    let om = 1.0 - u;

    // C^2-continuous uniform cubic B-spline basis & tangent derivative
    let b0 = (om * om * om) * (1.0 / 6.0);
    let b1 = (3.0 * u3 - 6.0 * u2 + 4.0) * (1.0 / 6.0);
    let b2 = (-3.0 * u3 + 3.0 * u2 + 3.0 * u + 1.0) * (1.0 / 6.0);
    let b3 = u3 * (1.0 / 6.0);

    let db0 = -0.5 * om * om;
    let db1 = 1.5 * u2 - 2.0 * u;
    let db2 = -1.5 * u2 + u + 0.5;
    let db3 = 0.5 * u2;

    let p0 = wp(seg_i);
    let p1 = wp(seg_i + 1);
    let p2 = wp(seg_i + 2);
    let p3 = wp(seg_i + 3);

    let pos = [
        b0 * p0[0] + b1 * p1[0] + b2 * p2[0] + b3 * p3[0],
        b0 * p0[1] + b1 * p1[1] + b2 * p2[1] + b3 * p3[1],
    ];
    let tang = [
        db0 * p0[0] + db1 * p1[0] + db2 * p2[0] + db3 * p3[0],
        db0 * p0[1] + db1 * p1[1] + db2 * p2[1] + db3 * p3[1],
    ];
    (pos, tang)
}

fn simulate_slot(
    slot: u32,
    total_slots: u32,
    flock_seed: u32,
    t_sec: f32,
    w: f32,
    h: f32,
    params: &FireflyParams,
) -> FireflyPose {
    let min_dim = w.min(h).max(260.0);
    let spd_norm = ((params.speed_scale.clamp(0.40, 2.00) - 0.50) / 1.20).clamp(0.0, 1.15);
    let speed_mul = 0.44 + 1.16 * spd_norm;
    let size_mul = if params.size_scale > 0.05 {
        params.size_scale.clamp(0.45, 2.00)
    } else {
        1.0
    };

    let h_z = hash01(slot, 1, flock_seed);
    let h_ph = hash01(slot, 2, flock_seed);
    let h_fx1 = hash01(slot, 3, flock_seed);
    let h_fy1 = hash01(slot, 4, flock_seed);
    let h_fx2 = hash01(slot, 5, flock_seed);
    let h_fy2 = hash01(slot, 6, flock_seed);
    let h_dark = hash01(slot, 7, flock_seed);
    let h_flk = hash01(slot, 8, flock_seed);
    let h_sz = hash01(slot, 9, flock_seed);
    let h_fz = hash01(slot, 10, flock_seed);

    // Stratified per-bug Z levels: every bug gets its own varied depth plane across near, mid,
    // and far layers (full [0..1] Latin-hypercube-style stratification), while staying very close
    // (+-3%) to that assigned Z level throughout flight.
    let n_slots = total_slots.max(4) as f32;
    let strat_q = ((slot as f32 + 0.12 + 0.76 * h_z) / n_slots).clamp(0.0, 1.0);
    let z_home = mix(Z_NEAR, Z_FAR, strat_q.powf(1.05));
    let z_hover_amp = z_home * 0.026;

    let inv_min = 1.0 / Z_FAR;
    let inv_max = 1.0 / Z_NEAR;
    let home_near = (((1.0 / z_home) - inv_min) / (inv_max - inv_min)).clamp(0.0, 1.0);

    // Bioluminescent glow lifecycle: dark flight -> gentle warm-up -> sustained flickering glow -> smooth fade
    let sustain_s = sustained_glow_seconds(params.glow_duration);
    let rise_s = 0.52;
    let fade_s = 0.84;
    let lit_total = rise_s + sustain_s + fade_s;
    let dark_base = mix(2.1, 5.4, h_dark);
    let cycle_s = lit_total + dark_base;

    let t_cycle = t_sec + h_ph * cycle_s * 1.37;
    let cycle_idx = (t_cycle / cycle_s).floor().max(0.0) as u32;
    let cycle_jitter = (hash01(slot ^ cycle_idx.wrapping_mul(17), 19, flock_seed) - 0.5) * 0.45;
    let local_t = (t_cycle - (t_cycle / cycle_s).floor() * cycle_s + cycle_jitter).max(0.0);

    let (env, j_swoop) = if local_t >= lit_total {
        (0.0, 0.0)
    } else if local_t < rise_s {
        let s = smoothstep(0.0, rise_s, local_t);
        (s * s * (3.0 - 2.0 * s), 0.25 * s)
    } else if local_t < rise_s + sustain_s {
        let u = (local_t - rise_s) / sustain_s.max(0.05);
        (1.0, 0.25 + 0.75 * smoothstep(0.0, 1.0, u))
    } else {
        let f = 1.0 - smoothstep(0.0, fade_s, local_t - rise_s - sustain_s);
        (f * f, f)
    };

    let glow = if env > 0.001 {
        let f1 = (t_sec * (7.4 + 3.8 * h_flk) + h_ph * 19.0).sin();
        let f2 = (t_sec * (14.8 + 5.3 * h_fx2) + h_flk * 31.0).sin();
        let dip_wave = (t_sec * (2.5 + 1.5 * h_fy2) + h_dark * 13.0).sin().max(0.0);
        let flicker = 0.87 + 0.08 * f1 + 0.05 * f2 - 0.15 * dip_wave.powi(6);
        (env * flicker).clamp(0.0, 1.0)
    } else {
        0.0
    };

    // 8 deterministic waypoints forming a twisted figure-8 / clover roaming loop per bug
    // spread evenly across the full height and width of portrait & landscape screens
    let cx_home = 0.50 + (hash01(slot, 11, flock_seed) - 0.5) * 0.54;
    let cy_home = 0.50 + (hash01(slot, 12, flock_seed) - 0.5) * 0.64;
    let loop_span = mix(0.62, 1.12, home_near);
    let rx_loop = (0.14 + 0.14 * h_fx1) * loop_span;
    let ry_loop = (0.13 + 0.14 * h_fy1) * loop_span;
    let dir_sgn = if (slot & 1) == 0 { 1.0 } else { -1.0 };

    let waypoint = |k: u32| -> [f32; 2] {
        let idx = k & 7;
        let th = ((idx as f32) * (TAU / 8.0) + h_ph * TAU) * dir_sgn;
        let jx = (hash01(slot, 30 + idx, flock_seed) - 0.5) * 0.22 * loop_span;
        let jy = (hash01(slot, 40 + idx, flock_seed) - 0.5) * 0.22 * loop_span;
        let px = (cx_home
            + rx_loop * th.cos()
            + 0.09 * loop_span * (2.0 * th + h_fx2 * TAU).sin()
            + jx)
            .clamp(0.08, 0.92);
        let py = (cy_home
            + ry_loop * (th + 0.38).sin()
            + 0.09 * loop_span * (2.0 * th + h_fy2 * TAU).cos()
            + jy)
            .clamp(0.08, 0.92);
        [px, py]
    };

    // Depth-layered flight speed parallax: closer Z levels traverse screen briskly while distant Z levels drift gently
    let depth_spd = mix(0.52, 1.18, home_near);
    let base_rate = (0.34 + 0.16 * h_fx1) * speed_mul * depth_spd;
    let depth_amp = mix(0.48, 1.12, home_near);

    // Curvy, bug-like 2D+Z trajectory: C^2 B-spline loop + lively serpentine S-curves + lazy curlicues
    let state_at = |tau_t: f32, swoop: f32| -> ([f32; 2], f32) {
        // Buggy surge-and-meander cadence (monotonically advancing, slowing slightly into tight curls)
        let lin_u = tau_t * base_rate;
        let s_param = lin_u + 0.12 * (lin_u * 2.4 + h_flk * TAU).sin() + h_ph * 8.0;
        let (sp_pos, sp_tan) = eval_closed_bspline_8(s_param, waypoint);

        let tx_px = sp_tan[0] * w;
        let ty_px = sp_tan[1] * h;
        let t_len = (tx_px * tx_px + ty_px * ty_px).sqrt().max(1e-3);
        let nx_perp = -ty_px / t_len;
        let ny_perp = tx_px / t_len;

        let p1 = h_ph * TAU;
        let p2 = h_dark * TAU;
        let p3 = h_flk * TAU;

        // Multi-harmonic serpentine S-curve perpendicular to carrier spline
        let serp_px = (0.048 + 0.030 * h_fx2)
            * min_dim
            * depth_amp
            * ((lin_u * 6.8 + p1).sin() + 0.48 * (lin_u * 12.6 + p2).cos());

        // Charming tight insect curlicue loops & hover bobbing
        let curl_ang = (lin_u * (8.4 + 3.6 * h_fy2) + p3) * dir_sgn;
        let curl_env = 0.52 + 0.48 * (lin_u * 2.2 + p2).sin();
        let curl_r = (0.022 + 0.016 * h_fz) * min_dim * depth_amp * curl_env;

        let swoop_px = swoop * (0.020 * min_dim) * depth_amp;

        let x_px = (sp_pos[0] * w + nx_perp * serp_px + curl_r * curl_ang.cos())
            .clamp(0.05 * w, 0.95 * w);
        let y_px = (sp_pos[1] * h + ny_perp * serp_px + curl_r * curl_ang.sin() - swoop_px)
            .clamp(0.05 * h, 0.95 * h);

        let z_world = (z_home + z_hover_amp * (lin_u * 1.4 + p1).sin()).clamp(Z_NEAR * 0.95, Z_FAR * 1.05);
        ([x_px, y_px], z_world)
    };

    let dt_vel = 0.045;
    let (p_prv, _) = state_at((t_sec - dt_vel).max(0.0), j_swoop);
    let (p_now, z_now) = state_at(t_sec, j_swoop);
    let (p_nxt, _) = state_at(t_sec + dt_vel, j_swoop);

    let vx = p_nxt[0] - p_prv[0];
    let vy = p_nxt[1] - p_prv[1];
    let v2_len = (vx * vx + vy * vy).sqrt();
    let head = if v2_len > 1e-4 {
        [vx / v2_len, vy / v2_len]
    } else {
        [0.0, -1.0]
    };

    // Gentle turn-curvature sway for antennae & wings
    let vx0 = p_now[0] - p_prv[0];
    let vy0 = p_now[1] - p_prv[1];
    let vx1 = p_nxt[0] - p_now[0];
    let vy1 = p_nxt[1] - p_now[1];
    let v0_len = (vx0 * vx0 + vy0 * vy0).sqrt();
    let v1_len = (vx1 * vx1 + vy1 * vy1).sqrt();
    let bank_roll = if v0_len > 1e-3 && v1_len > 1e-3 {
        let cross = (vx0 * vy1 - vy0 * vx1) / (v0_len * v1_len);
        (cross * 3.8).clamp(-0.65, 0.65)
    } else {
        0.0
    };

    let inv_z = 1.0 / z_now;
    let depth_near = ((inv_z - inv_min) / (inv_max - inv_min)).clamp(0.0, 1.0);

    // Compact, small realistic insect body scale (`s` = ~1.35px far .. ~7.1px close at `size_scale = 1.0`)
    // across the varied Z levels (~4.8x spread across the swarm).
    let persp_scale = 1.0 / z_now;
    let bio_var = 0.88 + 0.24 * h_sz;
    let body_len_px = (0.0086 * min_dim * size_mul * bio_var * persp_scale)
        .clamp(1.10 * size_mul.min(1.0), 11.8 * size_mul.max(1.0));

    let far_mist = (1.0 - smoothstep(0.04, 0.26, depth_near)) * 0.25;
    let halo_rad_px = body_len_px * mix(2.8, 4.1, depth_near);
    let wing_phase = (t_sec * (44.0 + 14.0 * h_fx1) + h_ph * TAU).sin();

    let (mut pri_rgb, mut sec_rgb) = if params.rainbow_cycle {
        let hue = (t_sec * 0.055 + slot as f32 * 0.137).fract();
        let c1 = color_cycling_spectrum(hue);
        let c2 = color_cycling_spectrum((hue + 0.14).fract());
        ([c1.r, c1.g, c1.b], [c2.r, c2.g, c2.b])
    } else {
        let warm_shift = (h_flk - 0.5) * 0.09;
        (
            [
                (params.primary_rgb[0] + warm_shift).clamp(0.0, 1.0),
                params.primary_rgb[1].clamp(0.0, 1.0),
                (params.primary_rgb[2] - warm_shift * 0.5).clamp(0.0, 1.0),
            ],
            params.secondary_rgb,
        )
    };

    // Subtle aerial perspective on distant Z-level fireflies
    let aerial = (1.0 - depth_near).powi(2) * 0.16;
    pri_rgb[0] = mix(pri_rgb[0], 0.66, aerial * 0.50);
    pri_rgb[1] = mix(pri_rgb[1], 0.88, aerial * 0.40);
    pri_rgb[2] = mix(pri_rgb[2], 1.00, aerial);
    sec_rgb[2] = mix(sec_rgb[2], 0.90, aerial);

    FireflyPose {
        pos: p_now,
        head,
        pri_rgb,
        sec_rgb,
        glow,
        intensity: params.intensity.clamp(0.0, 1.0),
        body_len_px,
        halo_rad_px,
        depth_near,
        z_world: z_now,
        wing_phase,
        pitch_z: 0.0,
        bank_roll,
        dof_blur: far_mist,
    }
}

fn pack_pose(p: &FireflyPose, origin: [f32; 2]) -> SdfPrimitiveInstance {
    let mat_id = ShaderMaterialId::GlobalFireflies as u32 as f32;
    SdfPrimitiveInstance {
        rect: [0.0; 4],
        corner_radii: [p.pos[0] + origin[0], p.pos[1] + origin[1], p.head[0], p.head[1]],
        clip_rect: [0.0; 4],
        fill_color_start: [p.pri_rgb[0], p.pri_rgb[1], p.pri_rgb[2], p.glow],
        fill_color_end: [p.sec_rgb[0], p.sec_rgb[1], p.sec_rgb[2], p.intensity],
        border_color: [p.body_len_px, p.halo_rad_px, p.depth_near, p.wing_phase],
        shadow_color: [p.pitch_z, p.bank_roll, p.dof_blur, 0.0],
        params: [0.0, 0.0, 0.0, mat_id],
    }
}

fn render_firefly_pose(px: [f32; 2], p: &FireflyPose) -> [f32; 4] {
    if p.intensity <= 0.002 {
        return [0.0; 4];
    }
    let s = p.body_len_px.max(0.90);
    let dx = px[0] - p.pos[0];
    let dy = px[1] - p.pos[1];
    let reach = if p.glow > 0.002 {
        (p.halo_rad_px + s * 0.90).max(s * 1.48)
    } else {
        s * 1.48
    };
    if dx * dx + dy * dy > reach * reach {
        return [0.0; 4];
    }

    let right = [-p.head[1], p.head[0]];
    let qx = (dx * right[0] + dy * right[1]) / s;
    let qy = (dx * p.head[0] + dy * p.head[1]) / s;

    let lantern_cy = -0.64;

    let mut acc_r = 0.0_f32;
    let mut acc_g = 0.0_f32;
    let mut acc_b = 0.0_f32;
    let mut acc_a = 0.0_f32;

    // 1. Soft oval-core bioluminescent lantern aura centered on the posterior oval butt (`qy ~ -0.64`)
    if p.glow > 0.002 {
        let lx = qx * s;
        let ly = (qy - lantern_cy) * s;
        let ld_out = (lx * lx + (ly * 0.90) * (ly * 0.90)).sqrt();
        let hr = p.halo_rad_px.max(2.0);
        if ld_out < hr {
            let t_out = ld_out / hr;
            let k_out = (1.0 - t_out * t_out).max(0.0);
            let outer_a = k_out * k_out * k_out * 0.34;

            // Inner oval bloom conforms to the longer oval glowing abdomen
            let ld_mid = ((lx * 1.16).powi(2) + (ly * 0.74).powi(2)).sqrt();
            let t_mid = (ld_mid / (hr * 0.34).max(0.9)).min(1.0);
            let k_mid = (1.0 - t_mid * t_mid).max(0.0);
            let mid_a = k_mid * k_mid * 0.46;

            let depth_gain = mix(0.54, 1.02, p.depth_near);
            let halo_a = ((outer_a + mid_a) * p.glow * p.intensity * depth_gain).clamp(0.0, 0.86);
            if halo_a > 0.001 {
                let mix_t = smoothstep(0.86, 0.14, t_out);
                let hr_c = mix(p.sec_rgb[0], p.pri_rgb[0], mix_t);
                let hg_c = mix(p.sec_rgb[1], p.pri_rgb[1], mix_t);
                let hb_c = mix(p.sec_rgb[2], p.pri_rgb[2], mix_t);
                acc_r = hr_c * halo_a;
                acc_g = hg_c * halo_a;
                acc_b = hb_c * halo_a;
                acc_a = halo_a;
            }
        }
    }

    let detail = smoothstep(2.0, 3.8, s);
    let side_sign = if qx >= 0.0 { 1.0 } else { -1.0 };
    let roll_tilt = side_sign * p.bank_roll;

    // 2. Whisper-faint swept-back teardrop insect hindwing flutter blur (never delta spaceship pods)
    if detail > 0.02 {
        let sweep = 0.50 - 0.18 * p.wing_phase;
        let ca = sweep.cos();
        let sa = sweep.sin();
        let ux = qx.abs() - 0.075;
        let uy = qy - 0.14;
        let w_u = ux * ca - uy * sa;
        let w_v = ux * sa + uy * ca;
        let wing_len = (0.45 * (1.0 + 0.14 * roll_tilt)).clamp(0.30, 0.54);
        if w_u > 0.0 && w_u < wing_len {
            let tw = (w_u / wing_len).clamp(0.0, 1.0);
            let half_chord = wing_len * 0.23 * (tw.powf(0.65) * std::f32::consts::PI).sin();
            let wing_d = w_v.abs() / half_chord.max(0.014);
            if wing_d < 1.0 {
                let wa_shape = (1.0 - wing_d * wing_d) * (1.0 - 0.25 * tw);
                let base_wa = mix(0.012, 0.078, p.glow * p.intensity) * detail;
                let wa = (wa_shape * base_wa).clamp(0.0, 0.09);
                let wr = mix(0.20, mix(p.pri_rgb[0], 1.0, 0.42), p.glow);
                let wg = mix(0.21, mix(p.pri_rgb[1], 1.0, 0.42), p.glow);
                let wb = mix(0.24, mix(p.pri_rgb[2], 1.0, 0.42), p.glow);
                acc_r = wr * wa + acc_r * (1.0 - wa);
                acc_g = wg * wa + acc_g * (1.0 - wa);
                acc_b = wb * wa + acc_b * (1.0 - wa);
                acc_a = wa + acc_a * (1.0 - wa);
            }
        }
    }

    // 3. Delicate curved filiform antennae & tiny tucked insect legs on medium/close depth levels
    if detail > 0.04 {
        let mut limb_cov = 0.0_f32;
        if qy > 0.56 && qy < 0.98 {
            let t_ant = ((qy - 0.58) / 0.36).clamp(0.0, 1.0);
            let ant_x = (0.038 + 0.125 * t_ant + 0.082 * t_ant * t_ant
                - 0.024 * side_sign * p.bank_roll * t_ant)
                .max(0.02);
            let ant_d = (qx.abs() - ant_x).abs();
            let ant_w = (0.024 * (1.0 - 0.30 * t_ant)).max(0.55 / s);
            let tip_fade = smoothstep(0.56, 0.60, qy) * (1.0 - smoothstep(0.90, 0.97, qy));
            limb_cov = (1.0 - smoothstep(ant_w * 0.30, ant_w, ant_d)) * tip_fade;
        }
        // Two fine tucked legs hugging the thorax/abdomen sides
        if qy > -0.34 && qy < 0.24 && qx.abs() > 0.15 && qx.abs() < 0.30 {
            let leg1_y = 0.12 - (qx.abs() - 0.15) * 0.85;
            let leg2_y = -0.14 - (qx.abs() - 0.16) * 0.95;
            let ld = (qy - leg1_y).abs().min((qy - leg2_y).abs());
            let lw = (0.020_f32).max(0.48 / s);
            let l_cov = (1.0 - smoothstep(lw * 0.30, lw, ld))
                * smoothstep(0.15, 0.18, qx.abs())
                * (1.0 - smoothstep(0.25, 0.29, qx.abs()));
            limb_cov = limb_cov.max(l_cov * 0.72);
        }
        if limb_cov > 0.004 {
            let unlit_la = 0.055 * mix(0.45, 1.0, p.depth_near) * p.intensity;
            let lit_la = mix(unlit_la, 0.38 * p.intensity, p.glow);
            let la = (limb_cov * detail * lit_la).clamp(0.0, 0.42);
            let lr = 0.09 + 0.10 * p.glow * p.pri_rgb[0];
            let lg = 0.08 + 0.10 * p.glow * p.pri_rgb[1];
            let lb = 0.09 + 0.10 * p.glow * p.pri_rgb[2];
            acc_r = lr * la + acc_r * (1.0 - la);
            acc_g = lg * la + acc_g * (1.0 - la);
            acc_b = lb * la + acc_b * (1.0 - la);
            acc_a = la + acc_a * (1.0 - la);
        }
    }

    // 4. Articulated 3-segment insect body: tiny head + pinched pronotum/thorax + longer oval butt
    let bx = qx - 0.016 * p.bank_roll;
    if bx.abs() < 0.34 && qy > -1.20 && qy < 0.70 {
        // A. Longer slender oval abdomen ("longer oval butt": qy in [-1.12, +0.16], length 1.28 x width ~0.38)
        let u_abd = (qy - (-0.48)) / 0.64;
        let taper_abd = (1.0 - 0.15 * u_abd.clamp(-1.1, 1.1)).clamp(0.76, 1.12);
        let abd_hw = 0.186 * taper_abd;
        let r_abd = ((bx / abd_hw).powi(2) + u_abd * u_abd).sqrt();
        let sd_abd = (r_abd - 1.0) * abd_hw;

        // B. Distinct narrow pronotum / thorax shield (`qy in [+0.14, +0.50]`) with waist pinch at `qy ~ +0.15`
        let u_tho = (qy - 0.32) / 0.18;
        let tho_hw = 0.154 * (1.0 - 0.15 * u_tho.clamp(-1.1, 1.1));
        let r_tho = ((bx / tho_hw).powi(2) + u_tho * u_tho).sqrt();
        let sd_tho = (r_tho - 1.0) * tho_hw;

        // C. Tiny rounded dark insect head (`qy in [+0.46, +0.63]`)
        let u_hd = (qy - 0.545) / 0.085;
        let hd_hw = 0.094;
        let r_hd = ((bx / hd_hw).powi(2) + u_hd * u_hd).sqrt();
        let sd_hd = (r_hd - 1.0) * hd_hw;

        let sd_body = sd_abd.min(sd_tho).min(sd_hd);
        let aa_u = (0.95 / s + 0.08 * p.dof_blur).clamp(0.035, 0.30);
        if sd_body < aa_u {
            let body_cov = 1.0 - smoothstep(-aa_u * 0.45, aa_u, sd_body);
            if body_cov > 0.002 {
                let local_hw = if qy < 0.15 { abd_hw } else if qy < 0.48 { tho_hw } else { hd_hw };
                let nx_c = (bx / local_hw.max(0.05)).clamp(-1.0, 1.0);
                let nz_b = (1.0 - nx_c * nx_c).max(0.0).sqrt();

                // Elongated oval bioluminescent posterior abdomen (`qy in [-1.12, -0.18]`)
                let is_abd = 1.0 - smoothstep(0.06, 0.17, qy);
                let lantern_seg = is_abd * (1.0 - smoothstep(-0.26, -0.06, qy));

                // Narrow dark V-parted beetle elytra framing the upper abdomen shoulders (`qy in [-0.46, +0.15]`)
                let ely_t = ((0.15 - qy) / 0.61).clamp(0.0, 1.0);
                let ely_cx = 0.048 + 0.115 * ely_t;
                let ely_u = (qy - (-0.155)) / 0.31;
                let ely_x = (bx.abs() - ely_cx) / 0.066;
                let ely_d = (ely_x * ely_x + ely_u * ely_u).sqrt();
                let ely_mask = is_abd * (1.0 - smoothstep(0.75, 1.05, ely_d)) * detail * 0.70;

                let lit = lantern_seg * (1.0 - ely_mask * 0.82) * p.glow;

                // Keep unlit fireflies whisper-faint (~0.035..0.082) so unlit bugs stay nearly invisible
                let unlit_alpha = 0.074 * mix(0.45, 1.05, p.depth_near) * p.intensity;
                let dark_lit_alpha = mix(
                    unlit_alpha,
                    0.48 * mix(0.68, 1.0, p.depth_near),
                    p.glow * p.intensity,
                );
                let seg_alpha = mix(dark_lit_alpha, (0.96 * p.intensity).clamp(0.20, 0.98), lit);
                let ba = (body_cov * seg_alpha).clamp(0.0, 0.98);

                // Warm russet-amber firefly pronotum rim + dark chitin head/elytra
                let is_tho = smoothstep(0.13, 0.20, qy) * (1.0 - smoothstep(0.45, 0.51, qy));
                let pron_rim = is_tho * (0.35 + 0.65 * (1.0 - nz_b));
                let rim_glow = (1.0 - nz_b) * p.glow * 0.24;
                let dark_r = 0.07 + 0.18 * pron_rim + (0.14 + rim_glow) * p.glow * p.pri_rgb[0];
                let dark_g = 0.06 + 0.07 * pron_rim + (0.14 + rim_glow) * p.glow * p.pri_rgb[1];
                let dark_b = 0.07 + 0.02 * pron_rim + (0.14 + rim_glow) * p.glow * p.pri_rgb[2];

                // Segmented abdominal sternite bands across the longer glowing oval butt
                let sternite_rib = 0.90 + 0.10 * ((qy + 0.52) * 21.0).cos();
                let oval_axial = 1.0 - ((qy - (-0.64)) / 0.52).powi(2).min(1.0) * 0.35;
                let hot_core = nz_b.powf(1.20) * sternite_rib * oval_axial;
                let lan_r = mix(p.pri_rgb[0], 1.0, (0.42 + 0.48 * hot_core).clamp(0.0, 0.95));
                let lan_g = mix(p.pri_rgb[1], 1.0, (0.42 + 0.48 * hot_core).clamp(0.0, 0.95));
                let lan_b = mix(p.pri_rgb[2], 1.0, (0.42 + 0.48 * hot_core).clamp(0.0, 0.95));

                let br = mix(dark_r, lan_r, lit);
                let bg = mix(dark_g, lan_g, lit);
                let bb = mix(dark_b, lan_b, lit);

                acc_r = br * ba + acc_r * (1.0 - ba);
                acc_g = bg * ba + acc_g * (1.0 - ba);
                acc_b = bb * ba + acc_b * (1.0 - ba);
                acc_a = ba + acc_a * (1.0 - ba);
            }
        }
    }

    [acc_r, acc_g, acc_b, acc_a]
}

fn sorted_poses(
    w: f32,
    h: f32,
    t_sec: f32,
    params: &FireflyParams,
    flock_seed: u32,
) -> Vec<FireflyPose> {
    let count = active_firefly_count(params.density);
    let total = count as u32;
    let mut poses = Vec::with_capacity(count);
    for i in 0..count {
        poses.push(simulate_slot(i as u32, total, flock_seed, t_sec, w, h, params));
    }
    // Strict back-to-front 3D painter's sort (largest Z_world first, closest Z_world last)
    poses.sort_by(|a, b| b.z_world.total_cmp(&a.z_world));
    poses
}

/// Simulates every active 3D firefly at `t_sec`, sorted back-to-front by camera depth, and returns
/// one zero-area pose record per bug.
pub fn pose_instances_seeded(
    overlay_rect: [f32; 4],
    t_sec: f32,
    params: FireflyParams,
    flock_seed: u32,
) -> Vec<SdfPrimitiveInstance> {
    if params.intensity <= 0.002 {
        return Vec::new();
    }
    let origin = [overlay_rect[0], overlay_rect[1]];
    let w = overlay_rect[2].max(1.0);
    let h = overlay_rect[3].max(1.0);
    let poses = sorted_poses(w, h, t_sec, &params, flock_seed);
    let mut out = Vec::with_capacity(poses.len());
    for pose in &poses {
        out.push(pack_pose(pose, origin));
    }
    out
}

/// Emits one tight bounding quad `SdfPrimitiveInstance` per active 3D firefly (sorted back-to-front),
/// eliminating full-screen overdraw and dynamic SSBO loops in `sdf_uber.frag`.
#[allow(clippy::too_many_arguments)]
pub fn emit_firefly_quads_seeded(
    overlay_rect: [f32; 4],
    clip_rect: [f32; 4],
    t_sec: f32,
    params: FireflyParams,
    flock_seed: u32,
    rot_y: f32,
    rot_z: f32,
    out: &mut Vec<SdfPrimitiveInstance>,
) {
    if params.intensity <= 0.002 {
        return;
    }
    let ox = overlay_rect[0];
    let oy = overlay_rect[1];
    let w = overlay_rect[2].max(1.0);
    let h = overlay_rect[3].max(1.0);
    let packed_mat = pack_material_border_and_rot(
        ShaderMaterialId::GlobalFireflies,
        BorderShaderEffect::None,
        rot_y,
        rot_z,
    );
    let has_3d_or_wheel = rot_y.abs() >= 0.0005 || rot_z.abs() >= 0.0005;
    let poses = sorted_poses(w, h, t_sec, &params, flock_seed);
    for p in &poses {
        let s = p.body_len_px.max(0.90);
        let reach = if p.glow > 0.002 {
            (p.halo_rad_px + s * 0.90).max(s * 1.48)
        } else {
            s * 1.48
        } + 1.5;
        let cx = ox + p.pos[0];
        let cy = oy + p.pos[1];
        if !has_3d_or_wheel
            && (cx + reach < clip_rect[0]
                || cx - reach > clip_rect[0] + clip_rect[2]
                || cy + reach < clip_rect[1]
                || cy - reach > clip_rect[1] + clip_rect[3])
        {
            continue;
        }
        out.push(SdfPrimitiveInstance {
            rect: [cx - reach, cy - reach, reach * 2.0, reach * 2.0],
            corner_radii: [cx, cy, p.head[0], p.head[1]],
            clip_rect,
            fill_color_start: [p.pri_rgb[0], p.pri_rgb[1], p.pri_rgb[2], p.glow],
            fill_color_end: [p.sec_rgb[0], p.sec_rgb[1], p.sec_rgb[2], p.intensity],
            border_color: [p.body_len_px, p.halo_rad_px, p.depth_near, p.wing_phase],
            shadow_color: [p.pitch_z, p.bank_roll, p.dof_blur, POSE_MAGIC],
            params: [0.0, 0.0, 2.0, packed_mat],
        });
    }
}

/// Evaluates a single tight firefly quad `SdfPrimitiveInstance` at `(px, py)`, returning straight-alpha `[r, g, b, a]`.
pub fn evaluate_firefly_quad_pixel(px: f32, py: f32, inst: &SdfPrimitiveInstance) -> [f32; 4] {
    let p = FireflyPose {
        pos: [inst.corner_radii[0], inst.corner_radii[1]],
        head: [inst.corner_radii[2], inst.corner_radii[3]],
        pri_rgb: [
            inst.fill_color_start[0],
            inst.fill_color_start[1],
            inst.fill_color_start[2],
        ],
        glow: inst.fill_color_start[3],
        sec_rgb: [
            inst.fill_color_end[0],
            inst.fill_color_end[1],
            inst.fill_color_end[2],
        ],
        intensity: inst.fill_color_end[3],
        body_len_px: inst.border_color[0],
        halo_rad_px: inst.border_color[1],
        depth_near: inst.border_color[2],
        z_world: 1.0,
        wing_phase: inst.border_color[3],
        pitch_z: inst.shadow_color[0],
        bank_roll: inst.shadow_color[1],
        dof_blur: inst.shadow_color[2],
    };
    let c = render_firefly_pose([px, py], &p);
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

/// CPU reference evaluator for `GlobalFireflies` (`mat == 23`), returning straight-alpha `[r, g, b, a]`.
pub fn evaluate_global_fireflies_seeded(
    lx: f32,
    ly: f32,
    w: f32,
    h: f32,
    t_sec: f32,
    params: FireflyParams,
    flock_seed: u32,
) -> [f32; 4] {
    if params.intensity <= 0.002 {
        return [0.0; 4];
    }
    let poses = sorted_poses(w.max(1.0), h.max(1.0), t_sec, &params, flock_seed);
    let mut acc = [0.0_f32; 4];
    for pose in &poses {
        let c = render_firefly_pose([lx, ly], pose);
        if c[3] > 0.0005 {
            acc[0] = c[0] + acc[0] * (1.0 - c[3]);
            acc[1] = c[1] + acc[1] * (1.0 - c[3]);
            acc[2] = c[2] + acc[2] * (1.0 - c[3]);
            acc[3] = c[3] + acc[3] * (1.0 - c[3]);
        }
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
    fn fireflies_are_nearly_invisible_when_dark_and_glow_with_sustained_flicker() {
        let params = FireflyParams {
            intensity: 0.95,
            density: 0.60,
            glow_duration: 0.55,
            speed_scale: 1.0,
            ..Default::default()
        };
        let mut saw_unlit = false;
        let mut saw_glowing = false;
        for step in 0..90 {
            let t = step as f32 * 0.15;
            let p = simulate_slot(0, 16, 1, t, 540.0, 1160.0, &params);
            let px_c = render_firefly_pose(p.pos, &p);
            if p.glow < 0.01 {
                saw_unlit = true;
                assert!(
                    px_c[3] < 0.12 && px_c[3] > 0.01,
                    "unlit firefly alpha should be faint (~0.04..0.10), got {}",
                    px_c[3]
                );
            } else if p.glow > 0.70 {
                saw_glowing = true;
                let lantern_pt = [
                    p.pos[0] - p.head[0] * p.body_len_px * 0.64,
                    p.pos[1] - p.head[1] * p.body_len_px * 0.64,
                ];
                let lit_c = render_firefly_pose(lantern_pt, &p);
                assert!(
                    lit_c[3] > 0.75,
                    "lit firefly oval posterior lantern should glow brightly, got {}",
                    lit_c[3]
                );
            }
        }
        assert!(saw_unlit && saw_glowing);
    }

    #[test]
    fn fireflies_have_small_insect_bodies_longer_oval_butts_fixed_z_levels_and_curvy_paths() {
        let params = FireflyParams {
            intensity: 0.95,
            density: 0.85,
            glow_duration: 0.70,
            speed_scale: 1.0,
            size_scale: 1.0,
            ..Default::default()
        };

        // 1. Each individual bug stays close to its assigned Z level (< 7% variation over 20s),
        // while the swarm spans > 3.8x varied Z levels with small insect body scale (`body_len_px < 8.5`).
        for slot in [0_u32, 7, 15, 23] {
            let mut z_min = f32::INFINITY;
            let mut z_max = 0.0_f32;
            for step in 0..80 {
                let z = simulate_slot(slot, 26, 2, step as f32 * 0.25, 540.0, 1160.0, &params).z_world;
                z_min = z_min.min(z);
                z_max = z_max.max(z);
            }
            assert!(
                z_max / z_min < 1.07,
                "bug {slot} should stay close to its Z level, got {z_min}..{z_max}"
            );
        }

        let swarm = sorted_poses(540.0, 1160.0, 2.5, &params, 2);
        let max_s = swarm.iter().map(|p| p.body_len_px).fold(0.0_f32, f32::max);
        assert!(
            max_s < 8.5,
            "closest firefly body unit should stay small and insect-sized (< 8.5px), got {max_s}"
        );

        // 2. Longer oval butt: posterior lantern at `qy = -0.95` is still solidly inside the elongated
        // glowing oval butt, whereas lateral `qx = 0.42` is outside the slender body (only soft halo).
        let mut lit_pose = swarm.last().copied().unwrap();
        lit_pose.glow = 1.0;
        lit_pose.head = [0.0, -1.0];
        lit_pose.pos = [270.0, 580.0];
        let s = lit_pose.body_len_px;
        let rear_oval_tip = render_firefly_pose([270.0, 580.0 + 0.94 * s], &lit_pose);
        let wide_side = render_firefly_pose([270.0 + 0.44 * s, 580.0 + 0.50 * s], &lit_pose);
        assert!(
            rear_oval_tip[3] > 0.72 && rear_oval_tip[3] > wide_side[3] * 1.45,
            "firefly butt should be an elongated slender glowing oval (rear={} vs side={})",
            rear_oval_tip[3],
            wide_side[3]
        );

        // 3. Curvy bug-like trajectory: path arc length over 6s significantly exceeds straight chord
        let mut arc_len = 0.0_f32;
        let p_start = simulate_slot(3, 16, 1, 0.0, 540.0, 1160.0, &params).pos;
        let mut p_prev = p_start;
        let mut p_end = p_start;
        for step in 1..=120 {
            let p_cur = simulate_slot(3, 16, 1, step as f32 * 0.05, 540.0, 1160.0, &params).pos;
            arc_len += ((p_cur[0] - p_prev[0]).powi(2) + (p_cur[1] - p_prev[1]).powi(2)).sqrt();
            p_prev = p_cur;
            p_end = p_cur;
        }
        let chord = ((p_end[0] - p_start[0]).powi(2) + (p_end[1] - p_start[1]).powi(2)).sqrt().max(1.0);
        assert!(
            arc_len > chord * 1.35,
            "firefly flight path should be curvy and bug-like (arc_len={arc_len}, chord={chord})"
        );
    }

    #[test]
    fn firefly_density_speed_size_3d_depth_and_colour_controls_work() {
        assert!(active_firefly_count(1.0) > active_firefly_count(0.10) * 4);
        assert!(sustained_glow_seconds(1.0) > sustained_glow_seconds(0.0) * 5.0);

        let slow = FireflyParams {
            speed_scale: 0.50,
            ..Default::default()
        };
        let fast = FireflyParams {
            speed_scale: 1.70,
            ..Default::default()
        };
        let p_slow_0 = simulate_slot(2, 16, 0, 1.0, 540.0, 1160.0, &slow).pos;
        let p_slow_1 = simulate_slot(2, 16, 0, 1.35, 540.0, 1160.0, &slow).pos;
        let p_fast_0 = simulate_slot(2, 16, 0, 1.0, 540.0, 1160.0, &fast).pos;
        let p_fast_1 = simulate_slot(2, 16, 0, 1.35, 540.0, 1160.0, &fast).pos;
        let d_slow = ((p_slow_1[0] - p_slow_0[0]).powi(2) + (p_slow_1[1] - p_slow_0[1]).powi(2)).sqrt();
        let d_fast = ((p_fast_1[0] - p_fast_0[0]).powi(2) + (p_fast_1[1] - p_fast_0[1]).powi(2)).sqrt();
        assert!(d_fast > d_slow * 1.4, "fast speed ({d_fast}) must exceed slow ({d_slow})");

        // Size slider scales firefly dimensions directly
        let small = FireflyParams {
            size_scale: 0.50,
            ..Default::default()
        };
        let large = FireflyParams {
            size_scale: 1.70,
            ..Default::default()
        };
        let sz_small = simulate_slot(1, 16, 1, 1.0, 540.0, 1160.0, &small).body_len_px;
        let sz_large = simulate_slot(1, 16, 1, 1.0, 540.0, 1160.0, &large).body_len_px;
        assert!(
            sz_large > sz_small * 3.0,
            "size slider must scale firefly body size ({sz_small} -> {sz_large})"
        );

        // 3D depth stratification produces dramatic near-vs-far perspective scale (> 4x across swarm)
        // and back-to-front painter's sorting
        let poses = sorted_poses(540.0, 1160.0, 2.0, &FireflyParams { density: 0.85, ..Default::default() }, 3);
        let min_len = poses.iter().map(|p| p.body_len_px).fold(f32::INFINITY, f32::min);
        let max_len = poses.iter().map(|p| p.body_len_px).fold(0.0_f32, f32::max);
        assert!(
            max_len > min_len * 4.0,
            "3D perspective depth must create strong near-vs-far scale spread ({min_len} .. {max_len})"
        );
        assert!(
            poses.first().unwrap().z_world >= poses.last().unwrap().z_world,
            "poses must be sorted back-to-front (farther Z first, closer Z last)"
        );

        // Distinct screen seeds produce distinct per-screen firefly swarms
        let screen_a = simulate_slot(0, 16, 1, 1.0, 540.0, 1160.0, &FireflyParams::default()).pos;
        let screen_b = simulate_slot(0, 16, 2, 1.0, 540.0, 1160.0, &FireflyParams::default()).pos;
        assert_ne!(screen_a, screen_b);

        // Empty corner far from all bugs stays strictly alpha == 0.0
        let empty = evaluate_global_fireflies_seeded(0.5, 0.5, 540.0, 1160.0, 0.0, FireflyParams::default(), 0);
        assert_eq!(empty[3], 0.0);
    }
}
