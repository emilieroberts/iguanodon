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

//! Stateful top-down 3/4 herd roaming simulation & loop-free analytical 3D-projected creature,
//! footprint track, and billowing dust evaluator for `GlobalHerd` (`mat == 28`) in
//! `shaders/sdf_uber.frag`.
//!
//! Features:
//! - **12 distinct animal species** (defaulting to `Triceratops`):
//!   `Triceratops`, `Camels`, `Brumbies`, `Ostriches`, `PronghornAntelope`, `Zebras`, `Buffalo`,
//!   `Caribou`, `NzSheep`, `Elephants`, `Wildebeests`, and `Giraffes`.
//! - **Cohesive herd ribbon pathing**: an arc-length leader ribbon combines long sweeping loops
//!   with occasional tighter turns and smooth interior curve-backs. Critters occupy stratified
//!   lateral lanes with inner-turn funneling and soft pairwise separation so the herd wheels
//!   organically around tight bends with minimal crossings or collisions.
//! - **Faint species-authentic tracks & kicked-up dust**: footfall-synchronized stride imprints
//!   fade at a user-controlled rate (`track_fade_speed`) while hooves/feet kick up drifting dust
//!   puffs (`dust_amount`) tinted by user-selected track & dust colours.
//! - **Individual herd variation**: each critter varies subtly in body size (including occasional
//!   smaller juveniles/calves/lambs), stride cadence, and coat colouring/markings.

use std::collections::HashMap;

use crate::{
    pack_material_border_and_rot, BorderShaderEffect, SdfPrimitiveInstance, ShaderMaterialId,
};

/// Magic marker stored in `shadow_color.w` of every `GlobalHerd` quad instance.
pub const HERD_QUAD_MAGIC: f32 = 28.0;
/// Sub-kind tag (`shadow_color.z`) for a 3/4 top-down critter quad.
pub const HERD_SUBKIND_CRITTER: f32 = 0.0;
/// Sub-kind tag (`shadow_color.z`) for a ground footprint track quad.
pub const HERD_SUBKIND_TRACK: f32 = 1.0;
/// Sub-kind tag (`shadow_color.z`) for an airborne kicked-up dust puff quad.
pub const HERD_SUBKIND_DUST: f32 = 2.0;

/// Maximum number of critters simulated in a herd.
pub const MAX_CRITTERS: usize = 26;
/// Maximum retained non-overlapping full-stride ground track stamps per screen (supports >65s trails).
pub const MAX_TRACK_STAMPS: usize = 2600;
/// Number of oldest track stamps evicted together as a batch when `MAX_TRACK_STAMPS` is reached.
pub const TRACK_EVICT_BATCH: usize = 96;
/// Smooth tail-fade window (in oldest track slots) applied when track count approaches `MAX_TRACK_STAMPS`.
const TRACK_CAPACITY_FADE_WINDOW: usize = 224;
/// Maximum retained airborne dust puffs per screen.
pub const MAX_DUST_PUFFS: usize = 104;

const RIBBON_CAPACITY: usize = 320;
const RIBBON_STEP_PX: f32 = 6.0;
const PI: f32 = std::f32::consts::PI;
const TAU: f32 = std::f32::consts::TAU;

/// Animal species selector (`0..=18`), defaulting to [`HerdAnimalKind::Triceratops`].
/// Codes `12..=18` represent the 7 Bear variants (`Polar`, `Grizzly`, `Sun`, `Brown`, `Black`,
/// `Panda`, and Andean spectacled `Marmelade` bear where one bear wears a blue dufflecoat & red rain hat).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum HerdAnimalKind {
    #[default]
    Triceratops = 0,
    Camels = 1,
    Brumbies = 2,
    Ostriches = 3,
    PronghornAntelope = 4,
    Zebras = 5,
    Buffalo = 6,
    Caribou = 7,
    NzSheep = 8,
    Elephants = 9,
    Wildebeests = 10,
    Giraffes = 11,
    BearsPolar = 12,
    BearsGrizzly = 13,
    BearsSun = 14,
    BearsBrown = 15,
    BearsBlack = 16,
    BearsPanda = 17,
    BearsMarmelade = 18,
    RedKangaroos = 20,
}

impl HerdAnimalKind {
    #[inline]
    pub fn from_code(code: u8) -> Self {
        match code {
            0 => Self::Triceratops,
            1 => Self::Camels,
            2 => Self::Brumbies,
            3 => Self::Ostriches,
            4 => Self::PronghornAntelope,
            5 => Self::Zebras,
            6 => Self::Buffalo,
            7 => Self::Caribou,
            8 => Self::NzSheep,
            9 => Self::Elephants,
            10 => Self::Wildebeests,
            11 => Self::Giraffes,
            12 => Self::BearsPolar,
            13 => Self::BearsGrizzly,
            14 => Self::BearsSun,
            15 => Self::BearsBrown,
            16 => Self::BearsBlack,
            17 => Self::BearsPanda,
            18 => Self::BearsMarmelade,
            20 => Self::RedKangaroos,
            _ => Self::Triceratops,
        }
    }

    pub const ALL: [Self; 20] = [
        Self::Triceratops,
        Self::Camels,
        Self::Brumbies,
        Self::Ostriches,
        Self::PronghornAntelope,
        Self::Zebras,
        Self::Buffalo,
        Self::Caribou,
        Self::NzSheep,
        Self::Elephants,
        Self::Wildebeests,
        Self::Giraffes,
        Self::BearsPolar,
        Self::BearsGrizzly,
        Self::BearsSun,
        Self::BearsBrown,
        Self::BearsBlack,
        Self::BearsPanda,
        Self::BearsMarmelade,
        Self::RedKangaroos,
    ];

    /// Relative anatomical body scale multiplier for each species.
    #[inline]
    pub fn species_size_mul(self) -> f32 {
        match self {
            Self::Triceratops => 1.12,
            Self::Camels => 1.06,
            Self::Brumbies => 0.98,
            Self::Ostriches => 0.94,
            Self::PronghornAntelope => 0.88,
            Self::Zebras => 0.95,
            Self::Buffalo => 1.10,
            Self::Caribou => 0.98,
            Self::NzSheep => 0.82,
            Self::Elephants => 1.18,
            Self::Wildebeests => 0.97,
            Self::Giraffes => 1.14,
            // Bears matched to real-world relative species sizes:
            Self::BearsPolar => 1.16,
            Self::BearsGrizzly => 1.10,
            Self::BearsSun => 0.74,
            Self::BearsBrown => 1.04,
            Self::BearsBlack => 0.90,
            Self::BearsPanda => 0.96,
            Self::BearsMarmelade => 0.88,
            Self::RedKangaroos => 0.98,
        }
    }

    /// Relative ground roaming speed multiplier for each species (bears are heavier & more lumbering).
    #[inline]
    pub fn species_speed_mul(self) -> f32 {
        match self {
            Self::Triceratops => 0.90,
            Self::Camels => 0.94,
            Self::Brumbies => 1.12,
            Self::Ostriches => 1.16,
            Self::PronghornAntelope => 1.20,
            Self::Zebras => 1.06,
            Self::Buffalo => 0.96,
            Self::Caribou => 1.04,
            Self::NzSheep => 0.92,
            Self::Elephants => 0.84,
            Self::Wildebeests => 1.05,
            Self::Giraffes => 0.98,
            Self::BearsPolar => 0.80,
            Self::BearsGrizzly => 0.84,
            Self::BearsSun => 0.86,
            Self::BearsBrown => 0.83,
            Self::BearsBlack => 0.85,
            Self::BearsPanda => 0.76,
            Self::BearsMarmelade => 0.82,
            Self::RedKangaroos => 1.14,
        }
    }

    /// Normalized stride length relative to `scale_px` (controls gait cycle frequency & track spacing).
    #[inline]
    pub fn stride_length_ratio(self) -> f32 {
        match self {
            Self::Triceratops => 1.32,
            Self::Camels => 1.54,
            Self::Brumbies => 1.72,
            Self::Ostriches => 1.84,
            Self::PronghornAntelope => 1.86,
            Self::Zebras => 1.64,
            Self::Buffalo => 1.48,
            Self::Caribou => 1.58,
            Self::NzSheep => 1.30,
            Self::Elephants => 1.38,
            Self::Wildebeests => 1.58,
            Self::Giraffes => 1.88,
            Self::BearsPolar
            | Self::BearsGrizzly
            | Self::BearsSun
            | Self::BearsBrown
            | Self::BearsBlack
            | Self::BearsPanda
            | Self::BearsMarmelade => 1.28,
            Self::RedKangaroos => 2.15,
        }
    }

    /// Tight 3D local anatomical bounds `(u_back, u_front, v_lat, w_top)` in `scale_px` units
    /// used to project minimal screen-space GPU quads with zero wasted border fragments.
    #[inline]
    pub fn local_bounds_3d(self) -> (f32, f32, f32, f32) {
        match self {
            Self::Triceratops => (1.02, 1.00, 0.48, 0.86),
            Self::Camels => (0.64, 0.94, 0.36, 1.04),
            Self::Brumbies => (1.04, 0.90, 0.36, 1.04),
            Self::Ostriches => (0.54, 0.66, 0.34, 1.16),
            Self::PronghornAntelope => (0.52, 0.82, 0.32, 1.14),
            Self::Zebras => (0.80, 0.86, 0.36, 1.00),
            Self::Buffalo => (0.76, 1.04, 0.48, 0.90),
            Self::Caribou => (0.52, 0.86, 0.40, 1.34),
            Self::NzSheep => (0.52, 0.68, 0.40, 0.76),
            Self::Elephants => (0.72, 1.12, 0.56, 0.86),
            Self::Wildebeests => (0.94, 0.84, 0.42, 0.92),
            Self::Giraffes => (0.76, 0.94, 0.38, 2.02),
            Self::BearsPolar
            | Self::BearsGrizzly
            | Self::BearsSun
            | Self::BearsBrown
            | Self::BearsBlack
            | Self::BearsPanda
            | Self::BearsMarmelade => (0.58, 0.92, 0.44, 0.86),
            Self::RedKangaroos => (1.06, 0.72, 0.34, 1.24),
        }
    }
}

/// Parameters for `GlobalHerd` (`mat == 28`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HerdParams {
    /// Selected herd species (defaults to `Triceratops`).
    pub animal: HerdAnimalKind,
    /// Herd roaming speed (`0.15..=1.00`, default `0.50`).
    pub speed: f32,
    /// Viewer altitude / distance in the air (`0.10..=1.00`, default `0.50`;
    /// lower = closer/larger critters, higher = further up/smaller critters).
    pub viewer_distance: f32,
    /// Amount of dust kicked up behind running critters (`0.00..=1.00`, default `0.50`).
    pub dust_amount: f32,
    /// Number of critters slider (`0.50..=1.70` -> `4..=26` critters, default `1.00` -> `13`).
    pub critter_count_scale: f32,
    /// How fast tracks fade (`0.05..=1.00`, default `0.45`; higher = faster fade).
    pub track_fade_speed: f32,
    /// Ground footprint imprint tint RGB.
    pub track_rgb: [f32; 3],
    /// Airborne kicked-up dust tint RGB.
    pub dust_rgb: [f32; 3],
}

impl Default for HerdParams {
    fn default() -> Self {
        Self {
            animal: HerdAnimalKind::Triceratops,
            speed: 0.50,
            viewer_distance: 0.50,
            dust_amount: 0.50,
            critter_count_scale: 1.00,
            track_fade_speed: 0.45,
            track_rgb: [0.36, 0.28, 0.19],
            dust_rgb: [0.78, 0.67, 0.50],
        }
    }
}

/// Per-screen mounted herd descriptor passed to [`HerdSimulationState::step_screens`].
#[derive(Debug, Clone, Copy)]
pub struct HerdScreenInput {
    pub flock_seed: u32,
    pub overlay_rect: [f32; 4],
    pub params: HerdParams,
    pub active: bool,
}

#[derive(Debug, Clone, Copy, Default)]
struct RibbonSample {
    pos: [f32; 2],
    fwd: [f32; 2],
    curv: f32,
    arc_s: f64,
}

/// Retained simulation record for a single individual critter in the herd.
#[derive(Debug, Clone, Copy)]
pub struct SimCritter {
    /// Ground position `(x, y)` relative to `overlay_rect.xy`.
    pub pos: [f32; 2],
    /// Ground velocity `(vx, vy)` in px/sec.
    pub vel: [f32; 2],
    /// Ground heading angle in radians (`0` = `+X` east, `+PI/2` = `+Y` south).
    pub heading: f32,
    /// Smoothed signed turn lean (`-1.0..+1.0`) for banking and neck bending into curves.
    pub turn_lean: f32,
    /// Wrapped gait stride phase in `[0, TAU)` radians (never loses `f32` precision over long uptime).
    pub gait_phase: f32,
    /// Wrapped phase accumulator for half-stride dust kicks (`0..PI`).
    pub dust_phase: f32,
    /// Wrapped phase accumulator for full-stride ground track stamps (`0..track_period`).
    pub track_phase: f32,
    /// Alternating `0`/`1` bit for left/right dust kicks.
    pub dust_flip_bit: u8,
    /// Alternating `0`/`1` bit for left/right paired track stamps.
    pub track_flip_bit: u8,
    /// Assigned permanent normalized lateral lane (`-1.0..+1.0`, ordered left-to-right).
    pub lane_norm: f32,
    /// Assigned normalized longitudinal rank (`0.0..1.0`, `0` = herd vanguard, `1` = rear).
    pub rank_norm: f32,
    /// Individual size multiplier (`0.68..1.13`, including smaller juveniles).
    pub size_mul: f32,
    /// Individual stride cadence multiplier (`0.91..1.10`).
    pub pace_mul: f32,
    /// Deterministic `[0, 1]` trait seed (coat variant, stripe phase, antler rack, tusk length).
    pub indiv_seed: f32,
    /// Wander oscillation phase.
    pub wander_phase: f32,
}

/// Retained ground track stride stamp on the background (`cos_h`/`sin_h` cached at spawn).
#[derive(Debug, Clone, Copy)]
pub struct SimTrackStamp {
    pub pos: [f32; 2],
    pub cos_h: f32,
    pub sin_h: f32,
    pub size_mul: f32,
    pub age_sec: f32,
    pub animal_code: u8,
    pub stride_flip: f32,
    pub jitter_seed: f32,
}

/// Retained airborne dust puff kicked up by running hooves/feet.
#[derive(Debug, Clone, Copy)]
pub struct SimDustPuff {
    pub pos: [f32; 2],
    pub vel: [f32; 2],
    pub r0_mul: f32,
    pub r1_mul: f32,
    pub age_sec: f32,
    pub max_life_sec: f32,
    pub alpha_peak: f32,
    pub rotation: f32,
    pub seed_f: f32,
}

/// Per-screen retained herd state.
#[derive(Debug, Clone)]
pub struct ScreenHerdState {
    pub leader_pos: [f32; 2],
    pub leader_heading: f32,
    pub leader_curv: f32,
    pub leader_arc_s: f64,
    pub loop_dir_sign: f32,
    ribbon: Vec<RibbonSample>,
    pub critters: Vec<SimCritter>,
    pub tracks: Vec<SimTrackStamp>,
    pub dust: Vec<SimDustPuff>,
    pub sim_time: f32,
    pub rng_counter: u32,
    pub last_size: [f32; 2],
    pub last_animal: HerdAnimalKind,
}

/// Retained multi-screen herd simulation owned by `ApplierSceneGraph`.
#[derive(Debug, Clone, Default)]
pub struct HerdSimulationState {
    pub screens: HashMap<u32, ScreenHerdState>,
}

#[inline]
fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

#[inline]
fn hash01(a: u32, b: u32, seed: u32) -> f32 {
    let h = hash_u32(
        a.wrapping_mul(0x9e37_79b9)
            .wrapping_add(hash_u32(b ^ seed.wrapping_mul(0x85eb_ca6b))),
    );
    (h & 0x00ff_ffff) as f32 * (1.0 / 16_777_215.0)
}

#[inline]
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0).max(1e-5)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn wrap_angle_pi(mut a: f32) -> f32 {
    while a > PI {
        a -= TAU;
    }
    while a < -PI {
        a += TAU;
    }
    a
}

/// Maps `critter_count_scale` (`0.50..=1.70`) to `4..=MAX_CRITTERS` critters (`1.00` -> `13`).
#[inline]
pub fn active_critter_count(critter_count_scale: f32) -> usize {
    let t = ((critter_count_scale.clamp(0.50, 1.70) - 0.50) / 1.20).clamp(0.0, 1.0);
    (4.0 + t * (MAX_CRITTERS as f32 - 4.0)).round() as usize
}

/// Maps `viewer_distance` (`0.10..=1.00`) to relative size scale (`~1.70x` close up -> `1.01x` at 50% -> `0.45x` high altitude).
#[inline]
pub fn viewer_altitude_size_multiplier(viewer_distance: f32) -> f32 {
    let u = ((viewer_distance.clamp(0.10, 1.00) - 0.10) / 0.90).clamp(0.0, 1.0);
    0.45 + 1.25 * (1.0 - u).powf(1.35)
}

/// Maps `track_fade_speed` (`0.05..=1.00`) to track lifetime in seconds
/// (`~65.8s` max lingering -> `~24.0s` at 40% slider -> `~1.8s` quick fade).
#[inline]
pub fn track_lifetime_seconds(track_fade_speed: f32) -> f32 {
    let u = ((track_fade_speed.clamp(0.05, 1.00) - 0.05) / 0.95).clamp(0.0, 1.0);
    1.8 + 64.0 * (1.0 - u).powf(2.30)
}

/// Computes reference critter body scale in pixels for viewport `(vw, vh)` and `params`.
#[inline]
pub fn base_critter_scale_px(vw: f32, vh: f32, params: &HerdParams) -> f32 {
    let min_d = vw.min(vh).max(260.0);
    let base_px = (0.055 * min_d).clamp(17.0, 44.0);
    base_px * params.animal.species_size_mul() * viewer_altitude_size_multiplier(params.viewer_distance)
}

/// Computes herd leader ground speed in pixels/second.
#[inline]
pub fn herd_leader_speed_px_s(vw: f32, vh: f32, params: &HerdParams) -> f32 {
    let min_d = vw.min(vh).max(260.0);
    let u = ((params.speed.clamp(0.15, 1.00) - 0.15) / 0.85).clamp(0.0, 1.0);
    let alt_mul = viewer_altitude_size_multiplier(params.viewer_distance);
    let base_v = 34.0 + 156.0 * u.powf(1.18);
    base_v
        * params.animal.species_speed_mul()
        * (0.68 + 0.32 * alt_mul)
        * (min_d / 420.0).clamp(0.74, 1.90)
}

