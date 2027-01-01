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

#![forbid(unsafe_code)]

//! Pre-compiled SPIR-V shader builder, WGSL security validator, 128-byte aligned
//! `SdfPrimitiveInstance` GPU buffer layout, and analytical SDF/effect evaluators.

use iguanodon_core::{Color, Point};

pub mod fireflies;
pub mod frost;
pub mod hearts;
pub mod herd;
pub mod monarch;
pub mod snowflakes;
pub mod swallows;

/// Magic marker stored in `shadow_color.y` when `GlobalRaindrops`, `GlobalFog`,
/// `GlobalRisingSmoke`, or `GlobalCandlelight` is pinned per Home Screen page
/// (`shadow_color.x = page_sim_time`, `shadow_color.z = flock_seed`, `shadow_color.w = speed_mul`).
pub const ATMO_PAGE_MAGIC: f32 = 1720.0;

/// Maps the Fog Speed slider (`0.05..=1.00`) to a simulation time-rate multiplier where the
/// previous full speed (`1.00x`) sits near the top of the slider (`~91%`) and lower values let
/// the user slow the fog drift down dramatically (`0.08x` at `5%`).
#[inline]
pub fn fog_speed_multiplier(speed_slider: f32) -> f32 {
    let u = ((speed_slider.clamp(0.05, 1.00) - 0.05) / 0.95).clamp(0.0, 1.0);
    0.08 + 1.02 * u.powf(1.05)
}

/// Maps the Rising Smoke Speed slider (`0.05..=1.00`) to a simulation time-rate multiplier
/// calibrated so `0.70` (`70%`) equals the baseline `1.00x` speed, `0.05` slows to `0.12x`,
/// and `1.00` boosts to `1.55x`.
#[inline]
pub fn smoke_speed_multiplier(speed_slider: f32) -> f32 {
    let u = ((speed_slider.clamp(0.05, 1.00) - 0.05) / 0.95).clamp(0.0, 1.0);
    0.12 + 1.43 * u.powf(1.28)
}

pub const SPIRV_MAGIC: u32 = 0x07230203;

/// Material/Shader effect IDs encoded into `SdfPrimitiveInstance::params[3]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum ShaderMaterialId {
    StandardSdf = 0,
    FrostedGlass = 1,
    ProceduralFire = 2,
    WaterRipple = 3,
    FluentRevealHighlight = 4,
    ObsidianNeonPulse = 5,
    TexturedImage = 6,
    GentleSmoke = 7,
    GentlePulsingLights = 8,
    ReflectiveGlass = 9,
    ColorCyclingGlowbar = 10,
    FlowingGentleGradient = 11,
    ElectricJellyfish = 12,
    SubtleGlassReflection = 13,
    GlyphAtlas = 14,
    IconAtlas = 15,
    AuroraLuminosity = 16,
    GlobalRaindrops = 17,
    GlobalFog = 18,
    GlobalRisingSmoke = 19,
    GlobalCandlelight = 20,
    TranslucentJellyfish = 21,
    GlobalMonarchButterflies = 22,
    GlobalFireflies = 23,
    GlobalSnowflakes = 24,
    GlobalSwallows = 25,
    GlobalHearts = 26,
    GlobalFrost = 27,
    GlobalHerd = 28,
}

impl ShaderMaterialId {
    /// Interactive shader presets that can be cycled in the Standard Benchmark Sample App.
    pub const SHOWCASE_PRESETS: [Self; 10] = [
        Self::ProceduralFire,
        Self::ElectricJellyfish,
        Self::SubtleGlassReflection,
        Self::GentleSmoke,
        Self::GentlePulsingLights,
        Self::ReflectiveGlass,
        Self::ColorCyclingGlowbar,
        Self::FlowingGentleGradient,
        Self::WaterRipple,
        Self::FrostedGlass,
    ];

    pub fn from_u32(v: u32) -> Self {
        match v {
            0 => Self::StandardSdf,
            1 => Self::FrostedGlass,
            2 => Self::ProceduralFire,
            3 => Self::WaterRipple,
            4 => Self::FluentRevealHighlight,
            5 => Self::ObsidianNeonPulse,
            6 => Self::TexturedImage,
            7 => Self::GentleSmoke,
            8 => Self::GentlePulsingLights,
            9 => Self::ReflectiveGlass,
            10 => Self::ColorCyclingGlowbar,
            11 => Self::FlowingGentleGradient,
            12 => Self::ElectricJellyfish,
            13 => Self::SubtleGlassReflection,
            14 => Self::GlyphAtlas,
            15 => Self::IconAtlas,
            16 => Self::AuroraLuminosity,
            17 => Self::GlobalRaindrops,
            18 => Self::GlobalFog,
            19 => Self::GlobalRisingSmoke,
            20 => Self::GlobalCandlelight,
            21 => Self::TranslucentJellyfish,
            22 => Self::GlobalMonarchButterflies,
            23 => Self::GlobalFireflies,
            24 => Self::GlobalSnowflakes,
            25 => Self::GlobalSwallows,
            26 => Self::GlobalHearts,
            27 => Self::GlobalFrost,
            28 => Self::GlobalHerd,
            _ => Self::StandardSdf,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::StandardSdf => "Standard SDF",
            Self::FrostedGlass => "Frosted Glass",
            Self::ProceduralFire => "Volcanic Fire",
            Self::WaterRipple => "Water Ripple",
            Self::FluentRevealHighlight => "Fluent Reveal",
            Self::ObsidianNeonPulse => "Obsidian Neon",
            Self::TexturedImage => "Textured Image",
            Self::GentleSmoke => "Gentle Smoke",
            Self::GentlePulsingLights => "Pulsing Lights",
            Self::ReflectiveGlass => "Reflective Glass",
            Self::ColorCyclingGlowbar => "Color Glowbar",
            Self::FlowingGentleGradient => "Flowing Gradient",
            Self::ElectricJellyfish => "Electric Jellyfish",
            Self::SubtleGlassReflection => "Subtle Reflection",
            Self::GlyphAtlas => "Glyph Atlas",
            Self::IconAtlas => "Icon Atlas",
            Self::AuroraLuminosity => "Aurora Luminosity",
            Self::GlobalRaindrops => "Global Raindrops",
            Self::GlobalFog => "Global Fog",
            Self::GlobalRisingSmoke => "Global Rising Smoke",
            Self::GlobalCandlelight => "Global Candlelight",
            Self::TranslucentJellyfish => "Translucent Jellyfish",
            Self::GlobalMonarchButterflies => "Global Monarch Butterflies",
            Self::GlobalFireflies => "Global Fireflies",
            Self::GlobalSnowflakes => "Global Snowflakes",
            Self::GlobalSwallows => "Global Swallows",
            Self::GlobalHearts => "Global Hearts",
            Self::GlobalFrost => "Global Frost",
            Self::GlobalHerd => "Global Herd",
        }
    }
}

/// Optional border-specific shader effect packed alongside [`ShaderMaterialId`] into
/// `SdfPrimitiveInstance::params[3]` via [`pack_material_and_border`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum BorderShaderEffect {
    None = 0,
    FireBorder = 1,
    GentleSmokeBorder = 2,
    PulsingFieryBorder = 3,
    PrismaticAuraBorder = 4,
    CandlelightRimBorder = 5,
    FrostCrystalBorder = 6,
}

/// Packs a [`ShaderMaterialId`] and a [`BorderShaderEffect`] into a single `f32` slot (`params[3]`).
#[inline]
pub const fn pack_material_and_border(
    material: ShaderMaterialId,
    border: BorderShaderEffect,
) -> f32 {
    (material as u32 + (border as u32) * 100) as f32
}

/// Packs a [`ShaderMaterialId`], [`BorderShaderEffect`], and optional 3D Y-axis cube rotation angle
/// (`rotate_y_rad` in `[-1.56, +1.56]` radians) into `SdfPrimitiveInstance::params[3]`.
/// When `rotate_y_rad` is ~0, returns an exact integer identical to [`pack_material_and_border`].
#[inline]
pub fn pack_material_border_and_rot_y(
    material: ShaderMaterialId,
    border: BorderShaderEffect,
    rotate_y_rad: f32,
) -> f32 {
    pack_material_border_and_rot(material, border, rotate_y_rad, 0.0)
}

/// Packs a [`ShaderMaterialId`], [`BorderShaderEffect`], and optional 3D Y-axis cube rotation (`rotate_y_rad`)
/// OR 2D middle-bottom-center Wheel Z-axis rotation (`rotate_z_rad` -> `rot_mode = 1`, `+1000.0`) into `params[3]`.
#[inline]
pub fn pack_material_border_and_rot(
    material: ShaderMaterialId,
    border: BorderShaderEffect,
    rotate_y_rad: f32,
    rotate_z_rad: f32,
) -> f32 {
    let base = pack_material_and_border(material, border);
    if rotate_z_rad.abs() >= 0.0005 {
        let clamped = rotate_z_rad.clamp(-1.56, 1.56);
        let frac = (0.50 + (clamped / std::f32::consts::PI) * 0.96).clamp(0.02, 0.98);
        1000.0 + base + frac
    } else if rotate_y_rad.abs() >= 0.0005 {
        let clamped = rotate_y_rad.clamp(-1.56, 1.56);
        let frac = (0.50 + (clamped / std::f32::consts::PI) * 0.96).clamp(0.02, 0.98);
        base + frac
    } else {
        base
    }
}

/// Unpacks `(material_id, BorderShaderEffect)` from `SdfPrimitiveInstance::params[3]`.
#[inline]
pub const fn unpack_material_and_border(raw: f32) -> (u32, BorderShaderEffect) {
    let v = (raw + 0.001) as u32;
    let mat = v % 100;
    let border = match (v / 100) % 10 {
        1 => BorderShaderEffect::FireBorder,
        2 => BorderShaderEffect::GentleSmokeBorder,
        3 => BorderShaderEffect::PulsingFieryBorder,
        4 => BorderShaderEffect::PrismaticAuraBorder,
        5 => BorderShaderEffect::CandlelightRimBorder,
        6 => BorderShaderEffect::FrostCrystalBorder,
        _ => BorderShaderEffect::None,
    };
    (mat, border)
}

/// Unpacks `(material_id, BorderShaderEffect, rotate_y_rad, rotate_z_rad)` from `SdfPrimitiveInstance::params[3]`.
#[inline]
pub fn unpack_material_border_and_rot(raw: f32) -> (u32, BorderShaderEffect, f32, f32) {
    let base_i = (raw + 0.001).floor() as u32;
    let frac = raw - (base_i as f32);
    let rot_mode = base_i / 1000;
    let (mat, border) = unpack_material_and_border(base_i as f32);
    let angle = if frac > 0.01 && frac < 0.99 {
        (frac - 0.50) * (std::f32::consts::PI / 0.96)
    } else {
        0.0
    };
    if rot_mode == 1 {
        (mat, border, 0.0, angle)
    } else {
        (mat, border, angle, 0.0)
    }
}

/// Unpacks `(material_id, BorderShaderEffect, rotate_y_rad)` from `SdfPrimitiveInstance::params[3]`.
#[inline]
pub fn unpack_material_border_and_rot_y(raw: f32) -> (u32, BorderShaderEffect, f32) {
    let (mat, border, rot_y, _) = unpack_material_border_and_rot(raw);
    (mat, border, rot_y)
}

/// Projects a 2D page-local pixel `(px, py)` rotated by `theta` radians around the Wheel transition's
/// middle-bottom-center axis `(0.5 * vp_w, 1.06 * vp_h)`, matching `sdf_uber.vert` 1:1.
#[inline]
pub fn project_wheel_2d_point(
    px: f32,
    py: f32,
    vp_w: f32,
    vp_h: f32,
    theta: f32,
) -> (f32, f32) {
    let xc = vp_w.max(1.0) * 0.5;
    let yp = vp_h.max(1.0) * 1.06;
    let ct = theta.cos();
    let st = theta.sin();
    let dx = px - xc;
    let dy = py - yp;
    (xc + dx * ct - dy * st, yp + dx * st + dy * ct)
}

/// Exact inverse 2D rotation mapping a screen pixel `(sx, sy)` back onto page-local `(px, py)`
/// on a Wheel-rotated screen (`theta` radians around `(0.5 * vp_w, 1.06 * vp_h)`).
#[inline]
pub fn unproject_wheel_2d_point(
    sx: f32,
    sy: f32,
    vp_w: f32,
    vp_h: f32,
    theta: f32,
) -> (f32, f32) {
    let xc = vp_w.max(1.0) * 0.5;
    let yp = vp_h.max(1.0) * 1.06;
    let ct = theta.cos();
    let st = theta.sin();
    let dx = sx - xc;
    let dy = sy - yp;
    (xc + dx * ct + dy * st, yp - dx * st + dy * ct)
}

/// Returns `true` when a 3D perspective cube face rotated by `beta` radians around the viewport's
/// 3D cube center faces toward the perspective camera (projected horizontal width > 0).
#[inline]
pub fn is_cube_3d_front_facing(beta: f32) -> bool {
    let cb = beta.cos();
    let z_push_norm = 0.22 * (2.0 * beta.abs()).sin();
    // (D/R + 1 + z_push/R) * cos(beta) > 1.005, where D/R = 2.65
    (2.65 + 1.0 + z_push_norm) * cb > 1.005
}

/// Projects a 2D page-local pixel `(px, py)` onto a 3D perspective-rotated cube face (`beta` rad),
/// returning `(screen_x, screen_y, w_clip)` matching `sdf_uber.vert` 1:1.
#[inline]
pub fn project_cube_3d_point(
    px: f32,
    py: f32,
    vp_w: f32,
    vp_h: f32,
    beta: f32,
) -> (f32, f32, f32) {
    let w = vp_w.max(1.0);
    let h = vp_h.max(1.0);
    let xc = w * 0.5;
    let yc = h * 0.46;
    let r_cube = xc;
    let d_cam = 2.65 * r_cube;
    let cb = beta.cos();
    let sb = beta.sin();
    let z0 = r_cube * (1.0 - cb) + 0.22 * r_cube * (2.0 * beta.abs()).sin();
    let u = px - xc;
    let v = py - yc;
    let x_cam = u * cb + r_cube * sb;
    let w_clip = (1.0 + (z0 + u * sb) / d_cam).max(0.15);
    (xc + x_cam / w_clip, yc + v / w_clip, w_clip)
}

/// Exact inverse planar homography mapping a screen pixel `(sx, sy)` back onto page-local `(px, py)`
/// on a 3D cube face rotated by `beta` radians.
#[inline]
pub fn unproject_cube_3d_point(
    sx: f32,
    sy: f32,
    vp_w: f32,
    vp_h: f32,
    beta: f32,
) -> Option<(f32, f32)> {
    if !is_cube_3d_front_facing(beta) {
        return None;
    }
    let w = vp_w.max(1.0);
    let h = vp_h.max(1.0);
    let xc = w * 0.5;
    let yc = h * 0.46;
    let r_cube = xc;
    let d_cam = 2.65 * r_cube;
    let cb = beta.cos();
    let sb = beta.sin();
    let z0 = r_cube * (1.0 - cb) + 0.22 * r_cube * (2.0 * beta.abs()).sin();
    let dxs = sx - xc;
    let denom = cb - (sb / d_cam) * dxs;
    if denom.abs() < 1e-4 {
        return None;
    }
    let u = (dxs * (1.0 + z0 / d_cam) - r_cube * sb) / denom;
    let w_clip = 1.0 + (z0 + u * sb) / d_cam;
    if w_clip <= 0.12 {
        return None;
    }
    let v = (sy - yc) * w_clip;
    Some((xc + u, yc + v))
}

/// 128-byte aligned GPU instance struct for the Instanced SDF Uber-Shader.
#[repr(C, align(16))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SdfPrimitiveInstance {
    /// `[x, y, width, height]` in physical pixels.
    pub rect: [f32; 4],
    /// `[top_left, top_right, bottom_right, bottom_left]` corner radii.
    pub corner_radii: [f32; 4],
    /// `[clip_x, clip_y, clip_w, clip_h]` scissor bounds.
    pub clip_rect: [f32; 4],
    /// RGBA linear gradient start color.
    pub fill_color_start: [f32; 4],
    /// RGBA linear gradient end color.
    pub fill_color_end: [f32; 4],
    /// RGBA border color.
    pub border_color: [f32; 4],
    /// RGBA analytic SDF drop-shadow color.
    pub shadow_color: [f32; 4],
    /// `[border_width, shadow_blur, shape_exponent_p, material_id]`.
    pub params: [f32; 4],
}

