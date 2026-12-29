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

//! Stateful physical snowflake simulation & crystal/snowdrift evaluator for `GlobalSnowflakes`
//! (`mat == 24`) in `shaders/sdf_uber.frag`.
//!
//! Features:
//! - **Wide density dynamic range**: lightest `10%` density spawns just a few flakes (`~4-5`
//!   across a phone screen), scaling smoothly up to `~145` flakes at `100%` heavy snowfall.
//! - **8 distinct Nakaya/Bentley snow crystal morphologies**:
//!   0. 3-tier fernlike stellar dendrite
//!   1. Ribbed concentric hexagonal ice plate
//!   2. Broad diamond-petal sectored star
//!   3. Capped / T-plate hexagonal column star
//!   4. 12-branched double star
//!   5. Hollow-center split-fork crystal
//!   6. Delicate minimalist needle asterisk
//!   7. Fluffy multi-lobed rimed graupel clump
//! - **Causal physical landing on icons**: ~45% of flakes fly in the icon depth plane
//!   (`can_land = true`) and physically collide with the upper contour (`eval_shape_top_y`) of
//!   visible icons & folders, stopping on contact and depositing a localized mound of snow into
//!   that icon's 8-bin snow heightfield (which slumps and melts over `melt_tau`). The remaining
//!   ~55% of flakes (`can_land = false`, foreground & distant planes) drift past icons with zero
//!   snow build-up.
//! - **Zero full-screen overdraw**: emits one tight bounding quad per falling snowflake
//!   (`sub_kind = 10.0`) and one tight bounding quad per snow-covered icon top (`sub_kind = 11.0`).

use std::collections::HashMap;

use crate::{
    eval_shape_flame_spans, eval_shape_top_y, pack_material_border_and_rot, BorderShaderEffect,
    SdfPrimitiveInstance, ShaderMaterialId,
};

/// Maximum number of simultaneously simulated falling snowflakes (`density = 100%` on large tablets).
pub const MAX_SIM_FLAKES: usize = 220;
/// Maximum number of icon snow-shelf targets tracked per frame.
pub const MAX_ICON_CAPS: usize = 48;
/// Sub-kind marker in `fill_color_end.w` for a single falling snowflake quad.
pub const SUB_KIND_FLAKE_QUAD: f32 = 10.0;
/// Sub-kind marker in `fill_color_end.w` for a single 8-bin landed icon snow-cap quad.
pub const SUB_KIND_CAP_QUAD: f32 = 11.0;

/// Render both falling snowflakes and snow piles on icons (default standalone mode).
pub const RENDER_MODE_FULL: u32 = 0;
/// Render only the snow piles on sibling icons (used per Home page so caps 3D-rotate with the page).
pub const RENDER_MODE_CAPS_ONLY: u32 = 1;
/// Render only the full-screen falling snowflakes (used over the root viewport).
pub const RENDER_MODE_FALLING_ONLY: u32 = 2;

const TAU: f32 = std::f32::consts::TAU;
const PI: f32 = std::f32::consts::PI;

/// Parameters for `GlobalSnowflakes` (`mat == 24`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnowflakeParams {
    /// Melt duration slider (`0.10..1.00` -> `1.6s` fast melt .. `46.0s` long winter pile-up).
    pub melt_setting: f32,
    /// Snowfall density (`0.10..1.00` -> `~4` flakes at `10%` .. `~145` flakes at `100%`).
    pub density: f32,
    /// Horizontal wind & gust drift (`0.00..1.00`).
    pub wind: f32,
    /// Flake crystal size multiplier (`0.50..1.70`).
    pub size_scale: f32,
    /// `RENDER_MODE_FULL` (0), `RENDER_MODE_CAPS_ONLY` (1), or `RENDER_MODE_FALLING_ONLY` (2).
    pub render_mode: u32,
}

impl Default for SnowflakeParams {
    fn default() -> Self {
        Self {
            melt_setting: 0.55,
            density: 0.55,
            wind: 0.30,
            size_scale: 1.00,
            render_mode: RENDER_MODE_FULL,
        }
    }
}

/// Geometry and stable identity of an app icon or folder cover onto which falling snow can land.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnowIconShelf {
    pub flock_seed: u32,
    pub shelf_id: u64,
    pub rect: [f32; 4],
    pub corner_radius: f32,
    pub exponent_p: f32,
    pub seed: u32,
}

/// Per-icon 8-bin snow heightfield (thickness in logical pixels across `u in [-1, 1]`).
#[derive(Debug, Clone, Copy, Default)]
pub struct IconSnowPile {
    pub bins: [f32; 8],
}

impl IconSnowPile {
    #[inline]
    pub fn max_height_px(&self) -> f32 {
        self.bins.iter().copied().fold(0.0_f32, f32::max)
    }

    #[inline]
    pub fn sample_height_at(&self, u: f32) -> f32 {
        eval_8bin_snow_height(u, &self.bins)
    }
}

/// Individual simulated snowflake in flight.
#[derive(Debug, Clone, Copy)]
pub struct SimSnowflake {
    pub x: f32,
    pub y: f32,
    pub base_fall_speed: f32,
    pub sway_freq: f32,
    pub sway_phase: f32,
    pub sway_amp: f32,
    pub spin_angle: f32,
    pub spin_vel: f32,
    pub tumble_phase: f32,
    pub tumble_freq: f32,
    pub base_radius: f32,
    pub depth_k: f32,
    pub archetype: u8,
    pub variant_a: f32,
    pub variant_b: f32,
    /// When `true` (~45% of flakes, icon depth plane), colliding with an icon top edge stops this
    /// flake and deposits its snow mound onto that icon. When `false` (~55%, foreground/distant
    /// planes), this flake drifts freely past icons with zero snow build-up.
    pub can_land: bool,
}

impl SimSnowflake {
    #[inline]
    pub fn visual_x(&self, time_sec: f32, wind: f32) -> f32 {
        self.x + wind.clamp(0.0, 1.0) * (6.0 + 10.0 * self.depth_k) * (time_sec * 0.92 + self.sway_phase).sin()
    }
}

/// Per-screen mounted snow overlay descriptor passed to [`SnowSimulationState::step_screens`].
#[derive(Debug, Clone, Copy)]
pub struct SnowScreenInput {
    pub flock_seed: u32,
    pub overlay_rect: [f32; 4],
    pub params: SnowflakeParams,
    pub active: bool,
    /// When `true` (active centered Home Screen), falling flakes on this screen can also land on
    /// stationary foreground Dock icons (`shelf.flock_seed >= 100`).
    pub can_feed_shared_chrome: bool,
}