/// Resolves per-critter `(primary_rgb, accent_rgb)` with natural herd variation for each species.
pub fn resolve_critter_coat_colors(animal: HerdAnimalKind, indiv_seed: f32, id_idx: u32) -> ([f32; 3], [f32; 3]) {
    let h1 = ((indiv_seed * 7.13).fract() + 1.0).fract();
    let h2 = hash01(id_idx, 91, 0x517c);
    let tint = (h2 - 0.5) * 0.08;
    let clamp3 = |c: [f32; 3]| -> [f32; 3] {
        [
            (c[0] + tint).clamp(0.04, 0.98),
            (c[1] + tint * 0.85).clamp(0.04, 0.98),
            (c[2] + tint * 0.70).clamp(0.04, 0.98),
        ]
    };

    match animal {
        HerdAnimalKind::Triceratops => {
            // Olive-sage, bronze-ochre, slate-moss, and terracotta ceratopsian hides + weathered bone/keratin
            let pri = if indiv_seed < 0.34 {
                [0.35, 0.44, 0.29]
            } else if indiv_seed < 0.62 {
                [0.48, 0.39, 0.26]
            } else if indiv_seed < 0.84 {
                [0.33, 0.40, 0.41]
            } else {
                [0.49, 0.34, 0.26]
            };
            let pri_c = clamp3(pri);
            let bone = [
                mix(0.65, 0.76, h1),
                mix(0.58, 0.69, h1),
                mix(0.45, 0.56, h1),
            ];
            let acc = [
                mix(bone[0], pri_c[0], 0.22),
                mix(bone[1], pri_c[1], 0.22),
                mix(bone[2], pri_c[2], 0.20),
            ];
            (pri_c, acc)
        }
        HerdAnimalKind::Camels => {
            // Pale dune cream, golden camel fawn, and warm cinnamon-tan + dark hump wool/tuft
            let pri = [
                mix(0.60, 0.83, indiv_seed),
                mix(0.43, 0.69, indiv_seed),
                mix(0.25, 0.48, indiv_seed),
            ];
            let acc = [
                (pri[0] * 0.64).clamp(0.18, 0.65),
                (pri[1] * 0.58).clamp(0.14, 0.52),
                (pri[2] * 0.54).clamp(0.10, 0.38),
            ];
            (clamp3(pri), acc)
        }
        HerdAnimalKind::Brumbies => {
            // Wild Australian horse coats: bay, chestnut/sorrel, buckskin/palomino, dapple grey, dark seal brown
            if indiv_seed < 0.30 {
                // Rich Bay + black points/mane/tail
                (clamp3([0.53, 0.28, 0.16]), [0.11, 0.10, 0.11])
            } else if indiv_seed < 0.54 {
                // Chestnut + flaxen-copper mane/tail
                (clamp3([0.65, 0.35, 0.18]), [0.80, 0.62, 0.38])
            } else if indiv_seed < 0.74 {
                // Palomino / Buckskin + cream-flaxen or dark mane
                let flaxen = if h1 > 0.45 {
                    [0.92, 0.88, 0.74]
                } else {
                    [0.14, 0.12, 0.11]
                };
                (clamp3([0.79, 0.64, 0.39]), flaxen)
            } else if indiv_seed < 0.89 {
                // Dappled Silver-Grey
                (clamp3([0.76, 0.77, 0.79]), [0.40, 0.42, 0.46])
            } else {
                // Dark Seal Brown / Black Brumby
                (clamp3([0.22, 0.17, 0.14]), [0.09, 0.08, 0.09])
            }
        }
        HerdAnimalKind::Ostriches => {
            // ~55% jet-black & snow-white males, ~45% grey-brown & buff females
            if indiv_seed < 0.55 {
                (clamp3([0.14, 0.14, 0.16]), [0.95, 0.94, 0.91])
            } else {
                (clamp3([0.51, 0.45, 0.37]), [0.84, 0.80, 0.72])
            }
        }
        HerdAnimalKind::PronghornAntelope => {
            // Russet-tan prairie coat + crisp white rump/flank/throat flash
            let pri = [
                mix(0.66, 0.77, indiv_seed),
                mix(0.40, 0.50, indiv_seed),
                mix(0.19, 0.26, indiv_seed),
            ];
            (clamp3(pri), [0.96, 0.95, 0.92])
        }
        HerdAnimalKind::Zebras => {
            // Cream-white coat + jet-black / dark-espresso stripes
            let cream = [
                mix(0.88, 0.95, indiv_seed),
                mix(0.85, 0.93, indiv_seed),
                mix(0.78, 0.89, indiv_seed),
            ];
            let stripe = if h1 < 0.72 {
                [0.10, 0.10, 0.11]
            } else {
                [0.20, 0.15, 0.12]
            };
            (cream, stripe)
        }
        HerdAnimalKind::Buffalo => {
            // Charcoal-black to dark chocolate-umber hide + weathered pale-grey horn boss
            let pri = [
                mix(0.17, 0.29, indiv_seed),
                mix(0.15, 0.22, indiv_seed),
                mix(0.15, 0.18, indiv_seed),
            ];
            let horn = [
                mix(0.56, 0.68, h1),
                mix(0.54, 0.65, h1),
                mix(0.49, 0.60, h1),
            ];
            (clamp3(pri), horn)
        }
        HerdAnimalKind::Caribou => {
            // Tundra clove-brown / ash-taupe body + creamy-white neck cape & rump
            let pri = [
                mix(0.42, 0.55, indiv_seed),
                mix(0.34, 0.46, indiv_seed),
                mix(0.26, 0.37, indiv_seed),
            ];
            let cape = [
                mix(0.87, 0.94, h1),
                mix(0.84, 0.92, h1),
                mix(0.77, 0.86, h1),
            ];
            (clamp3(pri), cape)
        }
        HerdAnimalKind::NzSheep => {
            // Fluffy white/cream/oatmeal NZ wool flock + ~12% rare black-fleeced sheep!
            if indiv_seed > 0.88 {
                (clamp3([0.23, 0.21, 0.21]), [0.14, 0.13, 0.13])
            } else {
                let wool = [
                    mix(0.86, 0.96, indiv_seed),
                    mix(0.83, 0.95, indiv_seed),
                    mix(0.75, 0.90, indiv_seed),
                ];
                (wool, [0.50, 0.45, 0.42])
            }
        }
        HerdAnimalKind::Elephants => {
            // Weathered slate-grey to dusty savanna earth-grey hide + warm ivory tusks
            let pri = [
                mix(0.40, 0.53, indiv_seed),
                mix(0.41, 0.49, indiv_seed),
                mix(0.42, 0.46, h1),
            ];
            (clamp3(pri), [0.94, 0.91, 0.80])
        }
        HerdAnimalKind::Wildebeests => {
            // Silvery blue-slate to dark brindle-umber coat + black mane/beard/horns
            let pri = [
                mix(0.28, 0.39, indiv_seed),
                mix(0.27, 0.40, indiv_seed),
                mix(0.27, 0.44, indiv_seed),
            ];
            (clamp3(pri), [0.12, 0.11, 0.12])
        }
        HerdAnimalKind::Giraffes => {
            // Golden cream-buff reticulated network + rich Masai/chestnut-sienna patches
            let pri = [
                mix(0.85, 0.95, indiv_seed),
                mix(0.71, 0.83, indiv_seed),
                mix(0.45, 0.58, indiv_seed),
            ];
            let spots = [
                mix(0.40, 0.58, h1),
                mix(0.20, 0.32, h1),
                mix(0.09, 0.15, h1),
            ];
            (clamp3(pri), spots)
        }
        HerdAnimalKind::BearsPolar => {
            // Arctic ivory-cream polar bear coat + black nose & paw pads
            let pri = [
                mix(0.90, 0.96, indiv_seed),
                mix(0.88, 0.94, indiv_seed),
                mix(0.80, 0.88, indiv_seed),
            ];
            (pri, [0.13, 0.13, 0.15])
        }
        HerdAnimalKind::BearsGrizzly => {
            // Grizzled brown coat + silver-tipped dorsal fur sheen & pale muzzle
            let pri = [
                mix(0.42, 0.53, indiv_seed),
                mix(0.29, 0.38, indiv_seed),
                mix(0.18, 0.25, indiv_seed),
            ];
            let grizzle = [
                mix(0.64, 0.74, h1),
                mix(0.57, 0.67, h1),
                mix(0.47, 0.57, h1),
            ];
            (clamp3(pri), grizzle)
        }
        HerdAnimalKind::BearsSun => {
            // Sleek tropical jet-black sun bear + bright golden-orange chest U-crescent & snout
            let pri = [
                mix(0.12, 0.17, indiv_seed),
                mix(0.11, 0.15, indiv_seed),
                mix(0.12, 0.16, indiv_seed),
            ];
            let sun_bib = [
                mix(0.86, 0.95, h1),
                mix(0.58, 0.69, h1),
                mix(0.20, 0.30, h1),
            ];
            (pri, sun_bib)
        }
        HerdAnimalKind::BearsBrown => {
            // Rich russet-to-chocolate woodland brown bear + warm tan muzzle
            let pri = [
                mix(0.45, 0.59, indiv_seed),
                mix(0.27, 0.37, indiv_seed),
                mix(0.14, 0.21, indiv_seed),
            ];
            (clamp3(pri), [0.67, 0.51, 0.35])
        }
        HerdAnimalKind::BearsBlack => {
            // Forest charcoal-black bear + contrasting warm cinnamon-tan snout
            let pri = [
                mix(0.13, 0.19, indiv_seed),
                mix(0.12, 0.17, indiv_seed),
                mix(0.13, 0.18, indiv_seed),
            ];
            (pri, [0.64, 0.48, 0.32])
        }
        HerdAnimalKind::BearsPanda => {
            // Plump snow-white giant panda + jet-black legs, shoulder saddle, ears & eye patches
            let wool_white = [
                mix(0.91, 0.96, indiv_seed),
                mix(0.90, 0.95, indiv_seed),
                mix(0.86, 0.92, indiv_seed),
            ];
            (wool_white, [0.10, 0.10, 0.12])
        }
        HerdAnimalKind::BearsMarmelade => {
            // Andean spectacled bears (dark chocolate-black + golden-cream eye spectacles & muzzle)
            let pri = [
                mix(0.17, 0.24, indiv_seed),
                mix(0.13, 0.18, indiv_seed),
                mix(0.11, 0.15, indiv_seed),
            ];
            let spectacles = [
                mix(0.86, 0.93, h1),
                mix(0.77, 0.85, h1),
                mix(0.58, 0.68, h1),
            ];
            (clamp3(pri), spectacles)
        }
        HerdAnimalKind::RedKangaroos => {
            // Outback Red Kangaroos: rich brick-terracotta rufous boomers & warm rufous-fawn flyers + pale cream chest/belly
            let pri = if indiv_seed < 0.62 {
                [
                    mix(0.67, 0.79, indiv_seed),
                    mix(0.30, 0.40, indiv_seed),
                    mix(0.16, 0.23, h1),
                ]
            } else {
                // Dusty smoky blue-rufous flyers (female Red Kangaroos often have blue-grey-russet coats)
                [
                    mix(0.55, 0.66, h1),
                    mix(0.41, 0.48, h1),
                    mix(0.35, 0.42, h1),
                ]
            };
            let cream = [
                mix(0.85, 0.92, h1),
                mix(0.79, 0.86, h1),
                mix(0.67, 0.76, h1),
            ];
            (clamp3(pri), cream)
        }
    }
}

/// Evaluates gait bounce height (`0.0..0.24` in normalized `scale_px` units) for species & phase.
#[inline]
pub fn species_gait_bounce(animal: HerdAnimalKind, phase: f32) -> f32 {
    match animal {
        HerdAnimalKind::Triceratops => 0.032 * (phase * 2.0).sin().abs(),
        HerdAnimalKind::Camels => 0.036 * (phase * 2.0).sin().abs(),
        HerdAnimalKind::Brumbies => 0.068 * phase.sin().max(0.0),
        HerdAnimalKind::Ostriches => 0.060 * (phase * 2.0).sin().abs(),
        HerdAnimalKind::PronghornAntelope => 0.092 * phase.sin().max(0.0),
        HerdAnimalKind::Zebras => 0.062 * phase.sin().max(0.0),
        HerdAnimalKind::Buffalo => 0.052 * phase.sin().max(0.0),
        HerdAnimalKind::Caribou => 0.054 * (phase * 2.0).sin().abs(),
        HerdAnimalKind::NzSheep => 0.076 * (phase * 2.0).sin().max(0.0),
        HerdAnimalKind::Elephants => 0.022 * (phase * 2.0).sin().abs(),
        HerdAnimalKind::Wildebeests => 0.066 * (phase + 0.35).sin().max(0.0),
        HerdAnimalKind::Giraffes => 0.105 * phase.sin().max(0.0),
        HerdAnimalKind::BearsPolar
        | HerdAnimalKind::BearsGrizzly
        | HerdAnimalKind::BearsSun
        | HerdAnimalKind::BearsBrown
        | HerdAnimalKind::BearsBlack
        | HerdAnimalKind::BearsPanda
        | HerdAnimalKind::BearsMarmelade => 0.038 * (phase * 2.0).sin().abs(),
        HerdAnimalKind::RedKangaroos => 0.22 * phase.sin().max(0.0),
    }
}

impl ScreenHerdState {
    pub fn new(flock_seed: u32, vw: f32, vh: f32, params: &HerdParams) -> Self {
        let w = vw.max(240.0);
        let h = vh.max(240.0);
        let s0 = flock_seed.wrapping_add(0x9e37);
        let start_ang = hash01(1, 2, s0) * TAU;
        let start_x = w * (0.36 + 0.28 * hash01(3, 4, s0));
        let start_y = h * (0.36 + 0.28 * hash01(5, 6, s0));
        let loop_sgn = if hash01(7, 8, s0) < 0.5 { 1.0 } else { -1.0 };

        let mut state = Self {
            leader_pos: [start_x, start_y],
            leader_heading: start_ang,
            leader_curv: 0.002 * loop_sgn,
            leader_arc_s: 0.0,
            loop_dir_sign: loop_sgn,
            ribbon: Vec::with_capacity(RIBBON_CAPACITY),
            critters: Vec::with_capacity(MAX_CRITTERS),
            tracks: Vec::with_capacity(MAX_TRACK_STAMPS),
            dust: Vec::with_capacity(MAX_DUST_PUFFS),
            sim_time: 0.0,
            rng_counter: s0.wrapping_mul(17).wrapping_add(1),
            last_size: [w, h],
            last_animal: params.animal,
        };

        state.ribbon.push(RibbonSample {
            pos: state.leader_pos,
            fwd: [start_ang.cos(), start_ang.sin()],
            curv: state.leader_curv,
            arc_s: 0.0,
        });

        // Pre-advance the leader ribbon so trailing echelons immediately sit along a real curved path
        for _ in 0..95 {
            state.advance_leader_only(0.032, w, h, params, flock_seed);
        }

        state.seed_critters(flock_seed, w, h, params);

        // Pre-roll 2.2 seconds of full herd motion so frame 0 already has natural spacing, tracks & dust
        for _ in 0..70 {
            state.step(0.032, w, h, params, flock_seed);
        }
        state
    }

    fn seed_critters(&mut self, flock_seed: u32, vw: f32, vh: f32, params: &HerdParams) {
        self.critters.clear();
        let ref_scale = base_critter_scale_px(vw, vh, params);
        let spd = herd_leader_speed_px_s(vw, vh, params);

        // Generate all `MAX_CRITTERS` slots with stable stratified lateral lanes so adjusting
        // "Number of Critters" smoothly adds/removes trailing/flanking members without shuffling!
        for i in 0..MAX_CRITTERS {
            let id = i as u32;
            let rank_norm = (i as f32) / ((MAX_CRITTERS - 1).max(1) as f32);
            // Stratified golden-ratio lateral lane mapped deterministically so neighbors in rank
            // sit staggered side-by-side without overlapping at the exact same `(lag, lane)`.
            let golden_u = ((id as f32 * 0.618_034 + hash01(id, 11, flock_seed) * 0.14).fract()) * 2.0 - 1.0;
            // Taper herd width at the very front (lead matriarch/stallion) and slightly at the tail
            let env = (0.32 + 0.68 * (rank_norm * PI * 0.88 + 0.18).sin()).clamp(0.28, 1.0);
            let lane_norm = (golden_u * env).clamp(-1.0, 1.0);

            let juv_roll = hash01(id, 21, flock_seed);
            let size_mul = if i > 0 && juv_roll < 0.22 {
                // Juvenile / calf / lamb / foal
                mix(0.68, 0.82, hash01(id, 22, flock_seed))
            } else {
                mix(0.90, 1.13, hash01(id, 23, flock_seed))
            };
            let pace_mul = mix(0.92, 1.09, hash01(id, 24, flock_seed));
            let indiv_seed = hash01(id, 25, flock_seed);
            let gait_phase = hash01(id, 26, flock_seed) * TAU;
            let wander_phase = hash01(id, 27, flock_seed) * TAU;

            let lag_px = (id as f32) * ref_scale * 0.92;
            let herd_half_w = ref_scale * 2.6;
            let sample = self.sample_ribbon(self.leader_arc_s - (lag_px as f64));
            let right = [-sample.fwd[1], sample.fwd[0]];
            let px = sample.pos[0] + right[0] * (lane_norm * herd_half_w);
            let py = sample.pos[1] + right[1] * (lane_norm * herd_half_w);
            let heading = sample.fwd[1].atan2(sample.fwd[0]);
            let init_track_period = if params.animal == HerdAnimalKind::RedKangaroos {
                TAU
            } else {
                PI * 1.65
            };

            self.critters.push(SimCritter {
                pos: [px, py],
                vel: [sample.fwd[0] * spd, sample.fwd[1] * spd],
                heading,
                turn_lean: 0.0,
                gait_phase: gait_phase.rem_euclid(TAU),
                dust_phase: gait_phase.rem_euclid(PI),
                track_phase: gait_phase.rem_euclid(init_track_period),
                dust_flip_bit: (id & 1) as u8,
                track_flip_bit: (id & 1) as u8,
                lane_norm,
                rank_norm,
                size_mul,
                pace_mul,
                indiv_seed,
                wander_phase,
            });
        }
    }