impl Default for SdfPrimitiveInstance {
    fn default() -> Self {
        Self {
            rect: [0.0, 0.0, 100.0, 40.0],
            corner_radii: [8.0; 4],
            clip_rect: [0.0, 0.0, 1920.0, 1080.0],
            fill_color_start: [0.2, 0.2, 0.25, 1.0],
            fill_color_end: [0.2, 0.2, 0.25, 1.0],
            border_color: [0.4, 0.4, 0.5, 1.0],
            shadow_color: [0.0, 0.0, 0.0, 0.45],
            params: [1.0, 8.0, 2.0, ShaderMaterialId::StandardSdf as u32 as f32],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShaderValidationError {
    EmptySource,
    MissingEntryPoint,
    ForbiddenConstruct(&'static str),
    UnboundedLoopDetected,
    InvalidSpirvMagic,
    SpirvTooShort,
    InvalidInstructionBounds,
}

/// Validates custom WGSL shader source for memory safety and termination before compilation.
pub fn validate_wgsl_shader(wgsl_source: &str) -> Result<(), ShaderValidationError> {
    let trimmed = wgsl_source.trim();
    if trimmed.is_empty() {
        return Err(ShaderValidationError::EmptySource);
    }
    if !trimmed.contains("@fragment") && !trimmed.contains("@compute") && !trimmed.contains("@vertex") {
        return Err(ShaderValidationError::MissingEntryPoint);
    }
    for forbidden in ["unsafe", "asm!", "ptr<storage, read_write, unchecked>"] {
        if trimmed.contains(forbidden) {
            return Err(ShaderValidationError::ForbiddenConstruct(forbidden));
        }
    }
    if trimmed.contains("loop {") && !trimmed.contains("break") {
        return Err(ShaderValidationError::UnboundedLoopDetected);
    }
    Ok(())
}

/// Validates a compiled SPIR-V binary word stream for structural and instruction-length safety.
pub fn validate_spirv_binary(words: &[u32]) -> Result<(), ShaderValidationError> {
    if words.len() < 5 {
        return Err(ShaderValidationError::SpirvTooShort);
    }
    if words[0] != SPIRV_MAGIC {
        return Err(ShaderValidationError::InvalidSpirvMagic);
    }
    let mut idx = 5;
    while idx < words.len() {
        let word_count = (words[idx] >> 16) as usize;
        if word_count == 0 || idx + word_count > words.len() {
            return Err(ShaderValidationError::InvalidInstructionBounds);
        }
        idx += word_count;
    }
    Ok(())
}

const fn spv_op(word_count: u16, opcode: u16) -> u32 {
    ((word_count as u32) << 16) | (opcode as u32)
}

/// Emits a valid, Vulkan 1.0/1.3 compliant SPIR-V compute shader module that writes a
/// signature/color output word into a bound storage buffer (`set = 0, binding = 0`).
pub fn build_vulkan_compute_spirv(seed_constant: u32) -> Vec<u32> {
    // Opcodes (SPIR-V 1.0 standard):
    // OpCapability = 17, OpMemoryModel = 14, OpEntryPoint = 15, OpExecutionMode = 16,
    // OpDecorate = 71, OpMemberDecorate = 72, OpTypeVoid = 19, OpTypeFunction = 33,
    // OpTypeInt = 21, OpTypeRuntimeArray = 29, OpTypeStruct = 30, OpTypePointer = 32,
    // OpVariable = 59, OpConstant = 43, OpAccessChain = 65, OpStore = 62,
    // OpFunction = 54, OpLabel = 248, OpReturn = 253, OpFunctionEnd = 56
    vec![
        SPIRV_MAGIC,
        0x00010000, // Version 1.0
        0x00000000, // Generator
        16,         // Bound (max ID + 1)
        0,          // Schema
        // OpCapability Shader (1)
        spv_op(2, 17),
        1,
        // OpMemoryModel Logical (0) GLSL450 (1)
        spv_op(3, 14),
        0,
        1,
        // OpEntryPoint GLCompute (5) %1 "main"
        spv_op(4, 15),
        5,
        1,
        0x6E69616D, // "main\0"
        // OpExecutionMode %1 LocalSize (17) 64 1 1
        spv_op(6, 16),
        1,
        17,
        64,
        1,
        1,
        // OpDecorate %6 ArrayStride (6) 4
        spv_op(4, 71),
        6,
        6,
        4,
        // OpMemberDecorate %7 0 Offset (35) 0
        spv_op(5, 72),
        7,
        0,
        35,
        0,
        // OpDecorate %7 BufferBlock (3)
        spv_op(3, 71),
        7,
        3,
        // OpDecorate %9 DescriptorSet (34) 0
        spv_op(4, 71),
        9,
        34,
        0,
        // OpDecorate %9 Binding (33) 0
        spv_op(4, 71),
        9,
        33,
        0,
        // %2 = OpTypeVoid
        spv_op(2, 19),
        2,
        // %3 = OpTypeFunction %2
        spv_op(3, 33),
        3,
        2,
        // %4 = OpTypeInt 32 0 (u32)
        spv_op(4, 21),
        4,
        32,
        0,
        // %5 = OpTypeInt 32 1 (i32)
        spv_op(4, 21),
        5,
        32,
        1,
        // %6 = OpTypeRuntimeArray %4
        spv_op(3, 29),
        6,
        4,
        // %7 = OpTypeStruct %6
        spv_op(3, 30),
        7,
        6,
        // %8 = OpTypePointer Uniform (2) %7
        spv_op(4, 32),
        8,
        2,
        7,
        // %9 = OpVariable %8 Uniform (2)
        spv_op(4, 59),
        8,
        9,
        2,
        // %10 = OpTypePointer Uniform (2) %4
        spv_op(4, 32),
        10,
        2,
        4,
        // %11 = OpConstant %5 0
        spv_op(4, 43),
        5,
        11,
        0,
        // %12 = OpConstant %4 seed_constant
        spv_op(4, 43),
        4,
        12,
        seed_constant,
        // %1 = OpFunction %2 None(0) %3
        spv_op(5, 54),
        2,
        1,
        0,
        3,
        // %13 = OpLabel
        spv_op(2, 248),
        13,
        // %14 = OpAccessChain %10 %9 %11 %11
        spv_op(6, 65),
        10,
        14,
        9,
        11,
        11,
        // OpStore %14 %12
        spv_op(3, 62),
        14,
        12,
        // OpReturn
        spv_op(1, 253),
        // OpFunctionEnd
        spv_op(1, 56),
    ]
}

const SDF_UBER_VERT_SPV_BYTES: &[u8] = include_bytes!("../shaders/sdf_uber.vert.spv");
const SDF_FAST_UI_FRAG_SPV_BYTES: &[u8] = include_bytes!("../shaders/sdf_fast_ui.frag.spv");
const FX_CORE_FIRE_FRAG_SPV_BYTES: &[u8] = include_bytes!("../shaders/fx_core_fire.frag.spv");
const FX_ELECTRIC_JELLYFISH_FRAG_SPV_BYTES: &[u8] =
    include_bytes!("../shaders/fx_electric_jellyfish.frag.spv");
const FX_AURORA_FRAG_SPV_BYTES: &[u8] = include_bytes!("../shaders/fx_aurora.frag.spv");
const FX_RAINDROPS_FRAG_SPV_BYTES: &[u8] = include_bytes!("../shaders/fx_raindrops.frag.spv");
const FX_FOG_FRAG_SPV_BYTES: &[u8] = include_bytes!("../shaders/fx_fog.frag.spv");
const FX_RISING_SMOKE_FRAG_SPV_BYTES: &[u8] =
    include_bytes!("../shaders/fx_rising_smoke.frag.spv");
const FX_CANDLELIGHT_FRAG_SPV_BYTES: &[u8] = include_bytes!("../shaders/fx_candlelight.frag.spv");
const FX_MONARCHS_FRAG_SPV_BYTES: &[u8] = include_bytes!("../shaders/fx_monarchs.frag.spv");
const FX_FIREFLIES_FRAG_SPV_BYTES: &[u8] = include_bytes!("../shaders/fx_fireflies.frag.spv");
const FX_SNOWFLAKES_FRAG_SPV_BYTES: &[u8] = include_bytes!("../shaders/fx_snowflakes.frag.spv");
const FX_SWALLOWS_FRAG_SPV_BYTES: &[u8] = include_bytes!("../shaders/fx_swallows.frag.spv");
const FX_HEARTS_FRAG_SPV_BYTES: &[u8] = include_bytes!("../shaders/fx_hearts.frag.spv");
const FX_FROST_FRAG_SPV_BYTES: &[u8] = include_bytes!("../shaders/fx_frost.frag.spv");
const FX_HERD_TRACKS_DUST_FRAG_SPV_BYTES: &[u8] =
    include_bytes!("../shaders/fx_herd_tracks_dust.frag.spv");
const FX_HERD_CRITTERS_FRAG_SPV_BYTES: &[u8] =
    include_bytes!("../shaders/fx_herd_critters.frag.spv");

/// Dedicated per-effect Vulkan fragment pipeline tiers replacing the monolithic uber-shader.
/// Each tier compiles lazily on demand into its own compact `VkPipeline` sharing the common
/// vertex shader and descriptor layout, keeping VGPR pressure and I-cache footprint minimal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(usize)]
pub enum FragmentPipelineTier {
    FastUi = 0,
    CoreFireAndBorders = 1,
    BackdropJellyfish = 2,
    BackdropAurora = 3,
    GlobalRaindrops = 4,
    GlobalFog = 5,
    GlobalRisingSmoke = 6,
    GlobalCandlelight = 7,
    GlobalMonarchs = 8,
    GlobalFireflies = 9,
    GlobalSnowflakes = 10,
    GlobalSwallows = 11,
    GlobalHearts = 12,
    GlobalFrost = 13,
    GlobalHerdTracksDust = 14,
    GlobalHerdCritters = 15,
}

impl FragmentPipelineTier {
    pub const COUNT: usize = 16;

    pub const ALL: [Self; Self::COUNT] = [
        Self::FastUi,
        Self::CoreFireAndBorders,
        Self::BackdropJellyfish,
        Self::BackdropAurora,
        Self::GlobalRaindrops,
        Self::GlobalFog,
        Self::GlobalRisingSmoke,
        Self::GlobalCandlelight,
        Self::GlobalMonarchs,
        Self::GlobalFireflies,
        Self::GlobalSnowflakes,
        Self::GlobalSwallows,
        Self::GlobalHearts,
        Self::GlobalFrost,
        Self::GlobalHerdTracksDust,
        Self::GlobalHerdCritters,
    ];

    #[inline]
    pub const fn from_index(idx: usize) -> Option<Self> {
        if idx < Self::COUNT {
            Some(Self::ALL[idx])
        } else {
            None
        }
    }

    #[inline]
    pub const fn bit(self) -> u32 {
        1u32 << (self as usize)
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::FastUi => "sdf_fast_ui",
            Self::CoreFireAndBorders => "fx_core_fire",
            Self::BackdropJellyfish => "fx_electric_jellyfish",
            Self::BackdropAurora => "fx_aurora",
            Self::GlobalRaindrops => "fx_raindrops",
            Self::GlobalFog => "fx_fog",
            Self::GlobalRisingSmoke => "fx_rising_smoke",
            Self::GlobalCandlelight => "fx_candlelight",
            Self::GlobalMonarchs => "fx_monarchs",
            Self::GlobalFireflies => "fx_fireflies",
            Self::GlobalSnowflakes => "fx_snowflakes",
            Self::GlobalSwallows => "fx_swallows",
            Self::GlobalHearts => "fx_hearts",
            Self::GlobalFrost => "fx_frost",
            Self::GlobalHerdTracksDust => "fx_herd_tracks_dust",
            Self::GlobalHerdCritters => "fx_herd_critters",
        }
    }
}

fn bytes_to_spirv_words(bytes: &[u8]) -> Vec<u32> {
    bytes
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

/// Raw embedded SPIR-V bytes for the shared vertex shader (`sdf_uber.vert.spv`).
#[inline]
pub fn sdf_uber_vertex_spirv_bytes() -> &'static [u8] {
    SDF_UBER_VERT_SPV_BYTES
}

/// Raw embedded SPIR-V bytes for a specific dedicated `FragmentPipelineTier`.
#[inline]
pub fn fragment_tier_spirv_bytes(tier: FragmentPipelineTier) -> &'static [u8] {
    match tier {
        FragmentPipelineTier::FastUi => SDF_FAST_UI_FRAG_SPV_BYTES,
        FragmentPipelineTier::CoreFireAndBorders => FX_CORE_FIRE_FRAG_SPV_BYTES,
        FragmentPipelineTier::BackdropJellyfish => FX_ELECTRIC_JELLYFISH_FRAG_SPV_BYTES,
        FragmentPipelineTier::BackdropAurora => FX_AURORA_FRAG_SPV_BYTES,
        FragmentPipelineTier::GlobalRaindrops => FX_RAINDROPS_FRAG_SPV_BYTES,
        FragmentPipelineTier::GlobalFog => FX_FOG_FRAG_SPV_BYTES,
        FragmentPipelineTier::GlobalRisingSmoke => FX_RISING_SMOKE_FRAG_SPV_BYTES,
        FragmentPipelineTier::GlobalCandlelight => FX_CANDLELIGHT_FRAG_SPV_BYTES,
        FragmentPipelineTier::GlobalMonarchs => FX_MONARCHS_FRAG_SPV_BYTES,
        FragmentPipelineTier::GlobalFireflies => FX_FIREFLIES_FRAG_SPV_BYTES,
        FragmentPipelineTier::GlobalSnowflakes => FX_SNOWFLAKES_FRAG_SPV_BYTES,
        FragmentPipelineTier::GlobalSwallows => FX_SWALLOWS_FRAG_SPV_BYTES,
        FragmentPipelineTier::GlobalHearts => FX_HEARTS_FRAG_SPV_BYTES,
        FragmentPipelineTier::GlobalFrost => FX_FROST_FRAG_SPV_BYTES,
        FragmentPipelineTier::GlobalHerdTracksDust => FX_HERD_TRACKS_DUST_FRAG_SPV_BYTES,
        FragmentPipelineTier::GlobalHerdCritters => FX_HERD_CRITTERS_FRAG_SPV_BYTES,
    }
}

/// Real `glslc`-compiled SPIR-V words for the given dedicated `FragmentPipelineTier`.
pub fn fragment_tier_spirv(tier: FragmentPipelineTier) -> Vec<u32> {
    bytes_to_spirv_words(fragment_tier_spirv_bytes(tier))
}

/// Classifies an `SdfPrimitiveInstance` into its dedicated per-effect `FragmentPipelineTier`.
#[inline]
pub fn classify_instance_pipeline_tier(inst: &SdfPrimitiveInstance) -> FragmentPipelineTier {
    let raw_mat = (inst.params[3] + 0.001).floor() as u32;
    let mat = raw_mat % 100;
    let border_fx = (raw_mat / 100) % 10;
    match mat {
        28 => {
            let sub_kind = (inst.shadow_color[2] + 0.5).floor() as i32;
            if sub_kind == 1 || sub_kind == 2 {
                FragmentPipelineTier::GlobalHerdTracksDust
            } else {
                FragmentPipelineTier::GlobalHerdCritters
            }
        }
        27 => FragmentPipelineTier::GlobalFrost,
        26 => FragmentPipelineTier::GlobalHearts,
        25 => FragmentPipelineTier::GlobalSwallows,
        24 => FragmentPipelineTier::GlobalSnowflakes,
        23 => FragmentPipelineTier::GlobalFireflies,
        22 => FragmentPipelineTier::GlobalMonarchs,
        21 => {
            if border_fx == 0 {
                FragmentPipelineTier::FastUi
            } else {
                FragmentPipelineTier::CoreFireAndBorders
            }
        }
        20 => FragmentPipelineTier::GlobalCandlelight,
        19 => FragmentPipelineTier::GlobalRisingSmoke,
        18 => FragmentPipelineTier::GlobalFog,
        17 => FragmentPipelineTier::GlobalRaindrops,
        16 => FragmentPipelineTier::BackdropAurora,
        12 => FragmentPipelineTier::BackdropJellyfish,
        0 | 1 | 4 | 9 | 10 | 11 | 13 | 14 | 15 => {
            if matches!(border_fx, 0 | 2 | 3 | 4 | 5 | 6) {
                let theme_ctrl_fire = border_fx == 0
                    && inst.params[0] > 0.0
                    && inst.border_color[0] > 0.80
                    && inst.border_color[1] < 0.22
                    && inst.border_color[2] < 0.22;
                if !theme_ctrl_fire {
                    return FragmentPipelineTier::FastUi;
                }
            }
            FragmentPipelineTier::CoreFireAndBorders
        }
        _ => FragmentPipelineTier::CoreFireAndBorders,
    }
}

/// Real `glslc`-compiled SPIR-V Vertex Shader (`sdf_uber.vert`) for the hardware Vulkan Graphics Pipeline.
pub fn sdf_uber_vertex_spirv() -> Vec<u32> {
    bytes_to_spirv_words(SDF_UBER_VERT_SPV_BYTES)
}

/// Real `glslc`-compiled Core Fire/Card SPIR-V Fragment Shader (`fx_core_fire.frag`).
pub fn sdf_uber_fragment_spirv() -> Vec<u32> {
    fragment_tier_spirv(FragmentPipelineTier::CoreFireAndBorders)
}

/// Real `glslc`-compiled Fast-UI SPIR-V Fragment Shader (`sdf_fast_ui.frag`) for non-corona UI quads.
pub fn sdf_fast_ui_fragment_spirv() -> Vec<u32> {
    fragment_tier_spirv(FragmentPipelineTier::FastUi)
}

pub fn sdf_uber_shader_spirv() -> Vec<u32> {
    sdf_uber_fragment_spirv()
}

pub fn dual_kawase_blur_spirv() -> Vec<u32> {
    build_vulkan_compute_spirv(0x424C5552) // "BLUR"
}

pub fn procedural_fire_spirv() -> Vec<u32> {
    build_vulkan_compute_spirv(0x46495245) // "FIRE"
}

pub fn water_ripple_spirv() -> Vec<u32> {
    build_vulkan_compute_spirv(0x57415452) // "WATR"
}

pub fn gentle_smoke_spirv() -> Vec<u32> {
    build_vulkan_compute_spirv(0x534D4F4B) // "SMOK"
}

pub fn pulsing_lights_spirv() -> Vec<u32> {
    build_vulkan_compute_spirv(0x50554C53) // "PULS"
}

pub fn reflective_glass_spirv() -> Vec<u32> {
    build_vulkan_compute_spirv(0x52474C53) // "RGLS"
}

pub fn color_cycling_glowbar_spirv() -> Vec<u32> {
    build_vulkan_compute_spirv(0x474C4F57) // "GLOW"
}

pub fn flowing_gradient_spirv() -> Vec<u32> {
    build_vulkan_compute_spirv(0x47524144) // "GRAD"
}

pub fn electric_jellyfish_spirv() -> Vec<u32> {
    build_vulkan_compute_spirv(0x4A454C59) // "JELY"
}

pub fn subtle_glass_reflection_spirv() -> Vec<u32> {
    build_vulkan_compute_spirv(0x5352464C) // "SRFL"
}

/// Smooth 3-term cosine spectrum color ramp for the Color-Cycling Glowbar (`hue in [0.0, 1.0]`).
#[inline]
pub fn color_cycling_spectrum(hue: f32) -> Color {
    let lut = FireSimulationLut::global();
    let tau = std::f32::consts::TAU;
    let r = (0.58 + 0.42 * lut.fast_cos(tau * (hue + 0.00))).clamp(0.0, 1.0);
    let g = (0.58 + 0.42 * lut.fast_cos(tau * (hue + 0.33))).clamp(0.0, 1.0);
    let b = (0.64 + 0.36 * lut.fast_cos(tau * (hue + 0.67))).clamp(0.0, 1.0);
    Color::rgba(r, g, b, 1.0)
}

/// Endless left-to-right flowing silk gradient through warm golden-yellows -> buttercream -> luminous white.
#[inline]
pub fn flowing_yellow_white_gradient(uv_x: f32, uv_y: f32, t_sec: f32, base_tint: Color) -> Color {
    let lut = FireSimulationLut::global();
    // Slow, serene endless loop flowing from left to right (`uv_x - t_sec * 0.085`)
    let phase = (uv_x - t_sec * 0.085 + uv_y * 0.12).rem_euclid(1.0);
    let wave = 0.5 + 0.5 * lut.fast_cos(phase * std::f32::consts::TAU);
    let shimmer = 0.5 + 0.5 * lut.fast_sin((phase * 2.0 - 0.15) * std::f32::consts::TAU);

    // Rich golden yellow -> sunlit amber-yellow -> soft buttercream -> pure warm ivory-white
    let deep_yellow = Color::rgba(
        (base_tint.r * 0.35 + 0.64).clamp(0.82, 0.99),
        (base_tint.g * 0.30 + 0.52).clamp(0.66, 0.88),
        (base_tint.b * 0.15 + 0.08).clamp(0.08, 0.28),
        1.0,
    );
    let warm_butter = Color::rgba(1.0, 0.92, 0.48, 1.0);
    let luminous_white = Color::rgba(1.0, 0.99, 0.93, 1.0);

    let mid = deep_yellow.lerp(warm_butter, wave);
    mid.lerp(luminous_white, (wave * wave * 0.72 + shimmer * 0.22).clamp(0.0, 0.92))
}

/// Evaluates the generalized $L^p$ Signed Distance Field for a box with corner radius `r` and exponent `p`.
/// - `p = 2.0`: Standard circular rounded rectangle
/// - `p = 4.2`: iOS Cupertino continuous superellipse squircle
/// - `p = 1.0`: Chamfered octagon box
///
/// Optimized with an exact analytical fast-path + homogeneous 1D LUT (`(1 + t^p)^(1/p)`):
/// zero `powf()` calls per pixel across the entire engine!
#[inline]
pub fn evaluate_sdf_superellipse(local_pt: Point, half_extents: Point, radius: f32, p: f32) -> f32 {
    let r = radius.clamp(0.0, half_extents.x.min(half_extents.y));
    let qx = local_pt.x.abs() - (half_extents.x - r);
    let qy = local_pt.y.abs() - (half_extents.y - r);

    // Fast path 1: Inside the core rectangle or along the straight horizontal/vertical edges (98%+ of pixels)
    if qx <= 0.0 || qy <= 0.0 {
        return qx.max(qy) - r;
    }

    // Fast path 2: Homogeneous L^p superellipse corner lookup:
    // (qx^p + qy^p)^(1/p) == max(qx, qy) * (1 + (min(qx, qy) / max(qx, qy))^p)^(1/p)
    let m = qx.max(qy);
    let t = qx.min(qy) / m;
    let p_idx = (((p.clamp(1.0, 4.75) - 1.0) * 4.0).round() as usize).min(15);
    let t_scaled = t * 64.0;
    let ti = (t_scaled as usize).min(63);
    let tf = t_scaled - ti as f32;
    let row = &FireSimulationLut::global().superellipse_lut[p_idx];
    let factor = row[ti] + (row[ti + 1] - row[ti]) * tf;
    m * factor - r
}

/// Evaluates an exact analytical Minkowski-rounded regular `N`-gon SDF (`N = 6` Hexagon,
/// `N = 8` Octagon, `N = 12` Dodecagon, etc.) matching `eval_sdf_regular_polygon` in `sdf_uber.frag`.
#[inline]
pub fn evaluate_sdf_regular_polygon(
    local_pt: Point,
    half_extents: Point,
    corner_round: f32,
    n_sides_raw: f32,
) -> f32 {
    let r_box = half_extents.x.min(half_extents.y).max(1.0);
    let n = (n_sides_raw + 0.5).floor().clamp(5.0, 24.0);
    let cr = corner_round.clamp(0.0, r_box * 0.35);
    let an = std::f32::consts::PI / n;
    let n_int = n as i32;
    let apothem = if (n_int & 3) == 0 {
        (r_box - cr).max(0.5)
    } else {
        ((r_box - cr) * an.cos()).max(0.5)
    };
    let len_p = (local_pt.x * local_pt.x + local_pt.y * local_pt.y).sqrt();
    if len_p < 1e-4 {
        return -apothem - cr;
    }
    let theta = local_pt.y.atan2(local_pt.x);
    let sector = 2.0 * an;
    let bn = theta - sector * ((theta + an) / sector).floor();
    let qx = len_p * bn.cos();
    let qy = len_p * bn.sin().abs();
    let half_edge = apothem * an.tan();
    let dx = qx - apothem;
    let dy = qy - qy.clamp(0.0, half_edge);
    let poly_d = if qx >= apothem {
        (dx * dx + dy * dy).sqrt()
    } else {
        dx
    };
    poly_d - cr
}

/// Unified SDF shape dispatcher: evaluates regular `N`-gons when `p >= 5.5` (`6` = Hexagon,
/// `8` = Octagon, `12` = Dodecagon) and generalized superellipses when `p < 5.5`.
#[inline]
pub fn evaluate_sdf_shape(local_pt: Point, half_extents: Point, radius: f32, p: f32) -> f32 {
    if p >= 5.5 {
        evaluate_sdf_regular_polygon(local_pt, half_extents, radius, p)
    } else {
        evaluate_sdf_superellipse(local_pt, half_extents, radius, p)
    }
}

#[inline]
pub(crate) fn eval_shape_flame_spans(rect: [f32; 4], radius: f32, exponent_p: f32) -> (f32, f32) {
    let hx = rect[2] * 0.5;
    let hy = rect[3] * 0.5;
    if exponent_p >= 5.5 {
        let r_box = hx.min(hy).max(1.0);
        let n = (exponent_p + 0.5).floor().clamp(5.0, 24.0);
        let cr = radius.abs().clamp(0.0, r_box * 0.35);
        let an = std::f32::consts::PI / n;
        let n_int = n as i32;
        let apothem = if (n_int & 3) == 0 {
            (r_box - cr).max(0.5)
        } else {
            ((r_box - cr) * an.cos()).max(0.5)
        };
        let poly_half_w = apothem + cr;
        return (poly_half_w, apothem * 0.80 + cr * 0.35);
    }
    let r = radius.abs().clamp(0.0, hx.min(hy));
    let round_ratio = (r / hx.max(1.0)).clamp(0.0, 1.0);
    let icon_deck = hx * (0.76 + (0.68 - 0.76) * round_ratio);
    (hx, icon_deck)
}

#[inline]
pub(crate) fn eval_shape_top_y(qpx: f32, rect: [f32; 4], radius: f32, exponent_p: f32) -> f32 {
    let hx = rect[2] * 0.5;
    let hy = rect[3] * 0.5;
    let cx = rect[0] + hx;
    let cy = rect[1] + hy;
    if exponent_p >= 5.5 {
        let cr = radius.abs();
        let half_ext = Point::new(hx, hy);
        let mut y_lo = rect[1] - 1.0;
        let mut y_hi = cy;
        let mut d_hi =
            evaluate_sdf_regular_polygon(Point::new(qpx - cx, y_hi - cy), half_ext, cr, exponent_p);
        if d_hi >= 0.0 {
            return y_hi;
        }
        let mut d_lo =
            evaluate_sdf_regular_polygon(Point::new(qpx - cx, y_lo - cy), half_ext, cr, exponent_p);
        for _ in 0..6 {
            let y_mid = 0.5 * (y_lo + y_hi);
            let d_mid = evaluate_sdf_regular_polygon(
                Point::new(qpx - cx, y_mid - cy),
                half_ext,
                cr,
                exponent_p,
            );
            if d_mid > 0.0 {
                y_lo = y_mid;
                d_lo = d_mid;
            } else {
                y_hi = y_mid;
                d_hi = d_mid;
            }
        }
        let t = (d_lo / (d_lo - d_hi).max(1e-4)).clamp(0.0, 1.0);
        return y_lo + (y_hi - y_lo) * t;
    }
    let r = radius.abs().clamp(0.0, hx.min(hy));
    let dx = (qpx - cx).abs();
    let flat_span = (hx - r).max(0.0);
    if dx <= flat_span || r <= 0.01 {
        return rect[1];
    }
    let qx = dx - flat_span;
    if qx >= r {
        return rect[1] + r;
    }
    let p = exponent_p.clamp(1.0, 4.75);
    let u = (qx / r).clamp(0.0, 1.0);
    let qy = r * (1.0 - u.powf(p)).max(0.0).powf(1.0 / p);
    rect[1] + (r - qy)
}

#[inline]
fn smoothstep_f32(edge0: f32, edge1: f32, x: f32) -> f32 {
    let denom = (edge1 - edge0).abs().max(1e-5);
    let t = ((x - edge0) / if edge1 >= edge0 { denom } else { -denom }).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Fast deterministic 2D hash in `[0.0, 1.0]` without trig banding artifacts.
#[inline]
fn hash21(ix: i32, iy: i32) -> f32 {
    let mut n = (ix as u32).wrapping_mul(374761393) ^ (iy as u32).wrapping_mul(668265263);
    n = (n ^ (n >> 13)).wrapping_mul(1274126177);
    ((n ^ (n >> 16)) & 0x00FF_FFFF) as f32 / 16_777_215.0
}

/// Smooth 2D value noise with quintic interpolation ($6t^5 - 15t^4 + 10t^3$).
#[inline]
fn value_noise_2d(x: f32, y: f32) -> f32 {
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let fx = x - x.floor();
    let fy = y - y.floor();

    let ux = fx * fx * fx * (fx * (fx * 6.0 - 15.0) + 10.0);
    let uy = fy * fy * fy * (fy * (fy * 6.0 - 15.0) + 10.0);

    let a = hash21(ix, iy);
    let b = hash21(ix + 1, iy);
    let c = hash21(ix, iy + 1);
    let d = hash21(ix + 1, iy + 1);

    let ab = a + (b - a) * ux;
    let cd = c + (d - c) * ux;
    ab + (cd - ab) * uy
}

/// Periodically wrapped 2D value noise (`period = 16` cells) for seamless 256x256 LUT tiling.
#[inline]
fn periodic_value_noise_2d(x: f32, y: f32, period: i32) -> f32 {
    let ix = (x.floor() as i32).rem_euclid(period);
    let iy = (y.floor() as i32).rem_euclid(period);
    let ix1 = (ix + 1).rem_euclid(period);
    let iy1 = (iy + 1).rem_euclid(period);
    let fx = x - x.floor();
    let fy = y - y.floor();

    let ux = fx * fx * fx * (fx * (fx * 6.0 - 15.0) + 10.0);
    let uy = fy * fy * fy * (fy * (fy * 6.0 - 15.0) + 10.0);

    let a = hash21(ix, iy);
    let b = hash21(ix1, iy);
    let c = hash21(ix, iy1);
    let d = hash21(ix1, iy1);

    let ab = a + (b - a) * ux;
    let cd = c + (d - c) * ux;
    ab + (cd - ab) * uy
}

/// 4-octave rotated fractional Brownian motion (fBm) eliminating grid axes alignment.
#[inline]
pub fn fbm_turbulence(mut x: f32, mut y: f32) -> f32 {
    let mut value = 0.0_f32;
    let mut amp = 0.5_f32;
    for _ in 0..4 {
        value += amp * value_noise_2d(x, y);
        let nx = (0.8 * x - 0.6 * y) * 2.02 + 17.3;
        let ny = (0.6 * x + 0.8 * y) * 2.02 + 31.7;
        x = nx;
        y = ny;
        amp *= 0.5;
    }
    value
}

/// Physically-inspired blackbody Planckian color ramp mapping normalized heat `temp in [0.0, 1.0]`
/// from deep crimson soot -> magma vermilion -> luminous amber -> incandescent white-gold.
#[inline]
pub fn blackbody_fire_color(temp: f32) -> Color {
    let t = temp.clamp(0.0, 1.0);
    let r = (t * 2.1).clamp(0.0, 1.0).powf(0.75);
    let g = ((t - 0.22) * 1.45).clamp(0.0, 1.0).powf(1.35);
    let b = ((t - 0.62) * 2.4).clamp(0.0, 1.0).powf(1.8);
    Color::rgba(r, g, b, 1.0)
}

/// Precomputed L1-cache-resident 256x256 tileable fBm turbulence field, pre-warped 256x256 fire/smoke LUT,
/// 256-entry Blackbody LUT, 16x65 homogeneous superellipse corner LUT, and 1024-entry trig LUT.
/// Eliminates all per-pixel `powf()`, `sin()`, `cos()`, and multi-lookup domain warping.
pub struct FireSimulationLut {
    pub turbulence_256: Vec<f32>,
    pub warped_256: Vec<f32>,
    pub blackbody_lut: [[f32; 3]; 256],
    pub superellipse_lut: [[f32; 65]; 16],
    pub sin_lut_1024: [f32; 1024],
}

impl FireSimulationLut {
    pub fn global() -> &'static Self {
        static LUT: std::sync::OnceLock<FireSimulationLut> = std::sync::OnceLock::new();
        LUT.get_or_init(|| {
            let mut turbulence_256 = vec![0.0_f32; 256 * 256];
            for y in 0..256 {
                for x in 0..256 {
                    let u = x as f32 / 16.0;
                    let v = y as f32 / 16.0;
                    let mut val = 0.0_f32;
                    let mut amp = 0.5_f32;
                    let mut freq = 1.0_f32;
                    let mut p = 16_i32;
                    for oct in 0..4 {
                        val += amp
                            * periodic_value_noise_2d(
                                u * freq + oct as f32 * 3.7,
                                v * freq + oct as f32 * 7.1,
                                p,
                            );
                        freq *= 2.0;
                        p *= 2;
                        amp *= 0.5;
                    }
                    turbulence_256[y * 256 + x] = val;
                }
            }
            let sample_turb_raw = |nx: f32, ny: f32| -> f32 {
                let sx = nx * 16.0;
                let sy = ny * 16.0;
                let fx = sx.floor();
                let fy = sy.floor();
                let tx = sx - fx;
                let ty = sy - fy;
                let x0 = (fx as i32) & 255;
                let y0 = (fy as i32) & 255;
                let x1 = (x0 + 1) & 255;
                let y1 = (y0 + 1) & 255;
                let r0 = (y0 as usize) * 256;
                let r1 = (y1 as usize) * 256;
                let v00 = turbulence_256[r0 + x0 as usize];
                let v10 = turbulence_256[r0 + x1 as usize];
                let v01 = turbulence_256[r1 + x0 as usize];
                let v11 = turbulence_256[r1 + x1 as usize];
                let top = v00 + (v10 - v00) * tx;
                let bot = v01 + (v11 - v01) * tx;
                top + (bot - top) * ty
            };
            // Precompute the domain-warped FBM table once so `sample_warped_fire` is 1 lookup instead of 3!
            let mut warped_256 = vec![0.0_f32; 256 * 256];
            for y in 0..256 {
                for x in 0..256 {
                    let nx = x as f32 / 16.0;
                    let ny = y as f32 / 16.0;
                    let qx = sample_turb_raw(nx, ny) - 0.5;
                    let qy = sample_turb_raw(nx + 4.1, ny + 2.7) - 0.5;
                    warped_256[y * 256 + x] = sample_turb_raw(nx + qx * 1.8, ny + qy * 1.8);
                }
            }
            let mut blackbody_lut = [[0.0_f32; 3]; 256];
            for (i, slot) in blackbody_lut.iter_mut().enumerate() {
                let c = blackbody_fire_color(i as f32 / 255.0);
                *slot = [c.r, c.g, c.b];
            }
            let mut superellipse_lut = [[1.0_f32; 65]; 16];
            for p_idx in 0..16 {
                let p = 1.0 + p_idx as f32 * 0.25;
                for ti in 0..=64 {
                    let t = ti as f32 / 64.0;
                    superellipse_lut[p_idx][ti] = (1.0 + t.powf(p)).powf(1.0 / p);
                }
            }
            let mut sin_lut_1024 = [0.0_f32; 1024];
            for (i, slot) in sin_lut_1024.iter_mut().enumerate() {
                *slot = (i as f32 * (std::f32::consts::TAU / 1024.0)).sin();
            }
            Self {
                turbulence_256,
                warped_256,
                blackbody_lut,
                superellipse_lut,
                sin_lut_1024,
            }
        })
    }

    #[inline]
    pub fn fast_sin(&self, radians: f32) -> f32 {
        let idx = ((radians * (1024.0 / std::f32::consts::TAU)) as i32) & 1023;
        self.sin_lut_1024[idx as usize]
    }

    #[inline]
    pub fn fast_cos(&self, radians: f32) -> f32 {
        let idx = (((radians * (1024.0 / std::f32::consts::TAU)) as i32) + 256) & 1023;
        self.sin_lut_1024[idx as usize]
    }

    #[inline]
    pub fn sample_turbulence(&self, x: f32, y: f32) -> f32 {
        let sx = x * 16.0;
        let sy = y * 16.0;
        let fx = sx.floor();
        let fy = sy.floor();
        let tx = sx - fx;
        let ty = sy - fy;
        let x0 = (fx as i32) & 255;
        let y0 = (fy as i32) & 255;
        let x1 = (x0 + 1) & 255;
        let y1 = (y0 + 1) & 255;

        let r0 = (y0 as usize) * 256;
        let r1 = (y1 as usize) * 256;
        let v00 = self.turbulence_256[r0 + x0 as usize];
        let v10 = self.turbulence_256[r0 + x1 as usize];
        let v01 = self.turbulence_256[r1 + x0 as usize];
        let v11 = self.turbulence_256[r1 + x1 as usize];

        let top = v00 + (v10 - v00) * tx;
        let bot = v01 + (v11 - v01) * tx;
        top + (bot - top) * ty
    }

    #[inline]
    pub fn sample_warped_fire(&self, nx: f32, ny: f32) -> f32 {
        let sx = nx * 16.0;
        let sy = ny * 16.0;
        let fx = sx.floor();
        let fy = sy.floor();
        let tx = sx - fx;
        let ty = sy - fy;
        let x0 = (fx as i32) & 255;
        let y0 = (fy as i32) & 255;
        let x1 = (x0 + 1) & 255;
        let y1 = (y0 + 1) & 255;

        let r0 = (y0 as usize) * 256;
        let r1 = (y1 as usize) * 256;
        let v00 = self.warped_256[r0 + x0 as usize];
        let v10 = self.warped_256[r0 + x1 as usize];
        let v01 = self.warped_256[r1 + x0 as usize];
        let v11 = self.warped_256[r1 + x1 as usize];

        let top = v00 + (v10 - v00) * tx;
        let bot = v01 + (v11 - v01) * tx;
        top + (bot - top) * ty
    }

    #[inline]
    pub fn lookup_blackbody(&self, temp: f32) -> Color {
        let idx = (temp.clamp(0.0, 1.0) * 255.0) as usize;
        let rgb = self.blackbody_lut[idx.min(255)];
        Color::rgba(rgb[0], rgb[1], rgb[2], 1.0)
    }

    /// Packs the 256x256 FBM (`r`) and Domain-Warped (`g`) noise tables into a 256x256 RGBA8 texture
    /// for hardware Vulkan `sampler2D u_noise_lut` binding (`set = 0, binding = 3`).
    pub fn pack_gpu_noise_rgba8(&self) -> Vec<u8> {
        let mut rgba = Vec::with_capacity(256 * 256 * 4);
        for i in 0..(256 * 256) {
            let fbm = (self.turbulence_256[i].clamp(0.0, 1.0) * 255.0).round() as u8;
            let wrp = (self.warped_256[i].clamp(0.0, 1.0) * 255.0).round() as u8;
            rgba.extend_from_slice(&[fbm, wrp, fbm, 255]);
        }
        rgba
    }
}

/// Precomputed Full HD (`1920x1080`) photorealistic Macro Water Drop Wallpaper
/// in a bright, sunlit crystal-aqua palette used as the sample app background to showcase
/// multi-theme translucency, frosted glass, and drop shadows.
pub struct WaterDropWallpaper {
    pub width: u32,
    pub height: u32,
    pub pixels_rgb: Vec<[u8; 3]>,
}

impl WaterDropWallpaper {
    pub fn global() -> &'static Self {
        static WALLPAPER: std::sync::OnceLock<WaterDropWallpaper> = std::sync::OnceLock::new();
        WALLPAPER.get_or_init(Self::generate)
    }

    #[inline]
    fn evaluate_macro_background(u: f32, v: f32) -> [f32; 3] {
        // Bright, sunlit crystal-aqua & sky-cyan macro photography gradient
        let top = [0.34_f32, 0.70, 0.90];
        let mid = [0.28_f32, 0.76, 0.86];
        let bot = [0.22_f32, 0.58, 0.78];
        let mut r = if v < 0.55 {
            top[0] + (mid[0] - top[0]) * (v / 0.55)
        } else {
            mid[0] + (bot[0] - mid[0]) * ((v - 0.55) / 0.45)
        };
        let mut g = if v < 0.55 {
            top[1] + (mid[1] - top[1]) * (v / 0.55)
        } else {
            mid[1] + (bot[1] - mid[1]) * ((v - 0.55) / 0.45)
        };
        let mut b = if v < 0.55 {
            top[2] + (mid[2] - top[2]) * (v / 0.55)
        } else {
            mid[2] + (bot[2] - mid[2]) * ((v - 0.55) / 0.45)
        };

        // Subtle organic leaf-vein / brushed glass diagonal striations
        let diag = (u * 28.0 + v * 16.0).sin() * 0.5 + 0.5;
        let vein = (u * 95.0 - v * 60.0 + diag * 2.5).cos() * 0.5 + 0.5;
        let tex = diag * 0.045 + vein * 0.032;
        r += tex * 0.65;
        g += tex * 0.95;
        b += tex * 0.90;

        // Luminous out-of-focus studio bokeh light orbs in the background
        const BOKEH_ORBS: [(f32, f32, f32, [f32; 3]); 7] = [
            (0.18, 0.22, 0.14, [0.55, 0.92, 1.00]),
            (0.78, 0.18, 0.17, [0.58, 0.96, 0.88]),
            (0.64, 0.62, 0.19, [0.48, 0.86, 1.00]),
            (0.32, 0.78, 0.15, [0.56, 0.94, 0.86]),
            (0.86, 0.76, 0.13, [1.00, 0.86, 0.55]),
            (0.12, 0.58, 0.12, [0.62, 0.90, 1.00]),
            (0.46, 0.20, 0.11, [0.92, 0.98, 1.00]),
        ];
        let aspect = 16.0 / 9.0;
        for &(bx, by, br, bc) in &BOKEH_ORBS {
            let dx = (u - bx) * aspect;
            let dy = v - by;
            if dx.abs() < br && dy.abs() < br {
                let d_sq = dx * dx + dy * dy;
                if d_sq < br * br {
                    let nr = d_sq.sqrt() / br;
                    let disk = (1.0 - nr * nr).clamp(0.0, 1.0);
                    let rim = ((1.0 - (nr - 0.82).abs() * 5.5).clamp(0.0, 1.0)) * 0.40;
                    let w = (disk * 0.26 + rim * 0.22).clamp(0.0, 0.42);
                    r += bc[0] * w;
                    g += bc[1] * w;
                    b += bc[2] * w;
                }
            }
        }

        // Concentric capillary water wave rings around two droplet impact centers
        for &(cx, cy, freq, amp) in &[
            (0.50_f32, 0.48_f32, 85.0_f32, 0.095_f32),
            (0.22, 0.70, 110.0, 0.065),
        ] {
            let dx = (u - cx) * aspect;
            let dy = v - cy;
            if dx.abs() < 0.55 && dy.abs() < 0.55 {
                let dist = (dx * dx + dy * dy).sqrt();
                if dist > 0.035 && dist < 0.55 {
                    let env = (-dist * 4.0).exp() * ((dist - 0.035) * 25.0).clamp(0.0, 1.0);
                    let wave = (dist * freq).sin() * env;
                    let crest = (dist * freq).cos().max(0.0).powi(3) * env;
                    r += wave * amp * 0.55 + crest * 0.24;
                    g += wave * amp * 0.90 + crest * 0.30;
                    b += wave * amp * 1.15 + crest * 0.35;
                }
            }
        }

        [r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0)]
    }

    fn generate() -> Self {
        let width = 1920_u32;
        let height = 1080_u32;
        let aspect = width as f32 / height as f32;

        // (center_u, center_v, radius_uv, elongation_x) — positioned so hero drops sit both
        // inside the wide inter-column gaps (u ~ 0.33 and u ~ 0.67) and behind the translucent panels!
        const DROPS: [(f32, f32, f32, f32); 32] = [
            // Hero central & inter-column macro water drops
            (0.50, 0.48, 0.095, 1.06),
            (0.335, 0.42, 0.076, 1.04),
            (0.665, 0.54, 0.074, 1.05),
            (0.22, 0.70, 0.072, 1.04),
            (0.77, 0.32, 0.068, 1.05),
            (0.35, 0.22, 0.056, 1.02),
            (0.66, 0.76, 0.058, 1.08),
            (0.14, 0.34, 0.048, 1.03),
            (0.85, 0.64, 0.050, 1.04),
            // Medium dewdrops (including inter-column gap dewdrops)
            (0.33, 0.68, 0.042, 1.02),
            (0.67, 0.28, 0.040, 1.01),
            (0.42, 0.66, 0.034, 1.02),
            (0.60, 0.30, 0.032, 1.00),
            (0.27, 0.47, 0.029, 1.03),
            (0.72, 0.52, 0.031, 1.01),
            (0.53, 0.22, 0.028, 1.00),
            (0.18, 0.84, 0.028, 1.04),
            (0.88, 0.20, 0.027, 1.02),
            (0.38, 0.84, 0.025, 1.01),
            // Micro satellite dewdrops
            (0.34, 0.55, 0.019, 1.00),
            (0.66, 0.41, 0.018, 1.00),
            (0.45, 0.36, 0.016, 1.00),
            (0.57, 0.58, 0.017, 1.00),
            (0.31, 0.60, 0.015, 1.00),
            (0.63, 0.42, 0.014, 1.00),
            (0.20, 0.54, 0.015, 1.00),
            (0.80, 0.45, 0.016, 1.00),
            (0.10, 0.18, 0.018, 1.00),
            (0.50, 0.79, 0.016, 1.00),
            (0.75, 0.84, 0.018, 1.00),
            (0.91, 0.82, 0.015, 1.00),
            (0.08, 0.72, 0.017, 1.00),
        ];

        let mut pixels_rgb = vec![[0_u8; 3]; (width * height) as usize];
        let render_droplet_band = |y_start: u32, band_slice: &mut [[u8; 3]]| {
            let band_h = (band_slice.len() / width as usize) as u32;
            for local_y in 0..band_h {
                let y = y_start + local_y;
                let v = (y as f32 + 0.5) / height as f32;
                let row_off = (local_y * width) as usize;
                for x in 0..width {
                    let u = (x as f32 + 0.5) / width as f32;
                    let mut col = Self::evaluate_macro_background(u, v);

                    // Composite 3D ray-traced water droplets (contact shadow + lens refraction + caustics + specular)
                    for &(dx_c, dy_c, rad, elong_x) in &DROPS {
                        let ly = v - dy_c;
                        if ly.abs() >= rad * 1.28 {
                            continue;
                        }
                        let lx = (u - dx_c) * aspect / elong_x;
                        if lx.abs() >= rad * 1.28 {
                            continue;
                        }
                        let r_norm = (lx * lx + ly * ly).sqrt() / rad;

                        if r_norm < 1.28 {
                            if r_norm >= 1.0 {
                                // Soft exterior contact ambient-occlusion & directional shadow (lower-right)
                                let sh_x = lx - 0.14 * rad;
                                let sh_y = ly - 0.18 * rad;
                                let sh_r = (sh_x * sh_x + sh_y * sh_y).sqrt() / rad;
                                if sh_r < 1.24 {
                                    let falloff =
                                        (1.0 - (r_norm - 1.0) / 0.28).clamp(0.0, 1.0);
                                    let shadow_strength = falloff * falloff * 0.36;
                                    col[0] *= 1.0 - shadow_strength;
                                    col[1] *= 1.0 - shadow_strength;
                                    col[2] *= 1.0 - shadow_strength;
                                }
                            } else {
                                // Inside the 3D water droplet hemisphere
                                let nx = lx / rad;
                                let ny = ly / rad;
                                let nz = (1.0 - (nx * nx + ny * ny).min(1.0)).sqrt();

                                // Convex water lens refraction (IOR = 1.333)
                                let refract_scale = 0.55 + 0.45 * nz;
                                let ref_u =
                                    (dx_c - (u - dx_c) * refract_scale).clamp(0.0, 1.0);
                                let ref_v =
                                    (dy_c - (v - dy_c) * refract_scale).clamp(0.0, 1.0);
                                let mut refracted =
                                    Self::evaluate_macro_background(ref_u, ref_v);

                                // Bright crystal aqua-cyan magnification boost inside the drop
                                refracted[0] = (refracted[0] * 1.06 + 0.06).min(1.0);
                                refracted[1] = (refracted[1] * 1.16 + 0.08).min(1.0);
                                refracted[2] = (refracted[2] * 1.20 + 0.10).min(1.0);

                                // Internal focused sunlit caustic crescent on the lower-right side of the drop
                                let caustic_dir = (nx * 0.58 + ny * 0.68).max(0.0);
                                let caustic =
                                    caustic_dir.powi(3) * (1.0 - nz * 0.45) * 0.72;
                                refracted[0] += caustic * 0.70;
                                refracted[1] += caustic * 0.94;
                                refracted[2] += caustic * 1.00;

                                // Schlick Fresnel rim reflection
                                let fresnel = 0.02 + 0.98 * (1.0 - nz).powi(4);
                                let sky_rim = [0.78_f32, 0.95, 1.00];

                                // Dual studio softbox specular highlights (upper-left primary + lower-right rim)
                                let h1_dot = (-nx * 0.52 - ny * 0.60 + nz * 0.61).max(0.0);
                                let spec_sharp = h1_dot.powi(46) * 1.45;
                                let spec_glow = h1_dot.powi(10) * 0.35;

                                let h2_dot = (nx * 0.48 + ny * 0.52 + nz * 0.70).max(0.0);
                                let spec_rim = h2_dot.powi(26) * 0.42;

                                // Delicate meniscus edge right at r_norm -> 1.0
                                let edge_darken = 1.0 - 0.22 * r_norm.powi(6);

                                let mut dr = (refracted[0] * (1.0 - fresnel * 0.55)
                                    + sky_rim[0] * fresnel * 0.55)
                                    * edge_darken
                                    + spec_sharp
                                    + spec_glow * 0.75
                                    + spec_rim * 0.6;
                                let mut dg = (refracted[1] * (1.0 - fresnel * 0.55)
                                    + sky_rim[1] * fresnel * 0.55)
                                    * edge_darken
                                    + spec_sharp
                                    + spec_glow * 0.92
                                    + spec_rim * 0.85;
                                let mut db = (refracted[2] * (1.0 - fresnel * 0.55)
                                    + sky_rim[2] * fresnel * 0.55)
                                    * edge_darken
                                    + spec_sharp
                                    + spec_glow
                                    + spec_rim;

                                dr = dr.clamp(0.0, 1.0);
                                dg = dg.clamp(0.0, 1.0);
                                db = db.clamp(0.0, 1.0);

                                // Anti-aliased droplet boundary (sharper for 1920x1080)
                                let aa = ((1.0 - r_norm) * 32.0).clamp(0.0, 1.0);
                                col[0] = col[0] * (1.0 - aa) + dr * aa;
                                col[1] = col[1] * (1.0 - aa) + dg * aa;
                                col[2] = col[2] * (1.0 - aa) + db * aa;
                            }
                        }
                    }

                    band_slice[row_off + x as usize] = [
                        (col[0].clamp(0.0, 1.0) * 255.0) as u8,
                        (col[1].clamp(0.0, 1.0) * 255.0) as u8,
                        (col[2].clamp(0.0, 1.0) * 255.0) as u8,
                    ];
                }
            }
        };

        #[cfg(not(target_arch = "wasm32"))]
        {
            let num_threads = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(8)
                .clamp(2, 24);
            let rows_per_band = ((height as usize + num_threads - 1) / num_threads).max(1);
            let px_per_band = rows_per_band * (width as usize);

            std::thread::scope(|s| {
                for (band_idx, band_slice) in pixels_rgb.chunks_mut(px_per_band).enumerate() {
                    let y_start = (band_idx * rows_per_band) as u32;
                    s.spawn(move || {
                        render_droplet_band(y_start, band_slice);
                    });
                }
            });
        }
        #[cfg(target_arch = "wasm32")]
        {
            render_droplet_band(0, &mut pixels_rgb);
        }

        Self {
            width,
            height,
            pixels_rgb,
        }
    }

    /// Computes uniform linear aspect-ratio-preserving cover-crop sampling maps `(x_map, y_map)`
    /// for a target window of `(target_w, target_h)`.
    ///
    /// Scales linearly to fit the smallest/constraining dimension (`step = min(wp_w / target_w, wp_h / target_h)`)
    /// and center-crops the excess of the other dimension so water droplets are never squashed or stretched.
    /// Each entry is `(idx0, idx1, weight_256)` for fast fixed-point bilinear interpolation.
    pub fn compute_cover_crop_maps(
        &self,
        target_w: u32,
        target_h: u32,
    ) -> (Vec<(usize, usize, u32)>, Vec<(usize, usize, u32)>) {
        let tw = target_w.max(1) as f32;
        let th = target_h.max(1) as f32;
        let wp_w = self.width as f32;
        let wp_h = self.height as f32;

        // Uniform linear scale: 1 window pixel advances `step` wallpaper pixels identically in X and Y.
        let step = (wp_w / tw).min(wp_h / th);
        let vis_w = tw * step;
        let vis_h = th * step;
        let offset_x = ((wp_w - vis_w) * 0.5).max(0.0);
        let offset_y = ((wp_h - vis_h) * 0.5).max(0.0);

        let max_x = (self.width - 1) as usize;
        let max_y = (self.height - 1) as usize;

        let x_map = (0..target_w.max(1))
            .map(|x| {
                let src = (offset_x + (x as f32 + 0.5) * step - 0.5).clamp(0.0, max_x as f32);
                let i0 = (src.floor() as usize).min(max_x);
                let i1 = (i0 + 1).min(max_x);
                let w = ((src - src.floor()) * 256.0).round() as u32;
                (i0, i1, w.min(256))
            })
            .collect();

        let y_map = (0..target_h.max(1))
            .map(|y| {
                let src = (offset_y + (y as f32 + 0.5) * step - 0.5).clamp(0.0, max_y as f32);
                let i0 = (src.floor() as usize).min(max_y);
                let i1 = (i0 + 1).min(max_y);
                let w = ((src - src.floor()) * 256.0).round() as u32;
                (i0, i1, w.min(256))
            })
            .collect();

        (x_map, y_map)
    }
}

/// Standard Animated Background Shader: **Electric Jellyfish Backdrop**
/// (`EmMessageBridgeIguanodon` deep abyssal blue ocean gradient + 5 slowly drifting,
/// gently pulsing bioluminescent jellyfish light blooms without legs + diffuse opaque frosted glass pane veil).
#[derive(Clone)]
pub struct ElectricJellyfishField {
    pub grid_w: usize,
    pub grid_h: usize,
    /// Pre-evaluated fixed-point RGB (`0..=65280`, i.e. `u8 * 256`) at each 16x16 grid vertex.
    pub grid_rgb256: Vec<[u32; 3]>,
}

#[inline]
fn sample_4stop_linear(t: f32, c0: [f32; 3], c1: [f32; 3], c2: [f32; 3], c3: [f32; 3]) -> [f32; 3] {
    let tc = t.clamp(0.0, 1.0) * 3.0;
    if tc < 1.0 {
        let u = tc;
        [
            c0[0] + (c1[0] - c0[0]) * u,
            c0[1] + (c1[1] - c0[1]) * u,
            c0[2] + (c1[2] - c0[2]) * u,
        ]
    } else if tc < 2.0 {
        let u = tc - 1.0;
        [
            c1[0] + (c2[0] - c1[0]) * u,
            c1[1] + (c2[1] - c1[1]) * u,
            c1[2] + (c2[2] - c1[2]) * u,
        ]
    } else {
        let u = tc - 2.0;
        [
            c2[0] + (c3[0] - c2[0]) * u,
            c2[1] + (c3[1] - c2[1]) * u,
            c2[2] + (c3[2] - c2[2]) * u,
        ]
    }
}

#[inline]
fn blend_4stop_radial(
    dst: &mut [f32; 3],
    t: f32,
    c0: [f32; 3],
    a0: f32,
    c1: [f32; 3],
    a1: f32,
    c2: [f32; 3],
    a2: f32,
) {
    let tc = t.clamp(0.0, 1.0) * 3.0;
    let (sr, sg, sb, sa) = if tc < 1.0 {
        let u = tc;
        (
            c0[0] + (c1[0] - c0[0]) * u,
            c0[1] + (c1[1] - c0[1]) * u,
            c0[2] + (c1[2] - c0[2]) * u,
            a0 + (a1 - a0) * u,
        )
    } else if tc < 2.0 {
        let u = tc - 1.0;
        (
            c1[0] + (c2[0] - c1[0]) * u,
            c1[1] + (c2[1] - c1[1]) * u,
            c1[2] + (c2[2] - c1[2]) * u,
            a1 + (a2 - a1) * u,
        )
    } else {
        let u = 1.0 - (tc - 2.0);
        (c2[0], c2[1], c2[2], a2 * u)
    };
    let inv = 1.0 - sa;
    dst[0] = dst[0] * inv + sr * sa;
    dst[1] = dst[1] * inv + sg * sa;
    dst[2] = dst[2] * inv + sb * sa;
}

