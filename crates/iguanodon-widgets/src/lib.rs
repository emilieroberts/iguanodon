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

//! Declarative & retained widget suite, the canonical **Standard Benchmark Sample App**,
//! and the deterministic **Headless UI Test Harness (`IguanodonTestHarness`)**.

use iguanodon_core::{
    Color, ContextMenuItem, ContextMenuManager, DragDropManager, FrameSample, NodeId,
    PerfTelemetry, Point, Rect, SpringSpec, SpringValue, TextEditState,
};
use iguanodon_layout::{
    Dimension, FlexDirection, LayoutEngine, LayoutStyle, LazyListLayout, ScrollbarMetrics,
    MIN_TOUCH_TARGET_DP,
};
use iguanodon_shaders::{
    pack_material_and_border, pack_material_border_and_rot, BorderShaderEffect,
    SdfPrimitiveInstance, ShaderMaterialId,
};
use iguanodon_text::{
    draw_text_rgba, draw_text_sized_rgba, measure_text_sized_px, MultilineTextLayout,
};
use iguanodon_theme::{InteractionShaderKind, ThemeDescriptor, ThemeId, ThemeMode};
pub use iguanodon_shaders::{
    webgl2_uber_fragment_glsl, webgl2_uber_vertex_glsl, FireSimulationLut,
};
pub use iguanodon_text::CachedFontSet;
pub use iguanodon_vk::{GpuImageTexture, VulkanRenderer};

#[cfg(not(target_arch = "wasm32"))]
struct FrameTimer(std::time::Instant);

#[cfg(not(target_arch = "wasm32"))]
impl FrameTimer {
    #[inline]
    fn now() -> Self {
        Self(std::time::Instant::now())
    }

    #[inline]
    fn elapsed_secs_f32(&self) -> f32 {
        self.0.elapsed().as_secs_f32()
    }
}

#[cfg(target_arch = "wasm32")]
struct FrameTimer;

#[cfg(target_arch = "wasm32")]
impl FrameTimer {
    #[inline]
    fn now() -> Self {
        Self
    }

    #[inline]
    fn elapsed_secs_f32(&self) -> f32 {
        0.0
    }
}

/// Emits GPU glyph atlas quad instances (`ShaderMaterialId::GlyphAtlas`) for `text` at `pos`
/// clipped to `clip`.
pub fn push_gpu_text_glyphs(
    out: &mut Vec<SdfPrimitiveInstance>,
    pos: Point,
    text: &str,
    color: Color,
    clip: Rect,
    is_headline: bool,
) {
    push_gpu_text_glyphs_rot(out, pos, text, color, clip, is_headline, 0.0);
}

/// Emits GPU glyph atlas quad instances with optional 3D Y-axis cube perspective rotation (`rot_y_rad`).
pub fn push_gpu_text_glyphs_rot(
    out: &mut Vec<SdfPrimitiveInstance>,
    pos: Point,
    text: &str,
    color: Color,
    clip: Rect,
    is_headline: bool,
    rot_y_rad: f32,
) {
    push_gpu_text_glyphs_rot_yz(out, pos, text, color, clip, is_headline, rot_y_rad, 0.0);
}

/// Emits GPU glyph atlas quad instances with optional 3D Y-axis cube OR 2D bottom-center Wheel Z-axis rotation.
pub fn push_gpu_text_glyphs_rot_yz(
    out: &mut Vec<SdfPrimitiveInstance>,
    pos: Point,
    text: &str,
    color: Color,
    clip: Rect,
    is_headline: bool,
    rot_y_rad: f32,
    rot_z_rad: f32,
) {
    let col = color.to_array();
    let clip_arr = clip.to_array();
    let mat = pack_material_border_and_rot(
        ShaderMaterialId::GlyphAtlas,
        BorderShaderEffect::None,
        rot_y_rad,
        rot_z_rad,
    );
    let mut quads = Vec::with_capacity(text.len());
    CachedFontSet::global().layout_glyph_quads(pos, text, clip, is_headline, &mut quads);
    for q in quads {
        out.push(SdfPrimitiveInstance {
            rect: q.rect,
            corner_radii: q.uv_rect,
            clip_rect: clip_arr,
            fill_color_start: col,
            fill_color_end: col,
            border_color: q.meta,
            shadow_color: [1414.0, 0.0, 0.0, 0.0],
            params: [0.0, 0.0, 2.0, mat],
        });
    }
}

pub mod catalog;
pub use catalog::*;

/// Power management profile for balancing 120Hz visual fidelity against battery life.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PowerMode {
    /// 120 FPS target (`8.33 ms` frame budget), full volumetric Smoke/Fire border halos, and 1.0x shader clock.
    Performance = 0,
    /// 30 FPS target (`33.33 ms` frame budget), zero exterior border halo overdraw, reduced shader tick rate, and idle sleep.
    PowerSaving = 1,
}

impl PowerMode {
    pub fn from_u8(val: u8) -> Self {
        match val {
            1 => Self::PowerSaving,
            _ => Self::Performance,
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Performance => Self::PowerSaving,
            Self::PowerSaving => Self::Performance,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Performance => "Perf 120FPS",
            Self::PowerSaving => "Eco 30FPS",
        }
    }

    pub fn short_name(self) -> &'static str {
        match self {
            Self::Performance => "Perf",
            Self::PowerSaving => "Eco",
        }
    }

    pub fn target_fps(self) -> u32 {
        match self {
            Self::Performance => 120,
            Self::PowerSaving => 30,
        }
    }

    pub fn target_frame_interval_sec(self) -> f32 {
        1.0 / (self.target_fps() as f32)
    }
}

/// User-selectable framerate limiter preset (`15`, `30`, `45`, `60`, `75`, `90`, `120` FPS, or `Unlimited`).
/// When [`PowerMode::PowerSaving`] (Eco mode) is active, the effective framerate is capped at `30 FPS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FrameRateLimit {
    Fps15 = 0,
    Fps30 = 1,
    Fps45 = 2,
    Fps60 = 3,
    Fps75 = 4,
    Fps90 = 5,
    Fps120 = 6,
    Unlimited = 7,
}

impl FrameRateLimit {
    pub const ALL: [Self; 8] = [
        Self::Fps15,
        Self::Fps30,
        Self::Fps45,
        Self::Fps60,
        Self::Fps75,
        Self::Fps90,
        Self::Fps120,
        Self::Unlimited,
    ];

    pub fn from_u8(val: u8) -> Self {
        match val {
            0 => Self::Fps15,
            1 => Self::Fps30,
            2 => Self::Fps45,
            3 => Self::Fps60,
            4 => Self::Fps75,
            5 => Self::Fps90,
            6 => Self::Fps120,
            _ => Self::Unlimited,
        }
    }

    pub fn from_fps(fps: u32) -> Self {
        match fps {
            0 => Self::Unlimited,
            1..=22 => Self::Fps15,
            23..=37 => Self::Fps30,
            38..=52 => Self::Fps45,
            53..=67 => Self::Fps60,
            68..=82 => Self::Fps75,
            83..=105 => Self::Fps90,
            106..=240 => Self::Fps120,
            _ => Self::Unlimited,
        }
    }

    /// Returns `Some(fps)` for capped presets, or `None` for `Unlimited`.
    pub fn target_fps(self) -> Option<u32> {
        match self {
            Self::Fps15 => Some(15),
            Self::Fps30 => Some(30),
            Self::Fps45 => Some(45),
            Self::Fps60 => Some(60),
            Self::Fps75 => Some(75),
            Self::Fps90 => Some(90),
            Self::Fps120 => Some(120),
            Self::Unlimited => None,
        }
    }

    /// Returns the numeric FPS cap, or `0` when `Unlimited`.
    pub fn target_fps_or_zero(self) -> u32 {
        self.target_fps().unwrap_or(0)
    }

    /// Target frame interval in seconds (`0.0` when `Unlimited`).
    pub fn frame_interval_sec(self) -> f32 {
        match self.target_fps() {
            Some(fps) => 1.0 / (fps as f32),
            None => 0.0,
        }
    }

    /// Capped at 30 FPS when `power_mode == PowerMode::PowerSaving`.
    pub fn effective_for_power_mode(self, power_mode: PowerMode) -> Self {
        if power_mode == PowerMode::PowerSaving {
            match self {
                Self::Fps15 => Self::Fps15,
                _ => Self::Fps30,
            }
        } else {
            self
        }
    }

    pub fn next(self) -> Self {
        let idx = (self as usize + 1) % Self::ALL.len();
        Self::ALL[idx]
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Fps15 => "15",
            Self::Fps30 => "30",
            Self::Fps45 => "45",
            Self::Fps60 => "60",
            Self::Fps75 => "75",
            Self::Fps90 => "90",
            Self::Fps120 => "120",
            Self::Unlimited => "Unlim",
        }
    }

    pub fn radio_label(self) -> &'static str {
        match self {
            Self::Fps15 => "15fps",
            Self::Fps30 => "30fps",
            Self::Fps45 => "45fps",
            Self::Fps60 => "60fps",
            Self::Fps75 => "75fps",
            Self::Fps90 => "90fps",
            Self::Fps120 => "120fps",
            Self::Unlimited => "Unlim",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Fps15 => "15 FPS",
            Self::Fps30 => "30 FPS",
            Self::Fps45 => "45 FPS",
            Self::Fps60 => "60 FPS",
            Self::Fps75 => "75 FPS",
            Self::Fps90 => "90 FPS",
            Self::Fps120 => "120 FPS",
            Self::Unlimited => "Unlimited",
        }
    }
}

/// Active UI renderer backend in the test/benchmark application (`Iguanodon` default vs `ComposeUi` reference).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum RendererBackend {
    /// Default Iguanodon Vulkan 1.3 SDF superellipse + volumetric shader + water-drop wallpaper engine.
    Iguanodon = 0,
    /// Stock Compose-UI (Material 3 circular-arc + flat tonal surfaces) comparison mode.
    ComposeUi = 1,
}

impl RendererBackend {
    pub fn from_u8(val: u8) -> Self {
        match val {
            1 => Self::ComposeUi,
            _ => Self::Iguanodon,
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Iguanodon => Self::ComposeUi,
            Self::ComposeUi => Self::Iguanodon,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Iguanodon => "Iguanodon",
            Self::ComposeUi => "Compose-UI",
        }
    }

    pub fn short_name(self) -> &'static str {
        match self {
            Self::Iguanodon => "Iguanodon",
            Self::ComposeUi => "ComposeUI",
        }
    }
}

/// Full-screen, touch-transparent effect overlays selectable in the benchmark app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScreenFx {
    #[default]
    Off,
    RainDrops,
    MonarchButterflies,
}

impl ScreenFx {
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::RainDrops,
            Self::RainDrops => Self::MonarchButterflies,
            Self::MonarchButterflies => Self::Off,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::RainDrops => "Rain Drops",
            Self::MonarchButterflies => "Monarchs",
        }
    }
}

/// Canonical Node IDs for the Standard Benchmark Sample App so both unit tests,
/// FFI bridges, and user interactions can address widgets deterministically.
pub mod bench_nodes {
    use iguanodon_core::NodeId;
    pub const ROOT: NodeId = NodeId::from_raw(1);
    pub const TOP_BAR: NodeId = NodeId::from_raw(2);
    pub const PERF_OVERLAY: NodeId = NodeId::from_raw(3);
    pub const THEME_BTN: NodeId = NodeId::from_raw(4);
    pub const MAIN_ROW: NodeId = NodeId::from_raw(5);
    pub const LEFT_COL: NodeId = NodeId::from_raw(6);
    pub const MID_COL: NodeId = NodeId::from_raw(7);
    pub const RIGHT_COL: NodeId = NodeId::from_raw(8);
    pub const MODE_BTN: NodeId = NodeId::from_raw(9);

    // 1. Labels & 2. Buttons
    pub const HEADLINE_LABEL: NodeId = NodeId::from_raw(10);
    pub const STATUS_LABEL: NodeId = NodeId::from_raw(11);
    pub const PRIMARY_BTN: NodeId = NodeId::from_raw(12);
    pub const FIRE_SHADER_BTN: NodeId = NodeId::from_raw(13);
    pub const POWER_BTN: NodeId = NodeId::from_raw(14);
    pub const RENDERER_BTN: NodeId = NodeId::from_raw(15);
    /// Cycles the global screen effect overlay (Off -> Rain Drops -> Monarch Butterflies).
    pub const SCREEN_FX_BTN: NodeId = NodeId::from_raw(16);

    // 3. Scrollable Text
    pub const SCROLLABLE_TEXT: NodeId = NodeId::from_raw(20);

    // 4. Lazy-Loaded List with Scrollbars
    pub const LAZY_COLUMN: NodeId = NodeId::from_raw(30);

    // 5. Progress Bars (Determinate & Indeterminate)
    pub const PROGRESS_DETERMINATE: NodeId = NodeId::from_raw(40);
    pub const PROGRESS_INDETERMINATE: NodeId = NodeId::from_raw(41);

    // 6. Drag & Drop Source and Target
    pub const DRAGGABLE_CARD_A: NodeId = NodeId::from_raw(50);
    pub const DRAGGABLE_CARD_B: NodeId = NodeId::from_raw(51);
    pub const DROP_TARGET_BUCKET: NodeId = NodeId::from_raw(52);

    // 7. Edit Text Entry
    pub const EDIT_TEXT_FIELD: NodeId = NodeId::from_raw(60);

    // 8. Right-Click Context Menu Region & Popup
    pub const CONTEXT_MENU_REGION: NodeId = NodeId::from_raw(70);
    pub const CONTEXT_MENU_POPUP: NodeId = NodeId::from_raw(71);

    // 9. Image Widget
    pub const SHOWCASE_IMAGE: NodeId = NodeId::from_raw(80);

    // 10. Animated Spring & Shader Playground Card + Animation Speed Slider + Framerate Limiter Radio Group
    pub const ANIMATED_SHADER_CARD: NodeId = NodeId::from_raw(90);
    pub const ANIM_SPEED_SLIDER: NodeId = NodeId::from_raw(95);
    pub const FPS_LIMIT_RADIO_GROUP: NodeId = NodeId::from_raw(96);
}

/// Complete state & scene controller for the **Standard Benchmark Sample App**.
/// Exercises all 11 required UI, animation, and performance telemetry features.
pub struct StandardBenchmarkApp {
    pub viewport: Rect,
    /// Edge-to-edge safe-area insets `[left, top, right, bottom]` in logical dp
    /// (populated by Android `WindowInsets` for status bar, camera cutout, and gesture navigation bar).
    pub safe_insets: [f32; 4],
    pub active_theme_id: ThemeId,
    pub active_theme_mode: ThemeMode,
    pub power_mode: PowerMode,
    /// User-selected framerate limit (`15`, `30`, `45`, `60`, `75`, `90`, `120` FPS, or `Unlimited`).
    /// When `power_mode == PowerMode::PowerSaving` (Eco mode), effective framerate is capped at `30 FPS`.
    pub frame_rate_limit: FrameRateLimit,
    pub renderer_backend: RendererBackend,
    pub current_theme: ThemeDescriptor,
    pub target_theme: ThemeDescriptor,
    pub theme_transition: SpringValue,

    pub layout: LayoutEngine,
    pub pointer_pos: Point,
    pub time_sec: f32,

    // 1. Labels & 2. Buttons state (including Jello Wobble & Smoke-on-Press springs)
    pub headline_text: String,
    pub status_label_text: String,
    pub button_click_count: u32,
    pub fire_shader_enabled: bool,
    /// Active full-screen effect overlay (`ScreenFx`), cycled by `SCREEN_FX_BTN` / the context menu.
    pub screen_fx: ScreenFx,
    pub button_press_spring: SpringValue,
    pub button_jello_spring: SpringValue,
    pub shader_btn_jello_spring: SpringValue,
    pub top_btn_jello_spring: SpringValue,
    pub button_smoke_spring: SpringValue,
    pub last_pressed_button: Option<NodeId>,
    /// Tracks buttons that have been clicked and are continuously emitting rising smoke (`NodeId -> elapsed_sec`).
    pub smoking_buttons: std::collections::HashMap<NodeId, f32>,

    // 3. Scrollable Text state (with elastic overspring bounce)
    pub scrollable_document: String,
    pub scrollable_text_scroll_y: f32,
    pub scrollable_text_overscroll_spring: SpringValue,
    pub scrollable_text_layout: MultilineTextLayout,
    pub scrollable_text_scrollbar: ScrollbarMetrics,

    // 4. Lazy-Loaded List (10,000 items) with Scrollbars & Elastic Overspring
    pub lazy_total_items: usize,
    pub lazy_scroll_y: f32,
    pub lazy_overscroll_spring: SpringValue,
    pub lazy_layout: LazyListLayout,
    pub selected_lazy_item: Option<usize>,

    // 5. Progress Bars (Determinate & Indeterminate)
    pub progress_spring: SpringValue,
    pub indeterminate_phase: f32,

    // 6. Drag-and-Drop Source & Target
    pub drag_drop: DragDropManager,
    pub dropped_items: Vec<String>,
    pub drop_target_glow_spring: SpringValue,

    // 7. Edit Text Entry (`TextField`)
    pub text_field: TextEditState,

    // 8. Right-Click Context Menu
    pub context_menu: ContextMenuManager,

    // 9. Image Widget
    pub image_texture_id: u32,
    pub image_water_ripple_active: bool,

    // 10. Animation Playground (120Hz Spatial Spring + Multi-Shader Showcase + Speed Slider)
    pub anim_card_expanded: bool,
    pub anim_card_scale_spring: SpringValue,
    pub anim_card_corner_spring: SpringValue,
    pub active_showcase_shader: ShaderMaterialId,
    pub showcase_shader_idx: usize,
    /// User-adjustable animation speed multiplier (`0.0..=2.0`, default `0.65` for calm motion).
    pub animation_speed: f32,

    // 11. Built-In Performance Telemetry Indicator (`PerfOverlay`)
    pub telemetry: PerfTelemetry,
}

impl Default for StandardBenchmarkApp {
    fn default() -> Self {
        Self::new(1280.0, 800.0)
    }
}

impl StandardBenchmarkApp {
    pub fn new(width: f32, height: f32) -> Self {
        let theme = ThemeDescriptor::iguanodon_default();
        let doc = concat!(
            "Iguanodon Vulkan UI Toolkit — Scrollable Document Log\n",
            "• Zero-jank ahead-of-time SPIR-V shader compilation via naga.\n",
            "• Instanced 128-byte SDF Uber-Shader supporting circular arcs, iOS continuous squircles, and Linux Elite chamfers.\n",
            "• Material 3 Expressive 120Hz spatial & effects spring physics engine.\n",
            "• Dual-Kawase frosted glass backdrop blur, procedural SDF-contour fire, and 2D wave-equation water ripples.\n",
            "• O(1) virtualized LazyColumn handling 10,000+ items with proportional interactive scrollbars.\n",
            "• Full Drag-and-Drop, UTF-8 TextField editing, and Z-ordered right-click Context Menu.\n",
            "• Compatible with Linux, Android, Windows, and Apple MoltenVK / KosmicKrisp portability subset."
        )
        .to_string();

        let text_layout = MultilineTextLayout::shape(&doc, 19.0, 1.42, 340.0);
        let scroll_viewport = Rect::new(0.0, 0.0, 360.0, 160.0);
        let text_sb = ScrollbarMetrics::compute(scroll_viewport, text_layout.total_height, 0.0);

        let lazy_vp = Rect::new(0.0, 0.0, 360.0, 680.0);
        let lazy_layout =
            LazyListLayout::compute(lazy_vp, 10_000, MIN_TOUCH_TARGET_DP, 6.0, 0.0, 2);

        let mut app = Self {
            viewport: Rect::new(0.0, 0.0, width, height),
            safe_insets: [0.0; 4],
            active_theme_id: ThemeId::IguanodonDefault,
            active_theme_mode: ThemeMode::Dark,
            power_mode: PowerMode::Performance,
            frame_rate_limit: FrameRateLimit::Fps120,
            renderer_backend: RendererBackend::Iguanodon,
            current_theme: theme,
            target_theme: theme,
            theme_transition: SpringValue::new(1.0, theme.motion.fast_effects),
            layout: LayoutEngine::default(),
            pointer_pos: Point::new(width * 0.5, height * 0.5),
            time_sec: 0.0,

            headline_text: "Iguanodon Studio — Standard Benchmark App".to_string(),
            status_label_text: "Ready (Iguanodon Crimson Jellyfish)".to_string(),
            button_click_count: 0,
            fire_shader_enabled: true,
            screen_fx: ScreenFx::Off,
            button_press_spring: SpringValue::new(0.0, theme.motion.fast_spatial),
            button_jello_spring: SpringValue::new(0.0, SpringSpec::new(0.24, 680.0)),
            shader_btn_jello_spring: SpringValue::new(0.0, SpringSpec::new(0.24, 680.0)),
            top_btn_jello_spring: SpringValue::new(0.0, SpringSpec::new(0.26, 680.0)),
            button_smoke_spring: SpringValue::new(0.0, SpringSpec::new(0.85, 180.0)),
            last_pressed_button: None,
            smoking_buttons: std::collections::HashMap::new(),

            scrollable_document: doc,
            scrollable_text_scroll_y: 0.0,
            scrollable_text_overscroll_spring: SpringValue::new(0.0, SpringSpec::new(0.42, 420.0)),
            scrollable_text_layout: text_layout,
            scrollable_text_scrollbar: text_sb,

            lazy_total_items: 10_000,
            lazy_scroll_y: 0.0,
            lazy_overscroll_spring: SpringValue::new(0.0, SpringSpec::new(0.42, 420.0)),
            lazy_layout,
            selected_lazy_item: None,

            progress_spring: SpringValue::new(0.35, theme.motion.default_spatial),
            indeterminate_phase: 0.0,

            drag_drop: DragDropManager::default(),
            dropped_items: Vec::new(),
            drop_target_glow_spring: SpringValue::new(0.0, theme.motion.fast_effects),

            text_field: TextEditState::new(
                "Filter 10,000 Vulkan items...",
                "Type to search or edit...",
            ),

            context_menu: ContextMenuManager::default(),

            image_texture_id: 1,
            image_water_ripple_active: true,

            anim_card_expanded: false,
            anim_card_scale_spring: SpringValue::new(1.0, theme.motion.default_spatial),
            anim_card_corner_spring: SpringValue::new(
                theme.shapes.radius_md,
                theme.motion.default_spatial,
            ),
            active_showcase_shader: ShaderMaterialId::GentleSmoke,
            showcase_shader_idx: 1,
            animation_speed: 0.65,

            telemetry: PerfTelemetry::new(120),
        };
        app.rebuild_layout();
        app
    }

    /// Sets the shader animation speed multiplier (`0.0x` to `2.0x`).
    pub fn set_animation_speed(&mut self, speed: f32) {
        self.animation_speed = speed.clamp(0.0, 2.0);
        self.status_label_text = format!("Animation Speed: {:.2}x", self.animation_speed);
    }

    /// Switches to a new theme and smoothly interpolates colors, corner exponents, and springs at 120Hz.
    pub fn set_theme(&mut self, theme_id: ThemeId) {
        self.set_theme_and_mode(theme_id, self.active_theme_mode);
    }

    /// Switches polarity between `ThemeMode::Dark` and `ThemeMode::Light` for the active theme.
    pub fn set_theme_mode(&mut self, mode: ThemeMode) {
        self.set_theme_and_mode(self.active_theme_id, mode);
    }

    /// Switches both [`ThemeId`] and [`ThemeMode`] (`Dark` / `Light`) and smoothly interpolates at 120Hz.
    pub fn set_theme_and_mode(&mut self, theme_id: ThemeId, mode: ThemeMode) {
        self.active_theme_id = theme_id;
        self.active_theme_mode = mode;
        self.target_theme = ThemeDescriptor::by_id_and_mode(theme_id, mode);
        self.theme_transition = SpringValue::new(0.0, self.target_theme.motion.default_effects);
        self.theme_transition.set_target(1.0);
        self.anim_card_corner_spring
            .set_target(self.target_theme.shapes.radius_md);
        self.status_label_text = format!(
            "Active Theme: {} ({})",
            theme_id.name(),
            mode.name()
        );
    }

    /// Toggles between `ThemeMode::Dark` and `ThemeMode::Light` for the current theme.
    pub fn toggle_theme_mode(&mut self) {
        let next_mode = self.active_theme_mode.toggle();
        self.set_theme_mode(next_mode);
    }

    pub fn cycle_theme(&mut self) {
        let next = match self.active_theme_id {
            ThemeId::IguanodonDefault => ThemeId::Material3Expressive,
            ThemeId::Material3Expressive => ThemeId::WindowsFluent2,
            ThemeId::WindowsFluent2 => ThemeId::IosLiquidGlass,
            ThemeId::IosLiquidGlass => ThemeId::LinuxEliteObsidian,
            ThemeId::LinuxEliteObsidian => ThemeId::IguanodonDefault,
        };
        self.set_theme(next);
    }

    /// Sets the engine power mode (`PowerMode::Performance` vs `PowerMode::PowerSaving` capped at 30 FPS).
    pub fn set_power_mode(&mut self, mode: PowerMode) {
        self.power_mode = mode;
        self.telemetry.history.clear();
        let eff = self.effective_frame_rate_limit();
        self.status_label_text = format!(
            "Power Mode: {} (Effective Limit: {})",
            mode.name(),
            eff.display_name()
        );
    }

    /// Toggles between `PowerMode::Performance` (120 FPS) and `PowerMode::PowerSaving` (30 FPS).
    pub fn toggle_power_mode(&mut self) {
        let next = self.power_mode.toggle();
        self.set_power_mode(next);
    }

    /// Sets the user-selected framerate limit (`15`, `30`, `45`, `60`, `75`, `90`, `120` FPS, or `Unlimited`).
    /// In `PowerMode::PowerSaving` (Eco mode), the effective framerate is capped at `30 FPS`.
    pub fn set_frame_rate_limit(&mut self, limit: FrameRateLimit) {
        self.frame_rate_limit = limit;
        self.telemetry.history.clear();
        let eff = self.effective_frame_rate_limit();
        if eff != limit {
            self.status_label_text = format!(
                "FPS Limit: {} (Eco Cap, Selected: {})",
                eff.display_name(),
                limit.display_name()
            );
        } else {
            self.status_label_text = format!("FPS Limit: {}", eff.display_name());
        }
    }

    /// Cycles to the next [`FrameRateLimit`] preset.
    pub fn cycle_frame_rate_limit(&mut self) {
        let next = self.frame_rate_limit.next();
        self.set_frame_rate_limit(next);
    }

    /// Returns the effective [`FrameRateLimit`], capped at `30 FPS` when `self.power_mode == PowerMode::PowerSaving`.
    pub fn effective_frame_rate_limit(&self) -> FrameRateLimit {
        self.frame_rate_limit
            .effective_for_power_mode(self.power_mode)
    }

    /// Returns the effective target FPS (`Some(15..=120)`) or `None` when `Unlimited` in `PowerMode::Performance`.
    pub fn effective_target_fps(&self) -> Option<u32> {
        self.effective_frame_rate_limit().target_fps()
    }

    /// Returns the target wall-clock frame interval in seconds (`0.0` when `Unlimited`).
    pub fn target_frame_interval_sec(&self) -> f32 {
        self.effective_frame_rate_limit().frame_interval_sec()
    }

    /// Sets the active renderer backend (`RendererBackend::Iguanodon` default vs `RendererBackend::ComposeUi`).
    pub fn set_renderer_backend(&mut self, backend: RendererBackend) {
        self.renderer_backend = backend;
        self.status_label_text = format!("Renderer: {}", backend.name());
    }

    /// Toggles between `RendererBackend::Iguanodon` and `RendererBackend::ComposeUi`.
    pub fn toggle_renderer_backend(&mut self) {
        let next = self.renderer_backend.toggle();
        self.set_renderer_backend(next);
    }

    /// Dynamically resizes the application viewport and reflows the responsive Flexbox layout
    /// (automatically switching between a 3-column Landscape layout and a single-column Portrait layout),
    /// `ScrollableText` word wrapping, and `LazyColumn` virtualization window.
    /// Enforces minimum viewport bounds so no interactive target ever drops below 48dp.
    pub fn resize(&mut self, width: f32, height: f32) {
        let (w, h) = if width < height {
            // Portrait orientation (e.g. Android phone held vertically)
            (width.max(460.0), height.max(1080.0))
        } else {
            // Landscape / Desktop orientation
            (width.max(680.0), height.max(520.0))
        };
        if (self.viewport.width - w).abs() > 0.5 || (self.viewport.height - h).abs() > 0.5 {
            self.viewport = Rect::new(0.0, 0.0, w, h);
            self.rebuild_layout();
        }
    }

    /// Updates the edge-to-edge safe-area insets (`left`, `top`, `right`, `bottom` in logical dp)
    /// from the platform window (such as Android `WindowInsets` for camera cutouts and system bars).
    /// The 1080p Water Drop Wallpaper continues to render edge-to-edge across the full `viewport`,
    /// while `ROOT` lays out interactive widgets inside the safe area.
    pub fn set_safe_insets(&mut self, left: f32, top: f32, right: f32, bottom: f32) {
        let next = [
            left.max(0.0),
            top.max(0.0),
            right.max(0.0),
            bottom.max(0.0),
        ];
        if (self.safe_insets[0] - next[0]).abs() > 0.5
            || (self.safe_insets[1] - next[1]).abs() > 0.5
            || (self.safe_insets[2] - next[2]).abs() > 0.5
            || (self.safe_insets[3] - next[3]).abs() > 0.5
        {
            self.safe_insets = next;
            self.rebuild_layout();
        }
    }

    /// Returns `true` when the active viewport is in Portrait orientation (`width < height`).
    pub fn is_portrait(&self) -> bool {
        self.viewport.width < self.viewport.height
    }

    /// Recomputes Flexbox layout, `ScrollableText` metrics, and `LazyColumn` virtualization window.
    /// Guarantees that every interactive touch/click target is at least `MIN_TOUCH_TARGET_DP` (`48.0`),
    /// supports both Landscape (3-column) and Portrait (single-column) layouts, and respects edge-to-edge safe insets.
    pub fn rebuild_layout(&mut self) {
        use bench_nodes::*;
        let vw = self.viewport.width;
        let vh = self.viewport.height;
        let inset_l = self.safe_insets[0].clamp(0.0, vw * 0.18);
        let inset_t = self.safe_insets[1].clamp(0.0, vh * 0.12);
        let inset_r = self.safe_insets[2].clamp(0.0, vw * 0.18);
        let inset_b = self.safe_insets[3].clamp(0.0, vh * 0.12);
        let safe_rect = Rect::new(
            inset_l,
            inset_t,
            (vw - inset_l - inset_r).max(440.0),
            (vh - inset_t - inset_b).max(520.0),
        );
        let is_portrait = safe_rect.width < safe_rect.height;

        if is_portrait {
            // ================================================================
            // PORTRAIT LAYOUT: Single Vertical Column with Water-Drop Gaps
            // ================================================================
            let extra_p = ((safe_rect.height - 1080.0) / 300.0).clamp(0.0, 1.5);
            self.layout.set_style(
                ROOT,
                LayoutStyle {
                    direction: FlexDirection::Column,
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(1.0),
                    padding: 10.0 + 6.0 * extra_p,
                    gap: 12.0 + 6.0 * extra_p,
                    ..Default::default()
                },
            );
            self.layout.set_style(
                TOP_BAR,
                LayoutStyle {
                    direction: FlexDirection::Row,
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(64.0),
                    padding: 8.0,
                    gap: 6.0,
                    ..Default::default()
                },
            );
            self.layout.set_style(
                HEADLINE_LABEL,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(1.0),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                RENDERER_BTN,
                LayoutStyle {
                    width: Dimension::Px((safe_rect.width * 0.15).clamp(76.0, 140.0)),
                    height: Dimension::Fill(1.0),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                POWER_BTN,
                LayoutStyle {
                    width: Dimension::Px((safe_rect.width * 0.14).clamp(72.0, 132.0)),
                    height: Dimension::Fill(1.0),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                THEME_BTN,
                LayoutStyle {
                    width: Dimension::Px((safe_rect.width * 0.16).clamp(80.0, 155.0)),
                    height: Dimension::Fill(1.0),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                MODE_BTN,
                LayoutStyle {
                    width: Dimension::Px((safe_rect.width * 0.13).clamp(68.0, 124.0)),
                    height: Dimension::Fill(1.0),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                PERF_OVERLAY,
                LayoutStyle {
                    width: Dimension::Px((safe_rect.width * 0.18).clamp(88.0, 165.0)),
                    height: Dimension::Fill(1.0),
                    ..Default::default()
                },
            );
            self.layout.set_children(
                TOP_BAR,
                vec![
                    HEADLINE_LABEL,
                    RENDERER_BTN,
                    POWER_BTN,
                    THEME_BTN,
                    MODE_BTN,
                    PERF_OVERLAY,
                ],
            );

            // Stack LEFT_COL, MID_COL, RIGHT_COL vertically in a single column
            self.layout.set_style(
                MAIN_ROW,
                LayoutStyle {
                    direction: FlexDirection::Column,
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(1.0),
                    gap: 16.0 + 8.0 * extra_p,
                    ..Default::default()
                },
            );

            let btn_h = (48.0 + 2.0 * extra_p).clamp(MIN_TOUCH_TARGET_DP, 54.0);
            self.layout.set_style(
                LEFT_COL,
                LayoutStyle {
                    direction: FlexDirection::Column,
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(1.38),
                    padding: 8.0,
                    gap: 7.0,
                    ..Default::default()
                },
            );
            self.layout.set_style(
                STATUS_LABEL,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(24.0),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                PRIMARY_BTN,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(btn_h),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                FIRE_SHADER_BTN,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(btn_h),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                SCREEN_FX_BTN,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(btn_h),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                EDIT_TEXT_FIELD,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(btn_h),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                PROGRESS_DETERMINATE,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(22.0),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                PROGRESS_INDETERMINATE,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(14.0),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                SHOWCASE_IMAGE,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(1.0),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                ANIMATED_SHADER_CARD,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(1.15),
                    ..Default::default()
                },
            );
            self.layout.set_children(
                LEFT_COL,
                vec![
                    STATUS_LABEL,
                    PRIMARY_BTN,
                    FIRE_SHADER_BTN,
                    SCREEN_FX_BTN,
                    EDIT_TEXT_FIELD,
                    PROGRESS_DETERMINATE,
                    PROGRESS_INDETERMINATE,
                    SHOWCASE_IMAGE,
                    ANIMATED_SHADER_CARD,
                ],
            );

            self.layout.set_style(
                MID_COL,
                LayoutStyle {
                    direction: FlexDirection::Column,
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(1.38),
                    padding: 8.0,
                    gap: 7.0,
                    ..Default::default()
                },
            );
            self.layout.set_style(
                DRAGGABLE_CARD_A,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(btn_h),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                DRAGGABLE_CARD_B,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(btn_h),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                ANIM_SPEED_SLIDER,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(btn_h),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                FPS_LIMIT_RADIO_GROUP,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(56.0),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                DROP_TARGET_BUCKET,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(0.95),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                SCROLLABLE_TEXT,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(1.15),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                CONTEXT_MENU_REGION,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(0.90),
                    ..Default::default()
                },
            );
            self.layout.set_children(
                MID_COL,
                vec![
                    DRAGGABLE_CARD_A,
                    DRAGGABLE_CARD_B,
                    ANIM_SPEED_SLIDER,
                    FPS_LIMIT_RADIO_GROUP,
                    DROP_TARGET_BUCKET,
                    SCROLLABLE_TEXT,
                    CONTEXT_MENU_REGION,
                ],
            );

            self.layout.set_style(
                RIGHT_COL,
                LayoutStyle {
                    direction: FlexDirection::Column,
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(0.65),
                    padding: 8.0,
                    gap: 6.0,
                    ..Default::default()
                },
            );
            self.layout.set_style(
                LAZY_COLUMN,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(1.0),
                    ..Default::default()
                },
            );
            self.layout.set_children(RIGHT_COL, vec![LAZY_COLUMN]);
        } else {
            // ================================================================
            // LANDSCAPE LAYOUT: 3 Side-by-Side Columns with Wide Water-Drop Gaps
            // ================================================================
            let scale_v = (safe_rect.height / 760.0).clamp(0.85, 1.45);
            let scale_h = (safe_rect.width / 1180.0).clamp(0.80, 1.80);
            let extra_v = ((safe_rect.height - 520.0) / 240.0).clamp(0.0, 1.5);

            self.layout.set_style(
                ROOT,
                LayoutStyle {
                    direction: FlexDirection::Column,
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(1.0),
                    padding: 8.0 + 16.0 * extra_v,
                    gap: 6.0 + 16.0 * extra_v,
                    ..Default::default()
                },
            );
            self.layout.set_style(
                TOP_BAR,
                LayoutStyle {
                    direction: FlexDirection::Row,
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(64.0 + 6.0 * extra_v),
                    padding: 8.0,
                    gap: 8.0,
                    ..Default::default()
                },
            );
            self.layout.set_style(
                HEADLINE_LABEL,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(1.0),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                RENDERER_BTN,
                LayoutStyle {
                    width: Dimension::Px((safe_rect.width * 0.14).clamp(84.0, 168.0)),
                    height: Dimension::Fill(1.0),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                POWER_BTN,
                LayoutStyle {
                    width: Dimension::Px((safe_rect.width * 0.13).clamp(80.0, 156.0)),
                    height: Dimension::Fill(1.0),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                THEME_BTN,
                LayoutStyle {
                    width: Dimension::Px((safe_rect.width * 0.16).clamp(96.0, 200.0)),
                    height: Dimension::Fill(1.0),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                MODE_BTN,
                LayoutStyle {
                    width: Dimension::Px((safe_rect.width * 0.11).clamp(72.0, 136.0)),
                    height: Dimension::Fill(1.0),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                PERF_OVERLAY,
                LayoutStyle {
                    width: Dimension::Px((safe_rect.width * 0.22).clamp(132.0, 290.0)),
                    height: Dimension::Fill(1.0),
                    ..Default::default()
                },
            );
            self.layout.set_children(
                TOP_BAR,
                vec![
                    HEADLINE_LABEL,
                    RENDERER_BTN,
                    POWER_BTN,
                    THEME_BTN,
                    MODE_BTN,
                    PERF_OVERLAY,
                ],
            );

            // Wide horizontal gap between LEFT_COL, MID_COL, and RIGHT_COL so the water drop wallpaper shines through
            self.layout.set_style(
                MAIN_ROW,
                LayoutStyle {
                    direction: FlexDirection::Row,
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(1.0),
                    gap: (40.0 * scale_h).clamp(24.0, 72.0),
                    ..Default::default()
                },
            );

            // Left Column: All interactive targets (Buttons, TextField) >= 48dp
            let btn_h = (48.0 + 4.0 * extra_v).clamp(MIN_TOUCH_TARGET_DP, 60.0);
            let col_pad = 8.0 + 4.0 * extra_v;
            let col_gap = 6.0 + 4.0 * extra_v;
            self.layout.set_style(
                LEFT_COL,
                LayoutStyle {
                    direction: FlexDirection::Column,
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(1.0),
                    padding: col_pad,
                    gap: col_gap,
                    ..Default::default()
                },
            );
            self.layout.set_style(
                STATUS_LABEL,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(26.0 + 4.0 * extra_v),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                PRIMARY_BTN,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(btn_h),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                FIRE_SHADER_BTN,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(btn_h),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                SCREEN_FX_BTN,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(btn_h),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                EDIT_TEXT_FIELD,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(btn_h),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                PROGRESS_DETERMINATE,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(22.0 + 3.0 * extra_v),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                PROGRESS_INDETERMINATE,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(16.0 + 2.0 * extra_v),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                SHOWCASE_IMAGE,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(1.05),
                    ..Default::default()
                },
            );
            let anim_weight = if self.anim_card_expanded { 1.35 } else { 1.05 };
            self.layout.set_style(
                ANIMATED_SHADER_CARD,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(anim_weight),
                    ..Default::default()
                },
            );
            self.layout.set_children(
                LEFT_COL,
                vec![
                    STATUS_LABEL,
                    PRIMARY_BTN,
                    FIRE_SHADER_BTN,
                    SCREEN_FX_BTN,
                    EDIT_TEXT_FIELD,
                    PROGRESS_DETERMINATE,
                    PROGRESS_INDETERMINATE,
                    SHOWCASE_IMAGE,
                    ANIMATED_SHADER_CARD,
                ],
            );

            // Center Column: Draggable cards, Animation Speed Slider, Framerate Radio Group, Drop Target Bucket, Scrollable Text, Context Menu Region (all >= 48dp)
            let card_h = (50.0 * scale_v).clamp(MIN_TOUCH_TARGET_DP, 60.0);
            let fps_group_h = (58.0 * scale_v).clamp(52.0, 68.0);
            self.layout.set_style(
                MID_COL,
                LayoutStyle {
                    direction: FlexDirection::Column,
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(1.0),
                    padding: col_pad,
                    gap: col_gap,
                    ..Default::default()
                },
            );
            self.layout.set_style(
                DRAGGABLE_CARD_A,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(card_h),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                DRAGGABLE_CARD_B,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(card_h),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                ANIM_SPEED_SLIDER,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(card_h),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                FPS_LIMIT_RADIO_GROUP,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Px(fps_group_h),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                DROP_TARGET_BUCKET,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(0.95),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                SCROLLABLE_TEXT,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(1.15),
                    ..Default::default()
                },
            );
            self.layout.set_style(
                CONTEXT_MENU_REGION,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(0.90),
                    ..Default::default()
                },
            );
            self.layout.set_children(
                MID_COL,
                vec![
                    DRAGGABLE_CARD_A,
                    DRAGGABLE_CARD_B,
                    ANIM_SPEED_SLIDER,
                    FPS_LIMIT_RADIO_GROUP,
                    DROP_TARGET_BUCKET,
                    SCROLLABLE_TEXT,
                    CONTEXT_MENU_REGION,
                ],
            );

            // Right Column: 10,000-item LazyColumn with proportional Scrollbar (each item >= 48dp)
            self.layout.set_style(
                RIGHT_COL,
                LayoutStyle {
                    direction: FlexDirection::Column,
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(1.0),
                    padding: col_pad,
                    gap: col_gap,
                    ..Default::default()
                },
            );
            self.layout.set_style(
                LAZY_COLUMN,
                LayoutStyle {
                    width: Dimension::Fill(1.0),
                    height: Dimension::Fill(1.0),
                    ..Default::default()
                },
            );
            self.layout.set_children(RIGHT_COL, vec![LAZY_COLUMN]);
        }

        self.layout
            .set_children(MAIN_ROW, vec![LEFT_COL, MID_COL, RIGHT_COL]);
        self.layout.set_children(ROOT, vec![TOP_BAR, MAIN_ROW]);
        self.layout.compute_layout(ROOT, safe_rect);

        // Update ScrollableText (22px Roboto font, generous line-height & padding) & LazyColumn (48dp item height, 6dp gap) viewport metrics
        if let Some(st_rect) = self.layout.bounds(SCROLLABLE_TEXT) {
            self.scrollable_text_layout = MultilineTextLayout::shape(
                &self.scrollable_document,
                21.0,
                1.42,
                (st_rect.width - 28.0).max(80.0),
            );
            self.scrollable_text_scrollbar = ScrollbarMetrics::compute(
                st_rect,
                self.scrollable_text_layout.total_height,
                self.scrollable_text_scroll_y,
            );
            self.scrollable_text_scroll_y = self.scrollable_text_scrollbar.clamped_scroll_y;
        }

        if let Some(lazy_rect) = self.layout.bounds(LAZY_COLUMN) {
            self.lazy_layout = LazyListLayout::compute(
                lazy_rect,
                self.lazy_total_items,
                MIN_TOUCH_TARGET_DP,
                6.0,
                self.lazy_scroll_y,
                2,
            );
            self.lazy_scroll_y = self.lazy_layout.scrollbar.clamped_scroll_y;
        }
    }

    /// Advances all 120Hz springs, continuous shader clocks (scaled by `animation_speed` and `power_mode`), and caret blink timers by `dt` seconds.
    pub fn step_animations(&mut self, dt: f32) {
        let power_scale = if self.power_mode == PowerMode::PowerSaving {
            0.35
        } else {
            1.0
        };
        self.time_sec += dt * self.animation_speed * power_scale;
        self.indeterminate_phase =
            (self.indeterminate_phase + dt * 0.32 * self.animation_speed * power_scale).fract();
        self.text_field.caret_blink_phase = (self.text_field.caret_blink_phase + dt * 2.0).fract();

        let t = self.theme_transition.step(dt);
        self.current_theme = self.current_theme.lerp(&self.target_theme, t);

        self.button_press_spring.step(dt);
        self.button_jello_spring.step(dt);
        self.shader_btn_jello_spring.step(dt);
        self.top_btn_jello_spring.step(dt);
        self.button_smoke_spring.step(dt);
        for smoke_age in self.smoking_buttons.values_mut() {
            *smoke_age += dt * self.animation_speed * power_scale;
        }
        self.scrollable_text_overscroll_spring.step(dt);
        self.lazy_overscroll_spring.step(dt);
        self.progress_spring.step(dt);
        self.drop_target_glow_spring.step(dt);
        self.anim_card_scale_spring.step(dt);
        self.anim_card_corner_spring.step(dt);
    }

    /// Returns `true` if any spatial/effects spring is currently in flight or a drag gesture is active.
    pub fn has_active_spring_or_drag(&self) -> bool {
        !self.theme_transition.is_settled()
            || !self.button_press_spring.is_settled()
            || !self.button_jello_spring.is_settled()
            || !self.shader_btn_jello_spring.is_settled()
            || !self.top_btn_jello_spring.is_settled()
            || !self.button_smoke_spring.is_settled()
            || !self.scrollable_text_overscroll_spring.is_settled()
            || !self.lazy_overscroll_spring.is_settled()
            || !self.progress_spring.is_settled()
            || !self.drop_target_glow_spring.is_settled()
            || !self.anim_card_scale_spring.is_settled()
            || !self.anim_card_corner_spring.is_settled()
            || self.drag_drop.active_drag.is_some()
    }

    /// Computes volume-preserving jello squash-and-stretch bounds (`[x, y, width, height]`)
    /// from an underdamped spring displacement (`jello_val`).
    #[inline]
    pub fn apply_jello_wobble(r: Rect, jello_val: f32) -> [f32; 4] {
        let sx = (1.0 + jello_val * 0.055).clamp(0.86, 1.16);
        let sy = (1.0 - jello_val * 0.085).clamp(0.84, 1.18);
        let w = r.width * sx;
        let h = r.height * sy;
        [
            r.x + (r.width - w) * 0.5,
            r.y + (r.height - h) * 0.5,
            w,
            h,
        ]
    }

    /// Packs the entire visible scene (including virtualized `LazyColumn` items, scrollbars,
    /// floating drag-and-drop ghost preview, right-click frosted-glass context menu, and
    /// live performance sparkline) into 128-byte `SdfPrimitiveInstance`s for Vulkan rendering.
    pub fn build_sdf_instances(&self) -> Vec<SdfPrimitiveInstance> {
        use bench_nodes::*;
        let mut out = Vec::with_capacity(96);
        let th = &self.current_theme;
        let is_compose_ui = self.renderer_backend == RendererBackend::ComposeUi;
        let is_eco = self.power_mode == PowerMode::PowerSaving;
        let p = if is_compose_ui {
            2.0
        } else {
            th.shapes.shape_exponent_p
        };
        let full_clip = self.viewport.to_array();
        let filter_border = |b: BorderShaderEffect| -> BorderShaderEffect {
            if is_compose_ui || is_eco {
                BorderShaderEffect::None
            } else {
                b
            }
        };

        if is_compose_ui {
            // In Compose-UI comparison mode, render a flat Material 3 background surface over the wallpaper
            let bg = th.colors.background.with_alpha(1.0).to_array();
            out.push(SdfPrimitiveInstance {
                rect: full_clip,
                corner_radii: [0.0; 4],
                clip_rect: full_clip,
                fill_color_start: bg,
                fill_color_end: bg,
                border_color: [0.0; 4],
                shadow_color: [0.0; 4],
                params: [0.0, 0.0, 2.0, ShaderMaterialId::StandardSdf as u32 as f32],
            });
        }

        let base_material = if is_compose_ui {
            ShaderMaterialId::StandardSdf
        } else {
            match th.interaction_shader {
                InteractionShaderKind::IguanodonFieryPulse => {
                    ShaderMaterialId::SubtleGlassReflection
                }
                InteractionShaderKind::MaterialRipple => ShaderMaterialId::StandardSdf,
                InteractionShaderKind::FluentRevealHighlight => {
                    ShaderMaterialId::FluentRevealHighlight
                }
                InteractionShaderKind::CupertinoLiquidSpecular => ShaderMaterialId::FrostedGlass,
                InteractionShaderKind::ObsidianNeonPulse => ShaderMaterialId::ObsidianNeonPulse,
            }
        };

        // Top Bar & 3 Column Containers (demonstrating Gentle Smoke borders on TOP_BAR & MID_COL, and Fire border on LEFT_COL)
        let is_dark_mode = self.active_theme_mode == ThemeMode::Dark;
        let panel_alpha = if is_compose_ui {
            1.0
        } else if is_dark_mode {
            0.36
        } else {
            0.32
        };
        let elem_alpha = if is_compose_ui {
            1.0
        } else if is_dark_mode {
            0.50
        } else {
            0.46
        };
        let btn_alpha = if is_compose_ui {
            1.0
        } else if is_dark_mode {
            0.58
        } else {
            0.54
        };
        let subtle_glass_mat = if is_compose_ui {
            ShaderMaterialId::StandardSdf
        } else if base_material == ShaderMaterialId::ObsidianNeonPulse {
            ShaderMaterialId::ObsidianNeonPulse
        } else if base_material == ShaderMaterialId::FluentRevealHighlight {
            ShaderMaterialId::FluentRevealHighlight
        } else {
            ShaderMaterialId::SubtleGlassReflection
        };
        let panel_material = if is_compose_ui {
            ShaderMaterialId::StandardSdf
        } else if base_material == ShaderMaterialId::ObsidianNeonPulse {
            ShaderMaterialId::ObsidianNeonPulse
        } else {
            ShaderMaterialId::SubtleGlassReflection
        };
        for &panel in &[TOP_BAR, LEFT_COL, MID_COL, RIGHT_COL] {
            if let Some(r) = self.layout.bounds(panel) {
                let raw_border = if panel == LEFT_COL {
                    BorderShaderEffect::FireBorder
                } else if panel == TOP_BAR || panel == MID_COL {
                    BorderShaderEffect::GentleSmokeBorder
                } else {
                    BorderShaderEffect::PulsingFieryBorder
                };
                let panel_border_effect = filter_border(raw_border);
                out.push(SdfPrimitiveInstance {
                    rect: r.to_array(),
                    corner_radii: [th.shapes.radius_lg; 4],
                    clip_rect: full_clip,
                    fill_color_start: th.colors.surface.with_alpha(panel_alpha).to_array(),
                    fill_color_end: th
                        .colors
                        .surface_container
                        .with_alpha(panel_alpha)
                        .to_array(),
                    border_color: th.colors.outline.to_array(),
                    shadow_color: [0.0, 0.0, 0.0, 0.45],
                    params: [
                        th.shapes.border_width.max(1.5),
                        if is_eco { 4.0 } else { th.optics.shadow_elevation_px },
                        p,
                        pack_material_and_border(panel_material, panel_border_effect),
                    ],
                });
            }
        }

        // Helper to emit a borderless rising smoke plume (`ShaderMaterialId::GentleSmoke` with `border_w == 0.0`)
        // on any button that has been clicked, initiating smoothly and continuing to rise after release
        // while keeping the button's own border completely intact.
        let push_rising_smoke_plume =
            |out: &mut Vec<SdfPrimitiveInstance>, btn_node: NodeId, btn_rect: [f32; 4], radius: f32| {
                if !is_compose_ui && !is_eco {
                    if let Some(&smoke_age) = self.smoking_buttons.get(&btn_node) {
                        let smoke_a = ((smoke_age + 0.08) * 0.65).clamp(0.05, 0.42);
                        out.push(SdfPrimitiveInstance {
                            rect: btn_rect,
                            corner_radii: [radius; 4],
                            clip_rect: full_clip,
                            fill_color_start: [0.84, 0.90, 0.98, smoke_a],
                            fill_color_end: [0.84, 0.90, 0.98, smoke_a],
                            border_color: [0.0; 4],
                            shadow_color: [0.0; 4],
                            params: [
                                0.0,
                                0.0,
                                p,
                                pack_material_and_border(
                                    ShaderMaterialId::GentleSmoke,
                                    BorderShaderEffect::None,
                                ),
                            ],
                        });
                    }
                }
            };

        // 1. Labels & 2. Buttons (including Renderer Backend & Power Mode toggles in TOP_BAR)
        for &top_btn in &[RENDERER_BTN, POWER_BTN, THEME_BTN, MODE_BTN] {
            if let Some(r) = self.layout.bounds(top_btn) {
                let is_active_toggle = (top_btn == POWER_BTN && is_eco)
                    || (top_btn == RENDERER_BTN && !is_compose_ui);
                let fill_start = if is_active_toggle {
                    th.colors.primary_container.with_alpha(btn_alpha).to_array()
                } else {
                    th.colors.surface_container.with_alpha(elem_alpha).to_array()
                };
                let is_pressed_btn = self.last_pressed_button == Some(top_btn);
                let btn_rect = if is_compose_ui || !is_pressed_btn {
                    r.to_array()
                } else {
                    Self::apply_jello_wobble(r, self.top_btn_jello_spring.value)
                };
                out.push(SdfPrimitiveInstance {
                    rect: btn_rect,
                    corner_radii: [th.shapes.radius_sm; 4],
                    clip_rect: full_clip,
                    fill_color_start: fill_start,
                    fill_color_end: th.colors.surface.with_alpha(elem_alpha).to_array(),
                    border_color: th.colors.accent_glow.to_array(),
                    shadow_color: [0.0, 0.0, 0.0, 0.35],
                    params: [
                        th.shapes.border_width.max(1.4),
                        if is_eco { 2.0 } else { 6.0 },
                        p,
                        pack_material_and_border(
                            subtle_glass_mat,
                            filter_border(BorderShaderEffect::PulsingFieryBorder),
                        ),
                    ],
                });
                push_rising_smoke_plume(&mut out, top_btn, btn_rect, th.shapes.radius_sm);
            }
        }

        if let Some(r) = self.layout.bounds(PRIMARY_BTN) {
            let morph_r = (th.shapes.radius_md
                * (1.0 - self.button_press_spring.value * (1.0 - th.shapes.pressed_corner_morph)))
                .max(4.0);
            let btn_rect = if is_compose_ui {
                r.to_array()
            } else {
                Self::apply_jello_wobble(r, self.button_jello_spring.value)
            };
            out.push(SdfPrimitiveInstance {
                rect: btn_rect,
                corner_radii: [morph_r; 4],
                clip_rect: full_clip,
                fill_color_start: th.colors.primary.with_alpha(btn_alpha).to_array(),
                fill_color_end: th.colors.secondary.with_alpha(btn_alpha).to_array(),
                border_color: th.colors.accent_glow.to_array(),
                shadow_color: [0.0, 0.0, 0.0, 0.35],
                params: [
                    th.shapes.border_width.max(1.5),
                    8.0,
                    p,
                    pack_material_and_border(
                        subtle_glass_mat,
                        filter_border(BorderShaderEffect::FireBorder),
                    ),
                ],
            });
            push_rising_smoke_plume(&mut out, PRIMARY_BTN, btn_rect, morph_r);
        }

        if let Some(r) = self.layout.bounds(FIRE_SHADER_BTN) {
            let mat = if self.fire_shader_enabled && !is_compose_ui && !is_eco {
                ShaderMaterialId::ProceduralFire
            } else {
                subtle_glass_mat
            };
            let btn_rect = if is_compose_ui {
                r.to_array()
            } else {
                Self::apply_jello_wobble(r, self.shader_btn_jello_spring.value)
            };
            out.push(SdfPrimitiveInstance {
                rect: btn_rect,
                corner_radii: [th.shapes.radius_md; 4],
                clip_rect: full_clip,
                fill_color_start: th.colors.primary_container.with_alpha(btn_alpha).to_array(),
                fill_color_end: th.colors.tertiary.with_alpha(btn_alpha).to_array(),
                border_color: th.colors.accent_glow.to_array(),
                shadow_color: [1.0, 0.35, 0.05, 0.5],
                params: [
                    1.5,
                    12.0,
                    p,
                    pack_material_and_border(mat, filter_border(BorderShaderEffect::FireBorder)),
                ],
            });
            push_rising_smoke_plume(&mut out, FIRE_SHADER_BTN, btn_rect, th.shapes.radius_md);
        }

        // Screen FX button (cycles the full-screen Rain Drops / Monarch Butterflies overlay)
        if let Some(r) = self.layout.bounds(SCREEN_FX_BTN) {
            let fx_on = self.screen_fx != ScreenFx::Off;
            let btn_rect = if is_compose_ui {
                r.to_array()
            } else {
                Self::apply_jello_wobble(r, self.shader_btn_jello_spring.value)
            };
            out.push(SdfPrimitiveInstance {
                rect: btn_rect,
                corner_radii: [th.shapes.radius_md; 4],
                clip_rect: full_clip,
                fill_color_start: th.colors.primary_container.with_alpha(btn_alpha).to_array(),
                fill_color_end: th.colors.secondary.with_alpha(btn_alpha).to_array(),
                border_color: th.colors.accent_glow.to_array(),
                shadow_color: [0.0, 0.0, 0.0, 0.3],
                params: [
                    if fx_on { 1.8 } else { 1.2 },
                    8.0,
                    p,
                    pack_material_and_border(subtle_glass_mat, BorderShaderEffect::None),
                ],
            });
        }

        // 3. Scrollable Text + Scrollbar Track & Thumb (with Gentle Smoke Border & overspring offset)
        if let Some(r) = self.layout.bounds(SCROLLABLE_TEXT) {
            out.push(SdfPrimitiveInstance {
                rect: r.to_array(),
                corner_radii: [th.shapes.radius_sm; 4],
                clip_rect: full_clip,
                fill_color_start: th.colors.surface_container.with_alpha(elem_alpha).to_array(),
                fill_color_end: th.colors.surface.with_alpha(elem_alpha).to_array(),
                border_color: th.colors.outline.to_array(),
                shadow_color: [0.0; 4],
                params: [
                    th.shapes.border_width.max(1.5),
                    0.0,
                    p,
                    pack_material_and_border(
                        subtle_glass_mat,
                        filter_border(BorderShaderEffect::GentleSmokeBorder),
                    ),
                ],
            });
            // Scrollbar track & thumb
            let sb = &self.scrollable_text_scrollbar;
            out.push(SdfPrimitiveInstance {
                rect: sb.track_rect.to_array(),
                corner_radii: [4.0; 4],
                clip_rect: r.to_array(),
                fill_color_start: th.colors.surface_bright.with_alpha(0.35).to_array(),
                fill_color_end: th.colors.surface_bright.with_alpha(0.35).to_array(),
                border_color: [0.0; 4],
                shadow_color: [0.0; 4],
                params: [0.0, 0.0, 2.0, ShaderMaterialId::StandardSdf as u32 as f32],
            });
            let mut thumb_arr = sb.thumb_rect.to_array();
            thumb_arr[1] = (thumb_arr[1] - self.scrollable_text_overscroll_spring.value * 0.25)
                .clamp(r.y + 2.0, (r.y + r.height - thumb_arr[3] - 2.0).max(r.y + 2.0));
            out.push(SdfPrimitiveInstance {
                rect: thumb_arr,
                corner_radii: [4.0; 4],
                clip_rect: r.to_array(),
                fill_color_start: th.colors.primary.with_alpha(0.75).to_array(),
                fill_color_end: th.colors.accent_glow.with_alpha(0.75).to_array(),
                border_color: [0.0; 4],
                shadow_color: [0.0; 4],
                params: [0.0, 0.0, 2.0, ShaderMaterialId::StandardSdf as u32 as f32],
            });
        }

        // 4. LazyColumn (10,000 items -> only visible slice materialized!) + Scrollbar + Overspring Bounce
        if let Some(r) = self.layout.bounds(LAZY_COLUMN) {
            let overscroll_y = self.lazy_overscroll_spring.value;
            let default_item_border = filter_border(BorderShaderEffect::PulsingFieryBorder);
            for item_idx in self.lazy_layout.visible_range.clone() {
                let mut item_r = self.lazy_layout.item_rect(r, item_idx);
                item_r.y -= overscroll_y;
                let is_selected = self.selected_lazy_item == Some(item_idx);
                let fill = if is_selected {
                    th.colors.primary_container.with_alpha(btn_alpha)
                } else {
                    th.colors.surface_bright.with_alpha(elem_alpha)
                };
                out.push(SdfPrimitiveInstance {
                    rect: item_r.to_array(),
                    corner_radii: [th.shapes.radius_sm; 4],
                    clip_rect: r.to_array(),
                    fill_color_start: fill.to_array(),
                    fill_color_end: th.colors.surface_container.with_alpha(elem_alpha).to_array(),
                    border_color: th.colors.outline.to_array(),
                    shadow_color: [0.0; 4],
                    params: [
                        th.shapes.border_width,
                        0.0,
                        p,
                        pack_material_and_border(subtle_glass_mat, default_item_border),
                    ],
                });
            }
            if overscroll_y.abs() > 1.0 {
                let glow_h = (overscroll_y.abs() * 0.35).clamp(4.0, 18.0);
                let glow_y = if overscroll_y < 0.0 {
                    r.y
                } else {
                    r.y + r.height - glow_h
                };
                out.push(SdfPrimitiveInstance {
                    rect: [r.x + 6.0, glow_y, (r.width - 24.0).max(16.0), glow_h],
                    corner_radii: [glow_h * 0.5; 4],
                    clip_rect: r.to_array(),
                    fill_color_start: th.colors.primary.with_alpha(0.65).to_array(),
                    fill_color_end: th.colors.accent_glow.with_alpha(0.65).to_array(),
                    border_color: [0.0; 4],
                    shadow_color: [0.0; 4],
                    params: [
                        0.0,
                        4.0,
                        2.0,
                        ShaderMaterialId::ColorCyclingGlowbar as u32 as f32,
                    ],
                });
            }
            let sb = &self.lazy_layout.scrollbar;
            out.push(SdfPrimitiveInstance {
                rect: sb.track_rect.to_array(),
                corner_radii: [4.0; 4],
                clip_rect: r.to_array(),
                fill_color_start: th.colors.surface_container.with_alpha(0.40).to_array(),
                fill_color_end: th.colors.surface_container.with_alpha(0.40).to_array(),
                border_color: [0.0; 4],
                shadow_color: [0.0; 4],
                params: [0.0, 0.0, 2.0, ShaderMaterialId::StandardSdf as u32 as f32],
            });
            out.push(SdfPrimitiveInstance {
                rect: sb.thumb_rect.to_array(),
                corner_radii: [4.0; 4],
                clip_rect: r.to_array(),
                fill_color_start: th.colors.primary.with_alpha(0.75).to_array(),
                fill_color_end: th.colors.accent_glow.with_alpha(0.75).to_array(),
                border_color: [0.0; 4],
                shadow_color: [0.0; 4],
                params: [0.0, 0.0, 2.0, ShaderMaterialId::StandardSdf as u32 as f32],
            });
        }

        // 5. Progress Bars (Determinate & Indeterminate Color-Cycling Glowbar)
        if let Some(r) = self.layout.bounds(PROGRESS_DETERMINATE) {
            out.push(SdfPrimitiveInstance {
                rect: r.to_array(),
                corner_radii: [r.height * 0.5; 4],
                clip_rect: full_clip,
                fill_color_start: th.colors.surface_bright.with_alpha(elem_alpha).to_array(),
                fill_color_end: th.colors.surface_bright.with_alpha(elem_alpha).to_array(),
                border_color: th.colors.outline.to_array(),
                shadow_color: [0.0; 4],
                params: [th.shapes.border_width, 0.0, 2.0, subtle_glass_mat as u32 as f32],
            });
            let fill_w = (r.width * self.progress_spring.value.clamp(0.0, 1.0)).max(4.0);
            out.push(SdfPrimitiveInstance {
                rect: [r.x, r.y, fill_w, r.height],
                corner_radii: [r.height * 0.5; 4],
                clip_rect: r.to_array(),
                fill_color_start: th.colors.primary.with_alpha(0.68).to_array(),
                fill_color_end: th.colors.accent_glow.with_alpha(0.68).to_array(),
                border_color: [0.0; 4],
                shadow_color: [0.0; 4],
                params: [
                    0.0,
                    4.0,
                    2.0,
                    ShaderMaterialId::ColorCyclingGlowbar as u32 as f32,
                ],
            });
        }

        if let Some(r) = self.layout.bounds(PROGRESS_INDETERMINATE) {
            let seg_w = r.width * 0.35;
            let seg_x = r.x + (r.width - seg_w) * self.indeterminate_phase;
            out.push(SdfPrimitiveInstance {
                rect: [seg_x, r.y, seg_w, r.height],
                corner_radii: [r.height * 0.5; 4],
                clip_rect: r.to_array(),
                fill_color_start: th.colors.secondary.with_alpha(0.68).to_array(),
                fill_color_end: th.colors.tertiary.with_alpha(0.68).to_array(),
                border_color: th.colors.outline.to_array(),
                shadow_color: [0.0; 4],
                params: [
                    th.shapes.border_width,
                    0.0,
                    2.0,
                    ShaderMaterialId::ColorCyclingGlowbar as u32 as f32,
                ],
            });
        }

        // 6. Drag & Drop Source Cards and Drop Target Bucket (Showcasing Flowing Gradient + Fire Border, Pulsing Lights + Smoke Border, Subtle Glass Reflection + Smoke Border)
        for &card in &[DRAGGABLE_CARD_A, DRAGGABLE_CARD_B, DROP_TARGET_BUCKET] {
            if let Some(r) = self.layout.bounds(card) {
                let is_drop_bucket = card == DROP_TARGET_BUCKET;
                let border_w = if is_drop_bucket {
                    (th.shapes.border_width + self.drop_target_glow_spring.value * 2.5).max(1.5)
                } else {
                    th.shapes.border_width.max(1.5)
                };
                let (raw_mat, raw_border, fill_start, fill_end) = match card {
                    DRAGGABLE_CARD_A => (
                        ShaderMaterialId::FlowingGentleGradient,
                        BorderShaderEffect::FireBorder,
                        [0.98, 0.84, 0.22, elem_alpha + 0.08],
                        [1.0, 0.98, 0.88, elem_alpha + 0.08],
                    ),
                    DRAGGABLE_CARD_B => (
                        ShaderMaterialId::GentlePulsingLights,
                        BorderShaderEffect::GentleSmokeBorder,
                        th.colors.surface_bright.with_alpha(elem_alpha).to_array(),
                        th.colors.surface_container.with_alpha(elem_alpha).to_array(),
                    ),
                    _ => (
                        ShaderMaterialId::SubtleGlassReflection,
                        BorderShaderEffect::GentleSmokeBorder,
                        th.colors.surface_bright.with_alpha(elem_alpha).to_array(),
                        th.colors.surface_container.with_alpha(elem_alpha).to_array(),
                    ),
                };
                let card_mat = if is_compose_ui {
                    ShaderMaterialId::StandardSdf
                } else {
                    raw_mat
                };
                let border_eff = filter_border(raw_border);
                out.push(SdfPrimitiveInstance {
                    rect: r.to_array(),
                    corner_radii: [th.shapes.radius_md; 4],
                    clip_rect: full_clip,
                    fill_color_start: fill_start,
                    fill_color_end: fill_end,
                    border_color: th.colors.accent_glow.to_array(),
                    shadow_color: [0.0, 0.0, 0.0, 0.4],
                    params: [
                        border_w,
                        if is_eco { 3.0 } else { 8.0 },
                        p,
                        pack_material_and_border(card_mat, border_eff),
                    ],
                });
            }
        }

        // Animation Speed Slider (`ANIM_SPEED_SLIDER`): Interactive 0.0x..2.0x speed control with Gentle Smoke border
        if let Some(r) = self.layout.bounds(ANIM_SPEED_SLIDER) {
            out.push(SdfPrimitiveInstance {
                rect: r.to_array(),
                corner_radii: [th.shapes.radius_md; 4],
                clip_rect: full_clip,
                fill_color_start: th.colors.surface_container.with_alpha(elem_alpha).to_array(),
                fill_color_end: th.colors.surface.with_alpha(elem_alpha).to_array(),
                border_color: th.colors.accent_glow.to_array(),
                shadow_color: [0.0, 0.0, 0.0, 0.35],
                params: [
                    th.shapes.border_width.max(1.5),
                    if is_eco { 2.0 } else { 6.0 },
                    p,
                    pack_material_and_border(
                        subtle_glass_mat,
                        filter_border(BorderShaderEffect::GentleSmokeBorder),
                    ),
                ],
            });
            let track_x = r.x + 14.0;
            let track_w = (r.width - 28.0).max(24.0);
            let track_h = 8.0_f32;
            let track_y = r.y + r.height - 14.0;
            let norm = (self.animation_speed / 2.0).clamp(0.0, 1.0);
            out.push(SdfPrimitiveInstance {
                rect: [track_x, track_y, track_w, track_h],
                corner_radii: [4.0; 4],
                clip_rect: r.to_array(),
                fill_color_start: th.colors.surface_bright.with_alpha(elem_alpha).to_array(),
                fill_color_end: th.colors.surface_bright.with_alpha(elem_alpha).to_array(),
                border_color: [0.0; 4],
                shadow_color: [0.0; 4],
                params: [0.0, 0.0, 2.0, ShaderMaterialId::StandardSdf as u32 as f32],
            });
            let fill_w = (track_w * norm).max(6.0);
            out.push(SdfPrimitiveInstance {
                rect: [track_x, track_y, fill_w, track_h],
                corner_radii: [4.0; 4],
                clip_rect: r.to_array(),
                fill_color_start: th.colors.primary.with_alpha(0.68).to_array(),
                fill_color_end: th.colors.accent_glow.with_alpha(0.68).to_array(),
                border_color: [0.0; 4],
                shadow_color: [0.0; 4],
                params: [
                    0.0,
                    2.0,
                    2.0,
                    ShaderMaterialId::ColorCyclingGlowbar as u32 as f32,
                ],
            });
            let thumb_r = 16.0_f32;
            let thumb_x = (track_x + track_w * norm - thumb_r * 0.5)
                .clamp(track_x - 2.0, track_x + track_w - thumb_r + 2.0);
            let thumb_y = track_y + (track_h - thumb_r) * 0.5;
            out.push(SdfPrimitiveInstance {
                rect: [thumb_x, thumb_y, thumb_r, thumb_r],
                corner_radii: [thumb_r * 0.5; 4],
                clip_rect: r.to_array(),
                fill_color_start: th.colors.accent_glow.with_alpha(0.85).to_array(),
                fill_color_end: th.colors.primary.with_alpha(0.85).to_array(),
                border_color: th.colors.on_primary.to_array(),
                shadow_color: [0.0, 0.0, 0.0, 0.45],
                params: [1.5, 4.0, 2.0, ShaderMaterialId::StandardSdf as u32 as f32],
            });
        }

        // Framerate Limiter Radio Group (`FPS_LIMIT_RADIO_GROUP`): 8 radio buttons (15, 30, 45, 60, 75, 90, 120, Unlimited)
        if let Some(r) = self.layout.bounds(FPS_LIMIT_RADIO_GROUP) {
            out.push(SdfPrimitiveInstance {
                rect: r.to_array(),
                corner_radii: [th.shapes.radius_md; 4],
                clip_rect: full_clip,
                fill_color_start: th.colors.surface_container.with_alpha(elem_alpha).to_array(),
                fill_color_end: th.colors.surface.with_alpha(elem_alpha).to_array(),
                border_color: th.colors.accent_glow.to_array(),
                shadow_color: [0.0, 0.0, 0.0, 0.35],
                params: [
                    th.shapes.border_width.max(1.5),
                    if is_eco { 2.0 } else { 6.0 },
                    p,
                    pack_material_and_border(
                        subtle_glass_mat,
                        filter_border(BorderShaderEffect::GentleSmokeBorder),
                    ),
                ],
            });

            let pad_x = 6.0_f32;
            let pad_y = 4.0_f32;
            let cell_w = ((r.width - pad_x * 2.0) / 4.0).max(20.0);
            let cell_h = ((r.height - pad_y * 2.0) / 2.0).max(16.0);
            let effective_limit = self.effective_frame_rate_limit();

            for (idx, preset) in FrameRateLimit::ALL.iter().copied().enumerate() {
                let col = idx % 4;
                let row = idx / 4;
                let cx = r.x + pad_x + (col as f32) * cell_w;
                let cy = r.y + pad_y + (row as f32) * cell_h;
                let is_effective = preset == effective_limit;
                let is_selected = preset == self.frame_rate_limit;

                // Option pill background
                if is_effective || is_selected {
                    let pill_fill_start = if is_effective {
                        th.colors.primary_container.with_alpha(btn_alpha).to_array()
                    } else {
                        th.colors.surface_bright.with_alpha(elem_alpha * 0.7).to_array()
                    };
                    let pill_fill_end = if is_effective {
                        th.colors.primary.with_alpha(elem_alpha).to_array()
                    } else {
                        th.colors.surface_container.with_alpha(elem_alpha * 0.7).to_array()
                    };
                    let pill_border = if is_effective {
                        th.colors.accent_glow.to_array()
                    } else {
                        th.colors.outline.to_array()
                    };
                    out.push(SdfPrimitiveInstance {
                        rect: [cx + 1.5, cy + 1.5, (cell_w - 3.0).max(12.0), (cell_h - 3.0).max(12.0)],
                        corner_radii: [6.0; 4],
                        clip_rect: r.to_array(),
                        fill_color_start: pill_fill_start,
                        fill_color_end: pill_fill_end,
                        border_color: pill_border,
                        shadow_color: [0.0; 4],
                        params: [1.0, 0.0, p, ShaderMaterialId::StandardSdf as u32 as f32],
                    });
                }

                // Radio outer ring (circular SDF with p = 2.0)
                let ring_d = 12.0_f32;
                let ring_x = cx + 5.0;
                let ring_y = cy + (cell_h - ring_d) * 0.5;
                let ring_border_col = if is_effective {
                    th.colors.accent_glow.to_array()
                } else {
                    th.colors.outline.to_array()
                };
                out.push(SdfPrimitiveInstance {
                    rect: [ring_x, ring_y, ring_d, ring_d],
                    corner_radii: [ring_d * 0.5; 4],
                    clip_rect: r.to_array(),
                    fill_color_start: th.colors.surface.with_alpha(elem_alpha * 0.85).to_array(),
                    fill_color_end: th.colors.surface.with_alpha(elem_alpha * 0.85).to_array(),
                    border_color: ring_border_col,
                    shadow_color: [0.0; 4],
                    params: [1.5, 0.0, 2.0, ShaderMaterialId::StandardSdf as u32 as f32],
                });

                // Radio inner active dot
                if is_effective || is_selected {
                    let dot_d = 6.0_f32;
                    let dot_col = if is_effective {
                        th.colors.accent_glow.to_array()
                    } else {
                        th.colors.secondary.with_alpha(0.75).to_array()
                    };
                    out.push(SdfPrimitiveInstance {
                        rect: [ring_x + 3.0, ring_y + 3.0, dot_d, dot_d],
                        corner_radii: [dot_d * 0.5; 4],
                        clip_rect: r.to_array(),
                        fill_color_start: dot_col,
                        fill_color_end: dot_col,
                        border_color: [0.0; 4],
                        shadow_color: [0.0; 4],
                        params: [0.0, 0.0, 2.0, ShaderMaterialId::StandardSdf as u32 as f32],
                    });
                }
            }
        }

        // 7. Edit Text Entry (`TextField`) + Blinking Caret
        if let Some(r) = self.layout.bounds(EDIT_TEXT_FIELD) {
            let border_c = if self.text_field.focused {
                th.colors.primary
            } else {
                th.colors.outline
            };
            out.push(SdfPrimitiveInstance {
                rect: r.to_array(),
                corner_radii: [th.shapes.radius_sm; 4],
                clip_rect: full_clip,
                fill_color_start: th.colors.surface_container.with_alpha(elem_alpha).to_array(),
                fill_color_end: th.colors.surface.with_alpha(elem_alpha).to_array(),
                border_color: border_c.to_array(),
                shadow_color: [0.0; 4],
                params: [
                    if self.text_field.focused {
                        2.0
                    } else {
                        th.shapes.border_width
                    },
                    0.0,
                    p,
                    pack_material_and_border(
                        subtle_glass_mat,
                        filter_border(BorderShaderEffect::PulsingFieryBorder),
                    ),
                ],
            });
            if self.text_field.focused && self.text_field.caret_blink_phase < 0.5 {
                let caret_x =
                    r.x + 14.0 + (self.text_field.cursor_byte.min(32) as f32) * 8.0;
                out.push(SdfPrimitiveInstance {
                    rect: [caret_x, r.y + 8.0, 2.0, r.height - 16.0],
                    corner_radii: [1.0; 4],
                    clip_rect: r.to_array(),
                    fill_color_start: th.colors.accent_glow.to_array(),
                    fill_color_end: th.colors.accent_glow.to_array(),
                    border_color: [0.0; 4],
                    shadow_color: [0.0; 4],
                    params: [0.0, 0.0, 2.0, ShaderMaterialId::StandardSdf as u32 as f32],
                });
            }
        }

        if let Some(r) = self.layout.bounds(CONTEXT_MENU_REGION) {
            out.push(SdfPrimitiveInstance {
                rect: r.to_array(),
                corner_radii: [th.shapes.radius_sm; 4],
                clip_rect: full_clip,
                fill_color_start: th.colors.surface_container.with_alpha(elem_alpha).to_array(),
                fill_color_end: th.colors.surface.with_alpha(elem_alpha).to_array(),
                border_color: th.colors.outline.to_array(),
                shadow_color: [0.0; 4],
                params: [
                    th.shapes.border_width.max(1.5),
                    0.0,
                    p,
                    pack_material_and_border(
                        subtle_glass_mat,
                        filter_border(BorderShaderEffect::GentleSmokeBorder),
                    ),
                ],
            });
        }

        // 9. Image Widget (with SDF squircle corner clipping, Water Ripple shader & Fire Border)
        if let Some(r) = self.layout.bounds(SHOWCASE_IMAGE) {
            let mat = if self.image_water_ripple_active && !is_compose_ui && !is_eco {
                ShaderMaterialId::WaterRipple
            } else {
                ShaderMaterialId::TexturedImage
            };
            out.push(SdfPrimitiveInstance {
                rect: r.to_array(),
                corner_radii: [th.shapes.radius_lg; 4],
                clip_rect: full_clip,
                fill_color_start: [0.36, 0.78, 0.96, elem_alpha],
                fill_color_end: [0.62, 0.50, 0.96, elem_alpha],
                border_color: th.colors.outline.to_array(),
                shadow_color: [0.0, 0.0, 0.0, 0.45],
                params: [
                    th.shapes.border_width.max(1.5),
                    if is_eco { 4.0 } else { 10.0 },
                    p,
                    pack_material_and_border(
                        mat,
                        filter_border(BorderShaderEffect::FireBorder),
                    ),
                ],
            });
        }

        // 10. Animated Spring & Shader Playground Card (Cycles through Gentle Smoke, Pulsing Lights, Reflective Glass, Subtle Reflection, Glowbar, Flowing Gradient, Fire, Water Ripple)
        if let Some(r) = self.layout.bounds(ANIMATED_SHADER_CARD) {
            let scale = self.anim_card_scale_spring.value;
            let corner_r = self.anim_card_corner_spring.value;
            let w = r.width * scale;
            let h = r.height * scale;
            let scaled_rect = Rect::new(
                r.x + (r.width - w) * 0.5,
                r.y + (r.height - h) * 0.5,
                w,
                h,
            );
            let card_rect = if is_compose_ui {
                scaled_rect.to_array()
            } else {
                Self::apply_jello_wobble(scaled_rect, self.shader_btn_jello_spring.value * 0.6)
            };
            let showcase_mat = if is_compose_ui {
                ShaderMaterialId::StandardSdf
            } else {
                self.active_showcase_shader
            };
            out.push(SdfPrimitiveInstance {
                rect: card_rect,
                corner_radii: [corner_r; 4],
                clip_rect: full_clip,
                fill_color_start: th.colors.primary_container.with_alpha(btn_alpha).to_array(),
                fill_color_end: th.colors.tertiary.with_alpha(btn_alpha).to_array(),
                border_color: th.colors.accent_glow.to_array(),
                shadow_color: [0.0, 0.0, 0.0, 0.5],
                params: [
                    1.5,
                    if is_eco { 4.0 } else { 14.0 },
                    p,
                    pack_material_and_border(
                        showcase_mat,
                        filter_border(BorderShaderEffect::GentleSmokeBorder),
                    ),
                ],
            });
        }

        // 11. Built-In Performance Telemetry Indicator (`PerfOverlay`)
        if let Some(r) = self.layout.bounds(PERF_OVERLAY) {
            let overlay_mat = if is_compose_ui {
                ShaderMaterialId::StandardSdf
            } else if base_material == ShaderMaterialId::ObsidianNeonPulse {
                ShaderMaterialId::ObsidianNeonPulse
            } else {
                ShaderMaterialId::SubtleGlassReflection
            };
            out.push(SdfPrimitiveInstance {
                rect: r.to_array(),
                corner_radii: [th.shapes.radius_sm; 4],
                clip_rect: full_clip,
                fill_color_start: th.colors.surface_container.with_alpha(elem_alpha).to_array(),
                fill_color_end: th.colors.background.with_alpha(elem_alpha).to_array(),
                border_color: th.colors.accent_glow.to_array(),
                shadow_color: [0.0; 4],
                params: [
                    th.shapes.border_width,
                    4.0,
                    p,
                    pack_material_and_border(
                        overlay_mat,
                        filter_border(BorderShaderEffect::PulsingFieryBorder),
                    ),
                ],
            });
        }

        out
    }

    /// Builds top-layer Z-ordered overlay `SdfPrimitiveInstance`s (Right-Click Context Menu Popup
    /// and Floating Drag-and-Drop Ghost Preview) that composite on top of both base widgets and
    /// base widget text overlays.
    pub fn build_overlay_sdf_instances(&self) -> Vec<SdfPrimitiveInstance> {
        let mut out = Vec::new();
        let th = &self.current_theme;
        let p = if self.renderer_backend == RendererBackend::ComposeUi {
            2.0
        } else {
            th.shapes.shape_exponent_p
        };
        let full_clip = self.viewport.to_array();
        let is_elite = matches!(
            th.interaction_shader,
            InteractionShaderKind::ObsidianNeonPulse
        );
        let popup_mat = if is_elite {
            ShaderMaterialId::ObsidianNeonPulse
        } else {
            ShaderMaterialId::FrostedGlass
        };

        if let Some(drag) = &self.drag_drop.active_drag {
            out.push(SdfPrimitiveInstance {
                rect: [
                    drag.current_pos.x - 100.0,
                    drag.current_pos.y - 24.0,
                    200.0,
                    48.0,
                ],
                corner_radii: [th.shapes.radius_md; 4],
                clip_rect: full_clip,
                fill_color_start: th.colors.primary.with_alpha(0.82).to_array(),
                fill_color_end: th.colors.secondary.with_alpha(0.86).to_array(),
                border_color: th.colors.accent_glow.to_array(),
                shadow_color: [0.0, 0.0, 0.0, 0.65],
                params: [2.0, 18.0, p, popup_mat as u32 as f32],
            });
        }

        // 8. Top-Layer Z-Ordered Right-Click Context Menu Popup (Frosted Glass, 52dp per item)
        if self.context_menu.is_open {
            let menu_w = 296.0_f32;
            let item_h = 52.0_f32.max(MIN_TOUCH_TARGET_DP);
            let menu_h = (self.context_menu.items.len() as f32 * item_h) + 12.0;
            let mx = self
                .context_menu
                .anchor_pos
                .x
                .min((self.viewport.width - menu_w - 8.0).max(0.0));
            let my = self
                .context_menu
                .anchor_pos
                .y
                .min((self.viewport.height - menu_h - 8.0).max(0.0));
            out.push(SdfPrimitiveInstance {
                rect: [mx, my, menu_w, menu_h],
                corner_radii: [th.shapes.radius_md; 4],
                clip_rect: full_clip,
                fill_color_start: th.colors.surface_bright.with_alpha(0.76).to_array(),
                fill_color_end: th.colors.surface.with_alpha(0.84).to_array(),
                border_color: th.colors.accent_glow.to_array(),
                shadow_color: [0.0, 0.0, 0.0, 0.68],
                params: [
                    th.shapes.border_width,
                    20.0,
                    p,
                    popup_mat as u32 as f32,
                ],
            });

            // Hover highlight on whichever menu item the pointer is currently over
            let menu_rect = Rect::new(mx, my, menu_w, menu_h);
            if menu_rect.contains(self.pointer_pos) {
                let rel_y = (self.pointer_pos.y - my - 6.0).max(0.0);
                let hover_idx = (rel_y / item_h).floor() as usize;
                if hover_idx < self.context_menu.items.len() {
                    let hy = my + 6.0 + (hover_idx as f32) * item_h;
                    out.push(SdfPrimitiveInstance {
                        rect: [mx + 6.0, hy + 2.0, menu_w - 12.0, item_h - 4.0],
                        corner_radii: [th.shapes.radius_sm; 4],
                        clip_rect: menu_rect.to_array(),
                        fill_color_start: th.colors.primary_container.with_alpha(0.75).to_array(),
                        fill_color_end: th.colors.primary.with_alpha(0.45).to_array(),
                        border_color: th.colors.accent_glow.to_array(),
                        shadow_color: [0.0; 4],
                        params: [1.0, 0.0, p, popup_mat as u32 as f32],
                    });
                }
            }
        }

        out
    }

    /// Builds the complete GPU instance stream for hardware Vulkan rendering:
    /// 1. Fullscreen background (`ElectricJellyfish` or `StandardSdf`)
    /// 2. Base widget `SdfPrimitiveInstance`s
    /// 3. Base widget `GlyphAtlas` typography quads
    /// 4. Top-layer overlay `SdfPrimitiveInstance`s (context menu + drag ghost)
    /// 5. Top-layer overlay `GlyphAtlas` typography quads
    /// Returns `(gpu_instances, materialized_widget_node_count)`.
    pub fn build_complete_gpu_instances(&self) -> (Vec<SdfPrimitiveInstance>, usize) {
        let base_widgets = self.build_sdf_instances();
        let overlay_widgets = self.build_overlay_sdf_instances();
        let materialized_nodes = base_widgets.len() + overlay_widgets.len();

        let mut out = Vec::with_capacity(materialized_nodes + 384);
        let bg_mat = if self.renderer_backend == RendererBackend::ComposeUi {
            ShaderMaterialId::StandardSdf
        } else {
            ShaderMaterialId::ElectricJellyfish
        };
        let bg_col = self.current_theme.colors.background.to_array();
        out.push(SdfPrimitiveInstance {
            rect: [
                0.0,
                0.0,
                self.viewport.width.max(1.0),
                self.viewport.height.max(1.0),
            ],
            corner_radii: [0.0; 4],
            clip_rect: [
                0.0,
                0.0,
                self.viewport.width.max(1.0),
                self.viewport.height.max(1.0),
            ],
            fill_color_start: bg_col,
            fill_color_end: bg_col,
            border_color: [0.0; 4],
            shadow_color: [0.0; 4],
            params: [0.0, 0.0, 2.0, bg_mat as u32 as f32],
        });

        out.extend_from_slice(&base_widgets);
        self.append_text_glyph_instances(&mut out);
        self.append_screen_fx_instances(&mut out);

        if !overlay_widgets.is_empty() {
            out.extend_from_slice(&overlay_widgets);
            self.append_overlay_text_glyph_instances(&mut out);
        }

        (out, materialized_nodes)
    }

    /// Appends the active full-screen, touch-transparent effect overlay (`ScreenFx`) above all
    /// widgets and text so the rain refracts them and butterflies can perch on icons & buttons.
    pub fn append_screen_fx_instances(&self, out: &mut Vec<SdfPrimitiveInstance>) {
        if self.screen_fx == ScreenFx::Off || self.renderer_backend == RendererBackend::ComposeUi {
            return;
        }
        let full = [
            0.0,
            0.0,
            self.viewport.width.max(1.0),
            self.viewport.height.max(1.0),
        ];
        let mut inst = SdfPrimitiveInstance {
            rect: full,
            corner_radii: [0.0; 4],
            clip_rect: full,
            fill_color_start: [1.0, 1.0, 1.0, 0.85],
            fill_color_end: [0.55, 0.6, 1.0, 2.0],
            border_color: [0.0; 4],
            shadow_color: [0.0; 4],
            params: [0.0, 0.0, 2.0, 0.0],
        };
        match self.screen_fx {
            ScreenFx::Off => {}
            ScreenFx::RainDrops => {
                inst.fill_color_end = [0.55, 0.6, 1.0, 2.0];
                inst.params[3] = ShaderMaterialId::GlobalRaindrops as u32 as f32;
                out.push(inst);
            }
            ScreenFx::MonarchButterflies => {
                use iguanodon_shaders::monarch;
                let params = monarch::MonarchParams {
                    intensity: 0.9,
                    density: 0.55,
                    variation: 0.6,
                    size_scale: 1.0,
                };
                let perches = monarch::select_perches(out, full, params.density, self.time_sec);
                let records = monarch::pose_instances(full, self.time_sec, params, &perches);
                inst.fill_color_start[3] = params.intensity;
                inst.fill_color_end = [params.density, params.variation, params.size_scale, 2.0];
                inst.shadow_color = [records.len() as f32, monarch::POSE_MAGIC, self.time_sec, 0.0];
                inst.params[3] = ShaderMaterialId::GlobalMonarchButterflies as u32 as f32;
                out.extend(records);
                out.push(inst);
            }
        }
    }

    /// Appends GPU `GlyphAtlas` quad instances for all 11 components in the benchmark app.
    pub fn append_text_glyph_instances(&self, out: &mut Vec<SdfPrimitiveInstance>) {
        use bench_nodes::*;
        if self.viewport.width < 320.0 || self.viewport.height < 200.0 {
            return;
        }
        let th = &self.current_theme;
        let on_surf = th.colors.on_surface;
        let on_prim = th.colors.on_primary;
        let accent = th.colors.accent_glow;

        if let Some(r) = self.layout.bounds(HEADLINE_LABEL) {
            let headline = if r.width < 240.0 {
                "Iguanodon"
            } else {
                self.headline_text.as_str()
            };
            push_gpu_text_glyphs(
                out,
                Point::new(r.x + 10.0, r.y + (r.height - 26.0) * 0.5),
                headline,
                on_surf,
                r,
                true,
            );
        }
        if let Some(r) = self.layout.bounds(RENDERER_BTN) {
            let label = if r.width < 130.0 {
                self.renderer_backend.short_name().to_string()
            } else {
                format!("UI: {}", self.renderer_backend.name())
            };
            push_gpu_text_glyphs(
                out,
                Point::new(r.x + 8.0, r.y + (r.height - 21.0) * 0.5),
                &label,
                accent,
                r,
                false,
            );
        }
        if let Some(r) = self.layout.bounds(POWER_BTN) {
            let label = if r.width < 110.0 {
                format!("Pwr:{}", self.power_mode.short_name())
            } else {
                format!("Pwr: {}", self.power_mode.short_name())
            };
            push_gpu_text_glyphs(
                out,
                Point::new(r.x + 8.0, r.y + (r.height - 21.0) * 0.5),
                &label,
                accent,
                r,
                false,
            );
        }
        if let Some(r) = self.layout.bounds(THEME_BTN) {
            let label = if r.width < 145.0 {
                self.active_theme_id.short_name().to_string()
            } else {
                format!("Theme: {}", self.active_theme_id.short_name())
            };
            push_gpu_text_glyphs(
                out,
                Point::new(r.x + 8.0, r.y + (r.height - 21.0) * 0.5),
                &label,
                accent,
                r,
                false,
            );
        }
        if let Some(r) = self.layout.bounds(MODE_BTN) {
            let label = if r.width < 110.0 {
                self.active_theme_mode.name().to_string()
            } else {
                format!("Mode: {}", self.active_theme_mode.name())
            };
            push_gpu_text_glyphs(
                out,
                Point::new(r.x + 8.0, r.y + (r.height - 21.0) * 0.5),
                &label,
                accent,
                r,
                false,
            );
        }
        if let Some(r) = self.layout.bounds(PERF_OVERLAY) {
            let perf_str = if r.width < 200.0 {
                format!("{:.0} FPS", self.telemetry.avg_fps())
            } else {
                format!(
                    "FPS:{:.0} 1%:{:.0} Nodes:{}/{}",
                    self.telemetry.avg_fps(),
                    self.telemetry.one_percent_low_fps(),
                    self.telemetry.latest().materialized_nodes,
                    self.lazy_total_items
                )
            };
            push_gpu_text_glyphs(
                out,
                Point::new(r.x + 8.0, r.y + (r.height - 21.0) * 0.5),
                &perf_str,
                accent,
                r,
                false,
            );
        }
        if let Some(r) = self.layout.bounds(STATUS_LABEL) {
            push_gpu_text_glyphs(
                out,
                Point::new(r.x + 6.0, r.y + 4.0),
                &self.status_label_text,
                on_surf,
                r,
                false,
            );
        }
        if let Some(r) = self.layout.bounds(PRIMARY_BTN) {
            let txt = format!("Click Action Button (Clicks: {})", self.button_click_count);
            push_gpu_text_glyphs(
                out,
                Point::new(r.x + 14.0, r.y + (r.height - 21.0) * 0.5),
                &txt,
                on_prim,
                r,
                false,
            );
        }
        if let Some(r) = self.layout.bounds(FIRE_SHADER_BTN) {
            let txt = if self.fire_shader_enabled {
                "SDF Fire Shader: ON [Click]"
            } else {
                "SDF Fire Shader: OFF [Click]"
            };
            push_gpu_text_glyphs(
                out,
                Point::new(r.x + 14.0, r.y + (r.height - 21.0) * 0.5),
                txt,
                on_surf,
                r,
                false,
            );
        }
        if let Some(r) = self.layout.bounds(SCREEN_FX_BTN) {
            let txt = format!("Screen FX: {} [Click]", self.screen_fx.name());
            push_gpu_text_glyphs(
                out,
                Point::new(r.x + 14.0, r.y + (r.height - 21.0) * 0.5),
                &txt,
                on_surf,
                r,
                false,
            );
        }
        if let Some(r) = self.layout.bounds(EDIT_TEXT_FIELD) {
            let display = if self.text_field.text.is_empty() {
                &self.text_field.placeholder
            } else {
                &self.text_field.text
            };
            push_gpu_text_glyphs(
                out,
                Point::new(r.x + 12.0, r.y + (r.height - 21.0) * 0.5),
                display,
                on_surf,
                r,
                false,
            );
        }
        if let Some(r) = self.layout.bounds(PROGRESS_DETERMINATE) {
            let pct = format!("Progress: {:.0}%", self.progress_spring.value * 100.0);
            push_gpu_text_glyphs(
                out,
                Point::new(r.x + 12.0, r.y + 2.0),
                &pct,
                on_surf,
                r,
                false,
            );
        }
        if let Some(r) = self.layout.bounds(SHOWCASE_IMAGE) {
            push_gpu_text_glyphs(
                out,
                Point::new(r.x + 14.0, r.y + 14.0),
                "Image + Ripple + Fire Border",
                on_surf,
                r,
                false,
            );
        }
        if let Some(r) = self.layout.bounds(ANIMATED_SHADER_CARD) {
            let shader_label = format!(
                "Shader: {} [Click]",
                self.active_showcase_shader.display_name()
            );
            push_gpu_text_glyphs(
                out,
                Point::new(r.x + 14.0, r.y + (r.height - 21.0) * 0.5),
                &shader_label,
                on_surf,
                r,
                false,
            );
        }
        if let Some(r) = self.layout.bounds(DRAGGABLE_CARD_A) {
            push_gpu_text_glyphs(
                out,
                Point::new(r.x + 14.0, r.y + (r.height - 21.0) * 0.5),
                "Drag: Flowing Grad + Fire Border",
                on_surf,
                r,
                false,
            );
        }
        if let Some(r) = self.layout.bounds(DRAGGABLE_CARD_B) {
            push_gpu_text_glyphs(
                out,
                Point::new(r.x + 14.0, r.y + (r.height - 21.0) * 0.5),
                "Drag: Pulsing + Smoke Border",
                on_surf,
                r,
                false,
            );
        }
        if let Some(r) = self.layout.bounds(ANIM_SPEED_SLIDER) {
            let speed_txt = format!("Anim Speed: {:.2}x [Slide]", self.animation_speed);
            push_gpu_text_glyphs(
                out,
                Point::new(r.x + 14.0, r.y + 6.0),
                &speed_txt,
                accent,
                r,
                false,
            );
        }
        if let Some(r) = self.layout.bounds(FPS_LIMIT_RADIO_GROUP) {
            let pad_x = 6.0_f32;
            let pad_y = 4.0_f32;
            let cell_w = ((r.width - pad_x * 2.0) / 4.0).max(20.0);
            let cell_h = ((r.height - pad_y * 2.0) / 2.0).max(16.0);
            let effective_limit = self.effective_frame_rate_limit();
            for (idx, preset) in FrameRateLimit::ALL.iter().copied().enumerate() {
                let col = idx % 4;
                let row = idx / 4;
                let cx = r.x + pad_x + (col as f32) * cell_w;
                let cy = r.y + pad_y + (row as f32) * cell_h;
                let lbl = if cell_w >= 82.0 {
                    preset.radio_label()
                } else {
                    preset.short_label()
                };
                let txt_col = if preset == effective_limit {
                    accent
                } else {
                    on_surf
                };
                let cell_clip = Rect::new(cx, cy, cell_w, cell_h).intersect(&r);
                push_gpu_text_glyphs(
                    out,
                    Point::new(cx + 20.0, cy + (cell_h - 21.0) * 0.5),
                    lbl,
                    txt_col,
                    cell_clip,
                    false,
                );
            }
        }
        if let Some(r) = self.layout.bounds(DROP_TARGET_BUCKET) {
            let label = format!("Glass + Smoke Border (Dropped: {})", self.dropped_items.len());
            push_gpu_text_glyphs(
                out,
                Point::new(r.x + 14.0, r.y + 12.0),
                &label,
                accent,
                r,
                false,
            );
            if r.height >= 64.0 {
                if let Some(last) = self.dropped_items.last() {
                    let sub = format!("Last Accepted: {}", last);
                    push_gpu_text_glyphs(
                        out,
                        Point::new(r.x + 14.0, r.y + 38.0),
                        &sub,
                        on_surf,
                        r,
                        false,
                    );
                }
            }
        }
        if let Some(r) = self.layout.bounds(SCROLLABLE_TEXT) {
            let overscroll_y = self.scrollable_text_overscroll_spring.value;
            for line in self
                .scrollable_text_layout
                .visible_lines(self.scrollable_text_scroll_y, r.height)
            {
                let ly = r.y + 8.0 + line.y_offset - self.scrollable_text_scroll_y - overscroll_y;
                push_gpu_text_glyphs(
                    out,
                    Point::new(r.x + 10.0, ly),
                    &line.text,
                    on_surf,
                    r,
                    false,
                );
            }
        }
        if let Some(r) = self.layout.bounds(CONTEXT_MENU_REGION) {
            push_gpu_text_glyphs(
                out,
                Point::new(r.x + 12.0, r.y + (r.height - 21.0) * 0.5),
                "Right-Click Here: Context Menu",
                accent,
                r,
                false,
            );
        }
        if let Some(r) = self.layout.bounds(LAZY_COLUMN) {
            let overscroll_y = self.lazy_overscroll_spring.value;
            for item_idx in self.lazy_layout.visible_range.clone() {
                let mut item_r = self.lazy_layout.item_rect(r, item_idx);
                item_r.y -= overscroll_y;
                let txt = format!("#{:04}  Lazy Vulkan Item {}", item_idx, item_idx);
                let item_color = if self.selected_lazy_item == Some(item_idx) {
                    accent
                } else {
                    on_surf
                };
                push_gpu_text_glyphs(
                    out,
                    Point::new(item_r.x + 12.0, item_r.y + (item_r.height - 21.0) * 0.5),
                    &txt,
                    item_color,
                    r.intersect(&item_r),
                    false,
                );
            }
        }
    }

    /// Appends GPU `GlyphAtlas` quad instances for top-layer overlays (context menu + drag ghost).
    pub fn append_overlay_text_glyph_instances(&self, out: &mut Vec<SdfPrimitiveInstance>) {
        if self.viewport.width < 320.0 || self.viewport.height < 200.0 {
            return;
        }
        let th = &self.current_theme;
        let on_surf = th.colors.on_surface;
        let on_prim = th.colors.on_primary;
        let accent = th.colors.accent_glow;

        if let Some(drag) = &self.drag_drop.active_drag {
            let drag_rect = Rect::new(
                drag.current_pos.x - 100.0,
                drag.current_pos.y - 24.0,
                200.0,
                48.0,
            );
            push_gpu_text_glyphs(
                out,
                Point::new(drag_rect.x + 14.0, drag_rect.y + (drag_rect.height - 21.0) * 0.5),
                &drag.payload_label,
                on_prim,
                drag_rect,
                false,
            );
        }

        if self.context_menu.is_open {
            let menu_w = 296.0_f32;
            let item_h = 52.0_f32.max(MIN_TOUCH_TARGET_DP);
            let menu_h = (self.context_menu.items.len() as f32 * item_h) + 12.0;
            let mx = self
                .context_menu
                .anchor_pos
                .x
                .min((self.viewport.width - menu_w - 8.0).max(0.0));
            let my = self
                .context_menu
                .anchor_pos
                .y
                .min((self.viewport.height - menu_h - 8.0).max(0.0));
            let menu_rect = Rect::new(mx, my, menu_w, menu_h);
            let hovered_idx = if menu_rect.contains(self.pointer_pos) {
                Some(((self.pointer_pos.y - my - 6.0).max(0.0) / item_h).floor() as usize)
            } else {
                None
            };
            for (idx, item) in self.context_menu.items.iter().enumerate() {
                let iy = my + 6.0 + (idx as f32) * item_h + (item_h - 21.0) * 0.5;
                let col = if hovered_idx == Some(idx) {
                    accent
                } else {
                    on_surf
                };
                push_gpu_text_glyphs(
                    out,
                    Point::new(mx + 14.0, iy),
                    &item.label,
                    col,
                    menu_rect,
                    false,
                );
            }
        }
    }

    /// Executes a complete frame (animations -> layout -> SDF instance packing -> Vulkan GPU pass)
    /// and records the sample into the Built-In Performance Telemetry Indicator (`PerfOverlay`).
    pub fn render_benchmark_frame(
        &mut self,
        vk: &mut VulkanRenderer,
        dt: f32,
        framebuffer_w: u32,
        framebuffer_h: u32,
        framebuffer_rgba: &mut Vec<u8>,
    ) -> FrameSample {
        let frame_start = FrameTimer::now();
        self.step_animations(dt);

        let layout_start = FrameTimer::now();
        self.rebuild_layout();
        let layout_us = layout_start.elapsed_secs_f32() * 1_000_000.0;

        let pack_start = FrameTimer::now();
        let (gpu_instances, materialized_nodes) = self.build_complete_gpu_instances();
        let sdf_pack_us = pack_start.elapsed_secs_f32() * 1_000_000.0;

        let vk_stats = vk.render_frame(
            &gpu_instances,
            self.pointer_pos,
            self.time_sec,
            self.current_theme.colors.background,
            framebuffer_w,
            framebuffer_h,
            framebuffer_rgba,
        );

        // If running on a system without hardware Vulkan, fall back to CPU text/overlay blitting
        if !vk_stats.hardware_vulkan_active {
            self.render_text_overlays(framebuffer_w, framebuffer_h, framebuffer_rgba);
            let overlay_instances = self.build_overlay_sdf_instances();
            if !overlay_instances.is_empty() {
                vk.render_overlay_instances(
                    &overlay_instances,
                    self.pointer_pos,
                    self.time_sec,
                    framebuffer_w,
                    framebuffer_h,
                    framebuffer_rgba,
                );
                self.render_overlay_text(framebuffer_w, framebuffer_h, framebuffer_rgba);
            }
        }

        let total_frame_ms = frame_start.elapsed_secs_f32() * 1_000.0;
        let sample = FrameSample {
            total_frame_ms,
            ffi_decode_us: 12.0,
            layout_us,
            sdf_pack_us,
            gpu_execution_us: vk_stats.gpu_timestamp_us,
            materialized_nodes,
            virtualized_items: self.lazy_total_items,
            draw_calls: vk_stats.draw_calls,
        };
        self.telemetry.vram_allocated_bytes = vk_stats.vram_allocated_bytes;
        self.telemetry.gpu_device_name = vk_stats.device_name;
        self.telemetry.record_frame(sample);
        sample
    }

    /// Renders anti-aliased 18px/22px Roboto (or NotoSans Material equivalent) typography labels
    /// across all 11 components in the framebuffer.
    pub fn render_text_overlays(&self, fb_w: u32, fb_h: u32, fb_rgba: &mut [u8]) {
        use bench_nodes::*;
        if fb_w < 320 || fb_h < 200 {
            return;
        }
        let th = &self.current_theme;
        let on_surf = th.colors.on_surface;
        let on_prim = th.colors.on_primary;
        let accent = th.colors.accent_glow;

        if let Some(r) = self.layout.bounds(HEADLINE_LABEL) {
            let headline = if r.width < 240.0 {
                "Iguanodon"
            } else {
                self.headline_text.as_str()
            };
            draw_text_sized_rgba(
                fb_rgba,
                fb_w,
                fb_h,
                Point::new(r.x + 10.0, r.y + (r.height - 26.0) * 0.5),
                headline,
                on_surf,
                r,
                true,
            );
        }
        if let Some(r) = self.layout.bounds(RENDERER_BTN) {
            let label = if r.width < 130.0 {
                self.renderer_backend.short_name().to_string()
            } else {
                format!("UI: {}", self.renderer_backend.name())
            };
            draw_text_rgba(
                fb_rgba,
                fb_w,
                fb_h,
                Point::new(r.x + 8.0, r.y + (r.height - 21.0) * 0.5),
                &label,
                accent,
                r,
            );
        }
        if let Some(r) = self.layout.bounds(POWER_BTN) {
            let label = if r.width < 110.0 {
                format!("Pwr:{}", self.power_mode.short_name())
            } else {
                format!("Pwr: {}", self.power_mode.short_name())
            };
            draw_text_rgba(
                fb_rgba,
                fb_w,
                fb_h,
                Point::new(r.x + 8.0, r.y + (r.height - 21.0) * 0.5),
                &label,
                accent,
                r,
            );
        }
        if let Some(r) = self.layout.bounds(THEME_BTN) {
            let label = if r.width < 145.0 {
                self.active_theme_id.short_name().to_string()
            } else {
                format!("Theme: {}", self.active_theme_id.short_name())
            };
            draw_text_rgba(
                fb_rgba,
                fb_w,
                fb_h,
                Point::new(r.x + 8.0, r.y + (r.height - 21.0) * 0.5),
                &label,
                accent,
                r,
            );
        }
        if let Some(r) = self.layout.bounds(MODE_BTN) {
            let label = if r.width < 110.0 {
                self.active_theme_mode.name().to_string()
            } else {
                format!("Mode: {}", self.active_theme_mode.name())
            };
            draw_text_rgba(
                fb_rgba,
                fb_w,
                fb_h,
                Point::new(r.x + 8.0, r.y + (r.height - 21.0) * 0.5),
                &label,
                accent,
                r,
            );
        }
        if let Some(r) = self.layout.bounds(PERF_OVERLAY) {
            let perf_str = if r.width < 200.0 {
                format!("{:.0} FPS", self.telemetry.avg_fps())
            } else {
                format!(
                    "FPS:{:.0} 1%:{:.0} Nodes:{}/{}",
                    self.telemetry.avg_fps(),
                    self.telemetry.one_percent_low_fps(),
                    self.telemetry.latest().materialized_nodes,
                    self.lazy_total_items
                )
            };
            draw_text_rgba(
                fb_rgba,
                fb_w,
                fb_h,
                Point::new(r.x + 8.0, r.y + (r.height - 21.0) * 0.5),
                &perf_str,
                accent,
                r,
            );
        }
        if let Some(r) = self.layout.bounds(STATUS_LABEL) {
            draw_text_rgba(
                fb_rgba,
                fb_w,
                fb_h,
                Point::new(r.x + 6.0, r.y + 4.0),
                &self.status_label_text,
                on_surf,
                r,
            );
        }
        if let Some(r) = self.layout.bounds(PRIMARY_BTN) {
            let txt = format!("Click Action Button (Clicks: {})", self.button_click_count);
            draw_text_rgba(
                fb_rgba,
                fb_w,
                fb_h,
                Point::new(r.x + 14.0, r.y + (r.height - 21.0) * 0.5),
                &txt,
                on_prim,
                r,
            );
        }
        if let Some(r) = self.layout.bounds(FIRE_SHADER_BTN) {
            let txt = if self.fire_shader_enabled {
                "SDF Fire Shader: ON [Click]"
            } else {
                "SDF Fire Shader: OFF [Click]"
            };
            draw_text_rgba(
                fb_rgba,
                fb_w,
                fb_h,
                Point::new(r.x + 14.0, r.y + (r.height - 21.0) * 0.5),
                txt,
                on_surf,
                r,
            );
        }
        if let Some(r) = self.layout.bounds(SCREEN_FX_BTN) {
            let txt = format!("Screen FX: {} [Click]", self.screen_fx.name());
            draw_text_rgba(
                fb_rgba,
                fb_w,
                fb_h,
                Point::new(r.x + 14.0, r.y + (r.height - 21.0) * 0.5),
                &txt,
                on_surf,
                r,
            );
        }
        if let Some(r) = self.layout.bounds(EDIT_TEXT_FIELD) {
            let display = if self.text_field.text.is_empty() {
                &self.text_field.placeholder
            } else {
                &self.text_field.text
            };
            draw_text_rgba(
                fb_rgba,
                fb_w,
                fb_h,
                Point::new(r.x + 12.0, r.y + (r.height - 21.0) * 0.5),
                display,
                on_surf,
                r,
            );
        }
        if let Some(r) = self.layout.bounds(PROGRESS_DETERMINATE) {
            let pct = format!("Progress: {:.0}%", self.progress_spring.value * 100.0);
            draw_text_rgba(
                fb_rgba,
                fb_w,
                fb_h,
                Point::new(r.x + 12.0, r.y + 2.0),
                &pct,
                on_surf,
                r,
            );
        }
        if let Some(r) = self.layout.bounds(SHOWCASE_IMAGE) {
            draw_text_rgba(
                fb_rgba,
                fb_w,
                fb_h,
                Point::new(r.x + 14.0, r.y + 14.0),
                "Image + Ripple + Fire Border",
                on_surf,
                r,
            );
        }
        if let Some(r) = self.layout.bounds(ANIMATED_SHADER_CARD) {
            let shader_label = format!(
                "Shader: {} [Click]",
                self.active_showcase_shader.display_name()
            );
            draw_text_rgba(
                fb_rgba,
                fb_w,
                fb_h,
                Point::new(r.x + 14.0, r.y + (r.height - 21.0) * 0.5),
                &shader_label,
                on_surf,
                r,
            );
        }
        if let Some(r) = self.layout.bounds(DRAGGABLE_CARD_A) {
            draw_text_rgba(
                fb_rgba,
                fb_w,
                fb_h,
                Point::new(r.x + 14.0, r.y + (r.height - 21.0) * 0.5),
                "Drag: Flowing Grad + Fire Border",
                on_surf,
                r,
            );
        }
        if let Some(r) = self.layout.bounds(DRAGGABLE_CARD_B) {
            draw_text_rgba(
                fb_rgba,
                fb_w,
                fb_h,
                Point::new(r.x + 14.0, r.y + (r.height - 21.0) * 0.5),
                "Drag: Pulsing + Smoke Border",
                on_surf,
                r,
            );
        }
        if let Some(r) = self.layout.bounds(ANIM_SPEED_SLIDER) {
            let speed_txt = format!("Anim Speed: {:.2}x [Slide]", self.animation_speed);
            draw_text_rgba(
                fb_rgba,
                fb_w,
                fb_h,
                Point::new(r.x + 14.0, r.y + 6.0),
                &speed_txt,
                accent,
                r,
            );
        }
        if let Some(r) = self.layout.bounds(FPS_LIMIT_RADIO_GROUP) {
            let pad_x = 6.0_f32;
            let pad_y = 4.0_f32;
            let cell_w = ((r.width - pad_x * 2.0) / 4.0).max(20.0);
            let cell_h = ((r.height - pad_y * 2.0) / 2.0).max(16.0);
            let effective_limit = self.effective_frame_rate_limit();
            for (idx, preset) in FrameRateLimit::ALL.iter().copied().enumerate() {
                let col = idx % 4;
                let row = idx / 4;
                let cx = r.x + pad_x + (col as f32) * cell_w;
                let cy = r.y + pad_y + (row as f32) * cell_h;
                let lbl = if cell_w >= 82.0 {
                    preset.radio_label()
                } else {
                    preset.short_label()
                };
                let txt_col = if preset == effective_limit {
                    accent
                } else {
                    on_surf
                };
                let cell_clip = Rect::new(cx, cy, cell_w, cell_h).intersect(&r);
                draw_text_rgba(
                    fb_rgba,
                    fb_w,
                    fb_h,
                    Point::new(cx + 20.0, cy + (cell_h - 21.0) * 0.5),
                    lbl,
                    txt_col,
                    cell_clip,
                );
            }
        }
        if let Some(r) = self.layout.bounds(DROP_TARGET_BUCKET) {
            let label = format!("Glass + Smoke Border (Dropped: {})", self.dropped_items.len());
            draw_text_rgba(
                fb_rgba,
                fb_w,
                fb_h,
                Point::new(r.x + 14.0, r.y + 12.0),
                &label,
                accent,
                r,
            );
            if r.height >= 64.0 {
                if let Some(last) = self.dropped_items.last() {
                    let sub = format!("Last Accepted: {}", last);
                    draw_text_rgba(
                        fb_rgba,
                        fb_w,
                        fb_h,
                        Point::new(r.x + 14.0, r.y + 38.0),
                        &sub,
                        on_surf,
                        r,
                    );
                }
            }
        }
        if let Some(r) = self.layout.bounds(SCROLLABLE_TEXT) {
            let overscroll_y = self.scrollable_text_overscroll_spring.value;
            for line in self
                .scrollable_text_layout
                .visible_lines(self.scrollable_text_scroll_y, r.height)
            {
                let ly = r.y + 8.0 + line.y_offset - self.scrollable_text_scroll_y - overscroll_y;
                draw_text_rgba(
                    fb_rgba,
                    fb_w,
                    fb_h,
                    Point::new(r.x + 10.0, ly),
                    &line.text,
                    on_surf,
                    r,
                );
            }
        }
        if let Some(r) = self.layout.bounds(CONTEXT_MENU_REGION) {
            draw_text_rgba(
                fb_rgba,
                fb_w,
                fb_h,
                Point::new(r.x + 12.0, r.y + (r.height - 21.0) * 0.5),
                "Right-Click Here: Context Menu",
                accent,
                r,
            );
        }
        if let Some(r) = self.layout.bounds(LAZY_COLUMN) {
            let overscroll_y = self.lazy_overscroll_spring.value;
            for item_idx in self.lazy_layout.visible_range.clone() {
                let mut item_r = self.lazy_layout.item_rect(r, item_idx);
                item_r.y -= overscroll_y;
                let txt = format!("#{:04}  Lazy Vulkan Item {}", item_idx, item_idx);
                let item_color = if self.selected_lazy_item == Some(item_idx) {
                    accent
                } else {
                    on_surf
                };
                draw_text_rgba(
                    fb_rgba,
                    fb_w,
                    fb_h,
                    Point::new(item_r.x + 12.0, item_r.y + (item_r.height - 21.0) * 0.5),
                    &txt,
                    item_color,
                    r.intersect(&item_r),
                );
            }
        }
    }

    /// Renders top-layer overlay text (Right-Click Context Menu items and Floating Drag Ghost label)
    /// strictly after `render_overlay_instances` so underlying widget text never bleeds through.
    pub fn render_overlay_text(&self, fb_w: u32, fb_h: u32, fb_rgba: &mut [u8]) {
        if fb_w < 320 || fb_h < 200 {
            return;
        }
        let th = &self.current_theme;
        let on_surf = th.colors.on_surface;
        let on_prim = th.colors.on_primary;
        let accent = th.colors.accent_glow;

        if let Some(drag) = &self.drag_drop.active_drag {
            let drag_rect = Rect::new(
                drag.current_pos.x - 100.0,
                drag.current_pos.y - 24.0,
                200.0,
                48.0,
            );
            draw_text_rgba(
                fb_rgba,
                fb_w,
                fb_h,
                Point::new(drag_rect.x + 14.0, drag_rect.y + (drag_rect.height - 21.0) * 0.5),
                &drag.payload_label,
                on_prim,
                drag_rect,
            );
        }

        if self.context_menu.is_open {
            let menu_w = 296.0_f32;
            let item_h = 52.0_f32.max(MIN_TOUCH_TARGET_DP);
            let menu_h = (self.context_menu.items.len() as f32 * item_h) + 12.0;
            let mx = self
                .context_menu
                .anchor_pos
                .x
                .min((self.viewport.width - menu_w - 8.0).max(0.0));
            let my = self
                .context_menu
                .anchor_pos
                .y
                .min((self.viewport.height - menu_h - 8.0).max(0.0));
            let menu_rect = Rect::new(mx, my, menu_w, menu_h);
            let hovered_idx = if menu_rect.contains(self.pointer_pos) {
                Some(((self.pointer_pos.y - my - 6.0).max(0.0) / item_h).floor() as usize)
            } else {
                None
            };
            for (idx, item) in self.context_menu.items.iter().enumerate() {
                let iy = my + 6.0 + (idx as f32) * item_h + (item_h - 21.0) * 0.5;
                let col = if hovered_idx == Some(idx) {
                    accent
                } else {
                    on_surf
                };
                draw_text_rgba(
                    fb_rgba,
                    fb_w,
                    fb_h,
                    Point::new(mx + 14.0, iy),
                    &item.label,
                    col,
                    menu_rect,
                );
            }
        }
    }
}

/// Reverse UI event types emitted from `libiguanodon_ffi.so` back to Kotlin's `IguanodonSession.pollEvents()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ReverseEventType {
    Click = 1,
    LongOrSecondaryClick = 2,
    HoverEnter = 3,
    HoverExit = 4,
    DragDelta = 5,
    ScrollDelta = 6,
    KeyChar = 7,
    KeyBackspace = 8,
    WindowResize = 9,
    SafeInsets = 10,
    ThemeModeChanged = 11,
    PowerModeChanged = 12,
    RendererBackendChanged = 13,
    FrameRateLimitChanged = 14,
}

/// Fixed 32-byte binary reverse event record queued for Kotlin's `iguanodon_engine_poll_events`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReverseUiEvent {
    pub event_type: ReverseEventType,
    pub flags: u8,
    pub aux_u32: u32,
    pub node_id: u64,
    pub f0: f32,
    pub f1: f32,
    pub f2: f32,
    pub f3: f32,
}

impl ReverseUiEvent {
    pub const BYTE_SIZE: usize = 32;

    pub fn to_bytes(&self) -> [u8; Self::BYTE_SIZE] {
        let mut out = [0_u8; Self::BYTE_SIZE];
        out[0] = self.event_type as u8;
        out[1] = self.flags;
        out[4..8].copy_from_slice(&self.aux_u32.to_le_bytes());
        out[8..16].copy_from_slice(&self.node_id.to_le_bytes());
        out[16..20].copy_from_slice(&self.f0.to_le_bytes());
        out[20..24].copy_from_slice(&self.f1.to_le_bytes());
        out[24..28].copy_from_slice(&self.f2.to_le_bytes());
        out[28..32].copy_from_slice(&self.f3.to_le_bytes());
        out
    }

    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        if b.len() < Self::BYTE_SIZE {
            return None;
        }
        let event_type = match b[0] {
            1 => ReverseEventType::Click,
            2 => ReverseEventType::LongOrSecondaryClick,
            3 => ReverseEventType::HoverEnter,
            4 => ReverseEventType::HoverExit,
            5 => ReverseEventType::DragDelta,
            6 => ReverseEventType::ScrollDelta,
            7 => ReverseEventType::KeyChar,
            8 => ReverseEventType::KeyBackspace,
            9 => ReverseEventType::WindowResize,
            10 => ReverseEventType::SafeInsets,
            11 => ReverseEventType::ThemeModeChanged,
            12 => ReverseEventType::PowerModeChanged,
            13 => ReverseEventType::RendererBackendChanged,
            14 => ReverseEventType::FrameRateLimitChanged,
            _ => return None,
        };
        let flags = b[1];
        let aux_u32 = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
        let node_id = u64::from_le_bytes([b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]]);
        let f0 = f32::from_le_bytes([b[16], b[17], b[18], b[19]]);
        let f1 = f32::from_le_bytes([b[20], b[21], b[22], b[23]]);
        let f2 = f32::from_le_bytes([b[24], b[25], b[26], b[27]]);
        let f3 = f32::from_le_bytes([b[28], b[29], b[30], b[31]]);
        Some(Self {
            event_type,
            flags,
            aux_u32,
            node_id,
            f0,
            f1,
            f2,
            f3,
        })
    }
}

/// Bitmask constants for `SET_EVENT_MASK` (`0x18`).
pub mod event_mask {
    pub const CLICK: u32 = 1 << 0;
    pub const LONG_CLICK: u32 = 1 << 1;
    pub const HOVER: u32 = 1 << 2;
    pub const DRAG: u32 = 1 << 3;
    pub const KEY: u32 = 1 << 4;
    pub const TEXT_INPUT: u32 = 1 << 5;
    pub const SCROLL: u32 = 1 << 6;
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ApplierLayoutStyle {
    pub flex_dir: u8,
    pub align: u8,
    pub justify: u8,
    pub pad_l: f32,
    pub pad_t: f32,
    pub pad_r: f32,
    pub pad_b: f32,
    pub gap: f32,
    pub width: f32,
    pub height: f32,
    pub min_w: f32,
    pub max_w: f32,
    pub weight: f32,
}

impl Default for ApplierLayoutStyle {
    fn default() -> Self {
        Self {
            flex_dir: 0,
            align: 0,
            justify: 0,
            pad_l: 0.0,
            pad_t: 0.0,
            pad_r: 0.0,
            pad_b: 0.0,
            gap: 0.0,
            width: 0.0,
            height: 0.0,
            min_w: 0.0,
            max_w: f32::MAX,
            weight: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ApplierVisualStyle {
    pub bg_rgba: u32,
    pub border_rgba: u32,
    pub border_w: f32,
    pub corner_radius: f32,
    pub clip: u8,
}

impl Default for ApplierVisualStyle {
    fn default() -> Self {
        Self {
            bg_rgba: 0,
            border_rgba: 0,
            border_w: 0.0,
            corner_radius: 0.0,
            clip: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ApplierShaderEffect {
    pub shader_id: u8,
    pub p0: f32,
    pub p1: f32,
    pub p2: f32,
    pub p3: f32,
}

impl Default for ApplierShaderEffect {
    fn default() -> Self {
        Self {
            shader_id: 0,
            p0: 0.0,
            p1: 0.0,
            p2: 0.0,
            p3: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApplierTextPayload {
    pub color_rgba: u32,
    pub font_size_sp: f32,
    pub font_weight: u16,
    pub max_lines: u16,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApplierImagePayload {
    pub width: u32,
    pub height: u32,
    pub rgba_bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ApplierNodeTransform {
    pub offset_x: f32,
    pub offset_y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub opacity: f32,
    pub rot_y_rad: f32,
    pub rot_z_rad: f32,
}

impl Default for ApplierNodeTransform {
    fn default() -> Self {
        Self {
            offset_x: 0.0,
            offset_y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            opacity: 1.0,
            rot_y_rad: 0.0,
            rot_z_rad: 0.0,
        }
    }
}

/// Shelf-packed dynamic multi-image RGBA8 GPU texture atlas (`1024x1024`, auto-growing to `2048x2048`)
/// with 64-bit FNV-1a content deduplication so hundreds of Android app icons, folder thumbnails,
/// and shortcut badges render in a single Vulkan descriptor binding (`u_icon_atlas`, binding 4).
#[derive(Debug, Clone)]
pub struct DynamicImageAtlas {
    pub width: u32,
    pub height: u32,
    pub pixels_rgba8: Vec<u8>,
    pub entries: std::collections::HashMap<u64, [f32; 4]>,
    cursor_x: u32,
    cursor_y: u32,
    shelf_h: u32,
    pub dirty: bool,
    pub dirty_rects: Vec<[u32; 4]>,
    pub full_reupload_needed: bool,
}

impl Default for DynamicImageAtlas {
    fn default() -> Self {
        Self::new(2048, 2048)
    }
}

impl DynamicImageAtlas {
    pub fn new(width: u32, height: u32) -> Self {
        let w = width.max(64);
        let h = height.max(64);
        Self {
            width: w,
            height: h,
            pixels_rgba8: vec![0_u8; (w as usize) * (h as usize) * 4],
            entries: std::collections::HashMap::new(),
            cursor_x: 2,
            cursor_y: 2,
            shelf_h: 0,
            dirty: false,
            dirty_rects: Vec::new(),
            full_reupload_needed: false,
        }
    }

    pub fn hash_rgba(width: u32, height: u32, rgba: &[u8]) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for &b in &width.to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        for &b in &height.to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        // Sample every byte for small/medium icons (<= 64 KiB) or stride-sample large bitmaps cleanly
        let step = if rgba.len() <= 65_536 { 1 } else { 4 };
        let mut i = 0;
        while i < rgba.len() {
            h ^= rgba[i] as u64;
            h = h.wrapping_mul(0x100000001b3);
            i += step;
        }
        h
    }

    fn grow_atlas(&mut self) -> bool {
        let next_dim = if self.width < 2048 || self.height < 2048 {
            2048_u32
        } else if self.width < 4096 || self.height < 4096 {
            4096_u32
        } else {
            return false;
        };
        let old_w = self.width;
        let old_h = self.height;
        let new_w = next_dim;
        let new_h = next_dim;
        let mut next_pixels = vec![0_u8; (new_w as usize) * (new_h as usize) * 4];
        for y in 0..old_h {
            let src_off = (y as usize) * (old_w as usize) * 4;
            let dst_off = (y as usize) * (new_w as usize) * 4;
            let row_bytes = (old_w as usize) * 4;
            next_pixels[dst_off..dst_off + row_bytes]
                .copy_from_slice(&self.pixels_rgba8[src_off..src_off + row_bytes]);
        }
        let sx = (old_w as f32) / (new_w as f32);
        let sy = (old_h as f32) / (new_h as f32);
        for uv in self.entries.values_mut() {
            uv[0] *= sx;
            uv[1] *= sy;
            uv[2] *= sx;
            uv[3] *= sy;
        }
        self.width = new_w;
        self.height = new_h;
        self.pixels_rgba8 = next_pixels;
        self.dirty = true;
        self.full_reupload_needed = true;
        self.dirty_rects.clear();
        true
    }

    /// Packs `(src_w, src_h, rgba)` into the atlas (auto-downsampling images > 256px per axis)
    /// and returns `[u0, v0, u1, v1]` in normalized `[0, 1]` UV space.
    pub fn ensure_packed(
        &mut self,
        hash: u64,
        src_w: u32,
        src_h: u32,
        rgba: &[u8],
    ) -> Option<[f32; 4]> {
        if let Some(&uv) = self.entries.get(&hash) {
            return Some(uv);
        }
        let needed_src = (src_w as usize).checked_mul(src_h as usize)?.checked_mul(4)?;
        if src_w == 0 || src_h == 0 || rgba.len() < needed_src {
            return None;
        }

        // Cap individual atlas slots at 256x256 so large wallpapers/banners never exhaust icon space
        let max_slot = 256_u32;
        let (dst_w, dst_h, cow_pixels): (u32, u32, std::borrow::Cow<'_, [u8]>) =
            if src_w > max_slot || src_h > max_slot {
                let scale = (max_slot as f32 / src_w.max(src_h) as f32).clamp(0.01, 1.0);
                let nw = ((src_w as f32 * scale).round() as u32).clamp(1, max_slot);
                let nh = ((src_h as f32 * scale).round() as u32).clamp(1, max_slot);
                let mut down = vec![0_u8; (nw as usize) * (nh as usize) * 4];
                for y in 0..nh {
                    let sy = ((y as u64 * src_h as u64) / nh as u64).min((src_h - 1) as u64) as usize;
                    for x in 0..nw {
                        let sx = ((x as u64 * src_w as u64) / nw as u64).min((src_w - 1) as u64) as usize;
                        let s_i = (sy * src_w as usize + sx) * 4;
                        let d_i = ((y * nw + x) as usize) * 4;
                        down[d_i..d_i + 4].copy_from_slice(&rgba[s_i..s_i + 4]);
                    }
                }
                (nw, nh, std::borrow::Cow::Owned(down))
            } else {
                (src_w, src_h, std::borrow::Cow::Borrowed(&rgba[..needed_src]))
            };

        let pad = 2_u32;
        if self.cursor_x + dst_w + pad > self.width {
            self.cursor_x = pad;
            self.cursor_y += self.shelf_h + pad;
            self.shelf_h = 0;
        }
        if self.cursor_y + dst_h + pad > self.height {
            if !self.grow_atlas() {
                // Atlas completely full: reset & repack active frame entries cleanly
                self.entries.clear();
                self.pixels_rgba8.fill(0);
                self.cursor_x = pad;
                self.cursor_y = pad;
                self.shelf_h = 0;
                self.full_reupload_needed = true;
                self.dirty_rects.clear();
            } else if self.cursor_x + dst_w + pad > self.width {
                self.cursor_x = pad;
                self.cursor_y += self.shelf_h + pad;
                self.shelf_h = 0;
            }
        }
        if self.cursor_y + dst_h + pad > self.height {
            return None;
        }

        let x0 = self.cursor_x;
        let y0 = self.cursor_y;
        let atlas_w = self.width as usize;
        for row in 0..dst_h as usize {
            let s_off = row * (dst_w as usize) * 4;
            let d_off = ((y0 as usize + row) * atlas_w + x0 as usize) * 4;
            let len = (dst_w as usize) * 4;
            self.pixels_rgba8[d_off..d_off + len].copy_from_slice(&cow_pixels[s_off..s_off + len]);
        }

        self.cursor_x += dst_w + pad;
        self.shelf_h = self.shelf_h.max(dst_h);
        self.dirty = true;
        if !self.full_reupload_needed {
            self.dirty_rects.push([x0, y0, dst_w, dst_h]);
        }

        let inv_w = 1.0 / (self.width as f32);
        let inv_h = 1.0 / (self.height as f32);
        let uv = [
            (x0 as f32 + 0.35) * inv_w,
            (y0 as f32 + 0.35) * inv_h,
            ((x0 + dst_w) as f32 - 0.35) * inv_w,
            ((y0 + dst_h) as f32 - 0.35) * inv_h,
        ];
        self.entries.insert(hash, uv);
        Some(uv)
    }
}

#[derive(Debug, Clone)]
pub struct ApplierNode {
    pub node_id: u64,
    pub kind: u8,
    pub parent_id: Option<u64>,
    pub children: Vec<u64>,
    pub layout: ApplierLayoutStyle,
    pub visual: ApplierVisualStyle,
    pub shader: ApplierShaderEffect,
    pub transform: ApplierNodeTransform,
    pub text: Option<ApplierTextPayload>,
    pub image: Option<ApplierImagePayload>,
    pub image_hash: Option<u64>,
    pub scroll_axis: u8,
    pub scroll_offset_px: f32,
    pub content_extent_px: f32,
    pub eff_scroll_px: f32,
    pub event_mask: u32,
    pub bounds: Rect,
}

impl ApplierNode {
    pub fn new(node_id: u64, kind: u8) -> Self {
        let mut layout = ApplierLayoutStyle::default();
        layout.flex_dir = match kind {
            1 | 5 => 1,
            0 | 3 => 2,
            _ => 0,
        };
        Self {
            node_id,
            kind,
            parent_id: None,
            children: Vec::new(),
            layout,
            visual: ApplierVisualStyle::default(),
            shader: ApplierShaderEffect::default(),
            transform: ApplierNodeTransform::default(),
            text: None,
            image: None,
            image_hash: None,
            scroll_axis: 0,
            scroll_offset_px: 0.0,
            content_extent_px: 0.0,
            eff_scroll_px: 0.0,
            event_mask: 0,
            bounds: Rect::new(0.0, 0.0, 0.0, 0.0),
        }
    }
}

/// Bitmask & magic tag packing per-screen monarch butterfly flock metadata into an overlay node's
/// otherwise-unused `visual.border_rgba` (`u32`):
/// - Bits `31,29..24` (`0xBF00_0000`) == `0xA200_0000`: per-screen flock metadata present (always non-zero).
/// - Bit `30` (`0x4000_0000`): `paused` flag (`1` = freeze this screen's simulation clock while off-screen).
/// - Bits `23..0` (`0x00FF_FFFF`): 24-bit `flock_seed` (e.g. `page_index + 1`).
pub const MONARCH_FLOCK_META_MASK: u32 = 0xBF00_0000;
pub const MONARCH_FLOCK_META_MAGIC: u32 = 0xA200_0000;
pub const MONARCH_FLOCK_PAUSED_BIT: u32 = 0x4000_0000;

#[inline]
pub fn pack_monarch_flock_meta(flock_seed: u32, paused: bool) -> u32 {
    MONARCH_FLOCK_META_MAGIC
        | if paused { MONARCH_FLOCK_PAUSED_BIT } else { 0 }
        | (flock_seed & 0x00FF_FFFF)
}

#[inline]
pub fn unpack_monarch_flock_meta(border_rgba: u32) -> Option<(u32, bool)> {
    if (border_rgba & MONARCH_FLOCK_META_MASK) == MONARCH_FLOCK_META_MAGIC {
        let paused = (border_rgba & MONARCH_FLOCK_PAUSED_BIT) != 0;
        let seed = border_rgba & 0x00FF_FFFF;
        Some((seed, paused))
    } else {
        None
    }
}

/// Bitmask & magic tag packing per-screen snowflake accumulation metadata into `visual.border_rgba`:
/// - Bits `31,29..26` (`0xBC00_0000`) == `0xA400_0000`: snow overlay metadata present.
/// - Bit `30` (`0x4000_0000`): `paused` flag.
/// - Bits `25..24` (`0x0300_0000`): 2-bit `render_mode` (`0` = Full, `1` = CapsOnly, `2` = FallingOnly).
/// - Bits `23..0` (`0x00FF_FFFF`): 24-bit `flock_seed`.
pub const SNOW_META_MASK: u32 = 0xBC00_0000;
pub const SNOW_META_MAGIC: u32 = 0xA400_0000;
pub const SNOW_PAUSED_BIT: u32 = 0x4000_0000;

#[inline]
pub fn pack_snow_overlay_meta(flock_seed: u32, paused: bool, render_mode: u32) -> u32 {
    SNOW_META_MAGIC
        | if paused { SNOW_PAUSED_BIT } else { 0 }
        | ((render_mode & 0x3) << 24)
        | (flock_seed & 0x00FF_FFFF)
}

#[inline]
pub fn unpack_snow_overlay_meta(border_rgba: u32) -> Option<(u32, bool, u32)> {
    if (border_rgba & SNOW_META_MASK) == SNOW_META_MAGIC {
        let paused = (border_rgba & SNOW_PAUSED_BIT) != 0;
        let mode = (border_rgba >> 24) & 0x3;
        let seed = border_rgba & 0x00FF_FFFF;
        Some((seed, paused, mode))
    } else {
        None
    }
}

/// Bitmask & magic tag packing per-page swallow flock metadata into `visual.border_rgba`:
/// - Bits `31,29..24` (`0xBF00_0000`) == `0xA800_0000`: per-page swallow metadata present.
/// - Bit `30` (`0x4000_0000`): `is_current_page` flag (`true` on the currently centered Home page).
/// - Bits `23..0` (`0x00FF_FFFF`): 24-bit `page_index`.
pub const SWALLOW_META_MASK: u32 = 0xBF00_0000;
pub const SWALLOW_META_MAGIC: u32 = 0xA800_0000;
pub const SWALLOW_CURRENT_BIT: u32 = 0x4000_0000;

#[inline]
pub fn pack_swallow_page_meta(page_index: i32, is_current_page: bool) -> u32 {
    SWALLOW_META_MAGIC
        | if is_current_page { SWALLOW_CURRENT_BIT } else { 0 }
        | ((page_index.max(0) as u32) & 0x00FF_FFFF)
}

#[inline]
pub fn unpack_swallow_page_meta(border_rgba: u32) -> Option<(i32, bool)> {
    if (border_rgba & SWALLOW_META_MASK) == SWALLOW_META_MAGIC {
        let is_current = (border_rgba & SWALLOW_CURRENT_BIT) != 0;
        let page_idx = (border_rgba & 0x00FF_FFFF) as i32;
        Some((page_idx, is_current))
    } else {
        None
    }
}

/// Bitmask & magic tag packing per-screen 3D heart overlay metadata into `visual.border_rgba`:
/// - Bits `31,29..26` (`0xBC00_0000`) == `0xAC00_0000`: heart overlay metadata present.
/// - Bit `30` (`0x4000_0000`): `paused` flag.
/// - Bits `25..24` (`0x0300_0000`): 2-bit `depth_layer` (`0` = All, `1` = BehindIcons, `2` = InFrontOfIcons).
/// - Bits `23..0` (`0x00FF_FFFF`): 24-bit `flock_seed`.
pub const HEART_META_MASK: u32 = 0xBC00_0000;
pub const HEART_META_MAGIC: u32 = 0xAC00_0000;
pub const HEART_PAUSED_BIT: u32 = 0x4000_0000;

#[inline]
pub fn pack_heart_overlay_meta(flock_seed: u32, paused: bool, depth_layer: u32) -> u32 {
    HEART_META_MAGIC
        | if paused { HEART_PAUSED_BIT } else { 0 }
        | ((depth_layer & 0x3) << 24)
        | (flock_seed & 0x00FF_FFFF)
}

#[inline]
pub fn unpack_heart_overlay_meta(border_rgba: u32) -> Option<(u32, bool, u32)> {
    if (border_rgba & HEART_META_MASK) == HEART_META_MAGIC {
        let paused = (border_rgba & HEART_PAUSED_BIT) != 0;
        let layer = (border_rgba >> 24) & 0x3;
        let seed = border_rgba & 0x00FF_FFFF;
        Some((seed, paused, layer))
    } else {
        unpack_monarch_flock_meta(border_rgba)
            .map(|(seed, paused)| (seed, paused, iguanodon_shaders::hearts::HEART_LAYER_ALL))
    }
}

/// Bitmask & magic tag packing per-screen Herd Movement metadata into `visual.border_rgba`:
/// - Bits `31,29..24` (`0xBF00_0000`) == `0xB200_0000`: herd overlay metadata present.
/// - Bit `30` (`0x4000_0000`): `paused` flag.
/// - Bits `23..16` (`0x00FF_0000`): 8-bit `animal_code` (`0..=11`).
/// - Bits `15..0` (`0x0000_FFFF`): 16-bit `flock_seed`.
pub const HERD_META_MASK: u32 = 0xBF00_0000;
pub const HERD_META_MAGIC: u32 = 0xB200_0000;
pub const HERD_PAUSED_BIT: u32 = 0x4000_0000;

#[inline]
pub fn pack_herd_overlay_meta(flock_seed: u32, paused: bool, animal_code: u8) -> u32 {
    HERD_META_MAGIC
        | if paused { HERD_PAUSED_BIT } else { 0 }
        | ((animal_code as u32) << 16)
        | (flock_seed & 0x0000_FFFF)
}

#[inline]
pub fn unpack_herd_overlay_meta(border_rgba: u32) -> Option<(u32, bool, u8)> {
    if (border_rgba & HERD_META_MASK) == HERD_META_MAGIC {
        let paused = (border_rgba & HERD_PAUSED_BIT) != 0;
        let animal_code = ((border_rgba >> 16) & 0xFF) as u8;
        let seed = border_rgba & 0x0000_FFFF;
        Some((seed, paused, animal_code))
    } else {
        None
    }
}

/// Retained scene graph managed by Kotlin's `IguanodonApplier` (`AbstractApplier<IguanodonNode>`).
#[derive(Debug, Clone)]
pub struct ApplierSceneGraph {
    pub root_id: u64,
    pub nodes: std::collections::HashMap<u64, ApplierNode>,
    pub hovered_node_id: Option<u64>,
    pub focused_node_id: Option<u64>,
    pub active_drag_node_id: Option<(u64, Point)>,
    pub pressed_node_id: Option<u64>,
    pub press_jello_spring: SpringValue,
    pub press_smoke_spring: SpringValue,
    pub scroll_overshoot_spring: SpringValue,
    /// Tracks clicked nodes that are continuously emitting rising smoke (`node_id -> elapsed_sec`).
    pub smoking_nodes: std::collections::HashMap<u64, f32>,
    /// Per-screen monarch butterfly simulation clocks (`flock_seed -> local_time_sec`).
    /// Advances only while a screen's monarch overlay is visible & unpaused, pauses while 1 screen
    /// off-screen or covered by a modal, and evicts automatically when unmounted >= 2 screens away.
    pub monarch_flock_clocks: std::collections::HashMap<u32, f32>,
    /// Retained physical snowflake & per-icon 8-bin landed-snow simulation state.
    pub snow_sim: iguanodon_shaders::snowflakes::SnowSimulationState,
    /// Retained buoyant 3D Valentine's heart simulation state (with ~15% icon bump-around).
    pub heart_sim: iguanodon_shaders::hearts::HeartSimulationState,
    /// Retained crystalline windowpane frost fern simulation state (slow growth & sublimation).
    pub frost_sim: iguanodon_shaders::frost::FrostSimulationState,
    /// Retained top-down 3/4 roaming herd, ground footprint track, and dust puff simulation state.
    pub herd_sim: iguanodon_shaders::herd::HerdSimulationState,
    /// Latches `(episode_index, anchor_page_index)` for the currently active swallow flock pass so
    /// switching pages keeps the active swallows pinned to their starting page (while allowing birds
    /// that fly across `x < 0` or `x > w` to cross seamlessly onto neighboring pages!).
    pub swallow_episode_anchor: Option<(u32, i32)>,
    /// Shelf-packed multi-image RGBA8 icon/bitmap texture atlas bound to Vulkan `binding = 4`.
    pub image_atlas: DynamicImageAtlas,
    /// When `true`, omits the opaque theme background quad and clears to `Color::TRANSPARENT`
    /// so Android's system/live wallpaper shines through translucent Vulkan glass & luminosity effects.
    pub transparent_backdrop: bool,
    /// Shader clock (seconds) used by CPU-simulated materials such as `GlobalMonarchButterflies`;
    /// kept in sync with the GPU push-constant `time_sec` by the harness before every frame.
    pub shader_time_sec: f32,
}

impl Default for ApplierSceneGraph {
    fn default() -> Self {
        Self::new()
    }
}

impl ApplierSceneGraph {
    pub fn new() -> Self {
        let mut nodes = std::collections::HashMap::new();
        nodes.insert(1, ApplierNode::new(1, 0));
        Self {
            root_id: 1,
            nodes,
            hovered_node_id: None,
            focused_node_id: None,
            active_drag_node_id: None,
            pressed_node_id: None,
            press_jello_spring: SpringValue::new(0.0, SpringSpec::new(0.24, 680.0)),
            press_smoke_spring: SpringValue::new(0.0, SpringSpec::new(0.85, 180.0)),
            scroll_overshoot_spring: SpringValue::new(0.0, SpringSpec::new(0.42, 420.0)),
            smoking_nodes: std::collections::HashMap::new(),
            monarch_flock_clocks: std::collections::HashMap::new(),
            snow_sim: iguanodon_shaders::snowflakes::SnowSimulationState::new(),
            heart_sim: iguanodon_shaders::hearts::HeartSimulationState::new(),
            frost_sim: iguanodon_shaders::frost::FrostSimulationState::new(),
            herd_sim: iguanodon_shaders::herd::HerdSimulationState::new(),
            swallow_episode_anchor: None,
            image_atlas: DynamicImageAtlas::default(),
            transparent_backdrop: false,
            shader_time_sec: 0.0,
        }
    }

    pub fn ensure_all_node_images_packed(&mut self) {
        let missing: Vec<(u64, u32, u32, Vec<u8>)> = self
            .nodes
            .values()
            .filter_map(|n| {
                let h = n.image_hash?;
                if self.image_atlas.entries.contains_key(&h) {
                    return None;
                }
                let img = n.image.as_ref()?;
                Some((h, img.width, img.height, img.rgba_bytes.clone()))
            })
            .collect();
        for (h, w, h_px, bytes) in missing {
            let _ = self.image_atlas.ensure_packed(h, w, h_px, &bytes);
        }
    }

    pub fn set_node_image(&mut self, node_id: u64, payload: ApplierImagePayload) {
        if payload.width > 0 && payload.height > 0 && !payload.rgba_bytes.is_empty() {
            let hash = DynamicImageAtlas::hash_rgba(
                payload.width,
                payload.height,
                &payload.rgba_bytes,
            );
            let _ = self.image_atlas.ensure_packed(
                hash,
                payload.width,
                payload.height,
                &payload.rgba_bytes,
            );
            let node = self.ensure_node(node_id, 8);
            node.image_hash = Some(hash);
            node.image = Some(payload);
        } else {
            let node = self.ensure_node(node_id, 8);
            node.image_hash = None;
            node.image = None;
        }
    }

    pub fn step_animations(&mut self, dt: f32) {
        self.press_jello_spring.step(dt);
        self.press_smoke_spring.step(dt);
        self.scroll_overshoot_spring.step(dt);
        self.smoking_nodes.retain(|_, smoke_age| {
            *smoke_age += dt;
            *smoke_age < 0.75
        });

        let mut mounted_flocks: Vec<(u32, bool, f32)> = Vec::new();
        self.collect_mounted_monarch_flocks(self.root_id, 1.0, 0.0, &mut mounted_flocks);
        if !mounted_flocks.is_empty() {
            let step_dt = dt.max(0.0);
            for &(seed, active, rate) in &mounted_flocks {
                let clock = self.monarch_flock_clocks.entry(seed).or_insert(0.0);
                if active && step_dt > 0.0 {
                    *clock += step_dt * rate;
                }
            }
            // Evict any home-screen flock that has been lazy-unmounted (>= 2 screens away).
            // Note: when `mounted_flocks` is temporarily empty (e.g. App Drawer / Settings modal open),
            // resident clocks stay paused rather than evicted so returning to Home resumes in place.
            self.monarch_flock_clocks
                .retain(|k, _| mounted_flocks.iter().any(|(s, _, _)| s == k));
        }

        let root_b = self
            .nodes
            .get(&self.root_id)
            .map(|n| n.bounds)
            .unwrap_or_else(|| Rect::new(0.0, 0.0, 540.0, 1160.0));
        let root_vw = if root_b.width > 10.0 {
            root_b.width
        } else {
            540.0
        };
        let root_vh = if root_b.height > 10.0 {
            root_b.height
        } else {
            1160.0
        };

        let mut snow_screens: Vec<iguanodon_shaders::snowflakes::SnowScreenInput> = Vec::new();
        let mut fallback_caps_params: Option<iguanodon_shaders::snowflakes::SnowflakeParams> = None;
        let mut active_snow_shelves: Vec<iguanodon_shaders::snowflakes::SnowIconShelf> = Vec::new();
        let mut resident_snow_seeds: Vec<u32> = Vec::new();
        let mut any_snow_mounted = false;
        let mut other_atmo_mounted = false;
        self.collect_mounted_snow_simulation_inputs(
            self.root_id,
            1.0,
            0.0,
            root_vw,
            root_vh,
            &mut any_snow_mounted,
            &mut snow_screens,
            &mut fallback_caps_params,
            &mut active_snow_shelves,
            &mut resident_snow_seeds,
            &mut other_atmo_mounted,
        );
        if any_snow_mounted {
            if snow_screens.is_empty() && !active_snow_shelves.is_empty() {
                if let Some(fp) = fallback_caps_params {
                    snow_screens.push(iguanodon_shaders::snowflakes::SnowScreenInput {
                        flock_seed: active_snow_shelves[0].flock_seed,
                        overlay_rect: [0.0, 0.0, root_vw, root_vh],
                        params: iguanodon_shaders::snowflakes::SnowflakeParams {
                            render_mode: iguanodon_shaders::snowflakes::RENDER_MODE_FULL,
                            ..fp
                        },
                        active: true,
                        can_feed_shared_chrome: true,
                    });
                }
            }
            if !snow_screens.is_empty() || !resident_snow_seeds.is_empty() {
                self.snow_sim.step_screens(
                    dt.max(0.0),
                    &snow_screens,
                    &active_snow_shelves,
                    &resident_snow_seeds,
                );
            }
        } else if other_atmo_mounted {
            // User switched away from Snowflakes to a different global shader: clear landed snow piles.
            self.snow_sim.clear();
        }

        // Per-page Swallow flock episode anchoring: latch `anchor_page_idx` to the currently
        // active Home page whenever a new flock episode begins, and hold that anchor locked for
        // the entire episode so switching pages keeps the active swallows pinned to their page
        // (while birds crossing `x < 0` or `x > w` fly onto neighboring pages).
        if let Some((sw_params, current_page_idx)) = self.find_mounted_swallows_context() {
            match iguanodon_shaders::swallows::current_swallow_episode(
                self.shader_time_sec,
                &sw_params,
            ) {
                Some(ep) => {
                    if self.swallow_episode_anchor.map(|(e, _)| e) != Some(ep) {
                        self.swallow_episode_anchor = Some((ep, current_page_idx));
                    }
                }
                None => {
                    self.swallow_episode_anchor = None;
                }
            }
        } else if any_snow_mounted || other_atmo_mounted {
            self.swallow_episode_anchor = None;
        }

        let mut heart_screens: Vec<iguanodon_shaders::hearts::HeartScreenInput> = Vec::new();
        let mut active_heart_shelves: Vec<iguanodon_shaders::snowflakes::SnowIconShelf> = Vec::new();
        let mut resident_heart_seeds: Vec<u32> = Vec::new();
        let mut any_hearts_mounted = false;
        self.collect_mounted_heart_simulation_inputs(
            self.root_id,
            1.0,
            0.0,
            root_vw,
            root_vh,
            &mut any_hearts_mounted,
            &mut heart_screens,
            &mut active_heart_shelves,
            &mut resident_heart_seeds,
        );
        if any_hearts_mounted {
            if !heart_screens.is_empty() || !resident_heart_seeds.is_empty() {
                self.heart_sim.step_screens(
                    dt.max(0.0),
                    &heart_screens,
                    &active_heart_shelves,
                    &resident_heart_seeds,
                );
            }
        } else if any_snow_mounted || other_atmo_mounted {
            self.heart_sim.clear();
        }

        let mut frost_screens: Vec<iguanodon_shaders::frost::FrostScreenInput> = Vec::new();
        let mut resident_frost_seeds: Vec<u32> = Vec::new();
        let mut any_frost_mounted = false;
        self.collect_mounted_frost_simulation_inputs(
            self.root_id,
            1.0,
            0.0,
            root_vw,
            root_vh,
            &mut any_frost_mounted,
            &mut frost_screens,
            &mut resident_frost_seeds,
        );
        if any_frost_mounted {
            if !frost_screens.is_empty() || !resident_frost_seeds.is_empty() {
                self.frost_sim
                    .step_screens(dt.max(0.0), &frost_screens, &resident_frost_seeds);
            }
        } else if any_snow_mounted || other_atmo_mounted {
            self.frost_sim.clear();
        }

        let mut herd_screens: Vec<iguanodon_shaders::herd::HerdScreenInput> = Vec::new();
        let mut resident_herd_seeds: Vec<u32> = Vec::new();
        let mut any_herd_mounted = false;
        self.collect_mounted_herd_simulation_inputs(
            self.root_id,
            1.0,
            0.0,
            root_vw,
            root_vh,
            &mut any_herd_mounted,
            &mut herd_screens,
            &mut resident_herd_seeds,
        );
        if any_herd_mounted {
            if !herd_screens.is_empty() || !resident_herd_seeds.is_empty() {
                self.herd_sim
                    .step_screens(dt.max(0.0), &herd_screens, &resident_herd_seeds);
            }
        } else if any_snow_mounted || other_atmo_mounted {
            self.herd_sim.clear();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_mounted_heart_simulation_inputs(
        &self,
        node_id: u64,
        inherited_alpha: f32,
        inherited_rot_y: f32,
        fallback_vw: f32,
        fallback_vh: f32,
        any_hearts_mounted: &mut bool,
        heart_screens: &mut Vec<iguanodon_shaders::hearts::HeartScreenInput>,
        active_shelves: &mut Vec<iguanodon_shaders::snowflakes::SnowIconShelf>,
        resident_seeds: &mut Vec<u32>,
    ) {
        let Some(node) = self.nodes.get(&node_id) else {
            return;
        };
        let eff_alpha = (inherited_alpha * node.transform.opacity).clamp(0.0, 1.0);
        let eff_rot_y = inherited_rot_y + node.transform.rot_y_rad;
        let front_facing =
            eff_rot_y.abs() < 0.0005 || iguanodon_shaders::is_cube_3d_front_facing(eff_rot_y);
        if node.shader.shader_id == ShaderMaterialId::GlobalHearts as u8 {
            let (seed, paused, depth_layer) = unpack_heart_overlay_meta(node.visual.border_rgba)
                .unwrap_or((0, false, iguanodon_shaders::hearts::HEART_LAYER_ALL));
            let active = !paused && eff_alpha > 0.05 && front_facing;
            if depth_layer == iguanodon_shaders::hearts::HEART_LAYER_SHELVES_ONLY {
                if active && eff_alpha >= 0.35 {
                    let shelves = self.collect_sibling_snow_shelves(node_id, seed, 16.0, 3.6);
                    for sh in shelves {
                        if active_shelves.len() < iguanodon_shaders::snowflakes::MAX_ICON_CAPS
                            && !active_shelves
                                .iter()
                                .any(|e| e.flock_seed == sh.flock_seed && e.shelf_id == sh.shelf_id)
                        {
                            active_shelves.push(sh);
                        }
                    }
                }
            } else {
                *any_hearts_mounted = true;
                if !resident_seeds.contains(&seed) {
                    resident_seeds.push(seed);
                }
                let (pri_rgb, sec_rgb, rainbow) = Self::extract_heart_colors_from_node(node);
                let icon_bump_chance = if node.visual.corner_radius >= 0.99 {
                    (node.visual.corner_radius - 1.0).clamp(0.0, 1.0)
                } else {
                    iguanodon_shaders::hearts::DEFAULT_ICON_BUMP_CHANCE
                };
                let params = iguanodon_shaders::hearts::HeartParams {
                    speed: if node.shader.p0 > 0.01 {
                        node.shader.p0.clamp(0.15, 1.0)
                    } else {
                        0.50
                    },
                    density: node.shader.p1.clamp(0.10, 1.0),
                    wind: node.shader.p2.clamp(0.0, 1.0),
                    size_scale: if node.shader.p3 > 0.05 {
                        node.shader.p3.clamp(0.50, 1.70)
                    } else {
                        1.0
                    },
                    icon_bump_chance,
                    primary_rgb: pri_rgb,
                    secondary_rgb: sec_rgb,
                    rainbow_cycle: rainbow,
                };
                let b = node.bounds;
                let overlay_rect = if b.width > 10.0 && b.height > 10.0 {
                    b.to_array()
                } else {
                    [0.0, 0.0, fallback_vw, fallback_vh]
                };
                if let Some(existing) = heart_screens.iter_mut().find(|s| s.flock_seed == seed) {
                    if active {
                        existing.active = true;
                        existing.overlay_rect = overlay_rect;
                        existing.params = params;
                    }
                } else {
                    heart_screens.push(iguanodon_shaders::hearts::HeartScreenInput {
                        flock_seed: seed,
                        overlay_rect,
                        params,
                        active,
                    });
                }
                if active
                    && depth_layer != iguanodon_shaders::hearts::HEART_LAYER_BEHIND_ICONS
                    && eff_alpha >= 0.35
                {
                    let shelves = self.collect_sibling_snow_shelves(node_id, seed, 16.0, 3.6);
                    for sh in shelves {
                        if active_shelves.len() < iguanodon_shaders::snowflakes::MAX_ICON_CAPS
                            && !active_shelves
                                .iter()
                                .any(|e| e.flock_seed == sh.flock_seed && e.shelf_id == sh.shelf_id)
                        {
                            active_shelves.push(sh);
                        }
                    }
                }
            }
        }
        for &cid in &node.children {
            self.collect_mounted_heart_simulation_inputs(
                cid,
                eff_alpha,
                eff_rot_y,
                fallback_vw,
                fallback_vh,
                any_hearts_mounted,
                heart_screens,
                active_shelves,
                resident_seeds,
            );
        }
    }

    fn extract_heart_colors_from_node(node: &ApplierNode) -> ([f32; 3], [f32; 3], bool) {
        let (pri_rgb, rainbow) = if node.visual.bg_rgba != 0 {
            let c = Color::from_argb(node.visual.bg_rgba);
            ([c.r, c.g, c.b], c.a < 0.75)
        } else {
            ([1.00, 0.00, 0.00], false)
        };
        let sec_rgb = if node.visual.border_rgba != 0
            && unpack_heart_overlay_meta(node.visual.border_rgba).is_none()
        {
            let sc = Color::from_argb(node.visual.border_rgba);
            [sc.r, sc.g, sc.b]
        } else if node.visual.border_w >= 1.0 {
            let rgb24 = (node.visual.border_w - 1.0).round().max(0.0) as u32;
            [
                ((rgb24 >> 16) & 0xFF) as f32 / 255.0,
                ((rgb24 >> 8) & 0xFF) as f32 / 255.0,
                (rgb24 & 0xFF) as f32 / 255.0,
            ]
        } else {
            [
                (pri_rgb[0] * 0.56).clamp(0.0, 1.0),
                (pri_rgb[1] * 0.35).clamp(0.0, 1.0),
                (pri_rgb[2] * 0.56).clamp(0.0, 1.0),
            ]
        };
        (pri_rgb, sec_rgb, rainbow)
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_mounted_frost_simulation_inputs(
        &self,
        node_id: u64,
        inherited_alpha: f32,
        inherited_rot_y: f32,
        fallback_vw: f32,
        fallback_vh: f32,
        any_frost_mounted: &mut bool,
        frost_screens: &mut Vec<iguanodon_shaders::frost::FrostScreenInput>,
        resident_seeds: &mut Vec<u32>,
    ) {
        let Some(node) = self.nodes.get(&node_id) else {
            return;
        };
        let eff_alpha = (inherited_alpha * node.transform.opacity).clamp(0.0, 1.0);
        let eff_rot_y = inherited_rot_y + node.transform.rot_y_rad;
        let front_facing =
            eff_rot_y.abs() < 0.0005 || iguanodon_shaders::is_cube_3d_front_facing(eff_rot_y);
        if node.shader.shader_id == ShaderMaterialId::GlobalFrost as u8 {
            *any_frost_mounted = true;
            let (seed, paused) =
                unpack_monarch_flock_meta(node.visual.border_rgba).unwrap_or((0, false));
            if !resident_seeds.contains(&seed) {
                resident_seeds.push(seed);
            }
            let active = !paused && eff_alpha > 0.05 && front_facing;
            let params = Self::extract_frost_params_from_node(node);
            let b = node.bounds;
            let overlay_rect = if b.width > 10.0 && b.height > 10.0 {
                b.to_array()
            } else {
                [0.0, 0.0, fallback_vw, fallback_vh]
            };
            if let Some(existing) = frost_screens.iter_mut().find(|s| s.flock_seed == seed) {
                if active {
                    existing.active = true;
                    existing.overlay_rect = overlay_rect;
                    existing.params = params;
                }
            } else {
                frost_screens.push(iguanodon_shaders::frost::FrostScreenInput {
                    flock_seed: seed,
                    overlay_rect,
                    params,
                    active,
                });
            }
        }
        for &cid in &node.children {
            self.collect_mounted_frost_simulation_inputs(
                cid,
                eff_alpha,
                eff_rot_y,
                fallback_vw,
                fallback_vh,
                any_frost_mounted,
                frost_screens,
                resident_seeds,
            );
        }
    }

    fn extract_frost_params_from_node(
        node: &ApplierNode,
    ) -> iguanodon_shaders::frost::FrostParams {
        let (pri_rgb, rainbow) = if node.visual.bg_rgba != 0 {
            let c = Color::from_argb(node.visual.bg_rgba);
            ([c.r, c.g, c.b], c.a < 0.75)
        } else {
            ([0.97, 0.98, 1.00], false)
        };
        let sec_rgb = if node.visual.border_rgba != 0
            && unpack_monarch_flock_meta(node.visual.border_rgba).is_none()
        {
            let sc = Color::from_argb(node.visual.border_rgba);
            [sc.r, sc.g, sc.b]
        } else if node.visual.border_w >= 1.0 {
            let rgb24 = (node.visual.border_w - 1.0).round().max(0.0) as u32;
            [
                ((rgb24 >> 16) & 0xFF) as f32 / 255.0,
                ((rgb24 >> 8) & 0xFF) as f32 / 255.0,
                (rgb24 & 0xFF) as f32 / 255.0,
            ]
        } else {
            [0.34, 0.37, 0.42]
        };
        let translucency = if node.visual.corner_radius >= 0.99 {
            (node.visual.corner_radius - 1.0).clamp(0.15, 0.90)
        } else {
            iguanodon_shaders::frost::DEFAULT_FROST_TRANSLUCENCY
        };
        iguanodon_shaders::frost::FrostParams {
            intensity: if node.shader.p0 > 0.01 {
                node.shader.p0.clamp(0.15, 1.0)
            } else {
                0.38
            },
            growth_rate: if node.shader.p1 > 0.01 {
                node.shader.p1.clamp(0.10, 1.0)
            } else {
                0.35
            },
            melt_rate: node.shader.p2.clamp(0.0, 1.0),
            translucency,
            size_scale: if node.shader.p3 > 0.05 {
                node.shader.p3.clamp(0.50, 1.70)
            } else {
                1.0
            },
            primary_rgb: pri_rgb,
            secondary_rgb: sec_rgb,
            rainbow_cycle: rainbow,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_mounted_herd_simulation_inputs(
        &self,
        node_id: u64,
        inherited_alpha: f32,
        inherited_rot_y: f32,
        fallback_vw: f32,
        fallback_vh: f32,
        any_herd_mounted: &mut bool,
        herd_screens: &mut Vec<iguanodon_shaders::herd::HerdScreenInput>,
        resident_seeds: &mut Vec<u32>,
    ) {
        let Some(node) = self.nodes.get(&node_id) else {
            return;
        };
        let eff_alpha = (inherited_alpha * node.transform.opacity).clamp(0.0, 1.0);
        let eff_rot_y = inherited_rot_y + node.transform.rot_y_rad;
        let front_facing =
            eff_rot_y.abs() < 0.0005 || iguanodon_shaders::is_cube_3d_front_facing(eff_rot_y);
        if node.shader.shader_id == ShaderMaterialId::GlobalHerd as u8 {
            *any_herd_mounted = true;
            let (seed, paused, _) =
                unpack_herd_overlay_meta(node.visual.border_rgba).unwrap_or((0, false, 0));
            if !resident_seeds.contains(&seed) {
                resident_seeds.push(seed);
            }
            let active = !paused && eff_alpha > 0.05 && front_facing;
            let params = Self::extract_herd_params_from_node(node);
            let b = node.bounds;
            let overlay_rect = if b.width > 10.0 && b.height > 10.0 {
                b.to_array()
            } else {
                [0.0, 0.0, fallback_vw, fallback_vh]
            };
            if let Some(existing) = herd_screens.iter_mut().find(|s| s.flock_seed == seed) {
                if active {
                    existing.active = true;
                    existing.overlay_rect = overlay_rect;
                    existing.params = params;
                }
            } else {
                herd_screens.push(iguanodon_shaders::herd::HerdScreenInput {
                    flock_seed: seed,
                    overlay_rect,
                    params,
                    active,
                });
            }
        }
        for &cid in &node.children {
            self.collect_mounted_herd_simulation_inputs(
                cid,
                eff_alpha,
                eff_rot_y,
                fallback_vw,
                fallback_vh,
                any_herd_mounted,
                herd_screens,
                resident_seeds,
            );
        }
    }

    fn extract_herd_params_from_node(
        node: &ApplierNode,
    ) -> iguanodon_shaders::herd::HerdParams {
        let (_, _, animal_code) =
            unpack_herd_overlay_meta(node.visual.border_rgba).unwrap_or((0, false, 0));
        let dust_rgb = if node.visual.bg_rgba != 0 {
            let c = Color::from_argb(node.visual.bg_rgba);
            [c.r, c.g, c.b]
        } else {
            [0.78, 0.67, 0.50]
        };
        let track_rgb = if node.visual.border_w >= 1.0 {
            let rgb24 = (node.visual.border_w - 1.0).round().max(0.0) as u32;
            [
                ((rgb24 >> 16) & 0xFF) as f32 / 255.0,
                ((rgb24 >> 8) & 0xFF) as f32 / 255.0,
                (rgb24 & 0xFF) as f32 / 255.0,
            ]
        } else {
            [
                (dust_rgb[0] * 0.48).clamp(0.04, 0.90),
                (dust_rgb[1] * 0.46).clamp(0.04, 0.90),
                (dust_rgb[2] * 0.42).clamp(0.04, 0.90),
            ]
        };
        let track_fade_speed = if node.visual.corner_radius >= 0.99 {
            (node.visual.corner_radius - 1.0).clamp(0.05, 1.0)
        } else {
            0.45
        };
        iguanodon_shaders::herd::HerdParams {
            animal: iguanodon_shaders::herd::HerdAnimalKind::from_code(animal_code),
            speed: if node.shader.p0 > 0.01 {
                node.shader.p0.clamp(0.15, 1.0)
            } else {
                0.50
            },
            viewer_distance: if node.shader.p1 > 0.01 {
                node.shader.p1.clamp(0.10, 1.0)
            } else {
                0.50
            },
            dust_amount: node.shader.p2.clamp(0.0, 1.0),
            critter_count_scale: if node.shader.p3 > 0.05 {
                node.shader.p3.clamp(0.50, 1.70)
            } else {
                1.0
            },
            track_fade_speed,
            track_rgb,
            dust_rgb,
        }
    }

    fn find_mounted_swallows_context(
        &self,
    ) -> Option<(iguanodon_shaders::swallows::SwallowParams, i32)> {
        let mut best: Option<(iguanodon_shaders::swallows::SwallowParams, i32, i32)> = None;
        self.collect_mounted_swallows_context(self.root_id, 1.0, &mut best);
        best.map(|(p, idx, _)| (p, idx))
    }

    fn collect_mounted_swallows_context(
        &self,
        node_id: u64,
        inherited_alpha: f32,
        best: &mut Option<(iguanodon_shaders::swallows::SwallowParams, i32, i32)>,
    ) {
        let Some(node) = self.nodes.get(&node_id) else {
            return;
        };
        let eff_alpha = (inherited_alpha * node.transform.opacity).clamp(0.0, 1.0);
        if eff_alpha <= 0.01 {
            return;
        }
        if node.shader.shader_id == ShaderMaterialId::GlobalSwallows as u8 {
            let spd = if node.shader.p0 > 0.01 {
                node.shader.p0.clamp(0.15, 1.0)
            } else {
                0.45
            };
            let bcs = if node.shader.p3 > 0.05 {
                node.shader.p3.clamp(0.50, 1.70)
            } else {
                1.0
            };
            let params = iguanodon_shaders::swallows::SwallowParams {
                speed: spd,
                flock_density: node.shader.p1.clamp(0.10, 1.0),
                frequency: node.shader.p2.clamp(0.0, 1.0),
                bird_count_scale: bcs,
            };
            let (page_idx, is_curr) =
                unpack_swallow_page_meta(node.visual.border_rgba).unwrap_or((0, true));
            let score = (if is_curr { 100_000 } else { 0 })
                + (eff_alpha * 1_000.0) as i32
                - (node.bounds.x.abs() as i32);
            if best.map(|(_, _, s)| score > s).unwrap_or(true) {
                *best = Some((params, page_idx, score));
            }
        }
        for &cid in &node.children {
            self.collect_mounted_swallows_context(cid, eff_alpha, best);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_mounted_snow_simulation_inputs(
        &self,
        node_id: u64,
        inherited_alpha: f32,
        inherited_rot_y: f32,
        fallback_vw: f32,
        fallback_vh: f32,
        any_snow_mounted: &mut bool,
        snow_screens: &mut Vec<iguanodon_shaders::snowflakes::SnowScreenInput>,
        fallback_caps_params: &mut Option<iguanodon_shaders::snowflakes::SnowflakeParams>,
        active_shelves: &mut Vec<iguanodon_shaders::snowflakes::SnowIconShelf>,
        resident_seeds: &mut Vec<u32>,
        other_atmo_mounted: &mut bool,
    ) {
        let Some(node) = self.nodes.get(&node_id) else {
            return;
        };
        let eff_alpha = (inherited_alpha * node.transform.opacity).clamp(0.0, 1.0);
        let eff_rot_y = inherited_rot_y + node.transform.rot_y_rad;
        let front_facing =
            eff_rot_y.abs() < 0.0005 || iguanodon_shaders::is_cube_3d_front_facing(eff_rot_y);
        if node.shader.shader_id == ShaderMaterialId::GlobalSnowflakes as u8 {
            *any_snow_mounted = true;
            let (seed, paused, render_mode) = unpack_snow_overlay_meta(node.visual.border_rgba)
                .unwrap_or((0, false, iguanodon_shaders::snowflakes::RENDER_MODE_FULL));
            if !resident_seeds.contains(&seed) {
                resident_seeds.push(seed);
            }
            let melt_s = if node.shader.p0 > 0.01 {
                node.shader.p0.clamp(0.10, 1.0)
            } else {
                0.55
            };
            let dens = node.shader.p1.clamp(0.10, 1.0);
            let wnd = node.shader.p2.clamp(0.0, 1.0);
            let sz = if node.shader.p3 > 0.05 {
                node.shader.p3.clamp(0.50, 1.70)
            } else {
                1.0
            };
            let candidate = iguanodon_shaders::snowflakes::SnowflakeParams {
                melt_setting: melt_s,
                density: dens,
                wind: wnd,
                size_scale: sz,
                render_mode,
            };
            let b = node.bounds;
            let overlay_rect = if b.width > 10.0 && b.height > 10.0 {
                b.to_array()
            } else {
                [0.0, 0.0, fallback_vw, fallback_vh]
            };
            let active = !paused && eff_alpha > 0.05 && front_facing;
            if active && fallback_caps_params.is_none() {
                *fallback_caps_params = Some(candidate);
            }
            let can_feed_shared_chrome = active
                && overlay_rect[0].abs() < overlay_rect[2].max(200.0) * 0.30
                && eff_rot_y.abs() < 0.35;

            if render_mode != iguanodon_shaders::snowflakes::RENDER_MODE_CAPS_ONLY {
                if let Some(existing) = snow_screens.iter_mut().find(|s| s.flock_seed == seed) {
                    if active {
                        existing.active = true;
                        existing.overlay_rect = overlay_rect;
                        existing.params = candidate;
                        existing.can_feed_shared_chrome |= can_feed_shared_chrome;
                    }
                } else {
                    snow_screens.push(iguanodon_shaders::snowflakes::SnowScreenInput {
                        flock_seed: seed,
                        overlay_rect,
                        params: candidate,
                        active,
                        can_feed_shared_chrome,
                    });
                }
            }

            if active
                && render_mode != iguanodon_shaders::snowflakes::RENDER_MODE_FALLING_ONLY
                && eff_alpha >= 0.35
            {
                let shelves = self.collect_sibling_snow_shelves(node_id, seed, 12.0, 3.0);
                for sh in shelves {
                    if active_shelves.len() < iguanodon_shaders::snowflakes::MAX_ICON_CAPS
                        && !active_shelves
                            .iter()
                            .any(|e| e.flock_seed == sh.flock_seed && e.shelf_id == sh.shelf_id)
                    {
                        active_shelves.push(sh);
                    }
                }
            }
        } else if (17..=28).contains(&node.shader.shader_id) {
            *other_atmo_mounted = true;
        }
        for &cid in &node.children {
            self.collect_mounted_snow_simulation_inputs(
                cid,
                eff_alpha,
                eff_rot_y,
                fallback_vw,
                fallback_vh,
                any_snow_mounted,
                snow_screens,
                fallback_caps_params,
                active_shelves,
                resident_seeds,
                other_atmo_mounted,
            );
        }
    }

    fn extract_atmo_clock_rate_from_node(node: &ApplierNode) -> f32 {
        if node.shader.shader_id == ShaderMaterialId::GlobalFog as u8 {
            if node.visual.corner_radius >= 0.99 {
                let s = (node.visual.corner_radius - 1.0).clamp(0.05, 1.00);
                iguanodon_shaders::fog_speed_multiplier(s)
            } else {
                1.0
            }
        } else if node.shader.shader_id == ShaderMaterialId::GlobalRisingSmoke as u8 {
            if node.visual.corner_radius >= 9.5 {
                let raw = (node.visual.corner_radius - 10.0).round().max(0.0) as u32;
                let s = ((raw / 2000) as f32 * 0.001).clamp(0.05, 1.00);
                iguanodon_shaders::smoke_speed_multiplier(s)
            } else {
                1.0
            }
        } else {
            1.0
        }
    }

    fn extract_smoke_style_from_node(
        node: &ApplierNode,
    ) -> Option<([f32; 3], [f32; 3], f32, bool)> {
        if node.visual.bg_rgba == 0
            && node.visual.corner_radius < 9.5
            && node.visual.border_w < 1.0
        {
            return None;
        }
        let (pri_rgb, rainbow) = if node.visual.bg_rgba != 0 {
            let c = Color::from_argb(node.visual.bg_rgba);
            ([c.r, c.g, c.b], c.a < 0.75)
        } else {
            ([0.925, 0.949, 0.980], false)
        };
        let sec_rgb = if node.visual.border_rgba != 0
            && unpack_monarch_flock_meta(node.visual.border_rgba).is_none()
        {
            let sc = Color::from_argb(node.visual.border_rgba);
            [sc.r, sc.g, sc.b]
        } else if node.visual.border_w >= 1.0 {
            let rgb24 = (node.visual.border_w - 1.0).round().max(0.0) as u32;
            [
                ((rgb24 >> 16) & 0xFF) as f32 / 255.0,
                ((rgb24 >> 8) & 0xFF) as f32 / 255.0,
                (rgb24 & 0xFF) as f32 / 255.0,
            ]
        } else {
            [0.365, 0.408, 0.471]
        };
        let blackness = if node.visual.corner_radius >= 9.5 {
            let raw = (node.visual.corner_radius - 10.0).round().max(0.0) as u32;
            ((raw % 2000) as f32 * 0.001).clamp(0.0, 1.0)
        } else {
            0.35
        };
        Some((pri_rgb, sec_rgb, blackness, rainbow))
    }

    fn collect_mounted_monarch_flocks(
        &self,
        node_id: u64,
        inherited_alpha: f32,
        inherited_rot_y: f32,
        out: &mut Vec<(u32, bool, f32)>,
    ) {
        let Some(node) = self.nodes.get(&node_id) else {
            return;
        };
        let eff_alpha = (inherited_alpha * node.transform.opacity).clamp(0.0, 1.0);
        let eff_rot_y = inherited_rot_y + node.transform.rot_y_rad;
        let front_facing =
            eff_rot_y.abs() < 0.0005 || iguanodon_shaders::is_cube_3d_front_facing(eff_rot_y);
        if (17..=20).contains(&node.shader.shader_id)
            || node.shader.shader_id == ShaderMaterialId::GlobalMonarchButterflies as u8
            || node.shader.shader_id == ShaderMaterialId::GlobalFireflies as u8
        {
            if let Some((seed, paused)) = unpack_monarch_flock_meta(node.visual.border_rgba) {
                let active = !paused && eff_alpha > 0.004 && front_facing;
                let rate = Self::extract_atmo_clock_rate_from_node(node);
                if let Some(existing) = out.iter_mut().find(|(s, _, _)| *s == seed) {
                    if active {
                        existing.1 = true;
                        existing.2 = rate;
                    }
                } else {
                    out.push((seed, active, rate));
                }
            }
        }
        for &cid in &node.children {
            self.collect_mounted_monarch_flocks(cid, eff_alpha, eff_rot_y, out);
        }
    }

    pub fn ensure_node(&mut self, node_id: u64, kind: u8) -> &mut ApplierNode {
        self.nodes
            .entry(node_id)
            .or_insert_with(|| ApplierNode::new(node_id, kind))
    }

    pub fn insert_child(&mut self, parent_id: u64, index: usize, child_id: u64, kind: u8) {
        {
            let child = self.ensure_node(child_id, kind);
            child.kind = kind;
            child.parent_id = Some(parent_id);
        }
        let parent = self.ensure_node(parent_id, 0);
        parent.children.retain(|&id| id != child_id);
        let idx = index.min(parent.children.len());
        parent.children.insert(idx, child_id);
    }

    pub fn move_children(&mut self, parent_id: u64, from: usize, to: usize, count: usize) {
        if let Some(parent) = self.nodes.get_mut(&parent_id) {
            if count == 0 || from >= parent.children.len() {
                return;
            }
            let end = (from + count).min(parent.children.len());
            let moved: Vec<u64> = parent.children.drain(from..end).collect();
            let dst = to.min(parent.children.len());
            for (i, id) in moved.into_iter().enumerate() {
                parent.children.insert(dst + i, id);
            }
        }
    }

    pub fn remove_children(&mut self, parent_id: u64, index: usize, count: usize) {
        let removed_ids: Vec<u64> = if let Some(parent) = self.nodes.get_mut(&parent_id) {
            if index >= parent.children.len() || count == 0 {
                Vec::new()
            } else {
                let end = (index + count).min(parent.children.len());
                parent.children.drain(index..end).collect()
            }
        } else {
            Vec::new()
        };
        for id in removed_ids {
            self.remove_subtree(id);
        }
    }

    fn remove_subtree(&mut self, node_id: u64) {
        if self.focused_node_id == Some(node_id) {
            self.focused_node_id = None;
        }
        if let Some(node) = self.nodes.remove(&node_id) {
            for child in node.children {
                self.remove_subtree(child);
            }
        }
    }

    pub fn clear(&mut self) {
        self.nodes.clear();
        self.nodes.insert(1, ApplierNode::new(1, 0));
        self.hovered_node_id = None;
        self.focused_node_id = None;
        self.active_drag_node_id = None;
        self.monarch_flock_clocks.clear();
        self.heart_sim.clear();
        self.frost_sim.clear();
        self.herd_sim.clear();
        self.swallow_episode_anchor = None;
        self.snow_sim.clear();
    }

    /// Recomputes layout bounds (`Rect`) across the retained `ApplierSceneGraph` for hit-testing.
    pub fn recompute_layout(&mut self, viewport_w: f32, viewport_h: f32) {
        let root_rect = Rect::new(0.0, 0.0, viewport_w.max(1.0), viewport_h.max(1.0));
        self.layout_subtree(self.root_id, root_rect);
    }

    /// Estimates a node's natural content width when `layout.width <= 0.0` (used for horizontal scroll
    /// rows, action pills alongside `weight` siblings, and justified rows).
    pub fn intrinsic_node_width(&self, node_id: u64) -> f32 {
        let Some(node) = self.nodes.get(&node_id) else {
            return 0.0;
        };
        if node.layout.width > 0.0 {
            return node.layout.width.max(node.layout.min_w).min(node.layout.max_w);
        }
        let pad_w = node.layout.pad_l + node.layout.pad_r;
        let raw_w = if let Some(txt) = &node.text {
            if txt.text.is_empty() && node.kind != 7 {
                pad_w
            } else {
                let is_headline = txt.font_size_sp >= 18.0;
                let measured = measure_text_sized_px(&txt.text, is_headline);
                measured + pad_w + if node.kind == 5 || node.kind == 7 { 20.0 } else { 8.0 }
            }
        } else if node.children.is_empty() {
            pad_w
        } else if node.layout.flex_dir == 1 {
            let mut sum = 0.0_f32;
            for &cid in &node.children {
                sum += self.intrinsic_node_width(cid);
            }
            let gaps = node.layout.gap * (node.children.len().saturating_sub(1) as f32);
            sum + gaps + pad_w
        } else {
            let mut max_w = 0.0_f32;
            for &cid in &node.children {
                max_w = max_w.max(self.intrinsic_node_width(cid));
            }
            max_w + pad_w
        };
        let min_floor = if node.event_mask != 0 && raw_w > 0.0 {
            node.layout.min_w.max(MIN_TOUCH_TARGET_DP)
        } else {
            node.layout.min_w
        };
        if raw_w <= 0.0 && node.layout.min_w <= 0.0 {
            0.0
        } else {
            raw_w.max(min_floor).min(node.layout.max_w)
        }
    }

    /// Estimates a node's natural content height when `layout.height <= 0.0` (used for wrap-content
    /// modal cards inside `Box`, `verticalScroll` columns, and intrinsic `Text`/`Divider`/`Row` heights).
    pub fn intrinsic_node_height(&self, node_id: u64) -> f32 {
        let Some(node) = self.nodes.get(&node_id) else {
            return 0.0;
        };
        if node.layout.height > 0.0 {
            return node.layout.height;
        }
        let pad_h = node.layout.pad_t + node.layout.pad_b;
        let raw_h = if node.kind == 11 {
            // HorizontalDivider
            2.0 + pad_h.max(4.0)
        } else if let Some(txt) = &node.text {
            let is_headline = txt.font_size_sp >= 18.0;
            let line_h = if is_headline {
                26.0
            } else if txt.font_size_sp <= 12.0 {
                17.0
            } else {
                21.0
            };
            let lines = if txt.max_lines != 1 && txt.text.len() > 44 {
                ((measure_text_sized_px(&txt.text, is_headline) / 340.0).ceil() as usize).clamp(1, 6)
            } else {
                1
            };
            let base = (lines as f32) * line_h + pad_h;
            if node.kind == 5 || node.kind == 7 {
                base.max(MIN_TOUCH_TARGET_DP)
            } else {
                base
            }
        } else if node.children.is_empty() {
            if node.event_mask != 0 {
                pad_h.max(MIN_TOUCH_TARGET_DP)
            } else {
                pad_h
            }
        } else if node.layout.flex_dir == 1 || node.layout.flex_dir == 2 {
            // Row or Box: max child height + vertical padding
            let mut max_h = 0.0_f32;
            for &cid in &node.children {
                max_h = max_h.max(self.intrinsic_node_height(cid));
            }
            max_h + pad_h
        } else {
            // Column: sum of child heights + gaps + vertical padding
            let mut sum_h = 0.0_f32;
            for &cid in &node.children {
                sum_h += self.intrinsic_node_height(cid);
            }
            let gaps = node.layout.gap * (node.children.len().saturating_sub(1) as f32);
            sum_h + gaps + pad_h
        };
        if node.event_mask != 0 && raw_h > 0.0 {
            raw_h.max(MIN_TOUCH_TARGET_DP)
        } else {
            raw_h
        }
    }

    fn compute_axis_justification(
        justify: u8,
        count: usize,
        base_gap: f32,
        extra_space: f32,
    ) -> (f32, f32) {
        if count == 0 || extra_space <= 0.5 {
            return (0.0, base_gap);
        }
        match justify {
            1 => (extra_space * 0.5, base_gap), // Center
            2 => (extra_space, base_gap),       // End / Bottom
            3 => {
                // SpaceBetween
                if count > 1 {
                    (0.0, base_gap + extra_space / ((count - 1) as f32))
                } else {
                    (0.0, base_gap)
                }
            }
            4 => {
                // SpaceEvenly
                let slot = extra_space / ((count + 1) as f32);
                (slot, base_gap + slot)
            }
            5 => {
                // SpaceAround
                let slot = extra_space / (count as f32);
                (slot * 0.5, base_gap + slot)
            }
            _ => (0.0, base_gap),
        }
    }

    fn layout_subtree(&mut self, node_id: u64, rect: Rect) {
        let (effective_rect, children, layout, scroll_axis, req_scroll) =
            match self.nodes.get_mut(&node_id) {
                Some(node) => {
                    let mut b = rect;
                    if node.event_mask != 0 {
                        if node.layout.width <= 0.0 {
                            b.width = b.width.max(MIN_TOUCH_TARGET_DP);
                        }
                        if node.layout.height <= 0.0 {
                            b.height = b.height.max(MIN_TOUCH_TARGET_DP);
                        }
                    }
                    let tx = node.transform;
                    if tx.scale_x != 1.0
                        || tx.scale_y != 1.0
                        || tx.offset_x != 0.0
                        || tx.offset_y != 0.0
                    {
                        let sw = (b.width * tx.scale_x.max(0.0)).max(0.0);
                        let sh = (b.height * tx.scale_y.max(0.0)).max(0.0);
                        b.x = b.x + (b.width - sw) * 0.5 + tx.offset_x;
                        b.y = b.y + (b.height - sh) * 0.5 + tx.offset_y;
                        b.width = sw;
                        b.height = sh;
                    }
                    node.bounds = b;
                    (
                        b,
                        node.children.clone(),
                        node.layout,
                        node.scroll_axis,
                        node.scroll_offset_px,
                    )
                }
                None => return,
            };
        let rect = effective_rect;
        if children.is_empty() {
            return;
        }
        let inner_x = rect.x + layout.pad_l;
        let inner_y = rect.y + layout.pad_t;
        let inner_w = (rect.width - layout.pad_l - layout.pad_r).max(0.0);
        let inner_h = (rect.height - layout.pad_t - layout.pad_b).max(0.0);
        let total_gap = layout.gap * (children.len().saturating_sub(1) as f32);

        match layout.flex_dir {
            1 => {
                // Row (horizontal + optional horizontalScroll + weight + Arrangement justification)
                let is_hscroll = scroll_axis == 2;
                let mut weight_sum = 0.0_f32;
                if !is_hscroll {
                    for &cid in &children {
                        if let Some(c) = self.nodes.get(&cid) {
                            if c.layout.width <= 0.0 && c.layout.weight > 0.0 {
                                weight_sum += c.layout.weight;
                            }
                        }
                    }
                }

                let mut resolved_widths = Vec::with_capacity(children.len());
                let mut fixed_w_sum = 0.0_f32;
                let mut auto_count = 0_usize;

                for &cid in &children {
                    if let Some(c) = self.nodes.get(&cid) {
                        if c.layout.width > 0.0 {
                            let w = c.layout.width.max(c.layout.min_w).min(c.layout.max_w);
                            fixed_w_sum += w;
                            resolved_widths.push(Some(w));
                        } else if !is_hscroll && c.layout.weight > 0.0 {
                            resolved_widths.push(None);
                        } else if is_hscroll || weight_sum > 0.0 || layout.justify != 0 {
                            let iw = self.intrinsic_node_width(cid);
                            if iw > 0.0 {
                                fixed_w_sum += iw;
                                resolved_widths.push(Some(iw));
                            } else {
                                auto_count += 1;
                                resolved_widths.push(None);
                            }
                        } else {
                            let iw = self.intrinsic_node_width(cid);
                            if iw > 0.0 && children.len() > 1 && (c.text.is_some() || c.kind == 5) {
                                fixed_w_sum += iw;
                                resolved_widths.push(Some(iw));
                            } else {
                                auto_count += 1;
                                resolved_widths.push(None);
                            }
                        }
                    } else {
                        auto_count += 1;
                        resolved_widths.push(None);
                    }
                }

                let content_w = fixed_w_sum + total_gap + layout.pad_l + layout.pad_r;
                let eff_scroll = if is_hscroll {
                    let max_scroll = (content_w - rect.width).max(0.0);
                    let clamped = req_scroll.clamp(0.0, max_scroll);
                    if let Some(n) = self.nodes.get_mut(&node_id) {
                        n.content_extent_px = content_w;
                        n.eff_scroll_px = clamped;
                    }
                    clamped
                } else {
                    0.0
                };
                let rem_w = (inner_w - fixed_w_sum - total_gap).max(0.0);
                let auto_slice_w = if weight_sum <= 0.0 && auto_count > 0 {
                    rem_w / (auto_count as f32)
                } else {
                    0.0
                };

                let mut final_dims = Vec::with_capacity(children.len());
                let mut used_w_sum = 0.0_f32;
                for (idx, &child_id) in children.iter().enumerate() {
                    let (cw, ch) = self
                        .nodes
                        .get(&child_id)
                        .map(|c| {
                            let w = if let Some(fw) = resolved_widths[idx] {
                                fw
                            } else if !is_hscroll && c.layout.weight > 0.0 && weight_sum > 0.0 {
                                rem_w * (c.layout.weight / weight_sum)
                            } else {
                                auto_slice_w
                            };
                            let h = if c.layout.height > 0.0 {
                                c.layout.height
                            } else {
                                let ih = self.intrinsic_node_height(child_id);
                                if ih > 0.0 && ih < inner_h && (c.text.is_some() || c.kind == 5 || c.visual.bg_rgba != 0 || c.visual.border_w > 0.0) {
                                    ih
                                } else {
                                    inner_h
                                }
                            };
                            (w.max(c.layout.min_w).min(c.layout.max_w), h)
                        })
                        .unwrap_or((auto_slice_w, inner_h));
                    used_w_sum += cw;
                    final_dims.push((child_id, cw, ch));
                }

                let extra_w = if is_hscroll {
                    0.0
                } else {
                    (inner_w - used_w_sum - total_gap).max(0.0)
                };
                let (start_dx, eff_gap) = Self::compute_axis_justification(
                    layout.justify,
                    final_dims.len(),
                    layout.gap,
                    extra_w,
                );

                let mut cx = inner_x - eff_scroll + start_dx;
                for (child_id, cw, ch) in final_dims {
                    let cy = match layout.align {
                        1 => inner_y + ((inner_h - ch) * 0.5).max(0.0), // CenterVertically
                        2 => inner_y + (inner_h - ch).max(0.0),         // Bottom
                        _ => inner_y,
                    };
                    self.layout_subtree(child_id, Rect::new(cx, cy, cw, ch));
                    cx += cw + eff_gap;
                }
            }
            2 => {
                // Box (stack with 9-point Alignment + wrap-content modal cards + optional vertical scroll)
                let mut max_child_h = 0.0_f32;
                let mut child_natural_heights = Vec::with_capacity(children.len());
                for &cid in &children {
                    let ch = if let Some(c) = self.nodes.get(&cid) {
                        if c.layout.height > 0.0 {
                            c.layout.height
                        } else if scroll_axis == 1 {
                            let ih = self.intrinsic_node_height(cid);
                            if ih > 0.0 { ih } else { inner_h }
                        } else if c.layout.flex_dir == 0 && !c.children.is_empty() && (c.visual.bg_rgba != 0 || c.visual.border_w > 0.0 || c.shader.shader_id != 0) {
                            // Wrap-content modal/popup card Column inside an aligned Box
                            let ih = self.intrinsic_node_height(cid);
                            if ih > 0.0 { ih.min(inner_h) } else { inner_h }
                        } else if c.text.is_some() || c.kind == 5 {
                            let ih = self.intrinsic_node_height(cid);
                            if ih > 0.0 { ih.min(inner_h) } else { inner_h }
                        } else {
                            inner_h
                        }
                    } else {
                        inner_h
                    };
                    if ch > max_child_h {
                        max_child_h = ch;
                    }
                    child_natural_heights.push(ch);
                }
                let content_h = max_child_h + layout.pad_t + layout.pad_b;
                let eff_scroll = if scroll_axis == 1 {
                    let max_scroll = (content_h - rect.height).max(0.0);
                    let clamped = req_scroll.clamp(0.0, max_scroll);
                    if let Some(n) = self.nodes.get_mut(&node_id) {
                        n.content_extent_px = content_h;
                        n.eff_scroll_px = clamped;
                    }
                    clamped
                } else {
                    0.0
                };
                // Leave 10px right gutter for scrollbar when vertically overflowing
                let scroll_gutter = if scroll_axis == 1 && content_h > rect.height + 2.0 {
                    10.0
                } else {
                    0.0
                };
                let box_inner_w = (inner_w - scroll_gutter).max(0.0);

                for (idx, child_id) in children.into_iter().enumerate() {
                    let resolved_h = child_natural_heights[idx];
                    let (cw, ch) = self
                        .nodes
                        .get(&child_id)
                        .map(|c| {
                            let w = if c.layout.width > 0.0 {
                                c.layout.width.min(if scroll_gutter > 0.0 { box_inner_w } else { c.layout.width })
                            } else if (c.text.is_some() || c.kind == 5 || (c.layout.flex_dir == 1 && c.visual.bg_rgba != 0))
                                && (layout.align == 1 || layout.align == 2 || layout.align == 4 || layout.align == 5 || layout.align == 7 || layout.align == 8)
                            {
                                let iw = self.intrinsic_node_width(child_id);
                                if iw > 0.0 { iw.min(box_inner_w) } else { box_inner_w }
                            } else {
                                box_inner_w
                            };
                            (w.max(c.layout.min_w).min(c.layout.max_w), resolved_h)
                        })
                        .unwrap_or((box_inner_w, inner_h));
                    let dx = match layout.align {
                        1 | 4 | 7 => ((box_inner_w - cw) * 0.5).max(0.0), // TopCenter, Center, BottomCenter
                        2 | 5 | 8 => (box_inner_w - cw).max(0.0),         // TopEnd, CenterEnd, BottomEnd
                        _ => 0.0,
                    };
                    let dy = if scroll_axis == 1 {
                        -eff_scroll
                    } else {
                        match layout.align {
                            3 | 4 | 5 => ((inner_h - ch) * 0.5).max(0.0), // CenterStart, Center, CenterEnd
                            6 | 7 | 8 => (inner_h - ch).max(0.0),         // BottomStart, BottomCenter, BottomEnd
                            _ => 0.0,
                        }
                    };
                    self.layout_subtree(child_id, Rect::new(inner_x + dx, inner_y + dy, cw, ch));
                }
            }
            _ => {
                // Column (vertical default + intrinsic heights + optional vertical scroll + Arrangement justification)
                let is_vscroll = scroll_axis == 1;
                let mut weight_sum = 0.0_f32;
                if !is_vscroll {
                    for &cid in &children {
                        if let Some(c) = self.nodes.get(&cid) {
                            if c.layout.height <= 0.0 && c.layout.weight > 0.0 {
                                weight_sum += c.layout.weight;
                            }
                        }
                    }
                }

                let mut resolved_heights = Vec::with_capacity(children.len());
                let mut fixed_h_sum = 0.0_f32;
                let mut auto_count = 0_usize;
                for &cid in &children {
                    if let Some(c) = self.nodes.get(&cid) {
                        if c.layout.height > 0.0 {
                            fixed_h_sum += c.layout.height;
                            resolved_heights.push(Some(c.layout.height));
                        } else if !is_vscroll && c.layout.weight > 0.0 {
                            resolved_heights.push(None);
                        } else {
                            let ih = self.intrinsic_node_height(cid);
                            if ih > 0.0 {
                                fixed_h_sum += ih;
                                resolved_heights.push(Some(ih));
                            } else {
                                auto_count += 1;
                                resolved_heights.push(None);
                            }
                        }
                    } else {
                        auto_count += 1;
                        resolved_heights.push(None);
                    }
                }

                let content_h = fixed_h_sum + total_gap + layout.pad_t + layout.pad_b;
                let eff_scroll = if is_vscroll {
                    let max_scroll = (content_h - rect.height).max(0.0);
                    let clamped = req_scroll.clamp(0.0, max_scroll);
                    if let Some(n) = self.nodes.get_mut(&node_id) {
                        n.content_extent_px = content_h;
                        n.eff_scroll_px = clamped;
                    }
                    clamped
                } else {
                    0.0
                };
                let scroll_gutter = if is_vscroll && content_h > rect.height + 2.0 {
                    10.0
                } else {
                    0.0
                };
                let col_inner_w = (inner_w - scroll_gutter).max(0.0);
                let rem_h = (inner_h - fixed_h_sum - total_gap).max(0.0);
                let auto_slice_h = if weight_sum <= 0.0 && auto_count > 0 {
                    rem_h / (auto_count as f32)
                } else {
                    0.0
                };

                let mut final_dims = Vec::with_capacity(children.len());
                let mut used_h_sum = 0.0_f32;
                for (idx, &child_id) in children.iter().enumerate() {
                    let (cw, ch) = self
                        .nodes
                        .get(&child_id)
                        .map(|c| {
                            let w = if c.layout.width > 0.0 {
                                c.layout.width.min(if scroll_gutter > 0.0 { col_inner_w } else { c.layout.width })
                            } else if layout.align != 0 && (c.text.is_some() || c.kind == 5) {
                                let iw = self.intrinsic_node_width(child_id);
                                if iw > 0.0 { iw.min(col_inner_w) } else { col_inner_w }
                            } else {
                                col_inner_w
                            };
                            let h = if let Some(fh) = resolved_heights[idx] {
                                fh
                            } else if !is_vscroll && c.layout.weight > 0.0 && weight_sum > 0.0 {
                                rem_h * (c.layout.weight / weight_sum)
                            } else {
                                auto_slice_h
                            };
                            (w.max(c.layout.min_w).min(c.layout.max_w), h)
                        })
                        .unwrap_or((col_inner_w, auto_slice_h));
                    used_h_sum += ch;
                    final_dims.push((child_id, cw, ch));
                }

                let extra_h = if is_vscroll {
                    0.0
                } else {
                    (inner_h - used_h_sum - total_gap).max(0.0)
                };
                let (start_dy, eff_gap) = Self::compute_axis_justification(
                    layout.justify,
                    final_dims.len(),
                    layout.gap,
                    extra_h,
                );

                let mut cy = inner_y - eff_scroll + start_dy;
                for (child_id, cw, ch) in final_dims {
                    let cx = match layout.align {
                        1 => inner_x + ((col_inner_w - cw) * 0.5).max(0.0), // CenterHorizontally
                        2 => inner_x + (col_inner_w - cw).max(0.0),         // End
                        _ => inner_x,
                    };
                    self.layout_subtree(child_id, Rect::new(cx, cy, cw, ch));
                    cy += ch + eff_gap;
                }
            }
        }
    }

    /// Deepest-first hit-test against nodes in `ApplierSceneGraph` whose `event_mask & required_mask != 0`.
    pub fn hit_test_masked(&self, pt: Point, required_mask: u32) -> Option<u64> {
        self.hit_test_node(self.root_id, pt, required_mask)
    }

    fn hit_test_node(&self, node_id: u64, pt: Point, required_mask: u32) -> Option<u64> {
        let node = self.nodes.get(&node_id)?;
        if node.transform.opacity <= 0.02 || node.bounds.width <= 0.5 || node.bounds.height <= 0.5 {
            return None;
        }
        if (node.visual.clip != 0 || node.scroll_axis != 0) && !node.bounds.contains(pt) {
            return None;
        }
        for &child_id in node.children.iter().rev() {
            if let Some(hit) = self.hit_test_node(child_id, pt, required_mask) {
                return Some(hit);
            }
        }
        if (node.event_mask & required_mask) != 0 && node.bounds.contains(pt) {
            return Some(node_id);
        }
        None
    }

    /// Deepest-first scroll target lookup with browser-style scroll chaining: skips nested `verticalScroll`
    /// or `horizontalScroll` containers that either have no overflow, do not match the dominant drag axis,
    /// or are already pinned at the requested scroll boundary.
    pub fn hit_test_scroll(&self, pt: Point, delta_y: f32) -> Option<(u64, f32)> {
        self.hit_test_scroll_2d(pt, 0.0, delta_y)
            .map(|(id, max_s, _)| (id, max_s))
    }

    pub fn hit_test_scroll_2d(
        &self,
        pt: Point,
        delta_x: f32,
        delta_y: f32,
    ) -> Option<(u64, f32, f32)> {
        self.hit_test_scroll_node_2d(self.root_id, pt, delta_x, delta_y)
    }

    fn hit_test_scroll_node_2d(
        &self,
        node_id: u64,
        pt: Point,
        delta_x: f32,
        delta_y: f32,
    ) -> Option<(u64, f32, f32)> {
        let node = self.nodes.get(&node_id)?;
        if node.transform.opacity <= 0.02 || node.bounds.width <= 0.5 || node.bounds.height <= 0.5 {
            return None;
        }
        if (node.visual.clip != 0 || node.scroll_axis != 0) && !node.bounds.contains(pt) {
            return None;
        }
        for &child_id in node.children.iter().rev() {
            if let Some(hit) = self.hit_test_scroll_node_2d(child_id, pt, delta_x, delta_y) {
                return Some(hit);
            }
        }
        if (node.event_mask & event_mask::SCROLL) != 0 && node.bounds.contains(pt) {
            if node.scroll_axis == 2 && delta_x.abs() > 0.1 && delta_x.abs() >= delta_y.abs() {
                let max_scroll = (node.content_extent_px - node.bounds.width).max(0.0);
                if max_scroll <= 1.0 {
                    return None;
                }
                if delta_x > 0.0 && node.eff_scroll_px >= max_scroll - 0.5 {
                    return None;
                }
                if delta_x < 0.0 && node.eff_scroll_px <= 0.5 {
                    return None;
                }
                return Some((node_id, max_scroll, delta_x));
            }
            if node.scroll_axis == 1 && delta_y.abs() > 0.1 {
                let max_scroll = (node.content_extent_px - node.bounds.height).max(0.0);
                if max_scroll <= 1.0 {
                    return None;
                }
                if delta_y > 0.0 && node.eff_scroll_px >= max_scroll - 0.5 {
                    return None;
                }
                if delta_y < 0.0 && node.eff_scroll_px <= 0.5 {
                    return None;
                }
                return Some((node_id, max_scroll, delta_y));
            }
        }
        None
    }

    /// Returns `true` when this `ApplierSceneGraph` holds a custom `@Composable` application tree
    /// (rather than the canonical `StandardBenchmarkApp` tree which registers `RENDERER_BTN = 15`).
    pub fn is_custom_app_scene(&self) -> bool {
        self.nodes.len() > 2
            && !self.nodes.contains_key(&15)
            && self.nodes.values().any(|n| {
                n.node_id >= 100
                    && (n.visual.bg_rgba != 0
                        || n.visual.border_w > 0.0
                        || n.shader.shader_id != 0
                        || n.image.is_some()
                        || n.text.is_some())
            })
    }

    /// Converts the retained `ApplierSceneGraph` into a complete GPU `SdfPrimitiveInstance` stream
    /// (including fullscreen `ElectricJellyfish` background, all node containers/shaders/borders, and
    /// all `GlyphAtlas` typography quads) so any third-party `@Composable` app renders 100% on the
    /// hardware Vulkan GPU.
    pub fn build_gpu_instances(
        &self,
        viewport: Rect,
        theme: &ThemeDescriptor,
    ) -> (Vec<SdfPrimitiveInstance>, usize) {
        self.build_gpu_instances_with_power(viewport, theme, PowerMode::Performance)
    }

    pub fn build_gpu_instances_with_power(
        &self,
        viewport: Rect,
        theme: &ThemeDescriptor,
        power_mode: PowerMode,
    ) -> (Vec<SdfPrimitiveInstance>, usize) {
        let mut out = Vec::with_capacity(self.nodes.len() * 4 + 64);
        if !self.transparent_backdrop {
            let bg_col = theme.colors.background.to_array();
            let full_clip = [
                0.0,
                0.0,
                viewport.width.max(1.0),
                viewport.height.max(1.0),
            ];
            let bg_mat = if power_mode == PowerMode::PowerSaving {
                ShaderMaterialId::StandardSdf
            } else {
                ShaderMaterialId::ElectricJellyfish
            };
            out.push(SdfPrimitiveInstance {
                rect: full_clip,
                corner_radii: [0.0; 4],
                clip_rect: full_clip,
                fill_color_start: bg_col,
                fill_color_end: bg_col,
                border_color: [0.0; 4],
                shadow_color: [0.0; 4],
                params: [
                    0.0,
                    0.0,
                    2.0,
                    bg_mat as u32 as f32,
                ],
            });
        }

        let mut widget_nodes = 0_usize;
        self.emit_node_gpu_instances(
            self.root_id,
            Rect::new(0.0, 0.0, viewport.width.max(1.0), viewport.height.max(1.0)),
            1.0,
            0.0,
            0.0,
            theme,
            &mut out,
            &mut widget_nodes,
        );
        (out, widget_nodes)
    }

    /// Collects unrotated `IconAtlas` perch candidates from earlier sibling subtrees inside the
    /// same parent container (e.g. a single Home Screen page), without clipping against the root
    /// viewport edges so butterflies stay locked onto their page's icons even while the page
    /// slides, scales, or rotates in 3D Cube / 2D Wheel transitions.
    fn collect_sibling_perch_icons(&self, overlay_node_id: u64) -> Vec<SdfPrimitiveInstance> {
        let Some(overlay_node) = self.nodes.get(&overlay_node_id) else {
            return Vec::new();
        };
        let Some(parent_id) = overlay_node.parent_id else {
            return Vec::new();
        };
        let Some(parent) = self.nodes.get(&parent_id) else {
            return Vec::new();
        };
        let unbounded_clip = Rect::new(-1.0e6, -1.0e6, 2.0e6, 2.0e6);
        let mut icons = Vec::new();
        for &sib_id in &parent.children {
            if sib_id == overlay_node_id {
                break;
            }
            self.collect_perch_icons_in_subtree(sib_id, unbounded_clip, 1.0, &mut icons);
        }
        icons
    }

    fn collect_perch_icons_in_subtree(
        &self,
        node_id: u64,
        internal_clip: Rect,
        inherited_alpha: f32,
        out_icons: &mut Vec<SdfPrimitiveInstance>,
    ) {
        let Some(node) = self.nodes.get(&node_id) else {
            return;
        };
        let eff_alpha = (inherited_alpha * node.transform.opacity).clamp(0.0, 1.0);
        if eff_alpha <= 0.004 {
            return;
        }
        let b = node.bounds;
        if b.width <= 0.5 || b.height <= 0.5 {
            return;
        }
        let next_clip = if node.visual.clip != 0 || node.scroll_axis != 0 {
            let vis = internal_clip.intersect(&b);
            if vis.width <= 0.5 || vis.height <= 0.5 {
                return;
            }
            vis
        } else {
            internal_clip
        };

        if b.width >= 20.0 && b.height >= 20.0 && eff_alpha >= 0.5 {
            if let Some(uv_rect) = node
                .image_hash
                .and_then(|h| self.image_atlas.entries.get(&h).copied())
            {
                out_icons.push(SdfPrimitiveInstance {
                    rect: b.to_array(),
                    corner_radii: uv_rect,
                    clip_rect: next_clip.to_array(),
                    fill_color_start: [1.0, 1.0, 1.0, eff_alpha],
                    fill_color_end: [0.0; 4],
                    border_color: [0.0; 4],
                    shadow_color: [0.0; 4],
                    params: [0.0, 0.0, 4.0, ShaderMaterialId::IconAtlas as u32 as f32],
                });
            }
        }

        for &cid in &node.children {
            self.collect_perch_icons_in_subtree(cid, next_clip, eff_alpha, out_icons);
        }
    }

    fn collect_sibling_snow_shelves(
        &self,
        overlay_node_id: u64,
        flock_seed: u32,
        fallback_radius: f32,
        fallback_exp_p: f32,
    ) -> Vec<iguanodon_shaders::snowflakes::SnowIconShelf> {
        let Some(overlay_node) = self.nodes.get(&overlay_node_id) else {
            return Vec::new();
        };
        let Some(parent_id) = overlay_node.parent_id else {
            return Vec::new();
        };
        let Some(parent) = self.nodes.get(&parent_id) else {
            return Vec::new();
        };
        let unbounded_clip = Rect::new(-1.0e6, -1.0e6, 2.0e6, 2.0e6);
        let mut shelves = Vec::new();
        for &sib_id in &parent.children {
            if sib_id == overlay_node_id {
                break;
            }
            self.collect_snow_shelves_in_subtree(
                sib_id,
                flock_seed,
                unbounded_clip,
                1.0,
                fallback_radius,
                fallback_exp_p,
                &mut shelves,
            );
        }
        shelves
    }

    fn subtree_has_icon_atlas(&self, node_id: u64) -> bool {
        let Some(node) = self.nodes.get(&node_id) else {
            return false;
        };
        if node.image_hash.is_some() {
            return true;
        }
        node.children.iter().any(|&cid| self.subtree_has_icon_atlas(cid))
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_snow_shelves_in_subtree(
        &self,
        node_id: u64,
        flock_seed: u32,
        internal_clip: Rect,
        inherited_alpha: f32,
        fallback_radius: f32,
        fallback_exp_p: f32,
        out_shelves: &mut Vec<iguanodon_shaders::snowflakes::SnowIconShelf>,
    ) {
        if out_shelves.len() >= iguanodon_shaders::snowflakes::MAX_ICON_CAPS {
            return;
        }
        let Some(node) = self.nodes.get(&node_id) else {
            return;
        };
        let eff_alpha = (inherited_alpha * node.transform.opacity).clamp(0.0, 1.0);
        if eff_alpha <= 0.004 {
            return;
        }
        let b = node.bounds;
        if b.width <= 0.5 || b.height <= 0.5 {
            return;
        }
        let next_clip = if node.visual.clip != 0 || node.scroll_axis != 0 {
            let vis = internal_clip.intersect(&b);
            if vis.width <= 0.5 || vis.height <= 0.5 {
                return;
            }
            vis
        } else {
            internal_clip
        };

        if b.width >= 26.0 && b.height >= 26.0 && eff_alpha >= 0.5 {
            // 1. Direct app icon (`IconAtlas`)
            if node
                .image_hash
                .and_then(|h| self.image_atlas.entries.get(&h))
                .is_some()
            {
                let radius = if node.visual.corner_radius > 0.0 {
                    node.visual.corner_radius
                } else {
                    fallback_radius
                };
                let exp_p = if node.shader.shader_id == ShaderMaterialId::IconAtlas as u8
                    && node.shader.p1 >= 1.0
                {
                    node.shader.p1.clamp(1.0, 24.0)
                } else {
                    fallback_exp_p
                };
                let seed = (node_id as u32)
                    ^ ((b.x.round() as i32 as u32).wrapping_mul(31))
                    ^ ((b.y.round() as i32 as u32).wrapping_mul(17));
                out_shelves.push(iguanodon_shaders::snowflakes::SnowIconShelf {
                    flock_seed,
                    shelf_id: node_id,
                    rect: b.to_array(),
                    corner_radius: radius,
                    exponent_p: exp_p,
                    seed,
                });
                return;
            }

            // 2. Folder cover glass tile (square-ish container wrapping mini-icons):
            // pile snow on the outer folder top edge rather than inside its 2x2 preview grid!
            let aspect = b.width / b.height.max(1.0);
            let is_folder_tile = b.width <= 168.0
                && b.height <= 168.0
                && (0.55..=1.80).contains(&aspect)
                && (node.visual.bg_rgba != 0 || node.visual.border_w > 0.0)
                && !node.children.is_empty()
                && self.subtree_has_icon_atlas(node_id);
            if is_folder_tile {
                let radius = if node.visual.corner_radius > 0.0 {
                    node.visual.corner_radius
                } else {
                    fallback_radius
                };
                let exp_p = if node.shader.p2 >= 5.5 {
                    node.shader.p2.clamp(5.5, 24.0)
                } else {
                    fallback_exp_p
                };
                let seed = (node_id as u32) ^ 0x5F37_59DF;
                out_shelves.push(iguanodon_shaders::snowflakes::SnowIconShelf {
                    flock_seed,
                    shelf_id: node_id,
                    rect: b.to_array(),
                    corner_radius: radius,
                    exponent_p: exp_p,
                    seed,
                });
                return;
            }
        }

        for &cid in &node.children {
            self.collect_snow_shelves_in_subtree(
                cid,
                flock_seed,
                next_clip,
                eff_alpha,
                fallback_radius,
                fallback_exp_p,
                out_shelves,
            );
        }
    }

    fn emit_node_gpu_instances(
        &self,
        node_id: u64,
        parent_clip: Rect,
        inherited_alpha: f32,
        inherited_rot_y: f32,
        inherited_rot_z: f32,
        theme: &ThemeDescriptor,
        out: &mut Vec<SdfPrimitiveInstance>,
        widget_nodes: &mut usize,
    ) {
        let Some(node) = self.nodes.get(&node_id) else {
            return;
        };
        let eff_alpha = (inherited_alpha * node.transform.opacity).clamp(0.0, 1.0);
        if eff_alpha <= 0.004 {
            return;
        }
        let eff_rot_y = inherited_rot_y + node.transform.rot_y_rad;
        let eff_rot_z = inherited_rot_z + node.transform.rot_z_rad;
        if eff_rot_y.abs() >= 0.0005 && !iguanodon_shaders::is_cube_3d_front_facing(eff_rot_y) {
            return;
        }
        let b = node.bounds;
        if b.width <= 0.5 || b.height <= 0.5 {
            return;
        }
        let vis_check = parent_clip.intersect(&b);
        if vis_check.width <= 0.5 || vis_check.height <= 0.5 {
            return;
        }
        let node_clip = if node.visual.clip != 0 || node.scroll_axis != 0 {
            vis_check
        } else {
            parent_clip
        };

        let atlas_uv_opt = node
            .image_hash
            .and_then(|h| self.image_atlas.entries.get(&h).copied());

        let has_box = node_id != self.root_id
            && (node.visual.bg_rgba != 0
                || node.visual.border_w > 0.0
                || node.shader.shader_id != 0
                || node.image.is_some()
                || node.kind == 5
                || node.kind == 6
                || node.kind == 7);

        if has_box {
            *widget_nodes += 1;
            let is_pressed = self.pressed_node_id == Some(node_id);
            let mut fill_c = if node.visual.bg_rgba != 0 {
                Color::from_argb(node.visual.bg_rgba)
            } else if node.kind == 5 {
                theme.colors.primary.with_alpha(0.76)
            } else {
                theme.colors.surface_container.with_alpha(0.68)
            };
            fill_c.a = (fill_c.a * eff_alpha).clamp(0.0, 1.0);

            let is_focused_text_field = node.kind == 7 && self.focused_node_id == Some(node_id);
            let mut border_c = if node.visual.border_rgba != 0 {
                Color::from_argb(node.visual.border_rgba)
            } else if is_focused_text_field {
                theme.colors.primary
            } else if node.kind == 7 {
                theme.colors.outline.with_alpha(0.45)
            } else {
                theme.colors.outline
            };
            border_c.a = (border_c.a * eff_alpha).clamp(0.0, 1.0);

            let is_global_atmo_shader = (17..=28).contains(&node.shader.shader_id);
            let border_fx = if is_global_atmo_shader {
                BorderShaderEffect::None
            } else {
                match node.shader.p3.round() as i32 {
                    1 => BorderShaderEffect::FireBorder,
                    2 => BorderShaderEffect::GentleSmokeBorder,
                    3 => BorderShaderEffect::PulsingFieryBorder,
                    4 => BorderShaderEffect::PrismaticAuraBorder,
                    5 => BorderShaderEffect::CandlelightRimBorder,
                    6 => BorderShaderEffect::FrostCrystalBorder,
                    _ => BorderShaderEffect::None,
                }
            };
            if is_global_atmo_shader {
                if node.shader.shader_id == ShaderMaterialId::GlobalSnowflakes as u8
                    || node.shader.shader_id == ShaderMaterialId::GlobalSwallows as u8
                    || node.shader.shader_id == ShaderMaterialId::GlobalHearts as u8
                    || node.shader.shader_id == ShaderMaterialId::GlobalFrost as u8
                    || node.shader.shader_id == ShaderMaterialId::GlobalHerd as u8
                {
                    fill_c = Color::rgba(1.0, 1.0, 1.0, eff_alpha.clamp(0.0, 1.0));
                } else if node.shader.shader_id == ShaderMaterialId::GlobalFireflies as u8 {
                    let req_i = if node.shader.p0 > 0.01 {
                        node.shader.p0.clamp(0.15, 1.0)
                    } else {
                        0.90
                    };
                    if node.visual.bg_rgba != 0 {
                        let c = Color::from_argb(node.visual.bg_rgba);
                        fill_c = Color::rgba(c.r, c.g, c.b, (req_i * eff_alpha).clamp(0.0, 1.0));
                    } else {
                        fill_c = Color::rgba(0.78, 1.00, 0.24, (req_i * eff_alpha).clamp(0.0, 1.0));
                    }
                } else if node.shader.shader_id == ShaderMaterialId::GlobalRisingSmoke as u8 {
                    let req_i = if node.shader.p0 > 0.01 {
                        node.shader.p0.clamp(0.08, 1.0)
                    } else {
                        0.68
                    };
                    if node.visual.bg_rgba != 0 {
                        let c = Color::from_argb(node.visual.bg_rgba);
                        fill_c = Color::rgba(c.r, c.g, c.b, (req_i * eff_alpha).clamp(0.0, 1.0));
                    } else {
                        fill_c = Color::rgba(0.925, 0.949, 0.980, (req_i * eff_alpha).clamp(0.0, 1.0));
                    }
                } else if node.visual.bg_rgba == 0 {
                    let req_i = if node.shader.p0 > 0.01 { node.shader.p0 } else { 0.68 };
                    fill_c = Color::rgba(
                        1.0,
                        1.0,
                        1.0,
                        (req_i.clamp(0.05, 1.0) * eff_alpha).clamp(0.0, 1.0),
                    );
                }
            }
            let radius = if is_global_atmo_shader {
                0.0
            } else if node.visual.corner_radius > 0.0 {
                node.visual.corner_radius
            } else {
                theme.shapes.radius_sm
            };
            let is_tinted_jelly_backdrop =
                node.shader.shader_id == ShaderMaterialId::ElectricJellyfish as u8
                    && node.shader.p2 > 0.25;
            let bw = if is_global_atmo_shader || (is_tinted_jelly_backdrop && node.visual.border_w == 0.0) {
                0.0
            } else if node.visual.border_w > 0.0 {
                node.visual.border_w
            } else if is_focused_text_field {
                1.8
            } else if node.kind == 7 {
                1.0
            } else if node.visual.border_rgba != 0 {
                theme.shapes.border_width.max(1.2)
            } else {
                0.0
            };
            let box_rect = if is_pressed {
                StandardBenchmarkApp::apply_jello_wobble(b, self.press_jello_spring.value)
            } else {
                b.to_array()
            };

            if let Some(uv_rect) = atlas_uv_opt {
                // Render optional background pill/plate first if explicit non-zero bg_rgba was set
                if node.visual.bg_rgba != 0 && fill_c.a > 0.01 {
                    let plate_mat = if node.shader.shader_id != 0
                        && node.shader.shader_id != ShaderMaterialId::IconAtlas as u8
                    {
                        ShaderMaterialId::from_u32(node.shader.shader_id as u32)
                    } else {
                        ShaderMaterialId::StandardSdf
                    };
                    let plate_p = if node.shader.p2 >= 5.5 {
                        node.shader.p2.clamp(5.5, 24.0)
                    } else {
                        theme.shapes.shape_exponent_p
                    };
                    out.push(SdfPrimitiveInstance {
                        rect: box_rect,
                        corner_radii: [radius; 4],
                        clip_rect: node_clip.to_array(),
                        fill_color_start: fill_c.to_array(),
                        fill_color_end: fill_c.to_array(),
                        border_color: border_c.to_array(),
                        shadow_color: [0.0, 0.0, 0.0, 0.24 * eff_alpha],
                        params: [
                            bw,
                            4.0,
                            plate_p,
                            pack_material_border_and_rot(plate_mat, border_fx, eff_rot_y, eff_rot_z),
                        ],
                    });
                }
                let sheen = if node.shader.shader_id == ShaderMaterialId::IconAtlas as u8 {
                    node.shader.p0.clamp(0.0, 1.0)
                } else {
                    0.14
                };
                let icon_exponent = if node.shader.shader_id == ShaderMaterialId::IconAtlas as u8
                    && node.shader.p1 >= 1.0
                {
                    node.shader.p1.clamp(1.0, 24.0)
                } else {
                    theme.shapes.shape_exponent_p
                };
                let glow_int = if node.shader.shader_id == ShaderMaterialId::IconAtlas as u8
                    && node.shader.p2 > 0.01
                {
                    node.shader.p2.clamp(0.08, 1.15)
                } else {
                    0.75
                };
                let dist_int = if node.visual.bg_rgba == 0
                    && border_fx != BorderShaderEffect::None
                    && node.visual.border_rgba != 0
                {
                    let raw_a = ((node.visual.border_rgba as u32 >> 24) & 0xFF) as f32 / 255.0;
                    if raw_a > 0.01 {
                        raw_a.clamp(0.08, 1.15)
                    } else {
                        0.50
                    }
                } else {
                    0.50
                };
                let bw_gain = if border_fx == BorderShaderEffect::FrostCrystalBorder {
                    (glow_int * 1.65).clamp(0.16, 1.65)
                } else {
                    glow_int
                };
                let icon_bw = if node.visual.bg_rgba == 0 {
                    if border_fx != BorderShaderEffect::None {
                        (if bw > 0.0 { bw } else { 1.15 }) * (0.48 + 0.56 * bw_gain)
                    } else if bw > 0.0 {
                        bw
                    } else {
                        0.0
                    }
                } else {
                    0.0
                };
                out.push(SdfPrimitiveInstance {
                    rect: box_rect,
                    corner_radii: uv_rect,
                    clip_rect: node_clip.to_array(),
                    fill_color_start: [1.0, 1.0, 1.0, eff_alpha],
                    fill_color_end: [radius, sheen, glow_int, dist_int],
                    border_color: if node.visual.bg_rgba == 0 {
                        border_c.to_array()
                    } else {
                        [0.0; 4]
                    },
                    shadow_color: if node.visual.bg_rgba == 0 {
                        [0.0, 0.0, 0.0, 0.26 * eff_alpha]
                    } else {
                        [0.0; 4]
                    },
                    params: [
                        icon_bw,
                        if node.visual.bg_rgba == 0 { 4.5 } else { 0.0 },
                        icon_exponent,
                        pack_material_border_and_rot(
                            ShaderMaterialId::IconAtlas,
                            if node.visual.bg_rgba == 0 {
                                border_fx
                            } else {
                                BorderShaderEffect::None
                            },
                            eff_rot_y,
                            eff_rot_z,
                        ),
                    ],
                });
            } else {
                let mat = if node.shader.shader_id == 0
                    || node.shader.shader_id == ShaderMaterialId::IconAtlas as u8
                {
                    ShaderMaterialId::StandardSdf
                } else {
                    ShaderMaterialId::from_u32(node.shader.shader_id as u32)
                };
                let shadow_blur = if is_global_atmo_shader {
                    0.0
                } else if border_fx != BorderShaderEffect::None {
                    6.0
                } else {
                    3.0
                };
                let shape_p = if is_global_atmo_shader {
                    theme.shapes.shape_exponent_p
                } else if node.shader.p2 >= 5.5 {
                    node.shader.p2.clamp(5.5, 24.0)
                } else if node.shader.p2 >= 1.0 && node.shader.shader_id == 0 {
                    node.shader.p2.clamp(1.0, 24.0)
                } else {
                    theme.shapes.shape_exponent_p
                };
                let inst_end_c = if mat == ShaderMaterialId::TranslucentJellyfish {
                    [
                        border_c.r,
                        border_c.g,
                        border_c.b,
                        if node.shader.p1 > 0.5 { 1.0 } else { 0.0 },
                    ]
                } else if (17..=20).contains(&node.shader.shader_id)
                    || (22..=28).contains(&node.shader.shader_id)
                {
                    let size_scale = if node.shader.p3 > 0.05 {
                        node.shader.p3.clamp(0.35, 2.20)
                    } else {
                        1.0
                    };
                    let tag = if (mat == ShaderMaterialId::GlobalFireflies
                        || mat == ShaderMaterialId::GlobalRisingSmoke)
                        && node.visual.bg_rgba != 0
                        && Color::from_argb(node.visual.bg_rgba).a < 0.75
                    {
                        3.0
                    } else {
                        2.0
                    };
                    [
                        node.shader.p1.clamp(0.0, 1.0),
                        node.shader.p2.clamp(0.0, 1.0),
                        size_scale,
                        tag,
                    ]
                } else {
                    fill_c.to_array()
                };
                // CPU-simulated global overlays (Monarchs, Fireflies, Snowflakes icon caps, Swallows):
                // upload zero-area pose/cap records immediately before the overlay instance.
                let mut atmo_shadow_c = [0.0_f32; 4];
                let mut atmo_border_c = [0.0_f32; 4];
                let mut skip_paused_atmo = false;
                if matches!(
                    mat,
                    ShaderMaterialId::GlobalRaindrops
                        | ShaderMaterialId::GlobalFog
                        | ShaderMaterialId::GlobalRisingSmoke
                        | ShaderMaterialId::GlobalCandlelight
                ) {
                    let clock_rate = Self::extract_atmo_clock_rate_from_node(node);
                    if mat == ShaderMaterialId::GlobalRisingSmoke {
                        if let Some((_, sec_rgb, blackness, _)) =
                            Self::extract_smoke_style_from_node(node)
                        {
                            atmo_border_c = [sec_rgb[0], sec_rgb[1], sec_rgb[2], 1.0 + blackness];
                        }
                    }
                    if let Some((seed, p_flag)) = unpack_monarch_flock_meta(node.visual.border_rgba)
                    {
                        if p_flag {
                            skip_paused_atmo = true;
                        } else {
                            let sim_time =
                                self.monarch_flock_clocks.get(&seed).copied().unwrap_or(0.0);
                            atmo_shadow_c = [
                                sim_time,
                                iguanodon_shaders::ATMO_PAGE_MAGIC,
                                seed as f32,
                                clock_rate,
                            ];
                        }
                    } else {
                        atmo_shadow_c = [0.0, 0.0, 0.0, clock_rate];
                    }
                } else if mat == ShaderMaterialId::GlobalMonarchButterflies {
                    let mon_params = iguanodon_shaders::monarch::MonarchParams {
                        intensity: fill_c.a,
                        density: inst_end_c[0],
                        variation: inst_end_c[1],
                        size_scale: inst_end_c[2],
                    };
                    let (flock_seed, paused, sim_time) =
                        if let Some((seed, p_flag)) = unpack_monarch_flock_meta(node.visual.border_rgba) {
                            (
                                seed,
                                p_flag,
                                self.monarch_flock_clocks.get(&seed).copied().unwrap_or(0.0),
                            )
                        } else {
                            (0, false, self.shader_time_sec)
                        };
                    if paused {
                        skip_paused_atmo = true;
                    } else {
                        let sibling_icons = self.collect_sibling_perch_icons(node_id);
                        let perches = if node.parent_id.is_some() && !sibling_icons.is_empty() {
                            iguanodon_shaders::monarch::select_perches_seeded(
                                &sibling_icons,
                                box_rect,
                                mon_params.density,
                                sim_time,
                                flock_seed,
                            )
                        } else if unpack_monarch_flock_meta(node.visual.border_rgba).is_some() {
                            [None; iguanodon_shaders::monarch::MAX_SLOTS]
                        } else {
                            iguanodon_shaders::monarch::select_perches_seeded(
                                out,
                                box_rect,
                                mon_params.density,
                                sim_time,
                                flock_seed,
                            )
                        };
                        let records = iguanodon_shaders::monarch::pose_instances_seeded(
                            box_rect,
                            sim_time,
                            mon_params,
                            &perches,
                            flock_seed,
                        );
                        atmo_shadow_c = [
                            records.len() as f32,
                            iguanodon_shaders::monarch::POSE_MAGIC,
                            sim_time,
                            flock_seed as f32,
                        ];
                        out.extend(records);
                    }
                } else if mat == ShaderMaterialId::GlobalFireflies {
                    let rainbow = inst_end_c[3] > 2.5;
                    let ff_size_scale = if node.visual.corner_radius > 0.05 {
                        node.visual.corner_radius.clamp(0.45, 2.00)
                    } else {
                        1.0
                    };
                    let sec_rgb = if node.visual.border_rgba != 0
                        && unpack_monarch_flock_meta(node.visual.border_rgba).is_none()
                    {
                        let sc = Color::from_argb(node.visual.border_rgba);
                        [sc.r, sc.g, sc.b]
                    } else if node.visual.border_w >= 1.0 {
                        let rgb24 = (node.visual.border_w - 1.0).round().max(0.0) as u32;
                        [
                            ((rgb24 >> 16) & 0xFF) as f32 / 255.0,
                            ((rgb24 >> 8) & 0xFF) as f32 / 255.0,
                            (rgb24 & 0xFF) as f32 / 255.0,
                        ]
                    } else {
                        [
                            (fill_c.r * 0.55).clamp(0.0, 1.0),
                            (fill_c.g * 0.90).clamp(0.0, 1.0),
                            (fill_c.b * 0.65).clamp(0.0, 1.0),
                        ]
                    };
                    let (flock_seed, paused, sim_time) =
                        if let Some((seed, p_flag)) = unpack_monarch_flock_meta(node.visual.border_rgba) {
                            (
                                seed,
                                p_flag,
                                self.monarch_flock_clocks
                                    .get(&seed)
                                    .copied()
                                    .unwrap_or(0.0),
                            )
                        } else {
                            (0, false, self.shader_time_sec)
                        };
                    if paused {
                        skip_paused_atmo = true;
                    } else {
                        let ff_params = iguanodon_shaders::fireflies::FireflyParams {
                            intensity: fill_c.a.clamp(0.0, 1.0),
                            density: inst_end_c[0].clamp(0.05, 1.0),
                            glow_duration: inst_end_c[1].clamp(0.0, 1.0),
                            speed_scale: inst_end_c[2].clamp(0.40, 2.00),
                            size_scale: ff_size_scale,
                            primary_rgb: [fill_c.r, fill_c.g, fill_c.b],
                            secondary_rgb: sec_rgb,
                            rainbow_cycle: rainbow,
                        };
                        iguanodon_shaders::fireflies::emit_firefly_quads_seeded(
                            box_rect,
                            node_clip.to_array(),
                            sim_time,
                            ff_params,
                            flock_seed,
                            eff_rot_y,
                            eff_rot_z,
                            out,
                        );
                    }
                } else if mat == ShaderMaterialId::GlobalSnowflakes {
                    let (flock_seed, paused, render_mode) =
                        unpack_snow_overlay_meta(node.visual.border_rgba)
                            .unwrap_or((0, false, iguanodon_shaders::snowflakes::RENDER_MODE_FULL));
                    if !paused {
                        let wind = inst_end_c[1].clamp(0.0, 1.0);
                        let size_scale = inst_end_c[2].clamp(0.50, 1.70);
                        if render_mode != iguanodon_shaders::snowflakes::RENDER_MODE_FALLING_ONLY {
                            let shelves = self.collect_sibling_snow_shelves(
                                node_id,
                                flock_seed,
                                theme.shapes.radius_sm,
                                theme.shapes.shape_exponent_p,
                            );
                            self.snow_sim.emit_icon_cap_quads(
                                &shelves,
                                node_clip.to_array(),
                                eff_alpha,
                                eff_rot_y,
                                eff_rot_z,
                                out,
                            );
                        }
                        if render_mode != iguanodon_shaders::snowflakes::RENDER_MODE_CAPS_ONLY {
                            self.snow_sim.emit_falling_flake_quads_for_seed(
                                flock_seed,
                                box_rect,
                                node_clip.to_array(),
                                size_scale,
                                wind,
                                eff_alpha,
                                eff_rot_y,
                                eff_rot_z,
                                out,
                            );
                        }
                    }
                } else if mat == ShaderMaterialId::GlobalSwallows {
                    let spd = if node.shader.p0 > 0.01 {
                        node.shader.p0.clamp(0.15, 1.0)
                    } else {
                        0.45
                    };
                    let sw_params = iguanodon_shaders::swallows::SwallowParams {
                        speed: spd,
                        flock_density: inst_end_c[0].clamp(0.10, 1.0),
                        frequency: inst_end_c[1].clamp(0.0, 1.0),
                        bird_count_scale: inst_end_c[2].clamp(0.50, 1.70),
                    };
                    if let Some((page_idx, _)) = unpack_swallow_page_meta(node.visual.border_rgba) {
                        if let Some(ep) = iguanodon_shaders::swallows::current_swallow_episode(
                            self.shader_time_sec,
                            &sw_params,
                        ) {
                            let anchor_page = match self.swallow_episode_anchor {
                                Some((anchored_ep, anchored_page)) if anchored_ep == ep => {
                                    anchored_page
                                }
                                _ => self
                                    .find_mounted_swallows_context()
                                    .map(|(_, p)| p)
                                    .unwrap_or(page_idx),
                            };
                            iguanodon_shaders::swallows::emit_swallow_quads_for_page(
                                box_rect,
                                node_clip.to_array(),
                                self.shader_time_sec,
                                sw_params,
                                0,
                                page_idx - anchor_page,
                                fill_c.a.clamp(0.0, 1.0),
                                eff_rot_y,
                                eff_rot_z,
                                out,
                            );
                        }
                    } else {
                        iguanodon_shaders::swallows::emit_swallow_quads_seeded(
                            box_rect,
                            node_clip.to_array(),
                            self.shader_time_sec,
                            sw_params,
                            0,
                            fill_c.a.clamp(0.0, 1.0),
                            eff_rot_y,
                            eff_rot_z,
                            out,
                        );
                    }
                } else if mat == ShaderMaterialId::GlobalHearts {
                    let (flock_seed, paused, depth_layer) =
                        unpack_heart_overlay_meta(node.visual.border_rgba).unwrap_or((
                            0,
                            false,
                            iguanodon_shaders::hearts::HEART_LAYER_ALL,
                        ));
                    if paused || depth_layer == iguanodon_shaders::hearts::HEART_LAYER_SHELVES_ONLY
                    {
                        skip_paused_atmo = true;
                    } else {
                        let (pri_rgb, sec_rgb, rainbow) =
                            Self::extract_heart_colors_from_node(node);
                        let icon_bump_chance = if node.visual.corner_radius >= 0.99 {
                            (node.visual.corner_radius - 1.0).clamp(0.0, 1.0)
                        } else {
                            iguanodon_shaders::hearts::DEFAULT_ICON_BUMP_CHANCE
                        };
                        let heart_params = iguanodon_shaders::hearts::HeartParams {
                            speed: if node.shader.p0 > 0.01 {
                                node.shader.p0.clamp(0.15, 1.0)
                            } else {
                                0.50
                            },
                            density: inst_end_c[0].clamp(0.10, 1.0),
                            wind: inst_end_c[1].clamp(0.0, 1.0),
                            size_scale: inst_end_c[2].clamp(0.50, 1.70),
                            icon_bump_chance,
                            primary_rgb: pri_rgb,
                            secondary_rgb: sec_rgb,
                            rainbow_cycle: rainbow,
                        };
                        self.heart_sim.emit_heart_quads_for_seed_layer(
                            flock_seed,
                            box_rect,
                            node_clip.to_array(),
                            &heart_params,
                            eff_alpha,
                            eff_rot_y,
                            eff_rot_z,
                            depth_layer,
                            out,
                        );
                    }
                } else if mat == ShaderMaterialId::GlobalFrost {
                    let (flock_seed, paused) =
                        unpack_monarch_flock_meta(node.visual.border_rgba).unwrap_or((0, false));
                    if paused {
                        skip_paused_atmo = true;
                    } else {
                        let frost_params = Self::extract_frost_params_from_node(node);
                        self.frost_sim.emit_frost_quads_for_seed(
                            flock_seed,
                            box_rect,
                            node_clip.to_array(),
                            &frost_params,
                            eff_alpha,
                            eff_rot_y,
                            eff_rot_z,
                            out,
                        );
                    }
                } else if mat == ShaderMaterialId::GlobalHerd {
                    let (flock_seed, paused, _) =
                        unpack_herd_overlay_meta(node.visual.border_rgba).unwrap_or((0, false, 0));
                    if paused {
                        skip_paused_atmo = true;
                    } else {
                        let herd_params = Self::extract_herd_params_from_node(node);
                        self.herd_sim.emit_herd_quads_for_seed(
                            flock_seed,
                            box_rect,
                            node_clip.to_array(),
                            &herd_params,
                            eff_alpha,
                            eff_rot_y,
                            eff_rot_z,
                            out,
                        );
                    }
                }
                let inst_border_c = if is_global_atmo_shader {
                    atmo_border_c
                } else if mat == ShaderMaterialId::ElectricJellyfish && node.shader.p2 > 0.25 {
                    [
                        border_c.r,
                        border_c.g,
                        border_c.b,
                        if node.shader.p2 > 0.75 { 2.0 } else { 1.5 },
                    ]
                } else {
                    border_c.to_array()
                };
                let unpack_dist_bright = |val: f32| -> Option<(f32, Option<f32>)> {
                    if val <= -10.0 {
                        let raw = (-val - 10.0).round() as i32;
                        let d = ((raw / 2000) as f32 * 0.001).clamp(0.05, 1.15);
                        let b = ((raw % 2000) as f32 * 0.001).clamp(0.05, 1.05);
                        Some((d, Some(b)))
                    } else if val <= -1.0 {
                        Some(((-val - 1.0).clamp(0.08, 1.15), None))
                    } else {
                        None
                    }
                };
                let raw_dist_bright = if !is_global_atmo_shader {
                    if node.shader.p1 <= -1.0 {
                        unpack_dist_bright(node.shader.p1)
                    } else if border_fx != BorderShaderEffect::None && node.shader.p0 <= -1.0 {
                        unpack_dist_bright(node.shader.p0)
                    } else {
                        None
                    }
                } else {
                    None
                };
                let non_atlas_radii = match raw_dist_bright {
                    Some((d, Some(b))) => [radius, radius, -b, -d],
                    Some((d, None)) => [radius, radius, radius, -d],
                    None => [radius; 4],
                };
                let emits_own_quads = matches!(
                    mat,
                    ShaderMaterialId::GlobalFireflies
                        | ShaderMaterialId::GlobalSnowflakes
                        | ShaderMaterialId::GlobalSwallows
                        | ShaderMaterialId::GlobalHearts
                        | ShaderMaterialId::GlobalFrost
                        | ShaderMaterialId::GlobalHerd
                );
                if !emits_own_quads && !skip_paused_atmo {
                    out.push(SdfPrimitiveInstance {
                        rect: box_rect,
                        corner_radii: non_atlas_radii,
                        clip_rect: node_clip.to_array(),
                        fill_color_start: fill_c.to_array(),
                        fill_color_end: inst_end_c,
                        border_color: inst_border_c,
                        shadow_color: if is_global_atmo_shader {
                            atmo_shadow_c
                        } else {
                            [0.0, 0.0, 0.0, 0.28 * eff_alpha]
                        },
                        params: [
                            bw,
                            shadow_blur,
                            shape_p,
                            pack_material_border_and_rot(mat, border_fx, eff_rot_y, eff_rot_z),
                        ],
                    });
                }
            }
            if let Some(&smoke_age) = self.smoking_nodes.get(&node_id) {
                let u = (smoke_age / 0.75).clamp(0.0, 1.0);
                let smoke_a = (u * (1.0 - u) * 4.0) * 0.20;
                if smoke_a > 0.005 {
                    out.push(SdfPrimitiveInstance {
                        rect: box_rect,
                        corner_radii: [radius; 4],
                        clip_rect: node_clip.to_array(),
                        fill_color_start: [0.84, 0.90, 0.98, smoke_a],
                        fill_color_end: [0.84, 0.90, 0.98, smoke_a],
                        border_color: [0.0; 4],
                        shadow_color: [0.0; 4],
                        params: [
                            0.0,
                            0.0,
                            theme.shapes.shape_exponent_p,
                            pack_material_border_and_rot(
                                ShaderMaterialId::GentleSmoke,
                                BorderShaderEffect::None,
                                eff_rot_y,
                                eff_rot_z,
                            ),
                        ],
                    });
                }
            }
        }

        if let Some(txt) = &node.text {
            if !txt.text.is_empty() {
                let mut col = if txt.color_rgba != 0 {
                    Color::from_argb(txt.color_rgba)
                } else if node.kind == 5 {
                    theme.colors.on_primary
                } else {
                    theme.colors.on_surface
                };
                col.a = (col.a * eff_alpha).clamp(0.0, 1.0);
                let is_headline = txt.font_size_sp >= 18.0;
                let text_w = measure_text_sized_px(&txt.text, is_headline);
                let tx = match node.layout.align {
                    1 | 4 | 7 => (b.x + (b.width - text_w) * 0.5).max(b.x + 3.0),
                    2 | 5 | 8 => (b.x + b.width - node.layout.pad_r - text_w).max(b.x + 3.0),
                    _ => {
                        if node.kind == 5 {
                            (b.x + (b.width - text_w) * 0.5).max(b.x + 4.0)
                        } else if has_box {
                            b.x + node.layout.pad_l.max(8.0)
                        } else {
                            b.x + node.layout.pad_l
                        }
                    }
                };
                let ty = b.y + ((b.height - if is_headline { 23.0 } else { 18.0 }) * 0.5).max(-3.0);
                let text_clip = if has_box {
                    node_clip.intersect(&Rect::new(b.x - 1.0, b.y - 2.0, b.width + 4.0, b.height + 4.0))
                } else {
                    node_clip.intersect(&Rect::new(
                        b.x - 1.0,
                        b.y - 4.0,
                        b.width + 13.0,
                        b.height + 12.0,
                    ))
                };
                push_gpu_text_glyphs_rot_yz(
                    out,
                    Point::new(tx, ty),
                    &txt.text,
                    col,
                    text_clip,
                    is_headline,
                    eff_rot_y,
                    eff_rot_z,
                );
            }
        }

        for &child_id in &node.children {
            self.emit_node_gpu_instances(
                child_id,
                node_clip,
                eff_alpha,
                eff_rot_y,
                eff_rot_z,
                theme,
                out,
                widget_nodes,
            );
        }

        // Render sleek crimson scrollbar indicator when vertically overflowing
        if node.scroll_axis == 1 && node.content_extent_px > b.height + 2.0 {
            let max_scroll = (node.content_extent_px - b.height).max(1.0);
            let track_h = (b.height - 8.0).max(16.0);
            let track_x = b.x + b.width - 7.0;
            let track_y = b.y + 4.0;
            let thumb_h = ((b.height / node.content_extent_px) * track_h).clamp(24.0, track_h);
            let thumb_y = track_y + (node.eff_scroll_px / max_scroll).clamp(0.0, 1.0) * (track_h - thumb_h);
            out.push(SdfPrimitiveInstance {
                rect: [track_x, track_y, 5.0, track_h],
                corner_radii: [2.5; 4],
                clip_rect: node_clip.to_array(),
                fill_color_start: [0.16, 0.06, 0.10, 0.55],
                fill_color_end: [0.16, 0.06, 0.10, 0.55],
                border_color: [0.0; 4],
                shadow_color: [0.0; 4],
                params: [0.0, 0.0, 2.0, ShaderMaterialId::StandardSdf as u32 as f32],
            });
            out.push(SdfPrimitiveInstance {
                rect: [track_x, thumb_y, 5.0, thumb_h],
                corner_radii: [2.5; 4],
                clip_rect: node_clip.to_array(),
                fill_color_start: [0.90, 0.22, 0.34, 0.88],
                fill_color_end: [0.90, 0.22, 0.34, 0.88],
                border_color: [0.0; 4],
                shadow_color: [0.0; 4],
                params: [0.0, 0.0, 2.0, ShaderMaterialId::StandardSdf as u32 as f32],
            });
        }
    }

    /// Renders `ApplierImagePayload` (`Image` / `SET_IMAGE_BYTES`) textures and `ApplierTextPayload`
    /// (`Text` / `Button` / `TextField`) typography onto `fb_rgba` when running on platforms without
    /// a hardware Vulkan swapchain (WebAssembly, macOS, Windows, or headless CPU rendering).
    pub fn render_cpu_images_and_text(
        &self,
        fb_w: u32,
        fb_h: u32,
        theme: &ThemeDescriptor,
        fb_rgba: &mut [u8],
    ) {
        if fb_w < 64 || fb_h < 40 {
            return;
        }
        let full_clip = Rect::new(0.0, 0.0, fb_w as f32, fb_h as f32);
        self.render_node_cpu_images_and_text(self.root_id, full_clip, theme, fb_w, fb_h, fb_rgba);
    }

    fn render_node_cpu_images_and_text(
        &self,
        node_id: u64,
        parent_clip: Rect,
        theme: &ThemeDescriptor,
        fb_w: u32,
        fb_h: u32,
        fb_rgba: &mut [u8],
    ) {
        let Some(node) = self.nodes.get(&node_id) else {
            return;
        };
        let b = node.bounds;
        if b.width <= 0.5 || b.height <= 0.5 {
            return;
        }
        let vis_check = parent_clip.intersect(&b);
        if vis_check.width <= 0.5 || vis_check.height <= 0.5 {
            return;
        }
        let node_clip = if node.visual.clip != 0 || node.scroll_axis != 0 {
            vis_check
        } else {
            parent_clip
        };

        let has_box = node_id != self.root_id
            && (node.visual.bg_rgba != 0
                || node.visual.border_w > 0.0
                || node.shader.shader_id != 0
                || node.image.is_some()
                || node.kind == 5
                || node.kind == 6
                || node.kind == 7);

        if let Some(img) = &node.image {
            if img.width > 0
                && img.height > 0
                && img.rgba_bytes.len() >= (img.width as usize * img.height as usize * 4)
            {
                let inset = node.visual.border_w.max(1.0);
                let dst_x0 = (b.x + inset).max(node_clip.x).max(0.0).ceil() as u32;
                let dst_y0 = (b.y + inset).max(node_clip.y).max(0.0).ceil() as u32;
                let dst_x1 = (b.x + b.width - inset)
                    .min(node_clip.x + node_clip.width)
                    .min(fb_w as f32)
                    .floor()
                    .max(0.0) as u32;
                let dst_y1 = (b.y + b.height - inset)
                    .min(node_clip.y + node_clip.height)
                    .min(fb_h as f32)
                    .floor()
                    .max(0.0) as u32;

                let inner_w = (b.width - inset * 2.0).max(1.0);
                let inner_h = (b.height - inset * 2.0).max(1.0);
                let radius = (node.visual.corner_radius - inset).max(0.0);
                let r_sq = radius * radius;

                if dst_x0 < dst_x1 && dst_y0 < dst_y1 {
                    let span_w = (dst_x1 - dst_x0) as usize;
                    let mut sx_lut = Vec::with_capacity(span_w);
                    for px in dst_x0..dst_x1 {
                        let fx = px as f32 + 0.5 - (b.x + inset);
                        let sx = (((fx / inner_w) * img.width as f32).floor() as u32)
                            .min(img.width - 1) as usize
                            * 4;
                        sx_lut.push(sx);
                    }
                    for py in dst_y0..dst_y1 {
                        let fy = py as f32 + 0.5 - (b.y + inset);
                        let sy = (((fy / inner_h) * img.height as f32).floor() as u32)
                            .min(img.height - 1);
                        let src_row = (sy * img.width) as usize * 4;
                        let dst_row = (py * fb_w) as usize * 4;

                        let dy_corner = if radius > 0.5 {
                            if fy < radius {
                                radius - fy
                            } else if fy > inner_h - radius {
                                fy - (inner_h - radius)
                            } else {
                                0.0
                            }
                        } else {
                            0.0
                        };

                        for (i, px) in (dst_x0..dst_x1).enumerate() {
                            if dy_corner > 0.0 {
                                let fx = px as f32 + 0.5 - (b.x + inset);
                                let dx_corner = if fx < radius {
                                    radius - fx
                                } else if fx > inner_w - radius {
                                    fx - (inner_w - radius)
                                } else {
                                    0.0
                                };
                                if dx_corner > 0.0
                                    && dx_corner * dx_corner + dy_corner * dy_corner > r_sq
                                {
                                    continue;
                                }
                            }

                            let s_idx = src_row + sx_lut[i];
                            let d_idx = dst_row + px as usize * 4;
                            let sa = img.rgba_bytes[s_idx + 3] as u32;
                            if sa == 255 {
                                fb_rgba[d_idx] = img.rgba_bytes[s_idx];
                                fb_rgba[d_idx + 1] = img.rgba_bytes[s_idx + 1];
                                fb_rgba[d_idx + 2] = img.rgba_bytes[s_idx + 2];
                                fb_rgba[d_idx + 3] = 255;
                            } else if sa > 0 {
                                let inv = 255 - sa;
                                fb_rgba[d_idx] = ((fb_rgba[d_idx] as u32 * inv
                                    + img.rgba_bytes[s_idx] as u32 * sa)
                                    / 255) as u8;
                                fb_rgba[d_idx + 1] = ((fb_rgba[d_idx + 1] as u32 * inv
                                    + img.rgba_bytes[s_idx + 1] as u32 * sa)
                                    / 255) as u8;
                                fb_rgba[d_idx + 2] = ((fb_rgba[d_idx + 2] as u32 * inv
                                    + img.rgba_bytes[s_idx + 2] as u32 * sa)
                                    / 255) as u8;
                                fb_rgba[d_idx + 3] = 255;
                            }
                        }
                    }
                }
            }
        }

        if let Some(txt) = &node.text {
            if !txt.text.is_empty() {
                let col = if txt.color_rgba != 0 {
                    Color::from_argb(txt.color_rgba)
                } else if node.kind == 5 {
                    theme.colors.on_primary
                } else {
                    theme.colors.on_surface
                };
                let is_headline = txt.font_size_sp >= 18.0;
                let text_w = measure_text_sized_px(&txt.text, is_headline);
                let tx = match node.layout.align {
                    1 | 4 | 7 => (b.x + (b.width - text_w) * 0.5).max(b.x + 3.0),
                    2 | 5 | 8 => (b.x + b.width - node.layout.pad_r - text_w).max(b.x + 3.0),
                    _ => {
                        if node.kind == 5 {
                            (b.x + (b.width - text_w) * 0.5).max(b.x + 4.0)
                        } else if has_box {
                            b.x + node.layout.pad_l.max(8.0)
                        } else {
                            b.x + node.layout.pad_l
                        }
                    }
                };
                let ty = b.y + ((b.height - if is_headline { 23.0 } else { 18.0 }) * 0.5).max(-3.0);
                let text_clip = if has_box {
                    node_clip.intersect(&Rect::new(b.x - 1.0, b.y - 2.0, b.width + 4.0, b.height + 4.0))
                } else {
                    node_clip.intersect(&Rect::new(
                        b.x - 1.0,
                        b.y - 4.0,
                        b.width + 13.0,
                        b.height + 12.0,
                    ))
                };
                draw_text_sized_rgba(
                    fb_rgba,
                    fb_w,
                    fb_h,
                    Point::new(tx, ty),
                    &txt.text,
                    col,
                    text_clip,
                    is_headline,
                );
            }
        }

        for &child_id in &node.children {
            self.render_node_cpu_images_and_text(child_id, node_clip, theme, fb_w, fb_h, fb_rgba);
        }
    }
}

/// Deterministic Headless UI Test Harness (`IguanodonTestHarness`) for driving synthetic
/// user interactions (clicks, right-clicks, drag-and-drop, text typing, scrolling, animations)
/// against `StandardBenchmarkApp` and the retained `ApplierSceneGraph` in unit and integration tests.
pub struct IguanodonTestHarness {
    pub app: StandardBenchmarkApp,
    pub vk: VulkanRenderer,
    pub framebuffer_rgba: Vec<u8>,
    pub active_scroll_drag: Option<(NodeId, f32, bool)>,
    pub active_slider_drag: bool,
    pub applier_scene: ApplierSceneGraph,
    pub pending_reverse_events: Vec<ReverseUiEvent>,
    pub gpu_instance_tex_floats: Vec<f32>,
    pub gpu_instance_tex_rows: u32,
    pub gpu_noise_rgba_cache: Vec<u8>,
    pub gpu_icon_atlas_generation: u32,
}

impl Default for IguanodonTestHarness {
    fn default() -> Self {
        Self::new(1280.0, 800.0)
    }
}

impl IguanodonTestHarness {
    pub fn new(width: f32, height: f32) -> Self {
        let mut applier_scene = ApplierSceneGraph::new();
        applier_scene.recompute_layout(width, height);
        Self {
            app: StandardBenchmarkApp::new(width, height),
            vk: VulkanRenderer::new(),
            framebuffer_rgba: Vec::new(),
            active_scroll_drag: None,
            active_slider_drag: false,
            applier_scene,
            pending_reverse_events: Vec::with_capacity(32),
            gpu_instance_tex_floats: Vec::new(),
            gpu_instance_tex_rows: 0,
            gpu_noise_rgba_cache: Vec::new(),
            gpu_icon_atlas_generation: 0,
        }
    }

    pub fn prepare_gpu_frame(&mut self, dt: f32, logical_width: u32, logical_height: u32) -> u32 {
        let lw = logical_width.max(64) as f32;
        let lh = logical_height.max(40) as f32;
        self.resize(lw, lh);
        self.app.rebuild_layout();
        self.applier_scene.recompute_layout(lw, lh);
        self.app.step_animations(dt);
        self.applier_scene.shader_time_sec = self.app.time_sec;
        self.applier_scene.step_animations(dt);

        let instances = if self.applier_scene.is_custom_app_scene() {
            self.applier_scene.ensure_all_node_images_packed();
            self.applier_scene
                .build_gpu_instances_with_power(
                    self.app.viewport,
                    &self.app.current_theme,
                    self.app.power_mode,
                )
                .0
        } else {
            self.app.build_complete_gpu_instances().0
        };

        if self.applier_scene.image_atlas.dirty {
            self.gpu_icon_atlas_generation = self.gpu_icon_atlas_generation.wrapping_add(1).max(1);
            self.applier_scene.image_atlas.dirty = false;
            self.applier_scene.image_atlas.full_reupload_needed = false;
            self.applier_scene.image_atlas.dirty_rects.clear();
        }

        let count = instances.len().min(16_384);
        let rows = count.div_ceil(16).max(1);
        let total_floats = rows * 16 * 32;
        self.gpu_instance_tex_floats.clear();
        self.gpu_instance_tex_floats.resize(total_floats, 0.0);
        for (i, inst) in instances.iter().take(count).enumerate() {
            let b = i * 32;
            let dst = &mut self.gpu_instance_tex_floats[b..b + 32];
            dst[0..4].copy_from_slice(&inst.rect);
            dst[4..8].copy_from_slice(&inst.corner_radii);
            dst[8..12].copy_from_slice(&inst.clip_rect);
            dst[12..16].copy_from_slice(&inst.fill_color_start);
            dst[16..20].copy_from_slice(&inst.fill_color_end);
            dst[20..24].copy_from_slice(&inst.border_color);
            dst[24..28].copy_from_slice(&inst.shadow_color);
            dst[28..32].copy_from_slice(&inst.params);
        }
        self.gpu_instance_tex_rows = rows as u32;
        count as u32
    }

    pub fn push_reverse_event(&mut self, ev: ReverseUiEvent) {
        if self.pending_reverse_events.len() < 1024 {
            self.pending_reverse_events.push(ev);
        }
    }

    /// Drains queued reverse events into `out_buf` (each record is 32 bytes) and returns the number of bytes written.
    pub fn drain_reverse_events(&mut self, out_buf: &mut [u8]) -> usize {
        let max_records = out_buf.len() / ReverseUiEvent::BYTE_SIZE;
        if max_records == 0 || self.pending_reverse_events.is_empty() {
            return 0;
        }
        let count = max_records.min(self.pending_reverse_events.len());
        let mut offset = 0;
        for ev in self.pending_reverse_events.drain(0..count) {
            let bytes = ev.to_bytes();
            out_buf[offset..offset + ReverseUiEvent::BYTE_SIZE].copy_from_slice(&bytes);
            offset += ReverseUiEvent::BYTE_SIZE;
        }
        offset
    }

    fn update_speed_slider_from_x(&mut self, pointer_x: f32) {
        if let Some(r) = self.app.layout.bounds(bench_nodes::ANIM_SPEED_SLIDER) {
            let track_x = r.x + 14.0;
            let track_w = (r.width - 28.0).max(24.0);
            let norm = ((pointer_x - track_x) / track_w).clamp(0.0, 1.0);
            self.app.set_animation_speed(norm * 2.0);
        }
    }

    /// Selects a framerate limit preset and emits `ReverseEventType::FrameRateLimitChanged`.
    pub fn select_frame_rate_limit(&mut self, limit: FrameRateLimit) {
        self.app.set_frame_rate_limit(limit);
        let eff_fps = self.app.effective_frame_rate_limit().target_fps_or_zero();
        self.push_reverse_event(ReverseUiEvent {
            event_type: ReverseEventType::FrameRateLimitChanged,
            flags: 0,
            aux_u32: limit as u32,
            node_id: bench_nodes::FPS_LIMIT_RADIO_GROUP.index as u64,
            f0: eff_fps as f32,
            f1: 0.0,
            f2: 0.0,
            f3: 0.0,
        });
    }

    pub fn node_center(&self, node: NodeId) -> Point {
        let r = self
            .app
            .layout
            .bounds(node)
            .expect("Target node must have computed layout bounds");
        Point::new(r.x + r.width * 0.5, r.y + r.height * 0.5)
    }

    /// Simulates a primary mouse click / tap on `node` (or at an arbitrary point if context menu is open).
    pub fn click_node(&mut self, node: NodeId) {
        use bench_nodes::*;
        let pt = self.node_center(node);
        self.app.pointer_pos = pt;

        if self.app.context_menu.is_open && node != CONTEXT_MENU_POPUP {
            self.app.context_menu.close();
        }

        match node {
            PRIMARY_BTN => {
                self.app.button_click_count += 1;
                self.app.last_pressed_button = Some(PRIMARY_BTN);
                self.app.smoking_buttons.entry(PRIMARY_BTN).or_insert(0.0);
                self.app.button_press_spring.value = 1.0;
                self.app.button_press_spring.set_target(0.0);
                // Trigger underdamped jello click wobble & initiate rising smoke on press
                self.app.button_jello_spring.value = 1.0;
                self.app.button_jello_spring.set_target(0.0);
                self.app.button_smoke_spring.value = 1.0;
                self.app.button_smoke_spring.set_target(0.0);
                let next_prog =
                    ((self.app.progress_spring.target + 0.2).fract()).clamp(0.1, 1.0);
                self.app.progress_spring.set_target(next_prog);
                self.app.status_label_text =
                    format!("Button clicked {} times", self.app.button_click_count);
            }
            FIRE_SHADER_BTN => {
                self.app.fire_shader_enabled = !self.app.fire_shader_enabled;
                self.app.last_pressed_button = Some(FIRE_SHADER_BTN);
                self.app.smoking_buttons.entry(FIRE_SHADER_BTN).or_insert(0.0);
                self.app.shader_btn_jello_spring.value = 1.0;
                self.app.shader_btn_jello_spring.set_target(0.0);
                self.app.button_smoke_spring.value = 1.0;
                self.app.button_smoke_spring.set_target(0.0);
            }
            SCREEN_FX_BTN => {
                self.app.screen_fx = self.app.screen_fx.next();
                self.app.last_pressed_button = Some(SCREEN_FX_BTN);
                self.app.smoking_buttons.entry(SCREEN_FX_BTN).or_insert(0.0);
                self.app.shader_btn_jello_spring.value = 1.0;
                self.app.shader_btn_jello_spring.set_target(0.0);
            }
            THEME_BTN => {
                self.app.last_pressed_button = Some(THEME_BTN);
                self.app.smoking_buttons.entry(THEME_BTN).or_insert(0.0);
                self.app.top_btn_jello_spring.value = 1.0;
                self.app.top_btn_jello_spring.set_target(0.0);
                self.app.button_smoke_spring.value = 1.0;
                self.app.button_smoke_spring.set_target(0.0);
                self.app.cycle_theme();
            }
            MODE_BTN => {
                self.app.last_pressed_button = Some(MODE_BTN);
                self.app.smoking_buttons.entry(MODE_BTN).or_insert(0.0);
                self.app.top_btn_jello_spring.value = 1.0;
                self.app.top_btn_jello_spring.set_target(0.0);
                self.app.button_smoke_spring.value = 1.0;
                self.app.button_smoke_spring.set_target(0.0);
                self.app.toggle_theme_mode();
                let mode_val = self.app.current_theme.mode as u32;
                self.push_reverse_event(ReverseUiEvent {
                    event_type: ReverseEventType::ThemeModeChanged,
                    flags: 0,
                    aux_u32: mode_val,
                    node_id: 0,
                    f0: 0.0,
                    f1: 0.0,
                    f2: 0.0,
                    f3: 0.0,
                });
            }
            POWER_BTN => {
                self.app.last_pressed_button = Some(POWER_BTN);
                self.app.smoking_buttons.entry(POWER_BTN).or_insert(0.0);
                self.app.top_btn_jello_spring.value = 1.0;
                self.app.top_btn_jello_spring.set_target(0.0);
                self.app.button_smoke_spring.value = 1.0;
                self.app.button_smoke_spring.set_target(0.0);
                self.app.toggle_power_mode();
                let pwr_val = self.app.power_mode as u32;
                let eff_fps = self.app.effective_frame_rate_limit().target_fps_or_zero();
                self.push_reverse_event(ReverseUiEvent {
                    event_type: ReverseEventType::PowerModeChanged,
                    flags: 0,
                    aux_u32: pwr_val,
                    node_id: 0,
                    f0: eff_fps as f32,
                    f1: 0.0,
                    f2: 0.0,
                    f3: 0.0,
                });
            }
            RENDERER_BTN => {
                self.app.last_pressed_button = Some(RENDERER_BTN);
                self.app.smoking_buttons.entry(RENDERER_BTN).or_insert(0.0);
                self.app.top_btn_jello_spring.value = 1.0;
                self.app.top_btn_jello_spring.set_target(0.0);
                self.app.button_smoke_spring.value = 1.0;
                self.app.button_smoke_spring.set_target(0.0);
                self.app.toggle_renderer_backend();
                let backend_val = self.app.renderer_backend as u32;
                self.push_reverse_event(ReverseUiEvent {
                    event_type: ReverseEventType::RendererBackendChanged,
                    flags: 0,
                    aux_u32: backend_val,
                    node_id: 0,
                    f0: 0.0,
                    f1: 0.0,
                    f2: 0.0,
                    f3: 0.0,
                });
            }
            EDIT_TEXT_FIELD => {
                self.app.text_field.focused = true;
            }
            ANIM_SPEED_SLIDER => {
                // Clicking the slider cycles through 0.25x -> 0.65x -> 1.0x -> 1.5x
                let next = if self.app.animation_speed < 0.4 {
                    0.65
                } else if self.app.animation_speed < 0.85 {
                    1.0
                } else if self.app.animation_speed < 1.3 {
                    1.5
                } else {
                    0.25
                };
                self.app.set_animation_speed(next);
            }
            FPS_LIMIT_RADIO_GROUP => {
                let next = self.app.frame_rate_limit.next();
                self.select_frame_rate_limit(next);
            }
            ANIMATED_SHADER_CARD => {
                self.app.showcase_shader_idx =
                    (self.app.showcase_shader_idx + 1) % ShaderMaterialId::SHOWCASE_PRESETS.len();
                self.app.active_showcase_shader =
                    ShaderMaterialId::SHOWCASE_PRESETS[self.app.showcase_shader_idx];
                self.app.shader_btn_jello_spring.value = 1.0;
                self.app.shader_btn_jello_spring.set_target(0.0);
                self.app.anim_card_expanded = !self.app.anim_card_expanded;
                self.app
                    .anim_card_scale_spring
                    .set_target(if self.app.anim_card_expanded {
                        1.08
                    } else {
                        1.0
                    });
                self.app
                    .anim_card_corner_spring
                    .set_target(if self.app.anim_card_expanded {
                        self.app.current_theme.shapes.radius_xl
                    } else {
                        self.app.current_theme.shapes.radius_md
                    });
                self.app.status_label_text = format!(
                    "Shader: {}",
                    self.app.active_showcase_shader.display_name()
                );
                self.app.rebuild_layout();
            }
            _ => {}
        }
        self.push_reverse_event(ReverseUiEvent {
            event_type: ReverseEventType::Click,
            flags: 0,
            aux_u32: 0,
            node_id: node.index as u64,
            f0: pt.x,
            f1: pt.y,
            f2: 0.0,
            f3: 0.0,
        });
    }

    /// Simulates a right-click on `node`, opening the frosted-glass context menu.
    pub fn right_click_node(&mut self, node: NodeId) {
        let pt = self.node_center(node);
        self.app.pointer_pos = pt;
        self.app.context_menu.open(
            pt,
            Some(node),
            vec![
                ContextMenuItem {
                    id: "copy_label".into(),
                    label: "Copy Widget Label".into(),
                    shortcut: Some("Ctrl+C".into()),
                    enabled: true,
                },
                ContextMenuItem {
                    id: "toggle_fire".into(),
                    label: "Toggle Fire Shader".into(),
                    shortcut: Some("Ctrl+F".into()),
                    enabled: true,
                },
                ContextMenuItem {
                    id: "complete_progress".into(),
                    label: "Set Progress 100%".into(),
                    shortcut: Some("Ctrl+P".into()),
                    enabled: true,
                },
                ContextMenuItem {
                    id: "toggle_mode".into(),
                    label: "Toggle Light/Dark Mode".into(),
                    shortcut: Some("Ctrl+M".into()),
                    enabled: true,
                },
                ContextMenuItem {
                    id: "cycle_screen_fx".into(),
                    label: "Cycle Screen FX (Rain / Monarchs)".into(),
                    shortcut: Some("Ctrl+E".into()),
                    enabled: true,
                },
            ],
        );
    }

    /// Selects and invokes an item in the open right-click context menu.
    pub fn click_context_menu_item(&mut self, index: usize) -> Option<String> {
        let action = self.app.context_menu.invoke_index(index)?;
        match action.as_str() {
            "toggle_fire" => self.app.fire_shader_enabled = !self.app.fire_shader_enabled,
            "complete_progress" => self.app.progress_spring.set_target(1.0),
            "toggle_mode" => self.app.toggle_theme_mode(),
            "cycle_screen_fx" => self.app.screen_fx = self.app.screen_fx.next(),
            _ => {}
        }
        Some(action)
    }

    /// Simulates dragging `source_node` and dropping it onto `target_node`.
    pub fn drag_and_drop(
        &mut self,
        source_node: NodeId,
        payload_id: &str,
        target_node: NodeId,
    ) -> bool {
        let start_pt = self.node_center(source_node);
        let end_pt = self.node_center(target_node);

        self.app
            .drag_drop
            .start_drag(source_node, payload_id, payload_id, start_pt);

        let hovered = self.app.layout.hit_test(bench_nodes::ROOT, end_pt);
        self.app.drag_drop.update_drag(end_pt, hovered);

        if hovered == Some(bench_nodes::DROP_TARGET_BUCKET) {
            self.app.drop_target_glow_spring.value = 1.0;
            self.app.drop_target_glow_spring.set_target(0.0);
        }

        if let Some((dropped_id, dst)) = self.app.drag_drop.complete_drop() {
            if dst == bench_nodes::DROP_TARGET_BUCKET {
                self.app.dropped_items.push(dropped_id);
                return true;
            }
        }
        false
    }

    /// Focuses the `TextField` and types `input` characters into it.
    pub fn type_into_text_field(&mut self, replace_all: bool, input: &str) {
        self.click_node(bench_nodes::EDIT_TEXT_FIELD);
        if replace_all {
            self.app.text_field.select_all();
        }
        self.app.text_field.insert_str(input);
    }

    /// Scrolls either `SCROLLABLE_TEXT` or `LAZY_COLUMN` by `delta_y` pixels.
    /// Automatically injects a subtle bounce overshoot impulse on every scroll step and a
    /// deeper rubber-band displacement when scrolling past `< 0.0` or `> max_scroll_y`.
    pub fn scroll_node(&mut self, node: NodeId, delta_y: f32) {
        use bench_nodes::*;
        match node {
            SCROLLABLE_TEXT => {
                let max_y = self.app.scrollable_text_scrollbar.max_scroll_y;
                let unclamped = self.app.scrollable_text_scroll_y + delta_y;
                if unclamped < 0.0 {
                    let excess = unclamped;
                    self.app.scrollable_text_overscroll_spring.value =
                        (self.app.scrollable_text_overscroll_spring.value + excess * 0.55)
                            .clamp(-80.0, 80.0);
                    self.app.scrollable_text_overscroll_spring.set_target(0.0);
                } else if unclamped > max_y {
                    let excess = unclamped - max_y;
                    self.app.scrollable_text_overscroll_spring.value =
                        (self.app.scrollable_text_overscroll_spring.value + excess * 0.55)
                            .clamp(-80.0, 80.0);
                    self.app.scrollable_text_overscroll_spring.set_target(0.0);
                } else if delta_y.abs() > 0.5 {
                    let bounce_impulse = (delta_y * 0.16).clamp(-14.0, 14.0);
                    self.app.scrollable_text_overscroll_spring.value =
                        (self.app.scrollable_text_overscroll_spring.value + bounce_impulse)
                            .clamp(-40.0, 40.0);
                    self.app.scrollable_text_overscroll_spring.set_target(0.0);
                }
                self.app.scrollable_text_scroll_y = unclamped.clamp(0.0, max_y);
                self.app.rebuild_layout();
            }
            LAZY_COLUMN => {
                let max_y = self.app.lazy_layout.scrollbar.max_scroll_y;
                let unclamped = self.app.lazy_scroll_y + delta_y;
                if unclamped < 0.0 {
                    let excess = unclamped;
                    self.app.lazy_overscroll_spring.value =
                        (self.app.lazy_overscroll_spring.value + excess * 0.55).clamp(-96.0, 96.0);
                    self.app.lazy_overscroll_spring.set_target(0.0);
                } else if unclamped > max_y {
                    let excess = unclamped - max_y;
                    self.app.lazy_overscroll_spring.value =
                        (self.app.lazy_overscroll_spring.value + excess * 0.55).clamp(-96.0, 96.0);
                    self.app.lazy_overscroll_spring.set_target(0.0);
                } else if delta_y.abs() > 0.5 {
                    let bounce_impulse = (delta_y * 0.16).clamp(-16.0, 16.0);
                    self.app.lazy_overscroll_spring.value =
                        (self.app.lazy_overscroll_spring.value + bounce_impulse)
                            .clamp(-48.0, 48.0);
                    self.app.lazy_overscroll_spring.set_target(0.0);
                }
                self.app.lazy_scroll_y = unclamped.clamp(0.0, max_y);
                self.app.rebuild_layout();
            }
            _ => {}
        }
    }

    /// Advances `frames` at 120Hz (`dt = 1/120s`) and executes the Vulkan render pipeline.
    pub fn advance_frames(&mut self, frames: usize) {
        for _ in 0..frames {
            self.app.render_benchmark_frame(
                &mut self.vk,
                1.0 / 120.0,
                64,
                40,
                &mut self.framebuffer_rgba,
            );
        }
    }

    /// Coordinate-based pointer/touch movement handler for interactive windowing (Android & Desktop).
    pub fn on_pointer_move(&mut self, pt: Point) {
        self.app.pointer_pos = pt;

        // Track hover state & active drag across ApplierSceneGraph
        let new_hover = self.applier_scene.hit_test_masked(pt, event_mask::HOVER);
        if new_hover != self.applier_scene.hovered_node_id {
            if let Some(prev_id) = self.applier_scene.hovered_node_id {
                self.push_reverse_event(ReverseUiEvent {
                    event_type: ReverseEventType::HoverExit,
                    flags: 0,
                    aux_u32: 0,
                    node_id: prev_id,
                    f0: pt.x,
                    f1: pt.y,
                    f2: 0.0,
                    f3: 0.0,
                });
            }
            if let Some(next_id) = new_hover {
                self.push_reverse_event(ReverseUiEvent {
                    event_type: ReverseEventType::HoverEnter,
                    flags: 0,
                    aux_u32: 0,
                    node_id: next_id,
                    f0: pt.x,
                    f1: pt.y,
                    f2: 0.0,
                    f3: 0.0,
                });
            }
            self.applier_scene.hovered_node_id = new_hover;
        }

        if let Some((drag_node_id, prev_pt)) = self.applier_scene.active_drag_node_id {
            let dx = pt.x - prev_pt.x;
            let dy = pt.y - prev_pt.y;
            if dx.abs() > 0.1 || dy.abs() > 0.1 {
                self.applier_scene.active_drag_node_id = Some((drag_node_id, pt));
                let (nx, ny) = self
                    .applier_scene
                    .nodes
                    .get(&drag_node_id)
                    .map(|n| {
                        (
                            ((pt.x - n.bounds.x) / n.bounds.width.max(1.0)).clamp(0.0, 1.0),
                            ((pt.y - n.bounds.y) / n.bounds.height.max(1.0)).clamp(0.0, 1.0),
                        )
                    })
                    .unwrap_or((0.0, 0.0));
                self.push_reverse_event(ReverseUiEvent {
                    event_type: ReverseEventType::DragDelta,
                    flags: 0,
                    aux_u32: 0,
                    node_id: drag_node_id,
                    f0: dx,
                    f1: dy,
                    f2: nx,
                    f3: ny,
                });
            }
        }

        if self.active_slider_drag {
            self.update_speed_slider_from_x(pt.x);
            return;
        }
        if self.app.drag_drop.active_drag.is_some() {
            let hovered = self.app.layout.hit_test(bench_nodes::ROOT, pt);
            self.app.drag_drop.update_drag(pt, hovered);
            self.app.drop_target_glow_spring.set_target(
                if hovered == Some(bench_nodes::DROP_TARGET_BUCKET) {
                    1.0
                } else {
                    0.0
                },
            );
            return;
        }

        if let Some((scroll_node, prev_y, is_scrollbar_thumb)) = self.active_scroll_drag {
            use bench_nodes::*;
            if is_scrollbar_thumb {
                match scroll_node {
                    LAZY_COLUMN => {
                        self.app.lazy_scroll_y =
                            self.app.lazy_layout.scrollbar.scroll_y_from_pointer(pt.y);
                        self.app.rebuild_layout();
                    }
                    SCROLLABLE_TEXT => {
                        self.app.scrollable_text_scroll_y = self
                            .app
                            .scrollable_text_scrollbar
                            .scroll_y_from_pointer(pt.y);
                        self.app.rebuild_layout();
                    }
                    _ => {}
                }
            } else {
                // Touch-pan / drag scrolling (pulling finger up scrolls content down)
                let delta_y = prev_y - pt.y;
                if delta_y.abs() > 0.5 {
                    self.scroll_node(scroll_node, delta_y);
                }
            }
            self.active_scroll_drag = Some((scroll_node, pt.y, is_scrollbar_thumb));
        }
    }

    /// Cancels any active touch press / drag without emitting a tap `Click` (invoked when a touch gesture
    /// transitions into a swipe, pinch, or scroll pan).
    pub fn on_pointer_cancel(&mut self) {
        self.active_scroll_drag = None;
        self.active_slider_drag = false;
        self.applier_scene.pressed_node_id = None;
        self.applier_scene.active_drag_node_id = None;
    }

    /// Coordinate-based primary button / touch press handler for interactive windowing.
    pub fn on_pointer_down(&mut self, pt: Point, is_right_button: bool) {
        use bench_nodes::*;
        self.app.pointer_pos = pt;
        self.active_scroll_drag = None;
        self.active_slider_drag = false;

        // Dispatch reverse events for custom retained ApplierSceneGraph nodes (IDs >= 100).
        // Canonical benchmark nodes (IDs < 100) are hit-tested against `self.app.layout` below
        // using their exact visual bounds so equal-slice Applier containers never intercept taps.
        if is_right_button {
            // Long-press / secondary click cancels any pending primary tap so ACTION_UP won't fire Click too
            self.applier_scene.pressed_node_id = None;
            self.applier_scene.active_drag_node_id = None;
            if let Some(hit_id) = self
                .applier_scene
                .hit_test_masked(pt, event_mask::LONG_CLICK | event_mask::CLICK)
            {
                if hit_id >= 100 {
                    let has_long_click = self
                        .applier_scene
                        .nodes
                        .get(&hit_id)
                        .map(|n| (n.event_mask & event_mask::LONG_CLICK) != 0)
                        .unwrap_or(false);
                    if has_long_click {
                        self.push_reverse_event(ReverseUiEvent {
                            event_type: ReverseEventType::LongOrSecondaryClick,
                            flags: 1,
                            aux_u32: 0,
                            node_id: hit_id,
                            f0: pt.x,
                            f1: pt.y,
                            f2: 0.0,
                            f3: 0.0,
                        });
                    }
                }
            }
        } else {
            self.applier_scene.pressed_node_id = None;
            if let Some(drag_id) = self.applier_scene.hit_test_masked(pt, event_mask::DRAG) {
                if drag_id >= 100 {
                    self.applier_scene.active_drag_node_id = Some((drag_id, pt));
                    let (nx, ny) = self
                        .applier_scene
                        .nodes
                        .get(&drag_id)
                        .map(|n| {
                            (
                                ((pt.x - n.bounds.x) / n.bounds.width.max(1.0)).clamp(0.0, 1.0),
                                ((pt.y - n.bounds.y) / n.bounds.height.max(1.0)).clamp(0.0, 1.0),
                            )
                        })
                        .unwrap_or((0.0, 0.0));
                    self.push_reverse_event(ReverseUiEvent {
                        event_type: ReverseEventType::DragDelta,
                        flags: 1,
                        aux_u32: 0,
                        node_id: drag_id,
                        f0: 0.0,
                        f1: 0.0,
                        f2: nx,
                        f3: ny,
                    });
                }
            }
            if let Some(click_id) = self
                .applier_scene
                .hit_test_masked(pt, event_mask::CLICK | event_mask::TEXT_INPUT)
            {
                if click_id >= 100 {
                    let is_text_input = self
                        .applier_scene
                        .nodes
                        .get(&click_id)
                        .map(|n| (n.event_mask & event_mask::TEXT_INPUT) != 0)
                        .unwrap_or(false);
                    if is_text_input {
                        self.applier_scene.focused_node_id = Some(click_id);
                    }
                    self.applier_scene.pressed_node_id = Some(click_id);
                    self.applier_scene.press_jello_spring.value = 1.0;
                    self.applier_scene.press_jello_spring.set_target(0.0);
                }
            }
        }

        if self.applier_scene.is_custom_app_scene() {
            return;
        }

        if is_right_button {
            let hit = self
                .app
                .layout
                .hit_test(ROOT, pt)
                .unwrap_or(CONTEXT_MENU_REGION);
            self.app.context_menu.open(
                pt,
                Some(hit),
                vec![
                    ContextMenuItem {
                        id: "copy_label".into(),
                        label: "Copy Widget Label".into(),
                        shortcut: Some("Ctrl+C".into()),
                        enabled: true,
                    },
                    ContextMenuItem {
                        id: "toggle_fire".into(),
                        label: "Toggle Fire Shader".into(),
                        shortcut: Some("Ctrl+F".into()),
                        enabled: true,
                    },
                    ContextMenuItem {
                        id: "complete_progress".into(),
                        label: "Set Progress 100%".into(),
                        shortcut: Some("Ctrl+P".into()),
                        enabled: true,
                    },
                    ContextMenuItem {
                        id: "toggle_mode".into(),
                        label: "Toggle Light/Dark Mode".into(),
                        shortcut: Some("Ctrl+M".into()),
                        enabled: true,
                    },
                    ContextMenuItem {
                        id: "cycle_screen_fx".into(),
                        label: "Cycle Screen FX (Rain / Monarchs)".into(),
                        shortcut: Some("Ctrl+E".into()),
                        enabled: true,
                    },
                ],
            );
            return;
        }

        // Check if clicking inside open context menu popup (each item is 52dp tall)
        if self.app.context_menu.is_open {
            let menu_w = 296.0_f32;
            let item_h = 52.0_f32.max(MIN_TOUCH_TARGET_DP);
            let menu_h = (self.app.context_menu.items.len() as f32 * item_h) + 12.0;
            let mx = self
                .app
                .context_menu
                .anchor_pos
                .x
                .min((self.app.viewport.width - menu_w - 8.0).max(0.0));
            let my = self
                .app
                .context_menu
                .anchor_pos
                .y
                .min((self.app.viewport.height - menu_h - 8.0).max(0.0));
            let menu_rect = Rect::new(mx, my, menu_w, menu_h);
            if menu_rect.contains(pt) {
                let max_idx = self.app.context_menu.items.len().saturating_sub(1);
                let idx = (((pt.y - my - 6.0) / item_h).floor().max(0.0) as usize).min(max_idx);
                self.click_context_menu_item(idx);
                return;
            } else {
                self.app.context_menu.close();
            }
        }

        if let Some(hit) = self.app.layout.hit_test(ROOT, pt) {
            self.app.text_field.focused = hit == EDIT_TEXT_FIELD;
            match hit {
                DRAGGABLE_CARD_A => {
                    self.app.drag_drop.start_drag(
                        DRAGGABLE_CARD_A,
                        "Vulkan-Asset-01",
                        "Vulkan Asset #01",
                        pt,
                    );
                }
                DRAGGABLE_CARD_B => {
                    self.app.drag_drop.start_drag(
                        DRAGGABLE_CARD_B,
                        "M3-Token-Pack-02",
                        "M3 Token Pack #02",
                        pt,
                    );
                }
                LAZY_COLUMN => {
                    if let Some(r) = self.app.layout.bounds(LAZY_COLUMN) {
                        if self.app.lazy_layout.scrollbar.interactive_hit_rect.contains(pt) {
                            self.app.lazy_scroll_y =
                                self.app.lazy_layout.scrollbar.scroll_y_from_pointer(pt.y);
                            self.app.rebuild_layout();
                            self.active_scroll_drag = Some((LAZY_COLUMN, pt.y, true));
                        } else {
                            let stride = MIN_TOUCH_TARGET_DP + 4.0;
                            let idx = (((pt.y - r.y + self.app.lazy_scroll_y) / stride)
                                .floor()
                                .max(0.0) as usize)
                                .min(self.app.lazy_total_items.saturating_sub(1));
                            self.app.selected_lazy_item = Some(idx);
                            self.app.status_label_text =
                                format!("Selected Lazy Item #{:04}", idx);
                            self.active_scroll_drag = Some((LAZY_COLUMN, pt.y, false));
                        }
                    }
                }
                SCROLLABLE_TEXT => {
                    if self
                        .app
                        .scrollable_text_scrollbar
                        .interactive_hit_rect
                        .contains(pt)
                    {
                        self.app.scrollable_text_scroll_y = self
                            .app
                            .scrollable_text_scrollbar
                            .scroll_y_from_pointer(pt.y);
                        self.app.rebuild_layout();
                        self.active_scroll_drag = Some((SCROLLABLE_TEXT, pt.y, true));
                    } else {
                        self.active_scroll_drag = Some((SCROLLABLE_TEXT, pt.y, false));
                    }
                }
                SHOWCASE_IMAGE => {
                    self.app.image_water_ripple_active = !self.app.image_water_ripple_active;
                }
                ANIM_SPEED_SLIDER => {
                    self.active_slider_drag = true;
                    self.update_speed_slider_from_x(pt.x);
                }
                FPS_LIMIT_RADIO_GROUP => {
                    if let Some(r) = self.app.layout.bounds(FPS_LIMIT_RADIO_GROUP) {
                        let pad_x = 6.0_f32;
                        let pad_y = 4.0_f32;
                        let inner_w = (r.width - pad_x * 2.0).max(1.0);
                        let inner_h = (r.height - pad_y * 2.0).max(1.0);
                        let col = (((pt.x - (r.x + pad_x)) / (inner_w / 4.0)).floor() as isize)
                            .clamp(0, 3) as usize;
                        let row = (((pt.y - (r.y + pad_y)) / (inner_h / 2.0)).floor() as isize)
                            .clamp(0, 1) as usize;
                        let idx = (row * 4 + col).min(FrameRateLimit::ALL.len() - 1);
                        self.select_frame_rate_limit(FrameRateLimit::ALL[idx]);
                        self.push_reverse_event(ReverseUiEvent {
                            event_type: ReverseEventType::Click,
                            flags: 0,
                            aux_u32: idx as u32,
                            node_id: FPS_LIMIT_RADIO_GROUP.index as u64,
                            f0: pt.x,
                            f1: pt.y,
                            f2: 0.0,
                            f3: 0.0,
                        });
                    }
                }
                other => self.click_node(other),
            }
        }
    }

    /// Coordinate-based primary button / touch release handler (commits tap Click on `pressed_node_id`
    /// if pointer was not cancelled and still hits `pressed_node_id`, and commits drag-and-drop if active).
    pub fn on_pointer_up(&mut self, pt: Point) {
        self.app.pointer_pos = pt;
        self.active_scroll_drag = None;
        self.active_slider_drag = false;
        self.applier_scene.active_drag_node_id = None;

        if let Some(pressed_id) = self.applier_scene.pressed_node_id.take() {
            let released_hit = self
                .applier_scene
                .hit_test_masked(pt, event_mask::CLICK | event_mask::TEXT_INPUT);
            if released_hit == Some(pressed_id) && pressed_id >= 100 {
                let is_btn = self
                    .applier_scene
                    .nodes
                    .get(&pressed_id)
                    .map(|n| n.kind == 5)
                    .unwrap_or(false);
                if is_btn {
                    self.applier_scene.smoking_nodes.insert(pressed_id, 0.0);
                }
                self.applier_scene.press_smoke_spring.value = 1.0;
                self.applier_scene.press_smoke_spring.set_target(0.0);
                self.push_reverse_event(ReverseUiEvent {
                    event_type: ReverseEventType::Click,
                    flags: 0,
                    aux_u32: 0,
                    node_id: pressed_id,
                    f0: pt.x,
                    f1: pt.y,
                    f2: 0.0,
                    f3: 0.0,
                });
            }
        }

        if self.applier_scene.is_custom_app_scene() {
            return;
        }

        if self.app.drag_drop.active_drag.is_some() {
            let hovered = self.app.layout.hit_test(bench_nodes::ROOT, pt);
            self.app.drag_drop.update_drag(pt, hovered);
            self.app.drop_target_glow_spring.set_target(0.0);
            if let Some((payload, dst)) = self.app.drag_drop.complete_drop() {
                if dst == bench_nodes::DROP_TARGET_BUCKET {
                    self.app.status_label_text = format!("Dropped '{}' into Target!", payload);
                    self.app.dropped_items.push(payload);
                }
            }
        }
    }

    /// 2D touch-pan & trackpad scroll handler supporting both `verticalScroll` (`delta_y`)
    /// and `horizontalScroll` (`delta_x`) containers with axis-aware scroll chaining.
    pub fn on_scroll_2d(&mut self, pt: Point, delta_x: f32, delta_y: f32) {
        if self.applier_scene.active_drag_node_id.is_some() {
            return;
        }
        if let Some((scroll_id, max_scroll, eff_delta)) =
            self.applier_scene.hit_test_scroll_2d(pt, delta_x, delta_y)
        {
            self.push_reverse_event(ReverseUiEvent {
                event_type: ReverseEventType::ScrollDelta,
                flags: 0,
                aux_u32: 0,
                node_id: scroll_id,
                f0: max_scroll,
                f1: eff_delta,
                f2: pt.x,
                f3: pt.y,
            });
            return;
        }
        if self.applier_scene.is_custom_app_scene() {
            return;
        }
        if delta_y.abs() > 0.1 {
            if let Some(r) = self.app.layout.bounds(bench_nodes::SCROLLABLE_TEXT) {
                if r.contains(pt) {
                    self.scroll_node(bench_nodes::SCROLLABLE_TEXT, delta_y);
                    return;
                }
            }
            self.scroll_node(bench_nodes::LAZY_COLUMN, delta_y);
        }
    }

    /// Coordinate-based mouse wheel scroll handler.
    pub fn on_scroll_wheel(&mut self, pt: Point, delta_y: f32) {
        self.on_scroll_2d(pt, 0.0, delta_y);
    }

    /// Resizes the window/viewport and recomputes responsive layout and virtualization bounds.
    pub fn resize(&mut self, width: f32, height: f32) {
        let changed = (self.app.viewport.width - width).abs() > 0.5
            || (self.app.viewport.height - height).abs() > 0.5;
        self.app.resize(width, height);
        self.applier_scene.recompute_layout(width, height);
        if changed {
            self.push_reverse_event(ReverseUiEvent {
                event_type: ReverseEventType::WindowResize,
                flags: 0,
                aux_u32: 0,
                node_id: 0,
                f0: width,
                f1: height,
                f2: 0.0,
                f3: 0.0,
            });
        }
    }

    /// Renders a complete frame directly to the attached hardware Vulkan swapchain
    /// (`VkSwapchainKHR` on Android `ANativeWindow` or Linux X11 `Window`) and presents it via
    /// `vkQueuePresentKHR`. Works identically for both `StandardBenchmarkApp` and any custom
    /// `@Composable` app tree managed by `IguanodonApplier`.
    pub fn render_and_present(&mut self, dt: f32, width: u32, height: u32) -> FrameSample {
        let frame_start = FrameTimer::now();
        self.resize(width as f32, height as f32);

        let layout_start = FrameTimer::now();
        self.app.rebuild_layout();
        self.applier_scene
            .recompute_layout(width as f32, height as f32);
        let layout_us = layout_start.elapsed_secs_f32() * 1_000_000.0;

        self.app.step_animations(dt);
        self.applier_scene.shader_time_sec = self.app.time_sec;
        self.applier_scene.step_animations(dt);

        let pack_start = FrameTimer::now();
        let (gpu_instances, materialized_nodes) = if self.applier_scene.is_custom_app_scene() {
            self.applier_scene.ensure_all_node_images_packed();
            self.applier_scene.build_gpu_instances_with_power(
                self.app.viewport,
                &self.app.current_theme,
                self.app.power_mode,
            )
        } else {
            self.app.build_complete_gpu_instances()
        };
        let sdf_pack_us = pack_start.elapsed_secs_f32() * 1_000_000.0;

        if self.applier_scene.image_atlas.dirty {
            let atlas = &mut self.applier_scene.image_atlas;
            self.vk.queue_icon_atlas_subrects(
                atlas.width,
                atlas.height,
                &atlas.pixels_rgba8,
                &atlas.dirty_rects,
                atlas.full_reupload_needed,
            );
            atlas.dirty = false;
            atlas.full_reupload_needed = false;
            atlas.dirty_rects.clear();
        }
        let clear_col = if self.applier_scene.transparent_backdrop {
            Color::TRANSPARENT
        } else {
            self.app.current_theme.colors.background
        };
        let vk_stats_opt = self.vk.render_and_present(
            &gpu_instances,
            self.app.pointer_pos,
            self.app.time_sec,
            clear_col,
            width,
            height,
        );

        let work_ms = frame_start.elapsed_secs_f32() * 1_000.0;
        let paced_interval_ms = self.app.target_frame_interval_sec() * 1_000.0;
        let dt_ms = if dt > 0.0005 && dt < 0.25 {
            dt * 1_000.0
        } else {
            work_ms
        };
        let total_frame_ms = work_ms.max(paced_interval_ms).max(dt_ms);
        let (gpu_execution_us, draw_calls) = if let Some(vk_stats) = vk_stats_opt {
            self.app.telemetry.vram_allocated_bytes = vk_stats.vram_allocated_bytes;
            self.app.telemetry.gpu_device_name = vk_stats.device_name;
            (vk_stats.gpu_timestamp_us, vk_stats.draw_calls)
        } else {
            (0.0, 1)
        };
        let sample = FrameSample {
            total_frame_ms,
            ffi_decode_us: 12.0,
            layout_us,
            sdf_pack_us,
            gpu_execution_us,
            materialized_nodes,
            virtualized_items: self.app.lazy_total_items,
            draw_calls,
        };
        self.app.telemetry.record_frame(sample);
        sample
    }

    /// Renders a complete frame offscreen on the hardware Vulkan GPU (or CPU fallback) into
    /// `self.framebuffer_rgba`, automatically supporting both `StandardBenchmarkApp` and any custom
    /// `@Composable` app tree managed by `IguanodonApplier`.
    pub fn render_frame_rgba(&mut self, dt: f32, width: u32, height: u32) -> FrameSample {
        self.resize(width as f32, height as f32);
        if self.applier_scene.is_custom_app_scene() {
            let frame_start = FrameTimer::now();
            let layout_start = FrameTimer::now();
            self.applier_scene
                .recompute_layout(width as f32, height as f32);
            let layout_us = layout_start.elapsed_secs_f32() * 1_000_000.0;

            self.app.step_animations(dt);
            self.applier_scene.shader_time_sec = self.app.time_sec;
            self.applier_scene.step_animations(dt);

            let pack_start = FrameTimer::now();
            self.applier_scene.ensure_all_node_images_packed();
            let (gpu_instances, materialized_nodes) = self
                .applier_scene
                .build_gpu_instances_with_power(
                    self.app.viewport,
                    &self.app.current_theme,
                    self.app.power_mode,
                );
            let sdf_pack_us = pack_start.elapsed_secs_f32() * 1_000_000.0;

            if self.applier_scene.image_atlas.dirty {
                let atlas = &mut self.applier_scene.image_atlas;
                self.vk.queue_icon_atlas_subrects(
                    atlas.width,
                    atlas.height,
                    &atlas.pixels_rgba8,
                    &atlas.dirty_rects,
                    atlas.full_reupload_needed,
                );
                atlas.dirty = false;
                atlas.full_reupload_needed = false;
                atlas.dirty_rects.clear();
            }
            let clear_col = if self.applier_scene.transparent_backdrop {
                Color::TRANSPARENT
            } else {
                self.app.current_theme.colors.background
            };
            let vk_stats = self.vk.render_frame(
                &gpu_instances,
                self.app.pointer_pos,
                self.app.time_sec,
                clear_col,
                width,
                height,
                &mut self.framebuffer_rgba,
            );
            if !vk_stats.hardware_vulkan_active {
                self.applier_scene.render_cpu_images_and_text(
                    width,
                    height,
                    &self.app.current_theme,
                    &mut self.framebuffer_rgba,
                );
            }
            let total_frame_ms = frame_start.elapsed_secs_f32() * 1_000.0;
            let sample = FrameSample {
                total_frame_ms,
                ffi_decode_us: 12.0,
                layout_us,
                sdf_pack_us,
                gpu_execution_us: vk_stats.gpu_timestamp_us,
                materialized_nodes,
                virtualized_items: self.app.lazy_total_items,
                draw_calls: vk_stats.draw_calls,
            };
            self.app.telemetry.vram_allocated_bytes = vk_stats.vram_allocated_bytes;
            self.app.telemetry.gpu_device_name = vk_stats.device_name;
            self.app.telemetry.record_frame(sample);
            sample
        } else {
            self.app.render_benchmark_frame(
                &mut self.vk,
                dt,
                width,
                height,
                &mut self.framebuffer_rgba,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bench_nodes::*;

    #[test]
    fn test_global_monarch_overlay_emits_pose_records_before_overlay() {
        use iguanodon_shaders::monarch::{MAX_POSES, POSE_MAGIC};
        let mut scene = ApplierSceneGraph::new();
        scene.insert_child(1, 0, 100, 0);
        {
            let n = scene.ensure_node(100, 0);
            n.layout.width = 400.0;
            n.layout.height = 860.0;
            n.shader = ApplierShaderEffect {
                shader_id: ShaderMaterialId::GlobalMonarchButterflies as u8,
                p0: 0.9,
                p1: 1.0,
                p2: 0.5,
                p3: 1.0,
            };
        }
        scene.recompute_layout(400.0, 860.0);
        let theme = ThemeDescriptor::iguanodon_default();
        let mut total_records = 0;
        for step in 0..40 {
            scene.shader_time_sec = step as f32 * 1.7;
            let (inst, _) = scene.build_gpu_instances(Rect::new(0.0, 0.0, 400.0, 860.0), &theme);
            let (idx, overlay) = inst
                .iter()
                .enumerate()
                .find(|(_, i)| {
                    iguanodon_shaders::unpack_material_and_border(i.params[3]).0
                        == ShaderMaterialId::GlobalMonarchButterflies as u32
                        && i.rect[2] > 100.0
                })
                .expect("monarch overlay instance");
            assert_eq!(overlay.shadow_color[1], POSE_MAGIC);
            let n = overlay.shadow_color[0] as usize;
            assert!(n <= MAX_POSES && n <= idx);
            for rec in &inst[idx - n..idx] {
                assert_eq!(rec.rect, [0.0; 4], "pose records must never rasterize");
                assert_eq!(rec.clip_rect, [0.0; 4]);
            }
            total_records += n;
        }
        assert!(total_records > 40, "butterflies must be simulated ({total_records})");
    }

    #[test]
    fn test_per_screen_monarch_flocks_pause_offscreen_and_evict_two_screens_away() {
        use iguanodon_shaders::monarch::POSE_MAGIC;
        let mut scene = ApplierSceneGraph::new();
        let theme = ThemeDescriptor::iguanodon_default();
        let vp = Rect::new(0.0, 0.0, 400.0, 860.0);

        let mount_page = |scene: &mut ApplierSceneGraph,
                          idx: usize,
                          page_box_id: u64,
                          monarch_id: u64,
                          seed: u32,
                          offset_x: f32,
                          alpha: f32,
                          paused: bool| {
            scene.insert_child(1, idx, page_box_id, 2);
            {
                let pb = scene.ensure_node(page_box_id, 2);
                pb.layout.width = 400.0;
                pb.layout.height = 860.0;
                pb.transform.offset_x = offset_x;
                pb.transform.opacity = alpha;
            }
            scene.insert_child(page_box_id, 0, monarch_id, 2);
            {
                let mn = scene.ensure_node(monarch_id, 2);
                mn.layout.width = 400.0;
                mn.layout.height = 860.0;
                mn.visual.border_rgba = pack_monarch_flock_meta(seed, paused);
                mn.shader = ApplierShaderEffect {
                    shader_id: ShaderMaterialId::GlobalMonarchButterflies as u8,
                    p0: 0.9,
                    p1: 1.0,
                    p2: 0.5,
                    p3: 1.0,
                };
            }
        };

        // 1. Start on Screen 0 (seed 1 active) with Screen 1 (seed 2 paused 1 screen away);
        //    Screen 2 (seed 3) is >= 2 screens away (lazy-unmounted).
        mount_page(&mut scene, 0, 10, 11, 1, 0.0, 1.0, false);
        mount_page(&mut scene, 1, 20, 21, 2, 400.0, 0.0, true);
        scene.step_animations(1.5);
        scene.recompute_layout(400.0, 860.0);
        assert_eq!(scene.monarch_flock_clocks.get(&1).copied(), Some(1.5));
        assert_eq!(scene.monarch_flock_clocks.get(&2).copied(), Some(0.0));
        assert!(!scene.monarch_flock_clocks.contains_key(&3));

        // Only Screen 0 emits GPU monarch overlay + pose records (Screen 1 has 0 GPU cost while off-screen)
        let (inst_s0, _) = scene.build_gpu_instances(vp, &theme);
        let overlays_s0: Vec<_> = inst_s0
            .iter()
            .filter(|i| i.shadow_color[1] == POSE_MAGIC && i.rect[2] > 100.0)
            .collect();
        assert_eq!(overlays_s0.len(), 1);
        assert_eq!(overlays_s0[0].shadow_color[2], 1.5);
        assert_eq!(overlays_s0[0].shadow_color[3], 1.0);

        // 2. Switch to Screen 1: Screen 0 pauses at 1.5s, Screen 1 ticks +2.0s, Screen 2 lazy-loads paused at 0.0s!
        {
            scene.ensure_node(10, 2).transform.opacity = 0.0;
            scene.ensure_node(11, 2).visual.border_rgba = pack_monarch_flock_meta(1, true);
            scene.ensure_node(20, 2).transform.offset_x = 0.0;
            scene.ensure_node(20, 2).transform.opacity = 1.0;
            scene.ensure_node(21, 2).visual.border_rgba = pack_monarch_flock_meta(2, false);
        }
        mount_page(&mut scene, 2, 30, 31, 3, 400.0, 0.0, true);
        scene.step_animations(2.0);
        assert_eq!(
            scene.monarch_flock_clocks.get(&1).copied(),
            Some(1.5),
            "Screen 0 must stay paused at 1.5s while 1 screen away"
        );
        assert_eq!(scene.monarch_flock_clocks.get(&2).copied(), Some(2.0));
        assert_eq!(scene.monarch_flock_clocks.get(&3).copied(), Some(0.0));

        // 3. Switch to Screen 2: Screen 0 is now 2 screens away (unmounted -> evicted!), Screen 1 pauses at 2.0s.
        scene.remove_children(1, 0, 1); // unmount page_box_id 10 (seed 1)
        {
            scene.ensure_node(20, 2).transform.opacity = 0.0;
            scene.ensure_node(21, 2).visual.border_rgba = pack_monarch_flock_meta(2, true);
            scene.ensure_node(30, 2).transform.offset_x = 0.0;
            scene.ensure_node(30, 2).transform.opacity = 1.0;
            scene.ensure_node(31, 2).visual.border_rgba = pack_monarch_flock_meta(3, false);
        }
        scene.step_animations(0.75);
        assert!(
            !scene.monarch_flock_clocks.contains_key(&1),
            "Screen 0 clock must be evicted once >= 2 screens away"
        );
        assert_eq!(scene.monarch_flock_clocks.get(&2).copied(), Some(2.0));
        assert_eq!(scene.monarch_flock_clocks.get(&3).copied(), Some(0.75));
    }

    #[test]
    fn test_screen_fx_button_and_context_menu_cycle_overlays() {
        let mut harness = IguanodonTestHarness::new(412.0, 900.0);
        harness.app.resize(412.0, 900.0);
        assert!(harness.app.layout.bounds(SCREEN_FX_BTN).is_some(), "Screen FX button must be laid out");
        assert_eq!(harness.app.screen_fx, ScreenFx::Off);
        let (base, _) = harness.app.build_complete_gpu_instances();

        harness.click_node(SCREEN_FX_BTN);
        assert_eq!(harness.app.screen_fx, ScreenFx::RainDrops);
        let (rain, _) = harness.app.build_complete_gpu_instances();
        assert!(rain.len() > base.len());
        let rain_id = iguanodon_shaders::unpack_material_and_border(rain.last().unwrap().params[3]).0;
        assert_eq!(rain_id, ShaderMaterialId::GlobalRaindrops as u32);

        harness.right_click_node(CONTEXT_MENU_REGION);
        let idx = harness
            .app
            .context_menu
            .items
            .iter()
            .position(|i| i.id == "cycle_screen_fx")
            .expect("context menu must offer Cycle Screen FX");
        harness.click_context_menu_item(idx);
        assert_eq!(harness.app.screen_fx, ScreenFx::MonarchButterflies);
        let (mon, _) = harness.app.build_complete_gpu_instances();
        let last = mon.last().unwrap();
        assert_eq!(
            iguanodon_shaders::unpack_material_and_border(last.params[3]).0,
            ShaderMaterialId::GlobalMonarchButterflies as u32
        );
        assert_eq!(last.shadow_color[1], iguanodon_shaders::monarch::POSE_MAGIC);

        harness.click_node(SCREEN_FX_BTN);
        assert_eq!(harness.app.screen_fx, ScreenFx::Off);
    }

    #[test]
    fn test_responsive_window_resize_reflows_layout_and_lazy_list() {
        let mut harness = IguanodonTestHarness::new(960.0, 600.0);
        let initial_vis = harness.app.lazy_layout.materialized_count();
        let initial_right_col = harness.app.layout.bounds(RIGHT_COL).unwrap();

        // Resize to a tall ultrawide window (1920x1080)
        harness.resize(1920.0, 1080.0);
        let tall_vis = harness.app.lazy_layout.materialized_count();
        let tall_right_col = harness.app.layout.bounds(RIGHT_COL).unwrap();
        assert!(tall_right_col.width > initial_right_col.width);
        assert!(
            tall_vis > initial_vis,
            "Taller window should materialize more LazyColumn rows"
        );

        // Resize down to a compact window (680x520)
        harness.resize(680.0, 520.0);
        let compact_vis = harness.app.lazy_layout.materialized_count();
        assert!(compact_vis <= initial_vis);
        assert!(harness.app.scrollable_text_scrollbar.is_scrollable);
    }

    #[test]
    fn test_all_interactive_targets_meet_48dp_minimum() {
        let mut harness = IguanodonTestHarness::new(960.0, 600.0);
        // Check default landscape, compact landscape, and Android portrait (single-column) + edge-to-edge safe insets
        for (w, h, insets) in [
            (1280.0, 800.0, [0.0, 0.0, 0.0, 0.0]),
            (960.0, 600.0, [0.0, 0.0, 0.0, 0.0]),
            (680.0, 520.0, [0.0, 0.0, 0.0, 0.0]),
            (600.0, 1280.0, [0.0, 44.0, 0.0, 24.0]),
        ] {
            harness.resize(w, h);
            harness
                .app
                .set_safe_insets(insets[0], insets[1], insets[2], insets[3]);
            let interactive_nodes = [
                RENDERER_BTN,
                POWER_BTN,
                THEME_BTN,
                MODE_BTN,
                PRIMARY_BTN,
                FIRE_SHADER_BTN,
                SCREEN_FX_BTN,
                EDIT_TEXT_FIELD,
                DRAGGABLE_CARD_A,
                DRAGGABLE_CARD_B,
                ANIM_SPEED_SLIDER,
                FPS_LIMIT_RADIO_GROUP,
                DROP_TARGET_BUCKET,
                SHOWCASE_IMAGE,
                ANIMATED_SHADER_CARD,
                SCROLLABLE_TEXT,
                CONTEXT_MENU_REGION,
                LAZY_COLUMN,
            ];
            for node in interactive_nodes {
                let r = harness.app.layout.bounds(node).unwrap();
                assert!(
                    r.width >= MIN_TOUCH_TARGET_DP && r.height >= MIN_TOUCH_TARGET_DP,
                    "Interactive node {:?} bounds {:?} violated 48dp minimum at {}x{}",
                    node,
                    r,
                    w,
                    h
                );
            }
            if w < h {
                // Verify Portrait stacks LEFT_COL, MID_COL, RIGHT_COL vertically in a single column
                let left_r = harness.app.layout.bounds(LEFT_COL).unwrap();
                let mid_r = harness.app.layout.bounds(MID_COL).unwrap();
                let right_r = harness.app.layout.bounds(RIGHT_COL).unwrap();
                assert!((left_r.x - mid_r.x).abs() < 1.0);
                assert!((mid_r.x - right_r.x).abs() < 1.0);
                assert!(mid_r.y > left_r.y + left_r.height);
                assert!(right_r.y > mid_r.y + mid_r.height);
                // Verify top bar respects top edge-to-edge camera/status-bar inset
                let top_r = harness.app.layout.bounds(TOP_BAR).unwrap();
                assert!(top_r.y >= insets[1]);
            }
            assert!(harness.app.lazy_layout.item_height >= MIN_TOUCH_TARGET_DP);
            assert!(
                harness
                    .app
                    .lazy_layout
                    .scrollbar
                    .interactive_hit_rect
                    .width
                    >= MIN_TOUCH_TARGET_DP
            );
            assert!(
                harness.app.lazy_layout.scrollbar.thumb_rect.height >= MIN_TOUCH_TARGET_DP
            );
        }
    }

    #[test]
    fn test_4k_uhd_render_performance() {
        let mut harness = IguanodonTestHarness::new(3840.0, 2160.0);
        let sample = harness.app.render_benchmark_frame(
            &mut harness.vk,
            1.0 / 120.0,
            3840,
            2160,
            &mut harness.framebuffer_rgba,
        );
        assert_eq!(harness.framebuffer_rgba.len(), 3840 * 2160 * 4);
        assert!(
            sample.total_frame_ms < 250.0,
            "4K UHD frame took {:.2} ms",
            sample.total_frame_ms
        );
    }

    #[test]
    fn test_benchmark_app_all_11_features_and_interactions() {
        let mut harness = IguanodonTestHarness::new(1280.0, 800.0);

        // 1 & 2. Labels + Buttons + 5. Progress Bar update
        assert_eq!(harness.app.button_click_count, 0);
        harness.click_node(PRIMARY_BTN);
        assert_eq!(harness.app.button_click_count, 1);
        assert!(harness.app.status_label_text.contains("1 times"));

        // 3. Scrollable Text with Scrollbar
        assert!(harness.app.scrollable_text_scrollbar.is_scrollable);
        harness.scroll_node(SCROLLABLE_TEXT, 45.0);
        assert!(harness.app.scrollable_text_scroll_y > 0.0);

        // 4. Lazy-Loaded List (10,000 items, each 48dp tall) with Scrollbars
        assert_eq!(harness.app.lazy_total_items, 10_000);
        assert!(
            harness.app.lazy_layout.materialized_count() < 30,
            "LazyColumn must only materialize visible + overscan items, not all 10,000"
        );
        harness.scroll_node(LAZY_COLUMN, 4000.0);
        assert!(harness.app.lazy_layout.visible_range.start >= 70);

        // 6. Drag and Drop (Draggable Card -> DropTarget Bucket)
        let ok = harness.drag_and_drop(
            DRAGGABLE_CARD_A,
            "Vulkan-Shader-Asset-01",
            DROP_TARGET_BUCKET,
        );
        assert!(ok, "Drag and drop onto DROP_TARGET_BUCKET should succeed");
        assert_eq!(harness.app.dropped_items, vec!["Vulkan-Shader-Asset-01"]);

        // 7. Edit Text Entry (`TextField`)
        harness.type_into_text_field(true, "Material 3 Expressive Vulkan");
        assert_eq!(harness.app.text_field.text, "Material 3 Expressive Vulkan");
        harness.app.text_field.backspace();
        assert_eq!(harness.app.text_field.text, "Material 3 Expressive Vulka");

        // 8. Right-Click Context Menu
        assert!(!harness.app.context_menu.is_open);
        harness.right_click_node(CONTEXT_MENU_REGION);
        assert!(harness.app.context_menu.is_open);
        let invoked = harness.click_context_menu_item(2);
        assert_eq!(invoked.as_deref(), Some("complete_progress"));
        assert!(!harness.app.context_menu.is_open);

        // 9. Image + 10. Animation + 11. Performance Telemetry HUD across all 4 themes in both Dark and Light modes
        for theme_id in ThemeId::ALL {
            for mode in ThemeMode::ALL {
                harness.app.set_theme_and_mode(theme_id, mode);
                harness.click_node(ANIMATED_SHADER_CARD);
                harness.advance_frames(8);
            }
        }

        assert!(harness.app.telemetry.history.len() >= 60);
        assert!(harness.app.telemetry.avg_fps() > 0.0);
        assert!((harness.app.progress_spring.value - 1.0).abs() < 0.05);
    }

    #[test]
    fn test_button_jello_wobble_on_click() {
        let mut harness = IguanodonTestHarness::new(1280.0, 800.0);
        let base_btn_rect = harness.app.layout.bounds(PRIMARY_BTN).unwrap();

        // Click PRIMARY_BTN -> triggers underdamped jello spring (zeta = 0.22)
        harness.click_node(PRIMARY_BTN);
        assert!((harness.app.button_jello_spring.value - 1.0).abs() < 1e-4);

        let initial_wobbled =
            StandardBenchmarkApp::apply_jello_wobble(base_btn_rect, harness.app.button_jello_spring.value);
        assert!(
            initial_wobbled[2] > base_btn_rect.width && initial_wobbled[3] < base_btn_rect.height,
            "Initial jello impulse should squash height and stretch width while preserving center"
        );

        // Step across frames and verify underdamped oscillation (crosses 0 into negative before settling)
        let mut saw_negative_overshoot = false;
        for _ in 0..90 {
            harness.app.step_animations(1.0 / 120.0);
            if harness.app.button_jello_spring.value < -0.05 {
                saw_negative_overshoot = true;
            }
        }
        assert!(
            saw_negative_overshoot,
            "Underdamped jello spring must oscillate past equilibrium like jello"
        );
        assert!(
            harness.app.button_jello_spring.value.abs() < 0.02,
            "Jello spring should settle back near 0.0"
        );
    }

    #[test]
    fn test_list_scroll_overspring_bounce() {
        let mut harness = IguanodonTestHarness::new(1280.0, 800.0);

        // Scroll past top of LAZY_COLUMN (delta_y < 0 when already at top 0.0)
        harness.scroll_node(LAZY_COLUMN, -120.0);
        assert_eq!(harness.app.lazy_scroll_y, 0.0);
        assert!(
            harness.app.lazy_overscroll_spring.value < -30.0,
            "Scrolling past top of list must deflect lazy_overscroll_spring negatively"
        );

        // Advance frames and verify overscroll spring bounces back to 0.0
        for _ in 0..90 {
            harness.app.step_animations(1.0 / 120.0);
        }
        assert!(
            harness.app.lazy_overscroll_spring.value.abs() < 0.5,
            "Top overscroll spring should rebound back to 0.0"
        );

        // Scroll past bottom of LAZY_COLUMN
        let max_y = harness.app.lazy_layout.scrollbar.max_scroll_y;
        harness.scroll_node(LAZY_COLUMN, max_y + 200.0);
        assert!((harness.app.lazy_scroll_y - max_y).abs() < 0.5);
        assert!(
            harness.app.lazy_overscroll_spring.value > 30.0,
            "Scrolling past end of list must deflect lazy_overscroll_spring positively"
        );
        for _ in 0..90 {
            harness.app.step_animations(1.0 / 120.0);
        }
        assert!(
            harness.app.lazy_overscroll_spring.value.abs() < 0.5,
            "Bottom overscroll spring should rebound back to 0.0"
        );
    }

    #[test]
    fn test_animation_speed_slider_and_smoke_fire_borders() {
        let mut harness = IguanodonTestHarness::new(1280.0, 800.0);
        assert!((harness.app.animation_speed - 0.65).abs() < 1e-4);

        // Verify SDF instances include both FireBorder and GentleSmokeBorder elements
        let instances = harness.app.build_sdf_instances();
        let mut has_fire_border = false;
        let mut has_smoke_border = false;
        for inst in &instances {
            let (_, border_eff) = iguanodon_shaders::unpack_material_and_border(inst.params[3]);
            if border_eff == BorderShaderEffect::FireBorder {
                has_fire_border = true;
            } else if border_eff == BorderShaderEffect::GentleSmokeBorder {
                has_smoke_border = true;
            }
        }
        assert!(has_fire_border, "Demo app must showcase FireBorder on selected elements");
        assert!(has_smoke_border, "Demo app must showcase GentleSmokeBorder on selected elements");

        // Drag the animation speed slider from near its left edge (slow) to near its right edge (fast)
        let slider_rect = harness.app.layout.bounds(ANIM_SPEED_SLIDER).unwrap();
        let y_mid = slider_rect.y + slider_rect.height * 0.5;
        harness.on_pointer_down(Point::new(slider_rect.x + 20.0, y_mid), false);
        assert!(harness.app.animation_speed < 0.25);

        harness.on_pointer_move(Point::new(slider_rect.x + slider_rect.width - 20.0, y_mid));
        assert!(harness.app.animation_speed > 1.75);
        harness.on_pointer_up(Point::new(slider_rect.x + slider_rect.width - 20.0, y_mid));

        // Verify animation clock advances proportionally to animation_speed
        harness.app.set_animation_speed(0.25);
        let t0 = harness.app.time_sec;
        harness.app.step_animations(1.0);
        let dt_slow = harness.app.time_sec - t0;

        harness.app.set_animation_speed(1.50);
        let t1 = harness.app.time_sec;
        harness.app.step_animations(1.0);
        let dt_fast = harness.app.time_sec - t1;
        assert!(
            (dt_fast / dt_slow - 6.0).abs() < 0.05,
            "1.50x animation speed must advance shader clocks 6x faster than 0.25x"
        );
    }

    #[test]
    fn test_power_saving_mode_and_renderer_backend_toggle() {
        let mut harness = IguanodonTestHarness::new(1280.0, 800.0);

        // Verify defaults: Performance (120 FPS) and Iguanodon renderer
        assert_eq!(harness.app.power_mode, PowerMode::Performance);
        assert_eq!(harness.app.power_mode.target_fps(), 120);
        assert_eq!(harness.app.renderer_backend, RendererBackend::Iguanodon);

        // Click POWER_BTN -> switches to PowerSaving (30 FPS, suppresses exterior border halos)
        harness.click_node(POWER_BTN);
        assert_eq!(harness.app.power_mode, PowerMode::PowerSaving);
        assert_eq!(harness.app.power_mode.target_fps(), 30);
        let eco_instances = harness.app.build_sdf_instances();
        for inst in &eco_instances {
            let (_, border_eff) = iguanodon_shaders::unpack_material_and_border(inst.params[3]);
            assert_eq!(
                border_eff,
                BorderShaderEffect::None,
                "Power-Saving mode must suppress exterior Fire/Smoke border overdraw halos"
            );
        }

        // Toggle back to Performance
        harness.click_node(POWER_BTN);
        assert_eq!(harness.app.power_mode, PowerMode::Performance);

        // Click RENDERER_BTN -> switches from Iguanodon to Compose-UI comparison mode
        harness.click_node(RENDERER_BTN);
        assert_eq!(harness.app.renderer_backend, RendererBackend::ComposeUi);
        let compose_instances = harness.app.build_sdf_instances();
        for inst in &compose_instances {
            assert!(
                (inst.params[2] - 2.0).abs() < 1e-4,
                "Compose-UI mode must use standard circular-arc corners (p = 2.0)"
            );
        }

        // Toggle back to Iguanodon (default)
        harness.click_node(RENDERER_BTN);
        assert_eq!(harness.app.renderer_backend, RendererBackend::Iguanodon);
    }

    #[test]
    fn test_framerate_limiter_radio_buttons_and_eco_30fps_cap() {
        let mut harness = IguanodonTestHarness::new(1280.0, 800.0);
        assert_eq!(harness.app.frame_rate_limit, FrameRateLimit::Fps120);
        assert_eq!(harness.app.effective_frame_rate_limit(), FrameRateLimit::Fps120);
        assert_eq!(harness.app.effective_target_fps(), Some(120));

        // Click each of the 8 radio buttons inside FPS_LIMIT_RADIO_GROUP (2 rows x 4 cols)
        let r = harness.app.layout.bounds(FPS_LIMIT_RADIO_GROUP).unwrap();
        let pad_x = 6.0_f32;
        let pad_y = 4.0_f32;
        let cell_w = (r.width - pad_x * 2.0) / 4.0;
        let cell_h = (r.height - pad_y * 2.0) / 2.0;

        let expected = [
            (FrameRateLimit::Fps15, Some(15)),
            (FrameRateLimit::Fps30, Some(30)),
            (FrameRateLimit::Fps45, Some(45)),
            (FrameRateLimit::Fps60, Some(60)),
            (FrameRateLimit::Fps75, Some(75)),
            (FrameRateLimit::Fps90, Some(90)),
            (FrameRateLimit::Fps120, Some(120)),
            (FrameRateLimit::Unlimited, None),
        ];

        for (idx, &(preset, expected_fps)) in expected.iter().enumerate() {
            let col = idx % 4;
            let row = idx / 4;
            let click_pt = Point::new(
                r.x + pad_x + (col as f32 + 0.5) * cell_w,
                r.y + pad_y + (row as f32 + 0.5) * cell_h,
            );
            harness.on_pointer_down(click_pt, false);
            harness.on_pointer_up(click_pt);
            assert_eq!(harness.app.frame_rate_limit, preset);
            assert_eq!(harness.app.effective_frame_rate_limit(), preset);
            assert_eq!(harness.app.effective_target_fps(), expected_fps);
        }

        // Now enable Eco mode (PowerMode::PowerSaving) and verify that:
        // - Unlimited, 120, 90, 75, 60, 45, and 30 are all capped at 30 FPS
        // - 15 FPS remains 15 FPS
        harness.click_node(POWER_BTN);
        assert_eq!(harness.app.power_mode, PowerMode::PowerSaving);
        for &preset in &[
            FrameRateLimit::Unlimited,
            FrameRateLimit::Fps120,
            FrameRateLimit::Fps90,
            FrameRateLimit::Fps75,
            FrameRateLimit::Fps60,
            FrameRateLimit::Fps45,
            FrameRateLimit::Fps30,
        ] {
            harness.app.set_frame_rate_limit(preset);
            assert_eq!(harness.app.effective_frame_rate_limit(), FrameRateLimit::Fps30);
            assert_eq!(harness.app.effective_target_fps(), Some(30));
            assert!((harness.app.target_frame_interval_sec() - (1.0 / 30.0)).abs() < 1e-4);
        }

        harness.app.set_frame_rate_limit(FrameRateLimit::Fps15);
        assert_eq!(harness.app.effective_frame_rate_limit(), FrameRateLimit::Fps15);
        assert_eq!(harness.app.effective_target_fps(), Some(15));
        assert!((harness.app.target_frame_interval_sec() - (1.0 / 15.0)).abs() < 1e-4);
    }

    #[test]
    fn test_iguanodon_default_theme_red_jellyfish_fiery_borders_and_smoking_buttons() {
        let mut harness = IguanodonTestHarness::new(1280.0, 800.0);
        // 1. Default theme is IguanodonDefault
        assert_eq!(harness.app.active_theme_id, ThemeId::IguanodonDefault);
        assert_eq!(harness.app.current_theme.id, ThemeId::IguanodonDefault);

        // 2. Red-themed Electric Jellyfish background (red > blue)
        let bg_col = iguanodon_shaders::evaluate_electric_jellyfish_backdrop(
            0.5, 0.5, 1280.0, 800.0, 1.0, true,
        );
        assert!(bg_col.r > bg_col.b, "Default Electric Jellyfish background must be red-themed");

        // 3. Default borders include PulsingFieryBorder
        let base_instances = harness.app.build_sdf_instances();
        let has_pulsing_fiery = base_instances.iter().any(|inst| {
            let (_, border_eff) = iguanodon_shaders::unpack_material_and_border(inst.params[3]);
            border_eff == BorderShaderEffect::PulsingFieryBorder
        });
        assert!(has_pulsing_fiery, "Default borders should use gentle pulsing/rotating fiery colours");

        // 4. Clicking a jiggly button initiates rising smoke that continues rising even after release,
        // while keeping the button's own border completely intact (no border swap in/out).
        harness.click_node(PRIMARY_BTN);
        assert_eq!(harness.app.last_pressed_button, Some(PRIMARY_BTN));
        assert!(harness.app.button_jello_spring.value > 0.9);
        assert!(harness.app.smoking_buttons.contains_key(&PRIMARY_BTN));
        let smoking_instances = harness.app.build_sdf_instances();
        let has_rising_smoke_plume = smoking_instances.iter().any(|inst| {
            let (mat, border_eff) = iguanodon_shaders::unpack_material_and_border(inst.params[3]);
            mat == ShaderMaterialId::GentleSmoke as u32
                && border_eff == BorderShaderEffect::None
                && inst.params[0] == 0.0
        });
        assert!(
            has_rising_smoke_plume,
            "Clicked button should initiate a borderless rising smoke plume"
        );

        // Advance 120 frames (1 full second after click release) and verify the smoke is still rising
        // and its plume alpha has grown from initial click to full steady rising smoke!
        harness.advance_frames(120);
        let after_release_instances = harness.app.build_sdf_instances();
        let steady_plume = after_release_instances.iter().find(|inst| {
            let (mat, border_eff) = iguanodon_shaders::unpack_material_and_border(inst.params[3]);
            mat == ShaderMaterialId::GentleSmoke as u32
                && border_eff == BorderShaderEffect::None
                && inst.params[0] == 0.0
        });
        assert!(
            steady_plume.is_some(),
            "Smoke plume must continue rising after button release"
        );
        assert!(
            steady_plume.unwrap().fill_color_start[3] > 0.35,
            "Smoke plume should smoothly build up as it rises after button click"
        );

        // 5. Scrolling within a list automatically triggers a bounce overshoot
        harness.scroll_node(LAZY_COLUMN, 60.0);
        assert!(harness.app.lazy_overscroll_spring.value.abs() > 2.0);
    }

    #[test]
    fn test_per_page_swallow_anchoring_and_boundary_crossing() {
        let mut scene = ApplierSceneGraph::new();
        scene.transparent_backdrop = true;
        let vp = Rect::new(0.0, 0.0, 540.0, 1160.0);
        let theme = ThemeDescriptor::iguanodon_default();

        // Start on Page 0 (`page_index = 0, is_current = true`) during active episode 0 (`t = 3.0s`)
        scene.insert_child(1, 0, 200, 1);
        {
            let p0 = scene.ensure_node(200, 1);
            p0.layout.width = 540.0;
            p0.layout.height = 1160.0;
            p0.visual.border_rgba = pack_swallow_page_meta(0, true);
            p0.shader.shader_id = ShaderMaterialId::GlobalSwallows as u8;
            p0.shader.p0 = 0.50;
            p0.shader.p1 = 0.45;
            p0.shader.p2 = 0.55;
            p0.shader.p3 = 1.15;
        }
        scene.recompute_layout(540.0, 1160.0);
        scene.shader_time_sec = 3.0;
        scene.step_animations(0.016);
        assert_eq!(scene.swallow_episode_anchor, Some((0, 0)));

        let (p0_instances, _) = scene.build_gpu_instances(vp, &theme);
        assert!(
            !p0_instances.is_empty(),
            "Page 0 should emit pinned swallow quads during episode 0"
        );

        // Now user switches to Page 2 (`page_index = 2, is_current = true`) while episode 0 is still active (`t = 3.2s`):
        // `swallow_episode_anchor` must remain locked on `(0, 0)`, leaving Page 2 empty sky!
        scene.remove_children(1, 0, 1);
        scene.insert_child(1, 0, 202, 1);
        {
            let p2 = scene.ensure_node(202, 1);
            p2.layout.width = 540.0;
            p2.layout.height = 1160.0;
            p2.visual.border_rgba = pack_swallow_page_meta(2, true);
            p2.shader.shader_id = ShaderMaterialId::GlobalSwallows as u8;
            p2.shader.p0 = 0.50;
            p2.shader.p1 = 0.45;
            p2.shader.p2 = 0.55;
            p2.shader.p3 = 1.15;
        }
        scene.recompute_layout(540.0, 1160.0);
        scene.shader_time_sec = 3.2;
        scene.step_animations(0.016);
        assert_eq!(
            scene.swallow_episode_anchor,
            Some((0, 0)),
            "Active swallow episode must stay anchored to Page 0 after user switches to Page 2"
        );
        let (p2_instances, _) = scene.build_gpu_instances(vp, &theme);
        assert!(
            p2_instances.is_empty(),
            "New Page 2 should be empty sky while episode 0 is wheeling on Page 0"
        );

        // Once the next flock episode (episode 1) starts while user is on Page 2, it anchors to Page 2!
        let sw_p = iguanodon_shaders::swallows::SwallowParams {
            speed: 0.50,
            flock_density: 0.45,
            frequency: 0.55,
            bird_count_scale: 1.15,
        };
        let cycle = iguanodon_shaders::swallows::flock_pass_duration_seconds(sw_p.speed)
            + iguanodon_shaders::swallows::flock_gap_seconds(sw_p.frequency);
        scene.shader_time_sec = cycle + 2.0;
        scene.step_animations(0.016);
        assert_eq!(
            scene.swallow_episode_anchor,
            Some((1, 2)),
            "Next swallow episode must anchor onto whichever page the user is viewing (Page 2)"
        );
        let (p2_ep1_instances, _) = scene.build_gpu_instances(vp, &theme);
        assert!(!p2_ep1_instances.is_empty());
    }

    #[test]
    fn test_dynamic_image_atlas_dirty_subrects() {
        let mut atlas = DynamicImageAtlas::default();
        assert_eq!(atlas.width, 2048);
        assert_eq!(atlas.height, 2048);
        assert!(!atlas.dirty);
        assert!(!atlas.full_reupload_needed);
        assert!(atlas.dirty_rects.is_empty());

        let icon_a = vec![200_u8; 64 * 64 * 4];
        let hash_a = DynamicImageAtlas::hash_rgba(64, 64, &icon_a);
        let uv_a = atlas.ensure_packed(hash_a, 64, 64, &icon_a);
        assert!(uv_a.is_some());
        assert!(atlas.dirty);
        assert!(!atlas.full_reupload_needed);
        assert_eq!(atlas.dirty_rects, vec![[2, 2, 64, 64]]);

        let icon_b = vec![120_u8; 48 * 48 * 4];
        let hash_b = DynamicImageAtlas::hash_rgba(48, 48, &icon_b);
        let uv_b = atlas.ensure_packed(hash_b, 48, 48, &icon_b);
        assert!(uv_b.is_some());
        assert!(!atlas.full_reupload_needed);
        assert_eq!(atlas.dirty_rects, vec![[2, 2, 64, 64], [68, 2, 48, 48]]);

        // Re-requesting an already-packed hash must NOT append duplicate dirty sub-rectangles
        let _ = atlas.ensure_packed(hash_a, 64, 64, &icon_a);
        assert_eq!(atlas.dirty_rects.len(), 2);

        // Simulate frame consumption
        atlas.dirty = false;
        atlas.dirty_rects.clear();

        // Trigger grow_atlas() on a compact 128x128 sheet and verify full_reupload_needed == true
        let mut small_atlas = DynamicImageAtlas::new(128, 128);
        for idx in 0..8_u8 {
            let mut tile = vec![idx.wrapping_mul(29); 64 * 64 * 4];
            tile[0] = idx;
            let h = DynamicImageAtlas::hash_rgba(64, 64, &tile) ^ (idx as u64);
            let _ = small_atlas.ensure_packed(h, 64, 64, &tile);
        }
        assert_eq!(small_atlas.width, 2048);
        assert_eq!(small_atlas.height, 2048);
        assert_eq!(small_atlas.entries.len(), 8);
        assert!(small_atlas.dirty);
        assert!(
            small_atlas.full_reupload_needed,
            "grow_atlas() must mark full_reupload_needed = true"
        );

        // Verify 260 HiDPI 112x112 app icons pack inside the default 2048x2048 atlas with ZERO full reuploads,
        // and 310 icons seamlessly grow to 4096x4096 without clearing prior entries.
        let mut launcher_atlas = DynamicImageAtlas::default();
        let sample_icon = vec![200_u8; 112 * 112 * 4];
        for idx in 0..260_u64 {
            let h = 0x9E37_79B9_7F4A_7C15_u64.wrapping_mul(idx + 1);
            assert!(launcher_atlas.ensure_packed(h, 112, 112, &sample_icon).is_some());
        }
        assert_eq!(launcher_atlas.width, 2048);
        assert!(!launcher_atlas.full_reupload_needed);
        assert_eq!(launcher_atlas.entries.len(), 260);

        for idx in 260..310_u64 {
            let h = 0x9E37_79B9_7F4A_7C15_u64.wrapping_mul(idx + 1);
            assert!(launcher_atlas.ensure_packed(h, 112, 112, &sample_icon).is_some());
        }
        assert_eq!(launcher_atlas.width, 4096);
        assert!(launcher_atlas.full_reupload_needed);
        assert_eq!(launcher_atlas.entries.len(), 310);
    }
}