    fn sample_ribbon(&self, target_s: f64) -> RibbonSample {
        if self.ribbon.is_empty() {
            return RibbonSample {
                pos: self.leader_pos,
                fwd: [self.leader_heading.cos(), self.leader_heading.sin()],
                curv: self.leader_curv,
                arc_s: self.leader_arc_s,
            };
        }
        let n = self.ribbon.len();
        if target_s >= self.ribbon[n - 1].arc_s {
            return self.ribbon[n - 1];
        }
        if target_s <= self.ribbon[0].arc_s {
            let first = self.ribbon[0];
            let ds = (first.arc_s - target_s) as f32;
            return RibbonSample {
                pos: [
                    first.pos[0] - first.fwd[0] * ds,
                    first.pos[1] - first.fwd[1] * ds,
                ],
                ..first
            };
        }
        // Binary search by `arc_s`
        let mut lo = 0usize;
        let mut hi = n - 1;
        while lo + 1 < hi {
            let mid = (lo + hi) >> 1;
            if self.ribbon[mid].arc_s <= target_s {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let a = self.ribbon[lo];
        let b = self.ribbon[hi];
        let span = (b.arc_s - a.arc_s).max(1e-6);
        let t = (((target_s - a.arc_s) / span) as f32).clamp(0.0, 1.0);
        let fx = mix(a.fwd[0], b.fwd[0], t);
        let fy = mix(a.fwd[1], b.fwd[1], t);
        let fl = (fx * fx + fy * fy).sqrt().max(1e-5);
        RibbonSample {
            pos: [mix(a.pos[0], b.pos[0], t), mix(a.pos[1], b.pos[1], t)],
            fwd: [fx / fl, fy / fl],
            curv: mix(a.curv, b.curv, t),
            arc_s: target_s,
        }
    }

    fn advance_leader_only(
        &mut self,
        dt: f32,
        vw: f32,
        vh: f32,
        params: &HerdParams,
        flock_seed: u32,
    ) {
        let min_d = vw.min(vh).max(260.0);
        let ref_scale = base_critter_scale_px(vw, vh, params);
        let base_spd = herd_leader_speed_px_s(vw, vh, params);

        // Minimum safe herd turn radius scales with critter scale so tight turns still wheel cleanly
        let r_min = (0.165 * min_d).max(ref_scale * 2.45);
        let max_curv = 1.0 / r_min;
        let r_long = (0.44 * min_d).max(ref_scale * 5.2);

        let seed_ph = hash01(flock_seed, 77, 0x1234) * TAU;
        let s_norm_f64 = self.leader_arc_s / (min_d as f64);
        let s_norm = (s_norm_f64.rem_euclid(10_000.0 * (TAU as f64))) as f32;

        // 1. Long sweeping S-curves and grand looping arcs
        let k_long = (0.95 / r_long)
            * ((s_norm * 1.45 + seed_ph).sin() + 0.58 * (s_norm * 0.63 - seed_ph * 0.7).cos());

        // 2. Occasional tighter herd turns (smooth raised-cosine pulse every ~2.1 * min_d of travel)
        let turn_period = 2.15_f64;
        let cyc = (s_norm_f64 / turn_period).floor() as u32;
        let u_turn = (s_norm_f64 / turn_period).fract() as f32;
        let pulse_center = 0.42 + 0.20 * hash01(cyc, 51, flock_seed);
        let pulse_half_w = 0.17;
        let pulse_d = ((u_turn - pulse_center).abs() / pulse_half_w).clamp(0.0, 1.0);
        let pulse_env = 0.5 * (1.0 + (pulse_d * PI).cos()); // C^1 smooth 1 at center, 0 outside
        let pulse_sgn = if hash01(cyc, 52, flock_seed) < 0.5 {
            1.0
        } else {
            -1.0
        };
        let k_tight = pulse_sgn * pulse_env * (0.78 * max_curv);

        // 3. Smooth arena loop-back steering with periodic off-screen migration excursions:
        // Every ~6.8 screen-widths of travel, the herd runs completely off an edge of the screen
        // for a short while before arcing back onto the screen from a fresh angle!
        let ex_period = 6.8_f64;
        let ex_cyc = (s_norm_f64 / ex_period).floor() as u32;
        let ex_u = (s_norm_f64 / ex_period).fract() as f32;
        let ex_env = smoothstep(0.54, 0.62, ex_u) * (1.0 - smoothstep(0.83, 0.91, ex_u));
        let ex_ang = hash01(ex_cyc, 61, flock_seed) * TAU;

        let cx = vw * 0.5 + ex_ang.cos() * (vw * 0.56 + min_d * 0.52) * ex_env;
        let cy = vh * 0.5 + ex_ang.sin() * (vh * 0.52 + min_d * 0.46) * ex_env;
        let rx = (vw * 0.36).max(80.0);
        let ry = (vh * 0.36).max(80.0);
        let nx = (self.leader_pos[0] - cx) / rx;
        let ny = (self.leader_pos[1] - cy) / ry;
        let rad_norm = (nx * nx + ny * ny).sqrt();

        let fwd = [self.leader_heading.cos(), self.leader_heading.sin()];
        let mut k_arena = 0.0;
        if rad_norm > 0.72 {
            let to_center_ang = (cy - self.leader_pos[1]).atan2(cx - self.leader_pos[0]);
            let mut diff = wrap_angle_pi(to_center_ang - self.leader_heading);
            // When heading nearly straight outward (`|diff| > 2.35`), bias by persistent `loop_dir_sign`
            // so the leader commits to a continuous sweeping loop instead of oscillating!
            if diff.abs() > 2.30 {
                diff = self.loop_dir_sign * diff.abs();
            } else if diff.abs() > 0.35 {
                self.loop_dir_sign = diff.signum();
            }
            let outward_dot = (nx * fwd[0] + ny * fwd[1]) / rad_norm.max(1e-4);
            let urgency = smoothstep(0.72, 1.32, rad_norm) * (0.45 + 0.55 * outward_dot.max(0.0));
            k_arena = (diff * 2.1 / r_min) * urgency;
        }

        let target_curv = (k_long + k_tight + k_arena).clamp(-max_curv, max_curv);
        let curv_blend = (dt * 3.4).clamp(0.0, 1.0);
        self.leader_curv = mix(self.leader_curv, target_curv, curv_blend);

        // Herds naturally ease pace slightly (~16%) while wheeling through tight turns
        let turn_load = (self.leader_curv.abs() / max_curv.max(1e-4)).clamp(0.0, 1.0);
        let eff_spd = base_spd * (1.0 - 0.16 * turn_load);
        let ds = eff_spd * dt;

        self.leader_heading = wrap_angle_pi(self.leader_heading + self.leader_curv * ds);
        let n_fwd = [self.leader_heading.cos(), self.leader_heading.sin()];
        self.leader_pos[0] += n_fwd[0] * ds;
        self.leader_pos[1] += n_fwd[1] * ds;
        self.leader_arc_s += ds as f64;

        let should_push = self
            .ribbon
            .last()
            .map(|last| (self.leader_arc_s - last.arc_s) >= (RIBBON_STEP_PX as f64))
            .unwrap_or(true);
        if should_push {
            if self.ribbon.len() >= RIBBON_CAPACITY {
                self.ribbon.remove(0);
            }
            self.ribbon.push(RibbonSample {
                pos: self.leader_pos,
                fwd: n_fwd,
                curv: self.leader_curv,
                arc_s: self.leader_arc_s,
            });
        }
    }

    pub fn step(
        &mut self,
        dt_raw: f32,
        vw: f32,
        vh: f32,
        params: &HerdParams,
        flock_seed: u32,
    ) {
        let w = vw.max(240.0);
        let h = vh.max(240.0);
        if (w - self.last_size[0]).abs() > 160.0 || (h - self.last_size[1]).abs() > 160.0 {
            let sx = w / self.last_size[0].max(1.0);
            let sy = h / self.last_size[1].max(1.0);
            self.leader_pos[0] *= sx;
            self.leader_pos[1] *= sy;
            for r in &mut self.ribbon {
                r.pos[0] *= sx;
                r.pos[1] *= sy;
            }
            for c in &mut self.critters {
                c.pos[0] *= sx;
                c.pos[1] *= sy;
            }
            for tr in &mut self.tracks {
                tr.pos[0] *= sx;
                tr.pos[1] *= sy;
            }
            for d in &mut self.dust {
                d.pos[0] *= sx;
                d.pos[1] *= sy;
            }
            self.last_size = [w, h];
        }
        if self.last_animal != params.animal {
            let new_period = if params.animal == HerdAnimalKind::RedKangaroos {
                TAU
            } else {
                PI * 1.65
            };
            for c in &mut self.critters {
                c.track_phase = c.track_phase.rem_euclid(new_period);
            }
            self.last_animal = params.animal;
        }

        let dt_total = dt_raw.clamp(0.0, 0.10);
        if dt_total <= 1e-5 {
            return;
        }
        let steps = ((dt_total / 0.024).ceil() as usize).clamp(1, 5);
        let dt = dt_total / (steps as f32);

        let active_n = active_critter_count(params.critter_count_scale);
        let ref_scale = base_critter_scale_px(w, h, params);
        let base_spd = herd_leader_speed_px_s(w, h, params);
        let max_track_life = track_lifetime_seconds(params.track_fade_speed);

        for _ in 0..steps {
            self.sim_time = (self.sim_time + dt).rem_euclid(TAU * 4096.0);
            self.advance_leader_only(dt, w, h, params, flock_seed);

            // Age & prune tracks and dust puffs
            for tr in &mut self.tracks {
                tr.age_sec += dt;
            }
            self.tracks.retain(|tr| tr.age_sec < max_track_life);

            for dp in &mut self.dust {
                dp.age_sec += dt;
                let drag = (1.0 - dt * 1.9).clamp(0.5, 1.0);
                dp.vel[0] *= drag;
                dp.vel[1] *= drag;
                dp.pos[0] += dp.vel[0] * dt;
                dp.pos[1] += dp.vel[1] * dt;
            }
            self.dust.retain(|dp| dp.age_sec < dp.max_life_sec);

            // Compute desired herd ribbon slots + pairwise separation across active critters
            let count_spread = ((active_n as f32) / 12.0).sqrt().clamp(0.72, 1.48);
            let herd_half_w = ref_scale * 2.45 * count_spread;
            let rank_stride_px = ref_scale * 0.94;

            let prev_positions: Vec<([f32; 2], f32)> = self
                .critters
                .iter()
                .take(active_n)
                .map(|c| (c.pos, ref_scale * c.size_mul))
                .collect();

            for i in 0..active_n {
                let mut c = self.critters[i];
                let my_scale = ref_scale * c.size_mul;

                // Gentle individual longitudinal & lateral breathe so formation looks organic
                let surge = (self.sim_time * 0.62 * c.pace_mul + c.wander_phase).sin()
                    * (ref_scale * 0.34);
                let lat_wander = (self.sim_time * 0.48 + c.wander_phase * 1.7).cos()
                    * (ref_scale * 0.22);

                let lag_px = ((i as f32) * rank_stride_px - surge).max(0.0);
                let sample = self.sample_ribbon(self.leader_arc_s - (lag_px as f64));
                let right = [-sample.fwd[1], sample.fwd[0]];

                // Inner-turn funneling: compress lateral offset on the inside of tight turns so
                // parallel offsets (`1 - curv * lat`) never fold backward or cross!
                let raw_lat = c.lane_norm * herd_half_w + lat_wander;
                let inside_prod = sample.curv * raw_lat;
                let eff_lat = if inside_prod > 0.18 {
                    let max_inside = 0.56 / sample.curv.abs().max(1e-4);
                    let compressed = 0.18 / sample.curv.abs()
                        + (raw_lat.abs() - 0.18 / sample.curv.abs()) * 0.42;
                    raw_lat.signum() * compressed.min(max_inside)
                } else {
                    raw_lat
                };

                let target_x = sample.pos[0] + right[0] * eff_lat;
                let target_y = sample.pos[1] + right[1] * eff_lat;

                // Spring pursuit toward moving ribbon slot + ribbon forward carrier velocity
                let err_x = target_x - c.pos[0];
                let err_y = target_y - c.pos[1];
                let k_pull = 2.65;
                let mut des_vx = sample.fwd[0] * base_spd * (0.94 + 0.10 * (c.pace_mul - 1.0)) + err_x * k_pull;
                let mut des_vy = sample.fwd[1] * base_spd * (0.94 + 0.10 * (c.pace_mul - 1.0)) + err_y * k_pull;

                // Soft pairwise collision-avoidance separation against neighboring herd critters
                let mut sep_x = 0.0f32;
                let mut sep_y = 0.0f32;
                for (j, &(other_pos, other_scale)) in prev_positions.iter().enumerate() {
                    if j == i {
                        continue;
                    }
                    let dx = c.pos[0] - other_pos[0];
                    let dy = c.pos[1] - other_pos[1];
                    let d2 = dx * dx + dy * dy;
                    let min_sep = (my_scale + other_scale) * 1.12;
                    if d2 < min_sep * min_sep && d2 > 1e-4 {
                        let d = d2.sqrt();
                        let push = ((min_sep - d) / min_sep) * base_spd * 1.85;
                        sep_x += (dx / d) * push;
                        sep_y += (dy / d) * push;
                    }
                }
                des_vx += sep_x;
                des_vy += sep_y;

                // Clamp critter speed to a natural running range `[0.45..1.42] * base_spd`
                let des_spd = (des_vx * des_vx + des_vy * des_vy).sqrt();
                let min_v = base_spd * 0.45;
                let max_v = base_spd * 1.42;
                if des_spd > max_v && des_spd > 1e-4 {
                    des_vx *= max_v / des_spd;
                    des_vy *= max_v / des_spd;
                } else if des_spd < min_v && des_spd > 1e-4 {
                    des_vx *= min_v / des_spd;
                    des_vy *= min_v / des_spd;
                }

                let vel_blend = (dt * 6.2).clamp(0.0, 1.0);
                c.vel[0] = mix(c.vel[0], des_vx, vel_blend);
                c.vel[1] = mix(c.vel[1], des_vy, vel_blend);
                c.pos[0] += c.vel[0] * dt;
                c.pos[1] += c.vel[1] * dt;

                let cur_spd = (c.vel[0] * c.vel[0] + c.vel[1] * c.vel[1]).sqrt();
                if cur_spd > 3.0 {
                    let vel_ang = c.vel[1].atan2(c.vel[0]);
                    let ang_err = wrap_angle_pi(vel_ang - c.heading);
                    let max_turn_step = 4.6 * dt;
                    let step_ang = ang_err.clamp(-max_turn_step, max_turn_step);
                    let prev_h = c.heading;
                    c.heading = wrap_angle_pi(c.heading + step_ang);
                    let omega = wrap_angle_pi(c.heading - prev_h) / dt.max(1e-4);
                    let target_lean = (omega * 0.28).clamp(-0.85, 0.85);
                    c.turn_lean = mix(c.turn_lean, target_lean, (dt * 7.5).clamp(0.0, 1.0));
                }

                // Advance wrapped running stride cycle proportional to ground distance covered
                let stride_px = (my_scale * params.animal.stride_length_ratio()).max(10.0);
                let d_phase = (cur_spd * dt / stride_px) * TAU;
                c.gait_phase = (c.gait_phase + d_phase).rem_euclid(TAU);
                c.track_phase += d_phase;
                c.dust_phase += d_phase;

                let margin = my_scale * 2.2 + 24.0;
                let on_canvas = c.pos[0] >= -margin
                    && c.pos[0] <= w + margin
                    && c.pos[1] >= -margin
                    && c.pos[1] <= h + margin;

                // Full-stride paired track stamping (or once per hop cycle for Red Kangaroos)
                // with chronological crowd refresh and oldest-batch capacity eviction
                let track_period = if params.animal == HerdAnimalKind::RedKangaroos {
                    TAU
                } else {
                    PI * 1.65
                };
                if c.track_phase >= track_period {
                    c.track_phase = c.track_phase.rem_euclid(track_period);
                    let tr_flip = if c.track_flip_bit == 0 { 1.0 } else { -1.0 };
                    c.track_flip_bit ^= 1;
                    if on_canvas {
                        self.rng_counter = self.rng_counter.wrapping_add(1);
                        let rng_id = self.rng_counter;
                        let cf = c.heading.cos();
                        let sf = c.heading.sin();
                        let stamp_x = c.pos[0] - cf * (my_scale * 0.14);
                        let stamp_y = c.pos[1] - sf * (my_scale * 0.14);
                        let animal_u8 = params.animal as u8;

                        // Refresh nearby recent track in crowded herd lanes while moving it to the
                        // newest end of `self.tracks` so `tracks` stays strictly ordered oldest -> newest.
                        let min_d2 = (my_scale * 0.24) * (my_scale * 0.24);
                        let scan_start = self.tracks.len().saturating_sub(28);
                        let mut hit_idx = None;
                        for (offset, existing) in self.tracks[scan_start..].iter().enumerate() {
                            let dx = existing.pos[0] - stamp_x;
                            let dy = existing.pos[1] - stamp_y;
                            if existing.animal_code == animal_u8 && (dx * dx + dy * dy) < min_d2 {
                                hit_idx = Some(scan_start + offset);
                                break;
                            }
                        }
                        if let Some(idx) = hit_idx {
                            let mut refreshed = self.tracks.remove(idx);
                            refreshed.pos = [stamp_x, stamp_y];
                            refreshed.cos_h = cf;
                            refreshed.sin_h = sf;
                            refreshed.size_mul = refreshed.size_mul.max(c.size_mul);
                            refreshed.age_sec = 0.0;
                            refreshed.stride_flip = tr_flip;
                            self.tracks.push(refreshed);
                        } else {
                            if self.tracks.len() >= MAX_TRACK_STAMPS {
                                let evict_n = TRACK_EVICT_BATCH.min(self.tracks.len());
                                self.tracks.drain(0..evict_n);
                            }
                            self.tracks.push(SimTrackStamp {
                                pos: [stamp_x, stamp_y],
                                cos_h: cf,
                                sin_h: sf,
                                size_mul: c.size_mul,
                                age_sec: 0.0,
                                animal_code: animal_u8,
                                stride_flip: tr_flip,
                                jitter_seed: hash01(rng_id, 3, flock_seed),
                            });
                        }
                    }
                }

                if c.dust_phase >= PI {
                    c.dust_phase = c.dust_phase.rem_euclid(PI);
                    let flip = if c.dust_flip_bit == 0 { 1.0 } else { -1.0 };
                    c.dust_flip_bit ^= 1;

                    if on_canvas {
                        self.rng_counter = self.rng_counter.wrapping_add(1);
                        let rng_id = self.rng_counter;
                        let cf = c.heading.cos();
                        let sf = c.heading.sin();

                        // Kick up dust puffs according to `params.dust_amount`
                        let dust_amt = params.dust_amount.clamp(0.0, 1.0);
                        if dust_amt > 0.015 {
                            let turn_boost = 1.0 + 0.45 * c.turn_lean.abs();
                            let spawn_prob = ((0.22 + 0.78 * dust_amt) * turn_boost).clamp(0.0, 1.0);
                            if hash01(rng_id, 7, flock_seed) <= spawn_prob {
                                let puffs = if dust_amt > 0.72 && hash01(rng_id, 8, flock_seed) < 0.55 {
                                    2
                                } else {
                                    1
                                };
                                for p_i in 0..puffs {
                                    let sub_seed = rng_id.wrapping_mul(3).wrapping_add(p_i);
                                    let side = flip * (0.14 + 0.18 * hash01(sub_seed, 11, flock_seed));
                                    let back = 0.24 + 0.26 * hash01(sub_seed, 12, flock_seed);
                                    let px = c.pos[0] - cf * (my_scale * back) - sf * (my_scale * side);
                                    let py = c.pos[1] - sf * (my_scale * back) + cf * (my_scale * side);

                                    let kick_spd = cur_spd * (0.14 + 0.16 * hash01(sub_seed, 13, flock_seed));
                                    let out_lat = flip * kick_spd * (0.35 + 0.40 * hash01(sub_seed, 14, flock_seed));
                                    // Slight upward `-Y` rise in 3/4 view as airborne dust lifts off the ground
                                    let vx = -cf * kick_spd - sf * out_lat;
                                    let vy = -sf * kick_spd + cf * out_lat - (6.0 + 10.0 * dust_amt);

                                    let size_k = 0.68 + 0.66 * dust_amt;
                                    let r0_mul = c.size_mul * 0.22 * size_k;
                                    let r1_mul = (c.size_mul
                                        * (0.68 + 0.44 * hash01(sub_seed, 15, flock_seed))
                                        * size_k)
                                        .max(r0_mul + 0.12);
                                    let life = (0.85 + 0.95 * dust_amt)
                                        * (0.82 + 0.36 * hash01(sub_seed, 16, flock_seed));
                                    let alpha_peak = ((0.11 + 0.34 * dust_amt.powf(0.85))
                                        * (0.85 + 0.25 * c.size_mul))
                                        .clamp(0.04, 0.46);

                                    if self.dust.len() >= MAX_DUST_PUFFS {
                                        self.dust.remove(0);
                                    }
                                    self.dust.push(SimDustPuff {
                                        pos: [px, py],
                                        vel: [vx, vy],
                                        r0_mul,
                                        r1_mul,
                                        age_sec: 0.0,
                                        max_life_sec: life,
                                        alpha_peak,
                                        rotation: hash01(sub_seed, 17, flock_seed) * TAU,
                                        seed_f: hash01(sub_seed, 18, flock_seed) * 97.0,
                                    });
                                }
                            }
                        }
                    }
                }
                self.critters[i] = c;
            }
        }
    }
}

impl HerdSimulationState {
    pub fn new() -> Self {
        Self {
            screens: HashMap::new(),
        }
    }

    pub fn clear(&mut self) {
        self.screens.clear();
    }

    pub fn step_screens(
        &mut self,
        dt: f32,
        mounted: &[HerdScreenInput],
        resident_seeds: &[u32],
    ) {
        self.screens.retain(|seed, _| resident_seeds.contains(seed));
        for input in mounted {
            let vw = input.overlay_rect[2].max(240.0);
            let vh = input.overlay_rect[3].max(240.0);
            let screen = self
                .screens
                .entry(input.flock_seed)
                .or_insert_with(|| ScreenHerdState::new(input.flock_seed, vw, vh, &input.params));
            if input.active && dt > 0.0 {
                screen.step(dt, vw, vh, &input.params, input.flock_seed);
            }
        }
    }

    /// Emits background ground tracks, airborne dust puffs, and Y-sorted 3/4 top-down critters
    /// (`ShaderMaterialId::GlobalHerd = 28`) for screen `flock_seed`.
    #[allow(clippy::too_many_arguments)]
    pub fn emit_herd_quads_for_seed(
        &self,
        flock_seed: u32,
        overlay_rect: [f32; 4],
        clip_rect: [f32; 4],
        params: &HerdParams,
        eff_alpha: f32,
        eff_rot_y: f32,
        eff_rot_z: f32,
        out: &mut Vec<SdfPrimitiveInstance>,
    ) {
        let alpha_mul = eff_alpha.clamp(0.0, 1.0);
        if alpha_mul <= 0.004 {
            return;
        }
        let Some(screen) = self.screens.get(&flock_seed) else {
            return;
        };

        let ox = overlay_rect[0];
        let oy = overlay_rect[1];
        let vw = overlay_rect[2].max(240.0);
        let vh = overlay_rect[3].max(240.0);

        let clip_x0 = clip_rect[0];
        let clip_y0 = clip_rect[1];
        let clip_x1 = clip_rect[0] + clip_rect[2];
        let clip_y1 = clip_rect[1] + clip_rect[3];

        let packed_mat = pack_material_border_and_rot(
            ShaderMaterialId::GlobalHerd,
            BorderShaderEffect::None,
            eff_rot_y,
            eff_rot_z,
        );

        // 1. Background Pass: Faint Ground Tracks (oldest -> newest)
        let ref_scale = base_critter_scale_px(vw, vh, params);
        let max_track_life = track_lifetime_seconds(params.track_fade_speed);
        let tr_col = params.track_rgb;
        let rim_col = [
            (params.dust_rgb[0] * 0.55 + tr_col[0] * 0.45 + 0.04).clamp(0.0, 1.0),
            (params.dust_rgb[1] * 0.55 + tr_col[1] * 0.45 + 0.03).clamp(0.0, 1.0),
            (params.dust_rgb[2] * 0.55 + tr_col[2] * 0.45 + 0.02).clamp(0.0, 1.0),
        ];

        let total_tracks = screen.tracks.len();
        let cap_fade_threshold = MAX_TRACK_STAMPS.saturating_sub(TRACK_CAPACITY_FADE_WINDOW);
        let cap_pressure = if total_tracks > cap_fade_threshold {
            ((total_tracks - cap_fade_threshold) as f32 / (TRACK_CAPACITY_FADE_WINDOW as f32))
                .clamp(0.0, 1.0)
        } else {
            0.0
        };

        for (tr_idx, tr) in screen.tracks.iter().enumerate() {
            let time_age_norm = (tr.age_sec / max_track_life.max(0.1)).clamp(0.0, 1.0);
            // Smoothly taper the oldest tail slots as `total_tracks` approaches `MAX_TRACK_STAMPS`
            // so batch-evicting the oldest `TRACK_EVICT_BATCH` tracks fades seamlessly without popping.
            let cap_tail_fade = if cap_pressure > 0.0 && tr_idx < TRACK_CAPACITY_FADE_WINDOW {
                let slot_u = (tr_idx as f32) / (TRACK_CAPACITY_FADE_WINDOW as f32);
                mix(1.0, slot_u, cap_pressure)
            } else {
                1.0
            };
            let age_norm = time_age_norm;
            if age_norm >= 0.995 || cap_tail_fade <= 0.01 {
                continue;
            }
            let om = 1.0 - age_norm;
            let fade = om * om.sqrt() * cap_tail_fade;
            let tr_alpha = (0.25 * fade * alpha_mul).clamp(0.0, 0.36);
            if tr_alpha <= 0.014 {
                continue;
            }
            let tr_scale_px = (ref_scale * tr.size_mul).max(4.5);
            let cx = ox + tr.pos[0];
            let cy = oy + tr.pos[1];
            let cf = tr.cos_h;
            let sf = tr.sin_h;
            // Tight oriented footprint AABB + cached cos/sin cuts CPU & GPU trail cost drastically!
            let half_x = ((cf.abs() * 0.38 + sf.abs() * 0.30) * tr_scale_px + 1.5).max(4.0);
            let half_y = ((sf.abs() * 0.38 + cf.abs() * 0.30) * tr_scale_px + 1.5).max(4.0);
            let min_x = cx - half_x;
            let max_x = cx + half_x;
            let min_y = cy - half_y;
            let max_y = cy + half_y;
            if max_x <= clip_x0 || min_x >= clip_x1 || max_y <= clip_y0 || min_y >= clip_y1 {
                continue;
            }

            out.push(SdfPrimitiveInstance {
                rect: [min_x, min_y, max_x - min_x, max_y - min_y],
                corner_radii: [cx, cy, cf, sf],
                clip_rect,
                fill_color_start: [tr_col[0], tr_col[1], tr_col[2], tr_alpha],
                fill_color_end: [rim_col[0], rim_col[1], rim_col[2], tr.animal_code as f32],
                border_color: [tr_scale_px, tr.stride_flip, tr.jitter_seed, age_norm],
                shadow_color: [0.0, 0.0, HERD_SUBKIND_TRACK, HERD_QUAD_MAGIC],
                params: [0.0, 0.0, 1.0, packed_mat],
            });
        }

        // 2. Foreground Ground-Sorted Pass: Critters & Billowing Dust Puffs sorted back-to-front by Y
        enum DepthItem {
            Critter(usize, f32),
            Dust(usize, f32),
        }
        let active_n = active_critter_count(params.critter_count_scale).min(screen.critters.len());
        let dust_amt = params.dust_amount.clamp(0.0, 1.0);
        let mut items: Vec<DepthItem> = Vec::with_capacity(active_n + screen.dust.len());

        for (i, c) in screen.critters.iter().take(active_n).enumerate() {
            items.push(DepthItem::Critter(i, c.pos[1]));
        }
        if dust_amt > 0.01 {
            for (i, dp) in screen.dust.iter().enumerate() {
                // Small negative Y bias so a critter's freshly kicked dust sits behind its own legs
                // while still mingling naturally across trailing herd neighbors.
                items.push(DepthItem::Dust(i, dp.pos[1] - (ref_scale * dp.r0_mul) * 0.45));
            }
        }
        items.sort_by(|a, b| {
            let ya = match a {
                DepthItem::Critter(_, y) | DepthItem::Dust(_, y) => *y,
            };
            let yb = match b {
                DepthItem::Critter(_, y) | DepthItem::Dust(_, y) => *y,
            };
            ya.partial_cmp(&yb).unwrap_or(std::cmp::Ordering::Equal)
        });

        let base_spd = herd_leader_speed_px_s(vw, vh, params).max(1.0);
        let dust_light = [
            (params.dust_rgb[0] * 1.06 + 0.04).clamp(0.0, 1.0),
            (params.dust_rgb[1] * 1.05 + 0.03).clamp(0.0, 1.0),
            (params.dust_rgb[2] * 1.03 + 0.02).clamp(0.0, 1.0),
        ];
        let dust_shade = [
            (params.dust_rgb[0] * 0.68 + tr_col[0] * 0.22).clamp(0.0, 1.0),
            (params.dust_rgb[1] * 0.68 + tr_col[1] * 0.22).clamp(0.0, 1.0),
            (params.dust_rgb[2] * 0.68 + tr_col[2] * 0.22).clamp(0.0, 1.0),
        ];

        for item in items {
            match item {
                DepthItem::Dust(idx, _) => {
                    let dp = &screen.dust[idx];
                    let age_norm = (dp.age_sec / dp.max_life_sec.max(0.05)).clamp(0.0, 1.0);
                    if age_norm >= 0.995 {
                        continue;
                    }
                    let grow = 1.0 - (1.0 - age_norm).powi(2);
                    let rad = (ref_scale * mix(dp.r0_mul, dp.r1_mul, grow)).max(2.0);
                    let om_d = 1.0 - age_norm;
                    let billow_env = smoothstep(0.0, 0.14, age_norm) * om_d * om_d.sqrt();
                    // Allow live slider modulation of dust opacity
                    let slider_gain = (0.30 + 0.85 * dust_amt).clamp(0.0, 1.15);
                    let d_alpha = (dp.alpha_peak * billow_env * slider_gain * alpha_mul).clamp(0.0, 0.72);
                    if d_alpha <= 0.005 {
                        continue;
                    }
                    let cx = ox + dp.pos[0];
                    let cy = oy + dp.pos[1];
                    let pad = rad * 1.18 + 2.0;
                    let min_x = cx - pad;
                    let max_x = cx + pad;
                    let min_y = cy - pad;
                    let max_y = cy + pad;
                    if max_x <= clip_x0 || min_x >= clip_x1 || max_y <= clip_y0 || min_y >= clip_y1 {
                        continue;
                    }
                    out.push(SdfPrimitiveInstance {
                        rect: [min_x, min_y, max_x - min_x, max_y - min_y],
                        corner_radii: [cx, cy, rad, dp.rotation + age_norm * 0.55],
                        clip_rect,
                        fill_color_start: [dust_light[0], dust_light[1], dust_light[2], d_alpha],
                        fill_color_end: [dust_shade[0], dust_shade[1], dust_shade[2], age_norm],
                        border_color: [dp.seed_f, 1.14, 0.88, 0.0],
                        shadow_color: [0.0, 0.0, HERD_SUBKIND_DUST, HERD_QUAD_MAGIC],
                        params: [0.0, 0.0, 1.0, packed_mat],
                    });
                }
                DepthItem::Critter(idx, _) => {
                    let c = &screen.critters[idx];
                    let s_px = (ref_scale * c.size_mul).max(6.0);
                    let cx = ox + c.pos[0];
                    let cy = oy + c.pos[1];
                    let cf = c.heading.cos();
                    let sf = c.heading.sin();

                    // Species-and-heading-aware projected 3/4 AABB cuts empty rasterized fragments by ~50%
                    // while giving tall long-necked giraffes full unclipped vertical headroom!
                    let (u_back, u_front, v_lat, w_top) = params.animal.local_bounds_3d();
                    let x_pos = (if cf >= 0.0 { cf * u_front } else { -cf * u_back }) + sf.abs() * v_lat + 0.14;
                    let x_neg = (if cf >= 0.0 { cf * u_back } else { -cf * u_front }) + sf.abs() * v_lat + 0.12;
                    let y_g_pos = (if sf >= 0.0 { sf * u_front } else { -sf * u_back }) + cf.abs() * v_lat + 0.16;
                    let y_g_neg = (if sf >= 0.0 { sf * u_back } else { -sf * u_front }) + cf.abs() * v_lat + 0.62 * w_top + 0.12;

                    let min_x = cx - s_px * x_neg - 3.0;
                    let max_x = cx + s_px * x_pos + 3.0;
                    let min_y = cy - s_px * y_g_neg - 3.0;
                    let max_y = cy + s_px * y_g_pos + 3.0;
                    if max_x <= clip_x0 || min_x >= clip_x1 || max_y <= clip_y0 || min_y >= clip_y1 {
                        continue;
                    }

                    let (pri_rgb, acc_rgb) =
                        resolve_critter_coat_colors(params.animal, c.indiv_seed, idx as u32);
                    let phase_wrapped = c.gait_phase.rem_euclid(TAU);
                    let bounce_z = species_gait_bounce(params.animal, phase_wrapped);
                    let spd_norm =
                        ((c.vel[0] * c.vel[0] + c.vel[1] * c.vel[1]).sqrt() / base_spd).clamp(0.3, 1.5);

                    let paddington_idx = (active_n / 3).min(active_n.saturating_sub(1));
                    let shader_animal_code = if params.animal == HerdAnimalKind::BearsMarmelade
                        && idx == paddington_idx
                    {
                        19.0
                    } else {
                        params.animal as u8 as f32
                    };

                    out.push(SdfPrimitiveInstance {
                        rect: [min_x, min_y, max_x - min_x, max_y - min_y],
                        corner_radii: [cx, cy, cf, sf],
                        clip_rect,
                        fill_color_start: [pri_rgb[0], pri_rgb[1], pri_rgb[2], alpha_mul],
                        fill_color_end: [acc_rgb[0], acc_rgb[1], acc_rgb[2], shader_animal_code],
                        border_color: [s_px, phase_wrapped, c.turn_lean, c.indiv_seed],
                        shadow_color: [spd_norm, bounce_z, HERD_SUBKIND_CRITTER, HERD_QUAD_MAGIC],
                        params: [0.0, 0.0, 1.0, packed_mat],
                    });
                }
            }
        }
    }
}

// ============================================================================
// Loop-Free Analytical SDF Reference Mirror (`mat == 28u` in `sdf_uber.frag`)
// ============================================================================

#[inline]
fn v2_dot(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

#[inline]
fn v2_len(a: [f32; 2]) -> f32 {
    v2_dot(a, a).sqrt()
}

#[inline]
fn sd_seg(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> (f32, f32, [f32; 2]) {
    let pa = [p[0] - a[0], p[1] - a[1]];
    let ba = [b[0] - a[0], b[1] - a[1]];
    let h = (v2_dot(pa, ba) / v2_dot(ba, ba).max(1e-6)).clamp(0.0, 1.0);
    let d_vec = [pa[0] - ba[0] * h, pa[1] - ba[1] * h];
    (v2_len(d_vec), h, d_vec)
}

#[inline]
fn sd_tri_2d(p: [f32; 2], p0: [f32; 2], p1: [f32; 2], p2: [f32; 2]) -> f32 {
    let e0 = [p1[0] - p0[0], p1[1] - p0[1]];
    let e1 = [p2[0] - p1[0], p2[1] - p1[1]];
    let e2 = [p0[0] - p2[0], p0[1] - p2[1]];
    let v0 = [p[0] - p0[0], p[1] - p0[1]];
    let v1 = [p[0] - p1[0], p[1] - p1[1]];
    let v2 = [p[0] - p2[0], p[1] - p2[1]];
    let h0 = (v2_dot(v0, e0) / v2_dot(e0, e0).max(1e-6)).clamp(0.0, 1.0);
    let h1 = (v2_dot(v1, e1) / v2_dot(e1, e1).max(1e-6)).clamp(0.0, 1.0);
    let h2 = (v2_dot(v2, e2) / v2_dot(e2, e2).max(1e-6)).clamp(0.0, 1.0);
    let pq0 = [v0[0] - e0[0] * h0, v0[1] - e0[1] * h0];
    let pq1 = [v1[0] - e1[0] * h1, v1[1] - e1[1] * h1];
    let pq2 = [v2[0] - e2[0] * h2, v2[1] - e2[1] * h2];
    let s = (e0[0] * e2[1] - e0[1] * e2[0]).signum();
    let s = if s == 0.0 { 1.0 } else { s };
    let d0 = v2_dot(pq0, pq0);
    let d1 = v2_dot(pq1, pq1);
    let d2 = v2_dot(pq2, pq2);
    let c0 = s * (v0[0] * e0[1] - v0[1] * e0[0]);
    let c1 = s * (v1[0] * e1[1] - v1[1] * e1[0]);
    let c2 = s * (v2[0] * e2[1] - v2[1] * e2[0]);
    let min_d = d0.min(d1).min(d2);
    let min_c = c0.min(c1).min(c2);
    -min_d.sqrt() * min_c.signum()
}

#[inline]
fn smin_f(a: f32, b: f32, k: f32) -> f32 {
    let h = (0.5 + 0.5 * (b - a) / k.max(1e-4)).clamp(0.0, 1.0);
    mix(b, a, h) - k * h * (1.0 - h)
}

#[derive(Clone, Copy)]
struct HerdCanvasAcc {
    premul: [f32; 3],
    a: f32,
    z: f32,
}

impl HerdCanvasAcc {
    #[inline]
    fn empty() -> Self {
        Self {
            premul: [0.0; 3],
            a: 0.0,
            z: -20.0,
        }
    }

    #[inline]
    fn composite_depth(&mut self, rgb: [f32; 3], cov: f32, z_new: f32) {
        if cov <= 0.001 {
            return;
        }
        if self.a <= 0.001 {
            self.premul = [rgb[0] * cov, rgb[1] * cov, rgb[2] * cov];
            self.a = cov;
            self.z = z_new;
            return;
        }
        let front_w = smoothstep(-0.055, 0.055, z_new - self.z);
        let new_over = [
            rgb[0] * cov + self.premul[0] * (1.0 - cov),
            rgb[1] * cov + self.premul[1] * (1.0 - cov),
            rgb[2] * cov + self.premul[2] * (1.0 - cov),
        ];
        let acc_over = [
            self.premul[0] + rgb[0] * cov * (1.0 - self.a),
            self.premul[1] + rgb[1] * cov * (1.0 - self.a),
            self.premul[2] + rgb[2] * cov * (1.0 - self.a),
        ];
        self.premul = [
            mix(acc_over[0], new_over[0], front_w),
            mix(acc_over[1], new_over[1], front_w),
            mix(acc_over[2], new_over[2], front_w),
        ];
        let out_a = self.a + cov * (1.0 - self.a);
        let z_blend = (cov * mix(1.0 - self.a, 1.0, front_w) / out_a.max(1e-4)).clamp(0.0, 1.0);
        self.z = mix(self.z, z_new, z_blend);
        self.a = out_a;
    }
}

#[derive(Clone, Copy)]
struct HerdRigBasis {
    f2: [f32; 2],
    r2: [f32; 2],
    roll: f32,
    bounce_z: f32,
    aa: f32,
    indiv: f32,
}

impl HerdRigBasis {
    /// Projects local 3D body coordinates `(u_fwd, v_lat, w_up)` onto 2D top-down 3/4 screen `q`
    /// and returns `([qx, qy], cam_depth)`.
    #[inline]
    fn proj(&self, u_fwd: f32, v_lat: f32, w_up: f32) -> ([f32; 2], f32) {
        let lift = if w_up > 0.04 {
            self.bounce_z * ((w_up - 0.04) * 3.5).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let w_eff = (w_up + lift + v_lat * self.roll * (w_up * 2.0).clamp(0.0, 1.0)).max(0.0);
        let wx = self.f2[0] * u_fwd + self.r2[0] * v_lat;
        let wy = self.f2[1] * u_fwd + self.r2[1] * v_lat;
        ([wx, wy - 0.62 * w_eff], 0.62 * wy + 0.784 * w_eff)
    }
}

/// Fast C^1 smooth polynomial bell `max(1 - ((h - c) * inv_w)^2, 0)^2` and its `d/dh` derivative.
#[inline]
fn herd_bell(h: f32, c: f32, inv_w: f32) -> (f32, f32) {
    let t = (h - c) * inv_w;
    if t.abs() >= 1.0 {
        (0.0, 0.0)
    } else {
        let b = 1.0 - t * t;
        (b * b, -4.0 * inv_w * t * b)
    }
}

#[allow(clippy::too_many_arguments)]
fn herd_add_curved_capsule_ext(
    acc: &mut HerdCanvasAcc,
    q: [f32; 2],
    rig: &HerdRigBasis,
    p0: [f32; 3],
    r0: f32,
    p1: [f32; 3],
    r1: f32,
    arch_w: f32,
    anat_style: i32,
    col0: [f32; 3],
    col1: [f32; 3],
    pat_mode: i32,
    sheen: f32,
    z_bias: f32,
) {
    let (a2, z0) = rig.proj(p0[0], p0[1], p0[2]);
    let (b2, z1) = rig.proj(p1[0], p1[1], p1[2]);
    let pa = [q[0] - a2[0], q[1] - a2[1]];
    let ba = [b2[0] - a2[0], b2[1] - a2[1]];
    let ba_len2 = v2_dot(ba, ba).max(1e-6);
    let h = (v2_dot(pa, ba) / ba_len2).clamp(0.0, 1.0);

    // O(1) 3D anatomical torso sculpting (`h = 0` hindquarters -> tucked tummy -> rib cage -> `h = 1` front shoulder bump)
    let mut dz_arch = 4.0 * arch_w * h * (1.0 - h);
    let mut b_hip = 0.0f32;
    let mut b_waist = 0.0f32;
    let mut b_rib = 0.0f32;
    let mut b_sh = 0.0f32;
    let mut dr_dh = 0.0f32;
    let mut rad_mul = 1.0f32;

    if anat_style != 0 {
        let (k_hip, k_waist, k_rib, k_sh, z_croup, z_tuck, z_sh) = match anat_style {
            // 1: Athletic Ungulates (Brumbies, Camels, Pronghorn, Zebras, Caribou, Giraffes)
            1 => (0.10, 0.16, 0.07, 0.14, 0.026, 0.018, 0.044),
            // 2: Front-Heavy Lean Ungulates (Wildebeests)
            2 => (0.08, 0.19, 0.08, 0.19, 0.020, 0.024, 0.066),
            // 3: Heavy Thick-Waisted Herbivores (Triceratops, Elephants)
            3 => (0.12, 0.038, 0.08, 0.13, 0.032, 0.004, 0.040),
            // 4: Plump Feathered / Woolly (Ostriches, NZ Sheep)
            4 => (0.07, 0.020, 0.07, 0.08, 0.018, 0.002, 0.020),
            // 5: Stocky Humped Buffalo (thick waist + strong front shoulder)
            5 => (0.09, 0.045, 0.09, 0.17, 0.020, 0.005, 0.056),
            // 6: Ursine Bear Anatomy (big rounded rump, thick furry waist with slight back dip, prominent high shoulder hump!)
            _ => (0.15, 0.038, 0.09, 0.18, 0.038, -0.010, 0.070),
        };
        let (bh, dbh) = herd_bell(h, 0.10, 3.1);
        let (bw, dbw) = herd_bell(h, 0.36, 2.9);
        let (br, dbr) = herd_bell(h, 0.64, 2.5);
        let (bs, dbs) = herd_bell(h, 0.87, 3.6);
        b_hip = bh;
        b_waist = bw;
        b_rib = br;
        b_sh = bs;
        rad_mul = 1.0 + k_hip * bh - k_waist * bw + k_rib * br + k_sh * bs;
        dr_dh = k_hip * dbh - k_waist * dbw + k_rib * dbr + k_sh * dbs;
        dz_arch += z_croup * bh + z_tuck * bw + z_sh * bs;
    }

    let delta = [pa[0] - ba[0] * h, pa[1] - ba[1] * h + 0.62 * dz_arch];
    let dist_ax = v2_len(delta);
    let rad_base = mix(r0, r1, h);
    let mut rad = rad_base * rad_mul;
    if anat_style != 0 {
        // Vertical 3D contour: deeper brisket/ribcage & species-appropriate belly profile on ventral (+Y) side,
        // plus raised dorsal shoulder hump & croup crown on dorsal (-Y) side!
        let v_down = (delta[1] / rad_base.max(0.04)).clamp(-1.0, 1.0);
        let v_belly = v_down.max(0.0);
        let v_back = (-v_down).max(0.0);
        let waist_ventral = match anat_style {
            3..=5 => -0.025,
            6 => 0.032,
            _ => -0.11,
        };
        let vert_asym = (0.10 * (b_rib * 0.75 + b_sh * 0.55) + waist_ventral * b_waist) * v_belly
            + 0.07 * (b_sh + 0.60 * b_hip) * v_back;
        rad += rad_base * vert_asym;
    }
    if pat_mode == 5 {
        // Fluffy scalloped wool outline (NZ Sheep & woolly Buffalo head/cape)
        rad *= 1.0 + 0.085 * (h * 18.5 + (delta[0] - delta[1]) * 11.0 + rig.indiv * 6.0).sin();
    }
    let d = dist_ax - rad;
    if d >= rig.aa {
        return;
    }
    let cov = 1.0 - smoothstep(-rig.aa * 0.45, rig.aa, d);
    let inv_r = 1.0 / rad.max(1e-3);
    let lx = delta[0] * inv_r;
    let ly = delta[1] * inv_r;
    let r2_lat = (lx * lx + ly * ly).min(0.96);
    let nz = (1.0 - r2_lat).max(0.04).sqrt();
    let z_cam = mix(z0, z1, h) + 0.784 * dz_arch + 0.32 * rad * nz + z_bias;

    let mut alb = [
        mix(col0[0], col1[0], h),
        mix(col0[1], col1[1], h),
        mix(col0[2], col1[2], h),
    ];

    if pat_mode == 1 {
        // High-contrast 3D Zebra stripes wrapping around body & neck
        let freq = 23.0 + 6.0 * rig.indiv;
        let wave = (h * freq + nz * 1.45 + rig.indiv * TAU).sin();
        let st = smoothstep(-0.16, 0.16, wave);
        alb = [
            mix(col1[0], col0[0], st),
            mix(col1[1], col0[1], st),
            mix(col1[2], col0[2], st),
        ];
    } else if pat_mode == 2 {
        // Dinosaur osteoderm / Elephant wrinkled hide organic mottling
        let m = 0.96
            + 0.065
                * (h * 19.0 + (ly * 6.0).sin() * 1.3 + rig.indiv * 5.0).sin()
                * (ly * 8.5 + h * 4.5).cos();
        alb = [alb[0] * m, alb[1] * m, alb[2] * m];
    } else if pat_mode == 3 {
        // Pronghorn russet dorsal saddle + crisp white lower flank & rump flash
        let rump_flash = 1.0 - smoothstep(0.08, 0.22, h);
        let flank_band = smoothstep(0.24, 0.58, ly + (1.0 - nz) * 0.35);
        let w_mask = rump_flash.max(flank_band * 0.92);
        alb = [
            mix(col0[0], col1[0], w_mask),
            mix(col0[1], col1[1], w_mask),
            mix(col0[2], col1[2], w_mask),
        ];
    } else if pat_mode == 4 {
        // Wildebeest dark vertical brindle shoulder bars
        let br = 0.85 + 0.15 * (h * 28.0 + nz * 1.2 + rig.indiv * 4.0).sin();
        alb = [alb[0] * br, alb[1] * br, alb[2] * br];
    } else if pat_mode == 5 {
        // Fluffy wool tuft soft cloud shading
        let puff = 0.95 + 0.07 * (h * 19.0 + lx * 9.0).sin();
        alb = [alb[0] * puff, alb[1] * puff, alb[2] * puff];
    } else if pat_mode == 6 {
        // Reticulated Giraffe slightly rounded hexagonal chestnut patches over cream network
        let r_avg = 0.5 * (r0 + r1);
        let cell_sz = 0.072 + 0.22 * r_avg;
        let body_cells = if r_avg > 0.13 { 4.45 } else { 7.80 };
        let ba_len = ba_len2.sqrt();
        let stable_ba = if ba_len > 0.05 {
            [ba[0] / ba_len, ba[1] / ba_len]
        } else {
            let sx = ba[0] + rig.f2[0] * 0.06;
            let sy = ba[1] + rig.f2[1] * 0.06;
            let sl = (sx * sx + sy * sy).sqrt().max(1e-4);
            [sx / sl, sy / sl]
        };
        let perp_dir = [-stable_ba[1], stable_ba[0]];

        let ax_over = if ba_len > 1e-3 {
            (pa[0] - ba[0] * h) * stable_ba[0] + (pa[1] - ba[1] * h) * stable_ba[1]
        } else {
            0.0
        };
        let cap_sin = (ax_over / rad.max(1e-3)).clamp(-0.94, 0.94);
        let u_cap_cells = (rad / cell_sz) * cap_sin.asin();
        let lat_perp = (lx * perp_dir[0] + ly * perp_dir[1]).clamp(-0.94, 0.94);

        let mut u_hex = h * body_cells + u_cap_cells + rig.indiv * 5.3;
        let mut v_hex = lat_perp.asin() * 1.96 + rig.indiv * 2.9;
        // Subtle organic warp so rounded hexagons feel alive and natural rather than mechanical
        let u_raw = u_hex;
        u_hex += 0.13 * (v_hex * 1.8 + rig.indiv * TAU).sin();
        v_hex += 0.13 * (u_raw * 1.6 - rig.indiv * 4.1).cos();

        let sx = 1.0f32;
        let sy = 1.732_050_8f32;
        let id_ax = (u_hex / sx).floor();
        let id_ay = (v_hex / sy).floor();
        let gv_ax = u_hex - (id_ax + 0.5) * sx;
        let gv_ay = v_hex - (id_ay + 0.5) * sy;

        let ub = u_hex - 0.5 * sx;
        let vb = v_hex - 0.5 * sy;
        let id_bx = (ub / sx).floor();
        let id_by = (vb / sy).floor();
        let gv_bx = ub - (id_bx + 0.5) * sx;
        let gv_by = vb - (id_by + 0.5) * sy;

        let d2_a = gv_ax * gv_ax + gv_ay * gv_ay;
        let d2_b = gv_bx * gv_bx + gv_by * gv_by;
        let (gvx, gvy, cid_x, cid_y) = if d2_a < d2_b {
            (gv_ax, gv_ay, id_ax, id_ay)
        } else {
            (gv_bx, gv_by, id_bx + 0.5, id_by + 0.5)
        };

        let cell_jit = (cid_x * 12.7 + cid_y * 7.3 + rig.indiv * TAU).sin();
        let r_in = 0.250 + 0.026 * cell_jit;
        let r_round = 0.118;
        // Exact 6-sided regular hexagon SDF on `gv.yx` rounded by `r_round`
        let kx = -0.866_025_4f32;
        let ky = 0.5f32;
        let kz = 0.577_350_26f32;
        let mut phx = gvy.abs();
        let mut phy = gvx.abs();
        let k_dot = (kx * phx + ky * phy).min(0.0);
        phx -= 2.0 * k_dot * kx;
        phy -= 2.0 * k_dot * ky;
        phx -= phx.clamp(-kz * r_in, kz * r_in);
        phy -= r_in;
        let sgn_y = if phy < 0.0 { -1.0 } else { 1.0 };
        let d_hex = (phx * phx + phy * phy).sqrt() * sgn_y - r_round;

        let hex_fw = (rig.aa * (body_cells / ba_len.max(0.14)).max(3.2) * 0.52).clamp(0.042, 0.24);
        let spot = 1.0 - smoothstep(-hex_fw, hex_fw * 0.85, d_hex);
        let patch_shade = 0.90 + 0.14 * cell_jit;
        let patch_col = [
            (col1[0] * patch_shade).clamp(0.04, 1.0),
            (col1[1] * patch_shade).clamp(0.03, 1.0),
            (col1[2] * patch_shade).clamp(0.02, 1.0),
        ];
        alb = [
            mix(col0[0], patch_col[0], spot),
            mix(col0[1], patch_col[1], spot),
            mix(col0[2], patch_col[2], spot),
        ];
    } else if pat_mode == 7 {
        // Weathered mottled keratinous horn variation (Triceratops brow & nasal horns)
        let k_ring = (h * 25.0 + ly * 5.5 + rig.indiv * TAU).sin();
        let k_strk = (ly * 11.0 - h * 9.0 + rig.indiv * 3.7).cos();
        let k_mot = 0.84 + 0.14 * k_ring * k_strk + 0.08 * (h * 13.0 - rig.indiv * 5.1).sin();
        alb = [
            (alb[0] * k_mot).clamp(0.04, 1.0),
            (alb[1] * (k_mot * 0.98)).clamp(0.04, 1.0),
            (alb[2] * (k_mot * 0.94)).clamp(0.03, 1.0),
        ];
    } else if pat_mode == 8 {
        // Giant Panda crisp black shoulder & chest saddle band directly on the single torso primitive (zero Z-fighting!)
        let saddle = smoothstep(0.56, 0.65, h);
        alb = [
            mix(col0[0], col1[0], saddle),
            mix(col0[1], col1[1], saddle),
            mix(col0[2], col1[2], saddle),
        ];
    }

    // Perturb 3D lighting normal along spine slope `dr_dh` so shoulder bumps, ribcages & flank hollows shade in 3D!
    let mut nx_l = lx;
    let mut ny_l = ly;
    if anat_style != 0 {
        let inv_ba = 1.0 / ba_len2.sqrt();
        let slope_n = (dr_dh * 0.10).clamp(-0.13, 0.13);
        nx_l -= (ba[0] * inv_ba) * slope_n;
        ny_l -= (ba[1] * inv_ba) * slope_n;
    }
    let ndl = (-0.36 * nx_l - 0.48 * ny_l + 0.80 * nz).clamp(0.0, 1.0);
    let ndl2 = ndl * ndl;
    let spec = (ndl2 * ndl2) * sheen;
    let shade = 0.54 + 0.48 * ndl;
    let rim = (1.0 - nz) * (-ny_l * 0.5 + 0.5).clamp(0.0, 1.0) * 0.08;
    let lit = [
        (alb[0] * shade + spec + rim).clamp(0.0, 1.0),
        (alb[1] * shade + spec + rim).clamp(0.0, 1.0),
        (alb[2] * shade + spec * 0.92 + rim).clamp(0.0, 1.0),
    ];
    acc.composite_depth(lit, cov, z_cam);
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn herd_add_curved_capsule(
    acc: &mut HerdCanvasAcc,
    q: [f32; 2],
    rig: &HerdRigBasis,
    p0: [f32; 3],
    r0: f32,
    p1: [f32; 3],
    r1: f32,
    arch_w: f32,
    anat_style: i32,
    col0: [f32; 3],
    col1: [f32; 3],
    pat_mode: i32,
    sheen: f32,
) {
    herd_add_curved_capsule_ext(acc, q, rig, p0, r0, p1, r1, arch_w, anat_style, col0, col1, pat_mode, sheen, 0.0);
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn herd_add_capsule(
    acc: &mut HerdCanvasAcc,
    q: [f32; 2],
    rig: &HerdRigBasis,
    p0: [f32; 3],
    r0: f32,
    p1: [f32; 3],
    r1: f32,
    col0: [f32; 3],
    col1: [f32; 3],
    pat_mode: i32,
    sheen: f32,
) {
    herd_add_curved_capsule_ext(acc, q, rig, p0, r0, p1, r1, 0.0, 0, col0, col1, pat_mode, sheen, 0.0);
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn herd_add_marking_capsule(
    acc: &mut HerdCanvasAcc,
    q: [f32; 2],
    rig: &HerdRigBasis,
    p0: [f32; 3],
    r0: f32,
    p1: [f32; 3],
    r1: f32,
    col0: [f32; 3],
    col1: [f32; 3],
    sheen: f32,
) {
    herd_add_curved_capsule_ext(acc, q, rig, p0, r0, p1, r1, 0.0, 0, col0, col1, 0, sheen, 0.075);
}

#[allow(clippy::too_many_arguments)]
fn herd_add_tri_plate(
    acc: &mut HerdCanvasAcc,
    q: [f32; 2],
    rig: &HerdRigBasis,
    p0: [f32; 3],
    p1: [f32; 3],
    p2: [f32; 3],
    round_r: f32,
    col_inner: [f32; 3],
    col_rim: [f32; 3],
    scallop: bool,
) {
    let (a2, z0) = rig.proj(p0[0], p0[1], p0[2]);
    let (b2, z1) = rig.proj(p1[0], p1[1], p1[2]);
    let (c2, z2) = rig.proj(p2[0], p2[1], p2[2]);
    let rel = [q[0] - a2[0], q[1] - a2[1]];
    let fu = v2_dot(rel, rig.f2);
    let fv = v2_dot(rel, rig.r2);
    let epoc_phase = fv * 29.0 + fu * 9.0 + rig.indiv * 5.0;
    let mut r_eff = round_r;
    if scallop {
        r_eff += 0.017 * epoc_phase.sin();
    }
    let d = sd_tri_2d(q, a2, b2, c2) - r_eff;
    if d >= rig.aa {
        return;
    }
    let cov = 1.0 - smoothstep(-rig.aa * 0.45, rig.aa, d);
    let z_mean = (z0 + z1 + z2) * (1.0 / 3.0) + 0.02;
    let rim_t = smoothstep(-0.075, 0.0, d);
    let col = if scallop {
        // Mottled ceratopsian crest shield + varied weathered osteoderm rim (never uniform bright white!)
        let m1 = (fv * 15.0 + fu * 11.0 + rig.indiv * TAU).sin() * (fv * 9.5 - fu * 14.0).cos();
        let m2 = (fv * 31.0 - fu * 22.0 + rig.indiv * 3.7).sin();
        let shield_var = (0.88 + 0.13 * m1 + 0.06 * m2).clamp(0.70, 1.12);
        let warm_spot = smoothstep(0.25, 0.78, m1 * 0.7 + 0.35 * (fv.abs() * 11.0 - 1.2).cos());
        let inner_mot = [
            mix(col_inner[0] * shield_var, col_rim[0] * 0.90, warm_spot * 0.24),
            mix(col_inner[1] * shield_var, col_rim[1] * 0.88, warm_spot * 0.22),
            mix(col_inner[2] * shield_var, col_rim[2] * 0.85, warm_spot * 0.20),
        ];
        // Rim mottling: dark keratin grooves between marginal scallops + irregular weathered blotches
        let epoc_node = 0.5 + 0.5 * epoc_phase.sin();
        let blotch = 0.5
            + 0.5
                * (fv * 13.5 - fu * 17.0 + rig.indiv * 4.3).sin()
                * (fv * 21.0 + rig.indiv * 2.1).cos();
        let rim_bone_w = ((0.18 + 0.52 * epoc_node) * (0.42 + 0.58 * blotch)).clamp(0.08, 0.78);
        let dark_groove = [col_inner[0] * 0.68, col_inner[1] * 0.66, col_inner[2] * 0.64];
        let rim_mot = [
            mix(dark_groove[0], col_rim[0], rim_bone_w),
            mix(dark_groove[1], col_rim[1], rim_bone_w),
            mix(dark_groove[2], col_rim[2], rim_bone_w),
        ];
        [
            mix(inner_mot[0], rim_mot[0], rim_t * 0.78),
            mix(inner_mot[1], rim_mot[1], rim_t * 0.78),
            mix(inner_mot[2], rim_mot[2], rim_t * 0.78),
        ]
    } else {
        [
            mix(col_inner[0], col_rim[0], rim_t * 0.65),
            mix(col_inner[1], col_rim[1], rim_t * 0.65),
            mix(col_inner[2], col_rim[2], rim_t * 0.65),
        ]
    };
    let tilt_light = (0.76 + 0.24 * ((p1[2] + p2[2]) * 0.5 - p0[2]).clamp(-0.5, 0.8)).clamp(0.55, 1.08);
    let lit = [
        (col[0] * tilt_light).clamp(0.0, 1.0),
        (col[1] * tilt_light).clamp(0.0, 1.0),
        (col[2] * tilt_light).clamp(0.0, 1.0),
    ];
    acc.composite_depth(lit, cov, z_mean);
}

/// Evaluates and shades a single 3-joint articulated leg (`root -> knee/stifle -> ankle/hock -> hoof`)
/// in one unified SDF pass so smooth knee & ankle bends require only 1 shading/compositing step!
#[allow(clippy::too_many_arguments)]
fn herd_eval_articulated_limb(
    acc: &mut HerdCanvasAcc,
    q: [f32; 2],
    rig: &HerdRigBasis,
    p_root: [f32; 3],
    p_knee: [f32; 3],
    p_ankle: [f32; 3],
    p_foot: [f32; 3],
    r_top: f32,
    r_hoof: f32,
    leg_col: [f32; 3],
    hoof_col: [f32; 3],
) {
    let (a0, z0) = rig.proj(p_root[0], p_root[1], p_root[2]);
    let (a1, z1) = rig.proj(p_knee[0], p_knee[1], p_knee[2]);
    let (a2, z2) = rig.proj(p_ankle[0], p_ankle[1], p_ankle[2]);
    let (a3, z3) = rig.proj(p_foot[0], p_foot[1], p_foot[2]);

    let r_knee = mix(r_top, r_hoof, 0.44);
    let r_ankle = mix(r_top, r_hoof, 0.78);

    let (dist0, h0, del0) = sd_seg(q, a0, a1);
    let rad0 = mix(r_top, r_knee, h0);
    let d0 = dist0 - rad0;

    let (dist1, h1, del1) = sd_seg(q, a1, a2);
    let rad1 = mix(r_knee, r_ankle, h1);
    let d1 = dist1 - rad1;

    let (dist2, h2, del2) = sd_seg(q, a2, a3);
    let rad2 = mix(r_ankle, r_hoof, h2);
    let d2 = dist2 - rad2;

    let d_leg = smin_f(smin_f(d0, d1, 0.010), d2, 0.008);
    if d_leg >= rig.aa {
        return;
    }

    let (delta, rad, z_axis, seg_t) = if d0 <= d1 && d0 <= d2 {
        (del0, rad0, mix(z0, z1, h0), h0 * 0.42)
    } else if d1 <= d2 {
        (del1, rad1, mix(z1, z2, h1), 0.42 + h1 * 0.36)
    } else {
        (del2, rad2, mix(z2, z3, h2), 0.78 + h2 * 0.22)
    };

    let cov = 1.0 - smoothstep(-rig.aa * 0.45, rig.aa, d_leg);
    let inv_r = 1.0 / rad.max(1e-3);
    let lx = delta[0] * inv_r;
    let ly = delta[1] * inv_r;
    let nz = (1.0 - (lx * lx + ly * ly).min(0.96)).max(0.04).sqrt();
    let z_cam = z_axis + 0.30 * rad * nz;

    let hoof_mix = smoothstep(0.72, 0.92, seg_t);
    let alb = [
        mix(leg_col[0], hoof_col[0], hoof_mix),
        mix(leg_col[1], hoof_col[1], hoof_mix),
        mix(leg_col[2], hoof_col[2], hoof_mix),
    ];
    let ndl = (-0.36 * lx - 0.48 * ly + 0.80 * nz).clamp(0.0, 1.0);
    let shade = 0.52 + 0.48 * ndl;
    let lit = [
        (alb[0] * shade).clamp(0.0, 1.0),
        (alb[1] * shade).clamp(0.0, 1.0),
        (alb[2] * shade).clamp(0.0, 1.0),
    ];
    acc.composite_depth(lit, cov, z_cam);
}

#[allow(clippy::too_many_arguments)]
fn herd_add_quadruped_legs(
    acc: &mut HerdCanvasAcc,
    q: [f32; 2],
    rig: &HerdRigBasis,
    u_hip: f32,
    u_sh: f32,
    v_w: f32,
    w_hip: f32,
    w_sh: f32,
    stride_amp: f32,
    lift_amp: f32,
    r_top: f32,
    r_hoof: f32,
    sp: f32,
    cp: f32,
    gait_style: i32,
    leg_col: [f32; 3],
    hoof_col: [f32; 3],
) {
    // Fast sub-region cull: skip all 4 articulated 3-joint legs if `q` is above/outside leg reach!
    let (mid2, _) = rig.proj((u_hip + u_sh) * 0.5, 0.0, (w_hip + w_sh) * 0.35);
    let reach = (u_sh - u_hip).abs() * 0.5 + stride_amp * 1.35 + v_w + w_sh.max(w_hip) * 0.65 + r_top + 0.14;
    let dq = [q[0] - mid2[0], q[1] - mid2[1]];
    if v2_dot(dq, dq) > reach * reach {
        return;
    }

    // Precomputed `(cos(offset), sin(offset))` for `[Hind-L, Hind-R, Fore-L, Fore-R]`
    // eliminates 8 transcendental SFU calls per fragment!
    let cs_offs: [[f32; 2]; 4] = match gait_style {
        1 => [[1.0, 0.0], [-1.0, 0.0], [0.9759, 0.2182], [-0.9759, -0.2182]],
        2 => [[1.0, 0.0], [0.8139, 0.5810], [-0.9888, -0.1494], [-0.6822, -0.7311]],
        3 => [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]],
        _ => [[1.0, 0.0], [-1.0, 0.0], [-1.0, 0.0], [1.0, 0.0]],
    };
    let u_roots = [u_hip, u_hip, u_sh, u_sh];
    let v_sides = [-v_w, v_w, -v_w, v_w];
    let w_roots = [w_hip, w_hip, w_sh, w_sh];

    for i in 0..4 {
        let co = cs_offs[i][0];
        let so = cs_offs[i][1];
        let s_i = sp * co + cp * so;
        let c_i = cp * co - sp * so;
        let lift_k = c_i.max(0.0);
        let push_k = (-s_i).max(0.0);

        let u_r = u_roots[i];
        let v_s = v_sides[i];
        let w_r = w_roots[i];

        let u_foot = u_r + s_i * stride_amp - 0.12 * stride_amp * lift_k;
        let w_foot = lift_amp * lift_k * (0.70 + 0.30 * push_k);
        let p_root = [u_r, v_s, w_r];
        let p_foot = [u_foot, v_s * 0.93, w_foot];

        let (p_knee, p_ankle) = if i < 2 {
            // Hindleg: forward stifle (knee) + backward-projecting hock (ankle) flexing up in swing
            let uk = mix(u_r, u_foot, 0.36) + stride_amp * (0.15 + 0.18 * lift_k);
            let wk = mix(w_r, w_foot, 0.44) + lift_amp * 0.24 * lift_k;
            let ua = mix(u_r, u_foot, 0.70) - stride_amp * (0.20 + 0.24 * lift_k);
            let wa = mix(w_r, w_foot, 0.74) + lift_amp * 0.30 * lift_k;
            ([uk, v_s * 0.98, wk], [ua, v_s * 0.95, wa])
        } else {
            // Foreleg: forward-lifting knee (carpus) + backward-tucking fetlock/ankle in aerial fold
            let uk = mix(u_r, u_foot, 0.44) + stride_amp * (0.13 + 0.38 * lift_k);
            let wk = mix(w_r, w_foot, 0.46) + lift_amp * 0.40 * lift_k;
            let ua = mix(u_r, u_foot, 0.76) - stride_amp * (0.26 * lift_k - 0.05 * (1.0 - lift_k));
            let wa = mix(w_r, w_foot, 0.77) + lift_amp * 0.22 * lift_k;
            ([uk, v_s * 0.97, wk], [ua, v_s * 0.94, wa])
        };

        herd_eval_articulated_limb(
            acc, q, rig, p_root, p_knee, p_ankle, p_foot, r_top, r_hoof, leg_col, hoof_col,
        );
    }
}

fn evaluate_critter_pixel(px: f32, py: f32, inst: &SdfPrimitiveInstance) -> [f32; 4] {
    let base_alpha = inst.fill_color_start[3].clamp(0.0, 1.0);
    if base_alpha <= 0.003 {
        return [0.0; 4];
    }
    let cx = inst.corner_radii[0];
    let cy = inst.corner_radii[1];
    let s = inst.border_color[0].max(6.0);
    let q = [(px - cx) / s, (py - cy) / s];
    if q[0] * q[0] + q[1] * q[1] > 2.15 * 2.15 {
        return [0.0; 4];
    }

    let f2 = [inst.corner_radii[2], inst.corner_radii[3]];
    let r2 = [-f2[1], f2[0]];
    let phase = inst.border_color[1];
    let lean = inst.border_color[2].clamp(-0.9, 0.9);
    let indiv = inst.border_color[3].clamp(0.0, 1.0);
    let bounce_z = inst.shadow_color[1];
    let animal = inst.fill_color_end[3].round() as i32;

    let pri = [
        inst.fill_color_start[0],
        inst.fill_color_start[1],
        inst.fill_color_start[2],
    ];
    let acc_c = [
        inst.fill_color_end[0],
        inst.fill_color_end[1],
        inst.fill_color_end[2],
    ];
    let dark_pri = [pri[0] * 0.68, pri[1] * 0.68, pri[2] * 0.68];
    let hoof_dark = [0.13, 0.12, 0.12];

    // Precompute gait trig once per pixel (`sp2 = sin(2*phase)`, `cp2 = cos(2*phase)`)
    let sp = phase.sin();
    let cp = phase.cos();
    let sp2 = 2.0 * sp * cp;
    let cp2 = cp * cp - sp * sp;

    let is_bear = (12..=19).contains(&animal);
    let rig = HerdRigBasis {
        f2,
        r2,
        roll: lean * 0.22 + if is_bear { 0.12 * sp } else { 0.0 },
        bounce_z,
        aa: (1.25 / s).clamp(0.015, 0.12),
        indiv,
    };

    let mut acc = HerdCanvasAcc::empty();

    // 1. Soft Ground Contact Shadow on z = 0 (remains on the ground & softens as hopping kangaroos leap upward!)
    let sh_q = [q[0] - 0.06, q[1] - 0.05];
    let sh_u = v2_dot(sh_q, f2) / 0.56;
    let sh_v = v2_dot(sh_q, r2) / if is_bear { 0.36 } else { 0.30 };
    let sh_r2 = sh_u * sh_u + sh_v * sh_v;
    if sh_r2 < 1.32 {
        let hop_atten = (1.0 - bounce_z * 1.6).clamp(0.42, 1.0);
        let sh_cov = (1.0 - smoothstep(0.45, 1.12, sh_r2.sqrt())) * 0.28 * hop_atten;
        acc.composite_depth([0.04, 0.04, 0.05], sh_cov, -8.0);
    }

    let neck_lat = lean * 0.18;
    let tail_sway = (sp * (indiv * TAU).cos() + cp * (indiv * TAU).sin()) * 0.11;
    // 60% female (`sex_u < 0.60`), 40% male (`sex_u >= 0.60`) for horn dimorphism
    let sex_u = (indiv * 7.31 + 0.17).fract();
    let is_male = sex_u >= 0.60;

    match animal {
        0 => {
            // 0: TRICERATOPS (30% shorter legs, thicker waist, mottled crest & horns)
            let p_rear = -0.022 * sp2;
            let p_front = 0.022 * sp2;
            let bob = 0.032 * cp2;
            herd_add_quadruped_legs(
                &mut acc, q, &rig, -0.30, 0.22, 0.20, 0.24 + p_rear, 0.24 + p_front, 0.18, 0.085,
                0.105, 0.076, sp, cp, 0, dark_pri, dark_pri,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [-0.34, 0.0, 0.28 + p_rear], 0.168,
                [-0.96, tail_sway * 1.4, 0.12], 0.032,
                pri, dark_pri, 2, 0.10,
            );
            herd_add_curved_capsule(
                &mut acc, q, &rig,
                [-0.33, 0.0, 0.31 + p_rear], 0.256,
                [0.25, neck_lat * 0.3, 0.29 + p_front], 0.240,
                0.068 + 0.014 * cp2, 3, pri, pri, 2, 0.12,
            );
            let fr_col = [
                mix(pri[0], acc_c[0], 0.24),
                mix(pri[1], acc_c[1], 0.22),
                mix(pri[2], acc_c[2], 0.18),
            ];
            herd_add_tri_plate(
                &mut acc, q, &rig,
                [0.44, neck_lat * 0.8, 0.32 + bob * 0.7],
                [0.22, neck_lat * 0.5 - 0.33, 0.65 + bob * 0.5],
                [0.22, neck_lat * 0.5 + 0.33, 0.65 + bob * 0.5],
                0.065, fr_col, acc_c, true,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.32, neck_lat * 0.7, 0.33 + bob * 0.6], 0.185,
                [0.72, neck_lat * 1.25, 0.18 + bob], 0.082,
                pri, dark_pri, 2, 0.14,
            );
            let horn_base = [
                mix(dark_pri[0], acc_c[0], 0.36),
                mix(dark_pri[1], acc_c[1], 0.36),
                mix(dark_pri[2], acc_c[2], 0.34),
            ];
            let horn_len = 0.38 + 0.10 * indiv;
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.38, neck_lat * 0.8 - 0.13, 0.46 + bob * 0.7], 0.036,
                [0.38 + horn_len, neck_lat * 1.3 - 0.15, 0.57 + bob], 0.012,
                horn_base, acc_c, 7, 0.14,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.38, neck_lat * 0.8 + 0.13, 0.46 + bob * 0.7], 0.036,
                [0.38 + horn_len, neck_lat * 1.3 + 0.15, 0.57 + bob], 0.012,
                horn_base, acc_c, 7, 0.14,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.64, neck_lat * 1.15, 0.24 + bob], 0.030,
                [0.73, neck_lat * 1.28, 0.39 + bob], 0.012,
                horn_base, acc_c, 7, 0.14,
            );
        }
        1 => {
            // 1: CAMELS (30% shorter pacing legs, anatomical torso + hump, rolling pitch & head bob)
            let p_rear = -0.028 * sp2;
            let p_front = 0.028 * sp2;
            let bob = 0.046 * cp2;
            herd_add_quadruped_legs(
                &mut acc, q, &rig, -0.28, 0.25, 0.15, 0.34 + p_rear, 0.34 + p_front, 0.23, 0.105,
                0.068, 0.048, sp, cp, 1, dark_pri, dark_pri,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [-0.36, 0.0, 0.38 + p_rear], 0.042,
                [-0.56, tail_sway, 0.18], 0.030,
                dark_pri, acc_c, 0, 0.05,
            );
            herd_add_curved_capsule(
                &mut acc, q, &rig,
                [-0.31, 0.0, 0.39 + p_rear], 0.182,
                [0.25, neck_lat * 0.25, 0.41 + p_front], 0.196,
                0.056 + 0.015 * cp2, 1, pri, pri, 0, 0.08,
            );
            let hump_h = 0.64 + 0.08 * indiv;
            herd_add_capsule(
                &mut acc, q, &rig,
                [-0.10, 0.0, 0.51 + p_rear * 0.4], 0.175,
                [0.05, 0.0, hump_h + p_front * 0.4], 0.158,
                pri, acc_c, 0, 0.08,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.24, neck_lat * 0.3, 0.38 + p_front], 0.105,
                [0.47, neck_lat * 0.75, 0.30 + bob * 0.5], 0.085,
                pri, pri, 0, 0.06,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.47, neck_lat * 0.75, 0.30 + bob * 0.5], 0.085,
                [0.62, neck_lat * 1.1, 0.78 + bob], 0.075,
                pri, pri, 0, 0.06,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.60, neck_lat * 1.1, 0.79 + bob], 0.082,
                [0.83, neck_lat * 1.35, 0.76 + bob * 1.15], 0.052,
                pri, dark_pri, 0, 0.08,
            );
        }
        2 => {
            // 2: BRUMBIES (30% shorter legs, athletic haunches, tucked waist, ribcage & front shoulder bump)
            let p_front = 0.046 * sp;
            let p_rear = -0.042 * (sp * 0.28 + cp * 0.96);
            let nod = cp * 0.068;
            herd_add_quadruped_legs(
                &mut acc, q, &rig, -0.30, 0.25, 0.15, 0.31 + p_rear, 0.315 + p_front, 0.26, 0.125,
                0.068, 0.042, sp, cp, 2, dark_pri, hoof_dark,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [-0.38, 0.0, 0.365 + p_rear], 0.055,
                [-0.96, tail_sway * 1.6, 0.265 + 0.05 * sp], 0.028,
                acc_c, acc_c, 0, 0.16,
            );
            herd_add_curved_capsule(
                &mut acc, q, &rig,
                [-0.33, 0.0, 0.365 + p_rear], 0.186,
                [0.26, neck_lat * 0.25, 0.385 + p_front], 0.194,
                -0.032 + 0.030 * cp, 1, pri, pri, 0, 0.18,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.22, neck_lat * 0.3, 0.405 + p_front], 0.125,
                [0.54, neck_lat * 0.95, 0.705 + nod], 0.082,
                pri, pri, 0, 0.16,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.18, neck_lat * 0.25 - 0.03, 0.465 + p_front], 0.052,
                [0.50, neck_lat * 0.85 - 0.05, 0.745 + nod], 0.044,
                acc_c, acc_c, 0, 0.14,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.53, neck_lat * 0.95, 0.715 + nod], 0.085,
                [0.79, neck_lat * 1.25, 0.575 + nod * 1.25], 0.046,
                pri, dark_pri, 0, 0.16,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.52, neck_lat * 0.95 - 0.06, 0.765 + nod], 0.024,
                [0.54, neck_lat * 0.95 - 0.08, 0.855 + nod], 0.010,
                pri, dark_pri, 0, 0.10,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.52, neck_lat * 0.95 + 0.06, 0.765 + nod], 0.024,
                [0.54, neck_lat * 0.95 + 0.08, 0.855 + nod], 0.010,
                pri, dark_pri, 0, 0.10,
            );
        }
        3 => {
            // 3: OSTRICHES (30% shorter 3-joint bipedal legs, domed back, head bob)
            let skin = [0.80, 0.64, 0.56];
            let skin_dark = [0.62, 0.48, 0.42];
            for sgn in [-1.0f32, 1.0f32] {
                let s_l = if sgn < 0.0 { sp } else { -sp };
                let c_l = if sgn < 0.0 { cp } else { -cp };
                let lift_k = c_l.max(0.0);
                let swing = s_l * 0.31;
                let w_foot = lift_k * 0.155;
                let p_hip = [-0.02, sgn * 0.12, 0.335];
                let p_knee = [0.08 + swing * 0.32, sgn * 0.13, 0.23 + w_foot * 0.35];
                let p_ankle = [-0.05 + swing * 0.62 - 0.07 * lift_k, sgn * 0.125, 0.11 + w_foot * 0.72];
                let p_foot = [swing + 0.04 * (1.0 - lift_k), sgn * 0.12, w_foot];
                herd_eval_articulated_limb(
                    &mut acc, q, &rig, p_hip, p_knee, p_ankle, p_foot, 0.058, 0.028, skin, skin_dark,
                );
            }
            let p_rear = -0.020 * sp2;
            let p_front = 0.020 * sp2;
            herd_add_capsule(
                &mut acc, q, &rig,
                [-0.24, 0.0, 0.415 + p_rear], 0.13,
                [-0.44, tail_sway * 0.6, 0.475 + p_rear], 0.075,
                acc_c, acc_c, 0, 0.06,
            );
            herd_add_curved_capsule(
                &mut acc, q, &rig,
                [-0.18, 0.0, 0.385 + p_rear], 0.205,
                [0.16, neck_lat * 0.2, 0.405 + p_front], 0.188,
                0.055, 4, pri, pri, 0, 0.08,
            );
            let wing_flare = 0.20 + 0.05 * lean.abs();
            herd_add_capsule(
                &mut acc, q, &rig,
                [-0.16, -wing_flare, 0.405 + p_rear * 0.5], 0.055,
                [0.08, -wing_flare * 0.85, 0.415 + p_front * 0.5], 0.042,
                acc_c, pri, 0, 0.06,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [-0.16, wing_flare, 0.405 + p_rear * 0.5], 0.055,
                [0.08, wing_flare * 0.85, 0.415 + p_front * 0.5], 0.042,
                acc_c, pri, 0, 0.06,
            );
            let bob_u = sp2 * 0.045;
            let bob_z = cp2 * 0.052;
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.18, neck_lat * 0.3, 0.415 + p_front], 0.052,
                [0.36 + bob_u, neck_lat * 1.0, 0.935 + bob_z], 0.038,
                skin, skin, 0, 0.06,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.35 + bob_u, neck_lat * 1.0, 0.945 + bob_z], 0.052,
                [0.52 + bob_u, neck_lat * 1.2, 0.925 + bob_z * 1.15], 0.028,
                skin, [0.74, 0.58, 0.44], 0, 0.08,
            );
        }
        4 => {
            // 4: PRONGHORN ANTELOPE (30% shorter legs; 40% males have tall forked pronged horns, 60% females have small prongless horns)
            let p_front = 0.052 * sp;
            let p_rear = -0.048 * (sp * 0.22 + cp * 0.97);
            let bob = cp * 0.058;
            herd_add_quadruped_legs(
                &mut acc, q, &rig, -0.28, 0.24, 0.14, 0.32 + p_rear, 0.32 + p_front, 0.28, 0.13,
                0.056, 0.034, sp, cp, 2, pri, hoof_dark,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [-0.38, 0.0, 0.38 + p_rear], 0.130,
                [-0.30, 0.0, 0.38 + p_rear], 0.155,
                acc_c, acc_c, 0, 0.08,
            );
            herd_add_curved_capsule(
                &mut acc, q, &rig,
                [-0.31, 0.0, 0.36 + p_rear], 0.170,
                [0.25, neck_lat * 0.25, 0.37 + p_front], 0.176,
                -0.016 + 0.046 * cp, 1, pri, acc_c, 3, 0.12,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.22, neck_lat * 0.3, 0.39 + p_front], 0.095,
                [0.48, neck_lat * 0.95, 0.74 + bob], 0.068,
                pri, acc_c, 3, 0.10,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.47, neck_lat * 0.95, 0.75 + bob], 0.072,
                [0.70, neck_lat * 1.2, 0.68 + bob * 1.2], 0.038,
                pri, hoof_dark, 0, 0.10,
            );
            for sgn in [-1.0f32, 1.0f32] {
                if is_male {
                    // Male Pronghorn (40%): prominent tall lyre horns + distinct forward-pointing prong!
                    let h_top = 0.98 + 0.05 * sex_u + bob;
                    herd_add_capsule(
                        &mut acc, q, &rig,
                        [0.48, neck_lat * 0.95 + sgn * 0.05, 0.78 + bob], 0.025,
                        [0.49, neck_lat * 0.95 + sgn * 0.105, h_top], 0.012,
                        hoof_dark, hoof_dark, 0, 0.18,
                    );
                    herd_add_capsule(
                        &mut acc, q, &rig,
                        [0.49, neck_lat * 0.95 + sgn * 0.105, h_top], 0.012,
                        [0.45, neck_lat * 0.95 + sgn * 0.08, h_top + 0.03], 0.007,
                        hoof_dark, hoof_dark, 0, 0.18,
                    );
                    // Forward prong tine jutting ahead from mid-horn
                    herd_add_capsule(
                        &mut acc, q, &rig,
                        [0.49, neck_lat * 0.95 + sgn * 0.082, 0.87 + bob], 0.015,
                        [0.57, neck_lat * 0.95 + sgn * 0.088, 0.91 + bob], 0.007,
                        hoof_dark, hoof_dark, 0, 0.18,
                    );
                } else {
                    // Female Pronghorn (60%): much shorter slender horn spikes with NO forward prong
                    let h_top = 0.855 + 0.02 * sex_u + bob;
                    herd_add_capsule(
                        &mut acc, q, &rig,
                        [0.48, neck_lat * 0.95 + sgn * 0.048, 0.78 + bob], 0.014,
                        [0.49, neck_lat * 0.95 + sgn * 0.072, h_top], 0.007,
                        hoof_dark, hoof_dark, 0, 0.14,
                    );
                }
            }
        }
        5 => {
            // 5: ZEBRAS (30% shorter legs, athletic striped equine anatomy, head nod)
            let p_front = 0.042 * sp;
            let p_rear = -0.038 * (sp * 0.28 + cp * 0.96);
            let nod = cp * 0.062;
            herd_add_quadruped_legs(
                &mut acc, q, &rig, -0.29, 0.24, 0.15, 0.30 + p_rear, 0.31 + p_front, 0.245, 0.12,
                0.066, 0.042, sp, cp, 2, pri, acc_c,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [-0.36, 0.0, 0.36 + p_rear], 0.044,
                [-0.72, tail_sway * 1.3, 0.20], 0.032,
                pri, acc_c, 0, 0.08,
            );
            herd_add_curved_capsule(
                &mut acc, q, &rig,
                [-0.32, 0.0, 0.36 + p_rear], 0.188,
                [0.25, neck_lat * 0.25, 0.37 + p_front], 0.194,
                -0.028 + 0.028 * cp, 1, pri, acc_c, 1, 0.12,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.21, neck_lat * 0.3, 0.39 + p_front], 0.12,
                [0.51, neck_lat * 0.95, 0.69 + nod], 0.082,
                pri, acc_c, 1, 0.12,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.19, neck_lat * 0.3, 0.49 + p_front], 0.038,
                [0.49, neck_lat * 0.92, 0.77 + nod], 0.034,
                acc_c, acc_c, 0, 0.08,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.50, neck_lat * 0.95, 0.70 + nod], 0.084,
                [0.75, neck_lat * 1.2, 0.58 + nod * 1.2], 0.048,
                pri, acc_c, 0, 0.12,
            );
        }
        6 => {
            // 6: BUFFALO (30% shorter legs, thicker waist, big woolly head, horns further forward + 60% female smaller horns)
            let p_front = 0.040 * sp;
            let p_rear = -0.038 * (sp * 0.30 + cp * 0.95);
            let bob = cp * 0.056;
            let wool_dark = [
                (pri[0] * 0.64).clamp(0.06, 0.46),
                (pri[1] * 0.58).clamp(0.05, 0.38),
                (pri[2] * 0.54).clamp(0.04, 0.35),
            ];
            let wool_crown = [
                (pri[0] * 0.80 + 0.04).clamp(0.10, 0.56),
                (pri[1] * 0.70 + 0.03).clamp(0.08, 0.46),
                (pri[2] * 0.62 + 0.02).clamp(0.06, 0.40),
            ];
            herd_add_quadruped_legs(
                &mut acc, q, &rig, -0.32, 0.22, 0.19, 0.26 + p_rear, 0.30 + p_front, 0.215, 0.10,
                0.094, 0.060, sp, cp, 2, wool_dark, hoof_dark,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [-0.40, 0.0, 0.33 + p_rear], 0.045,
                [-0.68, tail_sway, 0.17], 0.032,
                dark_pri, hoof_dark, 0, 0.06,
            );
            // Stockier thicker-waisted hindquarters (`anat_style = 5`) rising into woolly shoulder hump
            herd_add_curved_capsule(
                &mut acc, q, &rig,
                [-0.34, 0.0, 0.32 + p_rear], 0.214,
                [0.06, neck_lat * 0.1, 0.42 + p_front * 0.6], 0.250,
                0.052 + 0.020 * cp, 5, pri, pri, 0, 0.10,
            );
            herd_add_curved_capsule(
                &mut acc, q, &rig,
                [-0.05, 0.0, 0.41 + p_front * 0.5], 0.260,
                [0.21, neck_lat * 0.28, 0.47 + p_front], 0.278,
                0.045, 0, wool_dark, wool_dark, 5, 0.06,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.29, neck_lat * 0.52, 0.45 + bob * 0.7], 0.305,
                [0.74, neck_lat * 1.14, 0.32 + bob], 0.215,
                wool_dark, wool_dark, 5, 0.06,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.34, neck_lat * 0.68, 0.56 + bob * 0.8], 0.245,
                [0.58, neck_lat * 0.98, 0.51 + bob], 0.210,
                wool_crown, wool_dark, 5, 0.07,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.45, neck_lat * 0.86, 0.23 + bob], 0.135,
                [0.66, neck_lat * 1.10, 0.11 + bob], 0.10,
                wool_dark, wool_dark, 5, 0.04,
            );
            // Horns hugging compactly against the sides of the woolly head + 40% bull / 60% cow dimorphism
            let (h_span, r_base, r_mid, r_tip, tip_z) = if is_male {
                (0.29 + 0.03 * sex_u, 0.048, 0.031, 0.015, 0.62 + bob)
            } else {
                (0.225 + 0.02 * sex_u, 0.030, 0.019, 0.010, 0.54 + bob)
            };
            for sgn in [-1.0f32, 1.0f32] {
                herd_add_capsule(
                    &mut acc, q, &rig,
                    [0.55, neck_lat * 0.95 + sgn * 0.16, 0.45 + bob * 0.9], r_base,
                    [0.56, neck_lat * 0.95 + sgn * h_span, 0.49 + bob * 0.95], r_mid,
                    acc_c, acc_c, 0, 0.22,
                );
                herd_add_capsule(
                    &mut acc, q, &rig,
                    [0.56, neck_lat * 0.95 + sgn * h_span, 0.49 + bob * 0.95], r_mid * 0.94,
                    [0.65, neck_lat * 1.05 + sgn * (h_span * 0.86), tip_z], r_tip,
                    acc_c, hoof_dark, 0, 0.24,
                );
            }
        }
        7 => {
            // 7: CARIBOU (30% shorter legs, athletic ungulate body, 40% bull / 60% cow antlers)
            let p_rear = -0.028 * sp2;
            let p_front = 0.028 * sp2;
            let bob = 0.044 * cp2;
            herd_add_quadruped_legs(
                &mut acc, q, &rig, -0.30, 0.24, 0.15, 0.32 + p_rear, 0.32 + p_front, 0.245, 0.125,
                0.062, 0.040, sp, cp, 0, dark_pri, hoof_dark,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [-0.38, 0.0, 0.38 + p_rear], 0.105,
                [-0.31, 0.0, 0.37 + p_rear], 0.145,
                acc_c, pri, 0, 0.06,
            );
            herd_add_curved_capsule(
                &mut acc, q, &rig,
                [-0.32, 0.0, 0.36 + p_rear], 0.178,
                [0.25, neck_lat * 0.25, 0.38 + p_front], 0.188,
                -0.025 + 0.016 * cp2, 1, pri, pri, 0, 0.10,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.20, neck_lat * 0.3, 0.39 + p_front], 0.135,
                [0.48, neck_lat * 0.9, 0.62 + bob], 0.095,
                acc_c, acc_c, 0, 0.08,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.47, neck_lat * 0.9, 0.63 + bob], 0.078,
                [0.73, neck_lat * 1.2, 0.57 + bob * 1.15], 0.044,
                pri, dark_pri, 0, 0.10,
            );
            let rack = if is_male {
                0.98 + 0.22 * sex_u
            } else {
                0.54 + 0.16 * sex_u
            };
            let ant_col = [0.76, 0.71, 0.62];
            for sgn in [-1.0f32, 1.0f32] {
                let elbow = [
                    0.36,
                    neck_lat * 0.8 + sgn * 0.18 * rack,
                    0.82 + 0.10 * rack + bob,
                ];
                let tip = [
                    0.56,
                    neck_lat * 1.0 + sgn * 0.20 * rack,
                    1.00 + 0.14 * rack + bob,
                ];
                herd_add_capsule(
                    &mut acc, q, &rig,
                    [0.48, neck_lat * 0.9 + sgn * 0.05, 0.68 + bob], 0.022,
                    elbow, 0.017,
                    ant_col, ant_col, 0, 0.16,
                );
                herd_add_capsule(
                    &mut acc, q, &rig,
                    elbow, 0.017,
                    tip, 0.011,
                    ant_col, ant_col, 0, 0.16,
                );
                herd_add_capsule(
                    &mut acc, q, &rig,
                    elbow, 0.014,
                    [0.30, neck_lat * 0.75 + sgn * 0.24 * rack, 0.98 + 0.10 * rack + bob], 0.009,
                    ant_col, ant_col, 0, 0.16,
                );
            }
        }
        8 => {
            // 8: NZ SHEEP (30% shorter legs, thicker plump woolly waist, bouncy hop & head bob)
            let p_front = 0.038 * sp2;
            let p_rear = -0.035 * (sp2 * 0.20 + cp2 * 0.98);
            let bob = 0.046 * cp2;
            herd_add_quadruped_legs(
                &mut acc, q, &rig, -0.24, 0.20, 0.14, 0.24 + p_rear, 0.24 + p_front, 0.195, 0.10,
                0.052, 0.034, sp, cp, 0, acc_c, hoof_dark,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [-0.30, 0.0, 0.32 + p_rear], 0.075,
                [-0.42, tail_sway * 0.6, 0.25 + p_rear], 0.055,
                pri, pri, 5, 0.04,
            );
            herd_add_curved_capsule(
                &mut acc, q, &rig,
                [-0.25, 0.0, 0.32 + p_rear], 0.266,
                [0.20, neck_lat * 0.2, 0.33 + p_front], 0.260,
                0.058 + 0.022 * cp2, 4, pri, pri, 5, 0.04,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.24, neck_lat * 0.5, 0.42 + p_front * 0.6], 0.138,
                [0.36, neck_lat * 0.75, 0.48 + bob], 0.118,
                pri, pri, 5, 0.04,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.36, neck_lat * 0.8, 0.45 + bob], 0.085,
                [0.57, neck_lat * 1.1, 0.37 + bob * 1.15], 0.050,
                acc_c, acc_c, 0, 0.06,
            );
            for sgn in [-1.0f32, 1.0f32] {
                herd_add_capsule(
                    &mut acc, q, &rig,
                    [0.36, neck_lat * 0.8 + sgn * 0.08, 0.46 + bob], 0.030,
                    [0.34, neck_lat * 0.8 + sgn * 0.20, 0.44 + bob], 0.018,
                    acc_c, acc_c, 0, 0.04,
                );
            }
        }
        9 => {
            // 9: ELEPHANTS (30% shorter columnar legs, thicker waist, thinner neck pinch & distinct rounded head)
            let p_rear = -0.020 * sp2;
            let p_front = 0.020 * sp2;
            let bob = 0.030 * cp2;
            herd_add_quadruped_legs(
                &mut acc, q, &rig, -0.32, 0.20, 0.20, 0.29 + p_rear, 0.31 + p_front, 0.18, 0.08,
                0.11, 0.088, sp, cp, 3, dark_pri, dark_pri,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [-0.42, 0.0, 0.37 + p_rear], 0.038,
                [-0.64, tail_sway * 0.8, 0.14], 0.022,
                dark_pri, hoof_dark, 0, 0.04,
            );
            herd_add_curved_capsule(
                &mut acc, q, &rig,
                [-0.34, 0.0, 0.38 + p_rear], 0.278,
                [0.16, neck_lat * 0.16, 0.41 + p_front], 0.236,
                0.064 + 0.012 * cp2, 3, pri, pri, 2, 0.07,
            );
            // Distinct narrower neck area just behind the elephant's head
            let neck_shade = [
                mix(pri[0], dark_pri[0], 0.26),
                mix(pri[1], dark_pri[1], 0.26),
                mix(pri[2], dark_pri[2], 0.26),
            ];
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.17, neck_lat * 0.22, 0.41 + p_front * 0.8], 0.146,
                [0.33, neck_lat * 0.48, 0.43 + bob * 0.5], 0.136,
                neck_shade, neck_shade, 2, 0.05,
            );
            let flap = 0.35 + 0.08 * (sp2 * (indiv * TAU).cos() + cp2 * (indiv * TAU).sin()).abs();
            let ear_dark = [pri[0] * 0.78, pri[1] * 0.76, pri[2] * 0.76];
            herd_add_tri_plate(
                &mut acc, q, &rig,
                [0.40, neck_lat * 0.62 - 0.10, 0.48 + bob * 0.7],
                [0.24, neck_lat * 0.42 - flap, 0.54 + bob * 0.6],
                [0.22, neck_lat * 0.42 - flap * 0.82, 0.23 + bob * 0.5],
                0.052, pri, ear_dark, false,
            );
            herd_add_tri_plate(
                &mut acc, q, &rig,
                [0.40, neck_lat * 0.62 + 0.10, 0.48 + bob * 0.7],
                [0.24, neck_lat * 0.42 + flap, 0.54 + bob * 0.6],
                [0.22, neck_lat * 0.42 + flap * 0.82, 0.23 + bob * 0.5],
                0.052, pri, ear_dark, false,
            );
            // Clearly distinct rounded elephant skull dome ahead of the narrow neck
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.37, neck_lat * 0.58, 0.46 + bob * 0.7], 0.196,
                [0.54, neck_lat * 0.88, 0.48 + bob], 0.164,
                pri, pri, 2, 0.08,
            );
            let tr_sway = neck_lat * 1.4 + (sp * (indiv * 4.0).cos() + cp * (indiv * 4.0).sin()) * 0.09;
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.57, neck_lat * 0.96, 0.39 + bob], 0.080,
                [0.83, tr_sway, 0.17 + bob * 1.1], 0.050,
                pri, dark_pri, 2, 0.06,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.83, tr_sway, 0.17 + bob * 1.1], 0.048,
                [0.99, tr_sway + 0.06, 0.11 + bob * 1.1], 0.030,
                dark_pri, dark_pri, 0, 0.06,
            );
            if indiv > 0.20 {
                let t_len = 0.18 + 0.14 * indiv;
                for sgn in [-1.0f32, 1.0f32] {
                    herd_add_capsule(
                        &mut acc, q, &rig,
                        [0.56, neck_lat * 0.95 + sgn * 0.10, 0.31 + bob], 0.026,
                        [0.58 + t_len, neck_lat * 1.2 + sgn * 0.13, 0.29 + bob], 0.011,
                        acc_c, acc_c, 0, 0.26,
                    );
                }
            }
        }
        10 => {
            // 10: WILDEBEESTS (30% shorter legs, front shoulder hump, 40% prominent bull horns / 60% smaller cow horns)
            let p_front = 0.050 * sp;
            let p_rear = -0.046 * (sp * 0.24 + cp * 0.97);
            let nod = (cp * 0.92 - sp * 0.39) * 0.066;
            herd_add_quadruped_legs(
                &mut acc, q, &rig, -0.30, 0.24, 0.15, 0.29 + p_rear, 0.33 + p_front, 0.245, 0.12,
                0.066, 0.040, sp, cp, 2, dark_pri, acc_c,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [-0.38, 0.0, 0.33 + p_rear], 0.048,
                [-0.86, tail_sway * 1.4, 0.19], 0.030,
                acc_c, acc_c, 0, 0.10,
            );
            herd_add_curved_capsule(
                &mut acc, q, &rig,
                [-0.33, 0.0, 0.31 + p_rear], 0.168,
                [0.26, neck_lat * 0.25, 0.44 + p_front], 0.206,
                -0.022 + 0.026 * cp, 2, pri, pri, 4, 0.12,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.22, neck_lat * 0.3, 0.41 + p_front], 0.13,
                [0.48, neck_lat * 0.9, 0.49 + nod], 0.105,
                pri, pri, 4, 0.10,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.18, neck_lat * 0.25, 0.51 + p_front], 0.042,
                [0.46, neck_lat * 0.88, 0.57 + nod], 0.038,
                acc_c, acc_c, 0, 0.08,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.32, neck_lat * 0.6, 0.31 + p_front * 0.5], 0.048,
                [0.50, neck_lat * 0.95, 0.27 + nod], 0.040,
                acc_c, acc_c, 0, 0.06,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.48, neck_lat * 0.95, 0.49 + nod], 0.092,
                [0.72, neck_lat * 1.2, 0.31 + nod * 1.15], 0.055,
                acc_c, acc_c, 0, 0.12,
            );
            let (h_span, r_b, r_t, h_z) = if is_male {
                (0.30 + 0.04 * sex_u, 0.035, 0.014, 0.69 + nod)
            } else {
                (0.17 + 0.02 * sex_u, 0.021, 0.009, 0.60 + nod)
            };
            for sgn in [-1.0f32, 1.0f32] {
                herd_add_capsule(
                    &mut acc, q, &rig,
                    [0.48, neck_lat * 0.95 + sgn * 0.06, 0.54 + nod], r_b,
                    [0.47, neck_lat * 0.95 + sgn * h_span, h_z], r_t,
                    acc_c, acc_c, 0, 0.20,
                );
            }
        }
        11 => {
            // 11: GIRAFFES (full long legs + dramatic real-life rocking-horse front-to-back vertical gallop!)
            let p_front = 0.145 * sp;
            let p_rear = -0.135 * (sp * 0.22 + cp * 0.97);
            let neck_ang = 0.36 + 0.125 * cp - 0.045 * sp;
            let neck_len = 0.83 + 0.07 * indiv;
            herd_add_quadruped_legs(
                &mut acc, q, &rig, -0.24, 0.20, 0.135, 0.49 + p_rear, 0.55 + p_front, 0.35, 0.26,
                0.056, 0.035, sp, cp, 2, pri, hoof_dark,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [-0.30, 0.0, 0.54 + p_rear], 0.034,
                [-0.62, tail_sway * 1.3, 0.28 + p_rear * 0.5], 0.024,
                pri, acc_c, 0, 0.06,
            );
            herd_add_curved_capsule(
                &mut acc, q, &rig,
                [-0.27, 0.0, 0.53 + p_rear], 0.172,
                [0.21, neck_lat * 0.25, 0.68 + p_front], 0.194,
                -0.018 + 0.036 * cp, 1, pri, acc_c, 6, 0.10,
            );
            let neck_top_u = 0.20 + neck_len * neck_ang.sin();
            let neck_top_w = (0.72 + p_front) + neck_len * neck_ang.cos();
            herd_add_curved_capsule_ext(
                &mut acc, q, &rig,
                [0.20, neck_lat * 0.26, 0.72 + p_front], 0.116,
                [neck_top_u, neck_lat * 1.10, neck_top_w], 0.062,
                0.022, 0, pri, acc_c, 6, 0.10, 0.024,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.15, neck_lat * 0.22, 0.79 + p_front], 0.028,
                [neck_top_u - 0.04, neck_lat * 1.05, neck_top_w + 0.02], 0.022,
                acc_c, acc_c, 0, 0.06,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [neck_top_u - 0.01, neck_lat * 1.10, neck_top_w + 0.01], 0.072,
                [neck_top_u + 0.22, neck_lat * 1.32, neck_top_w - 0.06], 0.036,
                pri, dark_pri, 0, 0.10,
            );
            for sgn in [-1.0f32, 1.0f32] {
                herd_add_capsule(
                    &mut acc, q, &rig,
                    [neck_top_u, neck_lat * 1.10 + sgn * 0.04, neck_top_w + 0.04], 0.018,
                    [neck_top_u - 0.01, neck_lat * 1.10 + sgn * 0.06, neck_top_w + 0.15], 0.020,
                    pri, acc_c, 0, 0.10,
                );
                herd_add_capsule(
                    &mut acc, q, &rig,
                    [neck_top_u - 0.01, neck_lat * 1.08 + sgn * 0.05, neck_top_w + 0.01], 0.020,
                    [neck_top_u - 0.04, neck_lat * 1.08 + sgn * 0.14, neck_top_w], 0.012,
                    pri, acc_c, 0, 0.06,
                );
            }
        }
        12..=19 => {
            // 12..19: BEARS (`12`=Polar, `13`=Grizzly, `14`=Sun, `15`=Brown, `16`=Black, `17`=Panda,
            // `18`=Marmelade Andean Spectacled Bear, `19`=Single Paddington Bear in blue dufflecoat & red rain hat!)
            let is_polar = animal == 12;
            let is_grizzly = animal == 13;
            let is_sun = animal == 14;
            let is_brown = animal == 15;
            let is_panda = animal == 17;
            let is_paddington = animal == 19;
            let is_spectacled = animal == 18 || is_paddington;

            let p_rear = -0.026 * sp2;
            let p_front = 0.026 * sp2;
            let bob = 0.034 * cp2;
            let head_sway = neck_lat * 0.95 + 0.042 * sp;

            let leg_col = if is_panda { acc_c } else { dark_pri };
            let paw_col = if is_polar || is_panda {
                [0.14, 0.14, 0.15]
            } else {
                hoof_dark
            };
            // Stout, thick furry bear legs clearly visible supporting the heavy frame
            herd_add_quadruped_legs(
                &mut acc, q, &rig, -0.29, 0.18, 0.175, 0.28 + p_rear, 0.30 + p_front, 0.21, 0.095,
                0.098, 0.068, sp, cp, 3, leg_col, paw_col,
            );
            // Tiny stubby bear tail tucked low on the rounded rump
            herd_add_capsule(
                &mut acc, q, &rig,
                [-0.38, 0.0, 0.33 + p_rear], 0.048,
                [-0.44, tail_sway * 0.35, 0.30 + p_rear], 0.034,
                pri, dark_pri, 0, 0.04,
            );

            // Authentic ursine torso (`anat_style = 6`): big rounded rump, thick furry waist with slight
            // dorsal saddle dip, and high muscular shoulder hump over the forelegs!
            // Giant Panda (`is_panda`) paints its black shoulder & chest saddle directly via `pat_mode = 8` (zero Z-fighting!).
            let u_sh_end = if is_polar { 0.23 } else { 0.20 };
            let sh_z = if is_grizzly || is_brown { 0.375 } else { 0.355 };
            let (body_col1, body_pat) = if is_panda {
                (acc_c, 8)
            } else if is_grizzly {
                (
                    [
                        mix(pri[0], acc_c[0], 0.38),
                        mix(pri[1], acc_c[1], 0.38),
                        mix(pri[2], acc_c[2], 0.36),
                    ],
                    0,
                )
            } else {
                (pri, 0)
            };
            herd_add_curved_capsule(
                &mut acc, q, &rig,
                [-0.34, 0.0, 0.33 + p_rear], 0.232,
                [u_sh_end, neck_lat * 0.20, sh_z + p_front], 0.226,
                0.048 + 0.010 * cp2, 6, pri, body_col1, body_pat, 0.07,
            );

            // Thick furry bear neck sloping slightly downward from the high shoulder hump into the wide skull
            let u_neck1 = if is_polar { 0.40 } else { 0.35 };
            let neck_col0 = if is_panda { acc_c } else { body_col1 };
            herd_add_capsule(
                &mut acc, q, &rig,
                [u_sh_end - 0.02, head_sway * 0.25, sh_z + 0.02 + p_front * 0.8], if is_polar { 0.160 } else { 0.174 },
                [u_neck1, head_sway * 0.55, 0.36 + p_front * 0.3 + bob * 0.5], if is_polar { 0.140 } else { 0.152 },
                neck_col0, pri, 0, 0.06,
            );

            if is_sun {
                // Sun Bear bright golden-orange chest U-crescent peeking forward under throat (depth-biased against flicker)
                herd_add_marking_capsule(
                    &mut acc, q, &rig,
                    [0.24, head_sway * 0.38 - 0.085, 0.27 + p_front], 0.050,
                    [0.24, head_sway * 0.38 + 0.085, 0.27 + p_front], 0.050,
                    acc_c, acc_c, 0.08,
                );
            }

            if is_paddington {
                // Royal-blue wool dufflecoat with collar/hood roll & warm wooden toggles on JUST THIS ONE bear!
                let coat_blue = [0.13, 0.34, 0.76];
                let coat_navy = [0.09, 0.24, 0.58];
                let toggle_wood = [0.74, 0.54, 0.28];
                herd_add_curved_capsule_ext(
                    &mut acc, q, &rig,
                    [-0.24, 0.0, 0.345 + p_rear * 0.8], 0.244,
                    [0.23, neck_lat * 0.22, 0.375 + p_front], 0.238,
                    0.052 + 0.010 * cp2, 6, coat_blue, coat_navy, 0, 0.06, 0.045,
                );
                // Dufflecoat folded hood/collar roll behind the neck + dorsal wooden toggles
                herd_add_marking_capsule(
                    &mut acc, q, &rig,
                    [0.22, head_sway * 0.38 - 0.11, 0.45 + p_front], 0.064,
                    [0.22, head_sway * 0.38 + 0.11, 0.45 + p_front], 0.064,
                    coat_blue, coat_navy, 0.05,
                );
                herd_add_marking_capsule(
                    &mut acc, q, &rig,
                    [0.06, neck_lat * 0.12 - 0.05, 0.50 + p_front * 0.6], 0.022,
                    [0.06, neck_lat * 0.12 + 0.05, 0.50 + p_front * 0.6], 0.022,
                    toggle_wood, toggle_wood, 0.14,
                );
            }

            // Broad furry cheeked bear cranium + distinct narrower tapering dish-faced snout/muzzle + dark nose
            let head_u0 = if is_polar { 0.38 } else { 0.34 };
            let head_u1 = if is_polar { 0.54 } else { 0.49 };
            herd_add_capsule(
                &mut acc, q, &rig,
                [head_u0, head_sway * 0.58, 0.365 + p_front * 0.3 + bob * 0.7], if is_polar { 0.148 } else { 0.164 },
                [head_u1, head_sway * 0.88, 0.35 + bob], 0.132,
                pri, pri, 0, 0.06,
            );

            let muz_col = if is_polar || is_panda {
                pri
            } else {
                acc_c
            };
            herd_add_capsule(
                &mut acc, q, &rig,
                [head_u1 - 0.01, head_sway * 0.92, 0.32 + bob], 0.080,
                [head_u1 + 0.19, head_sway * 1.15, 0.28 + bob], 0.048,
                muz_col, muz_col, 0, 0.07,
            );
            let nose_col = [0.10, 0.10, 0.11];
            herd_add_capsule(
                &mut acc, q, &rig,
                [head_u1 + 0.18, head_sway * 1.16, 0.295 + bob], 0.033,
                [head_u1 + 0.215, head_sway * 1.18, 0.29 + bob], 0.026,
                nose_col, nose_col, 0, 0.18,
            );

            // High-set rounded furry bear ears + zero-flicker depth-biased facial markings
            let (ear_col, ear_tip) = if is_panda {
                (acc_c, acc_c)
            } else if is_polar {
                let ep = [
                    mix(pri[0], dark_pri[0], 0.24),
                    mix(pri[1], dark_pri[1], 0.24),
                    mix(pri[2], dark_pri[2], 0.24),
                ];
                (ep, pri)
            } else {
                let tip = [
                    mix(pri[0], acc_c[0], 0.42),
                    mix(pri[1], acc_c[1], 0.42),
                    mix(pri[2], acc_c[2], 0.38),
                ];
                (dark_pri, tip)
            };
            for sgn in [-1.0f32, 1.0f32] {
                if !is_paddington {
                    herd_add_capsule(
                        &mut acc, q, &rig,
                        [head_u0 + 0.03, head_sway * 0.64 + sgn * 0.135, 0.475 + bob * 0.85], 0.042,
                        [head_u0 + 0.04, head_sway * 0.66 + sgn * 0.150, 0.515 + bob * 0.85], 0.038,
                        ear_col, ear_tip, 0, 0.05,
                    );
                }
                if is_panda {
                    herd_add_marking_capsule(
                        &mut acc, q, &rig,
                        [head_u1 - 0.02, head_sway * 0.90 + sgn * 0.074, 0.40 + bob], 0.038,
                        [head_u1 + 0.02, head_sway * 0.94 + sgn * 0.068, 0.38 + bob], 0.032,
                        acc_c, acc_c, 0.06,
                    );
                } else if is_spectacled {
                    // Andean spectacled bear cream facial rings around dark eyes
                    herd_add_marking_capsule(
                        &mut acc, q, &rig,
                        [head_u1 - 0.02, head_sway * 0.89 + sgn * 0.074, 0.40 + bob], 0.040,
                        [head_u1 + 0.02, head_sway * 0.94 + sgn * 0.068, 0.38 + bob], 0.035,
                        acc_c, acc_c, 0.06,
                    );
                    herd_add_marking_capsule(
                        &mut acc, q, &rig,
                        [head_u1, head_sway * 0.91 + sgn * 0.074, 0.405 + bob], 0.019,
                        [head_u1 + 0.015, head_sway * 0.93 + sgn * 0.071, 0.395 + bob], 0.017,
                        nose_col, nose_col, 0.12,
                    );
                } else {
                    herd_add_marking_capsule(
                        &mut acc, q, &rig,
                        [head_u1 - 0.005, head_sway * 0.90 + sgn * 0.068, 0.40 + bob], 0.017,
                        [head_u1 + 0.012, head_sway * 0.92 + sgn * 0.066, 0.395 + bob], 0.015,
                        nose_col, nose_col, 0.14,
                    );
                }
            }

            if is_paddington {
                // Classic wide-brimmed red bush/rain hat perched cleanly on top of Paddington's head!
                let hat_red = [0.85, 0.14, 0.15];
                let hat_crimson = [0.65, 0.09, 0.10];
                herd_add_curved_capsule_ext(
                    &mut acc, q, &rig,
                    [head_u0 + 0.01, head_sway * 0.66, 0.48 + bob * 0.9], 0.205,
                    [head_u1, head_sway * 0.90, 0.47 + bob], 0.190,
                    0.0, 0, hat_red, hat_crimson, 0, 0.08, 0.09,
                );
                herd_add_curved_capsule_ext(
                    &mut acc, q, &rig,
                    [head_u0 + 0.06, head_sway * 0.72, 0.54 + bob * 0.95], 0.134,
                    [head_u1 - 0.02, head_sway * 0.86, 0.56 + bob], 0.120,
                    0.0, 0, hat_red, hat_red, 0, 0.10, 0.10,
                );
            }
        }
        _ => {
            // 20: RED KANGAROOS (synchronized bipedal bounding hop, long counter-whipping tail,
            // pear-shaped marsupial torso, tucked forearms, upright neck, & tall pointed ears!)
            let air = sp.max(0.0);
            let gnd = (-sp).max(0.0);
            let crouch = -0.055 * gnd;
            let p_rear = crouch + 0.025 * air;
            let p_front = -0.025 * gnd + 0.045 * cp * air + 0.030 * air;
            let bob = 0.040 * air - 0.030 * gnd + 0.024 * cp;

            // Synchronized twin hopping hind legs (`hip -> stifle knee -> Achilles hock -> long syndactyl foot`)
            let u_foot = -0.05 - 0.21 * cp + 0.05 * air;
            let w_foot = 0.17 * air;
            let u_ankle = u_foot - 0.17;
            let w_ankle = (0.04 + 0.06 * cp.max(0.0)) * (1.0 - air) + 0.21 * air;
            let u_knee = mix(-0.14, u_ankle, 0.45) + 0.15 + 0.05 * air + 0.04 * gnd;
            let w_knee = mix(0.29 + crouch, w_ankle, 0.48) + 0.05 * air;
            for sgn in [-1.0f32, 1.0f32] {
                herd_eval_articulated_limb(
                    &mut acc,
                    q,
                    &rig,
                    [-0.14, sgn * 0.125, 0.29 + crouch],
                    [u_knee, sgn * 0.130, w_knee],
                    [u_ankle, sgn * 0.120, w_ankle],
                    [u_foot, sgn * 0.115, w_foot],
                    0.088,
                    0.032,
                    pri,
                    hoof_dark,
                );
            }

            // Long, thick 2-segment counterbalance tail whipping smoothly in opposition to the hop
            let tail_mid = [
                -0.58,
                tail_sway * 0.7,
                0.18 - 0.05 * air + 0.03 * gnd,
            ];
            herd_add_capsule(
                &mut acc, q, &rig,
                [-0.20, 0.0, 0.28 + p_rear], 0.092,
                tail_mid, 0.056,
                pri, pri, 0, 0.07,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                tail_mid, 0.054,
                [-0.96, tail_sway * 1.4, 0.16 - 0.06 * air + 0.09 * gnd], 0.026,
                pri, dark_pri, 0, 0.06,
            );

            // Pear-shaped forward-pitched marsupial torso (muscular haunches tapering to slender chest)
            herd_add_curved_capsule(
                &mut acc, q, &rig,
                [-0.20, 0.0, 0.29 + p_rear], 0.186,
                [0.20, neck_lat * 0.22, 0.42 + p_front], 0.124,
                0.028, 0, pri, pri, 0, 0.09,
            );
            // Pale cream-buff marsupial chest & throat highlight
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.08, neck_lat * 0.18, 0.34 + p_front * 0.8], 0.098,
                [0.22, neck_lat * 0.32, 0.43 + p_front], 0.084,
                acc_c, acc_c, 0, 0.06,
            );

            // Short tucked forearms & dark paws held in front of chest
            for sgn in [-1.0f32, 1.0f32] {
                herd_add_capsule(
                    &mut acc, q, &rig,
                    [0.19, neck_lat * 0.25 + sgn * 0.090, 0.39 + p_front], 0.038,
                    [0.33, neck_lat * 0.46 + sgn * 0.072, 0.29 + p_front + 0.04 * air], 0.022,
                    pri, hoof_dark, 0, 0.06,
                );
            }

            // Upright slender neck + tapered kangaroo head + tall pointed ears
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.19, neck_lat * 0.28, 0.43 + p_front], 0.086,
                [0.35, neck_lat * 0.85, 0.66 + bob], 0.060,
                pri, pri, 0, 0.08,
            );
            herd_add_capsule(
                &mut acc, q, &rig,
                [0.34, neck_lat * 0.85, 0.67 + bob], 0.074,
                [0.54, neck_lat * 1.15, 0.61 + bob], 0.034,
                pri, hoof_dark, 0, 0.09,
            );
            for sgn in [-1.0f32, 1.0f32] {
                herd_add_capsule(
                    &mut acc, q, &rig,
                    [0.33, neck_lat * 0.82 + sgn * 0.042, 0.71 + bob], 0.030,
                    [0.28, neck_lat * 0.78 + sgn * 0.115, 0.89 + bob], 0.013,
                    pri, acc_c, 0, 0.07,
                );
            }
        }
    }

    if acc.a <= 0.002 {
        return [0.0; 4];
    }
    let out_a = (acc.a * base_alpha).clamp(0.0, 1.0);
    [
        (acc.premul[0] / acc.a).clamp(0.0, 1.0),
        (acc.premul[1] / acc.a).clamp(0.0, 1.0),
        (acc.premul[2] / acc.a).clamp(0.0, 1.0),
        out_a,
    ]
}