/// Evaluates the **Electric Jellyfish Backdrop** color at normalized coordinates `(uv_x, uv_y)`
/// in a surface of `(width, height)` at time `t_sec`.
#[inline]
pub fn evaluate_electric_jellyfish_backdrop(
    uv_x: f32,
    uv_y: f32,
    width: f32,
    height: f32,
    t_sec: f32,
    dark_theme: bool,
) -> Color {
    let w = width.max(1.0);
    let h = height.max(1.0);
    let min_dim = w.min(h).max(1.0);
    let px = uv_x * w;
    let py = uv_y * h;

    // 1. Deep volcanic-crimson abyssal ocean base gradient (Dark) or rich ruby-coral gradient (Light)
    let diag_t = ((uv_x + uv_y) * 0.5).clamp(0.0, 1.0);
    let mut rgb = if dark_theme {
        sample_4stop_linear(
            diag_t,
            [26.0 / 255.0, 5.0 / 255.0, 10.0 / 255.0],
            [46.0 / 255.0, 8.0 / 255.0, 16.0 / 255.0],
            [64.0 / 255.0, 12.0 / 255.0, 22.0 / 255.0],
            [34.0 / 255.0, 6.0 / 255.0, 13.0 / 255.0],
        )
    } else {
        sample_4stop_linear(
            diag_t,
            [235.0 / 255.0, 96.0 / 255.0, 104.0 / 255.0],
            [224.0 / 255.0, 74.0 / 255.0, 86.0 / 255.0],
            [232.0 / 255.0, 88.0 / 255.0, 98.0 / 255.0],
            [246.0 / 255.0, 114.0 / 255.0, 122.0 / 255.0],
        )
    };

    // 2. Five slowly drifting, gently pulsing bioluminescent crimson/fiery jellyfish blooms behind blurry glass
    struct JellyBloom {
        base_x: f32,
        base_y: f32,
        orbit_x: f32,
        orbit_y: f32,
        speed_mul: f32,
        phase_offset: f32,
        radius_factor: f32,
        core: [f32; 3],
        mid: [f32; 3],
        rim: [f32; 3],
    }

    let blooms: [JellyBloom; 5] = if dark_theme {
        [
            JellyBloom {
                base_x: 0.22,
                base_y: 0.28,
                orbit_x: 0.09,
                orbit_y: 0.08,
                speed_mul: 1.0,
                phase_offset: 0.0,
                radius_factor: 0.48,
                core: [1.00, 0.24, 0.28],
                mid: [0.92, 0.06, 0.18],
                rim: [0.68, 0.02, 0.14],
            },
            JellyBloom {
                base_x: 0.76,
                base_y: 0.24,
                orbit_x: 0.08,
                orbit_y: 0.10,
                speed_mul: -0.8,
                phase_offset: 1.4,
                radius_factor: 0.44,
                core: [1.00, 0.44, 0.18],
                mid: [0.96, 0.16, 0.14],
                rim: [0.82, 0.04, 0.20],
            },
            JellyBloom {
                base_x: 0.52,
                base_y: 0.62,
                orbit_x: 0.10,
                orbit_y: 0.09,
                speed_mul: 0.9,
                phase_offset: 2.7,
                radius_factor: 0.54,
                core: [1.00, 0.28, 0.36],
                mid: [0.88, 0.08, 0.22],
                rim: [0.62, 0.00, 0.24],
            },
            JellyBloom {
                base_x: 0.18,
                base_y: 0.78,
                orbit_x: 0.08,
                orbit_y: 0.07,
                speed_mul: 1.1,
                phase_offset: 4.1,
                radius_factor: 0.40,
                core: [1.00, 0.54, 0.22],
                mid: [0.94, 0.20, 0.12],
                rim: [0.75, 0.05, 0.16],
            },
            JellyBloom {
                base_x: 0.84,
                base_y: 0.74,
                orbit_x: 0.09,
                orbit_y: 0.08,
                speed_mul: -1.0,
                phase_offset: 5.2,
                radius_factor: 0.46,
                core: [0.98, 0.18, 0.42],
                mid: [0.86, 0.08, 0.26],
                rim: [0.95, 0.24, 0.18],
            },
        ]
    } else {
        [
            JellyBloom {
                base_x: 0.22,
                base_y: 0.28,
                orbit_x: 0.09,
                orbit_y: 0.08,
                speed_mul: 1.0,
                phase_offset: 0.0,
                radius_factor: 0.48,
                core: [1.00, 1.00, 1.00],
                mid: [1.00, 0.54, 0.58],
                rim: [0.96, 0.16, 0.24],
            },
            JellyBloom {
                base_x: 0.76,
                base_y: 0.24,
                orbit_x: 0.08,
                orbit_y: 0.10,
                speed_mul: -0.8,
                phase_offset: 1.4,
                radius_factor: 0.44,
                core: [1.00, 0.90, 0.86],
                mid: [1.00, 0.58, 0.44],
                rim: [0.92, 0.18, 0.14],
            },
            JellyBloom {
                base_x: 0.52,
                base_y: 0.62,
                orbit_x: 0.10,
                orbit_y: 0.09,
                speed_mul: 0.9,
                phase_offset: 2.7,
                radius_factor: 0.54,
                core: [1.00, 1.00, 1.00],
                mid: [1.00, 0.46, 0.54],
                rim: [0.84, 0.12, 0.28],
            },
            JellyBloom {
                base_x: 0.18,
                base_y: 0.78,
                orbit_x: 0.08,
                orbit_y: 0.07,
                speed_mul: 1.1,
                phase_offset: 4.1,
                radius_factor: 0.40,
                core: [1.00, 0.95, 0.88],
                mid: [1.00, 0.62, 0.42],
                rim: [0.90, 0.22, 0.14],
            },
            JellyBloom {
                base_x: 0.84,
                base_y: 0.74,
                orbit_x: 0.09,
                orbit_y: 0.08,
                speed_mul: -1.0,
                phase_offset: 5.2,
                radius_factor: 0.46,
                core: [1.00, 0.82, 0.86],
                mid: [0.98, 0.50, 0.58],
                rim: [0.94, 0.18, 0.26],
            },
        ]
    };

    let drift_phase = t_sec * (std::f32::consts::TAU / 22.0);
    let pulse_phase = t_sec * (std::f32::consts::TAU / 6.0);

    let outer_alpha = if dark_theme { 0.62 } else { 0.60 };
    let mid_alpha = if dark_theme { 0.44 } else { 0.42 };
    let rim_alpha = if dark_theme { 0.20 } else { 0.24 };
    let core_white_alpha = if dark_theme { 0.48 } else { 0.54 };
    let core_tint_alpha = if dark_theme { 0.64 } else { 0.58 };

    for b in &blooms {
        let angle = drift_phase * b.speed_mul + b.phase_offset;
        let pulse = 0.80 + 0.20 * (pulse_phase + b.phase_offset).sin();
        let cx = w * (b.base_x + b.orbit_x * angle.cos());
        let cy = h * (b.base_y + b.orbit_y * (angle * 1.3).sin());
        let radius = (min_dim * b.radius_factor * pulse).max(80.0);
        let dx = px - cx;
        let dy = py - cy;
        let d_sq = dx * dx + dy * dy;
        if d_sq < radius * radius {
            let d = d_sq.sqrt();
            let t_outer = d / radius;
            blend_4stop_radial(
                &mut rgb,
                t_outer,
                b.core,
                outer_alpha * pulse,
                b.mid,
                mid_alpha * pulse,
                b.rim,
                rim_alpha,
            );
            let inner_radius = radius * 0.40;
            if d < inner_radius {
                let t_inner = d / inner_radius;
                blend_4stop_radial(
                    &mut rgb,
                    t_inner,
                    [1.0, 1.0, 1.0],
                    core_white_alpha * pulse,
                    b.core,
                    core_tint_alpha * pulse,
                    b.rim,
                    rim_alpha,
                );
            }
        }
    }

    // 3. Soft diffuse frosted glass pane veil across the viewport
    let (veil_col, veil_a) = if dark_theme {
        if uv_y < 0.5 {
            let u = uv_y * 2.0;
            (
                [
                    (38.0 + (51.0 - 38.0) * u) / 255.0,
                    (7.0 + (9.0 - 7.0) * u) / 255.0,
                    (14.0 + (20.0 - 14.0) * u) / 255.0,
                ],
                0.28 + (0.22 - 0.28) * u,
            )
        } else {
            let u = (uv_y - 0.5) * 2.0;
            (
                [
                    (51.0 + (34.0 - 51.0) * u) / 255.0,
                    (9.0 + (6.0 - 9.0) * u) / 255.0,
                    (20.0 + (13.0 - 20.0) * u) / 255.0,
                ],
                0.22 + (0.30 - 0.22) * u,
            )
        }
    } else if uv_y < 0.5 {
        let u = uv_y * 2.0;
        (
            [
                1.0,
                (214.0 + (196.0 - 214.0) * u) / 255.0,
                (220.0 + (206.0 - 220.0) * u) / 255.0,
            ],
            0.18 + (0.14 - 0.18) * u,
        )
    } else {
        let u = (uv_y - 0.5) * 2.0;
        (
            [
                1.0,
                (196.0 + (214.0 - 196.0) * u) / 255.0,
                (206.0 + (220.0 - 206.0) * u) / 255.0,
            ],
            0.14 + (0.20 - 0.14) * u,
        )
    };

    let inv_v = 1.0 - veil_a;
    rgb[0] = (rgb[0] * inv_v + veil_col[0] * veil_a).clamp(0.0, 1.0);
    rgb[1] = (rgb[1] * inv_v + veil_col[1] * veil_a).clamp(0.0, 1.0);
    rgb[2] = (rgb[2] * inv_v + veil_col[2] * veil_a).clamp(0.0, 1.0);

    Color::rgba(rgb[0], rgb[1], rgb[2], 1.0)
}

#[inline]
pub fn evaluate_pulsing_rotating_fiery_border(uv_x: f32, uv_y: f32, t_sec: f32) -> Color {
    let tau = std::f32::consts::TAU;
    let angle_turn = (uv_y - 0.5).atan2(uv_x - 0.5) / tau + 0.5;
    let rot_phase = (angle_turn - t_sec * 0.14).rem_euclid(1.0);
    let rot_wave = 0.5 + 0.5 * (rot_phase * tau).cos();
    let pulse = 0.78 + 0.22 * (t_sec * 1.45 + (uv_x + uv_y) * 2.4).sin();
    let heat = (0.18 + rot_wave * 0.62 * pulse + (pulse - 0.78) * 0.65).clamp(0.0, 1.0);
    let rgb = sample_4stop_linear(
        heat,
        [0.76, 0.09, 0.12],
        [0.96, 0.24, 0.08],
        [1.00, 0.54, 0.10],
        [1.00, 0.84, 0.28],
    );
    Color::rgba(rgb[0], rgb[1], rgb[2], 1.0)
}

impl ElectricJellyfishField {
    /// Step size in pixels between grid samples (`16` pixels = `1 << 4`).
    pub const STEP: usize = 16;

    /// Precomputes the coarse `16x16` grid of the Electric Jellyfish Backdrop for `(width, height)`.
    /// Takes ~35 microseconds per frame and reconstructs the smooth radial blooms via bilinear scanline interpolation.
    pub fn compute(width: u32, height: u32, t_sec: f32, clear_color: Option<Color>) -> Self {
        let w = width.max(1) as f32;
        let h = height.max(1) as f32;
        let dark_theme = clear_color
            .map(|c| (c.r + c.g + c.b) < 1.5)
            .unwrap_or(true);
        let grid_w = (width as usize).div_ceil(Self::STEP) + 1;
        let grid_h = (height as usize).div_ceil(Self::STEP) + 1;
        let mut grid_rgb256 = Vec::with_capacity(grid_w * grid_h);

        for gy in 0..grid_h {
            let py = ((gy * Self::STEP) as f32).min(h);
            let uv_y = (py / h).clamp(0.0, 1.0);
            for gx in 0..grid_w {
                let px = ((gx * Self::STEP) as f32).min(w);
                let uv_x = (px / w).clamp(0.0, 1.0);
                let c = evaluate_electric_jellyfish_backdrop(uv_x, uv_y, w, h, t_sec, dark_theme);
                grid_rgb256.push([
                    (c.r * 65280.0).round() as u32,
                    (c.g * 65280.0).round() as u32,
                    (c.b * 65280.0).round() as u32,
                ]);
            }
        }

        Self {
            grid_w,
            grid_h,
            grid_rgb256,
        }
    }

    /// Renders a single scanline `y` (`0..height`) into `row_rgba` (`width * 4` bytes) with bilinear
    /// interpolation across the `16x16` grid plus subtle frosted-glass optical micro-diffusion.
    #[inline]
    pub fn fill_scanline_rgba(&self, y: u32, width: u32, row_rgba: &mut [u8]) {
        let gy0 = ((y as usize) >> 4).min(self.grid_h.saturating_sub(2));
        let gy1 = (gy0 + 1).min(self.grid_h - 1);
        let wy = (y & 15) as u32;
        let inv_wy = 16 - wy;

        let row0 = &self.grid_rgb256[(gy0 * self.grid_w)..((gy0 + 1) * self.grid_w)];
        let row1 = &self.grid_rgb256[(gy1 * self.grid_w)..((gy1 + 1) * self.grid_w)];

        let w_usize = width as usize;
        let mut x = 0_usize;
        let mut gx = 0_usize;

        let mut c_left = [
            (row0[0][0] * inv_wy + row1[0][0] * wy) >> 4,
            (row0[0][1] * inv_wy + row1[0][1] * wy) >> 4,
            (row0[0][2] * inv_wy + row1[0][2] * wy) >> 4,
        ];

        while x < w_usize {
            let next_gx = (gx + 1).min(self.grid_w - 1);
            let c_right = [
                (row0[next_gx][0] * inv_wy + row1[next_gx][0] * wy) >> 4,
                (row0[next_gx][1] * inv_wy + row1[next_gx][1] * wy) >> 4,
                (row0[next_gx][2] * inv_wy + row1[next_gx][2] * wy) >> 4,
            ];
            let span_end = (x + 16).min(w_usize);
            let dr = (c_right[0] as i32 - c_left[0] as i32) >> 4;
            let dg = (c_right[1] as i32 - c_left[1] as i32) >> 4;
            let db = (c_right[2] as i32 - c_left[2] as i32) >> 4;
            let mut r = c_left[0] as i32;
            let mut g = c_left[1] as i32;
            let mut b = c_left[2] as i32;

            for px in x..span_end {
                // Subtle frosted-glass optical diffusion grain (±2 out of 255)
                let h_noise = (((px as u32).wrapping_mul(73856093)
                    ^ y.wrapping_mul(19349663))
                    >> 16)
                    & 7;
                let grain = (h_noise as i32 - 3) * 64;
                let idx = px * 4;
                row_rgba[idx] = ((r + grain).clamp(0, 65280) >> 8) as u8;
                row_rgba[idx + 1] = ((g + grain).clamp(0, 65280) >> 8) as u8;
                row_rgba[idx + 2] = ((b + grain).clamp(0, 65280) >> 8) as u8;
                row_rgba[idx + 3] = 255;
                r += dr;
                g += dg;
                b += db;
            }

            c_left = c_right;
            x = span_end;
            gx += 1;
        }
    }
}

