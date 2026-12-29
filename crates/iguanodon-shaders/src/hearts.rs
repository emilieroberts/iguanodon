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

//! Stateful buoyant 3D Valentine's heart simulation & cushion-shaded SDF evaluator for
//! `GlobalHearts` (`mat == 26`) in `shaders/sdf_uber.frag`.
//!
//! Features:
//! - **Small, plump 3D Valentine's Day hearts** with multi-plane depth (`depth_k in 0.34..1.00`,
//!   matching `GlobalSnowflakes`), soft 3D cushion normals, glossy balloon specular crescent,
//!   velvet underside shading, and a **very gentle pulsing heartbeat** (`+-4.5%`).
//! - **Helium-balloon buoyancy & wafting**: hearts float slowly upward from the bottom edge,
//!   wafting side to side with gentle pendulum tilt, 3D yaw turn, and configurable horizontal
//!   wind drift.
//! - **Occasional (~10%) physical icon bump-around**: ~10-12% of hearts fly in the icon collision
//!   layer (`can_bump_icon = true`). When one floats up into the underside of an app icon or
//!   folder, it gently bumps with a soft buoyant rebound, slides smoothly around the left or right
//!   rounded side of the icon, and continues floating upward!
//! - **Zero full-screen overdraw**: emits one tight bounding quad per visible heart (`mat == 26`),
//!   sorted back-to-front by depth.

use std::collections::HashMap;

use crate::{
    pack_material_border_and_rot, snowflakes::SnowIconShelf, BorderShaderEffect,
    SdfPrimitiveInstance, ShaderMaterialId,
};

/// Maximum number of simultaneously simulated floating 3D hearts (`density = 100%` on tablets).
pub const MAX_SIM_HEARTS: usize = 120;
/// Magic marker stored in `border_color.w` of each tight heart quad instance.
pub const HEART_QUAD_MAGIC: f32 = 26.0;
/// Default fraction (`15%`) of heart-icon encounters where a rising heart bumps into an icon.
pub const DEFAULT_ICON_BUMP_CHANCE: f32 = 0.15;
/// Legacy alias kept for callers referencing the default icon bump probability.
pub const ICON_BUMP_PROBABILITY: f32 = DEFAULT_ICON_BUMP_CHANCE;
/// Z-plane boundary (`depth_k in 0.34..1.00`) dividing background hearts drawn behind icons
/// (`depth_k < ICON_DEPTH_PLANE`) from foreground hearts drawn in front of icons (`depth_k >= ICON_DEPTH_PLANE`).
pub const ICON_DEPTH_PLANE: f32 = 0.64;
/// Maximum number of bounces while wedged/stuck on or between icons before the heart shifts its
/// Z level (in front or behind) and floats cleanly past.
pub const MAX_BUMPS_BEFORE_Z_PASS: u8 = 5;
/// Render-layer filter modes for [`HeartSimulationState::emit_heart_quads_for_seed_layer`].
pub const HEART_LAYER_ALL: u32 = 0;
pub const HEART_LAYER_BEHIND_ICONS: u32 = 1;
pub const HEART_LAYER_IN_FRONT_OF_ICONS: u32 = 2;
/// Shelf-registration-only marker (`3`) used on stationary chrome containers (such as the Home Dock)
/// so rising hearts collide with Dock icons without spawning a second heart population.
pub const HEART_LAYER_SHELVES_ONLY: u32 = 3;

const TAU: f32 = std::f32::consts::TAU;

/// Parameters for `GlobalHearts` (`mat == 26`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeartParams {
    /// Upward helium floating speed slider (`0.15..1.00`).
    pub speed: f32,
    /// Number of hearts / density slider (`0.10..1.00` -> `~3-5` hearts at `10%` .. `~76` at `100%`).
    pub density: f32,
    /// Horizontal wind & breeze drift (`0.00..1.00`).
    pub wind: f32,
    /// Heart balloon size multiplier (`0.50..1.70`).
    pub size_scale: f32,
    /// Probability (`0.00..=1.00`, default `0.15` = 15%) that a heart reaching an icon bumps into it
    /// and bumps along around its side (until [`MAX_BUMPS_BEFORE_Z_PASS`]).
    pub icon_bump_chance: f32,
    /// Primary lit 3D heart colour RGB (`0.0..1.0`).
    pub primary_rgb: [f32; 3],
    /// Deeper velvet shadow / rim underside colour RGB (`0.0..1.0`).
    pub secondary_rgb: [f32; 3],
    /// When `true`, assigns each heart a romantic candy/prismatic spectrum tint that gently shifts.
    pub rainbow_cycle: bool,
}

impl Default for HeartParams {
    fn default() -> Self {
        Self {
            speed: 0.50,
            density: 0.50,
            wind: 0.25,
            size_scale: 1.00,
            icon_bump_chance: DEFAULT_ICON_BUMP_CHANCE,
            primary_rgb: [1.00, 0.00, 0.00],
            secondary_rgb: [0.56, 0.00, 0.00],
            rainbow_cycle: false,
        }
    }
}

/// Per-screen mounted heart overlay descriptor passed to [`HeartSimulationState::step_screens`].
#[derive(Debug, Clone, Copy)]
pub struct HeartScreenInput {
    pub flock_seed: u32,
    pub overlay_rect: [f32; 4],
    pub params: HeartParams,
    pub active: bool,
}