/// Evaluates species-specific single footprint SDF at local print coordinates `p` (`+x` forward, `+y` lateral).
fn eval_single_print_sdf(p: [f32; 2], animal: i32) -> f32 {
    let ax = p[0];
    let ay = p[1].abs();
    match animal {
        0 => {
            // Triceratops: heavy 3-toed dinosaur pad (broad heel + center toe + splayed side toes)
            let d_heel = v2_len([ax + 0.035, p[1]]) - 0.088;
            let (t_mid, _, _) = sd_seg(p, [-0.01, 0.0], [0.115, 0.0]);
            let (t_side, _, _) = sd_seg([ax, ay], [-0.01, 0.03], [0.085, 0.105]);
            smin_f(d_heel, (t_mid - 0.044).min(t_side - 0.038), 0.025)
        }
        1 => {
            // Camels: broad round-oval cushioned two-toed desert pad with front cleft
            let d_pad = v2_len([ax * 0.88, ay * 0.96]) - 0.112;
            let d_cleft = v2_len([ax - 0.095, p[1] * 2.4]) - 0.042;
            d_pad.max(-d_cleft)
        }
        2 | 5 => {
            // Brumbies (2) & Zebras (5): U-shaped / oval equine single-hoof wall + rear frog notch
            let k_x = if animal == 5 { 0.95 } else { 0.88 };
            let d_outer = v2_len([ax * k_x, p[1] * 1.05]) - 0.096;
            let d_frog = v2_len([ax + 0.045, p[1] * 1.65]) - 0.052;
            d_outer.max(-d_frog)
        }
        3 => {
            // Ostriches: 2-toed didactyl bird track (long stout inner forward toe + smaller outer toe)
            let (d_main, _, _) = sd_seg(p, [-0.075, -0.01], [0.115, -0.015]);
            let (d_outer, _, _) = sd_seg(p, [-0.045, 0.01], [0.065, 0.085]);
            smin_f(d_main - 0.030, d_outer - 0.023, 0.014)
        }
        6 => {
            // Buffalo: large wide heavy roundish cloven bovine hoof
            let d_half = v2_len([ax * 0.92, (ay - 0.048) * 1.35]) - 0.072;
            let gap = 0.015 - ay;
            d_half.max(gap)
        }
        7 => {
            // Caribou: wide curved twin-crescent snowshoe cloven hooves + rear dewclaw dots
            let d_outer = v2_len([ax * 0.90, ay - 0.038]) - 0.078;
            let d_inner = v2_len([ax * 0.95 + 0.01, ay * 1.5]) - 0.036;
            let d_dew = v2_len([ax + 0.125, ay - 0.048]) - 0.020;
            d_outer.max(-d_inner).min(d_dew)
        }
        8 => {
            // NZ Sheep: petite dainty cloven hoofprint
            let (d_lobe, _, _) = sd_seg([ax, ay], [-0.045, 0.032], [0.050, 0.022]);
            (d_lobe - 0.024).max(0.010 - ay)
        }
        9 => {
            // Elephants: large round circular/oval pachyderm sole pad with subtle front toe scallops
            let r_sole = 0.128 + 0.008 * (p[1] * 36.0).cos() * smoothstep(0.0, 0.10, ax);
            v2_len([ax * 0.94, p[1]]) - r_sole
        }
        11 => {
            // Giraffes: large elongated split cloven giraffe hoofprint
            let (d_lobe, h, _) = sd_seg([ax, ay], [-0.088, 0.044], [0.092, 0.026]);
            let rad = mix(0.040, 0.024, h);
            (d_lobe - rad).max(0.013 - ay)
        }
        12..=19 => {
            // Bears: wide plantigrade sole pad + arc of 5 distinct front toe pads!
            let d_sole = v2_len([(ax + 0.032) * 1.18, p[1] * 0.88]) - 0.082;
            let d_toe0 = v2_len([ax - 0.082, p[1]]) - 0.021;
            let d_toe1 = v2_len([ax - 0.072, ay - 0.044]) - 0.020;
            let d_toe2 = v2_len([ax - 0.046, ay - 0.084]) - 0.018;
            d_sole.min(d_toe0.min(d_toe1.min(d_toe2)))
        }
        20 => {
            // Red Kangaroos: parallel twin long syndactyl hind-foot landing prints + central rear tail-brush drag!
            let fy = ay - 0.115;
            let (d_main, h_m, _) = sd_seg([ax, fy], [-0.105, 0.0], [0.135, -0.008]);
            let d_foot = d_main - mix(0.030, 0.017, h_m);
            let (d_side, _, _) = sd_seg([ax, fy], [0.01, 0.014], [0.095, 0.048]);
            let (d_tail, _, _) = sd_seg([ax, ay], [-0.25, 0.0], [-0.10, 0.0]);
            d_foot.min(d_side - 0.014).min(d_tail - 0.018)
        }
        _ => {
            // Pronghorn (4) & Wildebeests (10): sleek tapered cloven ungulate hoof
            let len_s = if animal == 10 { 0.072 } else { 0.062 };
            let (d_lobe, h, _) = sd_seg([ax, ay], [-len_s, 0.038], [len_s, 0.020]);
            let rad = mix(0.034, 0.018, h);
            (d_lobe - rad).max(0.011 - ay)
        }
    }
}

