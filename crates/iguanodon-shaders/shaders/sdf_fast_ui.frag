// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
#version 450

// Fast-path UI & Icon-Border fragment shader (zero loops, zero `discard`, minimal VGPR footprint)
// handling standard UI quads and loop-free animated icon/card borders:
// - mat == 0u  (StandardSdf)
// - mat == 1u  (FrostedGlass)
// - mat == 4u  (FluentRevealHighlight)
// - mat == 9u  (ReflectiveGlass)
// - mat == 10u (ColorCyclingGlowbar)
// - mat == 11u (FlowingGentleGradient)
// - mat == 13u (SubtleGlassReflection)
// - mat == 14u (GlyphAtlas)
// - mat == 15u (IconAtlas)
// with border_fx in {0u (None), 2u (GentleSmoke), 3u (PulsingFiery), 4u (PrismaticAura),
// 5u (CandlelightRim), 6u (FrostCrystal)}.

struct SdfInstance {
    vec4 rect;             // [x, y, width, height]
    vec4 corner_radii;     // [tl, tr, br, bl] or [u0, v0, u1, v1] for glyph/icon quads
    vec4 clip_rect;        // [clip_x, clip_y, clip_w, clip_h]
    vec4 fill_color_start; // RGBA
    vec4 fill_color_end;   // RGBA
    vec4 border_color;     // RGBA
    vec4 shadow_color;     // RGBA
    vec4 params;           // [border_w, shadow_blur, exponent_p, packed_mat_border]
};

layout(std430, set = 0, binding = 0) readonly buffer InstanceBuffer {
    SdfInstance instances[];
} u_instances;

layout(set = 0, binding = 1) uniform sampler2D u_showcase_tex;
layout(set = 0, binding = 2) uniform sampler2D u_glyph_atlas;
layout(set = 0, binding = 3) uniform sampler2D u_noise_lut;
layout(set = 0, binding = 4) uniform sampler2D u_icon_atlas;

layout(push_constant) uniform PushConstants {
    vec2 viewport;
    vec2 pointer;
    float time_sec;
    uint flags;
    float pixel_scale;
    float _pad;
} pc;

layout(location = 0) in vec2 v_px;
layout(location = 1) flat in uint v_inst_idx;

layout(location = 0) out vec4 out_color;

float eval_sdf_superellipse(vec2 px, vec4 rect, vec4 radii, float exponent_p) {
    vec2 half_sz = rect.zw * 0.5;
    vec2 center = rect.xy + half_sz;
    vec2 rel = px - center;
    float r = clamp(radii.x, 0.0, min(half_sz.x, half_sz.y));
    vec2 q = abs(rel) - (half_sz - vec2(r));
    if (q.x <= 0.0 || q.y <= 0.0) {
        return max(q.x, q.y) - r;
    }
    float p = clamp(exponent_p, 1.0, 4.75);
    float m = max(q.x, q.y);
    float ratio = min(q.x, q.y) / m;
    return m * pow(1.0 + pow(ratio, p), 1.0 / p) - r;
}

float eval_sdf_regular_polygon(vec2 px, vec4 rect, float corner_round, float n_sides_raw) {
    vec2 half_sz = rect.zw * 0.5;
    vec2 center = rect.xy + half_sz;
    vec2 rel = px - center;
    float r_box = max(min(half_sz.x, half_sz.y), 1.0);
    float n = clamp(floor(n_sides_raw + 0.5), 5.0, 24.0);
    float cr = clamp(corner_round, 0.0, r_box * 0.35);
    float an = 3.14159265359 / n;
    int n_int = int(n);
    float apothem = ((n_int & 3) == 0)
        ? max(r_box - cr, 0.5)
        : max((r_box - cr) * cos(an), 0.5);
    float len_p = length(rel);
    if (len_p < 1e-4) {
        return -apothem - cr;
    }
    float theta = atan(rel.y, rel.x);
    float sector = 2.0 * an;
    float bn = theta - sector * floor((theta + an) / sector);
    vec2 q = len_p * vec2(cos(bn), abs(sin(bn)));
    float half_edge = apothem * tan(an);
    vec2 d_vec = q - vec2(apothem, clamp(q.y, 0.0, half_edge));
    float poly_d = (q.x >= apothem) ? length(d_vec) : (q.x - apothem);
    return poly_d - cr;
}