/// Independent falling snowflake population pinned to a single Home Screen (`flock_seed`).
#[derive(Debug, Clone)]
pub struct ScreenSnowState {
    pub flakes: Vec<SimSnowflake>,
    pub time_sec: f32,
    pub sim_w: f32,
    pub sim_h: f32,
    rng_counter: u32,
    pub initialized: bool,
}

impl ScreenSnowState {
    pub fn new(flock_seed: u32) -> Self {
        let init_rng = hash_u(flock_seed.wrapping_mul(0x9E37_79B9) ^ 0x51F2_A3C7).max(1);
        Self {
            flakes: Vec::new(),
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
        hash01(c, 0xA53C_9E17)
    }

    fn spawn_flake(&mut self, w: f32, h: f32, initial_spread: bool) -> SimSnowflake {
        let r_depth = self.next_rand();
        let r_pos_x = self.next_rand();
        let r_pos_y = self.next_rand();
        let r_arch = self.next_rand();
        let r_va = self.next_rand();
        let r_vb = self.next_rand();
        let r_spin = self.next_rand();
        let r_sway = self.next_rand();
        let r_land = self.next_rand();

        let depth_k = 0.34 + 0.66 * r_depth.powf(0.88);
        // ~46% of flakes (focused in mid/icon depth plane 0.44..0.92) can land on icons;
        // ~54% pass in front of or behind icons without causing snow build-up!
        let can_land = (0.44..=0.92).contains(&depth_k) && r_land < 0.68;

        let archetype = ((r_arch * 8.0).floor() as u8).min(7);
        let base_radius = mix(2.7, 9.4, ((depth_k - 0.34) / 0.66).clamp(0.0, 1.0).powf(1.12))
            * (0.78 + 0.44 * r_va);
        let base_fall_speed = mix(23.0, 62.0, (depth_k - 0.34) / 0.66) * (0.86 + 0.28 * r_vb);

        let margin = 28.0;
        let x = -margin + r_pos_x * (w + 2.0 * margin);
        let y = if initial_spread {
            -35.0 + r_pos_y * (h + 30.0)
        } else {
            -base_radius * 2.0 - r_pos_y * 42.0
        };

        let spin_dir = if r_spin > 0.5 { 1.0 } else { -1.0 };
        SimSnowflake {
            x,
            y,
            base_fall_speed,
            sway_freq: 1.05 + 1.25 * r_sway,
            sway_phase: r_spin * TAU,
            sway_amp: mix(10.0, 26.0, depth_k) * (0.75 + 0.55 * r_vb),
            spin_angle: r_arch * TAU,
            spin_vel: spin_dir * (0.45 + 0.95 * r_sway),
            tumble_phase: r_va * TAU,
            tumble_freq: 0.75 + 0.90 * r_vb,
            base_radius,
            depth_k,
            archetype,
            variant_a: r_va,
            variant_b: r_vb,
            can_land,
        }
    }
}

/// Retained per-screen physical snowflake & per-icon snowpile state stored in `ApplierSceneGraph`.
#[derive(Debug, Clone)]
pub struct SnowSimulationState {
    pub screens: HashMap<u32, ScreenSnowState>,
    pub piles: HashMap<(u32, u64), IconSnowPile>,
}

impl Default for SnowSimulationState {
    fn default() -> Self {
        Self::new()
    }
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
fn hash01(a: u32, b: u32) -> f32 {
    let h = hash_u(a.wrapping_mul(0x9e37_79b9) ^ hash_u(b.wrapping_mul(0x85eb_ca6b)));
    (h & 0x00ff_ffff) as f32 * (1.0 / 16_777_215.0)
}

#[inline]
fn snow_hash_2d(ix: i32, iy: i32, salt: u32) -> f32 {
    let ux = (ix as u32).wrapping_mul(0x9e37_79b9);
    let uy = (iy as u32).wrapping_mul(0x85eb_ca6b);
    let h = hash_u(ux ^ hash_u(uy.wrapping_add(salt.wrapping_mul(0xc2b2_ae35))));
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

/// Maps normalized `melt_setting` (`0.10..1.00`) to exponential melt time constant $\tau_{\text{melt}}$ in seconds.
#[inline]
pub fn melt_time_secs(melt_setting: f32) -> f32 {
    let t = ((melt_setting.clamp(0.10, 1.0) - 0.10) / 0.90).clamp(0.0, 1.0);
    1.6 + 44.4 * t.powf(1.45)
}

/// Target active snowflake count across `(w x h)` for `density` in `0.10..1.00`.
/// At `density = 0.10` (lightest setting), returns just `4..5` snowflakes on a standard phone screen;
/// at `density = 1.00` (heaviest setting), returns `~145` snowflakes.
#[inline]
pub fn target_flake_count(density: f32, w: f32, h: f32) -> usize {
    let d_norm = ((density.clamp(0.10, 1.0) - 0.10) / 0.90).clamp(0.0, 1.0);
    let area_scale = ((w.max(200.0) * h.max(200.0)) / (412.0 * 915.0)).clamp(0.55, 1.55);
    let raw = (3.6 + 138.0 * d_norm.powf(1.90)) * area_scale.powf(0.65);
    (raw.round() as usize).clamp(3, MAX_SIM_FLAKES)
}

impl SnowSimulationState {
    pub fn new() -> Self {
        Self {
            screens: HashMap::new(),
            piles: HashMap::new(),
        }
    }

    pub fn clear(&mut self) {
        self.screens.clear();
        self.piles.clear();
    }

    /// Convenience single-screen step wrapper (delegates to [`Self::step_screens`]).
    pub fn step(
        &mut self,
        dt_in: f32,
        viewport_w: f32,
        viewport_h: f32,
        params: &SnowflakeParams,
        active_shelves: &[SnowIconShelf],
        resident_seeds: &[u32],
    ) {
        let seed = resident_seeds
            .first()
            .copied()
            .or_else(|| active_shelves.first().map(|s| s.flock_seed))
            .unwrap_or(0);
        let input = SnowScreenInput {
            flock_seed: seed,
            overlay_rect: [0.0, 0.0, viewport_w, viewport_h],
            params: *params,
            active: true,
            can_feed_shared_chrome: true,
        };
        let mut seeds = resident_seeds.to_vec();
        if !seeds.contains(&seed) {
            seeds.push(seed);
        }
        self.step_screens(dt_in, &[input], active_shelves, &seeds);
    }

    /// Advances each active Home Screen's independent falling snowflakes (`screens[flock_seed]`),
    /// resolves physical icon top-edge landings + localized snow deposition on that screen's icons,
    /// pauses off-screen neighbors, and lazy-evicts screens unmounted `>= 2` pages away.
    pub fn step_screens(
        &mut self,
        dt_in: f32,
        screen_inputs: &[SnowScreenInput],
        active_shelves: &[SnowIconShelf],
        resident_seeds: &[u32],
    ) {
        if !resident_seeds.is_empty() {
            self.screens
                .retain(|seed, _| resident_seeds.contains(seed));
            self.piles
                .retain(|&(seed, _), _| resident_seeds.contains(&seed));
        }

        for input in screen_inputs {
            if input.params.render_mode == RENDER_MODE_CAPS_ONLY {
                continue;
            }
            let raw_w = input.overlay_rect[2].max(120.0);
            let raw_h = input.overlay_rect[3].max(120.0);
            let screen = self
                .screens
                .entry(input.flock_seed)
                .or_insert_with(|| ScreenSnowState::new(input.flock_seed));

            // Keep reference simulation dimensions stable during page ZoomOut/Stack scale transitions,
            // updating only on first init or genuine orientation/aspect resize.
            if screen.sim_w < 10.0
                || screen.sim_h < 10.0
                || ((raw_w / raw_h) - (screen.sim_w / screen.sim_h)).abs() > 0.12
            {
                screen.sim_w = raw_w;
                screen.sim_h = raw_h;
            }
            let w = screen.sim_w;
            let h = screen.sim_h;
            let target_n = target_flake_count(input.params.density, w, h);

            if !screen.initialized {
                screen.initialized = true;
                screen.flakes.reserve(target_n);
                for _ in 0..target_n {
                    let f = screen.spawn_flake(w, h, true);
                    screen.flakes.push(f);
                }
            } else if screen.flakes.len() > target_n {
                screen.flakes.truncate(target_n);
            } else {
                while screen.flakes.len() < target_n {
                    let f = screen.spawn_flake(w, h, false);
                    screen.flakes.push(f);
                }
            }

            if !input.active {
                continue;
            }

            let total_dt = dt_in.clamp(0.0, 35.0);
            if total_dt <= 1e-5 {
                continue;
            }

            let sub_steps = ((total_dt / 0.04).ceil() as usize).clamp(1, 900);
            let dt = total_dt / (sub_steps as f32);
            let sz = input.params.size_scale.clamp(0.50, 1.70);
            let wnd = input.params.wind.clamp(0.0, 1.0);
            let min_dim = w.min(h).max(260.0);
            let melt_tau = melt_time_secs(input.params.melt_setting).max(1.0);
            let melt_decay = (-dt / melt_tau).exp();
            let margin = 28.0;
            let wrap_span = w + 2.0 * margin;
            let ox = input.overlay_rect[0];
            let oy = input.overlay_rect[1];
            let sx = (raw_w / w).max(0.25);
            let sy = (raw_h / h).max(0.25);

            for _ in 0..sub_steps {
                screen.time_sec += dt;
                let t = screen.time_sec;

                // 1. Melt & gently slump snow piles belonging to this screen (plus Dock if centered)
                for shelf in active_shelves {
                    let owns_shelf = shelf.flock_seed == input.flock_seed
                        || (input.can_feed_shared_chrome && shelf.flock_seed >= 100);
                    if !owns_shelf {
                        continue;
                    }
                    if let Some(pile) = self.piles.get_mut(&(shelf.flock_seed, shelf.shelf_id)) {
                        let prev = pile.bins;
                        for k in 0..8 {
                            let left = if k > 0 { prev[k - 1] } else { prev[k] * 0.7 };
                            let right = if k < 7 { prev[k + 1] } else { prev[k] * 0.7 };
                            let avg_nb = 0.5 * (left + right);
                            let slumped = prev[k] + (avg_nb - prev[k]) * (0.38 * dt).min(0.18);
                            let melted = slumped * melt_decay;
                            pile.bins[k] = if melted < 0.03 { 0.0 } else { melted };
                        }
                    }
                }

                let wind_vx = wnd
                    * min_dim
                    * (0.145 + 0.055 * (t * 0.44).sin() + 0.035 * (t * 0.98 + 1.3).cos());

                // 2. Advance every falling snowflake on this screen and test icon top-edge landings
                for idx in 0..screen.flakes.len() {
                    let mut f = screen.flakes[idx];
                    let prev_y = f.y;
                    let r_eff = f.base_radius * sz;

                    let phase = f.sway_freq * t + f.sway_phase;
                    let sway_vx = f.sway_amp
                        * f.sway_freq
                        * (1.0 + 0.45 * wnd)
                        * (phase.cos() + 0.32 * (2.1 * phase + 0.9).cos());
                    let flutter_vy = 1.0 - 0.18 * (2.0 * phase).sin();

                    let vx = wind_vx * f.depth_k + sway_vx;
                    let vy = f.base_fall_speed * (0.84 + 0.24 * sz) * flutter_vy;

                    f.x += vx * dt;
                    f.y += vy * dt;
                    f.spin_angle += (f.spin_vel + 0.55 * wnd * f.spin_vel.signum()) * dt;

                    if f.x > w + margin {
                        f.x -= wrap_span;
                    } else if f.x < -margin {
                        f.x += wrap_span;
                    }

                    let mut landed = false;
                    if f.can_land && !active_shelves.is_empty() {
                        let hit_x = f.visual_x(t, wnd);
                        for shelf in active_shelves {
                            let matches_screen = shelf.flock_seed == input.flock_seed
                                || (input.can_feed_shared_chrome && shelf.flock_seed >= 100);
                            if !matches_screen {
                                continue;
                            }
                            let local_rect = [
                                (shelf.rect[0] - ox) / sx,
                                (shelf.rect[1] - oy) / sy,
                                shelf.rect[2] / sx,
                                shelf.rect[3] / sy,
                            ];
                            let rx = local_rect[0];
                            let rw = local_rect[2];
                            let rh = local_rect[3];
                            if rw < 16.0 || rh < 16.0 {
                                continue;
                            }
                            if hit_x < rx || hit_x > rx + rw {
                                continue;
                            }
                            let local_cr = shelf.corner_radius / sx;
                            let (shape_half_w, _) =
                                eval_shape_flame_spans(local_rect, local_cr, shelf.exponent_p);
                            let cx = rx + rw * 0.5;
                            let cap_half_w = (shape_half_w * 0.92).max(6.0);
                            let u = (hit_x - cx) / cap_half_w;
                            if u.abs() > 0.92 {
                                continue;
                            }

                            let clamped_x = hit_x.clamp(rx + 0.5, rx + rw - 0.5);
                            let y_roof = eval_shape_top_y(
                                clamped_x,
                                local_rect,
                                local_cr,
                                shelf.exponent_p,
                            );
                            let cur_snow_h = self
                                .piles
                                .get(&(shelf.flock_seed, shelf.shelf_id))
                                .map(|p| p.sample_height_at(u) / sy)
                                .unwrap_or(0.0);
                            let y_surface = y_roof - cur_snow_h * 0.75;

                            if prev_y <= y_surface + r_eff * 0.75
                                && f.y + r_eff * 0.40 >= y_surface
                            {
                                let max_cap_px =
                                    (shelf.rect[2].min(shelf.rect[3]) * 0.30).clamp(10.0, 34.0);
                                let pile = self
                                    .piles
                                    .entry((shelf.flock_seed, shelf.shelf_id))
                                    .or_default();
                                deposit_landed_flake(
                                    &mut pile.bins,
                                    u,
                                    r_eff * sy,
                                    cap_half_w * sx,
                                    max_cap_px,
                                );
                                landed = true;
                                break;
                            }
                        }
                    }

                    if landed || f.y > h + r_eff * 2.0 + 16.0 {
                        screen.flakes[idx] = screen.spawn_flake(w, h, false);
                    } else {
                        screen.flakes[idx] = f;
                    }
                }
            }
        }
    }

    /// Emits falling snowflake quads for single-screen `flock_seed == 0`.
    #[allow(clippy::too_many_arguments)]
    pub fn emit_falling_flake_quads(
        &self,
        overlay_rect: [f32; 4],
        clip_rect: [f32; 4],
        size_scale: f32,
        wind: f32,
        eff_alpha: f32,
        rot_y: f32,
        rot_z: f32,
        out: &mut Vec<SdfPrimitiveInstance>,
    ) {
        self.emit_falling_flake_quads_for_seed(
            0,
            overlay_rect,
            clip_rect,
            size_scale,
            wind,
            eff_alpha,
            rot_y,
            rot_z,
            out,
        );
    }

    /// Emits one tight bounding quad `SdfPrimitiveInstance` (`sub_kind = 10.0`) per falling snowflake
    /// belonging to `flock_seed`, anchored & transformed with `overlay_rect`, `rot_y`, and `rot_z`
    /// so snowflakes stay pinned to their Home Screen during 2D/3D page transitions.
    #[allow(clippy::too_many_arguments)]
    pub fn emit_falling_flake_quads_for_seed(
        &self,
        flock_seed: u32,
        overlay_rect: [f32; 4],
        clip_rect: [f32; 4],
        size_scale: f32,
        wind: f32,
        eff_alpha: f32,
        rot_y: f32,
        rot_z: f32,
        out: &mut Vec<SdfPrimitiveInstance>,
    ) {
        let Some(screen) = self.screens.get(&flock_seed) else {
            return;
        };
        if eff_alpha <= 0.004 || screen.flakes.is_empty() {
            return;
        }
        let sz = size_scale.clamp(0.50, 1.70);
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
            ShaderMaterialId::GlobalSnowflakes,
            BorderShaderEffect::None,
            rot_y,
            rot_z,
        );
        let has_3d_or_wheel = rot_y.abs() >= 0.0005 || rot_z.abs() >= 0.0005;

        for f in &screen.flakes {
            let r_flake = (f.base_radius * sz * scale_avg).clamp(1.8, 22.0);
            let bound = r_flake * 1.18 + 1.5;
            let fx = ox + f.visual_x(screen.time_sec, wind) * sx;
            let fy = oy + f.y * sy;
            if !has_3d_or_wheel
                && (fx + bound < clip_rect[0]
                    || fx - bound > clip_rect[0] + clip_rect[2]
                    || fy + bound < clip_rect[1]
                    || fy - bound > clip_rect[1] + clip_rect[3])
            {
                continue;
            }

            let sway_rock =
                0.34 * (f.sway_freq * screen.time_sec + f.sway_phase).cos() * (1.0 + 0.3 * wind);
            let theta = f.spin_angle + sway_rock;
            let tumble =
                0.58 + 0.42 * (screen.time_sec * f.tumble_freq + f.tumble_phase).cos().abs();
            let detail = if f.depth_k >= 0.72 {
                1.0
            } else if f.depth_k >= 0.48 {
                0.70
            } else {
                0.15
            };
            let alpha = (mix(0.46, 0.94, (f.depth_k - 0.34) / 0.66) * eff_alpha).clamp(0.0, 0.96);
            let glint = 0.90 + 0.10 * tumble;

            out.push(SdfPrimitiveInstance {
                rect: [fx - bound, fy - bound, bound * 2.0, bound * 2.0],
                corner_radii: [fx, fy, r_flake, theta],
                clip_rect,
                fill_color_start: [tumble, detail, 0.0, alpha],
                fill_color_end: [
                    f.archetype as f32,
                    f.variant_a,
                    f.variant_b,
                    SUB_KIND_FLAKE_QUAD,
                ],
                border_color: [f.depth_k, glint, 0.0, 0.0],
                shadow_color: [0.0; 4],
                params: [0.0, 0.0, 2.0, packed_mat],
            });
        }
    }

    /// Emits one tight bounding quad `SdfPrimitiveInstance` (`sub_kind = 11.0`) per icon/folder
    /// that currently has landed snow (`max_height_px > 0.12`).
    #[allow(clippy::too_many_arguments)]
    pub fn emit_icon_cap_quads(
        &self,
        shelves: &[SnowIconShelf],
        clip_rect: [f32; 4],
        eff_alpha: f32,
        rot_y: f32,
        rot_z: f32,
        out: &mut Vec<SdfPrimitiveInstance>,
    ) {
        if eff_alpha <= 0.004 || shelves.is_empty() {
            return;
        }
        let packed_mat = pack_material_border_and_rot(
            ShaderMaterialId::GlobalSnowflakes,
            BorderShaderEffect::None,
            rot_y,
            rot_z,
        );

        for shelf in shelves.iter().take(MAX_ICON_CAPS) {
            let Some(pile) = self.piles.get(&(shelf.flock_seed, shelf.shelf_id)) else {
                continue;
            };
            let max_h = pile.max_height_px();
            if max_h <= 0.12 {
                continue;
            }
            let r = shelf.rect;
            let (shape_half_w, _) =
                eval_shape_flame_spans(r, shelf.corner_radius, shelf.exponent_p);
            let cap_half_w = (shape_half_w * 0.92).max(6.0);
            let cx = r[0] + r[2] * 0.5;
            let x_max = r[0] + r[2] - 0.5;
            let y0 = eval_shape_top_y(cx, r, shelf.corner_radius, shelf.exponent_p);
            let y_mid = eval_shape_top_y(
                (cx + cap_half_w * 0.50).min(x_max),
                r,
                shelf.corner_radius,
                shelf.exponent_p,
            );
            let y_end = eval_shape_top_y(
                (cx + cap_half_w * 0.98).min(x_max),
                r,
                shelf.corner_radius,
                shelf.exponent_p,
            );
            let top_pad = max_h + 4.0;
            let quad_rect = [
                r[0] - 3.0,
                r[1] - top_pad,
                r[2] + 6.0,
                top_pad + r[3] * 0.50,
            ];

            out.push(SdfPrimitiveInstance {
                rect: quad_rect,
                corner_radii: [cx, y0, y_mid - y0, y_end - y0],
                clip_rect,
                fill_color_start: [
                    shelf.corner_radius,
                    shelf.exponent_p,
                    cap_half_w,
                    eff_alpha,
                ],
                fill_color_end: [shelf.seed as f32, 0.0, 0.0, SUB_KIND_CAP_QUAD],
                border_color: [pile.bins[0], pile.bins[1], pile.bins[2], pile.bins[3]],
                shadow_color: [pile.bins[4], pile.bins[5], pile.bins[6], pile.bins[7]],
                params: [0.0, 0.0, 2.0, packed_mat],
            });
        }
    }
}

/// Deposits a localized Gaussian mound of snow from a single landed snowflake of radius `r_eff`
/// at normalized icon station `u_hit in [-1, 1]`.
pub fn deposit_landed_flake(
    bins: &mut [f32; 8],
    u_hit: f32,
    r_eff: f32,
    cap_half_w: f32,
    max_cap_px: f32,
) {
    let sigma = (r_eff * 1.35 / cap_half_w.max(12.0)).clamp(0.18, 0.44);
    let peak_gain = (0.40 * r_eff).clamp(1.25, 4.20);
    for (k, bin) in bins.iter_mut().enumerate() {
        let u_k = -1.0 + (k as f32) * (2.0 / 7.0);
        let du = (u_k - u_hit) / sigma;
        let weight = (-du * du).exp();
        let compaction = (1.0 - *bin / max_cap_px.max(4.0)).clamp(0.05, 1.0);
        *bin = (*bin + peak_gain * weight * compaction).min(max_cap_px);
    }
}

/// Reconstructs smooth snow thickness (in pixels) at `u in [-1, 1]` from the 8 heightfield bins,
/// tapering smoothly to `0` at the outer icon shoulders `u = +-1`.
#[inline]
pub fn eval_8bin_snow_height(u: f32, bins: &[f32; 8]) -> f32 {
    if u.abs() >= 1.0 {
        return 0.0;
    }
    let t_grid = ((u * 0.5 + 0.5) * 7.0).clamp(0.0, 7.0);
    let i0 = (t_grid.floor() as usize).min(6);
    let frac = t_grid - i0 as f32;
    let s = frac * frac * (3.0 - 2.0 * frac);

    let b_m1 = if i0 > 0 { bins[i0 - 1] } else { bins[0] * 0.5 };
    let b_0 = bins[i0];
    let b_1 = bins[i0 + 1];
    let b_2 = if i0 + 2 < 8 {
        bins[i0 + 2]
    } else {
        bins[7] * 0.5
    };

    // Smooth Catmull-Rom / Hermite blend clamped non-negative
    let lin = mix(b_0, b_1, s);
    let curv = -0.12 * frac * (1.0 - frac) * ((b_m1 - b_0) + (b_2 - b_1));
    let raw_h = (lin + curv).max(0.0);
    let arch = (1.0 - (u * u).min(1.0)).max(0.0).powf(0.82);
    raw_h * arch
}

#[inline]
fn branch_dist(px: f32, py: f32, root: f32, len: f32, thickness: f32) -> f32 {
    let u = px - root;
    let t = (u * 0.5 + py * 0.866_025_4).clamp(0.0, len);
    let bx = u - 0.5 * t;
    let by = py - 0.866_025_4 * t;
    (bx * bx + by * by).sqrt() - thickness
}

/// Evaluates all 8 snow crystal morphologies (`archetype 0..=7`) in rotated/tumbled local
/// coordinates `(qx_in, qy_in)` for crystal radius `r_flake`.
pub fn snow_crystal_coverage(
    qx_in: f32,
    qy_in: f32,
    r_flake: f32,
    detail: f32,
    archetype: u32,
    var_a: f32,
    var_b: f32,
) -> f32 {
    let inv_r = 1.0 / r_flake.max(1.0);
    let rx = qx_in * inv_r;
    let ry = qy_in * inv_r;
    let rad = (rx * rx + ry * ry).sqrt();
    if rad > 1.08 {
        return 0.0;
    }

    let aa = (1.15 / r_flake.max(1.5)).clamp(0.04, 0.38);

    // Distant feathered snow powder
    if detail < 0.25 {
        let k = (1.0 - (rad / 0.92).min(1.0)).max(0.0);
        return (k * k * 0.84).clamp(0.0, 1.0);
    }

    let arch = archetype % 8;

    // Archetype 7: Fluffy multi-lobed rimed graupel / aggregate snow clump (asymmetric soft lobes!)
    if arch == 7 {
        let ang = ry.atan2(rx);
        let lobes = 0.70
            + 0.12 * (3.0 * ang + var_a * TAU).sin()
            + 0.09 * (5.0 * ang - var_b * TAU).cos()
            + 0.06 * (8.0 * ang + 1.2).sin();
        let core = 1.0 - smoothstep(lobes - aa * 1.5, lobes + aa * 0.9, rad);
        let inner_tex = 0.82 + 0.18 * (6.0 * rx + 5.0 * ry).cos();
        return (core * inner_tex).clamp(0.0, 1.0);
    }

    // Fold into the 30-degree [0, pi/6] primary D6 hexagonal sector
    let mut px = rx.abs();
    let mut py = ry.abs();
    let d60 = -0.866_025_4 * px + 0.5 * py;
    if d60 > 0.0 {
        px -= 2.0 * (-0.866_025_4) * d60;
        py -= 2.0 * 0.5 * d60;
    }
    py = py.abs();
    let d30 = -0.5 * px + 0.866_025_4 * py;
    if d30 > 0.0 {
        px -= 2.0 * (-0.5) * d30;
        py -= 2.0 * 0.866_025_4 * d30;
    }
    py = py.abs();

    // `s30` is exact regular hexagon apothem coordinate; `p30` is perpendicular distance to 30-deg secondary ray!
    let s30 = 0.866_025_4 * px + 0.5 * py;
    let p30 = (-0.5 * px + 0.866_025_4 * py).abs();

    let mut interior_plate_fill = 0.0_f32;
    let dist = match arch {
        0 => {
            // 0. Lush 3-tier fernlike stellar dendrite
            let arm_w = mix(0.078, 0.032, (px / 0.96).clamp(0.0, 1.0));
            let dx_a = (px - px.clamp(0.0, 0.95)).abs();
            let dy_a = (py - arm_w).max(0.0);
            let mut d = (dx_a * dx_a + dy_a * dy_a).sqrt();
            d = d.min(s30 - (0.13 + 0.05 * var_a));
            d = d.min(branch_dist(px, py, 0.24 + 0.04 * var_a, 0.26 + 0.10 * var_b, 0.038));
            d = d.min(branch_dist(px, py, 0.48 + 0.04 * var_b, 0.33 + 0.09 * var_a, 0.040));
            d = d.min(branch_dist(px, py, 0.70 + 0.04 * var_a, 0.19 + 0.06 * var_b, 0.032));
            d
        }
        1 => {
            // 1. Ribbed concentric hexagonal ice plate
            let hex_r = 0.58 + 0.16 * var_a;
            let d_hex = s30 - hex_r;
            if d_hex < aa {
                let plate_cov = 1.0 - smoothstep(-aa * 0.4, aa, d_hex);
                interior_plate_fill = plate_cov * (0.68 + 0.18 * var_b);
            }
            let d_outer_rim = (d_hex.abs()) - 0.048;
            let d_inner_ring = ((s30 - hex_r * (0.46 + 0.12 * var_b)).abs()) - 0.034;
            let corner_len = (hex_r / 0.866_025_4 + 0.12 * var_b).min(0.94);
            let dx_r = (px - px.clamp(0.0, corner_len)).abs();
            let dy_r = (py - 0.036).max(0.0);
            let d_rib = (dx_r * dx_r + dy_r * dy_r).sqrt();
            d_outer_rim.min(d_inner_ring).min(d_rib)
        }
        2 => {
            // 2. Broad diamond-petal sectored star with hollow hexagonal center
            let arm_len = 0.90 + 0.06 * var_a;
            let t_arm = (px / arm_len).clamp(0.0, 1.0);
            let swell = (t_arm * PI).sin();
            let petal_w = 0.032 + (0.14 + 0.07 * var_b) * swell;
            let dx_p = (px - px.clamp(0.14, arm_len)).abs();
            let dy_p = (py - petal_w).max(0.0);
            let d_petal = (dx_p * dx_p + dy_p * dy_p).sqrt();
            let d_ring = ((s30 - 0.18).abs()) - 0.042;
            d_petal.min(d_ring)
        }
        3 => {
            // 3. Capped / T-plate hexagonal column star
            let stalk_len = 0.76 + 0.10 * var_a;
            let dx_s = (px - px.clamp(0.0, stalk_len)).abs();
            let dy_s = (py - 0.040).max(0.0);
            let mut d = (dx_s * dx_s + dy_s * dy_s).sqrt();
            d = d.min(s30 - (0.16 + 0.06 * var_b));
            // Broad T-bar end-cap near tip of each arm
            let cap_x = (px - (stalk_len - 0.04)).abs() - 0.055;
            let cap_y = py - (0.19 + 0.08 * var_b);
            let d_cap = cap_x.max(cap_y);
            d.min(d_cap)
        }
        4 => {
            // 4. 12-branched double star (primary 6 arms + rotated 30-deg secondary 6 arms!)
            let dx_1 = (px - px.clamp(0.0, 0.94)).abs();
            let dy_1 = (py - 0.044).max(0.0);
            let mut d = (dx_1 * dx_1 + dy_1 * dy_1).sqrt();
            d = d.min(branch_dist(px, py, 0.54 + 0.06 * var_a, 0.24, 0.034));

            let sec_len = 0.64 + 0.16 * var_b;
            let dx_2 = (s30 - s30.clamp(0.0, sec_len)).abs();
            let dy_2 = (p30 - 0.038).max(0.0);
            let d_sec = (dx_2 * dx_2 + dy_2 * dy_2).sqrt();
            d.min(d_sec).min(s30 - 0.16)
        }
        5 => {
            // 5. Hollow-center split-fork swallowtail crystal
            let ring_r = 0.20 + 0.05 * var_a;
            let d_ring = ((s30 - ring_r).abs()) - 0.044;
            let fork_root = 0.64 + 0.08 * var_b;
            let dx_s = (px - px.clamp(ring_r, fork_root + 0.04)).abs();
            let dy_s = (py - 0.044).max(0.0);
            let d_stalk = (dx_s * dx_s + dy_s * dy_s).sqrt();
            let d_fork = branch_dist(px, py, fork_root, 0.26, 0.038);
            d_ring.min(d_stalk).min(d_fork)
        }
        _ => {
            // 6. Delicate minimalist fine 6-ray needle asterisk
            let needle_len = 0.78 + 0.12 * var_a;
            let needle_w = mix(0.034, 0.014, (px / needle_len).clamp(0.0, 1.0));
            let dx_n = (px - px.clamp(0.0, needle_len)).abs();
            let dy_n = (py - needle_w).max(0.0);
            (dx_n * dx_n + dy_n * dy_n).sqrt()
        }
    };

    let crystal = (1.0 - smoothstep(-aa * 0.35, aa, dist)).max(interior_plate_fill);
    let frosty_glow = (1.0 - smoothstep(0.0, 0.22, dist.max(0.0))) * 0.14;
    (crystal + frosty_glow * (1.0 - crystal)).clamp(0.0, 1.0)
}

/// CPU reference evaluator for a single `GlobalSnowflakes` (`mat == 24`) quad instance
/// (`SUB_KIND_FLAKE_QUAD` or `SUB_KIND_CAP_QUAD`), returning straight-alpha `[r, g, b, a]`.
pub fn evaluate_snowflake_instance_pixel(px: f32, py: f32, inst: &SdfPrimitiveInstance) -> [f32; 4] {
    let sub_kind = inst.fill_color_end[3];
    if (sub_kind - SUB_KIND_FLAKE_QUAD).abs() < 0.25 {
        let cx = inst.corner_radii[0];
        let cy = inst.corner_radii[1];
        let r_flake = inst.corner_radii[2].max(1.2);
        let theta = inst.corner_radii[3];
        let tumble = inst.fill_color_start[0].max(0.42);
        let detail = inst.fill_color_start[1];
        let base_alpha = inst.fill_color_start[3].clamp(0.0, 1.0);
        let archetype = inst.fill_color_end[0].round().max(0.0) as u32;
        let var_a = inst.fill_color_end[1];
        let var_b = inst.fill_color_end[2];
        let glint = inst.border_color[1].clamp(0.75, 1.15);

        let ddx = px - cx;
        let ddy = py - cy;
        let bound = r_flake * 1.15;
        if ddx * ddx + ddy * ddy > bound * bound {
            return [0.0; 4];
        }
        let ct = theta.cos();
        let st = theta.sin();
        let qx = ct * ddx - st * ddy;
        let qy = (st * ddx + ct * ddy) / tumble;

        let cov = snow_crystal_coverage(qx, qy, r_flake, detail, archetype, var_a, var_b);
        let out_a = (cov * base_alpha).clamp(0.0, 0.96);
        if out_a <= 0.002 {
            return [0.0; 4];
        }
        return [
            (0.93 * glint + 0.07).clamp(0.0, 1.0),
            (0.97 * glint + 0.03).clamp(0.0, 1.0),
            1.0,
            out_a,
        ];
    }

    if (sub_kind - SUB_KIND_CAP_QUAD).abs() < 0.25 {
        let cx = inst.corner_radii[0];
        let y0 = inst.corner_radii[1];
        let dy_mid = inst.corner_radii[2];
        let dy_end = inst.corner_radii[3];
        let cap_half_w = inst.fill_color_start[2].max(6.0);
        let eff_alpha = inst.fill_color_start[3].clamp(0.0, 1.0);
        let seed = inst.fill_color_end[0].round().max(0.0) as u32;
        let bins = [
            inst.border_color[0],
            inst.border_color[1],
            inst.border_color[2],
            inst.border_color[3],
            inst.shadow_color[0],
            inst.shadow_color[1],
            inst.shadow_color[2],
            inst.shadow_color[3],
        ];

        let u = (px - cx) / cap_half_w;
        if u.abs() >= 1.0 {
            return [0.0; 4];
        }
        let snow_h = eval_8bin_snow_height(u, &bins);
        if snow_h <= 0.14 {
            return [0.0; 4];
        }

        let au = u.abs();
        let a_quad = 2.0 * dy_end - 4.0 * dy_mid;
        let b_quad = 4.0 * dy_mid - dy_end;
        let y_roof = y0 + au * (b_quad + au * a_quad);
        let arch = (1.0 - (u * u).min(1.0)).max(0.0).powf(0.82);
        let lip_down = (snow_h * 0.34).min(3.4) * arch;
        let y_top = y_roof - snow_h;
        let y_bot = y_roof + lip_down;
        if py < y_top - 1.6 || py > y_bot + 2.8 {
            return [0.0; 4];
        }

        let mut out_r = 0.0_f32;
        let mut out_g = 0.0_f32;
        let mut out_b = 0.0_f32;
        let mut out_a = 0.0_f32;

        if py > y_bot - 0.5 && py < y_bot + 2.6 {
            let sh_t = 1.0 - smoothstep(y_bot - 0.4, y_bot + 2.5, py);
            let sh_a = (sh_t * 0.22 * (snow_h / 6.0).min(1.0)).clamp(0.0, 0.22);
            out_r = 0.06 * sh_a;
            out_g = 0.12 * sh_a;
            out_b = 0.22 * sh_a;
            out_a = sh_a;
        }

        let cap_cov = (smoothstep(y_top - 1.15, y_top + 0.95, py)
            * (1.0 - smoothstep(y_bot - 0.95, y_bot + 1.05, py)))
        .clamp(0.0, 1.0);
        if cap_cov > 0.002 {
            let v = ((py - y_top) / (y_bot - y_top).max(1.0)).clamp(0.0, 1.0);
            let vp = v.powf(1.35);
            let sparkle = snow_hash_2d((px * 0.75) as i32, (py * 0.75) as i32, seed + 211);
            let glint = if sparkle > 0.86 { 0.06 } else { 0.0 };
            let cr = (mix(0.98, 0.76, vp) + glint).clamp(0.0, 1.0);
            let cg = (mix(0.995, 0.87, vp) + glint).clamp(0.0, 1.0);
            let cb = (mix(1.00, 0.97, vp) + glint).clamp(0.0, 1.0);
            let ca = (cap_cov * 0.94 * (snow_h / 1.6).min(1.0)).clamp(0.0, 0.96);

            out_r = cr * ca + out_r * (1.0 - ca);
            out_g = cg * ca + out_g * (1.0 - ca);
            out_b = cb * ca + out_b * (1.0 - ca);
            out_a = ca + out_a * (1.0 - ca);
        }

        if out_a <= 0.002 {
            return [0.0; 4];
        }
        return [
            (out_r / out_a).clamp(0.0, 1.0),
            (out_g / out_a).clamp(0.0, 1.0),
            (out_b / out_a).clamp(0.0, 1.0),
            (out_a * eff_alpha).clamp(0.0, 1.0),
        ];
    }

    [0.0; 4]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lightest_density_spawns_just_a_few_flakes_while_heaviest_stays_lush() {
        let lightest = target_flake_count(0.10, 412.0, 915.0);
        let mid = target_flake_count(0.55, 412.0, 915.0);
        let heaviest = target_flake_count(1.00, 412.0, 915.0);
        assert!(
            (3..=6).contains(&lightest),
            "lightest 10% density should be just a few flakes (3..6), got {lightest}"
        );
        assert!(mid > lightest * 5 && mid < heaviest);
        assert!(
            (125..=165).contains(&heaviest),
            "heaviest 100% density should stay around ~140 flakes, got {heaviest}"
        );
    }

    #[test]
    fn all_eight_snowflake_crystal_archetypes_produce_distinct_shapes() {
        let mut signatures = Vec::new();
        for arch in 0..8_u32 {
            let mut sum = 0.0_f32;
            let mut weighted_r = 0.0_f32;
            for iy in -12..=12 {
                for ix in -12..=12 {
                    let c = snow_crystal_coverage(ix as f32, iy as f32, 12.0, 1.0, arch, 0.4, 0.6);
                    sum += c;
                    let r = ((ix * ix + iy * iy) as f32).sqrt();
                    weighted_r += c * r;
                }
            }
            assert!(sum > 15.0, "archetype {arch} must render visible crystal pixels");
            signatures.push((sum, weighted_r / sum));
        }
        // Verify diversity across archetypes (e.g. hex plate vs fine needle asterisk vs graupel clump)
        let min_area = signatures.iter().map(|s| s.0).fold(f32::INFINITY, f32::min);
        let max_area = signatures.iter().map(|s| s.0).fold(0.0_f32, f32::max);
        assert!(
            max_area > min_area * 2.2,
            "crystal morphologies must vary strongly in fill & silhouette ({min_area} .. {max_area})"
        );
    }

    #[test]
    fn snow_only_builds_when_flakes_actually_land_and_passing_flakes_build_nothing() {
        let shelf = SnowIconShelf {
            flock_seed: 1,
            shelf_id: 42,
            rect: [140.0, 260.0, 80.0, 80.0],
            corner_radius: 20.0,
            exponent_p: 3.8,
            seed: 7,
        };
        let params = SnowflakeParams {
            melt_setting: 0.90,
            density: 0.10,
            wind: 0.0,
            size_scale: 1.0,
            render_mode: RENDER_MODE_FULL,
        };

        // 1. Passing flake (`can_land = false`) drifts straight through the icon -> ZERO snow build-up!
        let mut sim = SnowSimulationState::new();
        let mut screen = ScreenSnowState::new(1);
        screen.initialized = true;
        screen.sim_w = 360.0;
        screen.sim_h = 640.0;
        screen.flakes.push(SimSnowflake {
            x: 165.0, // right over left-center of the icon [140..220]
            y: 245.0, // 15px above the icon top edge (y = 260)
            base_fall_speed: 50.0,
            sway_freq: 0.0,
            sway_phase: 0.0,
            sway_amp: 0.0,
            spin_angle: 0.0,
            spin_vel: 0.5,
            tumble_phase: 0.0,
            tumble_freq: 0.8,
            base_radius: 8.0,
            depth_k: 0.95,
            archetype: 0,
            variant_a: 0.5,
            variant_b: 0.5,
            can_land: false,
        });
        while screen.flakes.len() < target_flake_count(params.density, 360.0, 640.0) {
            let mut f = screen.flakes[0];
            f.x = 20.0;
            screen.flakes.push(f);
        }
        sim.screens.insert(1, screen);
        sim.step(0.60, 360.0, 640.0, &params, &[shelf], &[1]);
        assert!(
            sim.screens[&1].flakes[0].y > 270.0,
            "passing flake must continue falling past the icon top (y={})",
            sim.screens[&1].flakes[0].y
        );
        let passing_snow = sim
            .piles
            .get(&(1, 42))
            .map(|p| p.max_height_px())
            .unwrap_or(0.0);
        assert_eq!(
            passing_snow, 0.0,
            "passing flakes must deposit zero snow on the icon"
        );

        // 2. Landing flake (`can_land = true`) hits the left side of the icon (x = 160 -> u < 0):
        //    stops/recycles on contact AND builds a localized snow mound on the left while right side stays bare!
        {
            let s1 = sim.screens.get_mut(&1).unwrap();
            s1.flakes[0].x = 158.0;
            s1.flakes[0].y = 248.0;
            s1.flakes[0].can_land = true;
        }
        sim.step(0.45, 360.0, 640.0, &params, &[shelf], &[1]);

        let pile = sim
            .piles
            .get(&(1, 42))
            .expect("landed flake must create a snow pile on the hit icon");
        let left_h = pile.bins[1].max(pile.bins[2]);
        let far_right_h = pile.bins[7];
        assert!(
            left_h > 1.5,
            "landed flake must build visible snow height where it landed (left_h={left_h})"
        );
        assert!(
            left_h > far_right_h * 5.0,
            "snow build-up must be localized around the landed flake (left={left_h} vs right={far_right_h})"
        );
        assert!(
            sim.screens[&1].flakes[0].y < 240.0,
            "landed flake must stop at the icon and respawn at the top, got y={}",
            sim.screens[&1].flakes[0].y
        );
    }

    #[test]
    fn per_screen_snowflakes_stay_pinned_pause_offscreen_and_evict() {
        let params = SnowflakeParams {
            melt_setting: 0.70,
            density: 0.35,
            wind: 0.25,
            size_scale: 1.0,
            render_mode: RENDER_MODE_FULL,
        };
        let mut sim = SnowSimulationState::new();
        let page1 = SnowScreenInput {
            flock_seed: 1,
            overlay_rect: [0.0, 0.0, 540.0, 1160.0],
            params,
            active: true,
            can_feed_shared_chrome: true,
        };
        let page2_paused = SnowScreenInput {
            flock_seed: 2,
            overlay_rect: [540.0, 0.0, 540.0, 1160.0],
            params,
            active: false,
            can_feed_shared_chrome: false,
        };
        sim.step_screens(0.50, &[page1, page2_paused], &[], &[1, 2]);
        let p1_y0 = sim.screens[&1].flakes[0].y;
        let p2_y0 = sim.screens[&2].flakes[0].y;
        assert_ne!(
            sim.screens[&1].flakes[0].x,
            sim.screens[&2].flakes[0].x,
            "distinct home screens must have independent snowflake populations"
        );

        // Step again with page 1 active and page 2 paused: page 1 advances, page 2 stays frozen!
        sim.step_screens(0.50, &[page1, page2_paused], &[], &[1, 2]);
        assert_ne!(sim.screens[&1].flakes[0].y, p1_y0);
        assert_eq!(
            sim.screens[&2].flakes[0].y, p2_y0,
            "paused off-screen neighbor snowflakes must stay frozen in place"
        );

        // Emitting quads while Page 1 slides to x = -220 shifts all Page 1 flake quads by -220
        let mut quads_centered = Vec::new();
        let mut quads_shifted = Vec::new();
        sim.emit_falling_flake_quads_for_seed(
            1,
            [0.0, 0.0, 540.0, 1160.0],
            [-1000.0, -1000.0, 3000.0, 3000.0],
            1.0,
            0.25,
            1.0,
            0.0,
            0.0,
            &mut quads_centered,
        );
        sim.emit_falling_flake_quads_for_seed(
            1,
            [-220.0, 0.0, 540.0, 1160.0],
            [-1000.0, -1000.0, 3000.0, 3000.0],
            1.0,
            0.25,
            1.0,
            0.0,
            0.0,
            &mut quads_shifted,
        );
        assert!(!quads_centered.is_empty());
        assert_eq!(quads_centered.len(), quads_shifted.len());
        assert!(
            ((quads_shifted[0].corner_radii[0] - quads_centered[0].corner_radii[0]) + 220.0).abs()
                < 1e-3,
            "snowflakes must translate 1:1 with their pinned screen"
        );

        // Moving >= 2 screens away (resident_seeds = &[3, 4]) evicts screen 1 and screen 2
        let page4 = SnowScreenInput {
            flock_seed: 4,
            overlay_rect: [0.0, 0.0, 540.0, 1160.0],
            params,
            active: true,
            can_feed_shared_chrome: true,
        };
        sim.step_screens(0.25, &[page4], &[], &[3, 4]);
        assert!(!sim.screens.contains_key(&1));
        assert!(!sim.screens.contains_key(&2));
        assert!(sim.screens.contains_key(&4));
    }
}