fn evaluate_track_pixel(px: f32, py: f32, inst: &SdfPrimitiveInstance) -> [f32; 4] {
    let base_alpha = inst.fill_color_start[3].clamp(0.0, 0.65);
    if base_alpha <= 0.003 {
        return [0.0; 4];
    }
    let cx = inst.corner_radii[0];
    let cy = inst.corner_radii[1];
    let cf = inst.corner_radii[2];
    let sf = inst.corner_radii[3];
    let s = inst.border_color[0].max(6.0);
    let flip = if inst.border_color[1] >= 0.0 { 1.0 } else { -1.0 };
    let jit = inst.border_color[2];
    let age_norm = inst.border_color[3].clamp(0.0, 1.0);
    let animal = inst.fill_color_end[3].round() as i32;

    let dx = (px - cx) / s;
    let dy = (py - cy) / s;
    if dx * dx + dy * dy > 0.62 * 0.62 {
        return [0.0; 4];
    }
    // Transform into stride-local `(u_fwd, v_lat)`
    let u = dx * cf + dy * sf;
    let v = (-dx * sf + dy * cf) * flip;

    // Soften imprint edges slightly as tracks weather and fade into the ground
    let aa = (1.35 / s).clamp(0.018, 0.09) + age_norm * 0.025;
    let rim_outer = aa + 0.014;
    let max_r = 0.18 + rim_outer;

    let d = if animal == 3 {
        // Bipedal ostrich: single alternating left/right striding foot
        let p_sel = [u, v - 0.13];
        if v2_dot(p_sel, p_sel) > max_r * max_r {
            return [0.0; 4];
        }
        eval_single_print_sdf(p_sel, 3)
    } else if animal == 20 {
        // Bipedal hopping kangaroo: twin parallel hind feet + central tail drag evaluated in 1 symmetric pass
        let roo_r = 0.28 + rim_outer;
        if u * u + v * v > roo_r * roo_r {
            return [0.0; 4];
        }
        eval_single_print_sdf([u, v], 20)
    } else {
        // Quadruped stride stamp: exact perpendicular bisector selects ONLY the nearer print (halves SDF cost!)
        let j_off = (jit - 0.5) * 0.05;
        let pick_fore = (u - (0.005 + j_off)) * 0.41 + (v - 0.005) * 0.31 >= 0.0;
        let p_sel = if pick_fore {
            [u - (0.21 + j_off), v - 0.16]
        } else {
            [u + (0.20 - j_off), v + 0.15]
        };
        if v2_dot(p_sel, p_sel) > max_r * max_r {
            return [0.0; 4];
        }
        eval_single_print_sdf(p_sel, animal)
    };
    if d >= rim_outer {
        return [0.0; 4];
    }

    let inner_cov = 1.0 - smoothstep(-aa * 0.55, aa, d);
    let rim_cov = (1.0 - smoothstep(0.0, rim_outer, d)) * (1.0 - inner_cov) * 0.15;
    let tot_cov = (inner_cov + rim_cov).clamp(0.0, 1.0);
    if tot_cov <= 0.002 {
        return [0.0; 4];
    }

    let tr_rgb = [
        inst.fill_color_start[0],
        inst.fill_color_start[1],
        inst.fill_color_start[2],
    ];
    let rim_rgb = [
        inst.fill_color_end[0],
        inst.fill_color_end[1],
        inst.fill_color_end[2],
    ];
    let w_rim = (rim_cov / tot_cov).clamp(0.0, 1.0);
    [
        mix(tr_rgb[0], rim_rgb[0], w_rim),
        mix(tr_rgb[1], rim_rgb[1], w_rim),
        mix(tr_rgb[2], rim_rgb[2], w_rim),
        (tot_cov * base_alpha).clamp(0.0, 1.0),
    ]
}

