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

//! Stateful windowpane hoarfrost fern simulation & loop-free analytical pinnate crystal evaluator
//! for `GlobalFrost` (`mat == 27`) in `shaders/sdf_uber.frag`.
//!
//! Features:
//! - **Feathery dendritic frost ferns (plumes)**: gently curving central rachis stems with
//!   herringbone secondary pinnae, serrated tertiary frost needles, and sparkling micro-granular
//!   rime beds near cluster roots and spine overlaps.
//! - **Edge creeping & rosette bouquets**: ferns nucleate preferentially along screen borders and
//!   corners (~62%, growing inward across the glass) plus 2-3 frond radiating crystal rosettes
//!   across the interior windowpane (~38%).
//! - **Slow progressive growth & melting**: each frond slowly crystallizes outward from root to tip
//!   (while side pinnae unfurl behind the advancing tip), holds briefly, and then slowly sublimates
//!   and fades out (`melt_t: 0.0 -> 1.0`) at user-controlled growth and melting rates before
//!   re-nucleating at a fresh site.
//! - **Always translucent**: defaults to crisp white / cool silver-grey faceted ice crystals that
//!   remain subtle at default settings, lush and unmistakable at maximum settings, and strictly
//!   translucent (`alpha <= MAX_FROST_ALPHA`) at all settings.
//! - **Per-screen pinning**: maintains independent per-page `ScreenFrostState` keyed by
//!   `flock_seed` so each Home Screen's frost turns in 3D with its screen, pauses off-screen, and
//!   lazy-evicts when `>= 2` screens away.

use std::collections::HashMap;

use crate::{
    color_cycling_spectrum, pack_material_border_and_rot, BorderShaderEffect, SdfPrimitiveInstance,
    ShaderMaterialId,
};

/// Magic marker stored in `shadow_color.w` of each tight frost fern quad instance.
pub const FROST_QUAD_MAGIC: f32 = 27.0;
/// Hard upper ceiling on frost crystal pixel alpha so frost is **always translucent**.
pub const MAX_FROST_ALPHA: f32 = 0.84;
/// Default frost translucency (`0.15..=0.90`, where higher = more see-through / airy).
pub const DEFAULT_FROST_TRANSLUCENCY: f32 = 0.62;

const TAU: f32 = std::f32::consts::TAU;

/// Parameters for `GlobalFrost` (`mat == 27`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrostParams {
    /// Frost coverage & crystal facet intensity (`0.15..=1.00`, default `0.38` subtle).
    pub intensity: f32,
    /// Rate of frost fern growth (`0.10..=1.00`, default `0.35` slow creeping crystallization).
    pub growth_rate: f32,
    /// Rate of frost melting / sublimation (`0.00..=1.00`, default `0.35` slow fade-out).
    pub melt_rate: f32,
    /// Crystal translucency (`0.15..=0.90`, default `0.62`; higher = more see-through, always `< 1.0`).
    pub translucency: f32,
    /// Fern plume size multiplier (`0.50..=1.70`, default `1.00`).
    pub size_scale: f32,
    /// Lit crystal ridge colour RGB (default silver-white `[0.95, 0.965, 0.985]`).
    pub primary_rgb: [f32; 3],
    /// Shaded refractive ice-facet colour RGB (default cool frost-grey `[0.50, 0.54, 0.59]`).
    pub secondary_rgb: [f32; 3],
    /// When `true`, tints each frost bouquet with a subtle prismatic winter-ice spectrum shift.
    pub rainbow_cycle: bool,
}

impl Default for FrostParams {
    fn default() -> Self {
        Self {
            intensity: 0.38,
            growth_rate: 0.35,
            melt_rate: 0.35,
            translucency: DEFAULT_FROST_TRANSLUCENCY,
            size_scale: 1.00,
            primary_rgb: [0.97, 0.98, 1.00],
            secondary_rgb: [0.34, 0.37, 0.42],
            rainbow_cycle: false,
        }
    }
}

/// Per-screen mounted frost overlay descriptor passed to [`FrostSimulationState::step_screens`].
#[derive(Debug, Clone, Copy)]
pub struct FrostScreenInput {
    pub flock_seed: u32,
    pub overlay_rect: [f32; 4],
    pub params: FrostParams,
    pub active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FernLifecyclePhase {
    Waiting,
    Growing,
    Holding,
    Melting,
}

/// Retained simulation record for a single curving pinnate frost fern plume.
#[derive(Debug, Clone, Copy)]
pub struct SimFrostFern {
    /// Root position `(x, y)` in screen/page coordinates relative to `overlay_rect.xy`.
    pub root_rel: [f32; 2],
    /// Unit growth direction `(cos(theta), sin(theta))`.
    pub dir: [f32; 2],
    /// Normalized length factor (`0.78..1.32`) multiplied by viewport reference scale & `size_scale`.
    pub len_factor: f32,
    /// Half-width ratio relative to `len_px` (`0.32..0.47`).
    pub width_ratio: f32,
    /// Graceful spine curvature (`-0.27..+0.27`).
    pub bend: f32,
    /// Number of secondary herringbone pinna pairs along the spine (`13.0..21.0`).
    pub pinna_freq: f32,
    /// Deterministic per-fern crystal seed (`0.0..100.0`).
    pub seed_f: f32,
    /// Individual rate jitter (`0.84..1.18`) so fronds don't grow/melt in lockstep.
    pub speed_jitter: f32,
    /// Current growth front progress along the rachis (`0.0..=1.0`).
    pub growth_t: f32,
    /// Current sublimation / melt progress (`0.0..=1.0`).
    pub melt_t: f32,
    /// Countdown timer (seconds) for `Waiting` (pre-nucleation) or `Holding` (peak crystal hold).
    pub phase_timer: f32,
    /// Dendritic branching generation (`0` = primary root, `1+` = sprouted from a parent branch's tip).
    pub generation: u16,
    /// `true` once this branch has reached its end and sprouted daughter branch(es) from its tip.
    pub has_branched: bool,
    /// Unique lineage ID of this branch (`> 0`), used by tests and diagnostics to trace parent -> child forks.
    pub branch_id: u32,
    /// `branch_id` of the parent branch whose tip this branch sprouted from (`0` for primary roots).
    pub parent_branch_id: u32,
    phase: FernLifecyclePhase,
}

/// Per-screen retained frost fern state.
#[derive(Debug, Clone)]
pub struct ScreenFrostState {
    pub ferns: Vec<SimFrostFern>,
    pub rng_counter: u32,
    pub sim_time: f32,
    pub last_size: [f32; 2],
}

/// Retained multi-screen frost simulation owned by `ApplierSceneGraph`.
#[derive(Debug, Clone, Default)]
pub struct FrostSimulationState {
    pub screens: HashMap<u32, ScreenFrostState>,
}

#[inline]
fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    x
}

