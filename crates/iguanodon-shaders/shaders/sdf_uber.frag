// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
#version 450
#extension GL_EXT_control_flow_attributes : enable

// Reference full-catalog fragment composition (#include-backed; runtime Vulkan uses
// dedicated per-effect pipelines `sdf_fast_ui.frag` + `fx_*.frag` for low VGPR pressure).
#include "include/fx_common.glsl"
#include "include/fx_fire_lib.glsl"
#include "include/fx_electric_jellyfish_lib.glsl"
#include "include/fx_aurora_lib.glsl"
#include "include/fx_translucent_jellyfish_lib.glsl"
#include "include/fx_raindrops_lib.glsl"
#include "include/fx_fog_lib.glsl"
#include "include/fx_rising_smoke_lib.glsl"
#include "include/fx_candlelight_lib.glsl"
#include "include/fx_monarchs_lib.glsl"
#include "include/fx_fireflies_lib.glsl"
#include "include/fx_snowflakes_lib.glsl"
#include "include/fx_swallows_lib.glsl"
#include "include/fx_hearts_lib.glsl"
#include "include/fx_frost_lib.glsl"
#include "include/fx_herd_tracks_dust_lib.glsl"
#include "include/fx_herd_critters_lib.glsl"

vec4 evaluate_herd_quad_instance(vec2 px, SdfInstance inst) {
    if (abs(inst.shadow_color.w - 28.0) > 0.5) {
        return vec4(0.0);
    }
    int sub_kind = int(floor(inst.shadow_color.z + 0.5));
    if (sub_kind == 1) {
        return herd_eval_track_quad(px, inst);
    } else if (sub_kind == 2) {
        return herd_eval_dust_quad(px, inst);
    } else {
        return herd_eval_critter_quad(px, inst);
    }
}