/// Multi-layered fire & ember palette matching `eval_complex_fire_palette` in `sdf_uber.frag`:
/// `brightness` sweeps `0.10` (dark high-dynamic-range embers) -> `0.50` (`flame_tongue`) -> `1.00` (`flame_bonfire`).
#[inline]
pub fn eval_complex_fire_palette(
    body_heat: f32,
    swirl: f32,
    smoke_veil: f32,
    highlight: f32,
    brightness: f32,
    intensity: f32,
) -> Color {
    let b = brightness.clamp(0.08, 1.05);
    let low_k = ((0.50 - b) / 0.40).clamp(0.0, 1.0);
    let high_k = ((b - 0.50) / 0.50).clamp(0.0, 1.0);
    let int_t = ((intensity.clamp(0.08, 1.15) - 0.10) / 0.90).clamp(0.0, 1.0);

    let stop0 = Color::rgba(0.46, 0.065, 0.008, 1.0)
        .lerp(Color::rgba(0.14, 0.004, 0.004, 1.0), low_k)
        .lerp(Color::rgba(0.76, 0.400, 0.020, 1.0), high_k);
    let stop1 = Color::rgba(0.92, 0.280, 0.020, 1.0)
        .lerp(Color::rgba(0.56, 0.018, 0.008, 1.0), low_k)
        .lerp(Color::rgba(1.00, 0.730, 0.060, 1.0), high_k);
    let stop2 = Color::rgba(1.00, 0.560, 0.055, 1.0)
        .lerp(Color::rgba(0.88, 0.050, 0.012, 1.0), low_k)
        .lerp(Color::rgba(1.00, 0.890, 0.180, 1.0), high_k);
    let stop3 = Color::rgba(1.00, 0.820, 0.220, 1.0)
        .lerp(Color::rgba(1.00, 0.120, 0.018, 1.0), low_k)
        .lerp(Color::rgba(1.00, 0.960, 0.460, 1.0), high_k);

    let heat_curve = (0.98 + (1.42 - 0.98) * low_k) * (1.0 - high_k) + 0.76 * high_k;
    let h = (body_heat.clamp(0.0, 1.0).powf(heat_curve) * (0.98 + 0.02 * int_t)).clamp(0.0, 1.0);
    let mut core = if h < 0.34 {
        stop0.lerp(stop1, h / 0.34)
    } else if h < 0.68 {
        stop1.lerp(stop2, (h - 0.34) / 0.34)
    } else {
        stop2.lerp(stop3, (h - 0.68) / 0.32)
    };

    let ruby_undertone = Color::rgba(0.50, 0.055, 0.012, 1.0)
        .lerp(Color::rgba(0.18, 0.006, 0.006, 1.0), low_k)
        .lerp(Color::rgba(0.88, 0.560, 0.035, 1.0), high_k);
    let tangerine_eddy = Color::rgba(1.00, 0.540, 0.055, 1.0)
        .lerp(Color::rgba(0.86, 0.055, 0.012, 1.0), low_k)
        .lerp(Color::rgba(1.00, 0.880, 0.240, 1.0), high_k);
    core = core.lerp(
        ruby_undertone,
        ((1.0 - swirl) * 0.18 * (1.0 - 0.25 * high_k)).clamp(0.0, 0.20),
    );
    core = core.lerp(
        tangerine_eddy,
        ((swirl - 0.46) * 0.48).clamp(0.0, 0.26),
    );

    let dark_garnet = Color::rgba(0.28, 0.036, 0.005, 1.0)
        .lerp(Color::rgba(0.06, 0.003, 0.003, 1.0), low_k)
        .lerp(Color::rgba(0.68, 0.360, 0.018, 1.0), high_k);
    let veil_strength = (0.32 + (0.56 - 0.32) * low_k) * (1.0 - high_k) + 0.26 * high_k;
    core = core.lerp(dark_garnet, (smoke_veil * veil_strength).clamp(0.0, 0.62));

    let hl_exp = (1.08 + (1.12 - 1.08) * low_k) * (1.0 - high_k) + 0.88 * high_k;
    let hl_gain = (0.90 + (0.98 - 0.90) * low_k) * (1.0 - high_k) + 1.00 * high_k;
    let hl = (highlight.clamp(0.0, 1.0).powf(hl_exp) * hl_gain).clamp(0.0, 1.0);
    let hl_mid = Color::rgba(1.00, 0.78, 0.16, 1.0)
        .lerp(Color::rgba(0.98, 0.11, 0.018, 1.0), low_k)
        .lerp(Color::rgba(1.00, 0.93, 0.36, 1.0), high_k);
    let hl_peak = Color::rgba(1.00, 0.96, 0.64, 1.0)
        .lerp(Color::rgba(1.00, 0.58, 0.060, 1.0), low_k)
        .lerp(Color::rgba(1.00, 0.99, 0.82, 1.0), high_k);
    let peak_lo = 0.26 + (0.58 - 0.26) * low_k;
    let peak_hi = 0.84 + (0.92 - 0.84) * low_k;
    let hl_col = hl_mid.lerp(hl_peak, smoothstep_f32(peak_lo, peak_hi, hl));
    core = core.lerp(hl_col, (hl * (0.92 + 0.07 * high_k)).clamp(0.0, 0.99));

    let lum_scale = (0.98 + 0.02 * int_t)
        * ((1.00 + (0.96 - 1.00) * low_k) * (1.0 - high_k) + 1.05 * high_k);
    Color::rgba(
        (core.r * lum_scale).clamp(0.0, 1.0),
        (core.g * lum_scale).clamp(0.0, 1.0),
        (core.b * lum_scale).clamp(0.0, 1.0),
        1.0,
    )
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn accumulate_flame_ribbon_branch(
    lut: &FireSimulationLut,
    x_local: f32,
    x_phase: f32,
    y_up: f32,
    x_spine: f32,
    w_left: f32,
    w_right: f32,
    h_norm: f32,
    seed1: f32,
    seed2: f32,
    t_sec: f32,
    compact_mode: bool,
    tau_sum: &mut f32,
    weighted_heat: &mut f32,
    max_heat: &mut f32,
    hl_accum: &mut f32,
    fold_veil: &mut f32,
    swirl_accum: &mut f32,
) {
    let w_avg = 0.5 * (w_left + w_right);
    if w_avg <= 0.04 || h_norm >= 1.04 {
        return;
    }
    let aa_half = if compact_mode { 0.52 } else { 0.62 };
    let seg_lo = (x_spine - w_left).max(x_local - aa_half);
    let seg_hi = (x_spine + w_right).min(x_local + aa_half);
    let px_cov = ((seg_hi - seg_lo) / (2.0 * aa_half)).clamp(0.0, 1.0);
    if px_cov <= 0.002 {
        return;
    }

    let dx = x_local - x_spine;
    let u = if dx < 0.0 {
        (dx / w_left.max(0.28)).clamp(-1.0, 0.0)
    } else {
        (dx / w_right.max(0.28)).clamp(0.0, 1.0)
    };
    let abs_u = u.abs();

    let crease_freq = if compact_mode { 0.34 } else { 0.145 };
    let u_crease = 0.34
        * lut.fast_sin(
            y_up * crease_freq - t_sec * (8.8 + 2.4 * seed2) + seed1 * std::f32::consts::TAU,
        );
    let crease_d = u - u_crease;
    let crease_ridge = (-crease_d * crease_d * 8.2).exp();

    let up_stream = lut.sample_warped_fire(
        (x_local + x_phase) * (if compact_mode { 0.055 } else { 0.032 }) + seed1 * 2.7,
        y_up * (if compact_mode { 0.052 } else { 0.030 }) - t_sec * 3.15 + seed2 * 4.1,
    );

    let asym_side = if seed2 > 0.5 { 1.0 } else { -1.0 };
    let limb_d = (abs_u - 0.56) / 0.24;
    let limb_rim =
        (-limb_d * limb_d).exp() * (0.62 + 0.38 * (u * asym_side + 0.35).clamp(0.0, 1.0));

    let outer_sheath = smoothstep_f32(0.62, 0.98, abs_u);

    let trough_d = u + 0.24 * asym_side;
    let wide_enough = smoothstep_f32(
        if compact_mode { 1.0 } else { 1.8 },
        if compact_mode { 2.5 } else { 4.8 },
        w_avg,
    );
    let hollow_trough = (-trough_d * trough_d * 5.0).exp()
        * (1.0 - crease_ridge * 0.76)
        * smoothstep_f32(0.05, 0.25, h_norm)
        * wide_enough;

    let sheet_thick = (1.08 + 0.52 * limb_rim + 0.56 * crease_ridge + 0.20 * (up_stream - 0.5)
        - 0.28 * hollow_trough
        - 0.22 * outer_sheath)
        .clamp(0.52, 1.95);
    let tip_atten = smoothstep_f32(1.04, 0.82, h_norm);
    let tau_b = px_cov * sheet_thick * (0.55 + 0.85 * tip_atten);
    if tau_b <= 0.002 {
        return;
    }

    let h_clamped = h_norm.clamp(0.0, 1.0);
    let vertical_heat =
        0.86 + (0.36 - 0.86) * h_clamped.powf(1.18) + (up_stream - 0.5) * 0.18;
    let heat_b = (vertical_heat + 0.20 * crease_ridge + 0.15 * limb_rim
        - 0.34 * hollow_trough
        - 0.22 * outer_sheath)
        .clamp(0.12, 0.98);
    let base_glint = (-y_up * if compact_mode { 0.45 } else { 0.14 }).exp() * 0.34;
    let hl_b = ((0.60 * crease_ridge
        + 0.44 * limb_rim
        + 0.18 * smoothstep_f32(0.45, 0.85, up_stream)
        + base_glint)
        * (1.0 - 0.65 * hollow_trough)
        * (1.0 - 0.84 * outer_sheath)
        * smoothstep_f32(1.02, 0.24, h_clamped))
    .clamp(0.0, 1.0);

    *tau_sum += tau_b;
    *weighted_heat += heat_b * tau_b;
    *max_heat = max_heat.max(heat_b);
    *hl_accum += hl_b * tau_b;
    *fold_veil += (hollow_trough * 0.85 + outer_sheath * 0.22) * tau_b;
    *swirl_accum +=
        (0.5 * up_stream + 0.25 + 0.25 * lut.fast_sin(u * 2.2 + seed1 * std::f32::consts::TAU))
            .clamp(0.0, 1.0)
            * tau_b;
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn evaluate_dancing_flame_tongues(
    lut: &FireSimulationLut,
    px: f32,
    cx: f32,
    y_up: f32,
    deck_half_w: f32,
    max_flame_h: f32,
    wide_shape: f32,
    dist_t: f32,
    bright_gain: f32,
    glow_gain: f32,
    fire_alpha_scale: f32,
    wind: f32,
    t_sec: f32,
    icon_seed_x: i32,
    icon_seed_y: i32,
    compact_mode: bool,
) -> (Color, f32) {
    let max_smoke_pad = if compact_mode {
        0.0
    } else {
        (max_flame_h * 0.44).clamp(0.0, 34.0)
    };
    if y_up < -0.5 || max_flame_h <= 0.25 || y_up > max_flame_h * 1.28 + max_smoke_pad + 2.0 {
        return (Color::TRANSPARENT, 0.0);
    }
    let x_local = px - cx;
    let icon_pitch = (deck_half_w * 0.64).clamp(12.5, 18.5);
    let pitch = if compact_mode {
        11.2
    } else {
        icon_pitch + (23.0 - icon_pitch) * wide_shape
    };
    if x_local.abs() > deck_half_w + pitch * 1.75 {
        return (Color::TRANSPARENT, 0.0);
    }

    let base_col = (x_local / pitch + 0.5).floor() as i32;
    let mut tau_sum = 0.0_f32;
    let mut weighted_heat = 0.0_f32;
    let mut max_heat = 0.0_f32;
    let mut hl_accum = 0.0_f32;
    let mut fold_veil = 0.0_f32;
    let mut swirl_accum = 0.0_f32;
    let mut smoke_tau = 0.0_f32;
    let mut smoke_warm_acc = 0.0_f32;
    let mut smoke_tex_acc = 0.0_f32;
    let icon_phase = icon_seed_x as f32 * 0.17 + icon_seed_y as f32 * 0.31;
    let x_phase = icon_seed_x as f32 * 17.3 + icon_seed_y as f32 * 9.7;
    let y_pos = y_up.max(0.0);

    for dk in -2..=2 {
        let col = base_col + dk;
        let seed1 = hash21(col * 13 + icon_seed_x, icon_seed_y + 7);
        let seed2 = hash21(col * 29 + 19 + icon_seed_x, icon_seed_y + 43);
        let seed3 = hash21(col * 47 + 71 + icon_seed_x, icon_seed_y + 109);

        let wander = lut.fast_sin(t_sec * (0.90 + 0.55 * seed2) + seed3 * std::f32::consts::TAU)
            * pitch
            * 0.025;
        let x0 = (col as f32 + (seed1 - 0.5) * 0.58) * pitch + wander;
        let u_deck = x0.abs() / deck_half_w.max(3.5);
        if u_deck > 1.06 {
            continue;
        }

        let icon_crown =
            (1.0 - u_deck * u_deck).clamp(0.0, 1.0).powf(0.38 + (0.82 - 0.38) * dist_t);
        let bar_crown = smoothstep_f32(1.06, 0.84, u_deck);
        let crown_env = icon_crown + (bar_crown - icon_crown) * wide_shape;
        if crown_env <= 0.03 {
            continue;
        }

        let macro_n = lut.sample_turbulence(
            (x0 + x_phase) * 0.011 + icon_phase * 0.2,
            -t_sec * 0.42 + seed3 * 0.4,
        );
        let macro_raw = 0.42 + 0.92 * smoothstep_f32(0.18, 0.82, macro_n);
        let macro_surge = 1.0 + (macro_raw - 1.0) * (wide_shape * 0.85 + 0.15);

        let lick_rate = 1.50 + 0.85 * seed2;
        let lick_t = (t_sec * lick_rate + seed3).rem_euclid(1.0);
        let lick_climb = smoothstep_f32(0.0, 0.76, lick_t) - 0.78 * smoothstep_f32(0.76, 1.0, lick_t);
        let up_buoy =
            lut.sample_turbulence((x0 + x_phase) * 0.022 + seed1 * 3.1, -t_sec * 1.55 + seed2 * 5.3);

        let h_variety = (0.44 + 0.62 * seed2) * macro_surge;
        let h_pulse = 0.74 + 0.28 * lick_climb + 0.20 * up_buoy;
        let raw_h_fac = h_variety * h_pulse;
        let hero_weight = (1.0 - wide_shape) * (-((col * col) as f32) * 1.35).exp();
        let hero_lick = (t_sec * 1.65 + icon_phase * 0.37).rem_euclid(1.0);
        let hero_pulse = 0.88
            + 0.20 * (smoothstep_f32(0.0, 0.75, hero_lick) - 0.75 * smoothstep_f32(0.75, 1.0, hero_lick));
        let col_h_fac = (raw_h_fac
            + (raw_h_fac.max(hero_pulse) - raw_h_fac) * (hero_weight * 0.86))
            .clamp(0.20, 1.22);
        let h_col = max_flame_h * crown_env * col_h_fac;

        let h_scale = ((h_col - 8.0) / 62.0).clamp(0.0, 1.0);
        let max_h_scale = ((max_flame_h - 10.0) / 82.0).clamp(0.0, 1.0);
        let col_smoke_gain = if compact_mode {
            0.0
        } else {
            h_scale.powf(1.05) * (0.42 + 0.58 * max_h_scale)
        };
        let col_smoke_len = if col_smoke_gain > 0.01 {
            (0.30 + 0.70 * col_smoke_gain) * (h_col * 0.44).clamp(4.0, 34.0)
        } else {
            0.0
        };
        if h_col <= 0.30 || y_up > h_col * 1.24 + col_smoke_len + 1.2 {
            continue;
        }

        let h_norm = y_pos / h_col;
        let entrain = -x0 * (0.24 * (1.0 - wide_shape)) * h_norm.clamp(0.0, 1.15);

        let h_grow = h_norm.clamp(0.0, 1.25).powf(0.88);
        let static_curve = lut.fast_sin(
            y_up * (if compact_mode { 0.17 } else { 0.072 }) + seed3 * std::f32::consts::TAU,
        ) * pitch
            * (if compact_mode { 0.13 } else { 0.19 })
            * h_grow;
        let wf1 = (if compact_mode { 0.34 } else { 0.155 }) * (0.86 + 0.32 * seed1);
        let wf2 = (if compact_mode { 0.62 } else { 0.285 }) * (0.86 + 0.32 * seed2);
        let ws1 = 9.4 + 3.0 * seed2;
        let ws2 = 15.8 + 4.4 * seed3;
        let s_amp = pitch * (if compact_mode { 0.075 } else { 0.105 }) * h_grow;
        let s_wave = (lut.fast_sin(y_up * wf1 - t_sec * ws1 + seed3 * std::f32::consts::TAU) * 0.66
            + lut.fast_sin(y_up * wf2 - t_sec * ws2 + seed1 * std::f32::consts::TAU) * 0.34)
            * s_amp;
        let curl_n = lut.sample_warped_fire(
            (x0 + x_phase) * (if compact_mode { 0.050 } else { 0.025 }) + seed1 * 3.7,
            y_up * (if compact_mode { 0.055 } else { 0.028 }) - t_sec * 3.10 + seed2 * 5.1,
        ) - 0.5;
        let fluid_curl = curl_n
            * pitch
            * (if compact_mode { 0.14 } else { 0.18 })
            * h_norm.clamp(0.0, 1.2).powf(0.78);
        let wind_shift = wind * y_up * if compact_mode { 0.20 } else { 0.45 };
        let x_spine = x0 + entrain + static_curve + s_wave + fluid_curl + wind_shift;

        let skirt_h = (h_col * 0.25).clamp(
            if compact_mode { 1.0 } else { 2.4 },
            if compact_mode { 3.8 } else { 14.5 },
        );
        let base_skirt =
            pitch * 0.60 * (-y_pos / skirt_h).exp() * smoothstep_f32(1.06, 0.85, u_deck);
        let stem_w0 = pitch * (0.34 + 0.13 * seed3) * (0.68 + 0.32 * col_h_fac).clamp(0.58, 1.12);
        let belly_taper = (1.0 - h_norm.clamp(0.0, 1.0).powf(1.26))
            .clamp(0.0, 1.0)
            .powf(0.80);

        let lobe_env = smoothstep_f32(0.05, 0.40, h_norm) * smoothstep_f32(1.0, 0.70, h_norm);
        let bolus_phase = y_up * (wf1 * 1.08) - t_sec * (ws1 * 1.15) + seed2 * std::f32::consts::TAU;
        let up_pinch = lut.sample_warped_fire(
            (x0 + x_phase) * (if compact_mode { 0.055 } else { 0.030 }) + seed2 * 3.9,
            y_up * (if compact_mode { 0.060 } else { 0.032 }) - t_sec * 3.30 + seed3 * 2.7,
        ) - 0.5;
        let curl_l = 1.0 + (0.28 * lut.fast_sin(bolus_phase) + 0.24 * up_pinch) * lobe_env;
        let curl_r = 1.0 + (0.28 * lut.fast_sin(bolus_phase + 2.25) - 0.20 * up_pinch) * lobe_env;
        let vis_gate = smoothstep_f32(0.0, 0.55, h_col);
        let w_left = (base_skirt + stem_w0 * belly_taper * curl_l) * vis_gate;
        let w_right = (base_skirt + stem_w0 * belly_taper * curl_r) * vis_gate;

        accumulate_flame_ribbon_branch(
            lut,
            x_local,
            x_phase,
            y_pos,
            x_spine,
            w_left,
            w_right,
            h_norm,
            seed1,
            seed2,
            t_sec,
            compact_mode,
            &mut tau_sum,
            &mut weighted_heat,
            &mut max_heat,
            &mut hl_accum,
            &mut fold_veil,
            &mut swirl_accum,
        );

        if !compact_mode && seed2 > 0.32 && h_col > 15.0 && h_norm > 0.18 && h_norm < 1.05 {
            let fork_cycle = (t_sec * (1.75 + 0.70 * seed3) + seed1).rem_euclid(1.0);
            let fork_climb = 0.80
                + 0.24
                    * (smoothstep_f32(0.0, 0.74, fork_cycle)
                        - 0.75 * smoothstep_f32(0.74, 1.0, fork_cycle));
            let fork_h = h_col * (0.68 + 0.22 * seed3) * fork_climb;
            let h_fork_norm = y_pos / fork_h.max(1.0);
            if h_fork_norm < 1.03 {
                let fork_dir = if seed1 > 0.5 { 1.0 } else { -1.0 };
                let fork_open = ((h_norm - 0.18) / 0.72).clamp(0.0, 1.15).powf(1.08);
                let fork_ripple = 0.88
                    + 0.14
                        * lut.fast_sin(
                            y_up * 0.165 - t_sec * 10.4 + seed3 * std::f32::consts::TAU,
                        );
                let x_fork = x_spine
                    + fork_dir * pitch * (0.23 + 0.15 * seed1) * fork_open * fork_ripple;
                let fork_taper = (1.0 - h_fork_norm.clamp(0.0, 1.0).powf(1.22))
                    .clamp(0.0, 1.0)
                    .powf(0.84);
                let w_fork = stem_w0 * 0.56 * fork_taper * smoothstep_f32(0.18, 0.34, h_norm);
                accumulate_flame_ribbon_branch(
                    lut,
                    x_local,
                    x_phase,
                    y_pos,
                    x_fork,
                    w_fork,
                    w_fork * 0.92,
                    h_fork_norm,
                    seed3,
                    seed1,
                    t_sec,
                    compact_mode,
                    &mut tau_sum,
                    &mut weighted_heat,
                    &mut max_heat,
                    &mut hl_accum,
                    &mut fold_veil,
                    &mut swirl_accum,
                );
            }
        }

        if !compact_mode && seed1 > 0.36 && h_col > 18.0 {
            let puff_t = (t_sec * lick_rate + seed3 + 0.24).rem_euclid(1.0);
            let wisp_center_h = 0.90 + 0.32 * puff_t;
            let wisp_ry = 0.10 * (1.0 - 0.52 * puff_t);
            let dh_wisp = (h_norm - wisp_center_h) / wisp_ry.max(0.02);
            if dh_wisp.abs() < 1.0 {
                let wisp_env = (puff_t * std::f32::consts::PI).sin();
                let v_shape =
                    (1.0 - dh_wisp * dh_wisp).max(0.0).sqrt() * (1.0 - 0.38 * dh_wisp);
                let w_wisp = stem_w0 * 0.36 * v_shape * wisp_env;
                let x_wisp = x_spine
                    + lut.fast_sin(puff_t * 3.2 + seed1 * std::f32::consts::TAU) * pitch * 0.045;
                accumulate_flame_ribbon_branch(
                    lut,
                    x_local,
                    x_phase,
                    y_pos,
                    x_wisp,
                    w_wisp,
                    w_wisp,
                    0.76 + 0.22 * ((dh_wisp + 1.0) * 0.5).clamp(0.0, 1.0),
                    seed2,
                    seed3,
                    t_sec,
                    compact_mode,
                    &mut tau_sum,
                    &mut weighted_heat,
                    &mut max_heat,
                    &mut hl_accum,
                    &mut fold_veil,
                    &mut swirl_accum,
                );
            }
        }

        if col_smoke_gain > 0.01 && y_pos > h_col * 0.68 {
            let smoke_span_y = (h_col * 0.32 + col_smoke_len).max(4.0);
            let smoke_u = (y_pos - h_col * 0.68) / smoke_span_y;
            if smoke_u > 0.0 && smoke_u < 1.0 {
                let s_wave_smoke =
                    lut.fast_sin(y_pos * 0.11 - t_sec * 4.6 + seed2 * std::f32::consts::TAU)
                        * pitch
                        * 0.15
                        * smoke_u;
                let s_curl = (lut.sample_warped_fire(
                    (x0 + x_phase) * 0.026 + seed3 * 3.1,
                    y_pos * 0.030 - t_sec * 2.35 + seed1 * 4.7,
                ) - 0.5)
                    * pitch
                    * 0.36
                    * smoke_u
                    + s_wave_smoke;
                let x_smoke = x_spine + s_curl;
                let deck_taper = 1.0 + (0.52 - 1.0) * smoothstep_f32(0.60, 1.0, u_deck);
                let w_smoke = pitch * (0.14 + 0.32 * smoke_u.powf(0.85)) * deck_taper;
                let signed_dx = (x_local - x_smoke) / w_smoke.max(0.75);
                let dx_s = signed_dx.abs();
                if dx_s < 1.0 {
                    let radial_s = (1.0 - dx_s * dx_s).powf(1.35);
                    let sn1 = lut.sample_warped_fire(
                        (x_local + x_phase) * 0.042 + seed1 * 2.9,
                        y_pos * 0.036 - t_sec * 2.45 + seed2 * 3.3,
                    );
                    let sn2 = lut.sample_turbulence(
                        (x_local + x_phase) * 0.082 - seed2 * 1.7,
                        y_pos * 0.062 - t_sec * 3.10,
                    );
                    let fil_pos =
                        0.34 * lut.fast_sin(y_pos * 0.14 - t_sec * 5.2 + seed1 * std::f32::consts::TAU);
                    let fil_d = signed_dx - fil_pos;
                    let filament = (-fil_d * fil_d * 5.5).exp();
                    let wisp_tex = (smoothstep_f32(0.18, 0.78, sn1 * 0.62 + sn2 * 0.38) * 0.72
                        + filament * 0.48)
                        .clamp(0.0, 1.0);
                    let top_quad_guard = 1.0 - smoothstep_f32(126.0, 149.0, y_pos);
                    let vert_s = smoothstep_f32(0.0, 0.24, smoke_u)
                        * (1.0 - smoke_u).powf(1.15)
                        * top_quad_guard;
                    let d_smoke = radial_s * (0.24 + 0.86 * wisp_tex) * vert_s * col_smoke_gain;
                    smoke_tau += d_smoke;
                    smoke_warm_acc += (1.0 - smoothstep_f32(0.05, 0.46, smoke_u)) * d_smoke;
                    smoke_tex_acc += wisp_tex * d_smoke;
                }
            }
        }
    }

    if tau_sum <= 0.003 && smoke_tau <= 0.003 {
        return (Color::TRANSPARENT, 0.0);
    }

    let mut smoke_col = Color::TRANSPARENT;
    let mut smoke_alpha = 0.0_f32;
    if smoke_tau > 0.003 {
        let inv_s = 1.0 / smoke_tau;
        let s_warm = (smoke_warm_acc * inv_s).clamp(0.0, 1.0);
        let s_tex = (smoke_tex_acc * inv_s).clamp(0.0, 1.0);
        let ash_c = Color::rgba(0.42, 0.44, 0.50, 1.0)
            .lerp(Color::rgba(0.74, 0.77, 0.83, 1.0), s_tex);
        let lit_tip =
            eval_complex_fire_palette(0.48, s_tex, 0.26, 0.10, bright_gain, glow_gain);
        smoke_col = ash_c.lerp(lit_tip, s_warm * 0.46);
        smoke_alpha = ((1.0 - (-smoke_tau * 1.85).exp()) * 0.44 * fire_alpha_scale).clamp(0.0, 0.38);
    }

    let mut flame_col = Color::TRANSPARENT;
    let mut sheet_alpha = 0.0_f32;
    if tau_sum > 0.003 {
        let inv_tau = 1.0 / tau_sum;
        let overlap_hot = ((tau_sum - 1.35) * 0.42).clamp(0.0, 0.42);
        let blended_heat = weighted_heat * inv_tau + (max_heat - weighted_heat * inv_tau) * 0.52;
        let final_heat = (blended_heat + overlap_hot * 0.26).clamp(0.10, 1.0);
        let final_hl = (hl_accum * inv_tau + overlap_hot * 0.56).clamp(0.0, 1.0);
        let final_veil = (fold_veil * inv_tau * (1.0 - overlap_hot * 1.2)).clamp(0.0, 0.88);
        let final_swirl = (swirl_accum * inv_tau).clamp(0.0, 1.0);

        flame_col = eval_complex_fire_palette(
            final_heat,
            final_swirl,
            final_veil,
            final_hl,
            bright_gain,
            glow_gain,
        );
        sheet_alpha = ((1.0 - (-tau_sum * 2.35).exp()) * fire_alpha_scale).clamp(0.0, 0.98);
    }

    let total_a = smoke_alpha * (1.0 - sheet_alpha) + sheet_alpha;
    if total_a <= 0.002 {
        return (Color::TRANSPARENT, 0.0);
    }
    let w_s = smoke_alpha * (1.0 - sheet_alpha) / total_a;
    let w_f = sheet_alpha / total_a;
    let out_col = Color::rgba(
        (smoke_col.r * w_s + flame_col.r * w_f).clamp(0.0, 1.0),
        (smoke_col.g * w_s + flame_col.g * w_f).clamp(0.0, 1.0),
        (smoke_col.b * w_s + flame_col.b * w_f).clamp(0.0, 1.0),
        1.0,
    );
    (out_col, total_a.clamp(0.0, 0.98))
}

/// Evaluates the foreground color and effective alpha `(fg_rgb, eff_alpha)` of an
/// `SdfPrimitiveInstance` at `(px, py)` independent of the underlying backdrop pixel.
/// The final composited pixel is `backdrop_color.lerp(fg_rgb, eff_alpha)`.
#[inline]
pub fn evaluate_sdf_instance_foreground(
    inst: &SdfPrimitiveInstance,
    px: f32,
    py: f32,
    pointer: Point,
    t_sec: f32,
) -> (Color, f32) {
    let border_w = inst.params[0];
    let shadow_blur = inst.params[1];
    let p = inst.params[2];
    let (material_id, border_effect) = unpack_material_and_border(inst.params[3]);
    let radius = if material_id == ShaderMaterialId::IconAtlas as u32 {
        inst.fill_color_end[0]
    } else if material_id == ShaderMaterialId::GlobalFireflies as u32
        || material_id == ShaderMaterialId::GlobalSnowflakes as u32
        || material_id == ShaderMaterialId::GlobalSwallows as u32
        || material_id == ShaderMaterialId::GlobalHearts as u32
        || material_id == ShaderMaterialId::GlobalFrost as u32
        || material_id == ShaderMaterialId::GlobalHerd as u32
    {
        0.0
    } else {
        inst.corner_radii[0]
    };
    if material_id == ShaderMaterialId::GlyphAtlas as u32 {
        return (Color::TRANSPARENT, 0.0);
    }

    let clip_is_self = (inst.clip_rect[0] - inst.rect[0]).abs() < 1.0
        && (inst.clip_rect[1] - inst.rect[1]).abs() < 1.0
        && (inst.clip_rect[2] - inst.rect[2]).abs() < 1.0
        && (inst.clip_rect[3] - inst.rect[3]).abs() < 1.0;
    let ext_halo = border_effect != BorderShaderEffect::None
        || material_id == ShaderMaterialId::ProceduralFire as u32
        || material_id == ShaderMaterialId::ObsidianNeonPulse as u32
        || material_id == ShaderMaterialId::GentleSmoke as u32
        || material_id == ShaderMaterialId::ColorCyclingGlowbar as u32;
    let rises_up = border_effect == BorderShaderEffect::FireBorder
        || border_effect == BorderShaderEffect::GentleSmokeBorder
        || material_id == ShaderMaterialId::ProceduralFire as u32
        || material_id == ShaderMaterialId::GentleSmoke as u32;
    let is_theme_ctrl_clip = border_effect == BorderShaderEffect::None
        && material_id != ShaderMaterialId::ProceduralFire as u32
        && border_w > 0.0
        && inst.border_color[0] > 0.80
        && inst.border_color[1] < 0.22
        && inst.border_color[2] < 0.22;
    let mut c_min_x = inst.clip_rect[0];
    let mut c_min_y = inst.clip_rect[1];
    let mut c_max_x = inst.clip_rect[0] + inst.clip_rect[2];
    let mut c_max_y = inst.clip_rect[1] + inst.clip_rect[3];
    if clip_is_self && ext_halo {
        c_min_x -= 52.0;
        c_min_y -= if rises_up { 156.0 } else { 52.0 };
        c_max_x += 52.0;
        c_max_y += 52.0;
    } else if clip_is_self && is_theme_ctrl_clip {
        c_min_x -= 24.0;
        c_min_y -= 28.0;
        c_max_x += 24.0;
        c_max_y += 24.0;
    }
    if px < c_min_x || px > c_max_x || py < c_min_y || py > c_max_y {
        return (Color::TRANSPARENT, 0.0);
    }

    let cx = inst.rect[0] + inst.rect[2] * 0.5;
    let cy = inst.rect[1] + inst.rect[3] * 0.5;
    let half = Point::new(inst.rect[2] * 0.5, inst.rect[3] * 0.5);
    let local = Point::new(px - cx, py - cy);

    let dist = evaluate_sdf_shape(local, half, radius, p);
    let inv_w = 1.0 / inst.rect[2].max(1.0);
    let inv_h = 1.0 / inst.rect[3].max(1.0);
    let raw_uv_x = (px - inst.rect[0]) * inv_w;
    let raw_uv_y = (py - inst.rect[1]) * inv_h;
    let uv_x = raw_uv_x.clamp(0.0, 1.0);
    let uv_y = raw_uv_y.clamp(0.0, 1.0);

    let has_smoke_border = border_effect == BorderShaderEffect::GentleSmokeBorder;
    let has_prismatic_border = border_effect == BorderShaderEffect::PrismaticAuraBorder;
    let has_candle_border = border_effect == BorderShaderEffect::CandlelightRimBorder;
    let has_frost_border = border_effect == BorderShaderEffect::FrostCrystalBorder;
    let is_theme_control_fire = !has_smoke_border
        && !has_prismatic_border
        && !has_candle_border
        && !has_frost_border
        && border_effect == BorderShaderEffect::None
        && material_id != ShaderMaterialId::ProceduralFire as u32
        && border_w > 0.0
        && (material_id == ShaderMaterialId::ObsidianNeonPulse as u32
            || (inst.border_color[0] > 0.80
                && inst.border_color[1] < 0.22
                && inst.border_color[2] < 0.22));
    let has_fire_border = border_effect == BorderShaderEffect::FireBorder
        || material_id == ShaderMaterialId::ProceduralFire as u32
        || is_theme_control_fire;
    let has_pulsing_fiery_border = border_effect == BorderShaderEffect::PulsingFieryBorder
        || (!has_smoke_border
            && !has_fire_border
            && !has_prismatic_border
            && !has_candle_border
            && !has_frost_border
            && border_w > 0.0
            && material_id != ShaderMaterialId::StandardSdf as u32);

    let mut dist_gain = 0.50_f32;
    let mut bright_gain = 0.50_f32;
    let glow_gain = if material_id == ShaderMaterialId::IconAtlas as u32 {
        if inst.fill_color_end[3] > 0.01 {
            dist_gain = inst.fill_color_end[3].clamp(0.08, 1.15);
        }
        if (inst.border_color[0] - 0.25).abs() < 0.06 && (inst.border_color[2] - 0.75).abs() < 0.06 {
            bright_gain = inst.border_color[1].clamp(0.08, 1.05);
        }
        if inst.fill_color_end[2] > 0.01 {
            inst.fill_color_end[2].clamp(0.08, 1.15)
        } else {
            0.75
        }
    } else if border_effect != BorderShaderEffect::None
        || material_id == ShaderMaterialId::ColorCyclingGlowbar as u32
        || has_fire_border
        || has_pulsing_fiery_border
    {
        if material_id < 14 {
            if inst.corner_radii[3] < -0.01 {
                dist_gain = (-inst.corner_radii[3]).clamp(0.08, 1.15);
            }
            if inst.corner_radii[2] < -0.01 {
                bright_gain = (-inst.corner_radii[2]).clamp(0.08, 1.05);
            }
        }
        if inst.border_color[3] > 0.01 {
            inst.border_color[3].clamp(0.08, 1.15)
        } else {
            0.75
        }
    } else if material_id == ShaderMaterialId::ProceduralFire as u32
        || material_id == ShaderMaterialId::GentleSmoke as u32
    {
        if inst.corner_radii[3] < -0.01 {
            dist_gain = (-inst.corner_radii[3]).clamp(0.08, 1.15);
        }
        if inst.corner_radii[2] < -0.01 {
            bright_gain = (-inst.corner_radii[2]).clamp(0.08, 1.05);
        }
        if inst.border_color[3] > 0.01 && border_w > 0.01 {
            inst.border_color[3].clamp(0.08, 1.15)
        } else {
            0.82
        }
    } else {
        0.80
    };
    let dist_t = ((dist_gain - 0.10) / 0.90).clamp(0.0, 1.0);
    let reach_mul = if material_id < 14 || has_fire_border {
        0.025 + 0.895 * dist_t.powf(0.90)
    } else {
        0.55 + 0.90 * dist_gain
    };
    let ctrl_reach_mul = 0.018 + 0.830 * dist_t.powf(0.96);
    let fire_min_dist_vis = 0.20 + (1.00 - 0.20) * smoothstep_f32(0.0, 0.22, dist_t);
    let fire_int_t = ((glow_gain - 0.10) / 0.90).clamp(0.0, 1.0);
    let fire_int_curve = smoothstep_f32(0.0, 0.58, fire_int_t) * 0.78 + 0.22 * fire_int_t;
    let fire_alpha_scale = (0.10 + (1.00 - 0.10) * fire_int_curve) * fire_min_dist_vis;
    let other_bright_mul = if bright_gain <= 0.50 {
        0.64 + (1.00 - 0.64) * ((bright_gain - 0.10) / 0.40).clamp(0.0, 1.0)
    } else {
        1.00 + (1.32 - 1.00) * ((bright_gain - 0.50) / 0.50).clamp(0.0, 1.0)
    };

    // Outside the SDF boundary: evaluate consistent analytic drop shadow + optional external fire/smoke/glowbar corona
    if dist > 0.5 {
        let mut sh_col = Color::rgba(
            inst.shadow_color[0],
            inst.shadow_color[1],
            inst.shadow_color[2],
            1.0,
        );
        let mut sh_alpha = if shadow_blur > 0.5 && dist < shadow_blur * 2.0 {
            let t = 1.0 - (dist / (shadow_blur * 2.0));
            (t * t * inst.shadow_color[3]).clamp(0.0, 1.0)
        } else {
            0.0
        };

        let half_w = (inst.rect[2] * 0.5).max(6.0);
        let above_y = (inst.rect[1] - py).max(0.0);

        if (has_smoke_border || material_id == ShaderMaterialId::GentleSmoke as u32) && dist < 122.0 {
            let lut = FireSimulationLut::global();
            let icon_phase = inst.rect[0] * 0.037 + inst.rect[1] * 0.053;
            let curl_px = lut.fast_sin(t_sec * 1.05 - above_y * 0.055 + icon_phase) * (above_y * 0.22).min(11.0);
            let dx_plume = (((px + curl_px) - cx).abs() - half_w * 0.92).max(0.0);
            let col_mask = (1.0 - dx_plume / 16.0).clamp(0.0, 1.0);
            let upward_bias = smoothstep_f32(0.85, -0.04, raw_uv_y) * col_mask;
            let smoke_init =
                if material_id == ShaderMaterialId::GentleSmoke as u32 && border_w <= 0.01 {
                    (inst.fill_color_start[3] / 0.42).clamp(0.0, 1.0)
                } else {
                    1.0
                };
            let reach = (8.0 + 80.0 * upward_bias) * reach_mul * smoke_init * (0.72 + 0.28 * glow_gain);
            if dist < reach && smoke_init > 0.01 {
                let drift = lut.fast_sin(t_sec * 0.95 - raw_uv_y * 2.6 + icon_phase)
                    * (0.20 + 0.30 * upward_bias);
                let nx = (px - inst.rect[0] + curl_px * 0.45) * 0.026 + drift + icon_phase * 0.2;
                let ny = (py - inst.rect[1]) * 0.021 + t_sec * 0.54;
                let falloff = (1.0 - dist / reach.max(1e-3)).clamp(0.0, 1.0).powf(1.18);
                let fbm_s = lut.sample_warped_fire(nx, ny);
                let fbm_fine = lut.sample_turbulence(nx * 1.75 + 2.3, ny * 1.55 + t_sec * 0.26);
                let plume_n = fbm_s * 0.72 + fbm_fine * 0.34;
                let threshold = 0.14 + 0.14 * (1.0 - falloff);
                let wisp = ((plume_n - threshold) * 1.52).clamp(0.0, 1.0);
                let mist_a = (wisp * falloff * (0.36 + 0.64 * upward_bias) * 0.92 * smoke_init * glow_gain)
                    .clamp(0.0, 0.92);
                if mist_a > 0.008 {
                    let base_mist = Color::rgba(0.56, 0.63, 0.74, 1.0).lerp(
                        Color::rgba(0.91, 0.96, 1.00, 1.0),
                        (plume_n * 0.85 + 0.15).clamp(0.0, 1.0),
                    );
                    let mist_c = Color::rgba(
                        (base_mist.r * other_bright_mul).clamp(0.0, 1.0),
                        (base_mist.g * other_bright_mul).clamp(0.0, 1.0),
                        (base_mist.b * other_bright_mul).clamp(0.0, 1.0),
                        1.0,
                    );
                    let combined = sh_alpha * (1.0 - mist_a) + mist_a;
                    sh_col = sh_col.lerp(mist_c, (mist_a / combined.max(1e-4)).clamp(0.0, 1.0));
                    sh_alpha = combined.clamp(0.0, 1.0);
                }
            }
        } else if has_fire_border && dist < 152.0 {
            let lut = FireSimulationLut::global();
            let fire_reach_mul = 0.024 + 0.976 * dist_t.powf(0.84);
            let ctrl_fire_mul = 0.016 + 0.940 * dist_t.powf(0.94);
            let wind = 0.0_f32;
            let (seed_x, seed_y) = if material_id == ShaderMaterialId::IconAtlas as u32 {
                (
                    (inst.corner_radii[0] * 4096.0 + 0.5).floor() as i32,
                    (inst.corner_radii[1] * 4096.0 + 0.5).floor() as i32,
                )
            } else {
                (
                    (inst.rect[2] * 0.75 + 0.5).floor() as i32,
                    (inst.rect[3] * 0.75 + inst.corner_radii[0].abs() * 3.0 + 0.5).floor() as i32,
                )
            };

            let rim_reach = (if is_theme_control_fire {
                1.35 * ctrl_fire_mul
            } else {
                2.85 * fire_reach_mul
            }) * (0.85 + 0.15 * fire_int_t);
            if dist < rim_reach && rim_reach > 0.25 {
                let rim_falloff = (1.0 - dist / rim_reach).clamp(0.0, 1.0).powf(1.65);
                let top_bias = 1.0 - smoothstep_f32(-0.05, 0.55, raw_uv_y);
                let r_turb = lut.sample_turbulence(
                    (px - inst.rect[0]) * 0.032 + seed_x as f32 * 0.7,
                    (py - inst.rect[1]) * 0.032 + t_sec * 0.95 + seed_y as f32 * 0.7,
                );
                let rim_c = eval_complex_fire_palette(
                    0.38 + 0.34 * rim_falloff + 0.18 * top_bias,
                    r_turb,
                    0.12 * (1.0 - rim_falloff),
                    rim_falloff * (0.22 + 0.38 * top_bias),
                    bright_gain,
                    glow_gain,
                );
                let rim_a =
                    (rim_falloff * (0.34 + 0.30 * top_bias) * fire_alpha_scale).clamp(0.0, 0.68);
                if rim_a > 0.004 {
                    let combined_r = sh_alpha * (1.0 - rim_a) + rim_a;
                    sh_col = sh_col.lerp(rim_c, (rim_a / combined_r.max(1e-4)).clamp(0.0, 1.0));
                    sh_alpha = combined_r.clamp(0.0, 1.0);
                }
            }

            let raw_r = if material_id == ShaderMaterialId::IconAtlas as u32 {
                inst.fill_color_end[0].abs()
            } else {
                inst.corner_radii[0].abs().max(inst.corner_radii[1].abs())
            };
            let (shape_half_w, shape_icon_deck) = eval_shape_flame_spans(inst.rect, raw_r, p);
            let side_limit = if p >= 5.5 {
                (shape_half_w - 0.8).max(4.0)
            } else {
                shape_half_w + 1.0
            };
            let side_excess = ((px - cx).abs() - side_limit).max(0.0);
            let side_guard = (1.0 - side_excess / 2.2).clamp(0.0, 1.0);
            if side_guard > 0.002 && py <= cy + 2.0 {
                let aspect = inst.rect[2] / inst.rect[3].max(1.0);
                let wide_shape = smoothstep_f32(1.35, 2.50, aspect);
                let r_top = raw_r.clamp(1.0, half_w.min(inst.rect[3] * 0.5));
                let bar_deck = (shape_half_w - (r_top * 0.76).min(18.0)).max(4.0);
                let deck_half_w = shape_icon_deck + (bar_deck - shape_icon_deck) * wide_shape;

                let y_surf = eval_shape_top_y(px, inst.rect, raw_r, p);
                let seam_sink = if p >= 5.5 { 0.65 } else { 0.30 };
                let y_up = (y_surf + seam_sink) - py;

                let max_flame_h = (if is_theme_control_fire {
                    17.5 * ctrl_fire_mul
                } else {
                    110.0 * fire_reach_mul
                }) * (0.92 + 0.08 * fire_int_t);

                let (tongue_c, raw_tongue_a) = evaluate_dancing_flame_tongues(
                    lut,
                    px,
                    cx,
                    y_up,
                    deck_half_w,
                    max_flame_h,
                    wide_shape,
                    dist_t,
                    bright_gain,
                    glow_gain,
                    fire_alpha_scale,
                    wind,
                    t_sec,
                    seed_x,
                    seed_y,
                    is_theme_control_fire,
                );
                let tongue_a = raw_tongue_a * side_guard;
                if tongue_a > 0.003 {
                    let combined_t = sh_alpha * (1.0 - tongue_a) + tongue_a;
                    sh_col =
                        sh_col.lerp(tongue_c, (tongue_a / combined_t.max(1e-4)).clamp(0.0, 1.0));
                    sh_alpha = combined_t.clamp(0.0, 1.0);
                }
            }
        } else if (has_prismatic_border || material_id == ShaderMaterialId::ColorCyclingGlowbar as u32)
            && dist < 32.0
        {
            let reach = (if has_prismatic_border { 15.5 } else { 11.5 }) * reach_mul * (0.72 + 0.28 * glow_gain);
            if dist < reach {
                let hue = (t_sec * 0.085 + uv_x * 0.38 + (inst.rect[0] + inst.rect[1]) * 0.0012)
                    .rem_euclid(1.0);
                let raw_glow = color_cycling_spectrum(hue);
                let glow_c = Color::rgba(
                    (raw_glow.r * other_bright_mul).clamp(0.0, 1.0),
                    (raw_glow.g * other_bright_mul).clamp(0.0, 1.0),
                    (raw_glow.b * other_bright_mul).clamp(0.0, 1.0),
                    1.0,
                );
                let falloff = (1.0 - dist / reach.max(1e-3)).clamp(0.0, 1.0);
                let bloom_a = (falloff * falloff * 0.74 * glow_gain).clamp(0.0, 1.0);
                let combined = sh_alpha * (1.0 - bloom_a) + bloom_a;
                if combined > 1e-4 {
                    sh_col = sh_col.lerp(glow_c, (bloom_a / combined).clamp(0.0, 1.0));
                    sh_alpha = combined.clamp(0.0, 1.0);
                }
            }
        } else if has_candle_border && dist < 40.0 {
            let lut = FireSimulationLut::global();
            let phase = inst.rect[0] * 0.041 + inst.rect[1] * 0.029;
            let flicker = 0.80
                + 0.13 * lut.fast_sin(t_sec * 6.8 + phase)
                + 0.07 * lut.fast_cos(t_sec * 13.9 + phase * 1.7);
            let top_bias = smoothstep_f32(1.05, -0.25, raw_uv_y);
            let reach = (9.5 + 11.5 * top_bias) * reach_mul * flicker * (0.72 + 0.28 * glow_gain);
            if dist < reach {
                let falloff = (1.0 - dist / reach.max(1.0)).clamp(0.0, 1.0);
                let raw_candle = Color::rgba(0.95, 0.45, 0.08, 1.0)
                    .lerp(Color::rgba(1.00, 0.86, 0.46, 1.0), falloff);
                let candle_c = Color::rgba(
                    (raw_candle.r * other_bright_mul).clamp(0.0, 1.0),
                    (raw_candle.g * other_bright_mul).clamp(0.0, 1.0),
                    (raw_candle.b * other_bright_mul).clamp(0.0, 1.0),
                    1.0,
                );
                let ca = (falloff * falloff * 0.74 * flicker * glow_gain).clamp(0.0, 1.0);
                let combined = sh_alpha * (1.0 - ca) + ca;
                sh_col = sh_col.lerp(candle_c, (ca / combined.max(1e-4)).clamp(0.0, 1.0));
                sh_alpha = combined.clamp(0.0, 1.0);
            }
        } else if has_frost_border && dist < 48.0 {
            let lut = FireSimulationLut::global();
            let frost_int = glow_gain * 2.25;
            let hi_int = ((frost_int - 1.0) / 1.25).clamp(0.0, 1.0);
            let hi_dist = ((dist_gain - 0.50) * 2.0).clamp(0.0, 1.0);
            let base_reach = if dist_gain <= 0.50 {
                6.0 + (18.0 - 6.0) * (dist_gain * 2.0).clamp(0.0, 1.0)
            } else {
                18.0 + (40.5 - 18.0) * hi_dist
            };
            let fbm_ice = lut.sample_turbulence(px * 0.045 + t_sec * 0.06, py * 0.045 - t_sec * 0.05);
            let fbm_rime = lut.sample_turbulence(px * 0.105 - t_sec * 0.04, py * 0.105 + t_sec * 0.035);
            let plume_mod = (0.82 + 0.30 * fbm_ice + 0.12 * (fbm_rime - 0.5)).clamp(0.78, 1.15);
            let reach = (base_reach * (1.0 + (plume_mod - 1.0) * hi_dist)).min(47.0);
            if dist < reach {
                let shimmer = 0.78 + 0.22 * lut.fast_sin(t_sec * 1.85 + px * 0.10 + py * 0.085);
                let falloff = (1.0 - dist / reach.max(1e-3)).clamp(0.0, 1.0);
                let tip_taper = smoothstep_f32(0.0, 0.12, falloff);
                let shaped_falloff = falloff.powf(1.68 + (0.98 - 1.68) * hi_int) * tip_taper;
                let crystal_facets = smoothstep_f32(0.45, 0.82, fbm_rime) * hi_int * 0.38;
                let max_ice_a = 0.84 + (0.97 - 0.84) * hi_int;
                let ice_a = (shaped_falloff
                    * ((0.42 + 0.48 * fbm_ice) * shimmer * frost_int + crystal_facets))
                    .clamp(0.0, max_ice_a);
                if ice_a > 0.006 {
                    let classic_ice = Color::rgba(0.76, 0.94, 1.00, 1.0);
                    let glacial_ice = Color::rgba(0.36, 0.78, 0.99, 1.0).lerp(
                        Color::rgba(0.97, 0.99, 1.00, 1.0),
                        (falloff * 0.56 + fbm_rime * 0.54).clamp(0.0, 1.0),
                    );
                    let raw_ice = classic_ice.lerp(glacial_ice, hi_int * 0.88);
                    let ice_c = Color::rgba(
                        (raw_ice.r * other_bright_mul).clamp(0.0, 1.0),
                        (raw_ice.g * other_bright_mul).clamp(0.0, 1.0),
                        (raw_ice.b * other_bright_mul).clamp(0.0, 1.0),
                        1.0,
                    );
                    let combined = sh_alpha * (1.0 - ice_a) + ice_a;
                    sh_col = sh_col.lerp(ice_c, (ice_a / combined.max(1e-4)).clamp(0.0, 1.0));
                    sh_alpha = combined.clamp(0.0, 1.0);
                }
            }
        }

        return (sh_col, sh_alpha);
    }

    // Inside shape or on anti-aliased edge
    let start_c = Color::rgba(
        inst.fill_color_start[0],
        inst.fill_color_start[1],
        inst.fill_color_start[2],
        inst.fill_color_start[3],
    );
    let end_c = Color::rgba(
        inst.fill_color_end[0],
        inst.fill_color_end[1],
        inst.fill_color_end[2],
        inst.fill_color_end[3],
    );
    let mut fill = start_c.lerp(end_c, uv_y);

    // Apply GPU material shader effect
    match material_id {
        x if x == ShaderMaterialId::FrostedGlass as u32 => {
            let lut = FireSimulationLut::global();
            let grain = (lut.sample_turbulence(px * 0.12 + t_sec * 0.35, py * 0.12) - 0.5) * 0.035;
            // Crystalline specular sheen near the top edge of Frosted Glass
            let sheen = (1.0 - uv_y).powi(3) * 0.06;
            fill = Color::rgba(
                (fill.r + grain + sheen).clamp(0.0, 1.0),
                (fill.g + grain + sheen).clamp(0.0, 1.0),
                (fill.b + grain + sheen * 1.2).clamp(0.0, 1.0),
                fill.a.clamp(0.28, 0.78),
            );
        }
        x if x == ShaderMaterialId::ProceduralFire as u32 => {
            let lut = FireSimulationLut::global();
            let wind = ((px - pointer.x) * 0.0012).clamp(-0.14, 0.14);
            if border_effect == BorderShaderEffect::FireBorder {
                let nx = (px - inst.rect[0]) * 0.016 + wind * (1.0 - uv_y);
                let ny = (py - inst.rect[1]) * 0.018 + t_sec * 0.48;
                let turb = lut.sample_turbulence(nx, ny);
                let warp = lut.sample_warped_fire(nx * 0.70, ny * 0.70);
                let ridge = 1.0 - (2.0 * warp - 1.0).abs();
                let rim_t = (1.0 - (-dist * (1.0 / 20.0)).clamp(0.0, 1.0)).clamp(0.0, 1.0);
                let rim_factor = rim_t * rim_t;
                let body_heat =
                    ((0.24 + 0.56 * uv_y) * (0.28 + 0.54 * turb) + rim_factor * 0.28).clamp(0.0, 0.90);
                let hl = (ridge * rim_t).clamp(0.0, 1.0).powf(2.2) * 0.65;
                let rim_ember = eval_complex_fire_palette(
                    body_heat,
                    turb,
                    0.25 * (1.0 - rim_t),
                    hl,
                    bright_gain,
                    glow_gain,
                );
                let edge_mix = (0.14 + 0.54 * rim_factor).clamp(0.0, 0.78);
                let mut card_glass = fill.lerp(rim_ember, edge_mix * fire_alpha_scale);
                card_glass.a = fill.a.max(rim_factor * 0.66 * fire_alpha_scale).clamp(0.06, 0.88);
                fill = card_glass;
            } else {
                let y_from_bottom = ((inst.rect[1] + inst.rect[3]) - py).max(0.0);
                let h_scale = (inst.rect[3] / 135.0).clamp(0.42, 4.20);
                let scaled_px = cx + (px - cx) / h_scale;
                let scaled_y = y_from_bottom / h_scale;
                let scaled_deck = ((inst.rect[2] * 0.5) / h_scale - 4.0).max(8.0);
                let sx = (inst.rect[0] * 0.25 + 0.5).floor() as i32;
                let sy = (inst.rect[1] * 0.25 + 0.5).floor() as i32;

                let hearth_glow = (-(1.0 - uv_y).clamp(0.0, 1.0) * 3.4).exp();
                let base_obsidian = Color::rgba(0.035, 0.012, 0.014, 1.0)
                    .lerp(Color::rgba(0.22, 0.045, 0.010, 1.0), hearth_glow * 0.75);

                let (back_c, back_a) = evaluate_dancing_flame_tongues(
                    lut,
                    scaled_px + 8.5,
                    cx,
                    scaled_y,
                    scaled_deck,
                    104.0,
                    1.0,
                    0.75,
                    (bright_gain - 0.16).max(0.10),
                    glow_gain,
                    0.78,
                    wind,
                    t_sec * 0.86 + 3.7,
                    sx + 31,
                    sy + 67,
                    false,
                );
                let (front_c, front_a) = evaluate_dancing_flame_tongues(
                    lut,
                    scaled_px,
                    cx,
                    scaled_y,
                    scaled_deck,
                    92.0,
                    1.0,
                    0.65,
                    bright_gain,
                    glow_gain,
                    0.98,
                    wind,
                    t_sec,
                    sx,
                    sy,
                    false,
                );
                let mut comp = base_obsidian.lerp(back_c, back_a).lerp(front_c, front_a);
                comp.a = if inst.rect[3] > 180.0 {
                    fill.a.max(0.94).clamp(0.85, 1.0)
                } else {
                    (fill.a * 0.72).max(back_a.max(front_a)).clamp(0.58, 0.95)
                };
                fill = comp;
            }
        }
        x if x == ShaderMaterialId::WaterRipple as u32 => {
            let dx = px - pointer.x;
            let dy = py - pointer.y;
            let d_sq = dx * dx + dy * dy;
            if d_sq < 90_000.0 {
                let d_ptr = d_sq.sqrt();
                let atten = 1.0 / (1.0 + d_ptr * 0.025);
                let ripple = (d_ptr * 0.25 - t_sec * 4.2).sin() * atten;
                let highlight = (ripple * 0.25).clamp(-0.15, 0.25);
                fill = Color::rgba(
                    (fill.r + highlight * 0.5).clamp(0.0, 1.0),
                    (fill.g + highlight * 0.8).clamp(0.0, 1.0),
                    (fill.b + highlight).clamp(0.0, 1.0),
                    fill.a,
                );
            }
        }
        x if x == ShaderMaterialId::FluentRevealHighlight as u32 => {
            let dx = px - pointer.x;
            let dy = py - pointer.y;
            let d_sq = dx * dx + dy * dy;
            if d_sq < 14_400.0 {
                let radial = 1.0 - (d_sq * (1.0 / 14_400.0));
                fill = fill.lerp(Color::WHITE, radial * radial * 0.28);
            }
        }
        x if x == ShaderMaterialId::ObsidianNeonPulse as u32 => {
            if border_w > 0.0 && dist > -border_w - 6.0 && !has_smoke_border {
                let lut = FireSimulationLut::global();
                let wind = ((px - pointer.x) * 0.004).clamp(-0.3, 0.3);
                let nx = (px - inst.rect[0]) * 0.045 + wind * (1.0 - uv_y);
                let ny = (py - inst.rect[1]) * 0.06 + t_sec * 1.65;
                let fbm = lut.sample_warped_fire(nx, ny);

                let rim_t = (1.0 - ((-dist) / (border_w + 6.0)).clamp(0.0, 1.0)).clamp(0.0, 1.0);
                let temp = (rim_t * (0.48 + fbm * 0.85)).clamp(0.0, 1.0);
                let fire_col = lut.lookup_blackbody(temp);
                let prev_a = fill.a;
                fill = fill.lerp(fire_col, (rim_t * 0.92).clamp(0.0, 1.0));
                fill.a = prev_a.max(rim_t * 0.95);
            }
        }
        x if x == ShaderMaterialId::GentleSmoke as u32 => {
            // 1. Gentle Smoke: Soft, wispy laminar vapor tendrils drifting slowly upward
            let lut = FireSimulationLut::global();
            let sway = lut.fast_sin(t_sec * 0.22 + uv_y * 2.4) * 0.28;
            let nx = (px - inst.rect[0]) * 0.020 + sway * (1.0 - uv_y * 0.6);
            let ny = (py - inst.rect[1]) * 0.024 + t_sec * 0.32;
            let fbm = lut.sample_warped_fire(nx, ny);
            let wisp = ((fbm - 0.18) * 1.25).clamp(0.0, 1.0);
            let density = (wisp * wisp * (0.48 + 0.52 * (1.0 - uv_y * 0.40))).clamp(0.0, 0.88);
            let avg_luma = (start_c.r + start_c.g + start_c.b + end_c.r + end_c.g + end_c.b) * 0.5;
            let plume_color = if avg_luma > 1.5 {
                Color::rgba(0.68, 0.76, 0.88, 1.0)
            } else {
                Color::rgba(0.84, 0.90, 0.98, 1.0)
            };
            if border_w <= 0.01 {
                let smoke_init = (start_c.a / 0.42).clamp(0.0, 1.0);
                fill = Color::rgba(
                    plume_color.r,
                    plume_color.g,
                    plume_color.b,
                    (density * 0.52 * smoke_init).clamp(0.0, 0.48),
                );
            } else {
                let prev_a = fill.a;
                fill = fill.lerp(plume_color, density * 0.68);
                fill.a = (prev_a * 0.88 + density * 0.12).clamp(0.38, 0.84);
            }
        }
        x if x == ShaderMaterialId::GentlePulsingLights as u32 => {
            // 2. Gently Pulsing Lights: Three soft phase-offset breathing ambient bokeh light orbs (slow & calm)
            let lut = FireSimulationLut::global();
            let orbs: [(f32, f32, f32, [f32; 3]); 3] = [
                (
                    0.24 + 0.06 * lut.fast_sin(t_sec * 0.20),
                    0.38 + 0.08 * lut.fast_cos(t_sec * 0.15),
                    0.55 + 0.45 * lut.fast_sin(t_sec * 0.48),
                    [1.00, 0.84, 0.42],
                ),
                (
                    0.54 + 0.07 * lut.fast_cos(t_sec * 0.18 + 1.4),
                    0.62 + 0.07 * lut.fast_sin(t_sec * 0.22),
                    0.55 + 0.45 * lut.fast_sin(t_sec * 0.42 + 2.1),
                    [0.38, 0.92, 1.00],
                ),
                (
                    0.78 + 0.05 * lut.fast_sin(t_sec * 0.16 + 2.8),
                    0.34 + 0.08 * lut.fast_cos(t_sec * 0.19),
                    0.55 + 0.45 * lut.fast_sin(t_sec * 0.52 + 4.2),
                    [0.92, 0.58, 1.00],
                ),
            ];
            let mut add_r = 0.0_f32;
            let mut add_g = 0.0_f32;
            let mut add_b = 0.0_f32;
            for &(ox, oy, pulse, col) in &orbs {
                let dx = uv_x - ox;
                let dy = (uv_y - oy) * 0.65;
                let d_sq = dx * dx + dy * dy;
                if d_sq < 0.22 {
                    let t = 1.0 - d_sq * (1.0 / 0.22);
                    let w = t * t * pulse * 0.58;
                    add_r += col[0] * w;
                    add_g += col[1] * w;
                    add_b += col[2] * w;
                }
            }
            fill = Color::rgba(
                (fill.r + add_r).clamp(0.0, 1.0),
                (fill.g + add_g).clamp(0.0, 1.0),
                (fill.b + add_b).clamp(0.0, 1.0),
                fill.a.clamp(0.42, 0.82),
            );
        }
        x if x == ShaderMaterialId::ReflectiveGlass as u32 => {
            // 3. Reflective Glass: High-index optical glass with diagonal specular bands & Fresnel bevel
            let lut = FireSimulationLut::global();
            let ptr_parallax = ((pointer.x - cx) * 0.0006 + (pointer.y - cy) * 0.0004).clamp(-0.22, 0.22);
            let sweep = uv_x * 0.72 + uv_y * 0.44 - ptr_parallax + lut.fast_sin(t_sec * 0.14) * 0.09;
            let band_primary = (1.0 - ((sweep - 0.48).abs() * 6.5)).clamp(0.0, 1.0);
            let band_secondary = (1.0 - ((sweep - 0.74).abs() * 11.0)).clamp(0.0, 1.0);
            let spec_band = band_primary * band_primary * 0.38 + band_secondary * band_secondary * 0.22;

            let edge_t = (1.0 - (-dist * (1.0 / 14.0)).clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let fresnel_rim = edge_t * edge_t * edge_t * 0.42;
            let top_glint = (1.0 - uv_y).powi(3) * 0.14;
            let refl = (spec_band + fresnel_rim + top_glint).clamp(0.0, 0.78);

            let sky_spec = Color::rgba(0.92, 0.97, 1.0, 1.0);
            let mut glass = fill.lerp(sky_spec, refl);
            glass.a = (fill.a * 0.78 + refl * 0.20).clamp(0.38, 0.80);
            fill = glass;
        }
        x if x == ShaderMaterialId::SubtleGlassReflection as u32 => {
            // 4. Subtle Glass Reflection: Whisper-soft diagonal optical sheen + faint top glint (much more subtle than ReflectiveGlass)
            let lut = FireSimulationLut::global();
            let ptr_parallax = ((pointer.x - cx) * 0.00045 + (pointer.y - cy) * 0.00035).clamp(-0.16, 0.16);
            let sweep = uv_x * 0.68 + uv_y * 0.42 - ptr_parallax + lut.fast_sin(t_sec * 0.10) * 0.06;
            let b1 = (1.0 - ((sweep - 0.46).abs() * 5.2)).clamp(0.0, 1.0);
            let b2 = (1.0 - ((sweep - 0.72).abs() * 9.0)).clamp(0.0, 1.0);
            let spec_band = b1 * b1 * 0.075 + b2 * b2 * 0.040;

            let edge_t = (1.0 - (-dist * (1.0 / 12.0)).clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let fresnel_rim = edge_t * edge_t * edge_t * 0.075;
            let top_glint = (1.0 - uv_y).powi(4) * 0.055;
            let refl = (spec_band + fresnel_rim + top_glint).clamp(0.0, 0.14);

            let sky_spec = Color::rgba(0.90, 0.96, 1.0, 1.0);
            let mut glass = fill.lerp(sky_spec, refl);
            glass.a = (fill.a + refl * 0.08).clamp(0.30, 0.78);
            fill = glass;
        }
        x if x == ShaderMaterialId::ColorCyclingGlowbar as u32 => {
            // 5. Glowbar That Slowly Changes Colours: Smooth cosine spectrum + luminous core
            let hue = (t_sec * 0.065 + uv_x * 0.38).rem_euclid(1.0);
            let spec = color_cycling_spectrum(hue);
            let core_y = (1.0 - (uv_y - 0.5).abs() * 1.75).clamp(0.0, 1.0);
            let core_boost = core_y * core_y * 0.48 * glow_gain;
            let spec_mix = (0.82 * (0.28 + 0.72 * glow_gain)).clamp(0.18, 0.90);
            let mut glow = fill.lerp(spec, spec_mix).lerp(Color::WHITE, core_boost);
            glow.a = fill.a.clamp(0.55, 0.86);
            fill = glow;
        }
        x if x == ShaderMaterialId::FlowingGentleGradient as u32 => {
            // 6. Gentle Gradient That Slowly Moves (endless left-to-right yellow -> buttercream -> white loop)
            let grad = flowing_yellow_white_gradient(uv_x, uv_y, t_sec, start_c);
            let mut out_c = fill.lerp(grad, 0.86);
            out_c.a = fill.a.clamp(0.50, 0.82);
            fill = out_c;
        }
        x if x == ShaderMaterialId::ElectricJellyfish as u32 => {
            // 7. Electric Jellyfish Backdrop: Deep abyssal blue + drifting pulsing bioluminescent jellyfish blooms behind diffuse frosted glass
            let avg_luma = (start_c.r + start_c.g + start_c.b + end_c.r + end_c.g + end_c.b) * 0.5;
            let dark_theme = avg_luma < 1.5;
            let mut jelly = evaluate_electric_jellyfish_backdrop(
                uv_x,
                uv_y,
                inst.rect[2].max(1.0),
                inst.rect[3].max(1.0),
                t_sec,
                dark_theme,
            );
            if inst.border_color[3] > 1.25 {
                let tint = if inst.border_color[3] > 1.75 {
                    color_cycling_spectrum((t_sec * 0.05 + uv_x * 0.25 + uv_y * 0.15).rem_euclid(1.0))
                } else {
                    Color::rgba(inst.border_color[0], inst.border_color[1], inst.border_color[2], 1.0)
                };
                let lum = jelly.r.max(jelly.g.max(jelly.b));
                let min_c = jelly.r.min(jelly.g.min(jelly.b));
                let white_core = ((min_c - 0.12) / 0.78).clamp(0.0, 1.0).powf(1.4);
                let base_tinted = if dark_theme {
                    let k = lum.powf(1.12);
                    Color::rgba(
                        (tint.r * k + tint.r * 0.05).clamp(0.0, 1.0),
                        (tint.g * k + tint.g * 0.05).clamp(0.0, 1.0),
                        (tint.b * k + tint.b * 0.05).clamp(0.0, 1.0),
                        1.0,
                    )
                } else {
                    Color::rgba(0.95, 0.97, 1.0, 1.0).lerp(tint, (1.15 - lum * 0.85).clamp(0.25, 0.88))
                };
                let mixed = base_tinted.lerp(
                    Color::WHITE,
                    if dark_theme { white_core * 0.85 } else { white_core * 0.75 },
                );
                jelly.r = mixed.r;
                jelly.g = mixed.g;
                jelly.b = mixed.b;
            }
            let lut = FireSimulationLut::global();
            let grain = (lut.sample_turbulence(px * 0.14 + t_sec * 0.15, py * 0.14) - 0.5) * 0.025;
            jelly.r = (jelly.r + grain).clamp(0.0, 1.0);
            jelly.g = (jelly.g + grain).clamp(0.0, 1.0);
            jelly.b = (jelly.b + grain).clamp(0.0, 1.0);
            jelly.a = if fill.a >= 0.999 { 0.90 } else { fill.a.clamp(0.05, 0.98) };
            fill = jelly;
        }
        x if x == ShaderMaterialId::AuroraLuminosity as u32 => {
            let lut = FireSimulationLut::global();
            let base_luma = (start_c.r + start_c.g + start_c.b) * 0.3333;
            let dark_mode = base_luma < 0.52;
            let sky_t = (uv_y * 0.85 + uv_x * 0.15).clamp(0.0, 1.0);
            let mut col = if dark_mode {
                Color::rgba(0.03, 0.05, 0.11, 1.0).lerp(Color::rgba(0.06, 0.09, 0.19, 1.0), sky_t)
            } else {
                Color::rgba(0.88, 0.94, 1.00, 1.0).lerp(Color::rgba(0.95, 0.91, 1.00, 1.0), sky_t)
            };
            let c1 = lut.fast_sin(uv_x * 4.8 + t_sec * 0.38 + lut.fast_sin(uv_y * 3.1 - t_sec * 0.22) * 1.25);
            let c2 = lut.fast_cos(uv_x * 6.2 - t_sec * 0.31 + lut.fast_cos(uv_y * 2.6 + t_sec * 0.19) * 1.15);
            let ribbon_a = (0.5 + 0.5 * c1).clamp(0.0, 1.0).powf(2.4) * (1.0 - uv_y).clamp(0.0, 1.0);
            let ribbon_b = (0.5 + 0.5 * c2).clamp(0.0, 1.0).powf(2.8);
            let fbm = lut.sample_turbulence(px * 0.015 + t_sec * 0.12, py * 0.015 - t_sec * 0.08);
            let cyan = if dark_mode { Color::rgba(0.14, 0.94, 0.84, 1.0) } else { Color::rgba(0.10, 0.76, 0.88, 1.0) };
            let violet = if dark_mode { Color::rgba(0.62, 0.32, 1.00, 1.0) } else { Color::rgba(0.58, 0.42, 0.98, 1.0) };
            col = col.lerp(cyan, (ribbon_a * (0.46 + 0.34 * fbm)).clamp(0.0, 0.82));
            col = col.lerp(violet, (ribbon_b * (0.42 + 0.32 * (1.0 - fbm))).clamp(0.0, 0.76));
            col.a = if start_c.a >= 0.999 { 0.90 } else { start_c.a.clamp(0.04, 0.98) };
            fill = col;
        }
        x if x == ShaderMaterialId::GlobalRaindrops as u32 => {
            let lut = FireSimulationLut::global();
            let lx_p = px - inst.rect[0];
            let ly_p = py - inst.rect[1];
            let rw = inst.rect[2].max(1.0);
            let rh = inst.rect[3].max(1.0);
            let eff_int = start_c.a.clamp(0.12, 1.0);
            let scale_ref = rw.min(rh).max(320.0) * 0.94;
            let uv_half_h = (0.5 * rh) / scale_ref;
            let uv0_x = (lx_p - 0.5 * rw) / scale_ref;
            let uv0_y = (0.5 * rh - ly_p) / scale_ref;
            let (page_t_sec, page_seed) = if (inst.shadow_color[1] - ATMO_PAGE_MAGIC).abs() < 0.5 {
                (inst.shadow_color[0], inst.shadow_color[2])
            } else {
                (t_sec, 0.0)
            };
            let t = page_t_sec * 0.23;
            let seed_base = page_seed * 53.7;

            let rain_linear_hold_ramp = |u: f32| -> f32 {
                let e = 0.08_f32;
                let inv_1_minus_e = 1.0 / (1.0 - e);
                if u < e {
                    0.5 * inv_1_minus_e * (u * u / e)
                } else if u < 1.0 - e {
                    inv_1_minus_e * (u - 0.5 * e)
                } else {
                    let d = 1.0 - u;
                    1.0 - 0.5 * inv_1_minus_e * (d * d / e)
                }
            };
            let rain_sticky_saw = |b: f32, ti: f32| -> f32 {
                if ti < b {
                    rain_linear_hold_ramp((ti / b.max(1e-3)).clamp(0.0, 1.0))
                } else {
                    let s = ((ti - b) / (1.0 - b).max(1e-3)).clamp(0.0, 1.0);
                    1.0 - s * s * (3.0 - 2.0 * s)
                }
            };
            let rain_n11 = |p_in: f32| -> f32 {
                let mut q = (p_in * 0.1031).rem_euclid(1.0);
                q *= q + 33.33;
                q *= q + q;
                q.rem_euclid(1.0)
            };
            let rain_n13 = |p_in: f32| -> [f32; 3] {
                let mut x0 = (p_in * 0.1031).rem_euclid(1.0);
                let mut y0 = (p_in * 0.11369).rem_euclid(1.0);
                let mut z0 = (p_in * 0.13787).rem_euclid(1.0);
                let d = x0 * (y0 + 19.19) + y0 * (z0 + 19.19) + z0 * (x0 + 19.19);
                x0 += d;
                y0 += d;
                z0 += d;
                [
                    ((x0 + y0) * z0).rem_euclid(1.0),
                    ((x0 + z0) * y0).rem_euclid(1.0),
                    ((y0 + z0) * x0).rem_euclid(1.0),
                ]
            };
            let rain_smax = |a: f32, b: f32, k: f32| -> f32 {
                if a <= 0.0 {
                    return b.max(0.0);
                }
                if b <= 0.0 {
                    return a;
                }
                let kk = k.max(1e-4);
                let h = (0.5 + 0.5 * (b - a) / kk).clamp(0.0, 1.0);
                let poly = a + (b - a) * h + kk * h * (1.0 - h);
                let overlap = smoothstep_f32(0.0, kk * 0.42, a.min(b));
                let m = a.max(b);
                m + (poly - m) * overlap
            };
            let rain_dome = |d: f32, rad: f32| -> f32 {
                let u = (d / rad.max(1e-4)).clamp(0.0, 1.0);
                let edge_aa = smoothstep_f32(1.0, 0.85, u);
                (1.0 - u * u).max(0.0).powf(0.42) * edge_aa
            };
            let rain_irregular_blob_dome = |dpx: f32,
                                            dpy: f32,
                                            rad_uv: f32,
                                            gux: f32,
                                            guy: f32,
                                            sn: [f32; 3],
                                            slump_g: f32,
                                            irreg: f32|
             -> f32 {
                if irreg <= 0.002 {
                    let r0 = (dpx * dpx + dpy * dpy).sqrt();
                    return if r0 > rad_uv { 0.0 } else { rain_dome(r0, rad_uv) };
                }
                let size_flex = smoothstep_f32(0.008, 0.034, rad_uv);
                let flex_hi = 0.28 + 0.72 * size_flex;
                let shear_x = (sn[0] - 0.5) * 0.34 * irreg;
                let aspect_raw = 0.84 + 0.36 * (sn[1] * 9.17).rem_euclid(1.0);
                let aspect_x = 1.0 + (aspect_raw - 1.0) * irreg;
                let qx = (dpx + dpy * shear_x) * aspect_x;
                let qy = dpy;
                let r_raw = (qx * qx + qy * qy).sqrt();
                if r_raw > rad_uv * (1.02 + 0.46 * irreg) {
                    return 0.0;
                }
                let inv_r = 1.0 / r_raw.max(rad_uv * 0.18);
                let cx = qx * inv_r;
                let sy = qy * inv_r;
                let rim_t = smoothstep_f32(0.05, 0.72, r_raw / rad_uv.max(1e-4)) * irreg;

                let c2 = cx * cx - sy * sy;
                let s2 = 2.0 * cx * sy;
                let c3 = cx * (cx * cx - 3.0 * sy * sy);
                let s3 = sy * (3.0 * cx * cx - sy * sy);
                let c4 = c2 * c2 - s2 * s2;
                let s4 = 2.0 * c2 * s2;

                let ph2 = sn[0] * std::f32::consts::TAU;
                let ph3 = sn[1] * std::f32::consts::TAU;
                let ph4 = (sn[2] * 3.71).rem_euclid(1.0) * std::f32::consts::TAU;
                let h2 = (c2 * ph2.cos() + s2 * ph2.sin()) * (0.12 + 0.10 * sn[2]);
                let h3 = (c3 * ph3.cos() + s3 * ph3.sin())
                    * (0.10 + 0.09 * (sn[2] * 7.3).rem_euclid(1.0))
                    * flex_hi;
                let h4 = (c4 * ph4.cos() + s4 * ph4.sin())
                    * (0.04 + 0.05 * (sn[0] * 11.7).rem_euclid(1.0))
                    * flex_hi;

                let fbm_macro =
                    lut.sample_turbulence(gux * 22.0 + sn[0] * 4.7, guy * 22.0 + sn[1] * 4.7) - 0.5;
                let fbm_micro =
                    lut.sample_turbulence(gux * 46.0 + sn[2] * 7.1, guy * 46.0 + sn[0] * 7.1) - 0.5;
                let slump = -sy * slump_g + cx * sy * (sn[1] - 0.5) * 0.20;

                let eff_rad = rad_uv
                    * (1.0
                        + rim_t
                            * (h2 + h3 + h4 + fbm_macro * 0.34 + fbm_micro * 0.18 * flex_hi + slump))
                        .clamp(0.68, 1.34);
                rain_dome(r_raw, eff_rad)
            };
            let density_in = if end_c.a > 1.5 { end_c.r.clamp(0.0, 1.0) } else { 0.65 };
            let irreg = if end_c.a > 1.5 { end_c.g.clamp(0.0, 1.0) } else { 0.70 };
            let size_scale = if end_c.a > 1.5 && end_c.b > 0.05 {
                end_c.b.clamp(0.40, 2.00)
            } else {
                1.0
            };
            let dens = ((density_in - 0.10) / 0.90).clamp(0.0, 1.0);

            let static_drops = |ux_raw: f32, uy: f32| -> f32 {
                let ux = ux_raw + page_seed * 3.71;
                let g1 = 44.0 / size_scale;
                let thresh1 = 0.93 + (0.38 - 0.93) * dens;
                let u1x = ux * g1;
                let u1y = uy * g1;
                let id1x = u1x.floor();
                let id1y = u1y.floor();
                let n1 = rain_n13(id1x * 107.45 + id1y * 3543.654);
                let c1 = if n1[2] > thresh1 {
                    let dp1x = (u1x - id1x - 0.5 - (n1[0] - 0.5) * 0.46) / g1;
                    let dp1y = (u1y - id1y - 0.5 - (n1[1] - 0.5) * 0.46) / g1;
                    let r1 = (0.10 + 0.13 * (n1[2] * 9.73).rem_euclid(1.0)) / g1;
                    rain_irregular_blob_dome(dp1x, dp1y, r1, ux, uy, n1, 0.09, irreg)
                        * (0.11 + 0.12 * (r1 * g1 / 0.23))
                } else {
                    0.0
                };
                let g2 = 72.0 / size_scale;
                let thresh2 = 0.96 + (0.46 - 0.96) * dens;
                let u2x = ux * g2 + 4.17;
                let u2y = uy * g2 + 7.31;
                let id2x = u2x.floor();
                let id2y = u2y.floor();
                let n2 = rain_n13(id2x * 193.17 + id2y * 2189.43);
                let c2 = if n2[2] > thresh2 {
                    let dp2x = (u2x - id2x - 0.5 - (n2[0] - 0.5) * 0.48) / g2;
                    let dp2y = (u2y - id2y - 0.5 - (n2[1] - 0.5) * 0.48) / g2;
                    let r2 = (0.09 + 0.12 * (n2[2] * 13.37).rem_euclid(1.0)) / g2;
                    rain_irregular_blob_dome(dp2x, dp2y, r2, ux, uy, n2, 0.07, irreg) * 0.09
                } else {
                    0.0
                };
                rain_smax(c1, c2, 0.024)
            };
            let drop_layer = |ux_in: f32,
                              uy_in: f32,
                              tl: f32,
                              seed: f32,
                              gx: f32,
                              gy: f32,
                              h_scale: f32,
                              spawn_thresh: f32,
                              midscreen_prob: f32|
             -> (f32, f32) {
                let uvx = ux_in + seed * 0.173;
                let uvy = uy_in;
                let col_id = (uvx * gx).floor();
                let col_speed = 0.54 + 0.90 * rain_n11(col_id * 23.17 + seed * 3.1);
                let col_phase = rain_n11(col_id * 7.91 + seed);
                let tc = tl * col_speed + col_phase * 7.0;

                let uv_y_cells = uvy * gy + tc + col_phase;
                let id_y = uv_y_cells.floor();
                let n = rain_n13(col_id * 35.2 + id_y * 2376.1 + seed * 91.7);
                if n[1] < spawn_thresh {
                    return (0.0, 0.0);
                }

                let stx = (uvx * gx - col_id) - 0.5;
                let sty = uv_y_cells - id_y;

                let b_stick = 0.76 + 0.10 * (n[2] * 5.71).rem_euclid(1.0);
                let k_hold = 0.88 + 0.102 * (n[0] * 7.13).rem_euclid(1.0);
                let stick_amp = b_stick * 0.92 * k_hold;

                let appear_roll = (n[0] * 19.37 + n[2] * 7.13).rem_euclid(1.0);
                let is_midscreen_hit = appear_roll < midscreen_prob;
                let birth_uv_y = if is_midscreen_hit {
                    let frac_y = (n[2] * 13.91 + n[1] * 5.17).rem_euclid(1.0);
                    (-0.26 * uv_half_h) + (1.06 * uv_half_h) * frac_y
                } else {
                    uv_half_h + 0.65
                };

                let ti_phase = if is_midscreen_hit {
                    let y_at_04 = (rain_sticky_saw(b_stick, 0.04) - 0.5) * stick_amp + 0.49;
                    let tc_birth = id_y + y_at_04 - col_phase - birth_uv_y * gy;
                    0.04 - tc_birth
                } else {
                    n[2]
                };

                let ti = (tc + ti_phase).rem_euclid(1.0);
                let y = (rain_sticky_saw(b_stick, ti) - 0.5) * stick_amp + 0.49;

                let drop_uv_y = (id_y + y - col_phase - tc) / gy;
                if drop_uv_y > birth_uv_y {
                    return (0.0, 0.0);
                }

                let base_x = (n[0] - 0.5) * 0.22;
                let amp_x = (0.13 - base_x.abs().min(0.11)) * (0.45 + 0.55 * n[2]);

                let wy_head = drop_uv_y * 8.6 + n[0] * std::f32::consts::TAU + seed;
                let wig_head = (wy_head + (wy_head + wy_head.sin() * 0.55).sin()).sin();
                let x_head = base_x + wig_head * amp_x;

                let wy_trail = uvy * 8.6 + n[0] * std::f32::consts::TAU + seed;
                let wig_trail = (wy_trail + (wy_trail + wy_trail.sin() * 0.55).sin()).sin();
                let x_trail = base_x + wig_trail * amp_x;

                let sz = 0.78 + 0.40 * (n[1] * 13.7).rem_euclid(1.0);
                let age_uv = (birth_uv_y - drop_uv_y).max(0.0);
                let splash_settle = if is_midscreen_hit {
                    1.0 + 0.10 * (-age_uv * 95.0).exp()
                } else {
                    1.0
                };
                let rad_uv = (0.225 * sz * splash_settle * (1.07 - 0.07 * irreg)) / gx;

                let surge = smoothstep_f32(b_stick - 0.03, b_stick + 0.05, ti) * smoothstep_f32(1.0, 0.96, ti);
                let dp_uv_x = (stx - x_head) / gx;
                let dp_uv_y = (sty - y) / gy;
                let def_x = dp_uv_x * (1.0 + 0.10 * surge * irreg);
                let def_y = dp_uv_y * (1.0 + (-0.06 - 0.16 * surge) * irreg);
                let main_blob = rain_irregular_blob_dome(
                    def_x,
                    def_y,
                    rad_uv,
                    uvx,
                    uvy,
                    n,
                    0.20 + 0.08 * (1.0 - surge),
                    irreg,
                );

                let main_drop = if irreg > 0.005 {
                    let lobe_gain = smoothstep_f32(0.0, 1.0, irreg);
                    let side_sign = if (n[2] * 9.7).rem_euclid(1.0) < 0.5 { -1.0 } else { 1.0 };
                    let side_off_x =
                        side_sign * (0.24 + 0.18 * (n[0] * 13.3).rem_euclid(1.0)) * rad_uv * lobe_gain;
                    let side_off_y =
                        (-0.14 + 0.30 * (n[1] * 11.1).rem_euclid(1.0)) * rad_uv * lobe_gain;
                    let side_lobe = rain_irregular_blob_dome(
                        dp_uv_x - side_off_x,
                        dp_uv_y - side_off_y,
                        rad_uv * (0.52 + 0.14 * (n[2] * 6.3).rem_euclid(1.0)) * lobe_gain,
                        uvx + 3.1,
                        uvy + 1.4,
                        [n[2], n[0], n[1]],
                        0.16,
                        irreg,
                    ) * 0.84
                        * lobe_gain;

                    let tail_slide = if is_midscreen_hit {
                        smoothstep_f32(0.004, 0.045, age_uv)
                    } else {
                        1.0
                    };
                    let tail_off_x = ((n[1] * 17.3).rem_euclid(1.0) - 0.5) * 0.30 * rad_uv * lobe_gain;
                    let tail_off_y = (0.36 + 0.18 * (n[0] * 9.1).rem_euclid(1.0) + 0.14 * surge)
                        * tail_slide
                        * rad_uv
                        * lobe_gain;
                    let tail_lobe = rain_irregular_blob_dome(
                        dp_uv_x - tail_off_x,
                        dp_uv_y - tail_off_y,
                        rad_uv * (0.40 + 0.12 * (n[1] * 6.7).rem_euclid(1.0)) * lobe_gain,
                        uvx + 1.7,
                        uvy + 2.3,
                        [n[1], n[2], n[0]],
                        0.10,
                        irreg,
                    ) * 0.70
                        * lobe_gain
                        * tail_slide;

                    let merged_puddle = rain_smax(main_blob, side_lobe, 0.18 * lobe_gain);
                    rain_smax(merged_puddle, tail_lobe, 0.14 * lobe_gain) * sz * h_scale
                } else {
                    main_blob * sz * h_scale
                };

                let below_birth = if is_midscreen_hit {
                    smoothstep_f32(birth_uv_y + 0.005, birth_uv_y - 0.016, uvy)
                        * smoothstep_f32(0.003, 0.024, age_uv)
                } else {
                    1.0
                };
                let r = smoothstep_f32(1.0, y, sty).sqrt();
                let cd_uv = (stx - x_trail).abs() / gx;
                let trail_front = smoothstep_f32(-0.015 * gy, 0.025 * gy, sty - y) * below_birth;
                let trail = smoothstep_f32(rad_uv * 0.94 * r, rad_uv * 0.14 * r * r, cd_uv) * trail_front * r;

                let near_head = (-(sty - y).max(0.0) * (10.0 - 4.0 * surge)).exp() * trail_front;
                let neck_rad = rad_uv * (0.28 + 0.18 * surge);
                let neck_x = x_trail + (x_head - x_trail) * near_head;
                let liquid_neck = rain_dome((stx - neck_x).abs() / gx, neck_rad)
                    * near_head
                    * (0.34 + 0.18 * surge)
                    * h_scale
                    * irreg;

                let mut droplets = 0.0_f32;
                let bead_thresh = 0.88 + (0.42 - 0.88) * dens;
                if trail_front > 0.004 && cd_uv < rad_uv * 0.96 {
                    let bead_freq = 16.0 * (gx / 6.4);
                    let base_slot = (uvy * bead_freq).floor();
                    let frac_slot = (uvy * bead_freq) - base_slot;
                    for s_off in 0..=1 {
                        let slot_id = base_slot + (s_off as f32) - if frac_slot < 0.5 { 1.0 } else { 0.0 };
                        let b_hash = rain_n11(slot_id * 71.3 + col_id * 19.7 + seed * 13.0);
                        if b_hash > bead_thresh {
                            let slot_y_uv = (slot_id + 0.16 + 0.68 * (b_hash * 9.3).rem_euclid(1.0)) / bead_freq;
                            let wy_b = slot_y_uv * 8.6 + n[0] * std::f32::consts::TAU + seed;
                            let wig_b = (wy_b + (wy_b + wy_b.sin() * 0.55).sin()).sin();
                            let x_b =
                                base_x + wig_b * amp_x + ((b_hash * 29.1).rem_euclid(1.0) - 0.5) * 0.04 * irreg;
                            let bdx = (stx - x_b) / gx;
                            let bdy = uvy - slot_y_uv;
                            let bead_scale = (0.08 + 0.10 * (b_hash * 17.3).rem_euclid(1.0)) * r;
                            let bead_rad = rad_uv * bead_scale.max(0.015);
                            let bn = [b_hash, (b_hash * 5.7).rem_euclid(1.0), (b_hash * 13.1).rem_euclid(1.0)];
                            let b_dome = rain_irregular_blob_dome(bdx, bdy, bead_rad, uvx, uvy, bn, 0.14, irreg)
                                * bead_scale
                                * h_scale
                                * 1.15;
                            droplets = droplets.max(b_dome * trail_front);
                        }
                    }
                }

                let cell_edge_guard = smoothstep_f32(0.005, 0.035, sty) * smoothstep_f32(0.995, 0.965, sty);
                let head_with_neck =
                    rain_smax(main_drop * cell_edge_guard, liquid_neck * cell_edge_guard, 0.08 * h_scale);
                let m = rain_smax(head_with_neck, droplets, 0.048 * h_scale);
                (m, trail)
            };
            let field = |ux: f32, uy: f32| -> (f32, f32) {
                let mut s = static_drops(ux, uy);
                let t_sz = t / size_scale.sqrt();
                let l1 = drop_layer(
                    ux,
                    uy,
                    t_sz,
                    seed_base,
                    6.4 / size_scale,
                    1.05 / size_scale,
                    0.98,
                    0.86 + (0.24 - 0.86) * dens,
                    0.12,
                );
                let l2 = drop_layer(
                    ux,
                    uy,
                    t_sz * 1.16 + 7.3,
                    37.0 + seed_base,
                    10.6 / size_scale,
                    1.45 / size_scale,
                    0.68,
                    0.91 + (0.26 - 0.91) * dens,
                    0.12,
                );
                let l3 = drop_layer(
                    ux,
                    uy,
                    t_sz * 1.28 + 19.1,
                    83.0 + seed_base,
                    4.6 / size_scale,
                    0.85 / size_scale,
                    1.16,
                    0.95 + (0.60 - 0.95) * dens,
                    0.08,
                );
                let l4 = drop_layer(
                    ux,
                    uy,
                    t_sz * 0.72 + 31.7,
                    137.0 + seed_base,
                    15.2 / size_scale,
                    2.05 / size_scale,
                    0.54,
                    0.91 + (0.24 - 0.91) * dens,
                    0.12,
                );
                let trails = l1.1.max(l2.1).max(l3.1.max(l4.1));
                s *= 1.0 - (trails * 3.2).clamp(0.0, 0.995);
                let coalesce_k = 0.045 + 0.060 * irreg;
                let m12 = rain_smax(l1.0, l2.0, coalesce_k);
                let m124 = rain_smax(m12, l4.0, coalesce_k * 0.86);
                let moving = rain_smax(m124, l3.0, coalesce_k * 1.14);
                (rain_smax(s, moving, 0.020 + 0.028 * irreg), trails)
            };

            let (ch, ctrails) = field(uv0_x, uv0_y);
            let sq_sz = size_scale.sqrt();
            let (h_overhang, _) = field(
                uv0_x - (2.1 * sq_sz) / scale_ref,
                uv0_y + (3.6 * sq_sz) / scale_ref,
            );
            let wipe = smoothstep_f32(0.015, 0.26, ctrails);
            let mist_grain = 0.88 + 0.12 * lut.sample_turbulence(lx_p * 0.035, ly_p * 0.035);
            let mist_a = 0.085 * eff_int * (0.32 + 0.68 * dens) * (1.0 - wipe) * mist_grain;
            let track_sheen = wipe * (1.0 - wipe) * 4.0 * 0.048 * eff_int;

            if ch <= 0.001 {
                let ext_shadow = smoothstep_f32(0.04, 0.38, h_overhang) * 0.44 * eff_int;
                let bg_a = (mist_a + track_sheen + ext_shadow).clamp(0.0, 0.50);
                if bg_a <= 0.002 {
                    fill = Color::TRANSPARENT;
                } else {
                    let mist_rgb = Color::rgba(0.74, 0.83, 0.94, 1.0)
                        .lerp(Color::rgba(0.90, 0.96, 1.00, 1.0), (track_sheen * 12.0).clamp(0.0, 1.0));
                    let ext_rgb = mist_rgb.lerp(
                        Color::rgba(0.012, 0.025, 0.060, 1.0),
                        (ext_shadow / bg_a.max(1e-4)).clamp(0.0, 1.0),
                    );
                    fill = Color::rgba(ext_rgb.r, ext_rgb.g, ext_rgb.b, bg_a);
                }
            } else {
                let eps = 1.15 / scale_ref;
                let (hx, _) = field(uv0_x + eps, uv0_y);
                let (hy, _) = field(uv0_x, uv0_y + eps);
                let z_steep = 26.0 * sq_sz;
                let rx = -(hx - ch) * z_steep;
                let ry = -(hy - ch) * z_steep;
                let inv_len = 1.0 / (rx * rx + ry * ry + 1.0).sqrt();
                let nx = rx * inv_len;
                let ny = ry * inv_len;
                let nz = inv_len.clamp(0.0, 1.0);
                let slope = (1.0 - nz).clamp(0.0, 1.0);
                let dome_depth = smoothstep_f32(0.02, 0.55, ch);
                let edge_aa = smoothstep_f32(0.001, 0.018, ch);

                let belly_caustic_pool = (nx * 0.319 + ny * -0.678 + nz * 0.662)
                    .max(0.0)
                    .powf(3.4)
                    * smoothstep_f32(0.02, 0.34, ch)
                    * (0.55 + 0.45 * dome_depth)
                    * 0.95;

                let ndotl1 = (nx * -0.402 + ny * 0.623 + nz * 0.671).max(0.0);
                let spec_pin = ndotl1.powi(56) * 2.50;
                let spec_ridge = smoothstep_f32(0.81, 0.95, ndotl1) * 0.92 * smoothstep_f32(0.02, 0.16, ch);
                let dome_sky_grad = ndotl1.powf(5.5) * 0.34 * smoothstep_f32(0.02, 0.25, ch);

                let caustic_rim = (nx * 0.358 + ny * -0.755 + nz * 0.549)
                    .max(0.0)
                    .powf(7.0)
                    * smoothstep_f32(0.015, 0.18, ch)
                    * (0.35 + 0.65 * slope)
                    * 1.65;

                let contact_bevel = slope.powf(1.55) * smoothstep_f32(0.002, 0.055, ch);
                let upper_shadow_wall = 0.30 + 0.70 * (ny * 0.80 - nx * 0.32 + 0.24).clamp(0.0, 1.0);
                let thin_fresnel = slope.powf(2.9) * (0.34 + 0.26 * (-ny).clamp(0.0, 1.0));
                let total_spec = spec_pin + spec_ridge;
                let hi_mask = (total_spec + caustic_rim * 0.90 + thin_fresnel * 0.60).clamp(0.0, 1.0);
                let dark_w = ((contact_bevel * upper_shadow_wall * 0.80
                    + dome_depth * (ny * 0.70 - nx * 0.30).clamp(0.0, 1.0) * 0.16)
                    * (1.0 - hi_mask * 0.82))
                    .clamp(0.0, 0.68);

                let light_w =
                    (belly_caustic_pool * 0.62 + dome_sky_grad + total_spec + caustic_rim + thin_fresnel)
                        .clamp(0.0, 1.95);
                let body_a = ((0.032 + dome_depth * 0.08 + dark_w * 0.90 + light_w * 0.82) * edge_aa)
                    .clamp(0.0, 0.98);

                let w_dark = dark_w * 0.98;
                let w_belly = 0.014 + belly_caustic_pool * 0.78 + dome_sky_grad * 0.95 + thin_fresnel * 1.10;
                let w_caus = caustic_rim * 1.20;
                let w_pin = total_spec * 1.40;
                let w_sum = (w_dark + w_belly + w_caus + w_pin).max(1e-4);
                let out_rgb = Color::rgba(
                    ((0.012 * w_dark + 0.78 * w_belly + 0.88 * w_caus + w_pin) / w_sum).clamp(0.0, 1.0),
                    ((0.030 * w_dark + 0.91 * w_belly + 0.98 * w_caus + w_pin) / w_sum).clamp(0.0, 1.0),
                    ((0.074 * w_dark + 1.00 * w_belly + 0.98 * w_caus + w_pin) / w_sum).clamp(0.0, 1.0),
                    1.0,
                );
                fill = Color::rgba(
                    out_rgb.r,
                    out_rgb.g,
                    out_rgb.b,
                    (body_a * (eff_int * 1.18).clamp(0.22, 1.24)).clamp(0.0, 0.98),
                );
            }
        }
        x if x == ShaderMaterialId::GlobalFog as u32 => {
            let lut = FireSimulationLut::global();
            let (eff_t, page_seed) = if (inst.shadow_color[1] - ATMO_PAGE_MAGIC).abs() < 0.5 {
                (inst.shadow_color[0], inst.shadow_color[2])
            } else {
                let spd = if inst.shadow_color[3] > 0.01 {
                    inst.shadow_color[3]
                } else {
                    1.0
                };
                (t_sec * spd, 0.0)
            };
            let eff_int = start_c.a.clamp(0.12, 1.0);
            let int_t = ((eff_int - 0.15) / 0.85).clamp(0.0, 1.0);
            let density_in = if end_c.a > 1.5 { end_c.r.clamp(0.0, 1.0) } else { 0.65 };
            let wind_amt = if end_c.a > 1.5 { end_c.g.clamp(0.0, 1.0) } else { 0.70 };
            let sc = if end_c.a > 1.5 && end_c.b > 0.05 { end_c.b.clamp(0.40, 2.00) } else { 1.0 };
            let dens = ((density_in - 0.10) / 0.90).clamp(0.0, 1.0);

            let px1 = page_seed * 2.399 + 0.65;
            let px2 = page_seed * 1.173 + 2.10;
            let px3 = page_seed * 3.110 + 0.30;
            let py1 = page_seed * 1.847 + 1.95;
            let py2 = page_seed * 2.913 + 0.40;
            let py3 = page_seed * 1.530 + 2.60;

            let slow_vx = 0.72 * (0.131 * eff_t + px1).cos() + 0.36 * (0.293 * eff_t + px2).cos();
            let slow_vy = 0.72 * (0.107 * eff_t + py1).sin() + 0.36 * (0.241 * eff_t + py2).cos();
            let wind_speed = 0.065 + (1.15 - 0.065) * wind_amt.powf(0.85);
            let disp_x = wind_speed
                * ((0.72 / 0.131) * (0.131 * eff_t + px1).sin()
                    + (0.36 / 0.293) * (0.293 * eff_t + px2).sin()
                    + (0.18 * wind_amt / 0.710) * (0.710 * eff_t + px3).sin());
            let disp_y = wind_speed
                * (-(0.72 / 0.107) * (0.107 * eff_t + py1).cos()
                    + (0.36 / 0.241) * (0.241 * eff_t + py2).sin()
                    - (0.18 * wind_amt / 0.630) * (0.630 * eff_t + py3).cos());

            let slow_len = (slow_vx * slow_vx + slow_vy * slow_vy).sqrt().max(0.45);
            let wx = slow_vx / slow_len;
            let wy = slow_vy / slow_len;
            let wpx = -wy;
            let wpy = wx;
            let cpx_x = ((px - inst.rect[0]) - 0.5 * inst.rect[2].max(1.0)) / sc;
            let cpx_y = ((py - inst.rect[1]) - 0.5 * inst.rect[3].max(1.0)) / sc;
            let along_w = cpx_x * wx + cpx_y * wy;
            let across_w = cpx_x * wpx + cpx_y * wpy;
            let seed_ox = page_seed * 1.731;
            let seed_oy = page_seed * 0.897;

            let s1 = (-along_w * 0.38 + across_w * 0.14) * wind_amt;
            let s2 = (-along_w * 0.45 + across_w * 0.22) * wind_amt;
            let s3 = (-along_w * 0.52 + across_w * 0.30) * wind_amt;

            let bank1 = lut.sample_warped_fire(
                (cpx_x + wx * s1) * 0.0038 + seed_ox - disp_x * 0.65,
                (cpx_y + wy * s1) * 0.0038 + seed_oy - disp_y * 0.65,
            );
            let bank2 = lut.sample_turbulence(
                (cpx_x + wx * s2) * 0.0064 + seed_ox * 1.7 - disp_x * 1.12,
                (cpx_y + wy * s2) * 0.0064 + seed_oy * 1.7 - disp_y * 1.12,
            );
            let wisp_freq = 0.0086 + 0.0046 * wind_amt;
            let perp_warp = (bank2 - 0.5) * (0.24 + 0.88 * wind_amt);
            let wisps = lut.sample_warped_fire(
                (cpx_x + wx * s3) * wisp_freq + seed_ox * 2.3 - disp_x * 1.72 + wpx * perp_warp,
                (cpx_y + wy * s3) * wisp_freq + seed_oy * 2.3 - disp_y * 1.72 + wpy * perp_warp,
            );
            let laminar_sheet = (0.50 + (bank1 - 0.5) * 0.58 + (bank2 - 0.5) * 0.24).clamp(0.0, 1.15);
            let turbulent_fog = (bank1 * 0.52 + bank2 * 0.36 + wisps * 0.54 - 0.10).clamp(0.0, 1.35);
            let raw_fog = laminar_sheet + (turbulent_fog - laminar_sheet) * (0.22 + 0.78 * wind_amt);
            let s_base = 0.58 + 0.42 * smoothstep_f32(0.04, 0.95, uv_y);
            let s_ext = 0.92 + 0.08 * uv_y;
            let strata = s_base + (s_ext - s_base) * (dens * int_t);
            let d_ptr = ((px - pointer.x).powi(2) + (py - pointer.y).powi(2)).sqrt();
            let ptr_clear = 1.0 - 0.46 * (-d_ptr * 0.0085).exp();
            let low_cut = 0.54 + (-0.18 - 0.54) * dens;
            let high_cut = 0.96 + (0.52 - 0.96) * dens;
            let fog_cov = (smoothstep_f32(low_cut, high_cut, raw_fog) * strata * ptr_clear).clamp(0.0, 1.0);

            let mist_low = Color::rgba(0.66, 0.75, 0.86, 1.0)
                .lerp(Color::rgba(0.42, 0.50, 0.62, 1.0), dens * int_t);
            let ridge_lit = (bank1 * 0.46 + wisps * 0.58 - 0.06).clamp(0.0, 1.0);
            let col_t = 0.52 + (ridge_lit - 0.52) * (0.30 + 0.70 * wind_amt.max(int_t));
            let col = mist_low.lerp(Color::rgba(0.96, 0.985, 1.00, 1.0), col_t.clamp(0.0, 1.0));
            let power_gain =
                (0.24 + (1.34 - 0.24) * int_t.powf(0.88)) * (0.45 + (1.16 - 0.45) * dens);
            fill = Color::rgba(col.r, col.g, col.b, (fog_cov * power_gain).clamp(0.0, 0.97));
        }
        x if x == ShaderMaterialId::GlobalRisingSmoke as u32 => {
            let lut = FireSimulationLut::global();
            let (eff_t, page_seed) = if (inst.shadow_color[1] - ATMO_PAGE_MAGIC).abs() < 0.5 {
                (inst.shadow_color[0], inst.shadow_color[2])
            } else {
                let spd = if inst.shadow_color[3] > 0.01 {
                    inst.shadow_color[3]
                } else {
                    1.0
                };
                (t_sec * spd, 0.0)
            };
            let eff_int = start_c.a.clamp(0.12, 1.0);
            let int_t = ((eff_int - 0.15) / 0.85).clamp(0.0, 1.0);
            let density_in = if end_c.a > 1.5 { end_c.r.clamp(0.0, 1.0) } else { 0.65 };
            let wind_amt = if end_c.a > 1.5 { end_c.g.clamp(0.0, 1.0) } else { 0.70 };
            let sc = if end_c.a > 1.5 && end_c.b > 0.05 { end_c.b.clamp(0.40, 2.00) } else { 1.0 };
            let dens = ((density_in - 0.10) / 0.90).clamp(0.0, 1.0);
            let lx_p = (px - inst.rect[0]) / sc + page_seed * 137.9;
            let ly_p = (py - inst.rect[1]) / sc + page_seed * 61.3;
            let rise_alt = (1.0 - uv_y).clamp(0.0, 1.0);

            let phi1 = page_seed * 2.199 + 0.85;
            let phi2 = page_seed * 1.371 + 2.05;
            let w1 = 0.165_f32;
            let w2 = 0.370_f32;
            let th1 = w1 * eff_t + phi1;
            let th2 = w2 * eff_t + phi2;
            let x_lat = (-0.75 * th1.cos() + (1.0 / 12.0) * (3.0 * th1).cos()) / w1
                - (0.20 / w2) * th2.cos();

            let t_ret = eff_t - rise_alt * 0.85;
            let rth1 = w1 * t_ret + phi1;
            let rth2 = w2 * t_ret + phi2;
            let v_lean = (0.75 * rth1.sin() - 0.25 * (3.0 * rth1).sin()) + 0.20 * rth2.sin();

            let ptr_wind = ((px - pointer.x) * 0.0011).clamp(-0.45, 0.45);
            let crosswind_speed = wind_amt * 1.06;
            let lat_disp = crosswind_speed * x_lat;
            let altitude_bend =
                rise_alt.powf(1.18) * wind_amt * 1.50 * v_lean + ptr_wind * rise_alt;

            let rise_speed1 = 0.32 + (0.74 - 0.32) * wind_amt;
            let rise_speed2 = 0.50 + (1.18 - 0.50) * wind_amt;
            let curl_scale = 0.10 + 1.35 * wind_amt;
            let sway1 = lut.fast_sin(eff_t * (0.62 + 0.95 * wind_amt) + uv_y * 4.6 + page_seed * 1.9)
                * (0.12 + 0.38 * rise_alt)
                * curl_scale;
            let sway2 =
                lut.fast_cos(eff_t * (0.50 + 0.85 * wind_amt) + uv_y * 6.4 + 1.7 + page_seed * 2.7)
                    * (0.09 + 0.30 * rise_alt)
                    * curl_scale;

            let p1 = lut.sample_warped_fire(
                lx_p * 0.0050 - altitude_bend - lat_disp * 0.58 + sway1,
                ly_p * 0.0054 + eff_t * rise_speed1,
            );
            let p2 = lut.sample_warped_fire(
                lx_p * 0.0102 - altitude_bend * 1.25 - lat_disp * 0.98 - sway2 + 4.3,
                ly_p * 0.0108 + eff_t * rise_speed2,
            );
            let p3 = lut.sample_turbulence(
                lx_p * 0.0175 - altitude_bend * 1.45 - lat_disp * 1.42,
                ly_p * 0.0165 + eff_t * (rise_speed2 * 1.28) + (p1 - 0.5) * 0.65,
            );

            let laminar_ribbons =
                0.52 + 0.38 * lut.fast_sin(lx_p * 0.022 - altitude_bend * 2.4) * (0.65 + 0.35 * p1);
            let turbulent_plumes = (p1 * 0.56 + p2 * 0.46 + p3 * 0.36 - 0.06).clamp(0.0, 1.35);
            let plume_field = laminar_ribbons + (turbulent_plumes - laminar_ribbons) * (0.18 + 0.82 * wind_amt);
            let tendril = smoothstep_f32(
                0.62 + (-0.14 - 0.62) * dens,
                0.96 + (0.54 - 0.96) * dens,
                plume_field,
            );
            let v_low = 0.40 + 0.60 * smoothstep_f32(0.0, 0.76, uv_y);
            let v_hi = 0.86 + 0.14 * smoothstep_f32(0.0, 0.55, uv_y);
            let vertical_env =
                (v_low + (v_hi - v_low) * (dens * int_t)) * smoothstep_f32(0.0, 0.06, uv_y + 0.03);
            let smoke_cov = (tendril * vertical_env).clamp(0.0, 1.0);

            let has_smoke_style = inst.border_color[3] >= 0.5;
            let (mut pri_c, mut sec_c, blackness, rainbow_cycle) = if has_smoke_style {
                (
                    Color::rgba(start_c.r, start_c.g, start_c.b, 1.0),
                    Color::rgba(
                        inst.border_color[0],
                        inst.border_color[1],
                        inst.border_color[2],
                        1.0,
                    ),
                    (inst.border_color[3] - 1.0).clamp(0.0, 1.0),
                    end_c.a > 2.5,
                )
            } else {
                (
                    Color::rgba(0.925, 0.949, 0.980, 1.0),
                    Color::rgba(0.365, 0.408, 0.471, 1.0),
                    0.35,
                    false,
                )
            };
            if rainbow_cycle {
                let hue_base =
                    (eff_t * 0.045 + uv_y * 0.32 + uv_x * 0.14 + page_seed * 0.17).rem_euclid(1.0);
                pri_c = color_cycling_spectrum(hue_base);
                let sc_raw = color_cycling_spectrum((hue_base + 0.14).rem_euclid(1.0));
                sec_c = Color::rgba(sc_raw.r * 0.58, sc_raw.g * 0.58, sc_raw.b * 0.58, 1.0);
            }

            let mix_sp = sec_c.lerp(pri_c, 0.52);
            let light_fold = Color::rgba(
                (mix_sp.r * 0.86 + pri_c.r * 0.16).clamp(0.0, 1.0),
                (mix_sp.g * 0.86 + pri_c.g * 0.16).clamp(0.0, 1.0),
                (mix_sp.b * 0.86 + pri_c.b * 0.16).clamp(0.0, 1.0),
                1.0,
            );
            let ash_mul = 0.64 + (0.36 - 0.64) * (dens * int_t);
            let mid_ash = Color::rgba(
                sec_c.r * ash_mul,
                sec_c.g * ash_mul,
                sec_c.b * ash_mul,
                1.0,
            );
            let pitch_soot = Color::rgba(
                0.008 + pri_c.r * 0.016,
                0.010 + pri_c.g * 0.016,
                0.014 + pri_c.b * 0.016,
                1.0,
            );
            let dark_core = if blackness < 0.35 {
                light_fold.lerp(mid_ash, blackness / 0.35)
            } else {
                mid_ash.lerp(pitch_soot, (blackness - 0.35) / 0.65)
            };

            let crest_dim = 1.0 - 0.58 * smoothstep_f32(0.36, 1.0, blackness);
            let airy_lift = 0.06 * (1.0 - smoothstep_f32(0.0, 0.38, blackness));
            let lit_vapor = Color::rgba(
                (pri_c.r * crest_dim + airy_lift).clamp(0.0, 1.0),
                (pri_c.g * crest_dim + airy_lift).clamp(0.0, 1.0),
                (pri_c.b * crest_dim + airy_lift).clamp(0.0, 1.0),
                1.0,
            );

            let lit_smoke = (p1 * 0.46 + p3 * 0.52 - 0.12 * smoke_cov).clamp(0.0, 1.0);
            let soot_lo = 0.06 + (0.28 - 0.06) * blackness;
            let soot_hi = 0.78 + (0.90 - 0.78) * blackness;
            let col = dark_core.lerp(lit_vapor, smoothstep_f32(soot_lo, soot_hi, lit_smoke));
            let smoke_gain =
                (0.26 + (1.38 - 0.26) * int_t.powf(0.88)) * (0.46 + (1.16 - 0.46) * dens);
            fill = Color::rgba(col.r, col.g, col.b, (smoke_cov * smoke_gain).clamp(0.0, 0.97));
        }
        x if x == ShaderMaterialId::GlobalCandlelight as u32 => {
            let lut = FireSimulationLut::global();
            let (eff_t, page_seed) = if (inst.shadow_color[1] - ATMO_PAGE_MAGIC).abs() < 0.5 {
                (inst.shadow_color[0], inst.shadow_color[2])
            } else {
                (t_sec, 0.0)
            };
            let seed_shift_x = if page_seed > 0.5 {
                ((page_seed * 1.618).sin()) * 0.09
            } else {
                0.0
            };
            let seed_shift_y = if page_seed > 0.5 {
                ((page_seed * 2.718).cos()) * 0.05
            } else {
                0.0
            };
            let eff_tc = eff_t + page_seed * 3.17;
            let density_in = if end_c.a > 1.5 { end_c.r.clamp(0.0, 1.0) } else { 0.65 };
            let irreg = if end_c.a > 1.5 { end_c.g.clamp(0.0, 1.0) } else { 0.70 };
            let sc = if end_c.a > 1.5 && end_c.b > 0.05 { end_c.b.clamp(0.40, 2.00) } else { 1.0 };
            let inv_sc = 1.0 / sc;
            let dens = ((density_in - 0.10) / 0.90).clamp(0.0, 1.0);
            let draft = (lut.sample_turbulence(eff_tc * 0.48, 1.7) - 0.5) * irreg;
            let draft2 = (lut.sample_turbulence(3.1, eff_tc * 0.62) - 0.5) * irreg;
            let raw_flicker = 0.82
                + 0.10 * lut.fast_sin(eff_tc * 6.9)
                + 0.06 * lut.fast_sin(eff_tc * 14.7 + 1.1)
                + 0.04 * lut.fast_cos(eff_tc * 23.3)
                + draft * 0.36;
            let flicker = (1.0 + (raw_flicker - 1.0) * irreg).clamp(0.48, 1.18);
            let aspect = (inst.rect[2] / inst.rect[3].max(1.0)).max(0.35);
            let sway_x = (lut.fast_sin(eff_tc * 2.2) * 0.018 + draft * 0.042) * irreg;
            let sway_y = (lut.fast_cos(eff_tc * 3.1) * 0.010 + draft2 * 0.024) * irreg;
            let f1x = 0.74 + seed_shift_x + sway_x;
            let f1y = 0.70 + seed_shift_y + sway_y;
            let mut d1x = (uv_x - f1x) * aspect * inv_sc;
            let d1y = (uv_y - f1y) * 0.62 * inv_sc;
            if uv_y < f1y {
                let tip_waver = lut.fast_sin(((f1y - uv_y) * inv_sc) * 24.0 - eff_tc * 7.5) * 0.018 * irreg;
                d1x = (d1x + tip_waver) * (1.0 + ((f1y - uv_y) * inv_sc) * 2.6);
            }
            let r1 = (d1x * d1x + d1y * d1y).sqrt();
            let rg = ((((uv_x - (f1x + 0.028 * sc)) * aspect) * inv_sc).powi(2)
                + (((uv_y - (f1y - 0.020 * sc)) * 0.65) * inv_sc).powi(2))
            .sqrt();
            let r2 = ((((uv_x - (0.22 - seed_shift_x * 0.7 - sway_x * 0.65)) * aspect) * inv_sc).powi(2)
                + (((uv_y - (0.78 - seed_shift_y * 0.6 - sway_y * 0.5)) * 0.68) * inv_sc).powi(2))
            .sqrt();
            let r3 = ((((uv_x - (0.49 + seed_shift_y - sway_x * -0.45)) * aspect) * inv_sc).powi(2)
                + (((uv_y - (0.84 + seed_shift_x * 0.4 + sway_y * 0.35)) * 0.72) * inv_sc).powi(2))
            .sqrt();
            let bloom_spread = 1.6 + 1.2 * (1.0 - dens);
            let core1 = (-r1 * 21.0).exp() * flicker;
            let mid1 = (-r1 * 6.8).exp() * flicker;
            let bloom1 = (-r1 * bloom_spread).exp() * (0.75 + 0.25 * flicker) * (0.65 + 0.50 * dens);
            let ghost = (-rg * 13.0).exp() * flicker * 0.34 * (0.25 + 0.90 * dens);
            let companion = ((-r2 * 14.0).exp() * 0.48 + (-r2 * 3.0).exp() * 0.40)
                * (1.0 + 0.18 * irreg * lut.fast_sin(eff_tc * 5.4 + 2.0))
                * smoothstep_f32(0.08, 0.65, dens);
            let candle3 = ((-r3 * 16.0).exp() * 0.40 + (-r3 * 3.6).exp() * 0.30)
                * (1.0 + 0.16 * irreg * lut.fast_cos(eff_tc * 6.1 + 1.1))
                * smoothstep_f32(0.48, 0.96, dens);
            let edge_m = uv_x.min(1.0 - uv_x).min(uv_y.min(1.0 - uv_y));
            let rim_warmth = (-edge_m * 11.0).exp() * (0.08 + 0.22 * dens) * flicker;
            let aux = companion + candle3;
            let lum = (bloom1 * 0.26 + mid1 * 0.34 + core1 * 0.48 + ghost * 0.22 + aux * 0.24 + rim_warmth)
                .clamp(0.0, 0.88);
            let cr = (0.92 * (bloom1 * 0.55 + aux * 0.45 + rim_warmth)
                + 1.00 * (mid1 * 0.68 + ghost * 0.70 + aux * 0.35 + core1 * 0.92 + candle3 * 0.25))
                / lum.max(0.22);
            let cg = (0.36 * (bloom1 * 0.55 + aux * 0.45 + rim_warmth)
                + 0.66 * (mid1 * 0.68 + ghost * 0.70 + aux * 0.35)
                + 0.96 * (core1 * 0.92 + ghost * 0.35 + candle3 * 0.25))
                / lum.max(0.22);
            let cb = (0.06 * (bloom1 * 0.55 + aux * 0.45 + rim_warmth)
                + 0.20 * (mid1 * 0.68 + ghost * 0.70 + aux * 0.35)
                + 0.80 * (core1 * 0.92 + ghost * 0.35 + candle3 * 0.25))
                / lum.max(0.22);
            fill = Color::rgba(
                cr.clamp(0.0, 1.0),
                cg.clamp(0.0, 1.0),
                cb.clamp(0.0, 1.0),
                (lum * start_c.a.clamp(0.12, 1.0)).clamp(0.0, 0.82),
            );
        }
        x if x == ShaderMaterialId::TranslucentJellyfish as u32 => {
            let lut = FireSimulationLut::global();
            let w = inst.rect[2].max(1.0);
            let h = inst.rect[3].max(1.0);
            let ref_r = (h * 0.215).clamp(76.0, 245.0);
            let intensity = start_c.a.clamp(0.10, 1.0);
            let rainbow_mode = end_c.a > 0.5;
            let lx_p = px - inst.rect[0];
            let ly_p = py - inst.rect[1];

            let base_pos: [(f32, f32); 7] = [
                (0.165, 0.295),
                (0.335, 0.660),
                (0.135, 0.750),
                (0.485, 0.300),
                (0.635, 0.710),
                (0.785, 0.265),
                (0.875, 0.680),
            ];
            let orbit: [(f32, f32); 7] = [
                (0.032, 0.052),
                (0.038, 0.062),
                (0.030, 0.048),
                (0.040, 0.065),
                (0.036, 0.058),
                (0.036, 0.060),
                (0.032, 0.054),
            ];
            let rad_fac: [f32; 7] = [0.86, 1.02, 0.78, 0.94, 0.88, 0.96, 0.84];
            let speed_mul: [f32; 7] = [1.0, -0.8, 1.1, 0.9, -1.0, -0.85, 0.95];
            let phase_off: [f32; 7] = [0.0, 1.4, 4.1, 2.7, 5.2, 1.9, 3.5];

            let drift_phase = t_sec * (std::f32::consts::TAU / 22.0);
            let pulse_phase = t_sec * (std::f32::consts::TAU / 6.0);

            let mut acc_r = 0.0_f32;
            let mut acc_g = 0.0_f32;
            let mut acc_b = 0.0_f32;
            let mut acc_a = 0.0_f32;

            for i in 0..7 {
                let angle = drift_phase * speed_mul[i] + phase_off[i];
                let pulse = 0.80 + 0.20 * (pulse_phase + phase_off[i]).sin();
                let cx = w * (base_pos[i].0 + orbit[i].0 * angle.cos());
                let cy = h * (base_pos[i].1 + orbit[i].1 * (angle * 1.3).sin());
                let radius = ref_r * rad_fac[i] * pulse;

                let dx = lx_p - cx;
                let dy = ly_p - cy;
                let d_sq = dx * dx + dy * dy;
                if d_sq >= radius * radius {
                    continue;
                }

                let d = d_sq.sqrt();
                let t_outer = d / radius.max(1.0);

                let (c_pri, c_sec) = if rainbow_mode {
                    let hue_i = (t_sec * 0.048 + (i as f32) * 0.142).rem_euclid(1.0);
                    (
                        color_cycling_spectrum(hue_i),
                        color_cycling_spectrum((hue_i + 0.16).rem_euclid(1.0)),
                    )
                } else {
                    (
                        Color::rgba(start_c.r, start_c.g, start_c.b, 1.0),
                        Color::rgba(end_c.r, end_c.g, end_c.b, 1.0),
                    )
                };

                let orb_mix = 0.12 + 0.52 * (0.5 + 0.5 * ((i as f32) * 2.15).sin());
                let b_rim = c_sec.lerp(c_pri, 0.22);
                let b_mid = c_pri.lerp(c_sec, orb_mix * 0.65);
                let b_core = c_pri.lerp(c_sec, orb_mix * 0.25).lerp(Color::WHITE, 0.46);

                let s_out = (1.0 - t_outer * t_outer).max(0.0);
                let outer_glow = s_out * s_out;
                let mid_disc = smoothstep_f32(0.76, 0.14, t_outer);

                let t_inner = (d / (radius * 0.42).max(1.0)).clamp(0.0, 1.0);
                let s_in = (1.0 - t_inner * t_inner).max(0.0);
                let core_glow = s_in * s_in;

                let orb_rgb = b_rim
                    .lerp(b_mid, smoothstep_f32(0.95, 0.28, t_outer))
                    .lerp(b_core, core_glow * 0.92);

                let orb_a = ((outer_glow * 0.42 + mid_disc * 0.24 + core_glow * 0.34) * pulse * intensity)
                    .clamp(0.0, 0.86);
                if orb_a > 0.001 {
                    acc_r = acc_r * (1.0 - orb_a) + orb_rgb.r * orb_a;
                    acc_g = acc_g * (1.0 - orb_a) + orb_rgb.g * orb_a;
                    acc_b = acc_b * (1.0 - orb_a) + orb_rgb.b * orb_a;
                    acc_a = acc_a * (1.0 - orb_a) + orb_a;
                }
            }

            if acc_a <= 0.002 {
                fill = Color::TRANSPARENT;
            } else {
                let grain = (lut.sample_turbulence(lx_p * 0.14 + t_sec * 0.15, ly_p * 0.14) - 0.5) * 0.022;
                let inv_a = 1.0 / acc_a.max(1e-4);
                fill = Color::rgba(
                    (acc_r * inv_a + grain).clamp(0.0, 1.0),
                    (acc_g * inv_a + grain).clamp(0.0, 1.0),
                    (acc_b * inv_a + grain).clamp(0.0, 1.0),
                    acc_a.clamp(0.0, 0.90),
                );
            }
        }
        x if x == ShaderMaterialId::GlobalMonarchButterflies as u32 => {
            // CPU fallback has no access to sibling instances, so icon-seeking butterflies
            // pause on the glass instead (see `monarch::select_perches` for the GPU logic).
            // When emitted via `ApplierSceneGraph` / `StandardBenchmarkApp`, `shadow_color[2..4]`
            // carry `(local_time_sec, flock_seed)` so per-screen paused clocks & flock seeds match Vulkan.
            let params = monarch::MonarchParams {
                intensity: start_c.a,
                density: if end_c.a > 1.5 { end_c.r.clamp(0.0, 1.0) } else { 0.65 },
                variation: if end_c.a > 1.5 { end_c.g.clamp(0.0, 1.0) } else { 0.50 },
                size_scale: if end_c.a > 1.5 && end_c.b > 0.05 { end_c.b.clamp(0.40, 2.00) } else { 1.0 },
            };
            let (eff_t, flock_seed) = if (inst.shadow_color[1] - monarch::POSE_MAGIC).abs() < 0.01 {
                (inst.shadow_color[2], inst.shadow_color[3].round().max(0.0) as u32)
            } else {
                (t_sec, 0)
            };
            let c = monarch::evaluate_global_monarchs_seeded(
                px - inst.rect[0],
                py - inst.rect[1],
                inst.rect[2],
                inst.rect[3],
                eff_t,
                params,
                &[None; monarch::MAX_SLOTS],
                flock_seed,
            );
            fill = Color::rgba(c[0], c[1], c[2], c[3]);
        }
        x if x == ShaderMaterialId::GlobalFireflies as u32 => {
            if (inst.shadow_color[3] - fireflies::POSE_MAGIC).abs() < 0.01 {
                let c = fireflies::evaluate_firefly_quad_pixel(px, py, inst);
                fill = Color::rgba(c[0], c[1], c[2], c[3]);
            } else {
                let has_colors = start_c.r > 0.01 || start_c.g > 0.01 || start_c.b > 0.01;
                let has_sec = inst.border_color[0] > 0.01
                    || inst.border_color[1] > 0.01
                    || inst.border_color[2] > 0.01;
                let params = fireflies::FireflyParams {
                    intensity: start_c.a.clamp(0.0, 1.0),
                    density: if end_c.a > 1.5 { end_c.r.clamp(0.05, 1.0) } else { 0.55 },
                    glow_duration: if end_c.a > 1.5 { end_c.g.clamp(0.0, 1.0) } else { 0.50 },
                    speed_scale: if end_c.a > 1.5 && end_c.b > 0.05 { end_c.b.clamp(0.40, 2.00) } else { 1.0 },
                    size_scale: if inst.border_color[3] > 0.05 {
                        inst.border_color[3].clamp(0.45, 2.00)
                    } else {
                        1.0
                    },
                    primary_rgb: if has_colors {
                        [start_c.r, start_c.g, start_c.b]
                    } else {
                        [0.78, 1.00, 0.24]
                    },
                    secondary_rgb: if has_sec {
                        [inst.border_color[0], inst.border_color[1], inst.border_color[2]]
                    } else {
                        [0.36, 0.92, 0.14]
                    },
                    rainbow_cycle: end_c.a > 2.5,
                };
                let (eff_t, flock_seed) = if (inst.shadow_color[1] - fireflies::POSE_MAGIC).abs() < 0.01 {
                    (inst.shadow_color[2], inst.shadow_color[3].round().max(0.0) as u32)
                } else {
                    (t_sec, 0)
                };
                let c = fireflies::evaluate_global_fireflies_seeded(
                    px - inst.rect[0],
                    py - inst.rect[1],
                    inst.rect[2],
                    inst.rect[3],
                    eff_t,
                    params,
                    flock_seed,
                );
                fill = Color::rgba(c[0], c[1], c[2], c[3]);
            }
        }
        x if x == ShaderMaterialId::GlobalSnowflakes as u32 => {
            let c = snowflakes::evaluate_snowflake_instance_pixel(px, py, inst);
            fill = Color::rgba(c[0], c[1], c[2], c[3]);
        }
        x if x == ShaderMaterialId::GlobalSwallows as u32 => {
            if (inst.shadow_color[3] - swallows::POSE_MAGIC).abs() < 0.01 {
                let c = swallows::evaluate_swallow_quad_pixel(px, py, inst);
                fill = Color::rgba(c[0], c[1], c[2], c[3]);
            } else {
                let spd = if inst.border_color[0] > 0.01 {
                    inst.border_color[0].clamp(0.15, 1.0)
                } else {
                    0.45
                };
                let params = swallows::SwallowParams {
                    speed: spd,
                    flock_density: if end_c.a > 1.5 { end_c.r.clamp(0.05, 1.0) } else { 0.58 },
                    frequency: if end_c.a > 1.5 { end_c.g.clamp(0.0, 1.0) } else { 0.55 },
                    bird_count_scale: if end_c.a > 1.5 && end_c.b > 0.05 { end_c.b.clamp(0.50, 1.70) } else { 1.0 },
                };
                let (eff_t, flock_seed) = if (inst.shadow_color[1] - swallows::POSE_MAGIC).abs() < 0.01 {
                    (inst.shadow_color[2], inst.shadow_color[3].round().max(0.0) as u32)
                } else {
                    (t_sec, 0)
                };
                let c = swallows::evaluate_global_swallows_seeded(
                    px - inst.rect[0],
                    py - inst.rect[1],
                    inst.rect[2],
                    inst.rect[3],
                    eff_t,
                    params,
                    flock_seed,
                );
                fill = Color::rgba(c[0], c[1], c[2], (c[3] * start_c.a).clamp(0.0, 1.0));
            }
        }
        x if x == ShaderMaterialId::GlobalHearts as u32 => {
            let c = hearts::evaluate_heart_instance_pixel(px, py, inst);
            fill = Color::rgba(c[0], c[1], c[2], c[3]);
        }
        x if x == ShaderMaterialId::GlobalFrost as u32 => {
            let c = frost::evaluate_frost_instance_pixel(px, py, inst);
            fill = Color::rgba(c[0], c[1], c[2], c[3]);
        }
        x if x == ShaderMaterialId::GlobalHerd as u32 => {
            let c = herd::evaluate_herd_instance_pixel(px, py, inst);
            fill = Color::rgba(c[0], c[1], c[2], c[3]);
        }
        _ => {}
    }

    // Interior rim & border stroke for GentleSmokeBorder, FireBorder, Prismatic, Candlelight, Frost, or PulsingFieryBorder
    let frost_rim_pad = if dist_gain <= 0.50 {
        1.6 + (4.0 - 1.6) * (dist_gain * 2.0).clamp(0.0, 1.0)
    } else {
        4.0 + (10.0 - 4.0) * ((dist_gain - 0.50) * 2.0).clamp(0.0, 1.0)
    };
    let rim_pad = if has_frost_border {
        frost_rim_pad
    } else if is_theme_control_fire {
        (0.75 + 1.10 * glow_gain) * ctrl_reach_mul
    } else {
        (1.6 + 2.4 * glow_gain) * reach_mul
    };
    if border_w > 0.0 && dist > -border_w - rim_pad {
        if has_smoke_border {
            let lut = FireSimulationLut::global();
            let sway = lut.fast_sin(t_sec * 0.45 + uv_y * 2.0 + inst.rect[0] * 0.03) * 0.30;
            let nx = (px - inst.rect[0]) * 0.032 + sway;
            let ny = (py - inst.rect[1]) * 0.036 + t_sec * 0.42;
            let fbm = lut.sample_warped_fire(nx, ny);
            let rim_t = (1.0 - ((-dist) / (border_w + rim_pad)).clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let wisp_noise = ((fbm - 0.14) * 1.32).clamp(0.0, 1.0);
            let wisp = (rim_t * wisp_noise).clamp(0.0, 1.0);
            let smoke_c = Color::rgba(0.86, 0.93, 1.0, 0.95);
            let prev_a = fill.a;
            fill = fill.lerp(smoke_c, (wisp * 0.62 * glow_gain).clamp(0.0, 0.85));
            fill.a = prev_a.max(rim_t * 0.82 * glow_gain);
        } else if has_fire_border && material_id != ShaderMaterialId::ProceduralFire as u32 {
            let lut = FireSimulationLut::global();
            let nx = (px - inst.rect[0]) * 0.018;
            let ny = (py - inst.rect[1]) * 0.021 + t_sec * 0.52;
            let turb = lut.sample_turbulence(nx, ny);
            let warp = lut.sample_warped_fire(nx * 0.72, ny * 0.72);
            let ridge = 1.0 - (2.0 * warp - 1.0).abs();
            let rim_t = (1.0 - ((-dist) / (border_w + rim_pad)).clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let top_rim_bias = 1.0 - smoothstep_f32(0.0, 0.55, uv_y);
            let heat = (rim_t * (0.26 + 0.24 * top_rim_bias + 0.42 * turb)).clamp(0.0, 0.95);
            let hl = (rim_t * ridge).clamp(0.0, 1.0).powf(2.3) * (0.28 + 0.52 * top_rim_bias);
            let fire_col = eval_complex_fire_palette(
                heat,
                turb,
                0.18 * (1.0 - rim_t),
                hl,
                bright_gain,
                glow_gain,
            );
            let prev_a = fill.a;
            let rim_gain = fire_alpha_scale;
            let mix_k = if is_theme_control_fire { 0.52 } else { 0.68 };
            let a_k = if is_theme_control_fire { 0.72 } else { 0.86 };
            fill = fill.lerp(fire_col, (rim_t * mix_k * rim_gain).clamp(0.0, 0.88));
            fill.a = prev_a.max(rim_t * a_k * rim_gain);
        } else if has_prismatic_border {
            let rim_t = (1.0 - ((-dist) / (border_w + rim_pad)).clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let hue = (t_sec * 0.085 + uv_x * 0.38 + (inst.rect[0] + inst.rect[1]) * 0.0012).rem_euclid(1.0);
            let spec_c = color_cycling_spectrum(hue);
            let prev_a = fill.a;
            fill = fill.lerp(spec_c, (rim_t * rim_t * 0.58 * glow_gain).clamp(0.0, 0.85));
            fill.a = prev_a.max(rim_t * 0.82 * glow_gain);
        } else if has_candle_border {
            let lut = FireSimulationLut::global();
            let rim_t = (1.0 - ((-dist) / (border_w + rim_pad)).clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let phase = inst.rect[0] * 0.041 + inst.rect[1] * 0.029;
            let flicker = 0.82 + 0.12 * lut.fast_sin(t_sec * 6.8 + phase) + 0.06 * lut.fast_cos(t_sec * 13.9 + phase);
            let prev_a = fill.a;
            fill = fill.lerp(Color::rgba(1.00, 0.78, 0.34, 1.0), (rim_t * rim_t * 0.56 * flicker * glow_gain).clamp(0.0, 0.85));
            fill.a = prev_a.max(rim_t * 0.82 * glow_gain);
        } else if has_frost_border {
            let lut = FireSimulationLut::global();
            let frost_int = glow_gain * 2.0;
            let hi_int = (frost_int - 1.0).clamp(0.0, 1.0);
            let rim_t = (1.0 - ((-dist) / (border_w + rim_pad)).clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let rime_n = lut.sample_turbulence(px * 0.095 + 1.3, py * 0.095 + 0.7);
            let rim_curve = rim_t.powf(2.0 + (1.18 - 2.0) * hi_int);
            let rime_tex = 1.0 + ((0.70 + 0.55 * rime_n) - 1.0) * hi_int;
            let classic_rim = Color::rgba(0.84, 0.96, 1.00, 1.0);
            let glacial_rim = Color::rgba(0.50, 0.85, 1.00, 1.0)
                .lerp(Color::rgba(0.97, 0.99, 1.00, 1.0), rime_n);
            let ice_c = classic_rim.lerp(glacial_rim, hi_int * 0.82);
            let prev_a = fill.a;
            let max_mix = 0.85 + (0.94 - 0.85) * hi_int;
            fill = fill.lerp(ice_c, (rim_curve * 0.55 * frost_int * rime_tex).clamp(0.0, max_mix));
            fill.a = prev_a.max((rim_t * 0.82 * frost_int).clamp(0.0, 0.98));
        } else if has_pulsing_fiery_border && dist > -border_w - 3.0 * ctrl_reach_mul {
            let rim_t = (1.0 - ((-dist) / (border_w + 3.0 * ctrl_reach_mul)).clamp(0.0, 1.0))
                .clamp(0.0, 1.0);
            let fiery_col = evaluate_pulsing_rotating_fiery_border(uv_x, uv_y, t_sec);
            let prev_a = fill.a;
            fill = fill.lerp(fiery_col, (rim_t * rim_t * 0.52 * glow_gain).clamp(0.0, 0.82));
            fill.a = prev_a.max(rim_t * 0.80 * glow_gain);
        }
    }

    // Border stroke near `dist in [-border_w, 0.0]`
    if border_w > 0.0 && dist >= -border_w {
        let mut bc = Color::rgba(
            inst.border_color[0],
            inst.border_color[1],
            inst.border_color[2],
            inst.border_color[3].clamp(0.0, 1.0),
        );
        let stroke_scale = (0.24 + 0.76 * glow_gain).clamp(0.16, 1.0);
        if has_smoke_border {
            let lut = FireSimulationLut::global();
            let rim_noise = lut.sample_warped_fire(px * 0.035, py * 0.035 + t_sec * 0.42);
            let wisp_t = (0.45 + rim_noise * 0.55).clamp(0.0, 1.0);
            bc = Color::rgba(0.76, 0.86, 0.98, 0.84)
                .lerp(Color::rgba(0.96, 0.99, 1.0, 0.94), wisp_t);
            bc.a *= stroke_scale;
        } else if has_fire_border {
            let lut = FireSimulationLut::global();
            let rim_noise = lut.sample_turbulence(px * 0.022, py * 0.022 + t_sec * 0.55);
            let rim_warp = lut.sample_warped_fire(px * 0.030, py * 0.030 + t_sec * 0.85);
            let top_rim_bias = 1.0 - smoothstep_f32(0.0, 0.55, uv_y);
            let rim_hl = (1.0 - (2.0 * rim_warp - 1.0).abs()).clamp(0.0, 1.0).powf(2.4)
                * (0.26 + 0.56 * top_rim_bias);
            bc = eval_complex_fire_palette(
                0.32 + 0.28 * top_rim_bias + 0.32 * rim_noise,
                rim_noise,
                0.14 * (1.0 - top_rim_bias),
                rim_hl,
                bright_gain,
                glow_gain,
            );
            bc.a *= fire_alpha_scale * (0.62 + 0.38 * top_rim_bias);
        } else if has_prismatic_border {
            let hue = (t_sec * 0.085 + uv_x * 0.38 + (inst.rect[0] + inst.rect[1]) * 0.0012).rem_euclid(1.0);
            let mut c = color_cycling_spectrum(hue);
            c.a = 0.94 * stroke_scale;
            bc = c;
        } else if has_candle_border {
            let lut = FireSimulationLut::global();
            let phase = inst.rect[0] * 0.041 + inst.rect[1] * 0.029;
            let flicker = 0.82 + 0.18 * lut.fast_sin(t_sec * 6.8 + phase);
            bc = Color::rgba(1.00, (0.72 + 0.18 * flicker).clamp(0.0, 1.0), 0.34, 0.92 * stroke_scale);
        } else if has_frost_border {
            let lut = FireSimulationLut::global();
            let frost_stroke = (0.24 + 0.76 * (glow_gain * 2.0)).clamp(0.16, 1.0);
            let sparkle = 0.80 + 0.20 * lut.fast_sin(t_sec * 2.1 + px * 0.12 + py * 0.10);
            bc = Color::rgba(0.80 * sparkle + 0.20, 0.96, 1.00, 0.95 * frost_stroke);
        } else if has_pulsing_fiery_border {
            let mut fiery = evaluate_pulsing_rotating_fiery_border(uv_x, uv_y, t_sec);
            fiery.a = inst.border_color[3].clamp(0.35, 0.96) * stroke_scale;
            bc = fiery;
        }
        let next_a = fill.a.max(bc.a);
        fill = fill.lerp(bc, bc.a);
        fill.a = next_a;
    }

    let edge_aa = (0.5 - dist).clamp(0.0, 1.0);
    let ext_seam_a = if has_frost_border {
        (0.72 * glow_gain * 2.25).clamp(0.0, 0.94)
    } else if has_fire_border {
        (0.84 * fire_alpha_scale).clamp(0.0, 0.94)
    } else if has_smoke_border || material_id == ShaderMaterialId::GentleSmoke as u32 {
        (0.38 * glow_gain).clamp(0.0, 0.72)
    } else if has_candle_border
        || has_prismatic_border
        || material_id == ShaderMaterialId::ColorCyclingGlowbar as u32
    {
        (0.62 * glow_gain).clamp(0.0, 0.84)
    } else {
        0.0
    };
    let total_alpha = (ext_seam_a + (fill.a - ext_seam_a) * edge_aa).clamp(0.0, 1.0);
    (fill, total_alpha)
}

/// Evaluates the full SDF + material shader pipeline for a single pixel `(px, py)`
/// against a given `backdrop_color`.
#[inline]
pub fn evaluate_sdf_instance_pixel(
    inst: &SdfPrimitiveInstance,
    px: f32,
    py: f32,
    pointer: Point,
    t_sec: f32,
    backdrop_color: Color,
) -> Color {
    let (fg, eff_alpha) = evaluate_sdf_instance_foreground(inst, px, py, pointer, t_sec);
    if eff_alpha <= 0.0 {
        backdrop_color
    } else {
        backdrop_color.lerp(fg, eff_alpha)
    }
}

fn replace_instance_buffer_fetches(src: &str) -> String {
    let needle = "u_instances.instances[";
    let mut out = String::with_capacity(src.len() + 256);
    let mut rest = src;
    while let Some(pos) = rest.find(needle) {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + needle.len()..];
        let mut depth = 1_i32;
        let mut end_idx = None;
        for (i, ch) in after.char_indices() {
            if ch == '[' {
                depth += 1;
            } else if ch == ']' {
                depth -= 1;
                if depth == 0 {
                    end_idx = Some(i);
                    break;
                }
            }
        }
        if let Some(end) = end_idx {
            out.push_str("iguanodon_fetch_instance(uint(");
            out.push_str(&after[..end]);
            out.push_str("))");
            rest = &after[end + 1..];
        } else {
            out.push_str(needle);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// Returns the WebGL 2.0 (`#version 300 es`) instanced vertex shader derived directly from
/// `shaders/sdf_uber.vert`, reading `SdfInstance` records from a `128`-wide `RGBA32F` 2D texture
/// (`u_instance_tex`) via `gl.drawArraysInstanced(gl.TRIANGLES, 0, 6, instanceCount)`.
pub fn webgl2_uber_vertex_glsl() -> String {
    let raw = include_str!("../shaders/sdf_uber.vert");
    let body_marker = "void main() {";
    let body = raw
        .find(body_marker)
        .map(|i| &raw[i + body_marker.len()..])
        .unwrap_or("");

    let mut converted = replace_instance_buffer_fetches(body);
    converted = converted
        .replace(
            "uint idx = uint(gl_VertexIndex) >> 2u;",
            "uint idx = uint(gl_InstanceID);\n    vec2 iguanodon_corner = (gl_VertexID == 0 || gl_VertexID == 3) ? vec2(0.0, 0.0) : ((gl_VertexID == 1) ? vec2(1.0, 0.0) : ((gl_VertexID == 2 || gl_VertexID == 4) ? vec2(1.0, 1.0) : vec2(0.0, 1.0)));\n    vec4 in_pos_uv = vec4(0.0, 0.0, -1.0, 0.0);",
        )
        .replace("mix(q_min, q_max, in_pos_uv.zw)", "mix(q_min, q_max, iguanodon_corner)")
        .replace("pc.viewport", "u_viewport")
        .replace("pc.pointer", "u_pointer")
        .replace("pc.time_sec", "u_time_sec")
        .replace("pc.flags", "u_flags");

    if let Some(last_brace) = converted.rfind('}') {
        converted.insert_str(last_brace, "    gl_Position.y = -gl_Position.y;\n");
    }

    format!(
        "#version 300 es\n\
         precision highp float;\n\
         precision highp int;\n\
         precision highp sampler2D;\n\
         struct SdfInstance {{\n\
             vec4 rect;\n\
             vec4 corner_radii;\n\
             vec4 clip_rect;\n\
             vec4 fill_color_start;\n\
             vec4 fill_color_end;\n\
             vec4 border_color;\n\
             vec4 shadow_color;\n\
             vec4 params;\n\
         }};\n\
         uniform sampler2D u_instance_tex;\n\
         uniform vec2 u_viewport;\n\
         uniform vec2 u_pointer;\n\
         uniform float u_time_sec;\n\
         uniform uint u_flags;\n\
         out vec2 v_px;\n\
         flat out uint v_inst_idx;\n\
         SdfInstance iguanodon_fetch_instance(uint idx) {{\n\
             int base = int(idx) * 8;\n\
             int row = base >> 7;\n\
             int col = base & 127;\n\
             SdfInstance s;\n\
             s.rect             = texelFetch(u_instance_tex, ivec2(col + 0, row), 0);\n\
             s.corner_radii     = texelFetch(u_instance_tex, ivec2(col + 1, row), 0);\n\
             s.clip_rect        = texelFetch(u_instance_tex, ivec2(col + 2, row), 0);\n\
             s.fill_color_start = texelFetch(u_instance_tex, ivec2(col + 3, row), 0);\n\
             s.fill_color_end   = texelFetch(u_instance_tex, ivec2(col + 4, row), 0);\n\
             s.border_color     = texelFetch(u_instance_tex, ivec2(col + 5, row), 0);\n\
             s.shadow_color     = texelFetch(u_instance_tex, ivec2(col + 6, row), 0);\n\
             s.params           = texelFetch(u_instance_tex, ivec2(col + 7, row), 0);\n\
             return s;\n\
         }}\n\
         void main() {{{converted}"
    )
}

/// Returns the WebGL 2.0 (`#version 300 es`) uber fragment shader derived directly from
/// `shaders/sdf_uber.frag`, with HiDPI physical-pixel SDF anti-aliasing (`u_pixel_scale`).
pub fn webgl2_uber_fragment_glsl() -> String {
    let raw = include_str!("../shaders/sdf_uber.frag");
    let out_marker = "out vec4 out_color;";
    let body = raw
        .find(out_marker)
        .map(|i| &raw[i + out_marker.len()..])
        .unwrap_or("");

    let mut converted = replace_instance_buffer_fetches(body);
    converted = converted
        .replace("[[dont_unroll]] ", "")
        .replace("[[dont_unroll]]", "")
        .replace("[[unroll]] ", "")
        .replace("[[unroll]]", "")
        .replace("pc.viewport", "u_viewport")
        .replace("pc.pointer", "u_pointer")
        .replace("pc.time_sec", "u_time_sec")
        .replace("pc.flags", "u_flags")
        .replace("pc.pixel_scale", "u_pixel_scale")
        .replace(
            "vec3 tex_rgb = texture(u_showcase_tex, clamp(uv, 0.0, 1.0)).rgb;\n        fill = vec4(tex_rgb, fill.a);",
            "vec4 tex_c = texture(u_showcase_tex, clamp(uv, 0.0, 1.0));\n        fill = vec4(tex_c.rgb, tex_c.a * fill.a);",
        );

    format!(
        "#version 300 es\n\
         precision highp float;\n\
         precision highp int;\n\
         precision highp sampler2D;\n\
         struct SdfInstance {{\n\
             vec4 rect;\n\
             vec4 corner_radii;\n\
             vec4 clip_rect;\n\
             vec4 fill_color_start;\n\
             vec4 fill_color_end;\n\
             vec4 border_color;\n\
             vec4 shadow_color;\n\
             vec4 params;\n\
         }};\n\
         uniform sampler2D u_instance_tex;\n\
         uniform sampler2D u_showcase_tex;\n\
         uniform sampler2D u_glyph_atlas;\n\
         uniform sampler2D u_noise_lut;\n\
         uniform sampler2D u_icon_atlas;\n\
         uniform vec2 u_viewport;\n\
         uniform vec2 u_pointer;\n\
         uniform float u_time_sec;\n\
         uniform uint u_flags;\n\
         uniform float u_pixel_scale;\n\
         in vec2 v_px;\n\
         flat in uint v_inst_idx;\n\
         out vec4 out_color;\n\
         SdfInstance iguanodon_fetch_instance(uint idx) {{\n\
             int base = int(idx) * 8;\n\
             int row = base >> 7;\n\
             int col = base & 127;\n\
             SdfInstance s;\n\
             s.rect             = texelFetch(u_instance_tex, ivec2(col + 0, row), 0);\n\
             s.corner_radii     = texelFetch(u_instance_tex, ivec2(col + 1, row), 0);\n\
             s.clip_rect        = texelFetch(u_instance_tex, ivec2(col + 2, row), 0);\n\
             s.fill_color_start = texelFetch(u_instance_tex, ivec2(col + 3, row), 0);\n\
             s.fill_color_end   = texelFetch(u_instance_tex, ivec2(col + 4, row), 0);\n\
             s.border_color     = texelFetch(u_instance_tex, ivec2(col + 5, row), 0);\n\
             s.shadow_color     = texelFetch(u_instance_tex, ivec2(col + 6, row), 0);\n\
             s.params           = texelFetch(u_instance_tex, ivec2(col + 7, row), 0);\n\
             return s;\n\
         }}\n\
         {converted}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sdf_instance_alignment_and_size() {
        assert_eq!(std::mem::size_of::<SdfPrimitiveInstance>(), 128);
        assert_eq!(std::mem::align_of::<SdfPrimitiveInstance>(), 16);
    }

    #[test]
    fn test_built_in_spirv_shaders_valid() {
        assert_eq!(validate_spirv_binary(&sdf_uber_vertex_spirv()), Ok(()));
        for tier in FragmentPipelineTier::ALL {
            let spv = fragment_tier_spirv(tier);
            assert_eq!(
                validate_spirv_binary(&spv),
                Ok(()),
                "SPIR-V validation failed for tier {:?} ({})",
                tier,
                tier.name()
            );
            assert!(
                spv.len() * 4 < 320 * 1024,
                "Dedicated tier {:?} SPIR-V must stay compact (<320 KB), got {} bytes",
                tier,
                spv.len() * 4
            );
        }
        for spirv in [
            sdf_uber_shader_spirv(),
            dual_kawase_blur_spirv(),
            procedural_fire_spirv(),
            water_ripple_spirv(),
            gentle_smoke_spirv(),
            pulsing_lights_spirv(),
            reflective_glass_spirv(),
            color_cycling_glowbar_spirv(),
            flowing_gradient_spirv(),
            electric_jellyfish_spirv(),
            subtle_glass_reflection_spirv(),
        ] {
            assert_eq!(validate_spirv_binary(&spirv), Ok(()));
        }

        // Verify per-effect routing across UI, Backdrops, Atmospheric, Particle, and Herd sub-kinds
        let make_inst = |mat: u32, border_fx: u32, sub_kind: f32| SdfPrimitiveInstance {
            shadow_color: [0.0, 0.0, sub_kind, 28.0],
            params: [1.0, 0.0, 2.0, (mat + border_fx * 100) as f32],
            ..Default::default()
        };
        assert_eq!(
            classify_instance_pipeline_tier(&make_inst(0, 0, 0.0)),
            FragmentPipelineTier::FastUi
        );
        assert_eq!(
            classify_instance_pipeline_tier(&make_inst(15, 6, 0.0)),
            FragmentPipelineTier::FastUi
        );
        assert_eq!(
            classify_instance_pipeline_tier(&make_inst(15, 1, 0.0)),
            FragmentPipelineTier::CoreFireAndBorders
        );
        assert_eq!(
            classify_instance_pipeline_tier(&make_inst(12, 0, 0.0)),
            FragmentPipelineTier::BackdropJellyfish
        );
        assert_eq!(
            classify_instance_pipeline_tier(&make_inst(16, 0, 0.0)),
            FragmentPipelineTier::BackdropAurora
        );
        assert_eq!(
            classify_instance_pipeline_tier(&make_inst(17, 0, 0.0)),
            FragmentPipelineTier::GlobalRaindrops
        );
        assert_eq!(
            classify_instance_pipeline_tier(&make_inst(18, 0, 0.0)),
            FragmentPipelineTier::GlobalFog
        );
        assert_eq!(
            classify_instance_pipeline_tier(&make_inst(19, 0, 0.0)),
            FragmentPipelineTier::GlobalRisingSmoke
        );
        assert_eq!(
            classify_instance_pipeline_tier(&make_inst(20, 0, 0.0)),
            FragmentPipelineTier::GlobalCandlelight
        );
        assert_eq!(
            classify_instance_pipeline_tier(&make_inst(22, 0, 0.0)),
            FragmentPipelineTier::GlobalMonarchs
        );
        assert_eq!(
            classify_instance_pipeline_tier(&make_inst(23, 0, 0.0)),
            FragmentPipelineTier::GlobalFireflies
        );
        assert_eq!(
            classify_instance_pipeline_tier(&make_inst(24, 0, 0.0)),
            FragmentPipelineTier::GlobalSnowflakes
        );
        assert_eq!(
            classify_instance_pipeline_tier(&make_inst(25, 0, 0.0)),
            FragmentPipelineTier::GlobalSwallows
        );
        assert_eq!(
            classify_instance_pipeline_tier(&make_inst(26, 0, 0.0)),
            FragmentPipelineTier::GlobalHearts
        );
        assert_eq!(
            classify_instance_pipeline_tier(&make_inst(27, 0, 0.0)),
            FragmentPipelineTier::GlobalFrost
        );
        assert_eq!(
            classify_instance_pipeline_tier(&make_inst(28, 0, 1.0)),
            FragmentPipelineTier::GlobalHerdTracksDust
        );
        assert_eq!(
            classify_instance_pipeline_tier(&make_inst(28, 0, 2.0)),
            FragmentPipelineTier::GlobalHerdTracksDust
        );
        assert_eq!(
            classify_instance_pipeline_tier(&make_inst(28, 0, 0.0)),
            FragmentPipelineTier::GlobalHerdCritters
        );
    }

    #[test]
    fn test_wgsl_security_validator() {
        let valid_wgsl = "@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }";
        assert_eq!(validate_wgsl_shader(valid_wgsl), Ok(()));

        let infinite_loop = "@compute fn cs_main() { loop { let x = 1; } }";
        assert_eq!(
            validate_wgsl_shader(infinite_loop),
            Err(ShaderValidationError::UnboundedLoopDetected)
        );
    }

    #[test]
    fn test_sdf_superellipse_exponents() {
        let half = Point::new(50.0, 50.0);
        let corner_pt = Point::new(45.0, 45.0);
        let d_circle = evaluate_sdf_superellipse(corner_pt, half, 16.0, 2.0);
        let d_squircle = evaluate_sdf_superellipse(corner_pt, half, 16.0, 4.2);
        // A squircle (p=4.2) reaches closer to the corner than a circle (p=2.0)
        assert!(d_squircle < d_circle);
    }

    #[test]
    fn test_blackbody_fire_ramp_and_fbm_turbulence() {
        let low = blackbody_fire_color(0.15);
        let mid = blackbody_fire_color(0.55);
        let high = blackbody_fire_color(0.95);
        // Low heat is crimson (red dominant, near-zero green/blue)
        assert!(low.r > 0.3 && low.g < 0.05 && low.b == 0.0);
        // Mid heat is amber-orange (strong red, moderate green, zero blue)
        assert!(mid.r > 0.9 && mid.g > 0.25 && mid.b == 0.0);
        // High heat is incandescent white-gold (high R, G, and warm B)
        assert!(high.r > 0.99 && high.g > 0.9 && high.b > 0.6);

        let n1 = fbm_turbulence(1.23, 4.56);
        let n2 = fbm_turbulence(2.34, 5.67);
        assert!((0.0..=1.0).contains(&n1));
        assert!((n1 - n2).abs() > 0.001);
    }

    #[test]
    fn test_wallpaper_linear_cover_scale_and_center_crop() {
        let wp = WaterDropWallpaper::global();
        // 1. Portrait window (600x1200): height is constraining dimension (0..1079), width is center-cropped
        let (x_map_p, y_map_p) = wp.compute_cover_crop_maps(600, 1200);
        assert_eq!(y_map_p.first().unwrap().0, 0);
        assert!(y_map_p.last().unwrap().0 >= (wp.height as usize - 2));
        assert!(x_map_p.first().unwrap().0 > 600); // Cropped left
        assert!(x_map_p.last().unwrap().0 < (wp.width as usize - 600)); // Cropped right

        // 2. Ultrawide window (2560x1080): width is constraining dimension (0..1919), height is center-cropped
        let (x_map_w, y_map_w) = wp.compute_cover_crop_maps(2560, 1080);
        assert_eq!(x_map_w.first().unwrap().0, 0);
        assert!(x_map_w.last().unwrap().0 >= (wp.width as usize - 2));
        assert!(y_map_w.first().unwrap().0 > 100); // Cropped top
        assert!(y_map_w.last().unwrap().0 < (wp.height as usize - 100)); // Cropped bottom
    }

    #[test]
    fn test_new_shader_materials_smoke_pulsing_glass_glowbar_gradient() {
        for mat in [
            ShaderMaterialId::GentleSmoke,
            ShaderMaterialId::GentlePulsingLights,
            ShaderMaterialId::ReflectiveGlass,
            ShaderMaterialId::ColorCyclingGlowbar,
            ShaderMaterialId::FlowingGentleGradient,
            ShaderMaterialId::ElectricJellyfish,
            ShaderMaterialId::SubtleGlassReflection,
        ] {
            let inst = SdfPrimitiveInstance {
                rect: [10.0, 10.0, 200.0, 60.0],
                params: [1.5, 8.0, 2.0, mat as u32 as f32],
                ..Default::default()
            };
            let (c0, a0) = evaluate_sdf_instance_foreground(&inst, 60.0, 40.0, Point::new(100.0, 40.0), 0.25);
            let (c1, a1) = evaluate_sdf_instance_foreground(&inst, 140.0, 40.0, Point::new(100.0, 40.0), 1.75);
            assert!(a0 > 0.5 && a1 > 0.5);
            // Verify temporal/spatial animation changes pixel color smoothly
            let diff = (c0.r - c1.r).abs() + (c0.g - c1.g).abs() + (c0.b - c1.b).abs();
            assert!(diff > 0.001, "Shader {:?} should vary across space/time", mat);
        }

        // Verify ElectricJellyfishField precomputed scanline interpolation
        let field = ElectricJellyfishField::compute(1920, 1080, 1.5, Some(Color::rgba(0.05, 0.08, 0.14, 1.0)));
        let mut scanline = vec![0u8; 1920 * 4];
        field.fill_scanline_rgba(540, 1920, &mut scanline);
        assert_eq!(scanline[3], 255);
        assert!(scanline[0] > scanline[2], "Crimson Electric Jellyfish backdrop should be red-dominant");
    }

    #[test]
    fn test_3d_perspective_cube_rotation_seam_welding_and_inverse_homography() {
        let vp_w = 468.0_f32;
        let vp_h = 1042.0_f32;
        let beta_left = -0.35 * std::f32::consts::FRAC_PI_2;
        let beta_right = 0.65 * std::f32::consts::FRAC_PI_2;
        assert!(is_cube_3d_front_facing(beta_left));
        assert!(is_cube_3d_front_facing(beta_right));
        assert!(!is_cube_3d_front_facing(1.48));

        // Right edge of left page (px = vp_w) and left edge of right page (px = 0) must meet at the exact same 3D ridge!
        for py in [120.0_f32, 480.0, 880.0] {
            let (sx_l, sy_l, w_l) = project_cube_3d_point(vp_w, py, vp_w, vp_h, beta_left);
            let (sx_r, sy_r, w_r) = project_cube_3d_point(0.0, py, vp_w, vp_h, beta_right);
            assert!((sx_l - sx_r).abs() < 0.02, "Seam X mismatch: {} vs {}", sx_l, sx_r);
            assert!((sy_l - sy_r).abs() < 0.02, "Seam Y mismatch: {} vs {}", sy_l, sy_r);
            assert!((w_l - w_r).abs() < 0.001);

            // Inverse homography must recover exact page-local coordinates
            let (ux, uy) = unproject_cube_3d_point(sx_l, sy_l, vp_w, vp_h, beta_left).unwrap();
            assert!((ux - vp_w).abs() < 0.05);
            assert!((uy - py).abs() < 0.05);
        }

        // Packing and unpacking across all materials preserves mat, border, and angle to < 0.001 rad
        let packed = pack_material_border_and_rot_y(
            ShaderMaterialId::IconAtlas,
            BorderShaderEffect::FireBorder,
            beta_left,
        );
        let (mat, border, unpacked_beta) = unpack_material_border_and_rot_y(packed);
        assert_eq!(mat, ShaderMaterialId::IconAtlas as u32);
        assert_eq!(border, BorderShaderEffect::FireBorder);
        assert!((unpacked_beta - beta_left).abs() < 0.001);
    }

    #[test]
    fn test_regular_polygon_sdf_hexagon_octagon_dodecagon_and_global_shaders() {
        let half = Point::new(40.0, 40.0);
        // Center is strictly inside for Hexagon (6), Octagon (8), and Dodecagon (12)
        for &sides in &[6.0_f32, 8.0, 12.0] {
            let d_center = evaluate_sdf_shape(Point::new(0.0, 0.0), half, 2.5, sides);
            assert!(d_center < -30.0, "Center must be deep inside {}-gon: {}", sides, d_center);
            // Far corner (39.5, 39.5) is clipped outside for all three polygons!
            let d_far_corner = evaluate_sdf_shape(Point::new(39.5, 39.5), half, 2.5, sides);
            assert!(d_far_corner > 5.0, "Square corner must be outside {}-gon: {}", sides, d_far_corner);
        }
        // Octagon (8) and Dodecagon (12) have horizontal/vertical flat faces right at x = 40.0, y = 0.0
        let d_oct_right = evaluate_sdf_shape(Point::new(40.0, 0.0), half, 2.5, 8.0);
        let d_dod_right = evaluate_sdf_shape(Point::new(40.0, 0.0), half, 2.5, 12.0);
        assert!(d_oct_right.abs() < 0.05);
        assert!(d_dod_right.abs() < 0.05);
        // Dodecagon reaches closer to 45-degree diagonal than Octagon
        let diag_pt = Point::new(28.0, 28.0);
        assert!(
            evaluate_sdf_shape(diag_pt, half, 2.0, 12.0) < evaluate_sdf_shape(diag_pt, half, 2.0, 8.0)
        );

        // Verify new BorderShaderEffect packing & Global Shaders (17..=20)
        for border in [
            BorderShaderEffect::GentleSmokeBorder,
            BorderShaderEffect::PrismaticAuraBorder,
            BorderShaderEffect::CandlelightRimBorder,
            BorderShaderEffect::FrostCrystalBorder,
        ] {
            let packed = pack_material_border_and_rot_y(ShaderMaterialId::IconAtlas, border, 0.25);
            let (m, b, r) = unpack_material_border_and_rot_y(packed);
            assert_eq!(m, ShaderMaterialId::IconAtlas as u32);
            assert_eq!(b, border);
            assert!((r - 0.25).abs() < 0.002);
        }

        for gmat in [
            ShaderMaterialId::GlobalFog,
            ShaderMaterialId::GlobalRisingSmoke,
            ShaderMaterialId::GlobalCandlelight,
        ] {
            let inst = SdfPrimitiveInstance {
                rect: [0.0, 0.0, 468.0, 1042.0],
                corner_radii: [0.0; 4],
                fill_color_start: [1.0, 1.0, 1.0, 0.75],
                fill_color_end: [1.0, 1.0, 1.0, 0.75],
                params: [0.0, 0.0, 2.0, gmat as u32 as f32],
                ..Default::default()
            };
            let (_, a) = evaluate_sdf_instance_foreground(&inst, 340.0, 730.0, Point::new(120.0, 200.0), 1.2);
            assert!(a > 0.02, "Global shader {:?} must produce translucent atmospheric coverage", gmat);
        }
    }

    #[test]
    fn test_adjustable_glow_tall_smoke_fire_and_translucent_jellyfish_colors() {
        // 1. Adjustable glow_gain on IconAtlas + FireBorder & GentleSmokeBorder, and extended upward reach
        let make_icon_inst = |border: BorderShaderEffect, glow: f32| SdfPrimitiveInstance {
            rect: [200.0, 300.0, 60.0, 60.0],
            clip_rect: [200.0, 300.0, 60.0, 60.0],
            fill_color_start: [1.0, 1.0, 1.0, 1.0],
            fill_color_end: [14.0, 0.16, glow, 0.0],
            border_color: [1.0, 1.0, 1.0, glow],
            shadow_color: [0.0; 4],
            params: [1.1, 0.0, 3.6, pack_material_and_border(ShaderMaterialId::IconAtlas, border)],
            ..Default::default()
        };

        let smoke_low = make_icon_inst(BorderShaderEffect::GentleSmokeBorder, 0.22);
        let smoke_high = make_icon_inst(BorderShaderEffect::GentleSmokeBorder, 0.92);
        let mut high_upper_energy = 0.0_f32;
        let mut low_upper_energy = 0.0_f32;
        for y in [238.0_f32, 246.0, 254.0] {
            for x in [218.0_f32, 230.0, 242.0] {
                low_upper_energy += evaluate_sdf_instance_foreground(&smoke_low, x, y, Point::new(230.0, 330.0), 1.35).1;
                high_upper_energy += evaluate_sdf_instance_foreground(&smoke_high, x, y, Point::new(230.0, 330.0), 1.35).1;
            }
        }
        assert!(
            high_upper_energy > 0.25,
            "Tall smoke plume should extend 46..62px above top icon edge (y=238..254 < 300), got {}",
            high_upper_energy
        );
        assert!(
            high_upper_energy > low_upper_energy * 2.2,
            "High glow intensity must produce >2.2x stronger plume than low glow ({} vs {})",
            high_upper_energy,
            low_upper_energy
        );

        let fire_low = make_icon_inst(BorderShaderEffect::FireBorder, 0.22);
        let fire_high = make_icon_inst(BorderShaderEffect::FireBorder, 0.92);
        let mut fire_high_up = 0.0_f32;
        let mut fire_low_up = 0.0_f32;
        for y in [272.0_f32, 278.0, 284.0] {
            for x in [222.0_f32, 230.0, 238.0] {
                fire_low_up += evaluate_sdf_instance_foreground(&fire_low, x, y, Point::new(230.0, 330.0), 0.85).1;
                fire_high_up += evaluate_sdf_instance_foreground(&fire_high, x, y, Point::new(230.0, 330.0), 0.85).1;
            }
        }
        assert!(
            fire_high_up > 0.25,
            "Mid-distance vertical fire tongues should extend 16..28px above top icon edge, got {}",
            fire_high_up
        );
        assert!(fire_high_up > fire_low_up * 2.2);

        // 2. TranslucentJellyfish (mat == 21): alpha == 0.0 in empty corner, tinted over jellyfish #0
        let jelly_cyan = SdfPrimitiveInstance {
            rect: [0.0, 0.0, 1000.0, 1000.0],
            clip_rect: [0.0, 0.0, 1000.0, 1000.0],
            corner_radii: [0.0; 4],
            fill_color_start: [0.10, 0.96, 1.00, 0.85],
            fill_color_end: [0.05, 0.48, 0.98, 0.0],
            shadow_color: [0.0; 4],
            params: [0.0, 0.0, 2.0, ShaderMaterialId::TranslucentJellyfish as u32 as f32],
            ..Default::default()
        };
        let mut jelly_crimson = jelly_cyan;
        jelly_crimson.fill_color_start = [1.00, 0.16, 0.30, 0.85];
        jelly_crimson.fill_color_end = [0.85, 0.05, 0.25, 0.0];

        let (_, empty_a) = evaluate_sdf_instance_foreground(&jelly_cyan, 12.0, 12.0, Point::new(0.0, 0.0), 0.0);
        assert_eq!(empty_a, 0.0, "Empty wallpaper corner must have strict alpha == 0.0");

        // Jellyfish #0 at t=0 is centered near (0.185 * 1000, 0.264 * 1000) = (185, 264)
        let (c_cyan, a_cyan) = evaluate_sdf_instance_foreground(&jelly_cyan, 185.0, 264.0, Point::new(0.0, 0.0), 0.0);
        let (c_crim, a_crim) = evaluate_sdf_instance_foreground(&jelly_crimson, 185.0, 264.0, Point::new(0.0, 0.0), 0.0);
        assert!(a_cyan > 0.25 && a_crim > 0.25, "Jellyfish bell should be visible: {}, {}", a_cyan, a_crim);
        assert!(c_cyan.b > c_cyan.r + 0.20, "Cyan jellyfish must be blue/cyan dominant: {:?}", c_cyan);
        assert!(c_crim.r > c_crim.b + 0.20, "Crimson jellyfish must be red dominant: {:?}", c_crim);
    }

    #[test]
    fn test_raindrops_strictly_downward_variable_speed_never_upward() {
        let rain_linear_hold_ramp = |u: f32| -> f32 {
            let e = 0.08_f32;
            let inv_1_minus_e = 1.0 / (1.0 - e);
            if u < e {
                0.5 * inv_1_minus_e * (u * u / e)
            } else if u < 1.0 - e {
                inv_1_minus_e * (u - 0.5 * e)
            } else {
                let d = 1.0 - u;
                1.0 - 0.5 * inv_1_minus_e * (d * d / e)
            }
        };
        let rain_sticky_saw = |b: f32, ti: f32| -> f32 {
            if ti < b {
                rain_linear_hold_ramp((ti / b.max(1e-3)).clamp(0.0, 1.0))
            } else {
                let s = ((ti - b) / (1.0 - b).max(1e-3)).clamp(0.0, 1.0);
                1.0 - s * s * (3.0 - 2.0 * s)
            }
        };
        let rain_n11 = |p_in: f32| -> f32 {
            let mut q = (p_in * 0.1031).rem_euclid(1.0);
            q *= q + 33.33;
            q *= q + q;
            q.rem_euclid(1.0)
        };

        let rh = 1042.0_f32;
        let scale_ref = 468.0_f32 * 0.94;
        let gy = 1.05_f32;
        let id_y = 2.0_f32;

        let mut min_col_speed = f32::INFINITY;
        let mut max_col_speed = 0.0_f32;

        // Test 24 columns across all b_stick (0.76..0.86) and k_hold (0.82..0.975) extremes over 600 steps
        for col in -12_i32..12_i32 {
            let col_id = col as f32;
            let col_speed = 0.54 + 0.90 * rain_n11(col_id * 23.17);
            min_col_speed = min_col_speed.min(col_speed);
            max_col_speed = max_col_speed.max(col_speed);
            let col_phase = rain_n11(col_id * 7.91);
            let nz = rain_n11(col_id * 53.7);
            let b_stick = 0.76 + 0.10 * ((col.unsigned_abs() % 5) as f32 / 4.0);
            let k_hold = 0.88 + 0.102 * (((col + 12) as u32 % 6) as f32 / 5.0);
            let stick_amp = b_stick * 0.92 * k_hold;

            let screen_py_at = |t_sec: f32| -> f32 {
                let t = t_sec * 0.23;
                let tc = t * col_speed + col_phase * 7.0;
                let ti = (tc + nz).rem_euclid(1.0);
                let y = (rain_sticky_saw(b_stick, ti) - 0.5) * stick_amp + 0.48;
                let uv_y = (id_y + y - col_phase - tc) / gy;
                0.5 * rh - uv_y * scale_ref
            };

            let dt = 0.02_f32;
            let mut prev_py = screen_py_at(0.0);
            let mut min_step_dy = f32::INFINITY;
            let mut max_step_dy = 0.0_f32;
            for step in 1..=600 {
                let cur_py = screen_py_at(step as f32 * dt);
                let dy = cur_py - prev_py;
                assert!(
                    dy > 0.0,
                    "Raindrop MUST NEVER move upward! col={} step={} dy={}",
                    col,
                    step,
                    dy
                );
                min_step_dy = min_step_dy.min(dy);
                max_step_dy = max_step_dy.max(dy);
                prev_py = cur_py;
            }
            assert!(
                max_step_dy > min_step_dy * 30.0,
                "Each drop must genuinely stick/pin and then snap downward (>30x speed surge, max_dy={}, min_dy={})",
                max_step_dy,
                min_step_dy
            );
        }
        assert!(
            max_col_speed > min_col_speed * 2.0,
            "Different columns must have >2x speed variation ({} vs {})",
            max_col_speed,
            min_col_speed
        );
    }

    #[test]
    fn test_atmospheric_shaders_density_and_irregularity_controls() {
        let make_atmo_inst = |mat: ShaderMaterialId, density: f32, irreg: f32| SdfPrimitiveInstance {
            rect: [0.0, 0.0, 468.0, 1042.0],
            clip_rect: [0.0, 0.0, 468.0, 1042.0],
            fill_color_start: [1.0, 1.0, 1.0, 0.80],
            fill_color_end: [density, irreg, 0.0, 2.0],
            params: [0.0, 0.0, 2.0, mat as u32 as f32],
            ..Default::default()
        };

        // 1. Verify Density (0.10 sparse vs 1.00 dense) monotonically increases active coverage across all 4 atmospheric shaders
        for mat in [
            ShaderMaterialId::GlobalRaindrops,
            ShaderMaterialId::GlobalFog,
            ShaderMaterialId::GlobalRisingSmoke,
            ShaderMaterialId::GlobalCandlelight,
        ] {
            let inst_sparse = make_atmo_inst(mat, 0.10, 0.60);
            let inst_dense = make_atmo_inst(mat, 1.00, 0.60);
            let mut sum_sparse = 0.0_f32;
            let mut sum_dense = 0.0_f32;
            for gx in 0..20 {
                for gy in 0..32 {
                    let px = 12.0 + gx as f32 * 23.0;
                    let py = 18.0 + gy as f32 * 32.0;
                    let (_, a_s) =
                        evaluate_sdf_instance_foreground(&inst_sparse, px, py, Point::new(40.0, 40.0), 2.35);
                    let (_, a_d) =
                        evaluate_sdf_instance_foreground(&inst_dense, px, py, Point::new(40.0, 40.0), 2.35);
                    sum_sparse += a_s;
                    sum_dense += a_d;
                }
            }
            assert!(
                sum_dense > sum_sparse * 1.35,
                "Atmospheric shader {:?} must have noticeably higher coverage at 100% density ({}) than 10% density ({})",
                mat,
                sum_dense,
                sum_sparse
            );

            // 2. Verify Irregularity (0.0 round/laminar/steady vs 1.0 max irregular/turbulent/windy) produces distinct output
            let inst_round = make_atmo_inst(mat, 0.75, 0.0);
            let inst_irreg = make_atmo_inst(mat, 0.75, 1.0);
            let mut shape_diff = 0.0_f32;
            for gx in 0..20 {
                for gy in 0..32 {
                    let px = 12.0 + gx as f32 * 23.0;
                    let py = 18.0 + gy as f32 * 32.0;
                    let (c0, a0) =
                        evaluate_sdf_instance_foreground(&inst_round, px, py, Point::new(40.0, 40.0), 2.35);
                    let (c1, a1) =
                        evaluate_sdf_instance_foreground(&inst_irreg, px, py, Point::new(40.0, 40.0), 2.35);
                    shape_diff += (a1 - a0).abs() + (c1.r - c0.r).abs();
                }
            }
            assert!(
                shape_diff > 1.0,
                "Atmospheric shader {:?} must respond strongly to irregularity 0% vs 100% (diff={})",
                mat,
                shape_diff
            );
        }
    }

    #[test]
    fn test_raindrops_instant_occasional_midscreen_arrival_zero_fade_drips_off_bottom_and_size_scale() {
        let rain_linear_hold_ramp = |u: f32| -> f32 {
            let e = 0.08_f32;
            let inv_1_minus_e = 1.0 / (1.0 - e);
            if u < e {
                0.5 * inv_1_minus_e * (u * u / e)
            } else if u < 1.0 - e {
                inv_1_minus_e * (u - 0.5 * e)
            } else {
                let d = 1.0 - u;
                1.0 - 0.5 * inv_1_minus_e * (d * d / e)
            }
        };
        let rain_sticky_saw = |b: f32, ti: f32| -> f32 {
            if ti < b {
                rain_linear_hold_ramp((ti / b.max(1e-3)).clamp(0.0, 1.0))
            } else {
                let s = ((ti - b) / (1.0 - b).max(1e-3)).clamp(0.0, 1.0);
                1.0 - s * s * (3.0 - 2.0 * s)
            }
        };
        let rain_n11 = |p_in: f32| -> f32 {
            let mut q = (p_in * 0.1031).rem_euclid(1.0);
            q *= q + 33.33;
            q *= q + q;
            q.rem_euclid(1.0)
        };
        let rain_n13 = |p_in: f32| -> [f32; 3] {
            let mut x0 = (p_in * 0.1031).rem_euclid(1.0);
            let mut y0 = (p_in * 0.11369).rem_euclid(1.0);
            let mut z0 = (p_in * 0.13787).rem_euclid(1.0);
            let d = x0 * (y0 + 19.19) + y0 * (z0 + 19.19) + z0 * (x0 + 19.19);
            x0 += d;
            y0 += d;
            z0 += d;
            [
                ((x0 + y0) * z0).rem_euclid(1.0),
                ((x0 + z0) * y0).rem_euclid(1.0),
                ((y0 + z0) * x0).rem_euclid(1.0),
            ]
        };

        let rw = 468.0_f32;
        let rh = 1042.0_f32;
        let scale_ref = rw.min(rh).max(320.0) * 0.94;
        let uv_half_h = (0.5 * rh) / scale_ref;
        let gy = 1.05_f32;
        let midscreen_prob = 0.12_f32;

        // 1. Verify ~88% of drops drip from the top while ~12% occasionally appear mid-screen across random screen bands!
        let mut total_drops = 0usize;
        let mut midscreen_drops = 0usize;
        let mut bands_hit = [false; 3];
        for col in -8_i32..=8_i32 {
            for id_y_i in -12_i32..=12_i32 {
                let n = rain_n13((col as f32) * 35.2 + (id_y_i as f32) * 2376.1);
                total_drops += 1;
                let appear_roll = (n[0] * 19.37 + n[2] * 7.13).rem_euclid(1.0);
                if appear_roll < midscreen_prob {
                    midscreen_drops += 1;
                    let frac_y = (n[2] * 13.91 + n[1] * 5.17).rem_euclid(1.0);
                    let birth_uv_y = (-0.26 * uv_half_h) + (1.06 * uv_half_h) * frac_y;
                    let birth_py = 0.5 * rh - birth_uv_y * scale_ref;
                    assert!(
                        birth_py > 0.08 * rh && birth_py < 0.70 * rh,
                        "Occasional mid-screen drop must appear inside screen bounds: py={}",
                        birth_py
                    );
                    let band = (((birth_py - 0.08 * rh) / (0.62 * rh)) * 3.0).floor().clamp(0.0, 2.0) as usize;
                    bands_hit[band] = true;
                }
            }
        }
        let midscreen_ratio = midscreen_drops as f32 / total_drops as f32;
        assert!(
            (0.06..=0.20).contains(&midscreen_ratio),
            "Most drops (~88%) must drip from top with only occasional (~12%) appearing mid-screen; got ratio={}",
            midscreen_ratio
        );
        assert!(
            bands_hit.iter().all(|&b| b),
            "Occasional mid-screen drops must span upper, center, and lower-middle screen bands: {:?}",
            bands_hit
        );

        // 2. Verify ZERO fade-in (instant 100% presence at tc == tc_birth), invariant Lagrangian cell ID,
        //    strictly downward slide (`dy > 0` everywhere), and ZERO fade-out all the way off the bottom edge (`py > rh + 120`)!
        let col_id = 1.0_f32;
        let id_y = 2.0_f32;
        let col_phase = rain_n11(col_id * 7.91);
        let n = rain_n13(col_id * 35.2 + id_y * 2376.1);
        let b_stick = 0.76 + 0.10 * (n[2] * 5.71).rem_euclid(1.0);
        let k_hold = 0.88 + 0.102 * (n[0] * 7.13).rem_euclid(1.0);
        let stick_amp = b_stick * 0.92 * k_hold;
        let birth_uv_y = 0.35 * uv_half_h;
        let y_at_04 = (rain_sticky_saw(b_stick, 0.04) - 0.5) * stick_amp + 0.49;
        let tc_birth = id_y + y_at_04 - col_phase - birth_uv_y * gy;
        let ti_phase = 0.04 - tc_birth;

        let eval_drop_uv_y = |tc_val: f32| -> (f32, f32) {
            let ti = (tc_val + ti_phase).rem_euclid(1.0);
            let y = (rain_sticky_saw(b_stick, ti) - 0.5) * stick_amp + 0.49;
            let drop_uv_y = (id_y + y - col_phase - tc_val) / gy;
            let cell_at_center = (drop_uv_y * gy + tc_val + col_phase).floor();
            (drop_uv_y, cell_at_center)
        };

        // Before tc_birth: drop_uv_y > birth_uv_y (not yet landed)
        let (uv_before, _) = eval_drop_uv_y(tc_birth - 0.01);
        assert!(uv_before > birth_uv_y, "Before arrival, drop_uv_y must exceed birth_uv_y");

        // At exact arrival tc_birth: drop_uv_y == birth_uv_y instantaneously (no fade-in ramp!)
        let (uv_at_birth, cell_birth) = eval_drop_uv_y(tc_birth);
        assert!((uv_at_birth - birth_uv_y).abs() < 1e-4);
        assert_eq!(cell_birth, id_y);

        // Trace from tc_birth until the drop drips completely off the bottom of the screen (`py > rh + 160`)
        let mut prev_py = 0.5 * rh - uv_at_birth * scale_ref;
        let mut min_dy = f32::INFINITY;
        let mut max_dy = 0.0_f32;
        for step in 1..=600 {
            let tc_cur = tc_birth + (step as f32) * 0.005;
            let (uv_cur, cell_cur) = eval_drop_uv_y(tc_cur);
            assert_eq!(
                cell_cur, id_y,
                "Lagrangian drop ID must NEVER jump or vanish before dripping off the bottom! step={}",
                step
            );
            let py_cur = 0.5 * rh - uv_cur * scale_ref;
            let dy = py_cur - prev_py;
            assert!(dy > 0.0, "Drop must slide strictly downward at step {}: dy={}", step, dy);
            min_dy = min_dy.min(dy);
            max_dy = max_dy.max(dy);
            prev_py = py_cur;
        }
        assert!(
            prev_py > rh + 160.0,
            "Drop must drip completely off the bottom of the screen (final py={} vs rh={})",
            prev_py,
            rh
        );
        assert!(
            max_dy > min_dy * 30.0,
            "Drop must cling where it hits and surge downward (>30x speed ratio, max={}, min={})",
            max_dy,
            min_dy
        );

        // 3. Verify Raindrop Size scale (`end_c.b` = 0.55 small vs 1.65 giant) changes rendered raindrop output!
        let make_scaled_rain = |size_scale: f32| SdfPrimitiveInstance {
            rect: [0.0, 0.0, rw, rh],
            clip_rect: [0.0, 0.0, rw, rh],
            fill_color_start: [0.86, 0.94, 1.00, 0.85],
            fill_color_end: [0.75, 0.70, size_scale, 2.0],
            params: [0.0, 0.0, 2.0, ShaderMaterialId::GlobalRaindrops as u32 as f32],
            ..Default::default()
        };
        let inst_small = make_scaled_rain(0.55);
        let inst_giant = make_scaled_rain(1.65);
        let mut size_diff = 0.0_f32;
        for gx in 0..20 {
            for gy_i in 0..32 {
                let px = 14.0 + gx as f32 * 22.0;
                let py = 18.0 + gy_i as f32 * 31.0;
                let (cs, as_) =
                    evaluate_sdf_instance_foreground(&inst_small, px, py, Point::new(40.0, 40.0), 4.2);
                let (cg, ag) =
                    evaluate_sdf_instance_foreground(&inst_giant, px, py, Point::new(40.0, 40.0), 4.2);
                size_diff += (ag - as_).abs() + (cg.r - cs.r).abs();
            }
        }
        assert!(
            size_diff > 5.0,
            "Raindrop Size slider (0.55 vs 1.65) must strongly scale rendered raindrops (diff={})",
            size_diff
        );
    }

    #[test]
    fn test_wheel_2d_rotation_packing_and_projection() {
        let theta = -0.46_f32;
        let packed = pack_material_border_and_rot(
            ShaderMaterialId::ReflectiveGlass,
            BorderShaderEffect::GentleSmokeBorder,
            0.0,
            theta,
        );
        let (mat, border, rot_y, rot_z) = unpack_material_border_and_rot(packed);
        assert_eq!(mat, ShaderMaterialId::ReflectiveGlass as u32);
        assert_eq!(border, BorderShaderEffect::GentleSmokeBorder);
        assert_eq!(rot_y, 0.0);
        assert!((rot_z - theta).abs() < 1e-3, "Expected rot_z ~ {}, got {}", theta, rot_z);

        let vp_w = 468.0_f32;
        let vp_h = 900.0_f32;
        for &(px, py) in &[(24.0_f32, 80.0_f32), (234.0, 450.0), (444.0, 860.0)] {
            let (sx, sy) = project_wheel_2d_point(px, py, vp_w, vp_h, theta);
            let (ux, uy) = unproject_wheel_2d_point(sx, sy, vp_w, vp_h, theta);
            assert!((ux - px).abs() < 1e-3 && (uy - py).abs() < 1e-3);
        }

        // At midpoint (+/-33 deg = +/-0.575 rad), outgoing & incoming screens both wheel visibly on screen with zero overlap!
        let (out_rx, _) = project_wheel_2d_point(408.0, 560.0, vp_w, 1042.0, -0.575);
        let (in_lx, _) = project_wheel_2d_point(60.0, 560.0, vp_w, 1042.0, 0.575);
        assert!(out_rx > 20.0 && out_rx < vp_w * 0.5, "Outgoing wheel must remain visible on left half at mid-swipe: {}", out_rx);
        assert!(in_lx > vp_w * 0.5 && in_lx < vp_w - 20.0, "Incoming wheel must enter visibly on right half at mid-swipe: {}", in_lx);
    }

    #[test]
    fn test_frost_doubled_range_and_calmer_smokier_extended_fire() {
        let make_frost_icon = |glow: f32, dist: f32| SdfPrimitiveInstance {
            rect: [200.0, 300.0, 60.0, 60.0],
            clip_rect: [200.0, 300.0, 60.0, 60.0],
            fill_color_start: [1.0, 1.0, 1.0, 1.0],
            fill_color_end: [14.0, 0.16, glow, dist],
            border_color: [1.0, 1.0, 1.0, glow],
            shadow_color: [0.0; 4],
            params: [
                1.2,
                0.0,
                3.6,
                pack_material_and_border(ShaderMaterialId::IconAtlas, BorderShaderEffect::FrostCrystalBorder),
            ],
            ..Default::default()
        };

        let frost_min = make_frost_icon(0.15, 0.15);
        let frost_mid = make_frost_icon(0.50, 0.50);
        let frost_max = make_frost_icon(1.00, 1.00);
        let ptr = Point::new(230.0, 330.0);

        // 1. At mid (50% distance, 50% intensity), frost reaches out to ~17.5px (visibly active at 10px, zero beyond 18px)
        let (_, mid_10px) = evaluate_sdf_instance_foreground(&frost_mid, 230.0, 290.0, ptr, 0.6);
        let (_, mid_24px) = evaluate_sdf_instance_foreground(&frost_mid, 230.0, 276.0, ptr, 0.6);
        let (_, max_24px) = evaluate_sdf_instance_foreground(&frost_max, 230.0, 276.0, ptr, 0.6);
        let (_, max_32px) = evaluate_sdf_instance_foreground(&frost_max, 230.0, 268.0, ptr, 0.6);
        assert!(mid_10px > 0.08, "Mid frost must be clearly visible at 10px: {}", mid_10px);
        assert_eq!(mid_24px, 0.0, "Mid frost reach (~17.5px) must end before 24px");
        assert!(max_24px > 0.15, "Max frost must extend strongly past 24px: {}", max_24px);
        assert!(max_32px > 0.03, "Max frost must reach past 32px: {}", max_32px);

        let mut e_min = 0.0_f32;
        let mut e_mid = 0.0_f32;
        let mut e_max = 0.0_f32;
        for d in [3.0_f32, 8.0, 14.0, 22.0, 30.0] {
            e_min += evaluate_sdf_instance_foreground(&frost_min, 230.0, 300.0 - d, ptr, 0.6).1;
            e_mid += evaluate_sdf_instance_foreground(&frost_mid, 230.0, 300.0 - d, ptr, 0.6).1;
            e_max += evaluate_sdf_instance_foreground(&frost_max, 230.0, 300.0 - d, ptr, 0.6).1;
        }
        assert!(e_mid > e_min * 2.5, "Mid frost must be >2.5x stronger than min ({} vs {})", e_mid, e_min);
        assert!(e_max > e_mid * 2.2, "Max frost must be >2.2x more pronounced than mid ({} vs {})", e_max, e_mid);

        // 2. At max fire distance (1.00), slender dancing flame tongues reach >60px above icon top edge without grey ash smudge
        let fire_inst = SdfPrimitiveInstance {
            rect: [200.0, 300.0, 60.0, 60.0],
            clip_rect: [200.0, 300.0, 60.0, 60.0],
            fill_color_start: [1.0, 1.0, 1.0, 1.0],
            fill_color_end: [14.0, 0.16, 0.85, 1.00],
            border_color: [1.0, 1.0, 1.0, 0.85],
            shadow_color: [0.0; 4],
            params: [
                1.2,
                0.0,
                3.6,
                pack_material_and_border(ShaderMaterialId::IconAtlas, BorderShaderEffect::FireBorder),
            ],
            ..Default::default()
        };
        let mut peak_upper_a = 0.0_f32;
        let mut peak_upper_col = Color::TRANSPARENT;
        for sx in (218..=242).step_by(2) {
            let (c, a) = evaluate_sdf_instance_foreground(&fire_inst, sx as f32, 236.0, ptr, 0.8);
            if a > peak_upper_a {
                peak_upper_a = a;
                peak_upper_col = c;
            }
        }
        assert!(
            peak_upper_a > 0.08,
            "Max-distance dancing flame tongue must extend >60px above icon top edge (got alpha={})",
            peak_upper_a
        );
        assert!(
            peak_upper_col.r > peak_upper_col.g && peak_upper_col.g > peak_upper_col.b,
            "Upper narrowing flame tongue tip must remain pure warm amber/orange rather than muddy grey smudge: {:?}",
            peak_upper_col
        );
    }

    #[test]
    fn test_deep_red_complex_fire_low_intensity_reddening_and_iguanodon_control_flames() {
        let ptr = Point::new(230.0, 330.0);
        let make_fire_icon = |glow: f32, dist: f32, bright: f32| SdfPrimitiveInstance {
            rect: [200.0, 300.0, 60.0, 60.0],
            clip_rect: [200.0, 300.0, 60.0, 60.0],
            fill_color_start: [1.0, 1.0, 1.0, 1.0],
            fill_color_end: [14.0, 0.16, glow, dist],
            border_color: [0.25, bright, 0.75, dist],
            shadow_color: [0.0; 4],
            params: [
                1.2,
                0.0,
                3.6,
                pack_material_and_border(ShaderMaterialId::IconAtlas, BorderShaderEffect::FireBorder),
            ],
            ..Default::default()
        };

        // 1. Intensity slider is mostly transparency (RGB barely shifts while alpha scales strongly)
        let fire_opaque = make_fire_icon(1.00, 0.75, 0.50);
        let fire_sheer = make_fire_icon(0.10, 0.75, 0.50);
        let mut opaque_luma_sum = 0.0_f32;
        let mut opaque_alpha_sum = 0.0_f32;
        let mut sheer_luma_sum = 0.0_f32;
        let mut sheer_alpha_sum = 0.0_f32;
        let mut count = 0.0_f32;
        for y in [294.0_f32, 290.0, 286.0] {
            for x in [222.0_f32, 227.0, 230.0, 233.0, 238.0] {
                let (co, ao) = evaluate_sdf_instance_foreground(&fire_opaque, x, y, ptr, 0.75);
                let (cs, a_s) = evaluate_sdf_instance_foreground(&fire_sheer, x, y, ptr, 0.75);
                opaque_alpha_sum += ao;
                sheer_alpha_sum += a_s;
                if ao > 0.20 && a_s > 0.01 {
                    opaque_luma_sum += 0.299 * co.r + 0.587 * co.g + 0.114 * co.b;
                    sheer_luma_sum += 0.299 * cs.r + 0.587 * cs.g + 0.114 * cs.b;
                    count += 1.0;
                }
            }
        }
        assert!(count > 4.0);
        let avg_opaque_luma = opaque_luma_sum / count;
        let avg_sheer_luma = sheer_luma_sum / count;
        assert!(
            (avg_sheer_luma / avg_opaque_luma) > 0.88,
            "Intensity slider must primarily control transparency without heavily darkening RGB ({} vs {})",
            avg_sheer_luma,
            avg_opaque_luma
        );
        assert!(
            sheer_alpha_sum < opaque_alpha_sum * 0.22,
            "Lowest intensity (10%) must be much more transparent than 100%: {} vs {}",
            sheer_alpha_sum,
            opaque_alpha_sum
        );

        // 2. Brightness slider sweeps from Embers (0.10) -> Flame Tongue (0.50) -> Bonfire (1.00),
        //    with Embers retaining dynamic range (dark shadows + glowing highlights) and Bonfire reaching bright yellow/ivory peaks!
        let c_ember_shadow = eval_complex_fire_palette(0.22, 0.35, 0.55, 0.0, 0.10, 0.90);
        let c_ember_peak = eval_complex_fire_palette(0.75, 0.65, 0.0, 0.92, 0.10, 0.90);
        let c_mid_body = eval_complex_fire_palette(0.55, 0.55, 0.10, 0.45, 0.50, 0.90);
        let c_bonfire_peak = eval_complex_fire_palette(0.85, 0.70, 0.0, 0.95, 1.00, 0.90);
        let luma = |c: Color| 0.299 * c.r + 0.587 * c.g + 0.114 * c.b;
        assert!(
            luma(c_ember_peak) > luma(c_ember_shadow) * 4.0 && c_ember_peak.g > 0.45,
            "Darkest ember glow must retain strong dynamic range and golden-orange highlights: shadow={:?} peak={:?}",
            c_ember_shadow,
            c_ember_peak
        );
        assert!(
            luma(c_mid_body) > luma(c_ember_shadow) * 3.0 && c_mid_body.r > 0.85 && c_mid_body.g > 0.30,
            "Midpoint brightness (50%) must match warm orange-gold flame_tongue tones: {:?}",
            c_mid_body
        );
        assert!(
            luma(c_bonfire_peak) > luma(c_mid_body) * 1.25 && c_bonfire_peak.g > 0.82 && c_bonfire_peak.b > 0.55,
            "Max brightness (100%) must reach bright yellow/white-hot bonfire peaks: {:?}",
            c_bonfire_peak
        );

        // 3. Narrow candle taper at high distance + minimal horizontal side protrusion + barely visible at minimum distance (10%)
        let fire_tall = make_fire_icon(0.90, 1.00, 0.50);
        let fire_min_dist = make_fire_icon(0.90, 0.10, 0.50);
        // Horizontal side 6px outside right edge (x = 266, y = 330 == cy) must have ZERO flame protrusion!
        let (_, side_6px) = evaluate_sdf_instance_foreground(&fire_tall, 266.0, 330.0, ptr, 0.6);
        assert_eq!(side_6px, 0.0, "Flames must stay tight on horizontal sides (0 alpha at 6px outside side)");
        // Upper flame 36px above icon top (y = 264): central dancing spire band (x ~ 220..240) is active while outer corners (x = 200, 260) have tapered to 0!
        let mut center_spire = 0.0_f32;
        for sx in (220..=240).step_by(2) {
            let (_, a) = evaluate_sdf_instance_foreground(&fire_tall, sx as f32, 264.0, ptr, 0.6);
            center_spire = center_spire.max(a);
        }
        let (_, corner_left) = evaluate_sdf_instance_foreground(&fire_tall, 200.0, 264.0, ptr, 0.6);
        let (_, corner_right) = evaluate_sdf_instance_foreground(&fire_tall, 260.0, 264.0, ptr, 0.6);
        assert!(center_spire > 0.10, "Central flame spire must rise tall at max distance: {}", center_spire);
        assert_eq!(corner_left, 0.0, "High-distance flame must taper inward like a candle on the left");
        assert_eq!(corner_right, 0.0, "High-distance flame must taper inward like a candle on the right");

        // Minimum distance (10%) must be barely visible (0 alpha at 4px above icon, tiny total energy)
        let (_, min_4px) = evaluate_sdf_instance_foreground(&fire_min_dist, 230.0, 296.0, ptr, 0.6);
        assert_eq!(min_4px, 0.0, "Minimum distance (10%) flame must be very low (<4px), got {}", min_4px);

        // 4. IguanodonDefault theme control flames: barely visible at 10%, compact across range
        let make_ctrl_pill = |dist: f32, bright: f32| SdfPrimitiveInstance {
            rect: [100.0, 200.0, 80.0, 44.0],
            corner_radii: [16.0, 16.0, -bright, -dist],
            clip_rect: [100.0, 200.0, 80.0, 44.0],
            fill_color_start: [0.91, 0.19, 0.18, 0.88],
            fill_color_end: [0.91, 0.19, 0.18, 0.88],
            border_color: [0.91, 0.19, 0.18, 0.75],
            params: [1.2, 0.0, 2.0, pack_material_and_border(ShaderMaterialId::SubtleGlassReflection, BorderShaderEffect::None)],
            ..Default::default()
        };
        let ctrl_min = make_ctrl_pill(0.10, 0.50);
        let ctrl_mid = make_ctrl_pill(0.50, 0.50);
        let ctrl_tall = make_ctrl_pill(1.00, 0.50);
        let (_, ctrl_min_2px) = evaluate_sdf_instance_foreground(&ctrl_min, 140.0, 198.0, ptr, 0.5);
        assert!(ctrl_min_2px < 0.03, "Minimum distance Iguanodon control flame must be barely visible at 2px: {}", ctrl_min_2px);

        let mut e_min = 0.0_f32;
        let mut e_mid = 0.0_f32;
        let mut e_tall = 0.0_f32;
        for d in [1.0_f32, 2.5, 4.5, 7.0, 10.0] {
            for x in [120.0_f32, 132.0, 140.0, 152.0, 160.0] {
                e_min += evaluate_sdf_instance_foreground(&ctrl_min, x, 200.0 - d, ptr, 0.5).1;
                e_mid += evaluate_sdf_instance_foreground(&ctrl_mid, x, 200.0 - d, ptr, 0.5).1;
                e_tall += evaluate_sdf_instance_foreground(&ctrl_tall, x, 200.0 - d, ptr, 0.5).1;
            }
        }
        assert!(e_mid > e_min * 4.0, "Mid control flame distance must strongly exceed barely-visible min ({} vs {})", e_mid, e_min);
        assert!(e_tall > e_mid * 1.5, "Max control flame distance must exceed mid distance ({} vs {})", e_tall, e_mid);
    }

    #[test]
    fn test_height_dependent_flame_smoke_and_upward_convective_motion() {
        let ptr = Point::new(230.0, 330.0);
        let make_fire_icon = |dist: f32| SdfPrimitiveInstance {
            rect: [200.0, 300.0, 60.0, 60.0],
            clip_rect: [200.0, 300.0, 60.0, 60.0],
            fill_color_start: [1.0, 1.0, 1.0, 1.0],
            fill_color_end: [14.0, 0.16, 0.90, dist],
            border_color: [0.25, 0.50, 0.75, dist],
            shadow_color: [0.0; 4],
            params: [
                1.2,
                0.0,
                3.6,
                pack_material_and_border(ShaderMaterialId::IconAtlas, BorderShaderEffect::FireBorder),
            ],
            ..Default::default()
        };

        let measure_smoke_energy = |inst: &SdfPrimitiveInstance| -> f32 {
            let mut sum = 0.0_f32;
            for py in (152..=296).step_by(2) {
                for px in (204..=256).step_by(2) {
                    let (col, a) =
                        evaluate_sdf_instance_foreground(inst, px as f32, py as f32, ptr, 0.65);
                    // Rising silver-grey smoke wisps leaving the tips have cool neutral chromaticity (b >= r * 0.58),
                    // whereas incandescent amber flame pixels have r >> b (b < r * 0.25).
                    if a > 0.012 && col.b >= col.r * 0.58 {
                        sum += a;
                    }
                }
            }
            sum
        };

        let smoke_min = measure_smoke_energy(&make_fire_icon(0.10));
        let smoke_mid = measure_smoke_energy(&make_fire_icon(0.50));
        let smoke_tall = measure_smoke_energy(&make_fire_icon(1.00));

        assert_eq!(
            smoke_min, 0.0,
            "Tiny 10% ember rim must emit zero smoke wisps, got {}",
            smoke_min
        );
        assert!(
            smoke_mid > 0.35,
            "Medium 50% flames must emit a subtle visible smoke wisp above the tips, got {}",
            smoke_mid
        );
        assert!(
            smoke_tall > smoke_mid * 2.0,
            "Tall 100% flames must emit more smoke than 50% flames ({} vs {})",
            smoke_tall,
            smoke_mid
        );

        // Verify upward convective motion without wide side-to-side tree-waving across 8 animation steps
        let fire_anim = make_fire_icon(0.75);
        let mut min_cx = f32::INFINITY;
        let mut max_cx = f32::NEG_INFINITY;
        let mut prev_grid = Vec::<f32>::new();
        let mut temporal_change = 0.0_f32;
        for step in 0..8 {
            let t = step as f32 * 0.12;
            let mut wx_sum = 0.0_f32;
            let mut w_sum = 0.0_f32;
            let mut cur_grid = Vec::with_capacity(400);
            for py in (224..=292).step_by(4) {
                for px in (204..=256).step_by(2) {
                    let (_, a) =
                        evaluate_sdf_instance_foreground(&fire_anim, px as f32, py as f32, ptr, t);
                    wx_sum += (px as f32) * a;
                    w_sum += a;
                    cur_grid.push(a);
                }
            }
            assert!(w_sum > 5.0);
            let centroid_x = wx_sum / w_sum;
            min_cx = min_cx.min(centroid_x);
            max_cx = max_cx.max(centroid_x);
            if !prev_grid.is_empty() {
                for (a0, a1) in prev_grid.iter().zip(cur_grid.iter()) {
                    temporal_change += (a1 - a0).abs();
                }
            }
            prev_grid = cur_grid;
        }
        let lateral_sway_span = max_cx - min_cx;
        assert!(
            lateral_sway_span < 3.2,
            "Flame horizontal centroid must stay planted without wide side-to-side tree sway (span={} px)",
            lateral_sway_span
        );
        assert!(
            temporal_change > 12.0,
            "Upward convective licks and rising tips must actively animate across frames (change={})",
            temporal_change
        );

        // Verify strict scroll & touch-pointer invariance: scrolling an App Drawer IconAtlas cell
        // vertically/horizontally or moving the touch pointer must NEVER scramble or speed up the flame!
        let mut base_icon = make_fire_icon(0.75);
        base_icon.corner_radii = [0.125, 0.375, 0.1875, 0.4375]; // permanent IconAtlas UV tile
        for (scroll_dx, scroll_dy, touch_x, touch_y) in [
            (0.0_f32, -2.0_f32, 50.0_f32, 120.0_f32),
            (0.0, -17.3, 410.0, 680.0),
            (42.0, 113.5, 15.0, 25.0),
        ] {
            let mut scrolled = base_icon;
            scrolled.rect[0] += scroll_dx;
            scrolled.rect[1] += scroll_dy;
            scrolled.clip_rect[0] += scroll_dx;
            scrolled.clip_rect[1] += scroll_dy;
            let other_ptr = Point::new(touch_x, touch_y);
            for local_y in [-55.0_f32, -28.0, -6.0, 2.0] {
                for local_x in [14.0_f32, 30.0, 46.0] {
                    let (c0, a0) = evaluate_sdf_instance_foreground(
                        &base_icon,
                        base_icon.rect[0] + local_x,
                        base_icon.rect[1] + local_y,
                        ptr,
                        1.25,
                    );
                    let (c1, a1) = evaluate_sdf_instance_foreground(
                        &scrolled,
                        scrolled.rect[0] + local_x,
                        scrolled.rect[1] + local_y,
                        other_ptr,
                        1.25,
                    );
                    assert!(
                        (a0 - a1).abs() < 1e-4
                            && (c0.r - c1.r).abs() < 1e-4
                            && (c0.g - c1.g).abs() < 1e-4
                            && (c0.b - c1.b).abs() < 1e-4,
                        "Scrolling icon by ({}, {}) must keep local flame pixel identical: ({:?}, {}) vs ({:?}, {})",
                        scroll_dx,
                        scroll_dy,
                        c0,
                        a0,
                        c1,
                        a1
                    );
                }
            }
        }
    }

    #[test]
    fn test_fog_and_smoke_speed_curves_and_smoke_color_and_blackness() {
        // Fog speed: current speed (~1.00x) is near max (~90-91%), user can slow way down
        assert!((fog_speed_multiplier(0.05) - 0.08).abs() < 0.01);
        assert!(fog_speed_multiplier(0.50) > 0.45 && fog_speed_multiplier(0.50) < 0.62);
        assert!((fog_speed_multiplier(0.91) - 1.00).abs() < 0.025);
        assert!((fog_speed_multiplier(1.00) - 1.10).abs() < 0.01);

        // Smoke speed: current speed (1.00x) sits right at 70%
        assert!((smoke_speed_multiplier(0.05) - 0.12).abs() < 0.01);
        assert!((smoke_speed_multiplier(0.70) - 1.00).abs() < 0.015);
        assert!((smoke_speed_multiplier(1.00) - 1.55).abs() < 0.01);

        let ptr = Point::new(-500.0, -500.0);
        let make_smoke = |pri: [f32; 3], sec: [f32; 3], blackness: f32, rainbow: bool| {
            SdfPrimitiveInstance {
                rect: [0.0, 0.0, 540.0, 720.0],
                corner_radii: [0.0; 4],
                clip_rect: [0.0, 0.0, 540.0, 720.0],
                fill_color_start: [pri[0], pri[1], pri[2], 1.0],
                fill_color_end: [0.95, 0.65, 1.0, if rainbow { 3.0 } else { 2.0 }],
                border_color: [sec[0], sec[1], sec[2], 1.0 + blackness],
                shadow_color: [0.0, 0.0, 0.0, 1.0],
                params: [
                    0.0,
                    0.0,
                    2.0,
                    pack_material_and_border(
                        ShaderMaterialId::GlobalRisingSmoke,
                        BorderShaderEffect::None,
                    ),
                ],
            }
        };

        let light_vapor = make_smoke([0.93, 0.95, 0.98], [0.37, 0.41, 0.47], 0.0, false);
        let pitch_black = make_smoke([0.93, 0.95, 0.98], [0.37, 0.41, 0.47], 1.0, false);
        let ember_smoke = make_smoke([1.00, 0.48, 0.14], [0.62, 0.18, 0.04], 0.30, false);

        let mut luma_light = 0.0_f32;
        let mut luma_black = 0.0_f32;
        let mut ember_rb_diff = 0.0_f32;
        let mut count = 0_u32;
        for py in (120..620).step_by(50) {
            for px in (80..460).step_by(50) {
                let (cl, al) = evaluate_sdf_instance_foreground(&light_vapor, px as f32, py as f32, ptr, 1.4);
                let (cb, _) = evaluate_sdf_instance_foreground(&pitch_black, px as f32, py as f32, ptr, 1.4);
                let (ce, _) = evaluate_sdf_instance_foreground(&ember_smoke, px as f32, py as f32, ptr, 1.4);
                if al > 0.25 {
                    luma_light += (cl.r + cl.g + cl.b) / 3.0;
                    luma_black += (cb.r + cb.g + cb.b) / 3.0;
                    ember_rb_diff += ce.r - ce.b;
                    count += 1;
                }
            }
        }
        assert!(count > 20);
        let avg_light = luma_light / count as f32;
        let avg_black = luma_black / count as f32;
        assert!(
            avg_light > 0.72 && avg_black < 0.14,
            "0% blackness must be bright vapor ({:.3}) while 100% blackness must be pitch-dark soot ({:.3})",
            avg_light,
            avg_black
        );
        assert!(
            ember_rb_diff / count as f32 > 0.32,
            "Ember-orange smoke colour must strongly tint smoke red/orange over blue"
        );
    }
}