fn evaluate_dust_pixel(px: f32, py: f32, inst: &SdfPrimitiveInstance) -> [f32; 4] {
    let base_alpha = inst.fill_color_start[3].clamp(0.0, 0.80);
    if base_alpha <= 0.003 {
        return [0.0; 4];
    }
    let cx = inst.corner_radii[0];
    let cy = inst.corner_radii[1];
    let rad = inst.corner_radii[2].max(2.0);
    let rot = inst.corner_radii[3];
    let dx = (px - cx) / rad;
    let dy = (py - cy) / rad;
    if dx * dx + dy * dy > 1.22 * 1.22 {
        return [0.0; 4];
    }

    let cr = rot.cos();
    let sr = rot.sin();
    let rx = (cr * dx + sr * dy) / inst.border_color[1].max(0.5);
    let ry = (-sr * dx + cr * dy) / inst.border_color[2].max(0.5);
    let seed = inst.border_color[0];
    let age = inst.fill_color_end[3].clamp(0.0, 1.0);

    // Multi-lobe billowing dust cloud with soft dispersing wisps
    let d0 = v2_len([rx + 0.14, ry + 0.06]) - 0.66;
    let d1 = v2_len([rx - 0.24, ry - 0.10]) - 0.54;
    let d2 = v2_len([rx + 0.05, ry - 0.24]) - 0.50;
    let d3 = v2_len([rx - 0.10, ry + 0.24]) - 0.46;
    let mut d = smin_f(smin_f(d0, d1, 0.28), smin_f(d2, d3, 0.28), 0.26);
    let wisp = 0.10 * (rx * 5.2 + seed).sin() * (ry * 5.7 - seed * 0.7).cos();
    d += wisp * (0.6 + 0.7 * age);

    let feather = 0.44 + 0.28 * age;
    // Fast `x * sqrt(x)` (`x^1.5`) avoids expensive hardware SFU `pow(x, 1.55)`!
    let base_cov = 1.0 - smoothstep(-0.48, feather, d);
    let cov = base_cov * base_cov.sqrt();
    if cov <= 0.003 {
        return [0.0; 4];
    }

    // Soft upper-left sunlit dust crown shading down to earthy base
    let sun_t = (1.0 - smoothstep(-0.55, 0.65, dx * 0.45 + dy * 0.75)).clamp(0.0, 1.0);
    let light_c = [
        inst.fill_color_start[0],
        inst.fill_color_start[1],
        inst.fill_color_start[2],
    ];
    let shade_c = [
        inst.fill_color_end[0],
        inst.fill_color_end[1],
        inst.fill_color_end[2],
    ];
    [
        mix(shade_c[0], light_c[0], sun_t),
        mix(shade_c[1], light_c[1], sun_t),
        mix(shade_c[2], light_c[2], sun_t),
        (cov * base_alpha).clamp(0.0, 1.0),
    ]
}