#[inline]
fn rand01(seed: u32, salt: u32) -> f32 {
    let h = hash_u32(seed.wrapping_add(salt.wrapping_mul(0x9E37_79B9)));
    (h & 0x00FF_FFFF) as f32 / 16_777_215.0
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() <= 1e-6 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn fract_gl(x: f32) -> f32 {
    x - x.floor()
}

/// Maps `intensity in [0.15, 1.00]` to the minimum number of active unbranched growing frost tips
/// (`3..=18`). There is NO hard cap on total drawn frost ferns: every drawn frost branch stays on
/// screen until its own `melt_t` smoothly reaches `1.0` and fades completely out.
pub fn target_active_tips(intensity: f32) -> usize {
    let t = ((intensity.clamp(0.15, 1.0) - 0.15) / 0.85).clamp(0.0, 1.0);
    let curved = 0.35 * t + 0.65 * t * t;
    ((3.0 + curved * 15.0).round() as usize).max(2)
}

/// Maximum local unmelted frost overlap load before water vapor in that local patch is saturated
/// and growing tips steer toward clearer glass (`0.95` subtle .. `4.60` heavy overlapping frost).
#[inline]
fn max_local_frost_overlap(intensity: f32) -> f32 {
    let t = ((intensity.clamp(0.15, 1.0) - 0.15) / 0.85).clamp(0.0, 1.0);
    0.95 + 3.65 * t
}

/// Probability (`0.28..0.88`) that a branch reaching its tip bifurcates into 2 daughter branches
/// (otherwise it continues forward as 1 curving daughter branch).
#[inline]
fn tip_bifurcation_probability(intensity: f32, generation: u16) -> f32 {
    let t = ((intensity.clamp(0.15, 1.0) - 0.15) / 0.85).clamp(0.0, 1.0);
    let base = 0.28 + 0.60 * t;
    if generation == 0 {
        (base + 0.30).min(0.95)
    } else {
        base
    }
}

#[inline]
fn fern_len_px(vw: f32, vh: f32, len_factor: f32, size_scale: f32) -> f32 {
    let ref_dim = vw.min(vh).clamp(260.0, 960.0);
    (ref_dim * 0.240 * len_factor * size_scale.clamp(0.50, 1.70)).clamp(34.0, 500.0)
}

#[inline]
fn fern_spine_offset_px(bend: f32, seed_f: f32, len_px: f32, u: f32) -> f32 {
    let uc = u.clamp(0.0, 1.0);
    let sway = 0.24 * bend * (uc * 4.4 + seed_f * 1.7).sin() * uc * (1.0 - 0.45 * uc);
    len_px * (bend * uc * uc + sway)
}

/// Returns the exact page-relative coordinates `[x, y]` and curved tangent angle (radians) at
/// normalized spine position `u_attach` (e.g. `0.94` at the branch tip) on `fern`.
pub fn fern_tip_anchor_and_heading(
    fern: &SimFrostFern,
    vw: f32,
    vh: f32,
    size_scale: f32,
    u_attach: f32,
) -> ([f32; 2], f32) {
    let len_px = fern_len_px(vw, vh, fern.len_factor, size_scale);
    let dx = fern.dir[0];
    let dy = fern.dir[1];
    let perp_x = -dy;
    let perp_y = dx;

    let u1 = u_attach.clamp(0.05, 1.0);
    let u0 = (u1 - 0.05).max(0.0);
    let off0 = fern_spine_offset_px(fern.bend, fern.seed_f, len_px, u0);
    let off1 = fern_spine_offset_px(fern.bend, fern.seed_f, len_px, u1);

    let p0_x = fern.root_rel[0] + dx * (u0 * len_px) + perp_x * off0;
    let p0_y = fern.root_rel[1] + dy * (u0 * len_px) + perp_y * off0;
    let tip_x = fern.root_rel[0] + dx * (u1 * len_px) + perp_x * off1;
    let tip_y = fern.root_rel[1] + dy * (u1 * len_px) + perp_y * off1;

    let tx = tip_x - p0_x;
    let ty = tip_y - p0_y;
    let heading = if tx * tx + ty * ty > 1e-4 {
        ty.atan2(tx)
    } else {
        dy.atan2(dx)
    };
    ([tip_x, tip_y], heading)
}

/// Maps `growth_rate in [0.10, 1.00]` to the seconds required for a frond to grow from `0 -> 1`.
/// - `10%` -> `~27s` meditative creep
/// - `35%` (default) -> `~13.5s` gentle window-frost growth
/// - `100%` -> `~2.3s` rapid time-lapse crystallization
pub fn growth_duration_seconds(growth_rate: f32) -> f32 {
    let t = ((growth_rate.clamp(0.10, 1.0) - 0.10) / 0.90).clamp(0.0, 1.0);
    let rate_per_sec = 0.037 + 0.40 * t.powf(1.35);
    1.0 / rate_per_sec
}

/// Maps `melt_rate in [0.00, 1.00]` to `(hold_seconds, melt_seconds)`.
/// Every drawn frost branch holds its crystalline peak and then slowly, smoothly fades out over
/// `melt_seconds` (`~42s` at `0%`, `~14s` at `35%` default, `~4.6s` at `100%`) — never vanishing abruptly.
pub fn hold_and_melt_durations_seconds(melt_rate: f32) -> (f32, f32) {
    let t = melt_rate.clamp(0.0, 1.0);
    let hold_sec = 11.5 * (1.0 - t).powf(1.30) + 1.6;
    let melt_per_sec = 0.024 + 0.195 * t.powf(1.25);
    (hold_sec, 1.0 / melt_per_sec)
}

/// Computes effective peak crystal opacity (`<= MAX_FROST_ALPHA`) from `intensity`,
/// `translucency`, and inherited `page_alpha`.
pub fn compute_effective_frost_opacity(intensity: f32, translucency: f32, page_alpha: f32) -> f32 {
    let int_t = ((intensity.clamp(0.15, 1.0) - 0.15) / 0.85).clamp(0.0, 1.0);
    // Subtle at default (38% -> ~0.62), full contrast at 100% (-> 1.00)
    let int_gain = 0.46 + 0.54 * int_t.powf(0.85);
    // Translucency in [0.15..0.90]: 0.15 = dense frosted (~1.00x of ceiling), 0.62 = airy (~0.52x), 0.90 = ghostly (~0.20x)
    let trans_t = ((translucency.clamp(0.15, 0.90) - 0.15) / 0.75).clamp(0.0, 1.0);
    let trans_mul = 1.00 - 0.80 * trans_t;
    (MAX_FROST_ALPHA * int_gain * trans_mul * page_alpha.clamp(0.0, 1.0)).clamp(0.0, MAX_FROST_ALPHA)
}

fn spawn_frost_fern(
    flock_seed: u32,
    slot_idx: usize,
    counter: &mut u32,
    vw: f32,
    vh: f32,
    intensity: f32,
    growth_rate: f32,
    initial_seeding: bool,
) -> SimFrostFern {
    let w = vw.max(200.0);
    let h = vh.max(200.0);

    // Group fronds into bouquets of 2 so interior rosettes and corner clusters radiate naturally
    // from shared crystal nucleation points like real windowpane hoarfrost!
    let bouquet_idx = slot_idx / 2;
    let member_in_bouquet = slot_idx % 2;
    let gen = *counter / 2;
    *counter = counter.wrapping_add(1);

    let b_seed = hash_u32(
        flock_seed
            .wrapping_mul(0x9E37_79B9)
            .wrapping_add((bouquet_idx as u32).wrapping_mul(0x85EB_CA6B))
            .wrapping_add(gen.wrapping_mul(0xC2B2_AE35)),
    );
    let m_seed = hash_u32(
        b_seed.wrapping_add((member_in_bouquet as u32).wrapping_mul(0x27D4_EB2F)),
    );

    let int_t = ((intensity.clamp(0.15, 1.0) - 0.15) / 0.85).clamp(0.0, 1.0);
    // At low/subtle intensity, ~74% nucleate along window edges/corners; at high intensity, more
    // interior rosettes (~46%) fill the middle of the glass so max settings blanket the screen!
    let edge_prob = 0.74 - 0.20 * int_t;
    let site_roll = rand01(b_seed, 1);

    let (anchor_x, anchor_y, base_angle) = if site_roll < edge_prob {
        let edge_sel = rand01(b_seed, 2);
        let along = 0.04 + 0.92 * rand01(b_seed, 3);
        let inset = -6.0 + 18.0 * rand01(b_seed, 4);
        if edge_sel < 0.28 {
            // Left window edge -> grow inward (+x)
            (inset, along * h, 0.0)
        } else if edge_sel < 0.56 {
            // Right window edge -> grow inward (-x)
            (w - inset, along * h, std::f32::consts::PI)
        } else if edge_sel < 0.80 {
            // Top window edge -> grow downward (+y)
            (along * w, inset, std::f32::consts::FRAC_PI_2)
        } else {
            // Bottom window edge -> grow upward (-y)
            (along * w, h - inset, -std::f32::consts::FRAC_PI_2)
        }
    } else {
        // Interior windowpane frost rosette
        let rx = (0.12 + 0.76 * rand01(b_seed, 5)) * w;
        let ry = (0.12 + 0.76 * rand01(b_seed, 6)) * h;
        let ang = rand01(b_seed, 7) * TAU;
        (rx, ry, ang)
    };

    let fan_spread = if site_roll < edge_prob {
        let fan = (rand01(m_seed, 11) - 0.5) * 1.15;
        let split = if member_in_bouquet == 0 { -0.32 } else { 0.32 };
        fan + split * (0.6 + 0.6 * rand01(b_seed, 8))
    } else {
        // Interior rosette fronds fan out by ~85..155 deg from the shared crystal seed
        let split = if member_in_bouquet == 0 {
            0.0
        } else {
            1.45 + 1.25 * rand01(b_seed, 9)
        };
        split + (rand01(m_seed, 12) - 0.5) * 0.45
    };

    let theta = base_angle + fan_spread;
    let jitter_r = 4.0 * rand01(m_seed, 13);
    let root_x = anchor_x + theta.cos() * jitter_r;
    let root_y = anchor_y + theta.sin() * jitter_r;

    let bend_sign = if member_in_bouquet == 0 {
        if rand01(m_seed, 14) < 0.5 { -1.0 } else { 1.0 }
    } else {
        if rand01(b_seed, 14) < 0.5 { 1.0 } else { -1.0 }
    };
    let bend = bend_sign * (0.09 + 0.22 * rand01(m_seed, 15));
    let len_factor = 0.80 + 0.58 * rand01(m_seed, 16);
    let width_ratio = 0.36 + 0.15 * rand01(m_seed, 17);
    let pinna_freq = 16.5 + 8.5 * rand01(m_seed, 18);
    let seed_f = 1.0 + 97.0 * rand01(m_seed, 19);
    let speed_jitter = 0.84 + 0.34 * rand01(m_seed, 20);

    let grow_dur = growth_duration_seconds(growth_rate);
    let (phase, growth_t, phase_timer) = if initial_seeding {
        if slot_idx < 4 {
            // Immediate delicate crystal buds along edges so frost starts visibly sprouting right away
            let init_g = 0.08 + 0.18 * rand01(m_seed, 21);
            (FernLifecyclePhase::Growing, init_g, 0.0)
        } else {
            // Stagger remaining fronds over a fraction of `grow_dur` for natural wave-like creeping
            let delay = (slot_idx as f32 * 0.22 + rand01(m_seed, 22) * 0.65)
                * (grow_dur * 0.16).clamp(0.18, 2.40);
            (FernLifecyclePhase::Waiting, 0.0, delay)
        }
    } else {
        let pause_delay = (0.25 + 1.15 * rand01(m_seed, 23)) * (grow_dur * 0.10).clamp(0.15, 1.80);
        (FernLifecyclePhase::Waiting, 0.0, pause_delay)
    };

    let branch_id = *counter;
    SimFrostFern {
        root_rel: [root_x, root_y],
        dir: [theta.cos(), theta.sin()],
        len_factor,
        width_ratio,
        bend,
        pinna_freq,
        seed_f,
        speed_jitter,
        growth_t,
        melt_t: 0.0,
        phase_timer,
        generation: 0,
        has_branched: false,
        branch_id,
        parent_branch_id: 0,
        phase,
    }
}

#[inline]
fn wrap_angle_pi(mut a: f32) -> f32 {
    while a > std::f32::consts::PI {
        a -= TAU;
    }
    while a < -std::f32::consts::PI {
        a += TAU;
    }
    a
}

/// Measures local unmelted frost load around `(px, py)` so branching frost tips naturally seek out
/// clearer glass when a patch is already heavily frosted, without any hard cap on total fern count.
#[allow(clippy::too_many_arguments)]
fn local_unmelted_frost_load(
    ferns: &[SimFrostFern],
    exclude_branch_id: u32,
    vw: f32,
    vh: f32,
    size_scale: f32,
    px: f32,
    py: f32,
    radius: f32,
) -> f32 {
    let r_sq = radius * radius;
    let mut load = 0.0_f32;
    for f in ferns {
        if f.branch_id == exclude_branch_id || f.melt_t >= 0.88 {
            continue;
        }
        let f_len = fern_len_px(vw, vh, f.len_factor, size_scale);
        let mid_u = (f.growth_t.max(0.35)) * 0.52;
        let off = fern_spine_offset_px(f.bend, f.seed_f, f_len, mid_u);
        let mx = f.root_rel[0] + f.dir[0] * (mid_u * f_len) - f.dir[1] * off;
        let my = f.root_rel[1] + f.dir[1] * (mid_u * f_len) + f.dir[0] * off;
        let dx = px - mx;
        let dy = py - my;
        let d_sq = dx * dx + dy * dy;
        if d_sq < r_sq {
            let prox = 1.0 - (d_sq / r_sq.max(1.0)).sqrt();
            let remain = (1.0 - f.melt_t).clamp(0.0, 1.0);
            load += prox * remain;
        }
    }
    load
}

/// Sprouts 1 or 2 diverging daughter frost branches directly from the curved tip (`u = 0.94`)
/// of `parent`, steering onto open unfrosted glass and staying inside the glass pane.
#[allow(clippy::too_many_arguments)]
fn spawn_tip_children(
    flock_seed: u32,
    parent: &SimFrostFern,
    existing_ferns: &[SimFrostFern],
    counter: &mut u32,
    vw: f32,
    vh: f32,
    intensity: f32,
    size_scale: f32,
) -> Vec<SimFrostFern> {
    let w = vw.max(200.0);
    let h = vh.max(200.0);
    let ([tip_x, tip_y], tip_heading) =
        fern_tip_anchor_and_heading(parent, w, h, size_scale, 0.94);

    // Stop extending a branch whose tip has already left the visible glass pane
    let margin = 16.0;
    if tip_x < -margin || tip_x > w + margin || tip_y < -margin || tip_y > h + margin {
        return Vec::new();
    }

    let c_seed = hash_u32(
        flock_seed
            .wrapping_mul(0x9E37_79B9)
            .wrapping_add(parent.branch_id.wrapping_mul(0x85EB_CA6B))
            .wrapping_add((*counter).wrapping_mul(0xC2B2_AE35)),
    );
    let fork_sign = if rand01(c_seed, 1) < 0.5 { -1.0 } else { 1.0 };
    let want_two_prongs =
        rand01(c_seed, 11) < tip_bifurcation_probability(intensity, parent.generation);
    let prong_count = if want_two_prongs { 2 } else { 1 };
    let max_load = max_local_frost_overlap(intensity);
    let mut out = Vec::with_capacity(prong_count);

    for prong in 0..prong_count {
        *counter = counter.wrapping_add(1);
        let branch_id = *counter;
        let p_seed = hash_u32(c_seed.wrapping_add((prong as u32).wrapping_mul(0x27D4_EB2F)));

        // Natural dendritic Y-fork angles (~15..36 deg for leader prong, ~-22..-50 deg for twin offshoot)
        let raw_delta = if prong == 0 {
            fork_sign * (0.25 + 0.36 * rand01(p_seed, 2))
        } else {
            -fork_sign * (0.38 + 0.48 * rand01(p_seed, 3))
        };
        let child_len_factor = if prong == 0 {
            (parent.len_factor * (0.82 + 0.28 * rand01(p_seed, 4)) * 0.85 + 0.15 * 0.94)
                .clamp(0.64, 1.24)
        } else {
            (parent.len_factor * (0.68 + 0.28 * rand01(p_seed, 5)) * 0.85 + 0.15 * 0.82)
                .clamp(0.56, 1.12)
        };
        let est_len = fern_len_px(w, h, child_len_factor, size_scale);

        let mut theta = tip_heading + raw_delta;
        let probe_x = tip_x + theta.cos() * (est_len * 0.72);
        let probe_y = tip_y + theta.sin() * (est_len * 0.72);
        if probe_x < 6.0 || probe_x > w - 6.0 || probe_y < 6.0 || probe_y > h - 6.0 {
            // Try steering toward the interior of the glass while keeping forward fork continuity (<= 74 deg)
            let to_center = (h * 0.5 - tip_y).atan2(w * 0.5 - tip_x);
            let diff = wrap_angle_pi(to_center - tip_heading).clamp(-1.28, 1.28);
            let steered = tip_heading + diff * (0.65 + 0.25 * (prong as f32));
            let sp_x = tip_x + steered.cos() * (est_len * 0.55);
            let sp_y = tip_y + steered.sin() * (est_len * 0.55);
            if sp_x < -margin || sp_x > w + margin || sp_y < -margin || sp_y > h + margin {
                continue;
            }
            theta = steered;
        }

        // Vapor-depletion steering: prefer unfrosted open glass; if the local patch is already
        // saturated with unmelted frost in all forward directions, skip adding redundant overlap.
        let check_r = (est_len * 0.62).max(48.0);
        let candidates = [theta, theta + 0.52 * fork_sign, theta - 0.52 * fork_sign];
        let mut chosen_theta: Option<f32> = None;
        let mut best_load = f32::MAX;
        for &cand in &candidates {
            if wrap_angle_pi(cand - tip_heading).abs() > 1.35 {
                continue;
            }
            let mx = tip_x + cand.cos() * (est_len * 0.55);
            let my = tip_y + cand.sin() * (est_len * 0.55);
            if mx < -4.0 || mx > w + 4.0 || my < -4.0 || my > h + 4.0 {
                continue;
            }
            let load = local_unmelted_frost_load(
                existing_ferns,
                parent.branch_id,
                w,
                h,
                size_scale,
                mx,
                my,
                check_r,
            );
            if load < max_load && load < best_load {
                best_load = load;
                chosen_theta = Some(cand);
                if load < max_load * 0.55 {
                    break;
                }
            }
        }
        let Some(final_theta) = chosen_theta else {
            continue;
        };

        let bend_sign = if prong == 0 { -fork_sign } else { fork_sign };
        let bend = bend_sign * (0.08 + 0.21 * rand01(p_seed, 6));
        let width_ratio = (0.34 + 0.14 * rand01(p_seed, 7)).clamp(0.32, 0.49);
        let pinna_freq = 16.0 + 8.5 * rand01(p_seed, 8);
        let seed_f = 1.0 + 97.0 * rand01(p_seed, 9);
        let speed_jitter = 0.86 + 0.30 * rand01(p_seed, 10);

        out.push(SimFrostFern {
            root_rel: [tip_x, tip_y],
            dir: [final_theta.cos(), final_theta.sin()],
            len_factor: child_len_factor,
            width_ratio,
            bend,
            pinna_freq,
            seed_f,
            speed_jitter,
            // Sprout immediately from the parent's tip with zero gap or pause!
            growth_t: 0.015,
            melt_t: 0.0,
            phase_timer: 0.0,
            generation: parent.generation.saturating_add(1),
            has_branched: false,
            branch_id,
            parent_branch_id: parent.branch_id,
            phase: FernLifecyclePhase::Growing,
        });
    }
    out
}

impl FrostSimulationState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.screens.clear();
    }

    /// Advances all active Home Screen frost simulations by `dt` seconds, pauses off-screen
    /// neighbor screens (`active == false`), and lazy-evicts unmounted screens (`!resident_seeds.contains`).
    pub fn step_screens(
        &mut self,
        dt: f32,
        screen_inputs: &[FrostScreenInput],
        resident_seeds: &[u32],
    ) {
        self.screens.retain(|seed, _| resident_seeds.contains(seed));
        let total_dt = dt.clamp(0.0, 2.5);
        let sub_steps = if total_dt <= 0.0 {
            1
        } else {
            ((total_dt / 0.25).ceil() as usize).max(1)
        };
        let clamped_dt = total_dt / (sub_steps as f32);

        for input in screen_inputs {
            let vw = input.overlay_rect[2].max(200.0);
            let vh = input.overlay_rect[3].max(200.0);
            let min_tips = target_active_tips(input.params.intensity);

            let screen = self
                .screens
                .entry(input.flock_seed)
                .or_insert_with(|| ScreenFrostState {
                    ferns: Vec::with_capacity(min_tips * 4),
                    rng_counter: 1,
                    sim_time: 0.0,
                    last_size: [vw, vh],
                });

            // Rescale relative anchor coordinates proportionally if viewport rotated/resized
            if (screen.last_size[0] - vw).abs() > 4.0 || (screen.last_size[1] - vh).abs() > 4.0 {
                let sx = vw / screen.last_size[0].max(1.0);
                let sy = vh / screen.last_size[1].max(1.0);
                for f in &mut screen.ferns {
                    f.root_rel[0] *= sx;
                    f.root_rel[1] *= sy;
                }
                screen.last_size = [vw, vh];
            }

            let initial_seeding = screen.ferns.is_empty();
            if initial_seeding {
                for slot_idx in 0..min_tips {
                    let fern = spawn_frost_fern(
                        input.flock_seed,
                        slot_idx,
                        &mut screen.rng_counter,
                        vw,
                        vh,
                        input.params.intensity,
                        input.params.growth_rate,
                        true,
                    );
                    screen.ferns.push(fern);
                }
            } else {
                let mut active_tips = screen
                    .ferns
                    .iter()
                    .filter(|f| !f.has_branched && f.phase != FernLifecyclePhase::Melting)
                    .count();
                while active_tips < min_tips {
                    let slot_idx = screen.ferns.len();
                    let fern = spawn_frost_fern(
                        input.flock_seed,
                        slot_idx,
                        &mut screen.rng_counter,
                        vw,
                        vh,
                        input.params.intensity,
                        input.params.growth_rate,
                        false,
                    );
                    screen.ferns.push(fern);
                    active_tips += 1;
                }
            }

            if !input.active || total_dt <= 0.0 {
                continue;
            }

            let base_grow_dur = growth_duration_seconds(input.params.growth_rate).max(0.25);
            let (raw_hold_dur, base_melt_dur) =
                hold_and_melt_durations_seconds(input.params.melt_rate);
            // Keep parent branches solid long enough for tip-sprouted children to visibly grow outward
            let base_hold_dur = raw_hold_dur.max(base_grow_dur * 0.55);

            for _ in 0..sub_steps {
                screen.sim_time += clamped_dt;
                let mut newly_sprouted: Vec<SimFrostFern> = Vec::new();
                let current_len = screen.ferns.len();

                for slot_idx in 0..current_len {
                    let mut trigger_tip_branch = false;
                    {
                        let fern = &mut screen.ferns[slot_idx];
                        let jitter = fern.speed_jitter;
                        match fern.phase {
                            FernLifecyclePhase::Waiting => {
                                fern.phase_timer -= clamped_dt;
                                if fern.phase_timer <= 0.0 {
                                    fern.phase = FernLifecyclePhase::Growing;
                                    fern.growth_t =
                                        (-fern.phase_timer / base_grow_dur).clamp(0.0, 0.05);
                                    fern.phase_timer = 0.0;
                                }
                            }
                            FernLifecyclePhase::Growing => {
                                fern.growth_t += (clamped_dt * jitter) / base_grow_dur;
                                if fern.growth_t >= 0.94 && !fern.has_branched {
                                    fern.has_branched = true;
                                    trigger_tip_branch = true;
                                }
                                if fern.growth_t >= 1.0 {
                                    fern.growth_t = 1.0;
                                    fern.phase = FernLifecyclePhase::Holding;
                                    fern.phase_timer = base_hold_dur / jitter.max(0.5);
                                }
                            }
                            FernLifecyclePhase::Holding => {
                                fern.phase_timer -= clamped_dt;
                                if fern.phase_timer <= 0.0 {
                                    fern.phase = FernLifecyclePhase::Melting;
                                    fern.melt_t = 0.0;
                                }
                            }
                            FernLifecyclePhase::Melting => {
                                fern.melt_t += (clamped_dt * jitter) / base_melt_dur.max(0.50);
                            }
                        }
                    }

                    if trigger_tip_branch {
                        let parent_copy = screen.ferns[slot_idx];
                        let children = spawn_tip_children(
                            input.flock_seed,
                            &parent_copy,
                            &screen.ferns,
                            &mut screen.rng_counter,
                            vw,
                            vh,
                            input.params.intensity,
                            input.params.size_scale,
                        );
                        newly_sprouted.extend(children);
                    }
                }

                // ONLY remove frost ferns after `melt_t` has naturally reached 1.0 (completely faded out!).
                // NO count cap, NO truncation, and NO early slot recycling!
                screen.ferns.retain(|f| f.melt_t < 1.0);
                screen.ferns.extend(newly_sprouted);

                // Ensure fresh primary roots nucleate if active unbranched tips dip below `min_tips`
                let mut active_tips = screen
                    .ferns
                    .iter()
                    .filter(|f| !f.has_branched && f.phase != FernLifecyclePhase::Melting)
                    .count();
                while active_tips < min_tips {
                    let slot_idx = screen.ferns.len();
                    let fern = spawn_frost_fern(
                        input.flock_seed,
                        slot_idx,
                        &mut screen.rng_counter,
                        vw,
                        vh,
                        input.params.intensity,
                        input.params.growth_rate,
                        false,
                    );
                    screen.ferns.push(fern);
                    active_tips += 1;
                }
            }
        }
    }

    /// Emits one tight bounding GPU quad (`ShaderMaterialId::GlobalFrost = 27`) per visible growing
    /// or melting frost fern on screen `flock_seed`.
    #[allow(clippy::too_many_arguments)]
    pub fn emit_frost_quads_for_seed(
        &self,
        flock_seed: u32,
        overlay_rect: [f32; 4],
        clip_rect: [f32; 4],
        params: &FrostParams,
        eff_alpha: f32,
        eff_rot_y: f32,
        eff_rot_z: f32,
        out: &mut Vec<SdfPrimitiveInstance>,
    ) {
        let Some(screen) = self.screens.get(&flock_seed) else {
            return;
        };
        let eff_opacity =
            compute_effective_frost_opacity(params.intensity, params.translucency, eff_alpha);
        if eff_opacity <= 0.003 {
            return;
        }

        let ox = overlay_rect[0];
        let oy = overlay_rect[1];
        let vw = overlay_rect[2].max(200.0);
        let vh = overlay_rect[3].max(200.0);
        let size_scale = params.size_scale.clamp(0.50, 1.70);
        let detail_boost = ((params.intensity.clamp(0.15, 1.0) - 0.15) / 0.85).clamp(0.0, 1.0);
        let packed_mat = pack_material_border_and_rot(
            ShaderMaterialId::GlobalFrost,
            BorderShaderEffect::None,
            eff_rot_y,
            eff_rot_z,
        );

        let clip_x0 = clip_rect[0];
        let clip_y0 = clip_rect[1];
        let clip_x1 = clip_rect[0] + clip_rect[2];
        let clip_y1 = clip_rect[1] + clip_rect[3];

        for (idx, fern) in screen.ferns.iter().enumerate() {
            if fern.growth_t <= 0.008 || fern.melt_t >= 0.998 {
                continue;
            }
            let len_px = fern_len_px(vw, vh, fern.len_factor, size_scale);
            let half_w_px = (len_px * fern.width_ratio).clamp(14.0, 240.0);
            let root_x = ox + fern.root_rel[0];
            let root_y = oy + fern.root_rel[1];
            let dx = fern.dir[0];
            let dy = fern.dir[1];
            let px_perp = -dy;
            let py_perp = dx;

            // Tight bounding box covering the grown curved spine `[-0.08 .. growth_t + 0.08]` + feathery pinnae
            let u_reach = (fern.growth_t + 0.08).clamp(0.10, 1.08);
            let pad = half_w_px * 1.52 + 12.0;
            let mut min_x = root_x - pad * 0.45;
            let mut max_x = root_x + pad * 0.45;
            let mut min_y = root_y - pad * 0.45;
            let mut max_y = root_y + pad * 0.45;
            for step in 0..=4 {
                let u = (step as f32 * 0.25) * u_reach;
                let spine_off = fern_spine_offset_px(fern.bend, fern.seed_f, len_px, u);
                let sx = root_x + dx * (u * len_px) + px_perp * spine_off;
                let sy = root_y + dy * (u * len_px) + py_perp * spine_off;
                min_x = min_x.min(sx - pad);
                max_x = max_x.max(sx + pad);
                min_y = min_y.min(sy - pad);
                max_y = max_y.max(sy + pad);
            }

            if max_x <= clip_x0 || min_x >= clip_x1 || max_y <= clip_y0 || min_y >= clip_y1 {
                continue;
            }

            let (pri_rgb, sec_rgb) = if params.rainbow_cycle {
                let hue =
                    (screen.sim_time * 0.025 + (idx as f32) * 0.097 + fern.seed_f * 0.01).rem_euclid(1.0);
                let spec = color_cycling_spectrum(hue);
                // Desaturate into icy pastel crystal ridges + cool prismatic shadow facets
                let pri = [
                    (spec.r * 0.42 + 0.58).clamp(0.0, 1.0),
                    (spec.g * 0.42 + 0.58).clamp(0.0, 1.0),
                    (spec.b * 0.42 + 0.58).clamp(0.0, 1.0),
                ];
                let sec = [
                    (spec.r * 0.36 + 0.28).clamp(0.0, 1.0),
                    (spec.g * 0.36 + 0.32).clamp(0.0, 1.0),
                    (spec.b * 0.36 + 0.38).clamp(0.0, 1.0),
                ];
                (pri, sec)
            } else {
                (params.primary_rgb, params.secondary_rgb)
            };

            let packed_detail = detail_boost + if fern.generation > 0 { 2.0 } else { 0.0 };

            out.push(SdfPrimitiveInstance {
                rect: [min_x, min_y, (max_x - min_x).max(1.0), (max_y - min_y).max(1.0)],
                corner_radii: [root_x, root_y, dx, dy],
                clip_rect,
                fill_color_start: [pri_rgb[0], pri_rgb[1], pri_rgb[2], eff_opacity],
                fill_color_end: [sec_rgb[0], sec_rgb[1], sec_rgb[2], packed_detail],
                border_color: [len_px, half_w_px, fern.bend, fern.seed_f],
                shadow_color: [fern.growth_t, fern.melt_t, fern.pinna_freq, FROST_QUAD_MAGIC],
                params: [0.0, 0.0, 1.0, packed_mat],
            });
        }
    }
}