void main() {
    SdfInstance inst = u_instances.instances[v_inst_idx];
    uint raw_mat = uint(floor(inst.params.w + 0.001));
    uint mat = raw_mat % 100u;
    uint border_fx = (raw_mat / 100u) % 10u;

    // 1. GPU Glyph Atlas Quad (mat == 14)
    if (mat == 14u) {
        if (v_px.x < inst.clip_rect.x || v_px.y < inst.clip_rect.y ||
            v_px.x > inst.clip_rect.x + inst.clip_rect.z ||
            v_px.y > inst.clip_rect.y + inst.clip_rect.w) {
            out_color = vec4(0.0);
            return;
        }
        vec2 uv = clamp((v_px - inst.rect.xy) / max(inst.rect.zw, vec2(1.0)), 0.0, 1.0);
        vec2 atlas_uv = mix(inst.corner_radii.xy, inst.corner_radii.zw, uv);
        float cov = texture(u_glyph_atlas, atlas_uv).r;
        if (cov <= 0.01) {
            out_color = vec4(0.0);
            return;
        }
        out_color = vec4(inst.fill_color_start.rgb, inst.fill_color_start.a * cov);
        return;
    }

    // 2. Scissor clip check (expanding for fire/smoke/glowbar/icon-effect border halos when clip_rect == rect)
    vec2 c_min = inst.clip_rect.xy;
    vec2 c_max = inst.clip_rect.xy + inst.clip_rect.zw;
    bool clip_is_self =
        abs(inst.clip_rect.x - inst.rect.x) < 1.0 &&
        abs(inst.clip_rect.y - inst.rect.y) < 1.0 &&
        abs(inst.clip_rect.z - inst.rect.z) < 1.0 &&
        abs(inst.clip_rect.w - inst.rect.w) < 1.0;
    bool is_theme_ctrl_clip = (border_fx == 0u && mat != 2u && inst.params.x > 0.0
        && inst.border_color.r > 0.80 && inst.border_color.g < 0.22 && inst.border_color.b < 0.22);
    if (clip_is_self && ((border_fx >= 1u && border_fx <= 6u) || mat == 2u || mat == 5u || mat == 7u || mat == 10u)) {
        bool rises_up = (border_fx == 1u || border_fx == 2u || mat == 2u || mat == 7u);
        c_min.x -= 52.0;
        c_min.y -= (rises_up ? 156.0 : 52.0);
        c_max += vec2(52.0);
    } else if (clip_is_self && is_theme_ctrl_clip) {
        c_min.x -= 24.0;
        c_min.y -= 28.0;
        c_max += vec2(24.0);
    }
    if (v_px.x < c_min.x || v_px.y < c_min.y || v_px.x > c_max.x || v_px.y > c_max.y) {
        out_color = vec4(0.0);
        return;
    }

    float px = v_px.x;
    float py = v_px.y;
    float cx = inst.rect.x + inst.rect.z * 0.5;
    float cy = inst.rect.y + inst.rect.w * 0.5;
    float border_w = inst.params.x;
    float shadow_blur = inst.params.y;
    vec4 shape_radii = (mat == 15u) ? vec4(inst.fill_color_end.x) : ((mat >= 23u && mat <= 28u) ? vec4(0.0) : inst.corner_radii);
    float dist = eval_sdf_shape(v_px, inst.rect, shape_radii, inst.params.z);
    vec2 raw_uv = (v_px - inst.rect.xy) / max(inst.rect.zw, vec2(1.0));
    vec2 uv = clamp(raw_uv, 0.0, 1.0);
    float uv_x = uv.x;
    float uv_y = uv.y;
    float t_sec = pc.time_sec;

    bool has_smoke_border = (border_fx == 2u);
    bool has_prismatic_border = (border_fx == 4u);
    bool has_candle_border = (border_fx == 5u);
    bool has_frost_border = (border_fx == 6u);
    bool is_theme_control_fire = (!has_smoke_border && !has_prismatic_border && !has_candle_border
        && !has_frost_border && border_fx == 0u && mat != 2u && border_w > 0.0
        && (mat == 5u || (inst.border_color.r > 0.80 && inst.border_color.g < 0.22 && inst.border_color.b < 0.22)));
    bool has_fire_border = (border_fx == 1u) || (mat == 2u) || is_theme_control_fire;
    bool has_pulsing_fiery_border = (border_fx == 3u)
        || (!has_smoke_border && !has_fire_border && !has_prismatic_border && !has_candle_border && !has_frost_border && border_w > 0.0 && mat != 0u);

    float glow_gain = 0.80;
    float dist_gain = 0.50;
    float bright_gain = 0.50;
    if (mat == 15u) {
        glow_gain = (inst.fill_color_end.z > 0.01)
            ? clamp(inst.fill_color_end.z, 0.08, 1.15)
            : 0.75;
        dist_gain = (inst.fill_color_end.w > 0.01)
            ? clamp(inst.fill_color_end.w, 0.08, 1.15)
            : 0.50;
        if (abs(inst.border_color.r - 0.25) < 0.06 && abs(inst.border_color.b - 0.75) < 0.06) {
            bright_gain = clamp(inst.border_color.g, 0.08, 1.05);
        }
    } else if ((border_fx >= 1u && border_fx <= 6u) || mat == 10u || has_fire_border || has_pulsing_fiery_border) {
        glow_gain = (inst.border_color.a > 0.01)
            ? clamp(inst.border_color.a, 0.08, 1.15)
            : 0.75;
        if (mat < 14u) {
            if (inst.corner_radii.w < -0.01) {
                dist_gain = clamp(-inst.corner_radii.w, 0.08, 1.15);
            }
            if (inst.corner_radii.z < -0.01) {
                bright_gain = clamp(-inst.corner_radii.z, 0.08, 1.05);
            }
        }
    } else if (mat == 2u || mat == 7u) {
        glow_gain = (inst.border_color.a > 0.01 && border_w > 0.01)
            ? clamp(inst.border_color.a, 0.08, 1.15)
            : 0.82;
        if (inst.corner_radii.w < -0.01) {
            dist_gain = clamp(-inst.corner_radii.w, 0.08, 1.15);
        }
        if (inst.corner_radii.z < -0.01) {
            bright_gain = clamp(-inst.corner_radii.z, 0.08, 1.05);
        }
    }
    float dist_t = clamp((dist_gain - 0.10) / 0.90, 0.0, 1.0);
    // At minimum distance (10%), fire & surface border reach drops very low and barely visible;
    // at high distance (100%), flames reach vertically in a slender candle-tapered spire.
    float reach_mul = (mat < 14u || has_fire_border)
        ? (0.025 + 0.895 * pow(dist_t, 0.90))
        : (0.55 + 0.90 * dist_gain);
    float ctrl_reach_mul = 0.018 + 0.830 * pow(dist_t, 0.96);
    float fire_min_dist_vis = mix(0.20, 1.00, smoothstep(0.0, 0.22, dist_t));
    float fire_int_t = clamp((glow_gain - 0.10) / 0.90, 0.0, 1.0);
    float fire_int_curve = smoothstep(0.0, 0.58, fire_int_t) * 0.78 + 0.22 * fire_int_t;
    float fire_alpha_scale = mix(0.10, 1.00, fire_int_curve) * fire_min_dist_vis;
    float other_bright_mul = (bright_gain <= 0.50)
        ? mix(0.64, 1.00, clamp((bright_gain - 0.10) / 0.40, 0.0, 1.0))
        : mix(1.00, 1.32, clamp((bright_gain - 0.50) / 0.50, 0.0, 1.0));

    // 3. Outside the SDF boundary: analytic drop shadow + optional external fire/smoke/candle/aura/frost corona
    float px_scale = max(pc.pixel_scale, 1.0);
    if (dist * px_scale > 0.5) {
        vec4 sh_col = vec4(inst.shadow_color.rgb, 1.0);
        float sh_alpha = 0.0;
        if (shadow_blur > 0.5 && dist < shadow_blur * 2.0) {
            float t = 1.0 - (dist / (shadow_blur * 2.0));
            sh_alpha = clamp(t * t * inst.shadow_color.a, 0.0, 1.0);
        }

        float half_w = max(inst.rect.z * 0.5, 6.0);
        float above_y = max(inst.rect.y - py, 0.0);

        if ((has_smoke_border || mat == 7u) && dist < 122.0) {
            // Tall buoyant rising smoke chimney: billows upward while keeping sides/bottom compact
            float icon_phase = inst.rect.x * 0.037 + inst.rect.y * 0.053;
            float curl_px = sin(t_sec * 1.05 - above_y * 0.055 + icon_phase) * min(above_y * 0.22, 11.0);
            float dx_plume = max(abs((px + curl_px) - cx) - half_w * 0.92, 0.0);
            float col_mask = clamp(1.0 - dx_plume / 16.0, 0.0, 1.0);
            float upward_bias = smoothstep(0.85, -0.04, raw_uv.y) * col_mask;
            float smoke_init = (mat == 7u && border_w <= 0.01)
                ? clamp(inst.fill_color_start.a / 0.42, 0.0, 1.0)
                : 1.0;
            float reach = (8.0 + 80.0 * upward_bias) * reach_mul * smoke_init * (0.72 + 0.28 * glow_gain);
            if (dist < reach && smoke_init > 0.01) {
                float drift = sin(t_sec * 0.95 - raw_uv.y * 2.6 + icon_phase) * (0.20 + 0.30 * upward_bias);
                float nx = (px - inst.rect.x + curl_px * 0.45) * 0.026 + drift + icon_phase * 0.2;
                float ny = (py - inst.rect.y) * 0.021 + t_sec * 0.54;
                float falloff = pow(clamp(1.0 - dist / max(reach, 1e-3), 0.0, 1.0), 1.18);
                float fbm_s = sample_warped_fire(nx, ny);
                float fbm_fine = sample_turbulence(nx * 1.75 + 2.3, ny * 1.55 + t_sec * 0.26);
                float plume_n = fbm_s * 0.72 + fbm_fine * 0.34;
                float threshold = 0.14 + 0.14 * (1.0 - falloff);
                float wisp = clamp((plume_n - threshold) * 1.52, 0.0, 1.0);
                float mist_a = clamp(
                    wisp * falloff * (0.36 + 0.64 * upward_bias) * 0.92 * smoke_init * glow_gain,
                    0.0,
                    0.92
                );
                if (mist_a > 0.008) {
                    vec3 smoke_rgb = clamp(mix(vec3(0.56, 0.63, 0.74), vec3(0.91, 0.96, 1.00), clamp(plume_n * 0.85 + 0.15, 0.0, 1.0)) * other_bright_mul, 0.0, 1.0);
                    vec4 mist_c = vec4(smoke_rgb, 1.0);
                    float combined = sh_alpha * (1.0 - mist_a) + mist_a;
                    sh_col = mix(sh_col, mist_c, clamp(mist_a / max(combined, 1e-4), 0.0, 1.0));
                    sh_alpha = clamp(combined, 0.0, 1.0);
                }
            }
        } else if (has_fire_border && dist < 152.0) {
            // Multi-tongued dancing flames with deep U-shaped valleys, S-curve wave motion, folded glowing sheets,
            // forked twin ribbons, and razor-sharp narrowing tips.
            float fire_reach_mul = 0.024 + 0.976 * pow(dist_t, 0.84);
            float ctrl_fire_mul = 0.016 + 0.940 * pow(dist_t, 0.94);
            float wind = 0.0;
            // Scroll-invariant per-icon/per-shape seed (uses permanent IconAtlas tile UV for icons, intrinsic size for bars/controls)
            int seed_x = (mat == 8u)
                ? int(floor(inst.corner_radii.x * 4096.0 + 0.5))
                : int(floor(inst.rect.z * 0.75 + 0.5));
            int seed_y = (mat == 8u)
                ? int(floor(inst.corner_radii.y * 4096.0 + 0.5))
                : int(floor(inst.rect.w * 0.75 + abs(inst.corner_radii.x) * 3.0 + 0.5));

            // 1. Tight incandescent rim hug (`<= 3px`) anchoring the fuel bed without smudging or bulging horizontally
            float rim_reach = (is_theme_control_fire ? (1.35 * ctrl_fire_mul) : (2.85 * fire_reach_mul))
                * (0.85 + 0.15 * fire_int_t);
            if (dist < rim_reach && rim_reach > 0.25) {
                float rim_falloff = pow(clamp(1.0 - dist / rim_reach, 0.0, 1.0), 1.65);
                float top_bias = 1.0 - smoothstep(-0.05, 0.55, raw_uv.y);
                float r_turb = sample_turbulence(
                    (px - inst.rect.x) * 0.032 + float(seed_x) * 0.7,
                    (py - inst.rect.y) * 0.032 + t_sec * 0.95 + float(seed_y) * 0.7
                );
                vec3 rim_rgb = eval_complex_fire_palette(
                    0.38 + 0.34 * rim_falloff + 0.18 * top_bias,
                    r_turb,
                    0.12 * (1.0 - rim_falloff),
                    rim_falloff * (0.22 + 0.38 * top_bias),
                    bright_gain,
                    glow_gain
                );
                float rim_a = clamp(rim_falloff * (0.34 + 0.30 * top_bias) * fire_alpha_scale, 0.0, 0.68);
                if (rim_a > 0.004) {
                    float combined_r = sh_alpha * (1.0 - rim_a) + rim_a;
                    sh_col = mix(sh_col, vec4(rim_rgb, 1.0), clamp(rim_a / max(combined_r, 1e-4), 0.0, 1.0));
                    sh_alpha = clamp(combined_r, 0.0, 1.0);
                }
            }

            // 2. Dancing vertical flame tongues adapting to the exact upper SDF contour (polygons, circles, chamfers, squircles, bars)
            vec2 flame_spans = eval_shape_flame_spans(inst.rect, shape_radii, inst.params.z);
            float shape_half_w = flame_spans.x;
            float side_limit = (inst.params.z >= 5.5) ? max(shape_half_w - 0.8, 4.0) : (shape_half_w + 1.0);
            float side_excess = max(abs(px - cx) - side_limit, 0.0);
            float side_guard = clamp(1.0 - side_excess / 2.2, 0.0, 1.0);
            if (side_guard > 0.002 && py <= cy + 2.0) {
                float aspect = inst.rect.z / max(inst.rect.w, 1.0);
                float wide_shape = smoothstep(1.35, 2.50, aspect);
                float r_top = clamp(
                    max(abs(shape_radii.x), abs(shape_radii.y)),
                    1.0,
                    min(half_w, inst.rect.w * 0.5)
                );
                float icon_deck = flame_spans.y;
                float bar_deck = max(shape_half_w - min(r_top * 0.76, 18.0), 4.0);
                float deck_half_w = mix(icon_deck, bar_deck, wide_shape);

                float y_surf = eval_shape_top_y(px, inst.rect, shape_radii, inst.params.z);
                // Sink 0.60px into the anti-aliased SDF edge so angled polygon slopes (e.g. 30-deg Hexagon roof) weld gap-free
                float seam_sink = (inst.params.z >= 5.5) ? 0.65 : 0.30;
                float y_up = (y_surf + seam_sink) - py;

                float max_flame_h = (is_theme_control_fire
                    ? (17.5 * ctrl_fire_mul)
                    : (110.0 * fire_reach_mul)) * (0.92 + 0.08 * fire_int_t);

                vec4 tongues = evaluate_dancing_flame_tongues(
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
                    is_theme_control_fire
                );
                float tongue_a = tongues.a * side_guard;
                if (tongue_a > 0.003) {
                    float combined_t = sh_alpha * (1.0 - tongue_a) + tongue_a;
                    sh_col = mix(sh_col, vec4(tongues.rgb, 1.0), clamp(tongue_a / max(combined_t, 1e-4), 0.0, 1.0));
                    sh_alpha = clamp(combined_t, 0.0, 1.0);
                }
            }
        } else if ((has_prismatic_border || mat == 10u) && dist < 32.0) {
            float reach = (has_prismatic_border ? 15.5 : 11.5) * reach_mul * (0.72 + 0.28 * glow_gain);
            if (dist < reach) {
                float hue = fract(t_sec * 0.085 + uv_x * 0.38 + (inst.rect.x + inst.rect.y) * 0.0012);
                vec4 glow_c = vec4(clamp(color_cycling_spectrum(hue).rgb * other_bright_mul, 0.0, 1.0), 1.0);
                float falloff = clamp(1.0 - dist / max(reach, 1e-3), 0.0, 1.0);
                float bloom_a = clamp(falloff * falloff * 0.74 * glow_gain, 0.0, 1.0);
                float combined = sh_alpha * (1.0 - bloom_a) + bloom_a;
                if (combined > 1e-4) {
                    sh_col = mix(sh_col, glow_c, clamp(bloom_a / combined, 0.0, 1.0));
                    sh_alpha = clamp(combined, 0.0, 1.0);
                }
            }
        } else if (has_candle_border && dist < 40.0) {
            float phase = inst.rect.x * 0.041 + inst.rect.y * 0.029;
            float flicker = 0.80 + 0.13 * sin(t_sec * 6.8 + phase) + 0.07 * cos(t_sec * 13.9 + phase * 1.7);
            float top_bias = smoothstep(1.05, -0.25, raw_uv.y);
            float reach = (9.5 + 11.5 * top_bias) * reach_mul * flicker * (0.72 + 0.28 * glow_gain);
            if (dist < reach) {
                float falloff = clamp(1.0 - dist / max(reach, 1.0), 0.0, 1.0);
                vec3 candle_rgb = clamp(mix(vec3(0.95, 0.45, 0.08), vec3(1.00, 0.86, 0.46), falloff) * other_bright_mul, 0.0, 1.0);
                float ca = clamp(falloff * falloff * 0.74 * flicker * glow_gain, 0.0, 1.0);
                float combined = sh_alpha * (1.0 - ca) + ca;
                sh_col = mix(sh_col, vec4(candle_rgb, 1.0), clamp(ca / max(combined, 1e-4), 0.0, 1.0));
                sh_alpha = clamp(combined, 0.0, 1.0);
            }
        } else if (has_frost_border && dist < 48.0) {
            // Calibrated so middle settings (~45-50% distance & intensity) sit at the previous max
            // (~18px reach, ~1.0x intensity), while higher settings reach up to ~43px in organic icy rime plumes.
            float frost_int = glow_gain * 2.25;
            float hi_int = clamp((frost_int - 1.0) / 1.25, 0.0, 1.0);
            float hi_dist = clamp((dist_gain - 0.50) * 2.0, 0.0, 1.0);
            float base_reach = (dist_gain <= 0.50)
                ? mix(6.0, 18.0, clamp(dist_gain * 2.0, 0.0, 1.0))
                : mix(18.0, 40.5, hi_dist);
            float fbm_ice = sample_turbulence(px * 0.045 + t_sec * 0.06, py * 0.045 - t_sec * 0.05);
            float fbm_rime = sample_turbulence(px * 0.105 - t_sec * 0.04, py * 0.105 + t_sec * 0.035);
            float plume_mod = clamp(0.82 + 0.30 * fbm_ice + 0.12 * (fbm_rime - 0.5), 0.78, 1.15);
            float reach = min(base_reach * mix(1.0, plume_mod, hi_dist), 47.0);
            if (dist < reach) {
                float shimmer = 0.78 + 0.22 * sin(t_sec * 1.85 + px * 0.10 + py * 0.085);
                float falloff = clamp(1.0 - dist / max(reach, 1e-3), 0.0, 1.0);
                float tip_taper = smoothstep(0.0, 0.12, falloff);
                float shaped_falloff = pow(falloff, mix(1.68, 0.98, hi_int)) * tip_taper;
                float crystal_facets = smoothstep(0.45, 0.82, fbm_rime) * hi_int * 0.38;
                float ice_a = clamp(
                    shaped_falloff * ((0.42 + 0.48 * fbm_ice) * shimmer * frost_int + crystal_facets),
                    0.0,
                    mix(0.84, 0.97, hi_int)
                );
                if (ice_a > 0.006) {
                    vec3 classic_ice = vec3(0.76, 0.94, 1.00);
                    vec3 glacial_ice = mix(
                        vec3(0.36, 0.78, 0.99),
                        vec3(0.97, 0.99, 1.00),
                        clamp(falloff * 0.56 + fbm_rime * 0.54, 0.0, 1.0)
                    );
                    vec4 ice_c = vec4(clamp(mix(classic_ice, glacial_ice, hi_int * 0.88) * other_bright_mul, 0.0, 1.0), 1.0);
                    float combined = sh_alpha * (1.0 - ice_a) + ice_a;
                    sh_col = mix(sh_col, ice_c, clamp(ice_a / max(combined, 1e-4), 0.0, 1.0));
                    sh_alpha = clamp(combined, 0.0, 1.0);
                }
            }
        }

        out_color = (sh_alpha <= 0.002)
            ? vec4(0.0)
            : vec4(clamp(sh_col.rgb, 0.0, 1.0), sh_alpha);
        return;
    }

    // 4. Inside shape or on anti-aliased edge
    vec4 start_c = inst.fill_color_start;
    vec4 end_c = inst.fill_color_end;
    vec4 fill = mix(start_c, end_c, uv_y);

    if (mat == 1u) {
        // FrostedGlass
        float grain = (sample_turbulence(px * 0.12 + t_sec * 0.35, py * 0.12) - 0.5) * 0.035;
        float o = 1.0 - uv_y;
        float sheen = o * o * o * 0.08;
        float eff_a = (fill.a >= 0.999) ? 0.78 : clamp(fill.a, 0.03, 0.96);
        fill = vec4(
            clamp(fill.r + grain + sheen, 0.0, 1.0),
            clamp(fill.g + grain + sheen, 0.0, 1.0),
            clamp(fill.b + grain + sheen * 1.2, 0.0, 1.0),
            eff_a
        );
    } else if (mat == 2u) {
        float wind = clamp((px - pc.pointer.x) * 0.0012, -0.14, 0.14);
        if (border_fx == 1u) {
            // Modifier.fireBorder on glass cards: subtle warm ember glass sheen near edges
            float nx = (px - inst.rect.x) * 0.016 + wind * (1.0 - uv_y);
            float ny = (py - inst.rect.y) * 0.018 + t_sec * 0.48;
            float turb = sample_turbulence(nx, ny);
            float warp = sample_warped_fire(nx * 0.70, ny * 0.70);
            float ridge = 1.0 - abs(2.0 * warp - 1.0);
            float rim_t = clamp(1.0 - clamp(-dist * (1.0 / 20.0), 0.0, 1.0), 0.0, 1.0);
            float rim_factor = rim_t * rim_t;
            float body_heat = clamp((0.24 + 0.56 * uv_y) * (0.28 + 0.54 * turb) + rim_factor * 0.28, 0.0, 0.90);
            float hl = pow(clamp(ridge * rim_t, 0.0, 1.0), 2.2) * 0.65;
            vec3 rim_ember = eval_complex_fire_palette(body_heat, turb, 0.25 * (1.0 - rim_t), hl, bright_gain, glow_gain);
            float edge_mix = clamp(0.14 + 0.54 * rim_factor, 0.0, 0.78);
            vec4 card_glass = mix(fill, vec4(rim_ember, 1.0), edge_mix * fire_alpha_scale);
            card_glass.a = clamp(max(fill.a, rim_factor * 0.66 * fire_alpha_scale), 0.06, 0.88);
            fill = card_glass;
        } else {
            // ProceduralFire (`fireEmitter` / `ObsidianNeon` backdrop): layered close-up dancing flame tongues rising from the hearth
            float y_from_bottom = max((inst.rect.y + inst.rect.w) - py, 0.0);
            float h_scale = clamp(inst.rect.w / 135.0, 0.42, 4.20);
            float scaled_px = cx + (px - cx) / h_scale;
            float scaled_y = y_from_bottom / h_scale;
            float scaled_deck = max((inst.rect.z * 0.5) / h_scale - 4.0, 8.0);
            int sx = int(floor(inst.rect.x * 0.25 + 0.5));
            int sy = int(floor(inst.rect.y * 0.25 + 0.5));

            // Velvety obsidian backdrop with subtle warm hearth radiance near the bottom
            float hearth_glow = exp(-clamp(1.0 - uv_y, 0.0, 1.0) * 3.4);
            vec3 base_obsidian = mix(vec3(0.035, 0.012, 0.014), vec3(0.22, 0.045, 0.010), hearth_glow * 0.75);

            // Background deeper amber flame curtain + foreground crisp golden-ivory flame tongues
            vec4 back_tongues = evaluate_dancing_flame_tongues(
                scaled_px + 8.5,
                cx,
                scaled_y,
                scaled_deck,
                104.0,
                1.0,
                0.75,
                max(bright_gain - 0.16, 0.10),
                glow_gain,
                0.78,
                wind,
                t_sec * 0.86 + 3.7,
                sx + 31,
                sy + 67,
                false
            );
            vec4 front_tongues = evaluate_dancing_flame_tongues(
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
                false
            );
            vec3 comp_rgb = mix(base_obsidian, back_tongues.rgb, back_tongues.a);
            comp_rgb = mix(comp_rgb, front_tongues.rgb, front_tongues.a);
            float out_a = (inst.rect.w > 180.0)
                ? clamp(max(fill.a, 0.94), 0.85, 1.0)
                : clamp(max(fill.a * 0.72, max(back_tongues.a, front_tongues.a)), 0.58, 0.95);
            fill = vec4(clamp(comp_rgb, 0.0, 1.0), out_a);
        }
    } else if (mat == 3u) {
        // WaterRipple (panoramic uv-anchored ocean caustics + pointer-reactive concentric ripple)
        float caustic_a = sin(uv_x * 16.0 + t_sec * 1.15 + cos(uv_y * 9.0 - t_sec * 0.85) * 1.4);
        float caustic_b = cos(uv_x * 23.0 - t_sec * 0.95 + sin(uv_y * 12.0 + t_sec * 0.75) * 1.2);
        float caustic = pow(clamp(0.5 + 0.28 * caustic_a + 0.22 * caustic_b, 0.0, 1.0), 2.2) * 0.18;
        fill = vec4(
            clamp(fill.r + caustic * 0.45, 0.0, 1.0),
            clamp(fill.g + caustic * 0.82, 0.0, 1.0),
            clamp(fill.b + caustic * 1.15, 0.0, 1.0),
            fill.a
        );
        float dx = px - pc.pointer.x;
        float dy = py - pc.pointer.y;
        float d_sq = dx * dx + dy * dy;
        if (d_sq < 90000.0) {
            float d_ptr = sqrt(d_sq);
            float atten = 1.0 / (1.0 + d_ptr * 0.025);
            float ripple = sin(d_ptr * 0.25 - t_sec * 4.2) * atten;
            float highlight = clamp(ripple * 0.25, -0.15, 0.25);
            fill = vec4(
                clamp(fill.r + highlight * 0.5, 0.0, 1.0),
                clamp(fill.g + highlight * 0.8, 0.0, 1.0),
                clamp(fill.b + highlight, 0.0, 1.0),
                fill.a
            );
        }
    } else if (mat == 4u) {
        // FluentRevealHighlight
        float dx = px - pc.pointer.x;
        float dy = py - pc.pointer.y;
        float d_sq = dx * dx + dy * dy;
        if (d_sq < 14400.0) {
            float radial = 1.0 - (d_sq * (1.0 / 14400.0));
            fill = mix(fill, vec4(1.0), radial * radial * 0.28);
        }
    } else if (mat == 5u) {
        // ObsidianNeonPulse
        if (border_w > 0.0 && dist > -border_w - 6.0 && !has_smoke_border) {
            float wind = clamp((px - pc.pointer.x) * 0.004, -0.3, 0.3);
            float nx = (px - inst.rect.x) * 0.045 + wind * (1.0 - uv_y);
            float ny = (py - inst.rect.y) * 0.06 + t_sec * 1.65;
            float fbm = sample_warped_fire(nx, ny);
            float rim_t = clamp(1.0 - clamp((-dist) / (border_w + 6.0), 0.0, 1.0), 0.0, 1.0);
            float temp = clamp(rim_t * (0.48 + fbm * 0.85), 0.0, 1.0);
            vec4 fire_col = blackbody_fire_color(temp);
            float prev_a = fill.a;
            fill = mix(fill, fire_col, clamp(rim_t * 0.92, 0.0, 1.0));
            fill.a = max(prev_a, rim_t * 0.95);
        }
    } else if (mat == 6u) {
        // TexturedImage + WaterRipple
        float d = distance(v_px, pc.pointer);
        float wave = sin(d * 0.11 - t_sec * 5.5) * exp(-d * 0.005);
        vec2 disp_uv = clamp(uv + vec2(wave * 0.018), 0.0, 1.0);
        vec3 tex_rgb = texture(u_showcase_tex, disp_uv).rgb;
        float spec = max(wave, 0.0) * 0.28;
        fill = vec4(clamp(tex_rgb + vec3(spec * 0.65, spec * 0.85, spec), 0.0, 1.0), fill.a);
    } else if (mat == 7u) {
        // GentleSmoke
        float sway = sin(t_sec * 0.22 + uv_y * 2.4) * 0.28;
        float nx = (px - inst.rect.x) * 0.020 + sway * (1.0 - uv_y * 0.6);
        float ny = (py - inst.rect.y) * 0.024 + t_sec * 0.32;
        float fbm = sample_warped_fire(nx, ny);
        float wisp = clamp((fbm - 0.18) * 1.25, 0.0, 1.0);
        float density = clamp(wisp * wisp * (0.48 + 0.52 * (1.0 - uv_y * 0.40)), 0.0, 0.88);
        float avg_luma = (start_c.r + start_c.g + start_c.b + end_c.r + end_c.g + end_c.b) * 0.5;
        vec4 plume_color = (avg_luma > 1.5)
            ? vec4(0.68, 0.76, 0.88, 1.0)
            : vec4(0.84, 0.90, 0.98, 1.0);
        if (border_w <= 0.01) {
            // Pure rising smoke plume overlay (e.g. initiated by clicking a button, keeping the button's own border intact)
            float smoke_init = clamp(start_c.a / 0.42, 0.0, 1.0);
            float rise_mask = smoothstep(1.0 - smoke_init * 1.15, 1.0, uv_y + smoke_init * 0.35);
            fill = vec4(plume_color.rgb, clamp(density * 0.52 * smoke_init * rise_mask, 0.0, 0.48));
        } else {
            float prev_a = fill.a;
            fill = mix(fill, plume_color, density * 0.68);
            fill.a = clamp(prev_a * 0.88 + density * 0.12, 0.38, 0.84);
        }
    } else if (mat == 8u) {
        // GentlePulsingLights
        vec2 o_pos[3] = vec2[3](
            vec2(0.24 + 0.06 * sin(t_sec * 0.20), 0.38 + 0.08 * cos(t_sec * 0.15)),
            vec2(0.54 + 0.07 * cos(t_sec * 0.18 + 1.4), 0.62 + 0.07 * sin(t_sec * 0.22)),
            vec2(0.78 + 0.05 * sin(t_sec * 0.16 + 2.8), 0.34 + 0.08 * cos(t_sec * 0.19))
        );
        float o_pulse[3] = float[3](
            0.55 + 0.45 * sin(t_sec * 0.48),
            0.55 + 0.45 * sin(t_sec * 0.42 + 2.1),
            0.55 + 0.45 * sin(t_sec * 0.52 + 4.2)
        );
        vec3 o_col[3] = vec3[3](
            vec3(1.00, 0.84, 0.42),
            vec3(0.38, 0.92, 1.00),
            vec3(0.92, 0.58, 1.00)
        );
        vec3 add_rgb = vec3(0.0);
        for (int i = 0; i < 3; ++i) {
            float dx = uv_x - o_pos[i].x;
            float dy = (uv_y - o_pos[i].y) * 0.65;
            float d_sq = dx * dx + dy * dy;
            if (d_sq < 0.22) {
                float t = 1.0 - d_sq * (1.0 / 0.22);
                float w = t * t * o_pulse[i] * 0.58;
                add_rgb += o_col[i] * w;
            }
        }
        fill = vec4(clamp(fill.rgb + add_rgb, 0.0, 1.0), clamp(fill.a, 0.42, 0.82));
    } else if (mat == 9u) {
        // ReflectiveGlass
        float ptr_parallax = clamp((pc.pointer.x - cx) * 0.0006 + (pc.pointer.y - cy) * 0.0004, -0.22, 0.22);
        float sweep = uv_x * 0.72 + uv_y * 0.44 - ptr_parallax + sin(t_sec * 0.14) * 0.09;
        float band_primary = clamp(1.0 - abs(sweep - 0.48) * 6.5, 0.0, 1.0);
        float band_secondary = clamp(1.0 - abs(sweep - 0.74) * 11.0, 0.0, 1.0);
        float spec_band = band_primary * band_primary * 0.38 + band_secondary * band_secondary * 0.22;

        float edge_t = clamp(1.0 - clamp(-dist * (1.0 / 14.0), 0.0, 1.0), 0.0, 1.0);
        float fresnel_rim = edge_t * edge_t * edge_t * 0.42;
        float o = 1.0 - uv_y;
        float top_glint = o * o * o * 0.14;
        float refl = clamp(spec_band + fresnel_rim + top_glint, 0.0, 0.78);

        vec4 sky_spec = vec4(0.92, 0.97, 1.0, 1.0);
        vec4 glass = mix(fill, sky_spec, refl);
        float base_glass_a = (fill.a >= 0.999) ? 0.78 : clamp(fill.a, 0.03, 0.95);
        glass.a = clamp(base_glass_a * 0.84 + refl * 0.18, 0.04, 0.96);
        fill = glass;
    } else if (mat == 10u) {
        // ColorCyclingGlowbar
        float hue = fract(t_sec * 0.065 + uv_x * 0.38);
        vec4 spec = color_cycling_spectrum(hue);
        float core_y = clamp(1.0 - abs(uv_y - 0.5) * 1.75, 0.0, 1.0);
        float core_boost = core_y * core_y * 0.48 * glow_gain;
        float spec_mix = clamp(0.82 * (0.28 + 0.72 * glow_gain), 0.18, 0.90);
        vec4 glow = mix(mix(fill, spec, spec_mix), vec4(1.0), core_boost);
        glow.a = (fill.a >= 0.999) ? 0.86 : clamp(fill.a, 0.05, 0.96);
        fill = glow;
    } else if (mat == 11u) {
        // FlowingGentleGradient
        vec4 grad = flowing_yellow_white_gradient(uv_x, uv_y, t_sec, start_c);
        vec4 out_c = mix(fill, grad, 0.86);
        out_c.a = (fill.a >= 0.999) ? 0.82 : clamp(fill.a, 0.05, 0.96);
        fill = out_c;
    } else if (mat == 12u) {
        // ElectricJellyfish (supports optional custom colour tint / rainbow cycle via inst.border_color)
        float avg_luma = (start_c.r + start_c.g + start_c.b + end_c.r + end_c.g + end_c.b) * 0.5;
        bool dark_theme = avg_luma < 1.5;
        vec4 jelly = evaluate_electric_jellyfish_backdrop(
            uv_x,
            uv_y,
            max(inst.rect.z, 1.0),
            max(inst.rect.w, 1.0),
            t_sec,
            dark_theme
        );
        if (inst.border_color.a > 1.25) {
            vec3 tint_rgb = (inst.border_color.a > 1.75)
                ? color_cycling_spectrum(fract(t_sec * 0.05 + uv_x * 0.25 + uv_y * 0.15)).rgb
                : inst.border_color.rgb;
            float lum = max(jelly.r, max(jelly.g, jelly.b));
            float white_core = pow(clamp((min(jelly.r, min(jelly.g, jelly.b)) - 0.12) / 0.78, 0.0, 1.0), 1.4);
            if (dark_theme) {
                jelly.rgb = mix(tint_rgb * pow(lum, 1.12) + tint_rgb * 0.05, vec3(1.0), white_core * 0.85);
            } else {
                jelly.rgb = mix(
                    mix(vec3(0.95, 0.97, 1.0), tint_rgb, clamp(1.15 - lum * 0.85, 0.25, 0.88)),
                    vec3(1.0),
                    white_core * 0.75
                );
            }
        }
        float grain = (sample_turbulence(px * 0.14 + t_sec * 0.15, py * 0.14) - 0.5) * 0.025;
        jelly.rgb = clamp(jelly.rgb + vec3(grain), 0.0, 1.0);
        jelly.a = (fill.a >= 0.999) ? 0.90 : clamp(fill.a, 0.05, 0.98);
        fill = jelly;
    } else if (mat == 13u) {
        // SubtleGlassReflection
        float ptr_parallax = clamp((pc.pointer.x - cx) * 0.00045 + (pc.pointer.y - cy) * 0.00035, -0.16, 0.16);
        float sweep = uv_x * 0.68 + uv_y * 0.42 - ptr_parallax + sin(t_sec * 0.10) * 0.06;
        float b1 = clamp(1.0 - abs(sweep - 0.46) * 5.2, 0.0, 1.0);
        float b2 = clamp(1.0 - abs(sweep - 0.72) * 9.0, 0.0, 1.0);
        float spec_band = b1 * b1 * 0.075 + b2 * b2 * 0.040;

        float edge_t = clamp(1.0 - clamp(-dist * (1.0 / 12.0), 0.0, 1.0), 0.0, 1.0);
        float fresnel_rim = edge_t * edge_t * edge_t * 0.075;
        float o = 1.0 - uv_y;
        float top_glint = o * o * o * o * 0.055;
        float refl = clamp(spec_band + fresnel_rim + top_glint, 0.0, 0.14);

        vec4 sky_spec = vec4(0.90, 0.96, 1.0, 1.0);
        vec4 glass = mix(fill, sky_spec, refl);
        float base_sub_a = (fill.a >= 0.999) ? 0.74 : clamp(fill.a, 0.03, 0.95);
        glass.a = clamp(base_sub_a + refl * 0.08, 0.04, 0.96);
        fill = glass;
    } else if (mat == 15u) {
        // Dynamic Multi-Image GPU Icon Atlas (`u_icon_atlas`) with Superellipse SDF Masking & Specular Sheen
        vec2 atlas_uv = mix(inst.corner_radii.xy, inst.corner_radii.zw, uv);
        vec4 icon_tex = texture(u_icon_atlas, atlas_uv);
        float sheen_amt = clamp(inst.fill_color_end.y, 0.0, 1.0);
        float diag_glint = pow(clamp(1.0 - (uv_x * 0.45 + uv_y * 0.65), 0.0, 1.0), 3.0) * sheen_amt * 0.24;
        vec3 lit_rgb = clamp(icon_tex.rgb * start_c.rgb + vec3(diag_glint), 0.0, 1.0);
        fill = vec4(lit_rgb, clamp(icon_tex.a * start_c.a, 0.0, 1.0));
    } else if (mat == 16u) {
        // AuroraLuminosity: Iridescent Prismatic Northern Lights & Pointer Caustic Glow (anchored to rect.xy for panoramic scroll)
        fill = evaluate_aurora_luminosity(
            uv_x,
            uv_y,
            v_px - inst.rect.xy,
            pc.pointer - inst.rect.xy,
            t_sec,
            start_c
        );
    } else if (mat >= 17u && mat <= 20u) {
        float atmo_density = (end_c.a > 1.5) ? clamp(end_c.x, 0.0, 1.0) : 0.65;
        float atmo_irreg = (end_c.a > 1.5) ? clamp(end_c.y, 0.0, 1.0) : 0.70;
        float atmo_scale = (end_c.a > 1.5 && end_c.z > 0.05) ? clamp(end_c.z, 0.40, 2.00) : 1.0;
        bool has_page_meta = abs(inst.shadow_color.y - 1720.0) < 0.5;
        float stateless_spd = (inst.shadow_color.w > 0.01) ? inst.shadow_color.w : 1.0;
        float page_t = has_page_meta ? inst.shadow_color.x : (t_sec * stateless_spd);
        float page_seed = has_page_meta ? inst.shadow_color.z : 0.0;
        if (mat == 17u) {
            // GlobalRaindrops: 3D refractive sticky raindrops with adjustable size, density & irregularity (zero fade-in, drips off bottom)
            fill = evaluate_global_raindrops(v_px, v_px - inst.rect.xy, inst.rect.zw, page_t, start_c.a, atmo_density, atmo_irreg, atmo_scale, v_inst_idx, inst.params.w, page_seed);
        } else if (mat == 18u) {
            // GlobalFog: Drifting atmospheric fog banks with adjustable scale, coverage density, speed & turbulent wind
            fill = evaluate_global_fog(v_px - inst.rect.xy, uv, inst.rect.zw, pc.pointer - inst.rect.xy, page_t, start_c.a, atmo_density, atmo_irreg, atmo_scale, page_seed);
        } else if (mat == 19u) {
            // GlobalRisingSmoke: Billowing rising smoke plumes with adjustable scale, density, speed, colour & soot blackness
            bool has_smoke_style = inst.border_color.w >= 0.5;
            vec3 smoke_pri = has_smoke_style ? start_c.rgb : vec3(0.925, 0.949, 0.980);
            vec3 smoke_sec = has_smoke_style ? inst.border_color.rgb : vec3(0.365, 0.408, 0.471);
            float smoke_blk = has_smoke_style ? clamp(inst.border_color.w - 1.0, 0.0, 1.0) : 0.35;
            bool smoke_rainbow = has_smoke_style && (end_c.w > 2.5);
            fill = evaluate_global_rising_smoke(v_px - inst.rect.xy, uv, pc.pointer - inst.rect.xy, page_t, start_c.a, atmo_density, atmo_irreg, atmo_scale, page_seed, smoke_pri, smoke_sec, smoke_blk, smoke_rainbow);
        } else {
            // GlobalCandlelight: Reflected candlelight flames with adjustable flame size, density & draft flicker irregularity
            fill = evaluate_global_candlelight(v_px - inst.rect.xy, uv, inst.rect.zw, page_t, start_c.a, atmo_density, atmo_irreg, atmo_scale, page_seed);
        }
    } else if (mat == 21u) {
        // TranslucentJellyfish: Swimming bioluminescent medusa bells & trailing tentacles over existing wallpaper
        fill = evaluate_translucent_jellyfish(v_px - inst.rect.xy, inst.rect.zw, t_sec, start_c, end_c);
    } else if (mat == 22u) {
        // GlobalMonarchButterflies: depth-layered monarchs that fly across, bask, perch on and hang from icons
        float mon_irreg = (end_c.a > 1.5) ? clamp(end_c.y, 0.0, 1.0) : 0.50;
        fill = evaluate_global_monarchs(v_px, v_inst_idx, inst.shadow_color, start_c.a, mon_irreg);
    } else if (mat == 23u) {
        // GlobalFireflies: per-firefly 3D perspective quad with bokeh & pitch/roll foreshortening
        fill = evaluate_firefly_quad_instance(v_px, inst);
    } else if (mat == 24u) {
        // GlobalSnowflakes: per-flake 8-archetype crystal quad or per-icon 8-bin landed snow-cap quad
        fill = evaluate_snowflake_quad_instance(v_px, inst);
    } else if (mat == 25u) {
        // GlobalSwallows: per-bird 3D banking, twisting, and rolling swallow quad
        fill = evaluate_swallow_quad_instance(v_px, inst);
    } else if (mat == 26u) {
        // GlobalHearts: per-heart 3D cushion-shaded Valentine helium heart quad
        fill = evaluate_heart_quad_instance(v_px, inst);
    } else if (mat == 27u) {
        // GlobalFrost: per-frond crystalline windowpane frost fern plume quad (always translucent)
        fill = evaluate_frost_fern_quad_instance(v_px, inst);
    } else if (mat == 28u) {
        // GlobalHerd: top-down 3/4 roaming herd critters, ground footprint tracks, and dust puffs
        fill = evaluate_herd_quad_instance(v_px, inst);
    }

    // 5. Interior rim & border stroke for GentleSmokeBorder, FireBorder, PulsingFieryBorder, Prismatic, Candlelight, or Frost
    float frost_rim_pad = (dist_gain <= 0.50)
        ? mix(1.6, 4.0, clamp(dist_gain * 2.0, 0.0, 1.0))
        : mix(4.0, 10.0, clamp((dist_gain - 0.50) * 2.0, 0.0, 1.0));
    float rim_pad = has_frost_border
        ? frost_rim_pad
        : (is_theme_control_fire ? ((0.75 + 1.10 * glow_gain) * ctrl_reach_mul) : ((1.6 + 2.4 * glow_gain) * reach_mul));
    if (border_w > 0.0 && dist > -border_w - rim_pad) {
        if (has_smoke_border) {
            float sway = sin(t_sec * 0.45 + uv_y * 2.0 + inst.rect.x * 0.03) * 0.30;
            float nx = (px - inst.rect.x) * 0.032 + sway;
            float ny = (py - inst.rect.y) * 0.036 + t_sec * 0.42;
            float fbm = sample_warped_fire(nx, ny);
            float rim_t = clamp(1.0 - clamp((-dist) / (border_w + rim_pad), 0.0, 1.0), 0.0, 1.0);
            float wisp_noise = clamp((fbm - 0.14) * 1.32, 0.0, 1.0);
            float wisp = clamp(rim_t * wisp_noise, 0.0, 1.0);
            vec4 smoke_c = vec4(0.86, 0.93, 1.0, 0.95);
            float prev_a = fill.a;
            float blend_k = clamp(wisp * 0.62 * glow_gain, 0.0, 0.85);
            fill = mix(fill, smoke_c, blend_k);
            fill.a = max(prev_a, rim_t * 0.82 * glow_gain);
        } else if (has_fire_border && mat != 2u) {
            float nx = (px - inst.rect.x) * 0.018;
            float ny = (py - inst.rect.y) * 0.021 + t_sec * 0.52;
            float turb = sample_turbulence(nx, ny);
            float warp = sample_warped_fire(nx * 0.72, ny * 0.72);
            float ridge = 1.0 - abs(2.0 * warp - 1.0);
            float rim_t = clamp(1.0 - clamp((-dist) / (border_w + rim_pad), 0.0, 1.0), 0.0, 1.0);
            float top_rim_bias = 1.0 - smoothstep(0.0, 0.55, uv_y);
            float heat = clamp(rim_t * (0.26 + 0.24 * top_rim_bias + 0.42 * turb), 0.0, 0.95);
            float hl = pow(clamp(rim_t * ridge, 0.0, 1.0), 2.3) * (0.28 + 0.52 * top_rim_bias);
            vec4 fire_col = vec4(eval_complex_fire_palette(heat, turb, 0.18 * (1.0 - rim_t), hl, bright_gain, glow_gain), 1.0);
            float prev_a = fill.a;
            float rim_gain = fire_alpha_scale;
            fill = mix(fill, fire_col, clamp(rim_t * (is_theme_control_fire ? 0.52 : 0.68) * rim_gain, 0.0, 0.88));
            fill.a = max(prev_a, rim_t * (is_theme_control_fire ? 0.72 : 0.86) * rim_gain);
        } else if (has_prismatic_border) {
            float rim_t = clamp(1.0 - clamp((-dist) / (border_w + rim_pad), 0.0, 1.0), 0.0, 1.0);
            float hue = fract(t_sec * 0.085 + uv_x * 0.38 + (inst.rect.x + inst.rect.y) * 0.0012);
            vec4 spec_c = color_cycling_spectrum(hue);
            float prev_a = fill.a;
            fill = mix(fill, spec_c, clamp(rim_t * rim_t * 0.58 * glow_gain, 0.0, 0.85));
            fill.a = max(prev_a, rim_t * 0.82 * glow_gain);
        } else if (has_candle_border) {
            float rim_t = clamp(1.0 - clamp((-dist) / (border_w + rim_pad), 0.0, 1.0), 0.0, 1.0);
            float phase = inst.rect.x * 0.041 + inst.rect.y * 0.029;
            float flicker = 0.82 + 0.12 * sin(t_sec * 6.8 + phase) + 0.06 * cos(t_sec * 13.9 + phase);
            vec4 candle_c = vec4(1.00, 0.78, 0.34, 1.0);
            float prev_a = fill.a;
            fill = mix(fill, candle_c, clamp(rim_t * rim_t * 0.56 * flicker * glow_gain, 0.0, 1.0));
            fill.a = max(prev_a, rim_t * 0.82 * glow_gain);
        } else if (has_frost_border) {
            float frost_int = glow_gain * 2.0;
            float hi_int = clamp(frost_int - 1.0, 0.0, 1.0);
            float rim_t = clamp(1.0 - clamp((-dist) / (border_w + rim_pad), 0.0, 1.0), 0.0, 1.0);
            float rime_n = sample_turbulence(px * 0.095 + 1.3, py * 0.095 + 0.7);
            float rim_curve = pow(rim_t, mix(2.0, 1.18, hi_int));
            float rime_tex = mix(1.0, 0.70 + 0.55 * rime_n, hi_int);
            vec3 classic_rim = vec3(0.84, 0.96, 1.00);
            vec3 glacial_rim = mix(vec3(0.50, 0.85, 1.00), vec3(0.97, 0.99, 1.00), rime_n);
            vec4 ice_c = vec4(mix(classic_rim, glacial_rim, hi_int * 0.82), 1.0);
            float prev_a = fill.a;
            fill = mix(fill, ice_c, clamp(rim_curve * 0.55 * frost_int * rime_tex, 0.0, mix(0.85, 0.94, hi_int)));
            fill.a = max(prev_a, clamp(rim_t * 0.82 * frost_int, 0.0, 0.98));
        } else if (has_pulsing_fiery_border && dist > -border_w - 3.0 * ctrl_reach_mul) {
            float rim_t = clamp(1.0 - clamp((-dist) / (border_w + 3.0 * ctrl_reach_mul), 0.0, 1.0), 0.0, 1.0);
            vec3 fiery_rgb = evaluate_pulsing_rotating_fiery_border(uv_x, uv_y, t_sec);
            float prev_a = fill.a;
            fill = mix(fill, vec4(fiery_rgb, 1.0), clamp(rim_t * rim_t * 0.52 * glow_gain, 0.0, 0.82));
            fill.a = max(prev_a, rim_t * 0.80 * glow_gain);
        }
    }

    // 6. Border stroke near `dist in [-border_w, 0.0]`
    if (border_w > 0.0 && (dist + border_w) * px_scale > -0.5) {
        float iguanodon_inner_aa = clamp((dist + border_w) * px_scale + 0.5, 0.0, 1.0);
        vec4 bc = inst.border_color;
        float stroke_scale = clamp(0.24 + 0.76 * glow_gain, 0.16, 1.0);
        if (has_smoke_border) {
            float rim_noise = sample_warped_fire(px * 0.035, py * 0.035 + t_sec * 0.42);
            float wisp_t = clamp(0.45 + rim_noise * 0.55, 0.0, 1.0);
            bc = mix(vec4(0.76, 0.86, 0.98, 0.84), vec4(0.96, 0.99, 1.0, 0.94), wisp_t);
            bc.a *= stroke_scale;
        } else if (has_fire_border) {
            float rim_noise = sample_turbulence(px * 0.022, py * 0.022 + t_sec * 0.55);
            float rim_warp = sample_warped_fire(px * 0.030, py * 0.030 + t_sec * 0.85);
            float top_rim_bias = 1.0 - smoothstep(0.0, 0.55, uv_y);
            float rim_hl = pow(clamp(1.0 - abs(2.0 * rim_warp - 1.0), 0.0, 1.0), 2.4) * (0.26 + 0.56 * top_rim_bias);
            bc = vec4(eval_complex_fire_palette(0.32 + 0.28 * top_rim_bias + 0.32 * rim_noise, rim_noise, 0.14 * (1.0 - top_rim_bias), rim_hl, bright_gain, glow_gain), 1.0);
            bc.a *= fire_alpha_scale * (0.62 + 0.38 * top_rim_bias);
        } else if (has_prismatic_border) {
            float hue = fract(t_sec * 0.085 + uv_x * 0.38 + (inst.rect.x + inst.rect.y) * 0.0012);
            bc = vec4(color_cycling_spectrum(hue).rgb, 0.94 * stroke_scale);
        } else if (has_candle_border) {
            float phase = inst.rect.x * 0.041 + inst.rect.y * 0.029;
            float flicker = 0.82 + 0.18 * sin(t_sec * 6.8 + phase);
            bc = vec4(1.00, clamp(0.72 + 0.18 * flicker, 0.0, 1.0), 0.34, 0.92 * stroke_scale);
        } else if (has_frost_border) {
            float frost_stroke = clamp(0.24 + 0.76 * (glow_gain * 2.0), 0.16, 1.0);
            float sparkle = 0.80 + 0.20 * sin(t_sec * 2.1 + px * 0.12 + py * 0.10);
            bc = vec4(0.80 * sparkle + 0.20, 0.96, 1.00, 0.95 * frost_stroke);
        } else if (has_pulsing_fiery_border) {
            vec3 fiery_rgb = evaluate_pulsing_rotating_fiery_border(uv_x, uv_y, t_sec);
            bc = vec4(fiery_rgb, clamp(max(inst.border_color.a, 0.35), 0.20, 0.96) * stroke_scale);
        }
        float eff_ba = bc.a * iguanodon_inner_aa;
        float next_a = max(fill.a, eff_ba);
        fill = mix(fill, bc, eff_ba);
        fill.a = next_a;
    }

    float edge_aa = clamp(0.5 - dist * px_scale, 0.0, 1.0);
    float ext_seam_a = 0.0;
    if (has_frost_border) {
        ext_seam_a = clamp(0.72 * glow_gain * 2.25, 0.0, 0.94);
    } else if (has_fire_border) {
        ext_seam_a = clamp(0.84 * fire_alpha_scale, 0.0, 0.94);
    } else if (has_smoke_border || mat == 7u) {
        ext_seam_a = clamp(0.38 * glow_gain, 0.0, 0.72);
    } else if (has_candle_border || has_prismatic_border || mat == 10u) {
        ext_seam_a = clamp(0.62 * glow_gain, 0.0, 0.84);
    }
    float total_alpha = clamp(mix(ext_seam_a, fill.a, edge_aa), 0.0, 1.0);
    out_color = (total_alpha <= 0.002)
        ? vec4(0.0)
        : vec4(clamp(fill.rgb, 0.0, 1.0), total_alpha);
}