/// CPU mirror of `evaluate_herd_quad_instance` (`mat == 28u` in `sdf_uber.frag`),
/// returning straight-alpha `[r, g, b, a]`.
pub fn evaluate_herd_instance_pixel(px: f32, py: f32, inst: &SdfPrimitiveInstance) -> [f32; 4] {
    if (inst.shadow_color[3] - HERD_QUAD_MAGIC).abs() > 0.5 {
        return [0.0; 4];
    }
    let sub_kind = inst.shadow_color[2].round() as i32;
    match sub_kind {
        1 => evaluate_track_pixel(px, py, inst),
        2 => evaluate_dust_pixel(px, py, inst),
        _ => evaluate_critter_pixel(px, py, inst),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_all_nineteen_species_and_bears_simulate_and_render_distinct_critters_tracks_and_dust() {
        let rect = [0.0, 0.0, 420.0, 840.0];
        assert_eq!(HerdAnimalKind::ALL.len(), 20);
        // Verify extended track duration: ~24s at 40% slider and >60s at longest setting
        let life_40 = track_lifetime_seconds(0.40);
        assert!(
            (21.0..=27.0).contains(&life_40),
            "40% track fade slider should match previous ~24s max duration (got {})",
            life_40
        );
        assert!(track_lifetime_seconds(0.05) > 60.0);

        for (idx, kind) in HerdAnimalKind::ALL.iter().copied().enumerate() {
            let mut sim = HerdSimulationState::new();
            let params = HerdParams {
                animal: kind,
                speed: 0.60,
                viewer_distance: 0.45,
                dust_amount: 0.85,
                critter_count_scale: 1.10,
                track_fade_speed: 0.35,
                ..Default::default()
            };
            let seed = (idx as u32) + 1;
            let input = [HerdScreenInput {
                flock_seed: seed,
                overlay_rect: rect,
                params,
                active: true,
            }];
            sim.step_screens(0.8, &input, &[seed]);

            let mut quads = Vec::new();
            sim.emit_herd_quads_for_seed(seed, rect, rect, &params, 1.0, 0.0, 0.0, &mut quads);

            let critter_quads: Vec<_> = quads
                .iter()
                .filter(|q| q.shadow_color[2].round() as i32 == 0)
                .collect();
            if kind == HerdAnimalKind::BearsMarmelade {
                let paddingtons = critter_quads
                    .iter()
                    .filter(|q| (q.fill_color_end[3] - 19.0).abs() < 0.1)
                    .count();
                assert_eq!(
                    paddingtons, 1,
                    "Marmelade bear herd must have strictly 1 Paddington-dressed bear"
                );
            }
            let track_quads: Vec<_> = quads
                .iter()
                .filter(|q| q.shadow_color[2].round() as i32 == 1)
                .collect();
            let dust_quads: Vec<_> = quads
                .iter()
                .filter(|q| q.shadow_color[2].round() as i32 == 2)
                .collect();

            assert!(
                !critter_quads.is_empty(),
                "Species {:?} should emit visible critter quads",
                kind
            );
            assert!(
                !track_quads.is_empty(),
                "Species {:?} should stamp ground track quads",
                kind
            );
            assert!(
                !dust_quads.is_empty(),
                "Species {:?} should kick up dust quads when dust_amount = 0.85",
                kind
            );

            // Sample around the first critter's center to confirm non-zero lit pixels
            let cq = critter_quads[0];
            let cx = cq.corner_radii[0];
            let cy = cq.corner_radii[1];
            let mut lit_px = 0;
            for oy in -12..=12 {
                for ox in -12..=12 {
                    let c = evaluate_herd_instance_pixel(cx + ox as f32, cy + oy as f32, cq);
                    if c[3] > 0.25 {
                        lit_px += 1;
                    }
                }
            }
            assert!(
                lit_px > 20,
                "Species {:?} critter quad should render a solid 3/4 creature silhouette (got {} px)",
                kind,
                lit_px
            );
        }
    }

    #[test]
    fn test_viewer_distance_scales_critter_size_and_herd_avoids_collisions_on_turns() {
        let rect = [0.0, 0.0, 420.0, 840.0];
        let close_p = HerdParams {
            viewer_distance: 0.10,
            ..Default::default()
        };
        let far_p = HerdParams {
            viewer_distance: 1.00,
            ..Default::default()
        };
        assert!(
            base_critter_scale_px(420.0, 840.0, &close_p)
                > base_critter_scale_px(420.0, 840.0, &far_p) * 3.0,
            "Close low-altitude viewer distance must render >3x larger critters than high-altitude distance"
        );

        // Run 12 seconds of continuous roaming & turning and verify critters keep healthy separation
        let mut screen = ScreenHerdState::new(7, rect[2], rect[3], &HerdParams::default());
        let n = active_critter_count(1.0);
        let ref_s = base_critter_scale_px(rect[2], rect[3], &HerdParams::default());
        let mut overlap_events = 0usize;
        let mut total_pairs = 0usize;
        for _ in 0..240 {
            screen.step(0.05, rect[2], rect[3], &HerdParams::default(), 7);
            for i in 0..n {
                for j in (i + 1)..n {
                    total_pairs += 1;
                    let dx = screen.critters[i].pos[0] - screen.critters[j].pos[0];
                    let dy = screen.critters[i].pos[1] - screen.critters[j].pos[1];
                    let dist = (dx * dx + dy * dy).sqrt();
                    if dist < ref_s * 0.65 {
                        overlap_events += 1;
                    }
                }
            }
        }
        assert!(
            (overlap_events as f32) / (total_pairs.max(1) as f32) < 0.01,
            "Herd critters must turn cohesively without frequent collisions (overlaps={}/{})",
            overlap_events,
            total_pairs
        );
    }

    #[test]
    fn test_herd_periodically_roams_offscreen_and_returns_and_panda_never_flickers() {
        let rect = [0.0, 0.0, 420.0, 780.0];
        let params = HerdParams {
            animal: HerdAnimalKind::Brumbies,
            speed: 0.65,
            viewer_distance: 0.50,
            critter_count_scale: 1.0,
            ..Default::default()
        };
        let mut sim = HerdSimulationState::new();
        let seed = 3;
        let input = [HerdScreenInput {
            flock_seed: seed,
            overlay_rect: rect,
            params,
            active: true,
        }];
        sim.step_screens(0.05, &input, &[seed]);

        let mut saw_initial_onscreen = false;
        let mut saw_offscreen_pause = false;
        let mut saw_return_onscreen = false;

        let mut quads = Vec::new();
        for _ in 0..420 {
            sim.step_screens(0.08, &input, &[seed]);
            quads.clear();
            sim.emit_herd_quads_for_seed(seed, rect, rect, &params, 1.0, 0.0, 0.0, &mut quads);
            let visible_critters = quads
                .iter()
                .filter(|q| q.shadow_color[2].round() as i32 == 0)
                .count();
            if !saw_initial_onscreen {
                if visible_critters >= 5 {
                    saw_initial_onscreen = true;
                }
            } else if !saw_offscreen_pause {
                if visible_critters == 0 {
                    saw_offscreen_pause = true;
                }
            } else if visible_critters >= 5 {
                saw_return_onscreen = true;
                break;
            }
        }
        assert!(
            saw_initial_onscreen && saw_offscreen_pause && saw_return_onscreen,
            "Herd should roam on-screen, briefly run completely off-screen, and return (init={}, off={}, ret={})",
            saw_initial_onscreen,
            saw_offscreen_pause,
            saw_return_onscreen
        );

        // Verify Giant Panda shoulder band never flickers white across full stride phases & headings
        let (pri, acc) = resolve_critter_coat_colors(HerdAnimalKind::BearsPanda, 0.42, 2);
        for h_idx in 0..8 {
            let heading = (h_idx as f32) * (TAU / 8.0);
            let cf = heading.cos();
            let sf = heading.sin();
            for p_idx in 0..16 {
                let phase = (p_idx as f32) * (TAU / 16.0);
                let bounce_z = species_gait_bounce(HerdAnimalKind::BearsPanda, phase);
                let inst = SdfPrimitiveInstance {
                    rect: [100.0, 100.0, 200.0, 200.0],
                    corner_radii: [200.0, 200.0, cf, sf],
                    clip_rect: [0.0, 0.0, 400.0, 400.0],
                    fill_color_start: [pri[0], pri[1], pri[2], 1.0],
                    fill_color_end: [acc[0], acc[1], acc[2], 17.0],
                    border_color: [40.0, phase, 0.25, 0.42],
                    shadow_color: [1.0, bounce_z, HERD_SUBKIND_CRITTER, HERD_QUAD_MAGIC],
                    params: [0.0, 0.0, 1.0, 28.0],
                };
                // Sample 3D shoulder center `(u = 0.14, v = 0.0, w = 0.43)` projected onto screen
                let sx = 200.0 + 40.0 * (cf * 0.14);
                let sy = 200.0 + 40.0 * (sf * 0.14 - 0.62 * (0.43 + bounce_z));
                let px = evaluate_herd_instance_pixel(sx, sy, &inst);
                let luma = 0.299 * px[0] + 0.587 * px[1] + 0.114 * px[2];
                assert!(
                    px[3] > 0.9 && luma < 0.22,
                    "Panda shoulder saddle must stay solid jet-black without white Z-fighting flicker (heading={}, phase={}, rgba={:?})",
                    heading,
                    phase,
                    px
                );
            }
        }
    }

    #[test]
    fn test_very_long_trail_fade_continuously_stamps_fresh_tracks_across_animal_switches_and_evicts_oldest_batch() {
        let mut sim = HerdSimulationState::new();
        let rect = [0.0, 0.0, 412.0, 915.0];
        let mut params = HerdParams {
            animal: HerdAnimalKind::Giraffes,
            speed: 0.72,
            viewer_distance: 0.72,
            dust_amount: 0.50,
            critter_count_scale: 1.55,
            track_fade_speed: 0.05, // Very Long Trails (~65.8s)
            ..Default::default()
        };

        // 1. Run Giraffes for 45 seconds with Very Long Trails: verify >1,500 tracks accumulate,
        // `tracks` stays strictly ordered oldest -> newest, and batch eviction removes oldest tracks only.
        for _ in 0..(45 * 60) {
            let input = [HerdScreenInput {
                flock_seed: 1,
                overlay_rect: rect,
                params,
                active: true,
            }];
            sim.step_screens(1.0 / 60.0, &input, &[1]);
        }
        {
            let st = sim.screens.get(&1).unwrap();
            assert!(
                st.tracks.len() > 1500,
                "Expected >1,500 retained tracks on 65.8s Very Long Trails setting, got {}",
                st.tracks.len()
            );
            for pair in st.tracks.windows(2) {
                assert!(
                    pair[0].age_sec + 1e-4 >= pair[1].age_sec,
                    "Tracks must stay strictly ordered oldest -> newest so batch eviction only drops oldest tracks ({} < {})",
                    pair[0].age_sec,
                    pair[1].age_sec
                );
            }
            let oldest_age = st.tracks.first().unwrap().age_sec;
            assert!(
                oldest_age > 15.0,
                "Expected long-lingering oldest tracks (>15s), got {}s",
                oldest_age
            );
        }

        // 2. Switch live from Giraffes (`track_period = PI * 1.65`) to Red Kangaroos (`track_period = TAU`):
        // verify fresh kangaroo tracks (`animal_code == 20`, `age_sec < 0.5`) appear IMMEDIATELY within 0.8s!
        params.animal = HerdAnimalKind::RedKangaroos;
        for _ in 0..48 {
            let input = [HerdScreenInput {
                flock_seed: 1,
                overlay_rect: rect,
                params,
                active: true,
            }];
            sim.step_screens(1.0 / 60.0, &input, &[1]);
        }
        {
            let st = sim.screens.get(&1).unwrap();
            let fresh_roo_tracks = st
                .tracks
                .iter()
                .filter(|t| t.animal_code == HerdAnimalKind::RedKangaroos as u8 && t.age_sec < 0.85)
                .count();
            assert!(
                fresh_roo_tracks >= 4,
                "Switching to Red Kangaroos after long run must immediately stamp fresh kangaroo tracks where they hop (got {})",
                fresh_roo_tracks
            );
        }

        // 3. Push past `MAX_TRACK_STAMPS` (`2600`) and verify batch eviction drops `TRACK_EVICT_BATCH`
        // oldest tracks while preserving all newest tracks right behind the running animals.
        params.animal = HerdAnimalKind::NzSheep;
        params.speed = 0.95;
        params.critter_count_scale = 1.70;
        let mut saw_batch_eviction = false;
        let mut prev_len = sim.screens.get(&1).unwrap().tracks.len();
        for _ in 0..(25 * 60) {
            let input = [HerdScreenInput {
                flock_seed: 1,
                overlay_rect: rect,
                params,
                active: true,
            }];
            sim.step_screens(1.0 / 60.0, &input, &[1]);
            let st = sim.screens.get(&1).unwrap();
            if st.tracks.len() + 30 < prev_len {
                saw_batch_eviction = true;
                let newest_age = st.tracks.last().unwrap().age_sec;
                assert!(
                    newest_age < 0.05,
                    "Newest track after batch eviction must be brand-new (<0.05s), got {}",
                    newest_age
                );
            }
            prev_len = st.tracks.len();
        }
        assert!(
            saw_batch_eviction,
            "Expected capacity batch eviction of oldest tracks once MAX_TRACK_STAMPS is reached"
        );
    }
}