/// Individual simulated 3D helium heart in flight.
#[derive(Debug, Clone, Copy)]
pub struct SimHeart {
    pub heart_id: u32,
    pub x: f32,
    pub y: f32,
    pub base_rise_speed: f32,
    pub waft_freq: f32,
    pub waft_phase: f32,
    pub waft_amp: f32,
    /// Zero-mean per-heart horizontal breeze affinity (`-1.0..+1.0`) so hearts drift neutrally both left and right.
    pub drift_bias: f32,
    pub pulse_freq: f32,
    pub pulse_phase: f32,
    pub yaw_freq: f32,
    pub yaw_phase: f32,
    pub base_radius: f32,
    pub depth_k: f32,
    /// Target Z depth (`depth_k` eases smoothly toward `target_depth_k` when shifting in front of or behind icons).
    pub target_depth_k: f32,
    pub hue_jitter: f32,
    /// Set to `true` after wedging for [`MAX_BUMPS_BEFORE_Z_PASS`] bumps so the heart shifts Z level and floats past.
    pub z_escaped: bool,
    /// `true` while actively trapped underneath an icon's bottom edge / lower corner (drives steady lateral bump-along crawl).
    pub bump_under_icon: bool,
    /// Transient lateral slip velocity (px/s) acquired while bumping along under an icon.
    pub bump_vx: f32,
    /// Transient vertical rebound velocity (px/s, `> 0` = gentle downward drift off icon underside).
    pub bump_vy: f32,
    /// Smoothed pendulum tilt offset (radians) when gently bobbing against an icon.
    pub bump_tilt: f32,
    pub bump_tilt_target: f32,
    /// Smoothed soft cushion squish (`0.0` = none, eases gently up to `~0.08` on icon contact).
    pub bump_squish: f32,
    pub bump_squish_target: f32,
    /// Latched skirt direction (`-1.0` = bump left, `+1.0` = bump right, `0.0` = free).
    pub bump_side: f32,
    /// Number of underside bounces accumulated on `active_bump_shelf` (`1` = initial stuck bounce, `2+` = bumping along to side).
    pub bump_hits: u8,
    /// Short cooldown (seconds) between distinct bounce impulses against an icon underside.
    pub bump_cooldown: f32,
    /// Shelf ID currently trapping/deflecting this heart until it clears the icon's side & top.
    pub active_bump_shelf: u64,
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
fn hash01(a: u32, salt: u32) -> f32 {
    let h = hash_u(a.wrapping_mul(0x9e37_79b9) ^ hash_u(salt));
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

/// Maps `speed` (`0.15..1.00`) to upward helium velocity multiplier (`0.45..2.15`).
#[inline]
pub fn rise_speed_multiplier(speed: f32) -> f32 {
    let t = ((speed.clamp(0.15, 1.0) - 0.15) / 0.85).clamp(0.0, 1.0);
    0.45 + 1.70 * t.powf(1.10)
}

/// Computes target floating heart count for viewport `(w, h)` and `density` (`0.10..1.00`).
/// At `10%` lightest density, spawns just `3..5` hearts on a phone screen; at `100%`, `~74` hearts.
pub fn target_heart_count(w: f32, h: f32, density: f32) -> usize {
    let area_scale = ((w.max(240.0) * h.max(320.0)) / (540.0 * 1160.0)).clamp(0.45, 2.10);
    let d = ((density.clamp(0.10, 1.00) - 0.10) / 0.90).clamp(0.0, 1.0);
    let curved = 3.5 + 70.5 * (0.14 * d + 0.86 * d * d);
    ((curved * area_scale).round() as usize).clamp(3, MAX_SIM_HEARTS)
}

/// Very gentle heartbeat wave in `[-1.0, +1.0]` with smooth calm breathing + soft double-beat hint.
#[inline]
fn gentle_pulse_wave(time_sec: f32, freq: f32, phase: f32) -> f32 {
    let a = time_sec * freq * TAU + phase;
    0.76 * a.sin() + 0.24 * (2.0 * a - 0.65).sin()
}

/// Independent floating 3D heart population pinned to a single Home Screen (`flock_seed`).
#[derive(Debug, Clone)]
pub struct ScreenHeartState {
    pub hearts: Vec<SimHeart>,
    pub time_sec: f32,
    pub sim_w: f32,
    pub sim_h: f32,
    rng_counter: u32,
    pub initialized: bool,
}

impl ScreenHeartState {
    pub fn new(flock_seed: u32) -> Self {
        let init_rng = hash_u(flock_seed.wrapping_mul(0x85EB_CA6B) ^ 0xC2B2_AE35).max(1);
        Self {
            hearts: Vec::new(),
            time_sec: 0.0,
            sim_w: 0.0,
            sim_h: 0.0,
            rng_counter: init_rng,
            initialized: false,
        }
    }

    #[inline]
    fn next_rand(&mut self) -> f32 {
        let c = self.rng_counter;
        self.rng_counter = self.rng_counter.wrapping_add(1);
        hash01(c, 0x7F4A_7C15)
    }

    pub fn spawn_heart(&mut self, w: f32, h: f32, initial_spread: bool) -> SimHeart {
        let heart_id = hash_u(self.rng_counter ^ 0xA5A5_5A5A).max(1);
        let r_depth = self.next_rand();
        let r_pos_x = self.next_rand();
        let r_pos_y = self.next_rand();
        let r_va = self.next_rand();
        let r_vb = self.next_rand();
        let r_waft = self.next_rand();
        let r_pulse = self.next_rand();
        let r_yaw = self.next_rand();
        let _r_bump = self.next_rand();
        let r_drift = self.next_rand();

        // Exact same multi-plane depth distribution `0.34..1.00` as `GlobalSnowflakes`
        let depth_k = 0.34 + 0.66 * r_depth.powf(0.88);
        let depth_norm = ((depth_k - 0.34) / 0.66).clamp(0.0, 1.0);

        // Small, charming 3D Valentine hearts (~3.2px distant radius .. ~10.4px foreground radius at 100% size)
        let base_radius = mix(3.2, 10.4, depth_norm.powf(1.08)) * (0.84 + 0.32 * r_va);
        // Slow helium-balloon upward buoyancy speed (px/s before `rise_speed_multiplier`)
        let base_rise_speed = mix(20.0, 48.0, depth_norm) * (0.86 + 0.28 * r_vb);

        let margin = 28.0;
        let x = -margin + r_pos_x * (w + 2.0 * margin);
        let y = if initial_spread {
            -24.0 + r_pos_y * (h + 48.0)
        } else {
            h + base_radius * 1.8 + r_pos_y * 46.0
        };

        SimHeart {
            heart_id,
            x,
            y,
            base_rise_speed,
            // Slow, airy helium-balloon side-to-side wafting (`~0.24..0.52 Hz` -> 2-4s lazy swings)
            waft_freq: TAU * (0.24 + 0.28 * r_waft),
            waft_phase: r_yaw * TAU,
            waft_amp: mix(14.0, 34.0, depth_norm) * (0.78 + 0.46 * r_vb),
            drift_bias: (r_drift - 0.5) * 2.0,
            // Very gentle pulsing heartbeat (`~0.52..0.84 Hz`)
            pulse_freq: 0.52 + 0.32 * r_pulse,
            pulse_phase: r_va * TAU,
            yaw_freq: 0.70 + 0.75 * r_yaw,
            yaw_phase: r_vb * TAU,
            base_radius,
            depth_k,
            target_depth_k: depth_k,
            hue_jitter: r_pulse,
            z_escaped: false,
            bump_under_icon: false,
            bump_vx: 0.0,
            bump_vy: 0.0,
            bump_tilt: 0.0,
            bump_tilt_target: 0.0,
            bump_squish: 0.0,
            bump_squish_target: 0.0,
            bump_side: 0.0,
            bump_hits: 0,
            bump_cooldown: 0.0,
            active_bump_shelf: 0,
        }
    }
}

/// Retained per-screen physical 3D heart simulation stored in `ApplierSceneGraph`.
#[derive(Debug, Clone, Default)]
pub struct HeartSimulationState {
    pub screens: HashMap<u32, ScreenHeartState>,
}

impl HeartSimulationState {
    pub fn new() -> Self {
        Self {
            screens: HashMap::new(),
        }
    }

    pub fn clear(&mut self) {
        self.screens.clear();
    }

    /// Convenience single-screen stepper (`flock_seed == 0`).
    pub fn step(
        &mut self,
        dt_raw: f32,
        overlay_rect: [f32; 4],
        params: &HeartParams,
        shelves: &[SnowIconShelf],
    ) {
        let input = HeartScreenInput {
            flock_seed: 0,
            overlay_rect,
            params: *params,
            active: true,
        };
        self.step_screens(dt_raw, &[input], shelves, &[0]);
    }

    /// Advances all active Home Screen heart simulations, keeping off-screen (`active == false`)
    /// neighbor screens frozen in place and evicting screens no longer in `resident_seeds`.
    pub fn step_screens(
        &mut self,
        dt_raw: f32,
        inputs: &[HeartScreenInput],
        active_shelves: &[SnowIconShelf],
        resident_seeds: &[u32],
    ) {
        if !resident_seeds.is_empty() {
            self.screens.retain(|seed, _| resident_seeds.contains(seed));
        }
        let dt_total = dt_raw.clamp(0.0, 0.25);

        for input in inputs {
            let ox = input.overlay_rect[0];
            let oy = input.overlay_rect[1];
            let raw_w = input.overlay_rect[2].max(120.0);
            let raw_h = input.overlay_rect[3].max(160.0);
            let screen = self
                .screens
                .entry(input.flock_seed)
                .or_insert_with(|| ScreenHeartState::new(input.flock_seed));

            if screen.sim_w <= 10.0 || screen.sim_h <= 10.0 {
                screen.sim_w = raw_w;
                screen.sim_h = raw_h;
            } else if (raw_w - screen.sim_w).abs() > 96.0 || (raw_h - screen.sim_h).abs() > 96.0 {
                let rx = raw_w / screen.sim_w;
                let ry = raw_h / screen.sim_h;
                for h_item in &mut screen.hearts {
                    h_item.x *= rx;
                    h_item.y *= ry;
                }
                screen.sim_w = raw_w;
                screen.sim_h = raw_h;
            }

            let w = screen.sim_w;
            let h = screen.sim_h;
            let sx = (raw_w / w).clamp(0.20, 4.0);
            let sy = (raw_h / h).clamp(0.20, 4.0);

            let want_count = target_heart_count(w, h, input.params.density);
            if !screen.initialized {
                screen.hearts.clear();
                screen.hearts.reserve(want_count);
                for _ in 0..want_count {
                    let spawned = screen.spawn_heart(w, h, true);
                    screen.hearts.push(spawned);
                }
                screen.initialized = true;
            } else if screen.hearts.len() < want_count {
                // Distribute newly added slider-density hearts across the vertical column so raising
                // the Number of Hearts slider gives immediate even coverage without a clumped bottom wave
                // (while steady-state hearts exiting the top respawn below the bottom edge).
                while screen.hearts.len() < want_count {
                    let spawned = screen.spawn_heart(w, h, true);
                    screen.hearts.push(spawned);
                }
            } else if screen.hearts.len() > want_count {
                screen.hearts.truncate(want_count);
            }

            if !input.active || dt_total <= 1e-5 {
                continue;
            }

            let steps = ((dt_total / 0.04).ceil() as usize).clamp(1, 6);
            let dt = dt_total / (steps as f32);
            let spd_mul = rise_speed_multiplier(input.params.speed);
            let sz_scale = input.params.size_scale.clamp(0.50, 1.70);
            let wnd = input.params.wind.clamp(0.0, 1.0);
            let margin = 36.0;
            let wrap_span = w + 2.0 * margin;

            for _ in 0..steps {
                screen.time_sec += dt;
                let t = screen.time_sec;
                // Neutral, zero-mean oscillating breeze: gently shifts left AND right over time
                // (never a permanent one-way left-to-right conveyor).
                let breeze_wave = 0.64 * (t * 0.31 + input.flock_seed as f32 * 1.7).sin()
                    + 0.36 * (t * 0.69 - input.flock_seed as f32 * 1.1).sin();

                let n_hearts = screen.hearts.len();
                for idx in 0..n_hearts {
                    let mut b = screen.hearts[idx];
                    // Smoothly ease Z depth (`depth_k` -> `target_depth_k`) and perspective radius when a
                    // wedged heart changes Z level to float in front of or behind an icon!
                    if (b.depth_k - b.target_depth_k).abs() > 1e-4 {
                        let old_dn = ((b.depth_k - 0.34) / 0.66).clamp(0.0, 1.0);
                        let old_rf = mix(3.2, 10.4, old_dn.powf(1.08));
                        b.depth_k = mix(b.depth_k, b.target_depth_k, (1.85 * dt).min(1.0));
                        let new_dn = ((b.depth_k - 0.34) / 0.66).clamp(0.0, 1.0);
                        let new_rf = mix(3.2, 10.4, new_dn.powf(1.08));
                        if old_rf > 0.1 {
                            b.base_radius *= new_rf / old_rf;
                        }
                    }
                    let depth_norm = ((b.depth_k - 0.34) / 0.66).clamp(0.0, 1.0);
                    let r_eff = b.base_radius * sz_scale;

                    // Slow, pillowy helium-balloon air drag & smooth attack-decay cushion response
                    let drag = (-1.95 * dt).exp();
                    let bounce_drag = (-1.85 * dt).exp();
                    b.bump_vx *= drag;
                    b.bump_vy *= bounce_drag;
                    b.bump_tilt_target *= (-2.1 * dt).exp();
                    b.bump_tilt = mix(b.bump_tilt, b.bump_tilt_target, (7.0 * dt).min(1.0));
                    b.bump_squish_target *= (-3.2 * dt).exp();
                    b.bump_squish = mix(b.bump_squish, b.bump_squish_target, (9.5 * dt).min(1.0));
                    b.bump_cooldown = (b.bump_cooldown - dt).max(0.0);

                    // Helium-balloon side-to-side wafting + neutral left/right wind eddies
                    let phase_t = t * b.waft_freq + b.waft_phase;
                    let waft_vx = b.waft_amp * b.waft_freq * 0.48 * phase_t.cos()
                        + b.waft_amp * b.waft_freq * 0.16 * (1.85 * phase_t + 1.1).sin();
                    let local_eddy = (t * 0.45 + b.yaw_phase).sin();
                    let wind_vx = wnd
                        * (26.0 + 54.0 * wnd)
                        * (0.46 * breeze_wave + 0.28 * local_eddy + 0.48 * b.drift_bias)
                        * (0.52 + 0.58 * depth_norm);

                    // While trapped/bumping under an icon, suppress any opposing wind/waft so wind can
                    // NEVER blow a bumping heart backward, and add a slow, gentle lateral drift so
                    // once a heart hits an icon it calmly bobs along and passes around its side!
                    let raw_ambient_vx = waft_vx + wind_vx;
                    let ambient_vx = if b.active_bump_shelf != 0 {
                        if raw_ambient_vx * b.bump_side > 0.0 {
                            raw_ambient_vx * 0.16
                        } else {
                            0.0
                        }
                    } else {
                        raw_ambient_vx
                    };
                    let crawl_vx = if b.active_bump_shelf != 0 && b.bump_under_icon {
                        let speed_crawl = match b.bump_hits {
                            0 | 1 => 6.0,
                            2 => 18.0,
                            3 => 25.0,
                            _ => 32.0,
                        };
                        b.bump_side * speed_crawl
                    } else {
                        0.0
                    };

                    // Buoyant balloons pause slightly in vertical rise at the outer apex of a lateral swing,
                    // and cushion their upward push gently while bobbing underneath an icon!
                    let swing_bob = 0.90 + 0.10 * (2.0 * phase_t).cos();
                    let under_icon_rise_scale =
                        if b.active_bump_shelf != 0 && b.bump_under_icon {
                            0.62
                        } else {
                            1.0
                        };
                    let vy_buoyant =
                        -b.base_rise_speed * spd_mul * swing_bob * under_icon_rise_scale;

                    let vx = ambient_vx + crawl_vx + b.bump_vx;
                    let vy = vy_buoyant + b.bump_vy;

                    b.x += vx * dt;
                    b.y += vy * dt;

                    if b.x > w + margin {
                        b.x -= wrap_span;
                        b.active_bump_shelf = 0;
                        b.bump_under_icon = false;
                        b.bump_hits = 0;
                    } else if b.x < -margin {
                        b.x += wrap_span;
                        b.active_bump_shelf = 0;
                        b.bump_under_icon = false;
                        b.bump_hits = 0;
                    }

                    let hit_chance = input.params.icon_bump_chance.clamp(0.0, 1.0);
                    if hit_chance <= 0.0005 {
                        b.active_bump_shelf = 0;
                        b.bump_under_icon = false;
                        b.bump_side = 0.0;
                        b.bump_hits = 0;
                    }

                    // Configurable `0%..100%` (default `15%`) icon collision: once a heart hits an icon,
                    // it stays latched, bounces & bumps along the bottom edge, and passes around the side
                    // (or shifts Z level in front/behind after `MAX_BUMPS_BEFORE_Z_PASS` bumps if wedged!).
                    if !b.z_escaped && hit_chance > 0.0005 && !active_shelves.is_empty() {
                        let is_centered_screen = ox.abs() <= raw_w * 0.35;
                        let mut near_any_shelf = false;
                        for shelf in active_shelves {
                            if b.z_escaped {
                                break;
                            }
                            let matches_screen = shelf.flock_seed == input.flock_seed
                                || (shelf.flock_seed == 0 && is_centered_screen);
                            if !matches_screen {
                                continue;
                            }
                            let rx = (shelf.rect[0] - ox) / sx;
                            let ry = (shelf.rect[1] - oy) / sy;
                            let rw = shelf.rect[2] / sx;
                            let rh = shelf.rect[3] / sy;
                            if rw < 16.0 || rh < 16.0 {
                                continue;
                            }

                            let icx = rx + rw * 0.5;
                            let icy = ry + rh * 0.5;
                            let hx = rw * 0.5;
                            let hy = rh * 0.5;
                            let cr = (shelf.corner_radius / sx).clamp(4.0, hx.min(hy));
                            let inner_hx = (hx - cr).max(1.0);
                            let inner_hy = (hy - cr).max(1.0);
                            let pad_r = r_eff * 0.88 + 2.0;
                            let rad_sum = cr + pad_r;

                            if b.active_bump_shelf == shelf.shelf_id
                                && ((b.x - icx).abs() >= hx + pad_r * 0.92
                                    || b.y < icy + inner_hy * 0.25)
                            {
                                b.bump_under_icon = false;
                            }

                            // Keep encounter latched all the way up past the top edge of the icon (`ry - pad_r * 0.65`)
                            // so wind never blows a heart back into the upper half of an icon it is rounding!
                            if b.active_bump_shelf != 0
                                && (b.x - icx).abs() <= hx + pad_r + 28.0
                                && b.y >= ry - pad_r * 0.65
                                && b.y <= ry + rh + pad_r + 42.0
                            {
                                near_any_shelf = true;
                            }

                            // Broadphase reject
                            if (b.x - icx).abs() > hx + pad_r + 2.0
                                || (b.y - icy).abs() > hy + pad_r + 2.0
                            {
                                continue;
                            }

                            // Does this heart collide with `shelf`?
                            // - If already bumping along an icon (`active_bump_shelf != 0`), treat ALL icons
                            //   as solid so it finishes passing the icon (or wedges against an adjacent icon).
                            // - Otherwise, roll deterministic `encounter_roll < hit_chance` when approaching
                            //   from the lower side of the icon (`b.y >= icy + inner_hy * 0.10`).
                            if b.active_bump_shelf == 0 {
                                if b.y < icy + inner_hy * 0.10 {
                                    continue;
                                }
                                let encounter_roll =
                                    hash01(b.heart_id ^ shelf.seed, 0x9E37_79B9);
                                if hit_chance < 0.9995 && encounter_roll >= hit_chance {
                                    continue;
                                }
                            }

                            let cl_x = b.x.clamp(icx - inner_hx, icx + inner_hx);
                            let cl_y = b.y.clamp(icy - inner_hy, icy + inner_hy);
                            let dx = b.x - cl_x;
                            let dy = b.y - cl_y;
                            let dist = (dx * dx + dy * dy).sqrt();

                            if dist < rad_sum && b.y > ry - pad_r * 0.35 {
                                let switched_shelf =
                                    b.active_bump_shelf != 0 && b.active_bump_shelf != shelf.shelf_id;
                                if b.active_bump_shelf != shelf.shelf_id {
                                    b.active_bump_shelf = shelf.shelf_id;
                                    if switched_shelf {
                                        // Gently pinballing into an adjacent icon: preserve `bump_hits`
                                        // with a calm cushion pause before counting the next bob!
                                        b.bump_cooldown = b.bump_cooldown.min(0.18);
                                    } else {
                                        b.bump_cooldown = 0.0;
                                    }
                                    let offset_from_center = b.x - icx;
                                    b.bump_side = if offset_from_center.abs() > 3.0 {
                                        offset_from_center.signum()
                                    } else if raw_ambient_vx.abs() > 2.5 {
                                        raw_ambient_vx.signum()
                                    } else if (b.heart_id & 1) == 0 {
                                        1.0
                                    } else {
                                        -1.0
                                    };
                                }
                                near_any_shelf = true;

                                let (nx, ny) = if dist > 1e-3 {
                                    (dx / dist, dy / dist)
                                } else {
                                    (b.bump_side, 1.0)
                                };
                                let pen = rad_sum - dist;
                                b.x += nx * pen;
                                b.y += ny * pen;

                                if ny > 0.20 || switched_shelf {
                                    b.bump_under_icon = true;
                                    // Underneath an icon, on its lower rounded corner, or wedged between two icons:
                                    // bounce visibly downward, stay briefly stuck on Hit 1, bump along toward the side
                                    // on Hits 2-4, and on Hit 5 shift Z level (in front or behind) to float past!
                                    if b.bump_cooldown <= 0.0 {
                                        b.bump_hits = b.bump_hits.saturating_add(1);
                                        if b.bump_hits >= MAX_BUMPS_BEFORE_Z_PASS {
                                            let choice = hash01(
                                                b.heart_id
                                                    ^ shelf.seed
                                                    ^ (b.hue_jitter.to_bits()),
                                                0x517C_C1B7,
                                            );
                                            let jitter = hash01(
                                                b.heart_id.wrapping_add(31),
                                                shelf.seed ^ 0x9E37_79B9,
                                            );
                                            if choice >= 0.5 {
                                                // Shift forward in Z to float cleanly in front of the icon(s)
                                                b.depth_k =
                                                    b.depth_k.max(ICON_DEPTH_PLANE + 0.008);
                                                b.target_depth_k = 0.85 + 0.12 * jitter;
                                            } else {
                                                // Shift backward in Z to tuck and float cleanly behind the icon(s)
                                                b.depth_k =
                                                    b.depth_k.min(ICON_DEPTH_PLANE - 0.008);
                                                b.target_depth_k = 0.37 + 0.10 * jitter;
                                            }
                                            b.z_escaped = true;
                                            b.active_bump_shelf = 0;
                                            b.bump_under_icon = false;
                                            b.bump_side = 0.0;
                                            b.bump_vy *= 0.20;
                                            b.bump_vx *= 0.30;
                                            break;
                                        }

                                        b.bump_cooldown = 0.42;
                                        let hit_n = b.bump_hits as f32;
                                        let eff_rise_v = b.base_rise_speed * spd_mul * 0.62;

                                        // Soft, pillowy helium-balloon rebound: gently drifts downward by just a few
                                        // pixels (`~10-16 px/s` net) and floats slowly back up instead of snapping!
                                        let bounce_mul = if b.bump_hits == 1 {
                                            1.46
                                        } else if b.bump_hits == 2 {
                                            1.30
                                        } else {
                                            (1.18 - 0.06 * hit_n).max(0.88)
                                        };
                                        b.bump_vy = (eff_rise_v * bounce_mul + 5.5).min(46.0);
                                        b.bump_squish_target =
                                            if b.bump_hits == 1 { 0.09 } else { 0.06 };

                                        // Hit 1 lingers gently in place; Hits 2-4 nudge slowly sideways alongside
                                        // `crawl_vx` so every single-icon hit calmly rounds the side in < 5 bobs!
                                        let hop_vx = match b.bump_hits {
                                            1 => 5.0,
                                            2 => 14.0,
                                            3 => 20.0,
                                            _ => 24.0,
                                        };
                                        b.bump_vx = b.bump_side * hop_vx;
                                        let wobble_sgn =
                                            if (b.bump_hits & 1) == 1 { -1.0 } else { 1.0 };
                                        b.bump_tilt_target =
                                            b.bump_side * 0.07 + wobble_sgn * 0.08;
                                    }
                                } else {
                                    // Now alongside the outer vertical side of the icon:
                                    // glide softly upward past the icon edge!
                                    b.bump_under_icon = false;
                                    let side_nudge = nx.signum() * 8.5;
                                    b.bump_vx = mix(b.bump_vx, side_nudge, (3.5 * dt).min(1.0));
                                    b.bump_tilt_target = mix(
                                        b.bump_tilt_target,
                                        nx.signum() * 0.09,
                                        (3.5 * dt).min(1.0),
                                    );
                                }
                            }
                        }
                        if !near_any_shelf && (b.active_bump_shelf != 0 || b.bump_hits != 0) {
                            b.active_bump_shelf = 0;
                            b.bump_under_icon = false;
                            b.bump_side = 0.0;
                            b.bump_hits = 0;
                        }
                    }

                    if b.y < -r_eff * 2.2 - 18.0 {
                        screen.hearts[idx] = screen.spawn_heart(w, h, false);
                    } else {
                        screen.hearts[idx] = b;
                    }
                }
            }
        }
    }

    /// Emits tight 3D heart quads for single-screen `flock_seed == 0`.
    #[allow(clippy::too_many_arguments)]
    pub fn emit_heart_quads(
        &self,
        overlay_rect: [f32; 4],
        clip_rect: [f32; 4],
        params: &HeartParams,
        eff_alpha: f32,
        rot_y: f32,
        rot_z: f32,
        out: &mut Vec<SdfPrimitiveInstance>,
    ) {
        self.emit_heart_quads_for_seed(
            0,
            overlay_rect,
            clip_rect,
            params,
            eff_alpha,
            rot_y,
            rot_z,
            out,
        );
    }

    /// Emits one tight bounding quad `SdfPrimitiveInstance` (`mat == 26`) per visible 3D heart
    /// belonging to `flock_seed`, sorted back-to-front by `depth_k`.
    #[allow(clippy::too_many_arguments)]
    pub fn emit_heart_quads_for_seed(
        &self,
        flock_seed: u32,
        overlay_rect: [f32; 4],
        clip_rect: [f32; 4],
        params: &HeartParams,
        eff_alpha: f32,
        rot_y: f32,
        rot_z: f32,
        out: &mut Vec<SdfPrimitiveInstance>,
    ) {
        self.emit_heart_quads_for_seed_layer(
            flock_seed,
            overlay_rect,
            clip_rect,
            params,
            eff_alpha,
            rot_y,
            rot_z,
            HEART_LAYER_ALL,
            out,
        );
    }

    /// Emits one tight bounding quad `SdfPrimitiveInstance` (`mat == 26`) per visible 3D heart
    /// belonging to `flock_seed` matching `depth_layer` ([`HEART_LAYER_ALL`],
    /// [`HEART_LAYER_BEHIND_ICONS`] for `depth_k < ICON_DEPTH_PLANE`, or
    /// [`HEART_LAYER_IN_FRONT_OF_ICONS`] for `depth_k >= ICON_DEPTH_PLANE`), sorted back-to-front.
    #[allow(clippy::too_many_arguments)]
    pub fn emit_heart_quads_for_seed_layer(
        &self,
        flock_seed: u32,
        overlay_rect: [f32; 4],
        clip_rect: [f32; 4],
        params: &HeartParams,
        eff_alpha: f32,
        rot_y: f32,
        rot_z: f32,
        depth_layer: u32,
        out: &mut Vec<SdfPrimitiveInstance>,
    ) {
        if depth_layer == HEART_LAYER_SHELVES_ONLY {
            return;
        }
        let Some(screen) = self.screens.get(&flock_seed) else {
            return;
        };
        if eff_alpha <= 0.004 || screen.hearts.is_empty() {
            return;
        }
        let sz = params.size_scale.clamp(0.50, 1.70);
        let wnd = params.wind.clamp(0.0, 1.0);
        let ox = overlay_rect[0];
        let oy = overlay_rect[1];
        let sx = if screen.sim_w > 10.0 {
            (overlay_rect[2].max(1.0) / screen.sim_w).clamp(0.20, 4.0)
        } else {
            1.0
        };
        let sy = if screen.sim_h > 10.0 {
            (overlay_rect[3].max(1.0) / screen.sim_h).clamp(0.20, 4.0)
        } else {
            1.0
        };
        let scale_avg = 0.5 * (sx + sy);
        let packed_mat = pack_material_border_and_rot(
            ShaderMaterialId::GlobalHearts,
            BorderShaderEffect::None,
            rot_y,
            rot_z,
        );
        let has_3d_or_wheel = rot_y.abs() >= 0.0005 || rot_z.abs() >= 0.0005;

        // Sort indices back-to-front (smaller `depth_k` = farther background drawn first)
        let mut order: Vec<usize> = (0..screen.hearts.len()).collect();
        order.sort_by(|&a, &b| {
            screen.hearts[a]
                .depth_k
                .total_cmp(&screen.hearts[b].depth_k)
        });

        let t = screen.time_sec;
        let breeze_wave = 0.64 * (t * 0.31 + flock_seed as f32 * 1.7).sin()
            + 0.36 * (t * 0.69 - flock_seed as f32 * 1.1).sin();

        for idx in order {
            let b = &screen.hearts[idx];
            // Hearts actively bumping an icon (`active_bump_shelf != 0`) render in front of app
            // text labels while bouncing underneath and rounding the side!
            let renders_in_front = b.depth_k >= ICON_DEPTH_PLANE || b.active_bump_shelf != 0;
            match depth_layer {
                HEART_LAYER_BEHIND_ICONS if renders_in_front => continue,
                HEART_LAYER_IN_FRONT_OF_ICONS if !renders_in_front => continue,
                _ => {}
            }
            let depth_norm = ((b.depth_k - 0.34) / 0.66).clamp(0.0, 1.0);

            // Very gentle pulsing heartbeat (+-4.5% scale)
            let p_wave = gentle_pulse_wave(t, b.pulse_freq, b.pulse_phase);
            let pulse_scale = 1.0 + 0.045 * p_wave;
            let pulse_glow = (0.5 + 0.5 * p_wave).clamp(0.0, 1.0);

            let r_heart = (b.base_radius * sz * scale_avg * pulse_scale).clamp(2.0, 26.0);
            let bound = r_heart * 1.22 + 2.0;
            let fx = ox + b.x * sx;
            let fy = oy + b.y * sy;
            if !has_3d_or_wheel
                && (fx + bound < clip_rect[0]
                    || fx - bound > clip_rect[0] + clip_rect[2]
                    || fy + bound < clip_rect[1]
                    || fy - bound > clip_rect[1] + clip_rect[3])
            {
                continue;
            }

            // Helium-balloon pendulum sway tilt (neutral left/right, tilting gently with waft & wind)
            let waft_tilt = 0.19 * (t * b.waft_freq + b.waft_phase).cos();
            let wind_tilt = wnd * 0.15 * (0.50 * breeze_wave + 0.50 * b.drift_bias);
            let theta = (waft_tilt + wind_tilt + b.bump_tilt).clamp(-0.52, 0.52);

            // 3D balloon yaw rotation in breeze (`yaw_sin` shifts 3D shadow, `tumble_x` foreshortens width gently)
            let yaw_sin = (t * b.yaw_freq + b.yaw_phase).sin();
            let tumble_x = (0.76 + 0.24 * (1.0 - 0.65 * yaw_sin * yaw_sin)).clamp(0.70, 1.0);
            let squish_y = (1.0 - b.bump_squish).clamp(0.78, 1.02);

            let (pri_rgb, sec_rgb) = if params.rainbow_cycle {
                // Romantic Valentine Candy & Balloon Bouquet assortment (pure full red, rose pink,
                // sweetheart blush, coral, berry magenta, and soft lavender)
                const CANDY_PRI: [[f32; 3]; 6] = [
                    [1.00, 0.00, 0.00], // Full Valentine red
                    [1.00, 0.34, 0.54], // Rose pink
                    [1.00, 0.60, 0.75], // Sweetheart blush
                    [1.00, 0.38, 0.30], // Coral peach
                    [1.00, 0.14, 0.62], // Berry magenta
                    [0.78, 0.48, 1.00], // Lavender love
                ];
                const CANDY_SEC: [[f32; 3]; 6] = [
                    [0.56, 0.00, 0.00],
                    [0.74, 0.10, 0.32],
                    [0.84, 0.26, 0.47],
                    [0.74, 0.16, 0.11],
                    [0.62, 0.05, 0.40],
                    [0.44, 0.20, 0.82],
                ];
                let cyc = ((b.hue_jitter + t * 0.018).fract() * 6.0).clamp(0.0, 5.999);
                let i0 = (cyc.floor() as usize) % 6;
                let i1 = (i0 + 1) % 6;
                let f = smoothstep(0.15, 0.85, cyc - (i0 as f32));
                (
                    [
                        mix(CANDY_PRI[i0][0], CANDY_PRI[i1][0], f),
                        mix(CANDY_PRI[i0][1], CANDY_PRI[i1][1], f),
                        mix(CANDY_PRI[i0][2], CANDY_PRI[i1][2], f),
                    ],
                    [
                        mix(CANDY_SEC[i0][0], CANDY_SEC[i1][0], f),
                        mix(CANDY_SEC[i0][1], CANDY_SEC[i1][1], f),
                        mix(CANDY_SEC[i0][2], CANDY_SEC[i1][2], f),
                    ],
                )
            } else {
                // Preserve pure saturated hue (so full red [1, 0, 0] stays 100% full red without
                // pinkish green/blue wash!), varying only subtle depth richness per heart.
                let rich = (0.93 + 0.11 * b.hue_jitter) * mix(0.86, 1.00, depth_norm);
                (
                    [
                        (params.primary_rgb[0] * rich).clamp(0.0, 1.0),
                        (params.primary_rgb[1] * rich).clamp(0.0, 1.0),
                        (params.primary_rgb[2] * rich).clamp(0.0, 1.0),
                    ],
                    [
                        (params.secondary_rgb[0] * rich).clamp(0.0, 1.0),
                        (params.secondary_rgb[1] * rich).clamp(0.0, 1.0),
                        (params.secondary_rgb[2] * rich).clamp(0.0, 1.0),
                    ],
                )
            };

            let alpha = (mix(0.50, 0.96, depth_norm) * eff_alpha).clamp(0.0, 0.98);

            out.push(SdfPrimitiveInstance {
                rect: [fx - bound, fy - bound, bound * 2.0, bound * 2.0],
                corner_radii: [fx, fy, r_heart, theta],
                clip_rect,
                fill_color_start: [pri_rgb[0], pri_rgb[1], pri_rgb[2], alpha],
                fill_color_end: [sec_rgb[0], sec_rgb[1], sec_rgb[2], pulse_glow],
                border_color: [tumble_x, squish_y, b.depth_k, HEART_QUAD_MAGIC],
                shadow_color: [yaw_sin, 0.0, 0.0, 0.0],
                params: [0.0, 0.0, 2.0, packed_mat],
            });
        }
    }
}

/// CPU reference evaluator for a single `GlobalHearts` (`mat == 26`) tight quad instance,
/// mirroring `evaluate_heart_quad_instance` in `shaders/sdf_uber.frag` and returning straight-alpha `[r, g, b, a]`.
pub fn evaluate_heart_instance_pixel(px: f32, py: f32, inst: &SdfPrimitiveInstance) -> [f32; 4] {
    let base_alpha = inst.fill_color_start[3].clamp(0.0, 1.0);
    if base_alpha <= 0.002 {
        return [0.0; 4];
    }
    let cx = inst.corner_radii[0];
    let cy = inst.corner_radii[1];
    let r_heart = inst.corner_radii[2].max(1.8);
    let theta = inst.corner_radii[3];
    let pri = [
        inst.fill_color_start[0],
        inst.fill_color_start[1],
        inst.fill_color_start[2],
    ];
    let sec = [
        inst.fill_color_end[0],
        inst.fill_color_end[1],
        inst.fill_color_end[2],
    ];
    let pulse_glow = inst.fill_color_end[3].clamp(0.0, 1.0);
    let tumble_x = inst.border_color[0].clamp(0.60, 1.05);
    let squish_y = inst.border_color[1].clamp(0.75, 1.10);
    let yaw_sin = inst.shadow_color[0].clamp(-1.0, 1.0);

    let dx = px - cx;
    let dy = py - cy;
    let bound = r_heart * 1.22;
    if dx * dx + dy * dy > bound * bound {
        return [0.0; 4];
    }

    let ct = theta.cos();
    let st = theta.sin();
    let rot_x = ct * dx + st * dy;
    let rot_y = -st * dx + ct * dy;
    let qx = rot_x / (r_heart * tumble_x);
    let qy = rot_y / (r_heart * squish_y);

    // Analytical 2D Valentine's Heart SDF (Inigo Quilez formulation) + smooth analytical rim gradient
    let px_h = qx.abs() * 0.66;
    let py_h = -qy * 0.66 + 0.56;
    let (sd_p, gx_p, gy_p) = if py_h + px_h > 1.0 {
        let lx = px_h - 0.25;
        let ly = py_h - 0.75;
        let len_l = (lx * lx + ly * ly).sqrt();
        let (gx, gy) = if len_l > 1e-4 {
            (lx / len_l, ly / len_l)
        } else {
            (0.0, 1.0)
        };
        (len_l - 0.353_553_39, gx, gy)
    } else {
        let cx_d = px_h;
        let cy_d = py_h - 1.0;
        let d2_cleft = cx_d * cx_d + cy_d * cy_d;

        let h_proj = 0.5 * (px_h + py_h).max(0.0);
        let sx_d = px_h - h_proj;
        let sy_d = py_h - h_proj;
        let d2_side = sx_d * sx_d + sy_d * sy_d;

        let sgn = if px_h - py_h >= 0.0 { 1.0 } else { -1.0 };
        let (mx, my, d2_min) = if d2_cleft < d2_side {
            (cx_d, cy_d, d2_cleft)
        } else {
            (sx_d, sy_d, d2_side)
        };
        let dist = d2_min.sqrt();
        let (gx, gy) = if dist > 1e-4 {
            (mx / dist * sgn, my / dist * sgn)
        } else {
            (0.0, -1.0)
        };
        (dist * sgn, gx, gy)
    };

    let sd = sd_p / 0.66;
    let aa = (1.15 / r_heart).clamp(0.035, 0.24);
    let halo_w = (2.2 / r_heart).clamp(0.08, 0.28);
    if sd > halo_w {
        return [0.0; 4];
    }

    // Whisper-soft outer pulsing Valentine glow halo (`0 < sd < halo_w`)
    let halo_t = (1.0 - (sd.max(0.0) / halo_w)).clamp(0.0, 1.0);
    let halo_a = halo_t * halo_t * (0.10 + 0.08 * pulse_glow) * base_alpha;

    if sd >= aa {
        if halo_a <= 0.002 {
            return [0.0; 4];
        }
        return [pri[0], pri[1], pri[2], halo_a];
    }

    let body_cov = 1.0 - smoothstep(-aa * 0.45, aa, sd);

    // Crease-free 3D inflated helium pillow normal:
    // Smooth outward rim bevel blended into a silky-smooth ellipsoidal cushion dome + upper cleft contour
    let q_sgn = if qx >= 0.0 { 1.0 } else { -1.0 };
    let center_blend = smoothstep(0.0, 0.16, qx.abs());
    let rim_grad_x = gx_p * q_sgn * center_blend;
    let rim_grad_y = -gy_p;
    let rim_bevel = 1.0 - smoothstep(0.0, 0.38, -sd);

    // Subtle 3D sculpting between the two upper Valentine lobes right below the cleft
    let cleft_dx = qx * 4.2;
    let cleft_dy = (qy + 0.48) * 3.4;
    let cleft_env = (-(cleft_dx * cleft_dx + cleft_dy * cleft_dy)).exp();

    let nx_local = qx * 1.04 + 0.20 * yaw_sin + rim_grad_x * rim_bevel * 0.52 - qx * 1.35 * cleft_env;
    let ny_local = (qy + 0.08) * 1.02 + rim_grad_y * rim_bevel * 0.52;

    // Rotate local normal back by `+theta` so sky lighting remains stationary as the heart tilts
    let nx = (ct * nx_local - st * ny_local).clamp(-0.96, 0.96);
    let ny = (st * nx_local + ct * ny_local).clamp(-0.96, 0.96);
    let nz = (1.0 - (nx * nx + ny * ny).min(0.92)).sqrt();
    let n_len = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-4);
    let (nx, ny, nz) = (nx / n_len, ny / n_len, nz / n_len);

    // Key light from upper-left-front + soft lower bounce fill + glossy balloon specular crescent
    let lx = -0.38_f32;
    let ly = -0.56_f32;
    let lz = 0.735_527_f32;
    let ndotl = (nx * lx + ny * ly + nz * lz).clamp(-1.0, 1.0);
    let wrap_diff = ((ndotl + 0.45) / 1.45).clamp(0.0, 1.0);

    // Half-vector between L and view V=(0, 0, 1): keep light reflection very subtle & satin-soft
    // (no stark white glare dot), letting the smooth 3D wrap shadows carry the 3D volume!
    let hx_v = -0.200_3_f32;
    let hy_v = -0.295_2_f32;
    let hz_v = 0.934_2_f32;
    let ndoth = (nx * hx_v + ny * hy_v + nz * hz_v).clamp(0.0, 1.0);
    let sheen = ndoth.powf(16.0) * (0.10 + 0.03 * pulse_glow)
        + ndoth.powf(6.0) * (0.04 + 0.02 * pulse_glow);
    let fresnel_rim = (1.0 - nz).powf(2.8) * (0.08 + 0.04 * pulse_glow);

    let shade_t = smoothstep(0.05, 0.88, wrap_diff);
    let pulse_lift = 1.0 + 0.03 * pulse_glow;
    let sheen_r = mix(pri[0], 1.0, 0.55) * sheen;
    let sheen_g = mix(pri[1], 1.0, 0.55) * sheen;
    let sheen_b = mix(pri[2], 1.0, 0.55) * sheen;
    let mut r = mix(sec[0] * 0.54, pri[0], shade_t) * pulse_lift + sheen_r + fresnel_rim * pri[0];
    let mut g = mix(sec[1] * 0.50, pri[1], shade_t) * pulse_lift + sheen_g + fresnel_rim * pri[1];
    let mut b = mix(sec[2] * 0.54, pri[2], shade_t) * pulse_lift + sheen_b + fresnel_rim * pri[2];
    r = r.clamp(0.0, 1.0);
    g = g.clamp(0.0, 1.0);
    b = b.clamp(0.0, 1.0);

    let body_a = (body_cov * base_alpha).clamp(0.0, 0.98);
    let out_a = body_a + halo_a * (1.0 - body_a);
    if out_a <= 0.002 {
        return [0.0; 4];
    }
    let out_r = (r * body_a + pri[0] * halo_a * (1.0 - body_a)) / out_a;
    let out_g = (g * body_a + pri[1] * halo_a * (1.0 - body_a)) / out_a;
    let out_b = (b * body_a + pri[2] * halo_a * (1.0 - body_a)) / out_a;
    [
        out_r.clamp(0.0, 1.0),
        out_g.clamp(0.0, 1.0),
        out_b.clamp(0.0, 1.0),
        out_a.clamp(0.0, 1.0),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lightest_density_spawns_few_hearts_and_heaviest_spawns_lush_bouquet() {
        let min_c = target_heart_count(540.0, 1160.0, 0.10);
        let max_c = target_heart_count(540.0, 1160.0, 1.00);
        assert!(
            (3..=6).contains(&min_c),
            "lightest 10% density should spawn just a few hearts (3..6), got {min_c}"
        );
        assert!(
            max_c >= 65 && max_c > min_c * 12,
            "heaviest 100% density should spawn a lush bouquet ({max_c}) >> lightest ({min_c})"
        );
    }

    #[test]
    fn hearts_float_upward_waft_neutrally_left_and_right_and_respond_to_controls() {
        let default_params = HeartParams::default();
        assert_eq!(
            default_params.primary_rgb,
            [1.00, 0.00, 0.00],
            "default heart primary colour must be full pure red"
        );

        let mut sim_slow = HeartSimulationState::new();
        let mut sim_fast = HeartSimulationState::new();
        let rect = [0.0, 0.0, 540.0, 1160.0];
        let p_slow = HeartParams {
            speed: 0.15,
            density: 0.70,
            wind: 0.0,
            ..Default::default()
        };
        let p_fast = HeartParams {
            speed: 1.00,
            density: 0.70,
            wind: 0.85,
            ..Default::default()
        };
        sim_slow.step(0.01, rect, &p_slow, &[]);
        sim_fast.step(0.01, rect, &p_fast, &[]);
        let y0_slow = sim_slow.screens[&0].hearts[0].y;
        let y0_fast = sim_fast.screens[&0].hearts[0].y;
        let initial_xs: Vec<f32> = sim_fast.screens[&0].hearts.iter().map(|h| h.x).collect();

        for _ in 0..8 {
            sim_slow.step(0.20, rect, &p_slow, &[]);
            sim_fast.step(0.20, rect, &p_fast, &[]);
        }
        let dy_slow = y0_slow - sim_slow.screens[&0].hearts[0].y;
        let dy_fast = y0_fast - sim_fast.screens[&0].hearts[0].y;

        let mut max_wind_delta = 0.0_f32;
        let mut drifted_left = 0_usize;
        let mut drifted_right = 0_usize;
        for (i, (hf, hs)) in sim_fast.screens[&0]
            .hearts
            .iter()
            .zip(sim_slow.screens[&0].hearts.iter())
            .enumerate()
        {
            let d_wind = (hf.x - hs.x).abs();
            if d_wind < 250.0 {
                max_wind_delta = max_wind_delta.max(d_wind);
            }
            let dx_from_start = hf.x - initial_xs[i];
            if dx_from_start.abs() < 250.0 {
                if dx_from_start < -4.0 {
                    drifted_left += 1;
                } else if dx_from_start > 4.0 {
                    drifted_right += 1;
                }
            }
        }

        assert!(
            dy_slow > 4.0 && dy_fast > dy_slow * 3.0,
            "hearts must float upward (-y) and scale with speed (dy_slow={dy_slow}, dy_fast={dy_fast})"
        );
        assert!(
            max_wind_delta > 12.0,
            "wind must drift hearts horizontally relative to zero-wind trajectory (max_dx={max_wind_delta})"
        );
        assert!(
            drifted_left >= 4 && drifted_right >= 4,
            "horizontal drift must be neutral (some left, some right), got left={drifted_left}, right={drifted_right}"
        );

        // Size & colour controls scale and tint emitted quads without pink haze wash on full red
        let mut quads_small = Vec::new();
        let mut quads_large = Vec::new();
        let wide_clip = [-200.0, -200.0, 940.0, 1560.0];
        sim_slow.emit_heart_quads(
            rect,
            wide_clip,
            &HeartParams {
                size_scale: 0.50,
                primary_rgb: [0.20, 0.70, 1.00],
                ..p_slow
            },
            1.0,
            0.0,
            0.0,
            &mut quads_small,
        );
        sim_slow.emit_heart_quads(
            rect,
            wide_clip,
            &HeartParams {
                size_scale: 1.70,
                primary_rgb: [1.00, 0.00, 0.00],
                ..p_slow
            },
            1.0,
            0.0,
            0.0,
            &mut quads_large,
        );
        assert!(!quads_small.is_empty() && quads_small.len() == quads_large.len());
        assert!(quads_large[0].corner_radii[2] > quads_small[0].corner_radii[2] * 2.5);
        assert!(quads_large[0].fill_color_start[0] > quads_small[0].fill_color_start[0]);
        assert_eq!(
            quads_large[0].fill_color_start[1], 0.0,
            "full red heart must keep 0.0 green channel without pink/pastel shift"
        );
        assert_eq!(
            quads_large[0].fill_color_start[2], 0.0,
            "full red heart must keep 0.0 blue channel without pink/pastel shift"
        );
    }

    #[test]
    fn icon_bump_chance_slider_scales_0_to_100_percent_and_hit_hearts_bump_along_and_pass_even_in_wind() {
        assert!(
            (HeartParams::default().icon_bump_chance - 0.15).abs() < 1e-4,
            "default icon hit chance must be 15%"
        );

        let shelf = SnowIconShelf {
            flock_seed: 1,
            shelf_id: 99,
            rect: [230.0, 400.0, 80.0, 80.0],
            corner_radius: 20.0,
            exponent_p: 3.8,
            seed: 99,
        };

        // 1. Verify encounter hit-rate across 400 distinct hearts at 0%, 15% (default), and 100%
        let count_hits_for_chance = |chance: f32| -> usize {
            let mut st = ScreenHeartState::new(7);
            let mut hits = 0_usize;
            for _ in 0..400 {
                let h = st.spawn_heart(540.0, 1160.0, false);
                let roll = hash01(h.heart_id ^ shelf.seed, 0x9E37_79B9);
                let does_hit = chance > 0.0005 && (chance >= 0.9995 || roll < chance);
                if does_hit {
                    hits += 1;
                }
            }
            hits
        };
        assert_eq!(count_hits_for_chance(0.00), 0, "0% slider must never hit icons");
        let hits_15 = count_hits_for_chance(0.15);
        assert!(
            (40..=85).contains(&hits_15),
            "15% default slider should hit ~15% of encounters (~60/400), got {hits_15}/400"
        );
        assert_eq!(
            count_hits_for_chance(1.00),
            400,
            "100% slider must hit 100% of icon encounters"
        );

        // 2. Place a heart directly underneath an icon at `(230..310, 400..480)` with 100% hit chance
        // AND strong opposing wind (`wind = 0.95` + strong negative `drift_bias = -1.0`):
        // verify that once it hits the icon, it visibly bounces downward, bumps along the underside,
        // rounds the side, and passes above the icon WITHOUT needing Z-escape (`!z_escaped`, `< 5` bumps)!
        let params = HeartParams {
            speed: 0.70,
            density: 0.10,
            wind: 0.95,
            size_scale: 1.0,
            icon_bump_chance: 1.0,
            ..Default::default()
        };
        let input = HeartScreenInput {
            flock_seed: 1,
            overlay_rect: [0.0, 0.0, 540.0, 1160.0],
            params,
            active: true,
        };
        let mut sim = HeartSimulationState::new();
        sim.step_screens(0.01, &[input], &[shelf], &[1]);
        let n_h = sim.screens[&1].hearts.len();
        {
            let sc = sim.screens.get_mut(&1).unwrap();
            for h in &mut sc.hearts {
                h.x = 50.0;
                h.y = 900.0;
            }
            sc.hearts[0].x = 274.0; // Just right of center (+4px), while drift_bias=-1.0 blows strongly LEFT!
            sc.hearts[0].y = 496.0;
            sc.hearts[0].base_rise_speed = 46.0;
            sc.hearts[0].waft_amp = 24.0;
            sc.hearts[0].drift_bias = -1.0;
            sc.hearts[0].base_radius = 9.0;
            sc.hearts[0].z_escaped = false;
            sc.hearts[0].active_bump_shelf = 0;
            sc.hearts[0].bump_hits = 0;
            sc.hearts[0].bump_cooldown = 0.0;
        }
        assert!(n_h >= 1);

        let mut max_lateral_deflection = 0.0_f32;
        let mut max_bump_hits = 0_u8;
        let mut prev_y = sim.screens[&1].hearts[0].y;
        let mut max_downward_rebound_dy = 0.0_f32;
        for _ in 0..160 {
            sim.step_screens(0.05, &[input], &[shelf], &[1]);
            let h0 = &sim.screens[&1].hearts[0];
            max_lateral_deflection = max_lateral_deflection.max((h0.x - 270.0).abs());
            max_bump_hits = max_bump_hits.max(h0.bump_hits);
            if h0.y > prev_y {
                max_downward_rebound_dy = max_downward_rebound_dy.max(h0.y - prev_y);
            }
            prev_y = h0.y;
            let inside_core = (h0.x - 270.0).abs() < 28.0 && (h0.y - 440.0).abs() < 28.0;
            assert!(
                !inside_core,
                "bumping heart must skirt around the icon rather than tunneling through its core: ({}, {})",
                h0.x,
                h0.y
            );
        }
        let h_end = &sim.screens[&1].hearts[0];
        assert!(
            !h_end.z_escaped && (2..MAX_BUMPS_BEFORE_Z_PASS).contains(&max_bump_hits),
            "single-icon hit must bump along and pass around the icon before MAX_BUMPS_BEFORE_Z_PASS (z_escaped={}, hits={max_bump_hits})",
            h_end.z_escaped
        );
        assert!(
            (0.20..=2.20).contains(&max_downward_rebound_dy)
                && max_lateral_deflection > 44.0
                && h_end.y < 385.0,
            "bumping heart must rebound gently & slowly (rebound_dy_per_50ms={max_downward_rebound_dy}), bump along around the side (max_dx={max_lateral_deflection}), and pass above icon (y={})",
            h_end.y
        );
    }

    #[test]
    fn render_3d_heart_has_valentine_cleft_3d_shadow_gradient_and_subtle_reflection() {
        let inst = SdfPrimitiveInstance {
            rect: [80.0, 80.0, 40.0, 40.0],
            corner_radii: [100.0, 100.0, 16.0, 0.0],
            clip_rect: [0.0, 0.0, 200.0, 200.0],
            fill_color_start: [1.00, 0.00, 0.00, 0.95],
            fill_color_end: [0.56, 0.00, 0.00, 0.60],
            border_color: [1.0, 1.0, 0.85, HEART_QUAD_MAGIC],
            shadow_color: [0.0; 4],
            params: [0.0, 0.0, 2.0, ShaderMaterialId::GlobalHearts as u32 as f32],
        };

        // Center of heart is opaque full red; upper-left lobe is brighter than lower-right shadow,
        // while specular sheen stays subtle (no chalky white hotspot dot washing out pure red!)
        let center_c = evaluate_heart_instance_pixel(100.0, 100.0, &inst);
        let upper_left_lobe = evaluate_heart_instance_pixel(94.5, 93.5, &inst);
        let lower_right_belly = evaluate_heart_instance_pixel(105.0, 104.5, &inst);
        let cleft_notch = evaluate_heart_instance_pixel(100.0, 86.0, &inst);
        let left_lobe_top = evaluate_heart_instance_pixel(93.5, 89.5, &inst);
        let right_lobe_top = evaluate_heart_instance_pixel(106.5, 89.5, &inst);

        assert!(center_c[3] > 0.90 && center_c[0] > 0.80 && center_c[1] < 0.08);
        assert!(
            upper_left_lobe[0] > lower_right_belly[0] * 1.30,
            "3D wrap shadows must keep upper-left lobe ({}) noticeably brighter than lower-right shadow ({})",
            upper_left_lobe[0],
            lower_right_belly[0]
        );
        assert!(
            upper_left_lobe[1] < 0.12 && upper_left_lobe[2] < 0.12,
            "light reflection on full-red heart must remain subtle without a stark white hotspot: {:?}",
            upper_left_lobe
        );
        assert!(
            left_lobe_top[3] > 0.85 && right_lobe_top[3] > 0.85 && cleft_notch[3] < 0.25,
            "Valentine heart must have twin upper lobes and a distinct top cleft notch (l={}, r={}, cleft={})",
            left_lobe_top[3],
            right_lobe_top[3],
            cleft_notch[3]
        );
    }

    #[test]
    fn heart_wedged_between_two_icons_changes_z_level_after_five_bumps_and_passes_in_front_or_behind() {
        // Two side-by-side 80x80 icons separated by only a 10px gap (`x = 270..280`), narrower than
        // a 20px-diameter heart, creating a classic V-notch trap between two icons!
        let left_icon = SnowIconShelf {
            flock_seed: 1,
            shelf_id: 101,
            rect: [190.0, 400.0, 80.0, 80.0],
            corner_radius: 20.0,
            exponent_p: 3.8,
            seed: 101,
        };
        let right_icon = SnowIconShelf {
            flock_seed: 1,
            shelf_id: 102,
            rect: [280.0, 400.0, 80.0, 80.0],
            corner_radius: 20.0,
            exponent_p: 3.8,
            seed: 102,
        };
        let params = HeartParams {
            speed: 0.70,
            density: 0.22,
            wind: 0.0,
            size_scale: 1.0,
            icon_bump_chance: 1.0,
            ..Default::default()
        };
        let overlay_rect = [0.0, 0.0, 540.0, 1160.0];
        let input = HeartScreenInput {
            flock_seed: 1,
            overlay_rect,
            params,
            active: true,
        };
        let mut sim = HeartSimulationState::new();
        sim.step_screens(0.01, &[input], &[left_icon, right_icon], &[1]);
        let n_test = sim.screens[&1].hearts.len();
        assert!(n_test >= 6, "expected at least 6 hearts at density=0.22, got {n_test}");
        {
            let sc = sim.screens.get_mut(&1).unwrap();
            for (i, h) in sc.hearts.iter_mut().enumerate() {
                // Start under the inner half of `left_icon` or right in the cleft `(252..275)` so
                // bumping along rightwards wedges each heart between `left_icon` and `right_icon`!
                h.heart_id = (i as u32 + 1).wrapping_mul(0x9E37_79B9);
                h.x = 252.0 + ((i % 8) as f32) * 3.2;
                h.y = 505.0;
                h.base_rise_speed = 46.0;
                h.waft_amp = 0.0;
                h.base_radius = 9.5;
                h.depth_k = 0.70;
                h.target_depth_k = 0.70;
                h.hue_jitter = (i as f32) * 0.137;
                h.z_escaped = false;
                h.bump_under_icon = false;
                h.active_bump_shelf = 0;
                h.bump_hits = 0;
                h.bump_cooldown = 0.0;
            }
        }

        let mut max_seen_hits = vec![0_u8; n_test];
        for _ in 0..185 {
            sim.step_screens(0.05, &[input], &[left_icon, right_icon], &[1]);
            for (i, h) in sim.screens[&1].hearts.iter().enumerate() {
                max_seen_hits[i] = max_seen_hits[i].max(h.bump_hits);
            }
        }

        let mut passed_in_front = 0_usize;
        let mut passed_behind = 0_usize;
        for (i, h) in sim.screens[&1].hearts.iter().enumerate() {
            assert!(
                h.z_escaped && max_seen_hits[i] >= MAX_BUMPS_BEFORE_Z_PASS,
                "wedged heart {i} must hit {MAX_BUMPS_BEFORE_Z_PASS} bumps (got {}) and shift Z level to pass",
                max_seen_hits[i]
            );
            assert!(
                h.y < 380.0,
                "wedged heart {i} must float past the icon pair after shifting Z level (final_y={})",
                h.y
            );
            if h.depth_k >= ICON_DEPTH_PLANE {
                assert!(
                    h.depth_k > 0.80,
                    "in-front Z-shifted heart must ease forward in depth, got {}",
                    h.depth_k
                );
                passed_in_front += 1;
            } else {
                assert!(
                    h.depth_k < 0.52,
                    "behind Z-shifted heart must ease backward in depth, got {}",
                    h.depth_k
                );
                passed_behind += 1;
            }
        }
        assert!(
            passed_in_front >= 1 && passed_behind >= 1,
            "stuck hearts should shift Z either in front ({passed_in_front}) or behind ({passed_behind})"
        );

        let wide_clip = [-200.0, -200.0, 940.0, 1560.0];
        let mut behind_quads = Vec::new();
        let mut front_quads = Vec::new();
        let mut all_quads = Vec::new();
        sim.emit_heart_quads_for_seed_layer(
            1,
            overlay_rect,
            wide_clip,
            &params,
            1.0,
            0.0,
            0.0,
            HEART_LAYER_BEHIND_ICONS,
            &mut behind_quads,
        );
        sim.emit_heart_quads_for_seed_layer(
            1,
            overlay_rect,
            wide_clip,
            &params,
            1.0,
            0.0,
            0.0,
            HEART_LAYER_IN_FRONT_OF_ICONS,
            &mut front_quads,
        );
        sim.emit_heart_quads_for_seed_layer(
            1,
            overlay_rect,
            wide_clip,
            &params,
            1.0,
            0.0,
            0.0,
            HEART_LAYER_ALL,
            &mut all_quads,
        );
        assert_eq!(behind_quads.len(), passed_behind);
        assert_eq!(front_quads.len(), passed_in_front);
        assert_eq!(behind_quads.len() + front_quads.len(), all_quads.len());
    }
}