float eval_sdf_shape(vec2 px, vec4 rect, vec4 radii, float exponent_p) {
    if (exponent_p >= 5.5) {
        return eval_sdf_regular_polygon(px, rect, radii.x, exponent_p);
    }
    return eval_sdf_superellipse(px, rect, radii, exponent_p);
}

float sample_turbulence(float nx, float ny) {
    return texture(u_noise_lut, vec2(nx, ny) * (1.0 / 16.0)).r;
}

float sample_warped_fire(float nx, float ny) {
    return texture(u_noise_lut, vec2(nx, ny) * (1.0 / 16.0)).g;
}

vec4 color_cycling_spectrum(float hue) {
    float tau = 6.28318530718;
    float r = clamp(0.58 + 0.42 * cos(tau * (hue + 0.00)), 0.0, 1.0);
    float g = clamp(0.58 + 0.42 * cos(tau * (hue + 0.33)), 0.0, 1.0);
    float b = clamp(0.64 + 0.36 * cos(tau * (hue + 0.67)), 0.0, 1.0);
    return vec4(r, g, b, 1.0);
}

vec4 flowing_yellow_white_gradient(float uv_x, float uv_y, float t_sec, vec4 base_tint) {
    float tau = 6.28318530718;
    float phase = fract(uv_x - t_sec * 0.085 + uv_y * 0.12);
    float wave = 0.5 + 0.5 * cos(phase * tau);
    float shimmer = 0.5 + 0.5 * sin((phase * 2.0 - 0.15) * tau);

    vec4 deep_yellow = vec4(
        clamp(base_tint.r * 0.35 + 0.64, 0.82, 0.99),
        clamp(base_tint.g * 0.30 + 0.52, 0.66, 0.88),
        clamp(base_tint.b * 0.15 + 0.08, 0.08, 0.28),
        1.0
    );
    vec4 warm_butter = vec4(1.0, 0.92, 0.48, 1.0);
    vec4 luminous_white = vec4(1.0, 0.99, 0.93, 1.0);

    vec4 mid = mix(deep_yellow, warm_butter, wave);
    return mix(mid, luminous_white, clamp(wave * wave * 0.72 + shimmer * 0.22, 0.0, 0.92));
}

vec3 sample_4stop_linear(float t, vec3 c0, vec3 c1, vec3 c2, vec3 c3) {
    float tc = clamp(t, 0.0, 1.0) * 3.0;
    if (tc < 1.0) {
        return mix(c0, c1, tc);
    } else if (tc < 2.0) {
        return mix(c1, c2, tc - 1.0);
    } else {
        return mix(c2, c3, tc - 2.0);
    }
}

vec3 evaluate_pulsing_rotating_fiery_border(float uv_x, float uv_y, float t_sec) {
    float tau = 6.28318530718;
    float angle_turn = atan(uv_y - 0.5, uv_x - 0.5) * (1.0 / tau) + 0.5;
    float rot_phase = fract(angle_turn - t_sec * 0.14);
    float rot_wave = 0.5 + 0.5 * cos(rot_phase * tau);
    float pulse = 0.78 + 0.22 * sin(t_sec * 1.45 + (uv_x + uv_y) * 2.4);
    float heat = clamp(0.18 + rot_wave * 0.62 * pulse + (pulse - 0.78) * 0.65, 0.0, 1.0);
    return sample_4stop_linear(
        heat,
        vec3(0.76, 0.09, 0.12),
        vec3(0.96, 0.24, 0.08),
        vec3(1.00, 0.54, 0.10),
        vec3(1.00, 0.84, 0.28)
    );
}