/// CPU mirror of `evaluate_frost_fern_quad_instance` (`mat == 27u` in `sdf_uber.frag`),
/// returning non-premultiplied `[r, g, b, a]` with `a <= MAX_FROST_ALPHA`.
pub fn evaluate_frost_instance_pixel(px: f32, py: f32, inst: &SdfPrimitiveInstance) -> [f32; 4] {
    if (inst.shadow_color[3] - FROST_QUAD_MAGIC).abs() > 0.5 {
        return [0.0; 4];
    }
    let eff_opacity = inst.fill_color_start[3].clamp(0.0, MAX_FROST_ALPHA);
    let growth_t = inst.shadow_color[0].clamp(0.0, 1.0);
    let melt_t = inst.shadow_color[1].clamp(0.0, 1.0);
    if eff_opacity <= 0.002 || growth_t <= 0.005 || melt_t >= 0.999 {
        return [0.0; 4];
    }

    let root_x = inst.corner_radii[0];
    let root_y = inst.corner_radii[1];
    let dir_x = inst.corner_radii[2];
    let dir_y = inst.corner_radii[3];
    let perp_x = -dir_y;
    let perp_y = dir_x;

    let len_px = inst.border_color[0].max(8.0);
    let half_w_px = inst.border_color[1].max(4.0);
    let bend = inst.border_color[2];
    let seed_f = inst.border_color[3];
    let pinna_freq = inst.shadow_color[2].max(4.0);
    let is_child_fork = inst.fill_color_end[3] >= 1.5;
    let detail_boost = if is_child_fork {
        (inst.fill_color_end[3] - 2.0).clamp(0.0, 1.0)
    } else {
        inst.fill_color_end[3].clamp(0.0, 1.0)
    };
    let root_rime_scale = if is_child_fork { 0.28 } else { 1.0 };

    let rel_x = px - root_x;
    let rel_y = py - root_y;
    let x_l = rel_x * dir_x + rel_y * dir_y;
    let y_l = rel_x * perp_x + rel_y * perp_y;
    let u = x_l / len_px;
    if u < -0.10 || u > (growth_t + 0.045).min(1.06) {
        return [0.0; 4];
    }
    let uc = u.clamp(0.0, 1.0);

    let sway = 0.24 * bend * (uc * 4.4 + seed_f * 1.7).sin() * uc * (1.0 - 0.45 * uc);
    let spine_y = len_px * (bend * uc * uc + sway);
    let slope = (2.0 * bend * uc).clamp(-0.60, 0.60);
    let inv_sec = 1.0 / (1.0 + slope * slope).sqrt();
    let v_px = (y_l - spine_y) * inv_sec;
    let av = v_px.abs();

    // Smooth zero-at-root plume envelope (eliminates flat V-chevron cut at u=0!)
    let undul = 0.80
        + 0.20 * (uc * 11.7 + seed_f * 2.9).sin()
        + 0.13 * (uc * 23.1 - seed_f * 1.3).cos()
        + 0.08 * (uc * 37.9 + seed_f * 4.1).sin();
    let base_taper = smoothstep(-0.02, 0.24, u).powf(0.68);
    let tip_taper = (1.03 - uc).clamp(0.0, 1.0).powf(0.66);
    let env_px = half_w_px * base_taper * tip_taper * undul;

    let root_rad = half_w_px
        * (0.24 + 0.14 * detail_boost)
        * root_rime_scale
        * (growth_t * 3.2).clamp(0.0, 1.0);
    let r_root = (rel_x * rel_x + rel_y * rel_y).sqrt();
    if av > env_px * 1.38 + 6.0 && r_root > root_rad + 2.0 {
        return [0.0; 4];
    }

    // Multi-scale crystal facet hashes in pixel space
    let gx1 = (px * 0.62 + seed_f * 3.1).floor();
    let gy1 = (py * 0.62 + seed_f * 5.7).floor();
    let g_h = fract_gl((gx1 * 127.1 + gy1 * 311.7).sin() * 43_758.547);
    let gx2 = (px * 0.24 - seed_f * 1.9).floor();
    let gy2 = (py * 0.24 + seed_f * 2.3).floor();
    let g_h2 = fract_gl((gx2 * 269.5 + gy2 * 183.3).sin() * 29_831.7);
    let fine_wave = 0.5 + 0.5 * (px * 0.85 + py * 0.67 + seed_f * 5.1).sin() * (px * 0.53 - py * 0.91).cos();

    // 1. Secondary herringbone pinnae with graceful outward ostrich-feather arc (+curve_k * av^2!)
    let side = if v_px >= 0.0 { 1.0 } else { -1.0 };
    let sin_a = 0.76_f32;
    let cot_a = 0.88 - 0.18 * uc;
    let curve_k = 0.30 + 0.12 * (seed_f * 2.3 + side).sin();
    let arc_px = curve_k * (av * av) / half_w_px.max(8.0) + 1.35 * (av * 0.18 + seed_f * 3.7).sin();
    let u_root = u - (av * cot_a + arc_px) / len_px;
    let p_dist_px = av / sin_a;
    let side_shift = if side > 0.0 { 0.0 } else { 0.5 };
    let p_coord = u_root * pinna_freq + side_shift;
    let p_id = p_coord.floor();
    let p_frac = fract_gl(p_coord) - 0.5;

    let h1 = fract_gl((p_id * 127.1 + side * 311.7 + seed_f * 19.1).sin() * 43_758.547);
    let h2 = fract_gl((p_id * 269.5 - side * 183.3 + seed_f * 31.7).sin() * 28_471.32);

    let ur_c = u_root.clamp(0.0, 1.0);
    let ur_undul = 0.80
        + 0.20 * (ur_c * 11.7 + seed_f * 2.9).sin()
        + 0.13 * (ur_c * 23.1 - seed_f * 1.3).cos()
        + 0.08 * (ur_c * 37.9 + seed_f * 4.1).sin();
    let env_root_px = half_w_px
        * smoothstep(-0.01, 0.22, u_root).powf(0.68)
        * (1.03 - ur_c).clamp(0.0, 1.0).powf(0.66)
        * ur_undul;
    let pinna_full_len = (env_root_px / sin_a) * (0.68 + 0.52 * h1);
    let pinna_grow = ((growth_t - u_root.max(-0.01)) * 2.35)
        .clamp(0.0, 1.0)
        .powf(0.74);
    let melt_recede = 1.0 - 0.32 * melt_t * (0.60 + 0.40 * h2);
    let pinna_len = pinna_full_len * pinna_grow * melt_recede;

    let cell_pitch_px = (len_px / pinna_freq) * sin_a;
    let d_pinna_signed = p_frac * cell_pitch_px;
    let d_pinna_px = d_pinna_signed.abs();
    let p_norm = (p_dist_px / pinna_len.max(0.5)).clamp(0.0, 1.5);
    let in_pinna_span =
        smoothstep(-0.01, 0.03, u_root) * smoothstep(growth_t + 0.008, growth_t - 0.02, u_root);

    // 2. Lush feathery tertiary frost plume blades along each secondary pinna (O(1) second fold)
    let b_side = if d_pinna_signed >= 0.0 { 1.0 } else { -1.0 };
    let p_sub_root = p_dist_px - d_pinna_px * 0.72;
    let barb_pitch = (cell_pitch_px * 0.30).clamp(1.5, 3.2);
    let b_coord = p_sub_root / barb_pitch + if b_side > 0.0 { 0.0 } else { 0.5 };
    let b_id = b_coord.floor();
    let b_frac = fract_gl(b_coord) - 0.5;
    let hb = fract_gl(
        (b_id * 73.7 + p_id * 191.3 + b_side * 57.1 + seed_f * 13.7).sin() * 31_753.91,
    );

    let sub_norm = (p_sub_root / pinna_len.max(0.5)).clamp(0.0, 1.5);
    let barb_profile = smoothstep(-0.04, 0.12, sub_norm) * smoothstep(1.04, 0.14, sub_norm);
    // Broad feathery skirt so adjacent pinnae coalesce into soft fern-leaf plumes with serrated tips
    let barb_max_len = cell_pitch_px
        * (0.66 + 0.34 * detail_boost)
        * (0.64 + 0.58 * hb)
        * barb_profile
        * (1.0 - 0.40 * melt_t);
    let b_dist_px = d_pinna_px * 1.24;
    let b_perp_px = b_frac.abs() * barb_pitch * 0.76;
    let serrate = 0.88 + 0.24 * (b_dist_px * 2.4 + hb * TAU).sin();

    // 3. Central rachis + secondary pinna midribs + lush feathery ice web + zero-leakage rime bed
    let stem_half_w = (1.55 + (0.45 - 1.55) * uc) * (1.0 + 0.25 * detail_boost);
    let stem_in = smoothstep(-0.02, 0.02, u) * smoothstep(growth_t + 0.008, growth_t - 0.018, u);
    let stem_cov =
        smoothstep(stem_half_w + 0.70, (stem_half_w - 0.45).max(0.0), av) * stem_in;

    let rib_half_w = (1.28 + (0.36 - 1.28) * p_norm.clamp(0.0, 1.0)) * (0.94 + 0.26 * detail_boost);
    let rib_len_mask = if pinna_len > 0.7 {
        smoothstep(pinna_len + 0.8, (pinna_len - 1.2).max(0.0), p_dist_px)
    } else {
        0.0
    };
    let rib_cov = smoothstep(rib_half_w + 0.65, (rib_half_w - 0.42).max(0.0), d_pinna_px)
        * rib_len_mask
        * in_pinna_span;

    let barb_t = (b_dist_px / barb_max_len.max(0.4)).clamp(0.0, 1.0);
    let barb_half_w = (1.02 + (0.28 - 1.02) * barb_t) * serrate;
    let barb_len_mask = if barb_max_len > 0.40 && pinna_len > 1.0 {
        smoothstep(barb_max_len + 0.60, (barb_max_len - 0.95).max(0.0), b_dist_px)
            * smoothstep(-0.4, 0.35, p_sub_root)
            * smoothstep(pinna_len + 0.2, (pinna_len - 0.9).max(0.0), p_sub_root)
    } else {
        0.0
    };
    let crystal_tex = 0.72 + 0.28 * (0.55 * g_h + 0.45 * fine_wave);
    let barb_cov = smoothstep(barb_half_w + 0.58, (barb_half_w - 0.38).max(0.0), b_perp_px)
        * barb_len_mask
        * in_pinna_span
        * crystal_tex;

    // Soft feathery ice web along the inner 58% of each pinna (connects barbs into real frost blades!)
    let web_reach = barb_max_len * (0.58 + 0.18 * detail_boost);
    let web_cov = if web_reach > 0.4 && pinna_len > 1.2 {
        smoothstep(web_reach, 0.0, b_dist_px)
            * rib_len_mask
            * in_pinna_span
            * (0.34 + 0.38 * g_h)
            * (0.55 + 0.45 * detail_boost)
    } else {
        0.0
    };

    // Strict zero-at-boundary granular rime bed + circular root nucleation rime cluster (ZERO quad seam!)
    let radial_window = (1.0 - av / (env_px * 1.05 + 1.5).max(3.0))
        .clamp(0.0, 1.0)
        .powf(2.1);
    let spine_window =
        smoothstep(-0.02, 0.08, u) * smoothstep(growth_t, (growth_t - 0.10).max(0.0), u);
    let root_window = (1.0 - r_root / root_rad.max(1.0)).clamp(0.0, 1.0).powf(1.85);
    let rime_zone = (radial_window * spine_window * smoothstep(0.88, 0.0, uc))
        .max(root_window * 0.85)
        * (0.32 + 0.68 * g_h2);
    let rime_thresh = 0.62 + (0.20 - 0.62) * detail_boost;
    let rime_grain = smoothstep(rime_thresh, rime_thresh + 0.28, 0.65 * g_h + 0.35 * fine_wave)
        * rime_zone
        * (0.32 + 0.48 * detail_boost)
        * (1.0 - 0.55 * melt_t);

    let crystal_cov = stem_cov
        .max(rib_cov * 0.96)
        .max((barb_cov * 0.90).max(web_cov.max(rime_grain)));
    let sublim_edge = melt_t * 0.42 * (0.55 + 0.45 * g_h2);
    let melt_erode = smoothstep(sublim_edge, sublim_edge + 0.58, crystal_cov);
    let melt_fade = smoothstep(1.0, 0.0, melt_t);
    let final_cov = crystal_cov * (1.0 + (melt_erode - 1.0) * 0.55 * melt_t) * melt_fade;
    if final_cov <= 0.003 {
        return [0.0; 4];
    }

    // 4. High-contrast two-tone faceted ice shading (snow-white sunlit ridge + cool slate-grey facet)
    let stem_bevel = (-v_px / (stem_half_w + 0.45).max(0.55)).clamp(-1.0, 1.0);
    let pinna_bevel = (-d_pinna_signed / (rib_half_w + 0.45).max(0.55)).clamp(-1.0, 1.0) * side;
    let barb_bevel =
        (-(b_frac * barb_pitch) / (barb_half_w + 0.35).max(0.45)).clamp(-1.0, 1.0) * b_side;
    let pb_mix = barb_bevel + (pinna_bevel - barb_bevel) * rib_cov.clamp(0.0, 1.0);
    let bevel = pb_mix + (stem_bevel - pb_mix) * stem_cov.clamp(0.0, 1.0);
    let facet_jitter = (g_h - 0.5) * 0.30;
    let lit_t = (0.50 + 0.48 * bevel + facet_jitter).clamp(0.0, 1.0);

    let glint = smoothstep(0.82, 0.99, g_h) * (0.35 + 0.65 * rib_cov.max(barb_cov)) * 0.30;
    let fresh_tip = smoothstep(0.14, 0.0, (u - growth_t).abs())
        * (1.0 - smoothstep(0.96, 1.0, growth_t))
        * 0.16;
    let hi_lift = (glint + fresh_tip).clamp(0.0, 0.42);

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
    let base_r = sec[0] + (pri[0] - sec[0]) * lit_t;
    let base_g = sec[1] + (pri[1] - sec[1]) * lit_t;
    let base_b = sec[2] + (pri[2] - sec[2]) * lit_t;
    let r = (base_r + (1.0 - base_r) * hi_lift).clamp(0.0, 1.0);
    let g = (base_g + (1.0 - base_g) * hi_lift).clamp(0.0, 1.0);
    let b = (base_b + (1.0 - base_b) * hi_lift).clamp(0.0, 1.0);
    let alpha = (final_cov * eff_opacity).clamp(0.0, MAX_FROST_ALPHA);
    [r, g, b, alpha]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frost_ferns_grow_slowly_and_progressively_over_time() {
        let mut sim = FrostSimulationState::new();
        let params = FrostParams::default();
        let rect = [0.0, 0.0, 540.0, 1160.0];
        let input = [FrostScreenInput {
            flock_seed: 1,
            overlay_rect: rect,
            params,
            active: true,
        }];

        sim.step_screens(0.10, &input, &[1]);
        let avg_early: f32 = sim.screens[&1]
            .ferns
            .iter()
            .map(|f| f.growth_t)
            .sum::<f32>()
            / sim.screens[&1].ferns.len() as f32;

        for _ in 0..40 {
            sim.step_screens(0.15, &input, &[1]);
        }
        let avg_later: f32 = sim.screens[&1]
            .ferns
            .iter()
            .map(|f| f.growth_t)
            .sum::<f32>()
            / sim.screens[&1].ferns.len() as f32;

        assert!(
            avg_later > avg_early + 0.25,
            "frost ferns must progressively grow over time (early={avg_early:.3}, later={avg_later:.3})"
        );
    }

    #[test]
    fn frost_growth_and_melt_rates_control_crystallization_and_sublimation() {
        let rect = [0.0, 0.0, 540.0, 1160.0];
        let slow_params = FrostParams {
            growth_rate: 0.15,
            melt_rate: 0.10,
            ..FrostParams::default()
        };
        let fast_params = FrostParams {
            growth_rate: 1.00,
            melt_rate: 1.00,
            ..FrostParams::default()
        };
        let mut slow_sim = FrostSimulationState::new();
        let mut fast_sim = FrostSimulationState::new();

        for _ in 0..16 {
            slow_sim.step_screens(
                0.15,
                &[FrostScreenInput {
                    flock_seed: 1,
                    overlay_rect: rect,
                    params: slow_params,
                    active: true,
                }],
                &[1],
            );
            fast_sim.step_screens(
                0.15,
                &[FrostScreenInput {
                    flock_seed: 1,
                    overlay_rect: rect,
                    params: fast_params,
                    active: true,
                }],
                &[1],
            );
        }

        let slow_growth: f32 = slow_sim.screens[&1].ferns.iter().map(|f| f.growth_t).sum();
        let fast_growth: f32 = fast_sim.screens[&1].ferns.iter().map(|f| f.growth_t).sum();
        assert!(
            fast_growth > slow_growth * 1.6,
            "higher growth_rate must grow frost ferns faster (fast={fast_growth:.2}, slow={slow_growth:.2})"
        );

        // Advance fast_sim through hold into melting and confirm melting occurs and re-nucleates
        let mut saw_melting = false;
        for _ in 0..35 {
            fast_sim.step_screens(
                0.15,
                &[FrostScreenInput {
                    flock_seed: 1,
                    overlay_rect: rect,
                    params: fast_params,
                    active: true,
                }],
                &[1],
            );
            if fast_sim.screens[&1].ferns.iter().any(|f| f.melt_t > 0.25) {
                saw_melting = true;
            }
        }
        assert!(saw_melting, "grown frost ferns must melt and fade out over time");
    }

    #[test]
    fn frost_is_always_translucent_subtle_by_default_and_obvious_at_max() {
        let rect = [0.0, 0.0, 360.0, 640.0];
        let default_params = FrostParams::default();
        let max_params = FrostParams {
            intensity: 1.00,
            translucency: 0.15,
            growth_rate: 1.00,
            size_scale: 1.35,
            ..FrostParams::default()
        };

        let mut def_sim = FrostSimulationState::new();
        let mut max_sim = FrostSimulationState::new();
        for _ in 0..25 {
            def_sim.step_screens(
                0.20,
                &[FrostScreenInput {
                    flock_seed: 1,
                    overlay_rect: rect,
                    params: default_params,
                    active: true,
                }],
                &[1],
            );
            max_sim.step_screens(
                0.20,
                &[FrostScreenInput {
                    flock_seed: 1,
                    overlay_rect: rect,
                    params: max_params,
                    active: true,
                }],
                &[1],
            );
        }

        let mut def_quads = Vec::new();
        let mut max_quads = Vec::new();
        def_sim.emit_frost_quads_for_seed(1, rect, rect, &default_params, 1.0, 0.0, 0.0, &mut def_quads);
        max_sim.emit_frost_quads_for_seed(1, rect, rect, &max_params, 1.0, 0.0, 0.0, &mut max_quads);

        assert!(
            max_quads.len() > def_quads.len() * 2,
            "max intensity should emit more than 2x as many frost fern plumes as subtle default (def={}, max={})",
            def_quads.len(),
            max_quads.len()
        );

        let mut def_peak_a = 0.0_f32;
        let mut def_cov_sum = 0.0_f32;
        for y in (0..640).step_by(6) {
            for x in (0..360).step_by(6) {
                let mut a = 0.0_f32;
                for q in &def_quads {
                    if (x as f32) >= q.rect[0]
                        && (x as f32) <= q.rect[0] + q.rect[2]
                        && (y as f32) >= q.rect[1]
                        && (y as f32) <= q.rect[1] + q.rect[3]
                    {
                        let px_c = evaluate_frost_instance_pixel(x as f32, y as f32, q);
                        def_peak_a = def_peak_a.max(px_c[3]);
                        a = a + px_c[3] * (1.0 - a);
                    }
                }
                def_cov_sum += a;
            }
        }

        let mut max_inst_peak_a = 0.0_f32;
        let mut max_cov_sum = 0.0_f32;
        for y in (0..640).step_by(6) {
            for x in (0..360).step_by(6) {
                let mut a = 0.0_f32;
                for q in &max_quads {
                    if (x as f32) >= q.rect[0]
                        && (x as f32) <= q.rect[0] + q.rect[2]
                        && (y as f32) >= q.rect[1]
                        && (y as f32) <= q.rect[1] + q.rect[3]
                    {
                        let px_c = evaluate_frost_instance_pixel(x as f32, y as f32, q);
                        max_inst_peak_a = max_inst_peak_a.max(px_c[3]);
                        a = a + px_c[3] * (1.0 - a);
                    }
                }
                max_cov_sum += a;
            }
        }

        assert!(
            def_peak_a > 0.08 && def_peak_a <= 0.42,
            "default frost must be subtle & airy translucent (def_peak_a={def_peak_a:.3})"
        );
        assert!(
            max_inst_peak_a <= MAX_FROST_ALPHA + 1e-4 && max_inst_peak_a > 0.55,
            "max frost must remain strictly translucent <= {MAX_FROST_ALPHA} while strong (max_inst_peak_a={max_inst_peak_a:.3})"
        );
        assert!(
            max_cov_sum > def_cov_sum * 3.0,
            "max frost settings must be dramatically more obvious than default (def_cov={def_cov_sum:.1}, max_cov={max_cov_sum:.1})"
        );
    }

    #[test]
    fn frost_per_screen_pinning_pauses_offscreen_and_evicts_distant_pages() {
        let mut sim = FrostSimulationState::new();
        let rect = [0.0, 0.0, 540.0, 1160.0];
        let params = FrostParams::default();

        sim.step_screens(
            1.0,
            &[
                FrostScreenInput {
                    flock_seed: 1,
                    overlay_rect: rect,
                    params,
                    active: true,
                },
                FrostScreenInput {
                    flock_seed: 2,
                    overlay_rect: rect,
                    params,
                    active: false,
                },
            ],
            &[1, 2],
        );
        let p2_t0 = sim.screens[&2].sim_time;
        sim.step_screens(
            1.5,
            &[
                FrostScreenInput {
                    flock_seed: 1,
                    overlay_rect: rect,
                    params,
                    active: true,
                },
                FrostScreenInput {
                    flock_seed: 2,
                    overlay_rect: rect,
                    params,
                    active: false,
                },
            ],
            &[1, 2],
        );
        assert_eq!(sim.screens[&2].sim_time, p2_t0, "paused page 2 frost clock must freeze");
        assert!(sim.screens[&1].sim_time > 2.0, "active page 1 frost clock must advance");

        // Swipe >= 2 pages away from page 1 -> page 1 evicted
        sim.step_screens(
            0.2,
            &[FrostScreenInput {
                flock_seed: 3,
                overlay_rect: rect,
                params,
                active: true,
            }],
            &[2, 3],
        );
        assert!(!sim.screens.contains_key(&1), "unmounted distant page 1 frost must lazy-evict");
        assert!(sim.screens.contains_key(&2));
        assert!(sim.screens.contains_key(&3));
    }

    #[test]
    fn frost_branches_continue_branching_out_from_parent_branch_tips() {
        let mut sim = FrostSimulationState::new();
        let rect = [0.0, 0.0, 540.0, 1160.0];
        let params = FrostParams {
            intensity: 0.70,
            growth_rate: 1.00,
            melt_rate: 0.15,
            ..FrostParams::default()
        };

        // Step until multiple generations of daughter & granddaughter branches sprout off branch ends
        let mut max_gen_seen = 0_u16;
        let mut verified_tip_connections = 0_usize;
        for _ in 0..45 {
            sim.step_screens(
                0.15,
                &[FrostScreenInput {
                    flock_seed: 1,
                    overlay_rect: rect,
                    params,
                    active: true,
                }],
                &[1],
            );
            let ferns = &sim.screens[&1].ferns;
            for f in ferns {
                max_gen_seen = max_gen_seen.max(f.generation);
                if f.generation > 0 && f.parent_branch_id != 0 {
                    if let Some(parent) = ferns.iter().find(|p| p.branch_id == f.parent_branch_id) {
                        let ([tip_x, tip_y], _) =
                            fern_tip_anchor_and_heading(parent, rect[2], rect[3], params.size_scale, 0.94);
                        let dx = f.root_rel[0] - tip_x;
                        let dy = f.root_rel[1] - tip_y;
                        let dist = (dx * dx + dy * dy).sqrt();
                        assert!(
                            dist < 1.0,
                            "child frost branch must sprout directly from the end of its parent branch (dist={dist:.3})"
                        );
                        verified_tip_connections += 1;
                    }
                }
            }
        }

        assert!(
            max_gen_seen >= 2,
            "frost branches must continue branching across multiple generations (max_gen_seen={max_gen_seen})"
        );
        assert!(
            verified_tip_connections >= 8,
            "expected multiple verified parent-tip -> child-root connections, got {verified_tip_connections}"
        );
    }

    #[test]
    fn frost_has_no_fern_count_limit_and_every_drawn_fern_fades_out_slowly_never_abruptly() {
        let mut sim = FrostSimulationState::new();
        let rect = [0.0, 0.0, 540.0, 1160.0];
        let params = FrostParams {
            intensity: 1.00,
            growth_rate: 1.00,
            melt_rate: 0.70,
            ..FrostParams::default()
        };

        let mut last_melt_by_id: HashMap<u32, f32> = HashMap::new();
        let mut peak_ferns = 0_usize;
        let mut naturally_melted_out = 0_usize;

        for _ in 0..160 {
            sim.step_screens(
                0.10,
                &[FrostScreenInput {
                    flock_seed: 1,
                    overlay_rect: rect,
                    params,
                    active: true,
                }],
                &[1],
            );
            let ferns = &sim.screens[&1].ferns;
            peak_ferns = peak_ferns.max(ferns.len());
            let current_ids: std::collections::HashSet<u32> =
                ferns.iter().map(|f| f.branch_id).collect();

            // Any branch_id that disappeared on this step MUST have already reached high `melt_t` (> 0.90),
            // proving zero unmelted or partially-melted frost ferns ever vanish abruptly!
            let vanished: Vec<u32> = last_melt_by_id
                .keys()
                .copied()
                .filter(|id| !current_ids.contains(id))
                .collect();
            for id in vanished {
                let prev_melt = last_melt_by_id.remove(&id).unwrap_or(0.0);
                assert!(
                    prev_melt > 0.90,
                    "frost branch {id} vanished abruptly at melt_t={prev_melt:.3} instead of slowly fading to 1.0!"
                );
                naturally_melted_out += 1;
            }

            for f in ferns {
                last_melt_by_id.insert(f.branch_id, f.melt_t);
            }
        }

        assert!(
            peak_ferns > 30,
            "unbounded branching frost should grow freely across the screen (peak_ferns={peak_ferns})"
        );
        assert!(
            naturally_melted_out >= 5,
            "expected several older frost branches to complete a full slow fade-out to melt_t=1.0 (got {naturally_melted_out})"
        );
    }
}