vec4 evaluate_translucent_jellyfish(
    vec2 px_local,
    vec2 rect_sz,
    float t_sec,
    vec4 primary_and_int,
    vec4 secondary_and_mode
) {
    float w = max(rect_sz.x, 1.0);
    float h = max(rect_sz.y, 1.0);
    float ref_r = clamp(h * 0.215, 76.0, 245.0);
    float intensity = clamp(primary_and_int.a, 0.10, 1.0);
    bool rainbow_mode = (secondary_and_mode.a > 0.5);

    const vec2 base_pos[7] = vec2[7](
        vec2(0.165, 0.295),
        vec2(0.335, 0.660),
        vec2(0.135, 0.750),
        vec2(0.485, 0.300),
        vec2(0.635, 0.710),
        vec2(0.785, 0.265),
        vec2(0.875, 0.680)
    );
    const vec2 orbit[7] = vec2[7](
        vec2(0.032, 0.052),
        vec2(0.038, 0.062),
        vec2(0.030, 0.048),
        vec2(0.040, 0.065),
        vec2(0.036, 0.058),
        vec2(0.036, 0.060),
        vec2(0.032, 0.054)
    );
    const float rad_fac[7] = float[7](0.86, 1.02, 0.78, 0.94, 0.88, 0.96, 0.84);
    const float speed_mul[7] = float[7](1.0, -0.8, 1.1, 0.9, -1.0, -0.85, 0.95);
    const float phase_off[7] = float[7](0.0, 1.4, 4.1, 2.7, 5.2, 1.9, 3.5);

    float drift_phase = t_sec * (6.28318530718 / 22.0);
    float pulse_phase = t_sec * (6.28318530718 / 6.0);

    vec3 acc_premult = vec3(0.0);
    float acc_a = 0.0;

    for (int i = 0; i < 7; ++i) {
        float angle = drift_phase * speed_mul[i] + phase_off[i];
        float pulse = 0.80 + 0.20 * sin(pulse_phase + phase_off[i]);
        float radius = ref_r * rad_fac[i] * pulse;
        float dx = px_local.x - w * (base_pos[i].x + orbit[i].x * cos(angle));
        if (abs(dx) >= radius) {
            continue;
        }
        float dy = px_local.y - h * (base_pos[i].y + orbit[i].y * sin(angle * 1.3));
        float d_sq = dx * dx + dy * dy;
        if (d_sq >= radius * radius) {
            continue;
        }

        float d = sqrt(d_sq);
        float t_outer = d / max(radius, 1.0);

        vec3 c_pri;
        vec3 c_sec;
        if (rainbow_mode) {
            float hue_i = fract(t_sec * 0.048 + float(i) * 0.142);
            c_pri = color_cycling_spectrum(hue_i).rgb;
            c_sec = color_cycling_spectrum(fract(hue_i + 0.16)).rgb;
        } else {
            c_pri = primary_and_int.rgb;
            c_sec = secondary_and_mode.rgb;
        }

        float orb_mix = 0.12 + 0.52 * (0.5 + 0.5 * sin(float(i) * 2.15));
        vec3 b_rim = mix(c_sec, c_pri, 0.22);
        vec3 b_mid = mix(c_pri, c_sec, orb_mix * 0.65);
        vec3 b_core = mix(mix(c_pri, c_sec, orb_mix * 0.25), vec3(1.0), 0.46);

        float s_out = max(1.0 - t_outer * t_outer, 0.0);
        float outer_glow = s_out * s_out;
        float mid_disc = smoothstep(0.76, 0.14, t_outer);

        float t_inner = clamp(d / max(radius * 0.42, 1.0), 0.0, 1.0);
        float s_in = max(1.0 - t_inner * t_inner, 0.0);
        float core_glow = s_in * s_in;

        vec3 orb_rgb = mix(b_rim, b_mid, smoothstep(0.95, 0.28, t_outer));
        orb_rgb = mix(orb_rgb, b_core, core_glow * 0.92);

        float orb_a = clamp(
            (outer_glow * 0.42 + mid_disc * 0.24 + core_glow * 0.34) * pulse * intensity,
            0.0,
            0.86
        );
        if (orb_a > 0.001) {
            acc_premult = acc_premult * (1.0 - orb_a) + orb_rgb * orb_a;
            acc_a = acc_a * (1.0 - orb_a) + orb_a;
        }
    }

    if (acc_a <= 0.002) {
        return vec4(0.0);
    }
    float grain = (sample_turbulence(px_local.x * 0.14 + t_sec * 0.15, px_local.y * 0.14) - 0.5) * 0.022;
    vec3 out_rgb = clamp(acc_premult / max(acc_a, 1e-4) + vec3(grain), 0.0, 1.0);
    return vec4(out_rgb, clamp(acc_a, 0.0, 0.90));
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
        out_color = (cov <= 0.01)
            ? vec4(0.0)
            : vec4(inst.fill_color_start.rgb, inst.fill_color_start.a * cov);
        return;
    }

    vec2 c_min = inst.clip_rect.xy;
    vec2 c_max = c_min + inst.clip_rect.zw;
    bool clip_is_self =
        abs(inst.clip_rect.x - inst.rect.x) < 1.0 &&
        abs(inst.clip_rect.y - inst.rect.y) < 1.0 &&
        abs(inst.clip_rect.z - inst.rect.z) < 1.0 &&
        abs(inst.clip_rect.w - inst.rect.w) < 1.0;
    if (clip_is_self && ((border_fx >= 2u && border_fx <= 6u) || mat == 10u)) {
        c_min.x -= 52.0;
        c_min.y -= (border_fx == 2u ? 156.0 : 52.0);
        c_max += vec2(52.0);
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
    float px_scale = max(pc.pixel_scale, 1.0);
    vec4 shape_radii = (mat == 15u) ? vec4(inst.fill_color_end.x) : inst.corner_radii;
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
    bool has_pulsing_fiery_border = (border_fx == 3u)
        || (!has_smoke_border && !has_prismatic_border && !has_candle_border && !has_frost_border && border_w > 0.0 && mat != 0u);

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
    } else if ((border_fx >= 2u && border_fx <= 6u) || mat == 10u || has_pulsing_fiery_border) {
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
    }
    float dist_t = clamp((dist_gain - 0.10) / 0.90, 0.0, 1.0);
    float reach_mul = (mat < 14u)
        ? (0.025 + 0.895 * pow(dist_t, 0.90))
        : (0.55 + 0.90 * dist_gain);
    float ctrl_reach_mul = 0.018 + 0.830 * pow(dist_t, 0.96);
    float other_bright_mul = (bright_gain <= 0.50)
        ? mix(0.64, 1.00, clamp((bright_gain - 0.10) / 0.40, 0.0, 1.0))
        : mix(1.00, 1.32, clamp((bright_gain - 0.50) / 0.50, 0.0, 1.0));

    // 2. Outside SDF boundary: analytic drop shadow + loop-free exterior border coronas
    if (dist * px_scale > 0.5) {
        vec4 sh_col = vec4(inst.shadow_color.rgb, 1.0);
        float sh_alpha = 0.0;
        if (shadow_blur > 0.5 && dist < shadow_blur * 2.0) {
            float t = 1.0 - (dist / (shadow_blur * 2.0));
            sh_alpha = clamp(t * t * inst.shadow_color.a, 0.0, 1.0);
        }

        if (has_smoke_border && dist < 122.0) {
            float half_w = max(inst.rect.z * 0.5, 6.0);
            float above_y = max(inst.rect.y - py, 0.0);
            float icon_phase = inst.rect.x * 0.037 + inst.rect.y * 0.053;
            float curl_px = sin(t_sec * 1.05 - above_y * 0.055 + icon_phase) * min(above_y * 0.22, 11.0);
            float dx_plume = max(abs((px + curl_px) - cx) - half_w * 0.92, 0.0);
            float col_mask = clamp(1.0 - dx_plume / 16.0, 0.0, 1.0);
            float upward_bias = smoothstep(0.85, -0.04, raw_uv.y) * col_mask;
            float reach = (8.0 + 80.0 * upward_bias) * reach_mul * (0.72 + 0.28 * glow_gain);
            if (dist < reach) {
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
                    wisp * falloff * (0.36 + 0.64 * upward_bias) * 0.92 * glow_gain,
                    0.0,
                    0.92
                );
                if (mist_a > 0.008) {
                    vec3 smoke_rgb = clamp(mix(vec3(0.56, 0.63, 0.74), vec3(0.91, 0.96, 1.00), clamp(plume_n * 0.85 + 0.15, 0.0, 1.0)) * other_bright_mul, 0.0, 1.0);
                    float combined = sh_alpha * (1.0 - mist_a) + mist_a;
                    sh_col = mix(sh_col, vec4(smoke_rgb, 1.0), clamp(mist_a / max(combined, 1e-4), 0.0, 1.0));
                    sh_alpha = clamp(combined, 0.0, 1.0);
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
        } else if (has_frost_border) {
            float hi_dist = clamp((dist_gain - 0.50) * 2.0, 0.0, 1.0);
            float base_reach = (dist_gain <= 0.50)
                ? mix(6.0, 18.0, clamp(dist_gain * 2.0, 0.0, 1.0))
                : mix(18.0, 40.5, hi_dist);
            if (dist < min(base_reach * 1.155, 47.0)) {
                float frost_int = glow_gain * 2.25;
                float hi_int = clamp((frost_int - 1.0) / 1.25, 0.0, 1.0);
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
        }

        out_color = (sh_alpha <= 0.002)
            ? vec4(0.0)
            : vec4(clamp(sh_col.rgb, 0.0, 1.0), sh_alpha);
        return;
    }

    // 3. Inside shape or on anti-aliased edge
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
    } else if (mat == 4u) {
        // FluentRevealHighlight
        float dx = px - pc.pointer.x;
        float dy = py - pc.pointer.y;
        float d_sq = dx * dx + dy * dy;
        if (d_sq < 14400.0) {
            float radial = 1.0 - (d_sq * (1.0 / 14400.0));
            fill = mix(fill, vec4(1.0), radial * radial * 0.28);
        }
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
        vec4 glass = mix(fill, vec4(0.92, 0.97, 1.0, 1.0), refl);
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
        vec4 glass = mix(fill, vec4(0.90, 0.96, 1.0, 1.0), refl);
        float base_sub_a = (fill.a >= 0.999) ? 0.74 : clamp(fill.a, 0.03, 0.95);
        glass.a = clamp(base_sub_a + refl * 0.08, 0.04, 0.96);
        fill = glass;
    } else if (mat == 15u) {
        // IconAtlas
        vec2 atlas_uv = mix(inst.corner_radii.xy, inst.corner_radii.zw, uv);
        vec4 icon_tex = texture(u_icon_atlas, atlas_uv);
        float sheen_amt = clamp(inst.fill_color_end.y, 0.0, 1.0);
        float diag_glint = pow(clamp(1.0 - (uv_x * 0.45 + uv_y * 0.65), 0.0, 1.0), 3.0) * sheen_amt * 0.24;
        vec3 lit_rgb = clamp(icon_tex.rgb * start_c.rgb + vec3(diag_glint), 0.0, 1.0);
        fill = vec4(lit_rgb, clamp(icon_tex.a * start_c.a, 0.0, 1.0));
    } else if (mat == 21u) {
        // TranslucentJellyfish (radial bioluminescent orbs over system wallpaper)
        fill = evaluate_translucent_jellyfish(v_px - inst.rect.xy, inst.rect.zw, t_sec, start_c, end_c);
    }

    // 4. Interior rim & border stroke
    float frost_rim_pad = (dist_gain <= 0.50)
        ? mix(1.6, 4.0, clamp(dist_gain * 2.0, 0.0, 1.0))
        : mix(4.0, 10.0, clamp((dist_gain - 0.50) * 2.0, 0.0, 1.0));
    float rim_pad = has_frost_border ? frost_rim_pad : ((1.6 + 2.4 * glow_gain) * reach_mul);
    if (border_w > 0.0 && dist > -border_w - rim_pad) {
        if (has_smoke_border) {
            float sway = sin(t_sec * 0.45 + uv_y * 2.0 + inst.rect.x * 0.03) * 0.30;
            float nx = (px - inst.rect.x) * 0.032 + sway;
            float ny = (py - inst.rect.y) * 0.036 + t_sec * 0.42;
            float fbm = sample_warped_fire(nx, ny);
            float rim_t = clamp(1.0 - clamp((-dist) / (border_w + rim_pad), 0.0, 1.0), 0.0, 1.0);
            float wisp_noise = clamp((fbm - 0.14) * 1.32, 0.0, 1.0);
            float wisp = clamp(rim_t * wisp_noise, 0.0, 1.0);
            float prev_a = fill.a;
            fill = mix(fill, vec4(0.86, 0.93, 1.0, 0.95), clamp(wisp * 0.62 * glow_gain, 0.0, 0.85));
            fill.a = max(prev_a, rim_t * 0.82 * glow_gain);
        } else if (has_prismatic_border) {
            float rim_t = clamp(1.0 - clamp((-dist) / (border_w + rim_pad), 0.0, 1.0), 0.0, 1.0);
            float hue = fract(t_sec * 0.085 + uv_x * 0.38 + (inst.rect.x + inst.rect.y) * 0.0012);
            float prev_a = fill.a;
            fill = mix(fill, color_cycling_spectrum(hue), clamp(rim_t * rim_t * 0.58 * glow_gain, 0.0, 0.85));
            fill.a = max(prev_a, rim_t * 0.82 * glow_gain);
        } else if (has_candle_border) {
            float rim_t = clamp(1.0 - clamp((-dist) / (border_w + rim_pad), 0.0, 1.0), 0.0, 1.0);
            float phase = inst.rect.x * 0.041 + inst.rect.y * 0.029;
            float flicker = 0.82 + 0.12 * sin(t_sec * 6.8 + phase) + 0.06 * cos(t_sec * 13.9 + phase);
            float prev_a = fill.a;
            fill = mix(fill, vec4(1.00, 0.78, 0.34, 1.0), clamp(rim_t * rim_t * 0.56 * flicker * glow_gain, 0.0, 1.0));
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

    if (border_w > 0.0 && (dist + border_w) * px_scale > -0.5) {
        float inner_aa = clamp((dist + border_w) * px_scale + 0.5, 0.0, 1.0);
        vec4 bc = inst.border_color;
        float stroke_scale = clamp(0.24 + 0.76 * glow_gain, 0.16, 1.0);
        if (has_smoke_border) {
            float rim_noise = sample_warped_fire(px * 0.035, py * 0.035 + t_sec * 0.42);
            float wisp_t = clamp(0.45 + rim_noise * 0.55, 0.0, 1.0);
            bc = mix(vec4(0.76, 0.86, 0.98, 0.84), vec4(0.96, 0.99, 1.0, 0.94), wisp_t);
            bc.a *= stroke_scale;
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
        float eff_ba = bc.a * inner_aa;
        float next_a = max(fill.a, eff_ba);
        fill = mix(fill, bc, eff_ba);
        fill.a = next_a;
    }

    float edge_aa = clamp(0.5 - dist * px_scale, 0.0, 1.0);
    float ext_seam_a = 0.0;
    if (has_frost_border) {
        ext_seam_a = clamp(0.72 * glow_gain * 2.25, 0.0, 0.94);
    } else if (has_smoke_border) {
        ext_seam_a = clamp(0.38 * glow_gain, 0.0, 0.72);
    } else if (has_candle_border || has_prismatic_border || mat == 10u) {
        ext_seam_a = clamp(0.62 * glow_gain, 0.0, 0.84);
    }
    float total_alpha = clamp(mix(ext_seam_a, fill.a, edge_aa), 0.0, 1.0);
    out_color = (total_alpha <= 0.002)
        ? vec4(0.0)
        : vec4(clamp(fill.rgb, 0.0, 1.0), total_alpha);
}
