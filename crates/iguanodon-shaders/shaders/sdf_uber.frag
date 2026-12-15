// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
#version 450
#extension GL_EXT_control_flow_attributes : enable

struct SdfInstance {
    vec4 rect;             // [x, y, width, height]
    vec4 corner_radii;     // [tl, tr, br, bl] or [u0, v0, u1, v1] for glyph quads (mat == 14)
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
    vec2 _pad;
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

// FireSimulationLut in Rust stores 16 periodic noise cells across 256 texels (`sx = nx * 16.0`),
// so 1 unit of `(nx, ny)` equals `16.0 / 256.0 = 1.0 / 16.0` in normalized [0, 1] texture UV space.
float sample_turbulence(float nx, float ny) {
    return texture(u_noise_lut, vec2(nx, ny) * (1.0 / 16.0)).r;
}

float sample_warped_fire(float nx, float ny) {
    return texture(u_noise_lut, vec2(nx, ny) * (1.0 / 16.0)).g;
}

float hash21(int ix, int iy) {
    uint n = uint(ix) * 374761393u ^ uint(iy) * 668265263u;
    n = (n ^ (n >> 13u)) * 1274126177u;
    return float((n ^ (n >> 16u)) & 0x00FFFFFFu) / 16777215.0;
}

vec4 blackbody_fire_color(float temp) {
    float t = clamp(temp, 0.0, 1.0);
    float r = pow(clamp(t * 2.1, 0.0, 1.0), 0.75);
    float g = pow(clamp((t - 0.22) * 1.45, 0.0, 1.0), 1.35);
    float b = pow(clamp((t - 0.62) * 2.4, 0.0, 1.0), 1.8);
    return vec4(r, g, b, 1.0);
}

// Multi-layered physically-inspired fire & ember palette driven by `brightness` (0.10..1.00):
// - 0.10 (darkest): smoldering ember glow (`flame_embers`) with dark charred crevices, deep crimson-vermilion coals,
//   and sharp high-dynamic-range golden-orange fissure highlights.
// - 0.50 (midpoint): silky vertical wood/candle flame (`flame_tongue`) with warm ruby-sienna inner folds,
//   luminous vermilion-orange sheets, and bright golden-yellow ribbon crests.
// - 1.00 (max): blazing bonfire (`flame_bonfire`) retaining deep red-amber outer fringes while surging into
//   brilliant orange-yellow folds and white-hot ivory-lemon peaks.
vec3 eval_complex_fire_palette(
    float body_heat,
    float swirl,
    float smoke_veil,
    float highlight,
    float brightness,
    float intensity
) {
    float b = clamp(brightness, 0.08, 1.05);
    float low_k = clamp((0.50 - b) / 0.40, 0.0, 1.0);
    float high_k = clamp((b - 0.50) / 0.50, 0.0, 1.0);
    float int_t = clamp((clamp(intensity, 0.08, 1.15) - 0.10) / 0.90, 0.0, 1.0);

    vec3 stop0 = mix(mix(vec3(0.42, 0.038, 0.008), vec3(0.10, 0.006, 0.003), low_k), vec3(0.48, 0.048, 0.010), high_k);
    vec3 stop1 = mix(mix(vec3(0.86, 0.200, 0.018), vec3(0.44, 0.045, 0.008), low_k), vec3(0.94, 0.260, 0.024), high_k);
    vec3 stop2 = mix(mix(vec3(1.00, 0.480, 0.035), vec3(0.84, 0.190, 0.018), low_k), vec3(1.00, 0.580, 0.065), high_k);
    vec3 stop3 = mix(mix(vec3(1.00, 0.720, 0.095), vec3(0.98, 0.440, 0.045), low_k), vec3(1.00, 0.840, 0.220), high_k);

    float heat_curve = mix(mix(1.02, 1.52, low_k), 0.86, high_k);
    float h = clamp(pow(clamp(body_heat, 0.0, 1.0), heat_curve) * (0.98 + 0.02 * int_t), 0.0, 1.0);
    vec3 core_rgb;
    if (h < 0.34) {
        core_rgb = mix(stop0, stop1, h / 0.34);
    } else if (h < 0.68) {
        core_rgb = mix(stop1, stop2, (h - 0.34) / 0.34);
    } else {
        core_rgb = mix(stop2, stop3, (h - 0.68) / 0.32);
    }

    vec3 ruby_undertone = mix(vec3(0.46, 0.032, 0.018), vec3(0.14, 0.008, 0.008), low_k);
    vec3 tangerine_eddy = mix(vec3(1.00, 0.440, 0.035), vec3(1.00, 0.700, 0.120), high_k);
    core_rgb = mix(core_rgb, ruby_undertone, clamp((1.0 - swirl) * 0.22 * (1.0 - 0.25 * high_k), 0.0, 0.24));
    core_rgb = mix(core_rgb, tangerine_eddy, clamp((swirl - 0.48) * 0.46 * (1.0 - 0.25 * low_k), 0.0, 0.25));

    // Darken smoky inner folds toward deep saturated garnet/oxblood rather than grey so yellows & oranges stay pure
    vec3 dark_garnet = mix(vec3(0.22, 0.018, 0.006), vec3(0.06, 0.005, 0.003), low_k);
    float veil_strength = mix(mix(0.26, 0.58, low_k), 0.20, high_k);
    core_rgb = mix(core_rgb, dark_garnet, clamp(smoke_veil * veil_strength, 0.0, 0.60));

    float hl_exp = mix(mix(1.05, 1.32, low_k), 0.96, high_k);
    float hl_gain = mix(mix(0.92, 0.90, low_k), 1.00, high_k);
    float hl = clamp(pow(clamp(highlight, 0.0, 1.0), hl_exp) * hl_gain, 0.0, 1.0);
    vec3 hl_mid  = mix(mix(vec3(1.00, 0.72, 0.09), vec3(1.00, 0.56, 0.06), low_k), vec3(1.00, 0.78, 0.12), high_k);
    vec3 hl_peak = mix(mix(vec3(1.00, 0.92, 0.30), vec3(1.00, 0.86, 0.22), low_k), vec3(1.00, 0.98, 0.78), high_k);
    vec3 hl_rgb = mix(hl_mid, hl_peak, smoothstep(0.28, 0.86, hl));
    core_rgb = mix(core_rgb, hl_rgb, clamp(hl * mix(0.90, 0.98, high_k), 0.0, 0.98));

    float lum_scale = (0.98 + 0.02 * int_t) * mix(mix(1.00, 0.94, low_k), 1.05, high_k);
    return clamp(core_rgb * lum_scale, 0.0, 1.0);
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

void blend_4stop_radial(
    inout vec3 dst,
    float t,
    vec3 c0,
    float a0,
    vec3 c1,
    float a1,
    vec3 c2,
    float a2
) {
    float tc = clamp(t, 0.0, 1.0) * 3.0;
    vec3 s_col;
    float s_a;
    if (tc < 1.0) {
        float u = tc;
        s_col = mix(c0, c1, u);
        s_a = mix(a0, a1, u);
    } else if (tc < 2.0) {
        float u = tc - 1.0;
        s_col = mix(c1, c2, u);
        s_a = mix(a1, a2, u);
    } else {
        float u = 1.0 - (tc - 2.0);
        s_col = c2;
        s_a = a2 * u;
    }
    dst = dst * (1.0 - s_a) + s_col * s_a;
}

vec4 evaluate_electric_jellyfish_backdrop(
    float uv_x,
    float uv_y,
    float width,
    float height,
    float t_sec,
    bool dark_theme
) {
    float w = max(width, 1.0);
    float h = max(height, 1.0);
    float min_dim = max(min(w, h), 1.0);
    float px = uv_x * w;
    float py = uv_y * h;

    float diag_t = clamp((uv_x + uv_y) * 0.5, 0.0, 1.0);
    vec3 rgb = dark_theme
        ? sample_4stop_linear(
            diag_t,
            vec3(26.0 / 255.0, 5.0 / 255.0, 10.0 / 255.0),
            vec3(46.0 / 255.0, 8.0 / 255.0, 16.0 / 255.0),
            vec3(64.0 / 255.0, 12.0 / 255.0, 22.0 / 255.0),
            vec3(34.0 / 255.0, 6.0 / 255.0, 13.0 / 255.0)
        )
        : sample_4stop_linear(
            diag_t,
            vec3(235.0 / 255.0, 96.0 / 255.0, 104.0 / 255.0),
            vec3(224.0 / 255.0, 74.0 / 255.0, 86.0 / 255.0),
            vec3(232.0 / 255.0, 88.0 / 255.0, 98.0 / 255.0),
            vec3(246.0 / 255.0, 114.0 / 255.0, 122.0 / 255.0)
        );

    vec2 base_pos[5] = vec2[5](
        vec2(0.22, 0.28),
        vec2(0.76, 0.24),
        vec2(0.52, 0.62),
        vec2(0.18, 0.78),
        vec2(0.84, 0.74)
    );
    vec2 orbit[5] = vec2[5](
        vec2(0.09, 0.08),
        vec2(0.08, 0.10),
        vec2(0.10, 0.09),
        vec2(0.08, 0.07),
        vec2(0.09, 0.08)
    );
    float speed_mul[5] = float[5](1.0, -0.8, 0.9, 1.1, -1.0);
    float phase_off[5] = float[5](0.0, 1.4, 2.7, 4.1, 5.2);
    float rad_fac[5] = float[5](0.48, 0.44, 0.54, 0.40, 0.46);

    float drift_phase = t_sec * (6.28318530718 / 22.0);
    float pulse_phase = t_sec * (6.28318530718 / 6.0);

    float outer_alpha = dark_theme ? 0.62 : 0.60;
    float mid_alpha = dark_theme ? 0.44 : 0.42;
    float rim_alpha = dark_theme ? 0.20 : 0.24;
    float core_white_alpha = dark_theme ? 0.48 : 0.54;
    float core_tint_alpha = dark_theme ? 0.64 : 0.58;

    for (int i = 0; i < 5; ++i) {
        vec3 b_core;
        vec3 b_mid;
        vec3 b_rim;
        if (dark_theme) {
            if (i == 0) {
                b_core = vec3(1.00, 0.24, 0.28);
                b_mid = vec3(0.92, 0.06, 0.18);
                b_rim = vec3(0.68, 0.02, 0.14);
            } else if (i == 1) {
                b_core = vec3(1.00, 0.44, 0.18);
                b_mid = vec3(0.96, 0.16, 0.14);
                b_rim = vec3(0.82, 0.04, 0.20);
            } else if (i == 2) {
                b_core = vec3(1.00, 0.28, 0.36);
                b_mid = vec3(0.88, 0.08, 0.22);
                b_rim = vec3(0.62, 0.00, 0.24);
            } else if (i == 3) {
                b_core = vec3(1.00, 0.54, 0.22);
                b_mid = vec3(0.94, 0.20, 0.12);
                b_rim = vec3(0.75, 0.05, 0.16);
            } else {
                b_core = vec3(0.98, 0.18, 0.42);
                b_mid = vec3(0.86, 0.08, 0.26);
                b_rim = vec3(0.95, 0.24, 0.18);
            }
        } else {
            if (i == 0) {
                b_core = vec3(1.00, 1.00, 1.00);
                b_mid = vec3(1.00, 0.54, 0.58);
                b_rim = vec3(0.96, 0.16, 0.24);
            } else if (i == 1) {
                b_core = vec3(1.00, 0.90, 0.86);
                b_mid = vec3(1.00, 0.58, 0.44);
                b_rim = vec3(0.92, 0.18, 0.14);
            } else if (i == 2) {
                b_core = vec3(1.00, 1.00, 1.00);
                b_mid = vec3(1.00, 0.46, 0.54);
                b_rim = vec3(0.84, 0.12, 0.28);
            } else if (i == 3) {
                b_core = vec3(1.00, 0.95, 0.88);
                b_mid = vec3(1.00, 0.62, 0.42);
                b_rim = vec3(0.90, 0.22, 0.14);
            } else {
                b_core = vec3(1.00, 0.82, 0.86);
                b_mid = vec3(0.98, 0.50, 0.58);
                b_rim = vec3(0.94, 0.18, 0.26);
            }
        }

        float angle = drift_phase * speed_mul[i] + phase_off[i];
        float pulse = 0.80 + 0.20 * sin(pulse_phase + phase_off[i]);
        float cx = w * (base_pos[i].x + orbit[i].x * cos(angle));
        float cy = h * (base_pos[i].y + orbit[i].y * sin(angle * 1.3));
        float radius = max(min_dim * rad_fac[i] * pulse, 80.0);
        float dx = px - cx;
        float dy = py - cy;
        float d_sq = dx * dx + dy * dy;
        if (d_sq < radius * radius) {
            float d = sqrt(d_sq);
            float t_outer = d / radius;
            blend_4stop_radial(
                rgb,
                t_outer,
                b_core,
                outer_alpha * pulse,
                b_mid,
                mid_alpha * pulse,
                b_rim,
                rim_alpha
            );
            float inner_radius = radius * 0.40;
            if (d < inner_radius) {
                float t_inner = d / inner_radius;
                blend_4stop_radial(
                    rgb,
                    t_inner,
                    vec3(1.0, 1.0, 1.0),
                    core_white_alpha * pulse,
                    b_core,
                    core_tint_alpha * pulse,
                    b_rim,
                    rim_alpha
                );
            }
        }
    }

    vec3 veil_col;
    float veil_a;
    if (dark_theme) {
        if (uv_y < 0.5) {
            float u = uv_y * 2.0;
            veil_col = vec3(
                mix(38.0, 51.0, u) / 255.0,
                mix(7.0, 9.0, u) / 255.0,
                mix(14.0, 20.0, u) / 255.0
            );
            veil_a = mix(0.28, 0.22, u);
        } else {
            float u = (uv_y - 0.5) * 2.0;
            veil_col = vec3(
                mix(51.0, 34.0, u) / 255.0,
                mix(9.0, 6.0, u) / 255.0,
                mix(20.0, 13.0, u) / 255.0
            );
            veil_a = mix(0.22, 0.30, u);
        }
    } else if (uv_y < 0.5) {
        float u = uv_y * 2.0;
        veil_col = vec3(
            1.0,
            mix(214.0, 196.0, u) / 255.0,
            mix(220.0, 206.0, u) / 255.0
        );
        veil_a = mix(0.18, 0.14, u);
    } else {
        float u = (uv_y - 0.5) * 2.0;
        veil_col = vec3(
            1.0,
            mix(196.0, 214.0, u) / 255.0,
            mix(206.0, 220.0, u) / 255.0
        );
        veil_a = mix(0.14, 0.20, u);
    }

    rgb = clamp(rgb * (1.0 - veil_a) + veil_col * veil_a, vec3(0.0), vec3(1.0));
    return vec4(rgb, 1.0);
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

vec4 evaluate_aurora_luminosity(
    float uv_x,
    float uv_y,
    vec2 px_pos,
    vec2 pointer_pos,
    float t_sec,
    vec4 base_fill
) {
    float base_luma = (base_fill.r + base_fill.g + base_fill.b) * 0.3333;
    bool dark_mode = base_luma < 0.52;
    vec3 sky = dark_mode
        ? mix(vec3(0.03, 0.05, 0.11), vec3(0.06, 0.09, 0.19), clamp(uv_y * 0.85 + uv_x * 0.15, 0.0, 1.0))
        : mix(vec3(0.88, 0.94, 1.00), vec3(0.95, 0.91, 1.00), clamp(uv_y * 0.75 + uv_x * 0.25, 0.0, 1.0));

    float curtain1 = sin(uv_x * 4.8 + t_sec * 0.38 + sin(uv_y * 3.1 - t_sec * 0.22) * 1.25);
    float curtain2 = cos(uv_x * 6.2 - t_sec * 0.31 + cos(uv_y * 2.6 + t_sec * 0.19) * 1.15);
    float ribbon_a = pow(clamp(0.5 + 0.5 * curtain1, 0.0, 1.0), 2.4) * smoothstep(0.98, 0.12, uv_y);
    float ribbon_b = pow(clamp(0.5 + 0.5 * curtain2, 0.0, 1.0), 2.8) * smoothstep(0.92, 0.05, 1.0 - uv_y * 0.65);

    vec3 cyan_glow = dark_mode ? vec3(0.14, 0.94, 0.84) : vec3(0.10, 0.76, 0.88);
    vec3 violet_glow = dark_mode ? vec3(0.62, 0.32, 1.00) : vec3(0.58, 0.42, 0.98);
    vec3 gold_caustic = dark_mode ? vec3(1.00, 0.72, 0.36) : vec3(1.00, 0.78, 0.44);

    float fbm = sample_turbulence(px_pos.x * 0.015 + t_sec * 0.12, px_pos.y * 0.015 - t_sec * 0.08);
    vec3 col = sky;
    col = mix(col, cyan_glow, clamp(ribbon_a * (0.46 + 0.34 * fbm), 0.0, 0.82));
    col = mix(col, violet_glow, clamp(ribbon_b * (0.42 + 0.32 * (1.0 - fbm)), 0.0, 0.76));

    float ptr_d = distance(px_pos, pointer_pos);
    float ptr_bloom = exp(-ptr_d * 0.0042) * 0.34;
    col = clamp(col + gold_caustic * (ptr_bloom + pow(ribbon_a * ribbon_b, 1.35) * 0.45), 0.0, 1.0);

    float eff_a = (base_fill.a >= 0.999) ? 0.90 : clamp(base_fill.a, 0.04, 0.98);
    return vec4(col, eff_a);
}

float rain_linear_hold_ramp(float u) {
    const float e = 0.08;
    const float inv_1_minus_e = 1.0 / (1.0 - e);
    if (u < e) {
        return 0.5 * inv_1_minus_e * (u * u / e);
    } else if (u < 1.0 - e) {
        return inv_1_minus_e * (u - 0.5 * e);
    } else {
        float d = 1.0 - u;
        return 1.0 - 0.5 * inv_1_minus_e * (d * d / e);
    }
}

float rain_sticky_saw(float b, float ti) {
    if (ti < b) {
        return rain_linear_hold_ramp(clamp(ti / max(b, 1e-3), 0.0, 1.0));
    } else {
        float s = clamp((ti - b) / max(1.0 - b, 1e-3), 0.0, 1.0);
        return 1.0 - s * s * (3.0 - 2.0 * s);
    }
}

float rain_n11(float p) {
    float q = fract(p * 0.1031);
    q *= q + 33.33;
    q *= q + q;
    return fract(q);
}

vec3 rain_n13(float p) {
    vec3 p3 = fract(vec3(p) * vec3(0.1031, 0.11369, 0.13787));
    p3 += dot(p3, p3.yzx + 19.19);
    return fract(vec3((p3.x + p3.y) * p3.z, (p3.x + p3.z) * p3.y, (p3.y + p3.z) * p3.x));
}

// Zero-preserving C1 liquid coalescing smooth-maximum for non-negative water heightfields:
// - Strictly 0.0 when `a <= 0.0 && b <= 0.0` (preventing any background height floor or cell-border seams!)
// - Forms a plump, smooth surface-tension meniscus bridge wherever two positive liquid domes overlap.
float rain_smax(float a, float b, float k) {
    if (a <= 0.0) {
        return max(b, 0.0);
    }
    if (b <= 0.0) {
        return a;
    }
    float kk = max(k, 1e-4);
    float h = clamp(0.5 + 0.5 * (b - a) / kk, 0.0, 1.0);
    float poly = mix(a, b, h) + kk * h * (1.0 - h);
    float overlap = smoothstep(0.0, kk * 0.42, min(a, b));
    return mix(max(a, b), poly, overlap);
}

// High-volume 3D liquid meniscus dome profile: steep ~78-deg contact wall at the glass triple-line
// and plump, thick liquid arch in Z so irregular coalesced drops stand proud off the glass in 3D!
float rain_dome_profile(float d, float rad) {
    float u = clamp(d / max(rad, 1e-4), 0.0, 1.0);
    float edge_aa = smoothstep(1.0, 0.85, u);
    return pow(max(1.0 - u * u, 0.0), 0.42) * edge_aa;
}

// Evaluates an organic, contact-line-pinned irregular 3D water blob height dome
// parameterized by `irreg in [0.0, 1.0]`:
// - `irreg == 0.0`: 100% perfectly round 3D isotropic circular dome (`length(dp_uv)`).
// - `irreg == 1.0`: maximum organic contact-line-pinned asymmetry (shear + 2nd/3rd/4th harmonics + dual glass FBM + slump).
float rain_irregular_blob_dome(
    vec2 dp_uv,
    float rad_uv,
    vec2 glass_uv,
    vec3 seed_n,
    float gravity_slump,
    float irreg
) {
    if (irreg <= 0.002) {
        float r0 = length(dp_uv);
        return (r0 > rad_uv) ? 0.0 : rain_dome_profile(r0, rad_uv);
    }

    // Laplace surface-tension flexibility: large heavy drops deform strongly over glass imperfections,
    // while tiny condensation beads keep smoother liquid rims without pixel-scale jaggedness!
    float size_flex = smoothstep(0.008, 0.034, rad_uv);
    float flex_hi = 0.28 + 0.72 * size_flex;

    // Per-drop asymmetric diagonal shear & squash scaled continuously by `irreg`
    float shear_x = (seed_n.x - 0.5) * 0.34 * irreg;
    float aspect_x = mix(1.0, mix(0.84, 1.20, fract(seed_n.y * 9.17)), irreg);
    vec2 q = vec2((dp_uv.x + dp_uv.y * shear_x) * aspect_x, dp_uv.y);

    float r_raw = length(q);
    if (r_raw > rad_uv * (1.02 + 0.46 * irreg)) {
        return 0.0;
    }
    // Direction cosines (cx, sy) without any atan() seam, faded smoothly to 0 at center for C^inf 3D apex!
    float inv_r = 1.0 / max(r_raw, rad_uv * 0.18);
    float cx = q.x * inv_r;
    float sy = q.y * inv_r;
    float rim_t = smoothstep(0.05, 0.72, r_raw / max(rad_uv, 1e-4)) * irreg;

    // Per-drop 2-lobe, 3-lobe, and 4-lobe irregular contact-line pinning harmonics
    float c2 = cx * cx - sy * sy;
    float s2 = 2.0 * cx * sy;
    float c3 = cx * (cx * cx - 3.0 * sy * sy);
    float s3 = sy * (3.0 * cx * cx - sy * sy);
    float c4 = c2 * c2 - s2 * s2;
    float s4 = 2.0 * c2 * s2;

    float ph2 = seed_n.x * 6.2831853;
    float ph3 = seed_n.y * 6.2831853;
    float ph4 = fract(seed_n.z * 3.71) * 6.2831853;
    float harmonic_2 = (c2 * cos(ph2) + s2 * sin(ph2)) * (0.12 + 0.10 * seed_n.z);
    float harmonic_3 = (c3 * cos(ph3) + s3 * sin(ph3)) * (0.10 + 0.09 * fract(seed_n.z * 7.3)) * flex_hi;
    float harmonic_4 = (c4 * cos(ph4) + s4 * sin(ph4)) * (0.04 + 0.05 * fract(seed_n.x * 11.7)) * flex_hi;

    // Dual-scale glass-surface hydrophobic/hydrophilic pinning warp (anchored to screen glass_uv so drops morph as they creep!)
    float fbm_macro = sample_turbulence(
        glass_uv.x * 22.0 + seed_n.x * 4.7,
        glass_uv.y * 22.0 + seed_n.y * 4.7
    ) - 0.5;
    float fbm_micro = sample_turbulence(
        glass_uv.x * 46.0 + seed_n.z * 7.1,
        glass_uv.y * 46.0 + seed_n.x * 7.1
    ) - 0.5;

    // Gravity puddle slump: heavier, wider swollen bottom belly (sy < 0), narrower pinned upper tail (sy > 0)
    float slump = -sy * gravity_slump + cx * sy * (seed_n.y - 0.5) * 0.20;

    float eff_rad = rad_uv * clamp(
        1.0 + rim_t * (harmonic_2 + harmonic_3 + harmonic_4 + fbm_macro * 0.34 + fbm_micro * 0.18 * flex_hi + slump),
        0.68,
        1.34
    );
    return rain_dome_profile(r_raw, eff_rad);
}

// Forward declaration so raindrops can refract translucent jellyfish underneath them
vec4 evaluate_translucent_jellyfish(
    vec2 px_local,
    vec2 rect_sz,
    float t_sec,
    vec4 primary_and_int,
    vec4 secondary_and_mode
);

// True Snell's-law scene refraction through the spherical water droplet:
// bends & magnifies underlying app icons (`u_icon_atlas`), text glyphs (`u_glyph_atlas`),
// frosted glass cards/dock, bioluminescent jellyfish, and Vulkan backdrops!
vec4 sample_refracted_scene_under_rain(vec2 refr_px, uint rain_inst_idx) {
    vec3 acc_rgb = vec3(0.0);
    float rem_a = 1.0;
    int start_k = int(rain_inst_idx) - 1;
    int min_k = max(start_k - 160, 0);
    [[dont_unroll]] for (int k = start_k; k >= min_k; --k) {
        SdfInstance other = u_instances.instances[uint(k)];
        uint o_raw = uint(floor(other.params.w + 0.001));
        float o_rot = other.params.w - float(o_raw);
        if (o_rot > 0.01 && o_rot < 0.99) {
            continue;
        }
        vec4 r = other.rect;
        if (refr_px.x < r.x || refr_px.y < r.y || refr_px.x > r.x + r.z || refr_px.y > r.y + r.w) {
            continue;
        }
        if (refr_px.x < other.clip_rect.x || refr_px.y < other.clip_rect.y ||
            refr_px.x > other.clip_rect.x + other.clip_rect.z ||
            refr_px.y > other.clip_rect.y + other.clip_rect.w) {
            continue;
        }
        uint omat = o_raw % 100u;
        if ((omat >= 17u && omat <= 20u) || omat == 22u) {
            continue;
        }
        vec2 o_uv = clamp((refr_px - r.xy) / max(r.zw, vec2(1.0)), 0.0, 1.0);
        vec4 s_col = vec4(0.0);
        if (omat == 14u) {
            vec2 a_uv = mix(other.corner_radii.xy, other.corner_radii.zw, o_uv);
            float cov = textureLod(u_glyph_atlas, a_uv, 0.0).r;
            s_col = vec4(other.fill_color_start.rgb, other.fill_color_start.a * cov);
        } else if (omat == 15u) {
            float od = eval_sdf_shape(refr_px, r, vec4(other.fill_color_end.x), other.params.z);
            if (od < 0.5) {
                vec2 a_uv = mix(other.corner_radii.xy, other.corner_radii.zw, o_uv);
                vec4 tex = textureLod(u_icon_atlas, a_uv, 0.0);
                float e_aa = clamp(0.5 - od, 0.0, 1.0);
                s_col = vec4(tex.rgb * other.fill_color_start.rgb, tex.a * other.fill_color_start.a * e_aa);
            }
        } else if (omat == 21u) {
            s_col = evaluate_translucent_jellyfish(
                refr_px - r.xy,
                r.zw,
                pc.time_sec,
                other.fill_color_start,
                other.fill_color_end
            );
        } else {
            float od = eval_sdf_shape(refr_px, r, other.corner_radii, other.params.z);
            if (od < 0.5) {
                float e_aa = clamp(0.5 - od, 0.0, 1.0);
                vec4 fc = mix(other.fill_color_start, other.fill_color_end, o_uv.y);
                if (omat == 16u) {
                    fc = evaluate_aurora_luminosity(
                        o_uv.x,
                        o_uv.y,
                        refr_px - r.xy,
                        pc.pointer - r.xy,
                        pc.time_sec,
                        other.fill_color_start
                    );
                } else if (omat == 12u) {
                    bool dt = ((other.fill_color_start.r + other.fill_color_start.g + other.fill_color_start.b) < 1.5);
                    fc = evaluate_electric_jellyfish_backdrop(o_uv.x, o_uv.y, max(r.z, 1.0), max(r.w, 1.0), pc.time_sec, dt);
                    fc.a = 0.94;
                } else if (omat == 1u || omat == 9u || omat == 13u) {
                    fc.rgb = clamp(fc.rgb + vec3(0.06 * (1.0 - o_uv.y)), 0.0, 1.0);
                }
                float obw = other.params.x;
                if (obw > 0.0 && od >= -obw) {
                    float ba = clamp(other.border_color.a, 0.0, 1.0);
                    fc.rgb = mix(fc.rgb, other.border_color.rgb, ba);
                    fc.a = max(fc.a, ba);
                }
                s_col = vec4(fc.rgb, clamp(fc.a * e_aa, 0.0, 1.0));
            }
        }
        if (s_col.a > 0.005) {
            acc_rgb += rem_a * s_col.rgb * s_col.a;
            rem_a *= (1.0 - s_col.a);
            if (rem_a < 0.02) {
                break;
            }
        }
    }
    float cov_a = clamp(1.0 - rem_a, 0.0, 1.0);
    if (cov_a <= 0.005) {
        return vec4(0.0);
    }
    return vec4(clamp(acc_rgb / cov_a, 0.0, 1.0), cov_a);
}

float rain_static_drops(vec2 uv, float dens, float irreg, float size_scale) {
    // Ultra-fine stationary physical condensation micro-dew on unwiped glass (NO fade-in, NO fade-out —
    // persists at constant volume until physically swept clean by a passing raindrop's trail!)
    float g1 = 44.0 / size_scale;
    float thresh1 = mix(0.93, 0.38, dens);
    vec2 uv1 = uv * g1;
    vec2 id1 = floor(uv1);
    vec2 st1 = fract(uv1) - 0.5;
    vec3 n1 = rain_n13(id1.x * 107.45 + id1.y * 3543.654);
    float c1 = 0.0;
    if (n1.z > thresh1) {
        vec2 p1 = (n1.xy - 0.5) * 0.46;
        float r1 = (0.10 + 0.13 * fract(n1.z * 9.73)) / g1;
        vec2 dp1 = (st1 - p1) / g1;
        c1 = rain_irregular_blob_dome(dp1, r1, uv, n1, 0.09, irreg) * (0.11 + 0.12 * (r1 * g1 / 0.23));
    }

    float g2 = 72.0 / size_scale;
    float thresh2 = mix(0.96, 0.46, dens);
    vec2 uv2 = uv * g2 + vec2(4.17, 7.31);
    vec2 id2 = floor(uv2);
    vec2 st2 = fract(uv2) - 0.5;
    vec3 n2 = rain_n13(id2.x * 193.17 + id2.y * 2189.43);
    float c2 = 0.0;
    if (n2.z > thresh2) {
        vec2 p2 = (n2.xy - 0.5) * 0.48;
        float r2 = (0.09 + 0.12 * fract(n2.z * 13.37)) / g2;
        vec2 dp2 = (st2 - p2) / g2;
        c2 = rain_irregular_blob_dome(dp2, r2, uv, n2, 0.07, irreg) * 0.09;
    }
    return rain_smax(c1, c2, 0.024);
}

// Unified Lagrangian 3D raindrop stream:
// - ZERO fade-in and ZERO fade-out: every single drop `(col_id, id_y)` keeps invariant Lagrangian ID `id_y`
//   and full 100% 3D volume as it slides strictly downward and drips completely off the bottom of the screen!
// - Most drops (~88..92%) originate above the top edge (`uv_half_h + 0.65`) and drip down from the top.
// - Just the occasional drop (`midscreen_prob ~ 0.08..0.12`, ~11%) lands INSTANTLY (`drop_uv_y <= birth_uv_y`, zero fade-in!)
//   at a random mid-screen point right at the start of its sticky pinning hold (`ti == 0.04`), leaves zero trail
//   above `birth_uv_y`, and then drips all the way down off the bottom of the screen!
vec2 rain_drop_layer(
    vec2 uv_in,
    float uv_half_h,
    float t,
    float seed_offset,
    vec2 grid,
    float height_scale,
    float spawn_thresh,
    float midscreen_prob,
    float dens,
    float irreg
) {
    vec2 UV = vec2(uv_in.x + seed_offset * 0.173, uv_in.y);
    float col_id = floor(UV.x * grid.x);
    float col_speed = mix(0.54, 1.44, rain_n11(col_id * 23.17 + seed_offset * 3.1));
    float col_phase = rain_n11(col_id * 7.91 + seed_offset);
    float tc = t * col_speed + col_phase * 7.0;

    // Scroll by 1.00 cell per unit `tc`: max y'(ti) = k_hold <= 0.982 < 1.00 -> NEVER moves upward!
    float uv_y_cells = UV.y * grid.y + tc + col_phase;
    float id_y = floor(uv_y_cells);
    vec3 n = rain_n13(col_id * 35.2 + id_y * 2376.1 + seed_offset * 91.7);
    if (n.y < spawn_thresh) {
        return vec2(0.0);
    }

    vec2 st = vec2(fract(UV.x * grid.x) - 0.5, fract(uv_y_cells));

    float b_stick = mix(0.76, 0.86, fract(n.z * 5.71));
    float k_hold = mix(0.88, 0.982, fract(n.x * 7.13));
    float stick_amp = b_stick * 0.92 * k_hold;

    // Decide whether this drop drips from the top (~89%) or occasionally hits mid-screen (~11%):
    float appear_roll = fract(n.x * 19.37 + n.z * 7.13);
    bool is_midscreen_hit = (appear_roll < midscreen_prob);
    float birth_uv_y = is_midscreen_hit
        ? mix(-0.26 * uv_half_h, 0.80 * uv_half_h, fract(n.z * 13.91 + n.y * 5.17))
        : (uv_half_h + 0.65);

    // Align stick-slip phase for occasional mid-screen drops so at the exact instant `drop_uv_y == birth_uv_y`,
    // `ti == 0.04` (the drop hits instantaneously at full 3D volume and clings where it hit before dripping down!)
    float ti_phase = n.z;
    if (is_midscreen_hit) {
        float y_at_04 = (rain_sticky_saw(b_stick, 0.04) - 0.5) * stick_amp + 0.49;
        float tc_birth = id_y + y_at_04 - col_phase - birth_uv_y * grid.y;
        ti_phase = 0.04 - tc_birth;
    }

    float ti = fract(tc + ti_phase);
    float y = (rain_sticky_saw(b_stick, ti) - 0.5) * stick_amp + 0.49;

    // Exact screen UV.y of the drop head center
    float drop_uv_y = (id_y + y - col_phase - tc) / grid.y;

    // Instant physical arrival: before `drop_uv_y` reaches `birth_uv_y`, drop hasn't landed yet;
    // the exact frame `drop_uv_y <= birth_uv_y`, it is 100% present on glass with ZERO fade-in!
    if (drop_uv_y > birth_uv_y) {
        return vec2(0.0);
    }

    float base_x = (n.x - 0.5) * 0.22;
    float amp_x = (0.13 - min(abs(base_x), 0.11)) * (0.45 + 0.55 * n.z);

    float wy_head = drop_uv_y * 8.6 + n.x * 6.2831853 + seed_offset;
    float wig_head = sin(wy_head + sin(wy_head + sin(wy_head) * 0.55));
    float x_head = base_x + wig_head * amp_x;

    float wy_trail = UV.y * 8.6 + n.x * 6.2831853 + seed_offset;
    float wig_trail = sin(wy_trail + sin(wy_trail + sin(wy_trail) * 0.55));
    float x_trail = base_x + wig_trail * amp_x;

    float sz = mix(0.78, 1.18, fract(n.y * 13.7));
    float age_uv = max(birth_uv_y - drop_uv_y, 0.0);
    // Crisp 30ms surface-tension splash-radius settle right on instant impact (constant 100% height, NO fade-in!)
    float splash_settle = is_midscreen_hit ? (1.0 + 0.10 * exp(-age_uv * 95.0)) : 1.0;
    float rad_uv = (0.225 * sz * splash_settle * (1.07 - 0.07 * irreg)) / grid.x;

    float surge = smoothstep(b_stick - 0.03, b_stick + 0.05, ti) * smoothstep(1.0, 0.96, ti);
    vec2 dp_uv = vec2((st.x - x_head) / grid.x, (st.y - y) / grid.y);
    vec2 dp_deformed = mix(dp_uv, vec2(dp_uv.x * (1.0 + 0.10 * surge), dp_uv.y * (0.94 - 0.16 * surge)), irreg);
    float main_blob = rain_irregular_blob_dome(dp_deformed, rad_uv, UV, n, 0.20 + 0.08 * (1.0 - surge), irreg);

    float main_drop = main_blob * sz * height_scale;
    if (irreg > 0.005) {
        float lobe_gain = smoothstep(0.0, 1.0, irreg);
        float side_sign = (fract(n.z * 9.7) < 0.5) ? -1.0 : 1.0;
        vec2 side_off = vec2(
            side_sign * (0.24 + 0.18 * fract(n.x * 13.3)),
            -0.14 + 0.30 * fract(n.y * 11.1)
        ) * rad_uv * lobe_gain;
        float side_lobe = rain_irregular_blob_dome(
            dp_uv - side_off,
            rad_uv * (0.52 + 0.14 * fract(n.z * 6.3)) * lobe_gain,
            UV + vec2(3.1, 1.4),
            n.zxy,
            0.16,
            irreg
        ) * 0.84 * lobe_gain;

        float tail_slide = is_midscreen_hit ? smoothstep(0.004, 0.045, age_uv) : 1.0;
        vec2 tail_off = vec2(
            (fract(n.y * 17.3) - 0.5) * 0.30,
            (0.36 + 0.18 * fract(n.x * 9.1) + 0.14 * surge) * tail_slide
        ) * rad_uv * lobe_gain;
        float tail_lobe = rain_irregular_blob_dome(
            dp_uv - tail_off,
            rad_uv * (0.40 + 0.12 * fract(n.y * 6.7)) * lobe_gain,
            UV + vec2(1.7, 2.3),
            n.yzx,
            0.10,
            irreg
        ) * 0.70 * lobe_gain * tail_slide;

        float merged_puddle = rain_smax(main_blob, side_lobe, 0.18 * lobe_gain);
        main_drop = rain_smax(merged_puddle, tail_lobe, 0.14 * lobe_gain) * sz * height_scale;
    }

    // Wiped wet trail, stretched sticky trailing bridge, & fine residual micro-mist
    // (For occasional mid-screen hits, `below_birth` clips the trail strictly below `birth_uv_y`!)
    float below_birth = is_midscreen_hit
        ? (smoothstep(birth_uv_y + 0.005, birth_uv_y - 0.016, UV.y) * smoothstep(0.003, 0.024, age_uv))
        : 1.0;
    float r = sqrt(smoothstep(1.0, y, st.y));
    float cd_uv = abs(st.x - x_trail) / grid.x;
    float trail_front = smoothstep(-0.015 * grid.y, 0.025 * grid.y, st.y - y) * below_birth;
    float trail = smoothstep(rad_uv * 0.94 * r, rad_uv * 0.14 * r * r, cd_uv) * trail_front * r;

    float near_head = exp(-max(st.y - y, 0.0) * (10.0 - 4.0 * surge)) * trail_front;
    float neck_rad = rad_uv * (0.28 + 0.18 * surge);
    float neck_dp_x = abs(st.x - mix(x_trail, x_head, near_head)) / grid.x;
    float liquid_neck = rain_dome_profile(neck_dp_x, neck_rad) * near_head * (0.34 + 0.18 * surge) * height_scale * irreg;

    float droplets = 0.0;
    float bead_thresh = mix(0.88, 0.42, dens);
    if (trail_front > 0.004 && cd_uv < rad_uv * 0.96) {
        float bead_freq = 16.0 * (grid.x / 6.4);
        float base_slot = floor(UV.y * bead_freq);
        for (int s_off = 0; s_off <= 1; ++s_off) {
            float slot_id = base_slot + float(s_off) - (fract(UV.y * bead_freq) < 0.5 ? 1.0 : 0.0);
            float b_hash = rain_n11(slot_id * 71.3 + col_id * 19.7 + seed_offset * 13.0);
            if (b_hash > bead_thresh) {
                float slot_y_uv = (slot_id + 0.16 + 0.68 * fract(b_hash * 9.3)) / bead_freq;
                float wy_b = slot_y_uv * 8.6 + n.x * 6.2831853 + seed_offset;
                float wig_b = sin(wy_b + sin(wy_b + sin(wy_b) * 0.55));
                float x_b = base_x + wig_b * amp_x + (fract(b_hash * 29.1) - 0.5) * 0.04 * irreg;
                vec2 bead_dp = vec2((st.x - x_b) / grid.x, UV.y - slot_y_uv);
                float bead_scale = (0.08 + 0.10 * fract(b_hash * 17.3)) * r;
                float bead_rad = rad_uv * max(bead_scale, 0.015);
                vec3 bn = vec3(b_hash, fract(b_hash * 5.7), fract(b_hash * 13.1));
                float b_dome = rain_irregular_blob_dome(bead_dp, bead_rad, UV, bn, 0.14, irreg)
                    * bead_scale * height_scale * 1.15;
                droplets = max(droplets, b_dome * trail_front);
            }
        }
    }

    float cell_edge_guard = smoothstep(0.005, 0.035, st.y) * smoothstep(0.995, 0.965, st.y);
    float head_with_neck = rain_smax(main_drop * cell_edge_guard, liquid_neck * cell_edge_guard, 0.08 * height_scale);
    float m = rain_smax(head_with_neck, droplets, 0.048 * height_scale);
    return vec2(m, trail);
}

vec2 rain_drops_field(vec2 uv, float uv_half_h, float t, float dens, float irreg, float size_scale) {
    float s = rain_static_drops(uv, dens, irreg, size_scale);
    float t_sz = t / sqrt(size_scale);
    // Most drops (~89%) drip continuously from the top all the way off the bottom of the screen;
    // just the occasional drop (~11%) hits instantaneously mid-screen and drips all the way off the bottom!
    vec2 l1 = rain_drop_layer(uv, uv_half_h, t_sz, 0.0, vec2(6.4, 1.05) / size_scale, 0.98, mix(0.86, 0.24, dens), 0.12, dens, irreg);
    vec2 l2 = rain_drop_layer(uv, uv_half_h, t_sz * 1.16 + 7.3, 37.0, vec2(10.6, 1.45) / size_scale, 0.68, mix(0.91, 0.26, dens), 0.12, dens, irreg);
    vec2 l3 = rain_drop_layer(uv, uv_half_h, t_sz * 1.28 + 19.1, 83.0, vec2(4.6, 0.85) / size_scale, 1.16, mix(0.95, 0.60, dens), 0.08, dens, irreg);
    vec2 l4 = rain_drop_layer(uv, uv_half_h, t_sz * 0.72 + 31.7, 137.0, vec2(15.2, 2.05) / size_scale, 0.54, mix(0.91, 0.24, dens), 0.12, dens, irreg);

    float trails = max(max(l1.y, l2.y), max(l3.y, l4.y));
    s *= (1.0 - clamp(trails * 3.2, 0.0, 0.995));

    float coalesce_k = mix(0.045, 0.105, irreg);
    float m12 = rain_smax(l1.x, l2.x, coalesce_k);
    float m124 = rain_smax(m12, l4.x, coalesce_k * 0.86);
    float moving = rain_smax(m124, l3.x, coalesce_k * 1.14);
    float h = rain_smax(s, moving, mix(0.020, 0.048, irreg));
    return vec2(h, trails);
}

vec4 evaluate_global_raindrops(
    vec2 screen_px,
    vec2 local_px,
    vec2 rect_sz,
    float t_sec,
    float intensity,
    float density_in,
    float irreg_in,
    float scale_in,
    uint rain_inst_idx
) {
    float scale_ref = max(min(rect_sz.x, rect_sz.y), 320.0) * 0.94;
    float uv_half_h = (0.5 * rect_sz.y) / scale_ref;
    // Flip Y so +uv.y points UP on screen, matching Shadertoy lighting conventions
    vec2 uv = vec2(local_px.x - 0.5 * rect_sz.x, 0.5 * rect_sz.y - local_px.y) / scale_ref;
    float t = t_sec * 0.23;
    float eff_int = clamp(intensity, 0.12, 1.0);
    float dens = clamp((density_in - 0.10) / 0.90, 0.0, 1.0);
    float irreg = clamp(irreg_in, 0.0, 1.0);
    float size_scale = clamp(scale_in, 0.40, 2.00);

    vec2 c = rain_drops_field(uv, uv_half_h, t, dens, irreg, size_scale);

    // 3D OVERHANG CAST SHADOW & FOCUSED CAUSTIC ON THE GLASS BELOW-RIGHT OF EVERY 3D DROP:
    vec2 shadow_probe_uv = uv + (vec2(-2.1, 3.6) * sqrt(size_scale)) / scale_ref;
    float h_overhang = rain_drops_field(shadow_probe_uv, uv_half_h, t, dens, irreg, size_scale).x;

    float wipe = smoothstep(0.015, 0.26, c.y);
    float mist_grain = 0.88 + 0.12 * sample_turbulence(local_px.x * 0.035, local_px.y * 0.035);
    float mist_a = 0.085 * eff_int * (0.32 + 0.68 * dens) * (1.0 - wipe) * mist_grain;
    float track_sheen = wipe * (1.0 - wipe) * 4.0 * 0.048 * eff_int;

    if (c.x <= 0.001) {
        float ext_shadow = smoothstep(0.04, 0.38, h_overhang) * 0.44 * eff_int;
        float bg_a = clamp(mist_a + track_sheen + ext_shadow, 0.0, 0.50);
        if (bg_a <= 0.002) {
            return vec4(0.0);
        }
        vec3 mist_rgb = mix(vec3(0.74, 0.83, 0.94), vec3(0.90, 0.96, 1.00), clamp(track_sheen * 12.0, 0.0, 1.0));
        vec3 ext_rgb = mix(mist_rgb, vec3(0.012, 0.025, 0.060), clamp(ext_shadow / max(bg_a, 1e-4), 0.0, 1.0));
        return vec4(ext_rgb, bg_a);
    }

    // Analytical finite-difference surface gradient across 1.15 logical pixels for deep 3D liquid normals
    float eps = 1.15 / scale_ref;
    float hx = rain_drops_field(uv + vec2(eps, 0.0), uv_half_h, t, dens, irreg, size_scale).x;
    float hy = rain_drops_field(uv + vec2(0.0, eps), uv_half_h, t, dens, irreg, size_scale).x;
    float dh_dx = hx - c.x;
    float dh_dy = hy - c.x;

    // Scale normal steepness with `sqrt(size_scale)` so both small and giant drops preserve steep 3D meniscus bevels!
    float z_steep = 26.0 * sqrt(size_scale);
    vec3 n3 = normalize(vec3(-dh_dx * z_steep, -dh_dy * z_steep, 1.0));
    float nz = clamp(n3.z, 0.0, 1.0);
    float slope = clamp(1.0 - nz, 0.0, 1.0);
    float dome_depth = smoothstep(0.02, 0.55, c.x);
    float edge_aa = smoothstep(0.001, 0.018, c.x);

    // 1. FULL-DOME 3D GPU SCENE REFRACTION: convex 3D liquid lens magnifies interior & bends steep meniscus walls
    float lens_disp = 34.0 * mix(0.76, 1.28, clamp((size_scale - 0.50) / 1.20, 0.0, 1.0));
    vec2 refr_offset = vec2(n3.x, -n3.y) * (lens_disp * (0.36 + 0.64 * dome_depth));
    vec4 refr_scene = sample_refracted_scene_under_rain(screen_px - refr_offset, rain_inst_idx);

    // 2. TRUE VOLUMETRIC 3D SHADING ACROSS THE ENTIRE DOME (no hollow-ring interior blackout!):
    // (a) Volumetric lower-right internal 3D caustic pool focused through the thick convex water volume
    vec3 l_belly_pool = normalize(vec3(0.32, -0.68, 0.66));
    float belly_caustic_pool = pow(max(dot(n3, l_belly_pool), 0.0), 3.4)
        * smoothstep(0.02, 0.34, c.x) * (0.55 + 0.45 * dome_depth) * 0.95;

    // (b) Upper-left 3D dome sky reflection + contoured glossy window ridge + crisp pinpoint highlight
    vec3 l_spec1 = normalize(vec3(-0.40, 0.62, 0.67));
    float ndotl1 = max(dot(n3, l_spec1), 0.0);
    float spec_pin = pow(ndotl1, 56.0) * 2.50;
    float spec_ridge = smoothstep(0.81, 0.95, ndotl1) * 0.92 * smoothstep(0.02, 0.16, c.x);
    float dome_sky_grad = pow(ndotl1, 5.5) * 0.34 * smoothstep(0.02, 0.25, c.x);

    // (c) Concentrated lower-right caustic rim & warm refractive dispersion glint
    vec3 l_caus = normalize(vec3(0.36, -0.76, 0.54));
    float caustic_rim = pow(max(dot(n3, l_caus), 0.0), 7.0) * smoothstep(0.015, 0.18, c.x) * (0.35 + 0.65 * slope) * 1.65;
    float caus_warm = pow(max(dot(n3, normalize(vec3(0.26, -0.68, 0.68))), 0.0), 8.5) * (0.30 + 0.70 * slope) * 0.62;

    // (d) Deep 3D upper-left total-internal-reflection meniscus wall + 360-deg surface-tension rim
    float contact_bevel = pow(slope, 1.55) * smoothstep(0.002, 0.055, c.x);
    float upper_shadow_wall = 0.30 + 0.70 * clamp(n3.y * 0.80 - n3.x * 0.32 + 0.24, 0.0, 1.0);
    float thin_fresnel = pow(slope, 2.9) * (0.34 + 0.26 * clamp(-n3.y, 0.0, 1.0));
    float total_spec = spec_pin + spec_ridge;
    float hi_mask = clamp(total_spec + caustic_rim * 0.90 + thin_fresnel * 0.60, 0.0, 1.0);
    // Internal 3D self-thickness absorption near the upper-left wall so the drop looks thick & volumetric
    float dark_w = clamp(
        (contact_bevel * upper_shadow_wall * 0.80 + dome_depth * clamp(n3.y * 0.7 - n3.x * 0.3, 0.0, 1.0) * 0.16)
        * (1.0 - hi_mask * 0.82),
        0.0,
        0.68
    );

    float light_w = clamp(
        belly_caustic_pool * 0.62 + dome_sky_grad + total_spec + caustic_rim + caus_warm * 0.38 + thin_fresnel,
        0.0,
        1.95
    );

    vec3 upper_refract_rgb = vec3(0.012, 0.030, 0.074);
    vec3 belly_sky_rgb = vec3(0.78, 0.91, 1.00);
    vec3 caustic_rgb = mix(vec3(0.86, 0.98, 1.00), vec3(1.00, 0.95, 0.84), clamp(caus_warm, 0.0, 0.70));

    float w_dark = dark_w * 0.98;
    float w_belly = 0.014 + belly_caustic_pool * 0.78 + dome_sky_grad * 0.95 + thin_fresnel * 1.10;
    float w_caus = (caustic_rim + caus_warm * 0.38) * 1.20;
    float w_pin = total_spec * 1.40;
    float weight_sum = max(w_dark + w_belly + w_caus + w_pin, 1e-4);

    vec3 glass_optics_rgb = clamp(
        (upper_refract_rgb * w_dark + belly_sky_rgb * w_belly + caustic_rgb * w_caus + vec3(1.0) * w_pin) / weight_sum,
        0.0,
        1.0
    );
    float optics_a = clamp((0.032 + dome_depth * 0.08 + dark_w * 0.90 + light_w * 0.82) * edge_aa, 0.0, 0.98);

    if (refr_scene.a > 0.01) {
        float lens_a = clamp(refr_scene.a * edge_aa * (0.90 + 0.10 * slope), 0.0, 0.98);
        // Deep 3D liquid wall darkening + volumetric lower-right caustic glow + crisp 3D dome specular
        vec3 refr_lit = refr_scene.rgb * (1.0 - dark_w * 0.66) + belly_sky_rgb * (belly_caustic_pool * 0.22);
        refr_lit = mix(refr_lit, glass_optics_rgb, clamp(optics_a * 0.62, 0.0, 0.88));
        refr_lit = clamp(refr_lit + vec3(total_spec * 0.68 + caustic_rim * 0.34), 0.0, 1.0);
        float combined_a = clamp(max(lens_a, optics_a) * clamp(eff_int * 1.18, 0.24, 1.24), 0.0, 0.98);
        return vec4(refr_lit, combined_a);
    }

    float final_a = clamp(optics_a * clamp(eff_int * 1.18, 0.22, 1.24), 0.0, 0.98);
    return vec4(glass_optics_rgb, final_a);
}

vec4 evaluate_global_fog(
    vec2 px,
    vec2 uv,
    vec2 pointer_pos,
    float t_sec,
    float intensity,
    float density_in,
    float irreg_in,
    float scale_in
) {
    float dens = clamp((density_in - 0.10) / 0.90, 0.0, 1.0);
    float irreg = clamp(irreg_in, 0.0, 1.0);
    float sc = clamp(scale_in, 0.40, 2.00);
    vec2 spx = px / sc;
    float bank1 = sample_warped_fire(spx.x * 0.0034 - t_sec * 0.048, spx.y * 0.0044 + t_sec * 0.014);
    float bank2 = sample_turbulence(spx.x * 0.0062 + t_sec * 0.034, spx.y * 0.0070 - t_sec * 0.012);
    float wisps = sample_warped_fire(
        spx.x * (0.0075 + 0.0055 * irreg) - t_sec * 0.068,
        spx.y * (0.0080 + 0.0055 * irreg) + bank2 * (0.12 + 0.56 * irreg)
    );
    // At irreg == 0.0: smooth horizontal laminar mist strata; at irreg == 1.0: swirling ragged FBM cloud wisps
    float laminar_sheet = 0.52 + 0.24 * sin((uv.y / sc) * 6.2831853 - t_sec * 0.18) + (bank1 - 0.5) * 0.22;
    float turbulent_fog = bank1 * 0.44 + bank2 * 0.26 + wisps * 0.42 - 0.14;
    float raw_fog = clamp(mix(laminar_sheet, turbulent_fog, irreg), 0.0, 1.0);
    float strata = 0.58 + 0.42 * smoothstep(0.05, 0.95, uv.y);
    float ptr_clear = 1.0 - 0.48 * exp(-distance(px, pointer_pos) * 0.0085);
    float low_cut = mix(0.48, 0.03, dens);
    float high_cut = mix(0.96, 0.78, dens);
    float fog_cov = smoothstep(low_cut, high_cut, raw_fog) * strata * ptr_clear;
    vec3 mist_low = vec3(0.72, 0.80, 0.90);
    vec3 mist_high = vec3(0.92, 0.96, 1.00);
    vec3 col = mix(mist_low, mist_high, clamp(mix(0.55, bank1 * 0.72 + 0.20, 0.25 + 0.75 * irreg), 0.0, 1.0));
    float a = clamp(fog_cov * (0.36 + 0.26 * dens) * clamp(intensity, 0.12, 1.0), 0.0, 0.72);
    return vec4(col, a);
}

vec4 evaluate_global_rising_smoke(
    vec2 px,
    vec2 uv,
    vec2 pointer_pos,
    float t_sec,
    float intensity,
    float density_in,
    float irreg_in,
    float scale_in
) {
    float dens = clamp((density_in - 0.10) / 0.90, 0.0, 1.0);
    float irreg = clamp(irreg_in, 0.0, 1.0);
    float sc = clamp(scale_in, 0.40, 2.00);
    vec2 spx = px / sc;
    float rise_alt = clamp(1.0 - uv.y, 0.0, 1.0);
    float wind = clamp((px.x - pointer_pos.x) * 0.00065, -0.32, 0.32) * rise_alt;
    float curl_scale = 0.12 + 1.24 * irreg;
    float sway1 = sin(t_sec * 0.52 - uv.y * 4.4) * (0.16 + 0.34 * rise_alt) * curl_scale;
    float sway2 = cos(t_sec * 0.41 - uv.y * 6.1 + 1.7) * (0.12 + 0.24 * rise_alt) * curl_scale;

    // Positive +t_sec on ny causes features to advect UPWARD (-py) as time advances
    float p1 = sample_warped_fire(spx.x * 0.0056 + sway1 + wind, spx.y * 0.0060 + t_sec * 0.29);
    float p2 = sample_warped_fire(spx.x * 0.0112 - sway2 + 4.3, spx.y * 0.0118 + t_sec * 0.46);
    float laminar_ribbons = 0.54 + 0.34 * sin(spx.x * 0.024 + wind * 2.2) * (0.7 + 0.3 * p1);
    float turbulent_plumes = p1 * 0.58 + p2 * 0.52;
    float plume_field = mix(laminar_ribbons, turbulent_plumes, irreg);
    float tendril = smoothstep(mix(0.60, 0.15, dens), mix(0.95, 0.72, dens), plume_field);
    float vertical_env = (0.50 + 0.50 * smoothstep(0.0, 0.72, uv.y)) * smoothstep(0.0, 0.08, uv.y + 0.03);
    float smoke_cov = tendril * vertical_env;

    vec3 dark_ash = vec3(0.46, 0.52, 0.60);
    vec3 lit_vapor = vec3(0.88, 0.92, 0.98);
    vec3 col = mix(dark_ash, lit_vapor, clamp(p1 * (0.35 + 0.50 * irreg) + 0.24, 0.0, 1.0));
    float a = clamp(smoke_cov * (0.42 + 0.24 * dens) * clamp(intensity, 0.12, 1.0), 0.0, 0.74);
    return vec4(col, a);
}

vec4 evaluate_global_candlelight(
    vec2 px,
    vec2 uv,
    vec2 rect_sz,
    float t_sec,
    float intensity,
    float density_in,
    float irreg_in,
    float scale_in
) {
    float dens = clamp((density_in - 0.10) / 0.90, 0.0, 1.0);
    float irreg = clamp(irreg_in, 0.0, 1.0);
    float sc = clamp(scale_in, 0.40, 2.00);
    float inv_sc = 1.0 / sc;
    float draft = (sample_turbulence(t_sec * 0.48, 1.7) - 0.5) * irreg;
    float draft2 = (sample_turbulence(3.1, t_sec * 0.62) - 0.5) * irreg;
    float raw_flicker = 0.82 + 0.10 * sin(t_sec * 6.9) + 0.06 * sin(t_sec * 14.7 + 1.1)
        + 0.04 * cos(t_sec * 23.3) + draft * 0.36;
    // At irreg == 0.0: calm, steady draft-free flame (`flicker == 1.0`); at irreg == 1.0: lively windy draft flicker
    float flicker = clamp(mix(1.0, raw_flicker, irreg), 0.48, 1.18);
    float aspect = max(rect_sz.x / max(rect_sz.y, 1.0), 0.35);
    float sway_x = (sin(t_sec * 2.2) * 0.018 + draft * 0.042) * irreg;
    float sway_y = (cos(t_sec * 3.1) * 0.010 + draft2 * 0.024) * irreg;

    // Primary reflected candle flame + density-controlled ghost, companion, and 3rd distant candle reflection
    vec2 f1 = vec2(0.74 + sway_x, 0.70 + sway_y);
    vec2 f1_ghost = f1 + vec2(0.028, -0.020) * sc;
    vec2 f2 = vec2(0.22 - sway_x * 0.65, 0.78 - sway_y * 0.5);
    vec2 f3 = vec2(0.49 + sway_x * 0.45, 0.84 + sway_y * 0.35);

    vec2 d1 = vec2((uv.x - f1.x) * aspect, (uv.y - f1.y) * 0.62) * inv_sc;
    if (uv.y < f1.y) {
        float tip_waver = sin(((f1.y - uv.y) * inv_sc) * 24.0 - t_sec * 7.5) * 0.018 * irreg;
        d1.x = (d1.x + tip_waver) * (1.0 + ((f1.y - uv.y) * inv_sc) * 2.6);
    }
    float r1 = length(d1);

    vec2 dg = vec2((uv.x - f1_ghost.x) * aspect, (uv.y - f1_ghost.y) * 0.65) * inv_sc;
    float rg = length(dg);

    vec2 d2 = vec2((uv.x - f2.x) * aspect, (uv.y - f2.y) * 0.68) * inv_sc;
    float r2 = length(d2);

    vec2 d3 = vec2((uv.x - f3.x) * aspect, (uv.y - f3.y) * 0.72) * inv_sc;
    float r3 = length(d3);

    float bloom_spread = 1.6 + 1.2 * (1.0 - dens);
    float core1 = exp(-r1 * 21.0) * flicker;
    float mid1 = exp(-r1 * 6.8) * flicker;
    float bloom1 = exp(-r1 * bloom_spread) * (0.75 + 0.25 * flicker) * (0.65 + 0.50 * dens);
    float ghost = exp(-rg * 13.0) * flicker * 0.34 * (0.25 + 0.90 * dens);
    float companion = (exp(-r2 * 14.0) * 0.48 + exp(-r2 * 3.0) * 0.40)
        * (1.0 + 0.18 * irreg * sin(t_sec * 5.4 + 2.0))
        * smoothstep(0.08, 0.65, dens);
    float candle3 = (exp(-r3 * 16.0) * 0.40 + exp(-r3 * 3.6) * 0.30)
        * (1.0 + 0.16 * irreg * cos(t_sec * 6.1 + 1.1))
        * smoothstep(0.48, 0.96, dens);

    // Warm glass-edge & diagonal specular reflection caustics scaled by `dens`
    float edge_x = min(uv.x, 1.0 - uv.x);
    float edge_y = min(uv.y, 1.0 - uv.y);
    float rim_warmth = exp(-min(edge_x, edge_y) * 11.0) * (0.08 + 0.22 * dens) * flicker;
    float glass_sweep = pow(clamp(1.0 - abs((uv.x * 0.65 + uv.y * 0.45) - 0.72 - sway_x * 0.8) * 3.6, 0.0, 1.0), 2.0)
        * (0.10 + 0.14 * dens) * flicker;

    vec3 deep_amber = vec3(0.92, 0.36, 0.06);
    vec3 honey_gold = vec3(1.00, 0.66, 0.20);
    vec3 candle_ivory = vec3(1.00, 0.96, 0.80);

    vec3 col = deep_amber * (bloom1 * 0.55 + (companion + candle3) * 0.45 + rim_warmth + glass_sweep)
        + honey_gold * (mid1 * 0.68 + ghost * 0.70 + (companion + candle3) * 0.35 + glass_sweep * 0.6)
        + candle_ivory * (core1 * 0.92 + ghost * 0.35 + candle3 * 0.25);
    float lum = clamp(
        bloom1 * 0.26 + mid1 * 0.34 + core1 * 0.48 + ghost * 0.22 + (companion + candle3) * 0.24 + rim_warmth + glass_sweep,
        0.0,
        0.88
    );
    vec3 norm_col = clamp(col / max(lum, 0.22), 0.0, 1.0);
    float a = clamp(lum * clamp(intensity, 0.12, 1.0), 0.0, 0.82);
    return vec4(norm_col, a);
}

// ============================================================================
// Translucent Bioluminescent Jellyfish Circle Lights (`mat == 21u`)
// Renders Iguanodon's signature abstract circular bioluminescent radial light
// blooms (slowly orbiting, gently breathing diffused frosted-glass light orbs
// with incandescent cores and zero legs/tentacles) with strict `alpha == 0.0`
// outside the blooms so the user's existing wallpaper shines cleanly through
// underneath all desktop icons, widgets, and dock.
// ============================================================================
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

    vec2 base_pos[7] = vec2[7](
        vec2(0.165, 0.295),
        vec2(0.335, 0.660),
        vec2(0.135, 0.750),
        vec2(0.485, 0.300),
        vec2(0.635, 0.710),
        vec2(0.785, 0.265),
        vec2(0.875, 0.680)
    );
    vec2 orbit[7] = vec2[7](
        vec2(0.032, 0.052),
        vec2(0.038, 0.062),
        vec2(0.030, 0.048),
        vec2(0.040, 0.065),
        vec2(0.036, 0.058),
        vec2(0.036, 0.060),
        vec2(0.032, 0.054)
    );
    float rad_fac[7] = float[7](0.86, 1.02, 0.78, 0.94, 0.88, 0.96, 0.84);
    float speed_mul[7] = float[7](1.0, -0.8, 1.1, 0.9, -1.0, -0.85, 0.95);
    float phase_off[7] = float[7](0.0, 1.4, 4.1, 2.7, 5.2, 1.9, 3.5);

    // Match the calm 22s Lissajous drift and 6s breathing pulse of Iguanodon's default ElectricJellyfish theme
    float drift_phase = t_sec * (6.28318530718 / 22.0);
    float pulse_phase = t_sec * (6.28318530718 / 6.0);

    vec3 acc_premult = vec3(0.0);
    float acc_a = 0.0;

    for (int i = 0; i < 7; ++i) {
        float angle = drift_phase * speed_mul[i] + phase_off[i];
        float pulse = 0.80 + 0.20 * sin(pulse_phase + phase_off[i]);
        float cx = w * (base_pos[i].x + orbit[i].x * cos(angle));
        float cy = h * (base_pos[i].y + orbit[i].y * sin(angle * 1.3));
        float radius = ref_r * rad_fac[i] * pulse;

        float dx = px_local.x - cx;
        float dy = px_local.y - cy;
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

        // Smooth C2 compact-support radial glow + soft frosted mid-disc + incandescent 42% inner core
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
    // Subtle frosted-glass micro-diffusion inside the glowing orbs, matching ElectricJellyfish
    float grain = (sample_turbulence(px_local.x * 0.14 + t_sec * 0.15, px_local.y * 0.14) - 0.5) * 0.022;
    vec3 out_rgb = clamp(acc_premult / max(acc_a, 1e-4) + vec3(grain), 0.0, 1.0);
    return vec4(out_rgb, clamp(acc_a, 0.0, 0.90));
}

// ============================================================================
// Global Monarch Butterflies (`mat == 22u`)
// ----------------------------------------------------------------------------
// Depth-layered monarch butterflies (Danaus plexippus) that flutter in from any screen edge
// (biased to enter from the left and to leave upward off the top), alternate flapping with
// glides, and occasionally pause: basking open-winged on the glass or on an app icon, perching
// closed-winged on an icon's top edge, or hanging beneath an icon, sometimes from a freshly
// eclosed, empty chrysalis.
//
// The flight simulation (life cycles, paths, wing beats, icon perch selection) runs once per
// frame on the CPU in `iguanodon_shaders::monarch` and is uploaded as one zero-area "pose data"
// instance per visible butterfly, placed immediately before the overlay instance. The overlay
// stores the record count in `shadow_color.x` and `MON_POSE_MAGIC` in `shadow_color.y`.
// Pose record layout (see `monarch::pack_pose`):
//   corner_radii     = [pos.x, pos.y, head.x, head.y]       (screen px / unit vector)
//   fill_color_start = [dorsal.x, dorsal.y, scale, fore_elev (side==0) | 1 (side==1)]
//   fill_color_end   = [side, hind_elev (side==0) | sweep (side==1), z, alpha]
//   border_color     = [fore_omega (side==0) | light (side==1), chrysalis, legs, seed]
//   shadow_color     = [anchor.x, anchor.y, shadow, shadow_offset_px]
//   params           = [2+fore_alpha, 2+roll, pitch, 22] (side==0) | [0, 0, 0, 22] (side==1)
//                      (non-negative params[0..1] keep halo > 0 so zero-area rect & clip_rect never rasterize)
//
// Inputs: start_c.a = brightness / intensity, end_c.y = individual variation (wing shape,
// body:wing ratio, spot count, hue, vein weight). Density and size shape the CPU simulation.
//
// NOTE: everything below MUST stay in sync with the CPU mirror in
// `iguanodon-shaders/src/monarch.rs`.
// ============================================================================
const int MON_MAX_POSES = 28;
const float MON_POSE_MAGIC = 22.0;
const vec2 MON_SHADOW_DIR = vec2(0.48, 0.877);
const vec3 MON_BLACK = vec3(0.045, 0.034, 0.032);
const vec2 MON_FW_ROOT = vec2(0.05, 0.10);
const vec2 MON_HW_ROOT = vec2(0.04, -0.02);
const vec2 MON_PIVOT = vec2(0.05, 0.06);
const float MON_X_HINGE = 0.038;
const float MON_FLEX = 1.35;
const float MON_ANAT = 1.20;

uint mon_hash_u(uint x) {
    x ^= x >> 16;
    x *= 0x7feb352du;
    x ^= x >> 15;
    x *= 0x846ca68bu;
    x ^= x >> 16;
    return x;
}

float mon_h(uint a, uint b) {
    return float(mon_hash_u(a * 0x9e3779b9u + mon_hash_u(b ^ 0x632be5abu)) & 0x00ffffffu) * (1.0 / 16777215.0);
}







struct MonPose {
    vec2 pos;         // thorax centre (overlay-local px)
    vec2 head;        // unit vector thorax -> head
    vec2 dorsal;      // unit local +x (right wing in top view / dorsal side in side view)
    float scale;      // px per forewing length
    float fore_elev;  // signed forewing elevation angle in radians (top view)
    float hind_elev;  // signed hindwing elevation angle in radians (top view)
    float fore_omega; // signed normalized forewing angular velocity (top view)
    float fore_alpha; // signed normalized forewing angular acceleration (top view)
    float roll;       // signed turn bank angle in radians (> 0 = right wing dips)
    float pitch;      // signed body/view pitch angle in radians
    float side;       // 0 = dorsal top view, 1 = closed-wing side view
    float sweep;      // side-view wing sweep-back (radians)
    float z;          // depth: 0 far .. 1 near the glass
    float alpha;      // pose weight (landing / take-off cross-fades)
    float light;      // side-view wing tilt lighting
    float chrys;      // 1 = draw the empty chrysalis (hanging pose)
    float legs;       // 1 = draw legs reaching to `anchor`
    vec2 anchor;      // leg / silk attachment point (overlay-local px)
    float shadow;     // drop-shadow strength
    vec2 shadow_off;  // drop-shadow offset (px)
    uint seed;        // per-butterfly variation seed
};

struct MonVar {
    vec2 apex;
    vec2 tornus;
    float hw;
    float body;
    float spot_p;
    float hue;
    float vein;
    float band;
    float male;
};

vec2 mon_rot(vec2 p, float a) {
    float c = cos(a);
    float s = sin(a);
    return vec2(c * p.x - s * p.y, s * p.x + c * p.y);
}

float mon_sd_tri(vec2 p, vec2 p0, vec2 p1, vec2 p2) {
    vec2 e0 = p1 - p0;
    vec2 e1 = p2 - p1;
    vec2 e2 = p0 - p2;
    vec2 v0 = p - p0;
    vec2 v1 = p - p1;
    vec2 v2 = p - p2;
    vec2 pq0 = v0 - e0 * clamp(dot(v0, e0) / dot(e0, e0), 0.0, 1.0);
    vec2 pq1 = v1 - e1 * clamp(dot(v1, e1) / dot(e1, e1), 0.0, 1.0);
    vec2 pq2 = v2 - e2 * clamp(dot(v2, e2) / dot(e2, e2), 0.0, 1.0);
    float s = sign(e0.x * e2.y - e0.y * e2.x);
    vec2 d = min(min(vec2(dot(pq0, pq0), s * (v0.x * e0.y - v0.y * e0.x)),
                     vec2(dot(pq1, pq1), s * (v1.x * e1.y - v1.y * e1.x))),
                 vec2(dot(pq2, pq2), s * (v2.x * e2.y - v2.y * e2.x)));
    return -sqrt(d.x) * sign(d.y);
}

float mon_sd_ellipse(vec2 p, vec2 r) {
    float k0 = length(p / r);
    float k1 = length(p / (r * r));
    return (k1 < 1e-5) ? -min(r.x, r.y) : k0 * (k0 - 1.0) / k1;
}

float mon_smin(float a, float b, float k) {
    float h = clamp(0.5 + 0.5 * (b - a) / k, 0.0, 1.0);
    return mix(b, a, h) - k * h * (1.0 - h);
}

float mon_seg(vec2 p, vec2 a, vec2 b) {
    vec2 pa = p - a;
    vec2 ba = b - a;
    float h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0.0, 1.0);
    return length(pa - ba * h);
}

vec4 mon_over(vec4 dst_premul, vec3 rgb, float a) {
    return vec4(rgb * a + dst_premul.rgb * (1.0 - a), a + dst_premul.a * (1.0 - a));
}

vec4 mon_premul_over(vec4 fg, vec4 bg) {
    return fg + bg * (1.0 - fg.a);
}

MonVar mon_variation(uint seed, float irreg) {
    MonVar v;
    float fl = 1.0 + (mon_h(seed, 31u) - 0.5) * 0.20 * irreg;
    v.apex = (vec2(1.00, 0.02) + vec2(mon_h(seed, 32u) - 0.5, mon_h(seed, 33u) - 0.5) * vec2(0.12, 0.24) * irreg) * fl;
    v.tornus = (vec2(0.62, -0.40) + vec2(mon_h(seed, 34u) - 0.5, mon_h(seed, 35u) - 0.5) * vec2(0.14, 0.12) * irreg) * fl;
    v.hw = 1.0 + (mon_h(seed, 36u) - 0.5) * 0.30 * irreg;
    v.body = 1.0 + (mon_h(seed, 37u) - 0.5) * 0.70 * irreg;
    v.spot_p = clamp(0.95 - mon_h(seed, 38u) * 0.85 * irreg, 0.10, 1.0);
    v.hue = (mon_h(seed, 39u) - 0.5) * irreg;
    v.vein = 0.013 * (1.0 + (mon_h(seed, 40u) - 0.5) * 0.9 * irreg);
    v.band = 0.082 * (1.0 + (mon_h(seed, 41u) - 0.5) * 0.6 * irreg);
    v.male = (mon_h(seed, 42u) < 0.5) ? 1.0 : 0.0;
    return v;
}

float mon_fore_sd(vec2 q, MonVar v) {
    float d = mon_sd_tri(q, MON_FW_ROOT, v.apex, v.tornus) - 0.035;
    if (d < 0.08 && q.x > 0.28 && q.y < 0.04) {
        vec2 rq = q - MON_FW_ROOT;
        d -= 0.0042 * cos(atan(rq.y, rq.x) * 34.0) * smoothstep(0.28, 0.55, q.x);
    }
    return d;
}

float mon_hind_sd(vec2 q, MonVar v) {
    vec2 c = vec2(0.31, -0.44) * v.hw;
    float de = mon_sd_ellipse(mon_rot(q - c, 0.30), vec2(0.30, 0.37) * v.hw);
    float dt = mon_sd_tri(q, vec2(0.03, 0.06), vec2(0.50, -0.10) * v.hw, vec2(0.07, -0.62) * v.hw);
    float d = mon_smin(de, dt, 0.07);
    vec2 rq = q - MON_HW_ROOT;
    if (d < 0.08 && dot(rq, rq) > 0.28 * 0.28) {
        d -= 0.0048 * cos(atan(rq.y, rq.x) * 28.0);
    }
    return d;
}

vec3 mon_orange(float rn, float hue, bool under, bool fore) {
    vec3 deep = vec3(0.92, 0.35 + 0.11 * hue, 0.03);
    vec3 lite = vec3(1.00, 0.62 + 0.12 * hue, 0.15 + 0.05 * hue);
    vec3 c = mix(deep, lite, smoothstep(0.10, 1.0, rn));
    if (under) {
        vec3 tan_c = vec3(0.97, 0.74 + 0.06 * hue, 0.43);
        c = mix(c, tan_c, fore ? 0.22 : 0.80);
    }
    return c;
}

// Two rows of white marginal dots inside the black wing border.
float mon_dot_rows(float s, float u, float band, float aa, float spot_p, uint seed, uint wing) {
    float m = 0.0;
    float sp1 = 0.046;
    float cell1 = floor(s / sp1);
    if (mon_h(seed ^ (wing * 977u), uint(int(cell1) + 4096) * 2u) < spot_p) {
        float dd = length(vec2(s - (cell1 + 0.5) * sp1, u - band * 0.30)) - 0.0135;
        m = max(m, 1.0 - smoothstep(-aa, aa, dd));
    }
    float sp2 = 0.062;
    float cell2 = floor(s / sp2 + 0.5);
    if (mon_h(seed ^ (wing * 977u + 31u), uint(int(cell2) + 4096) * 2u + 1u) < spot_p) {
        float dd = length(vec2((s - cell2 * sp2) * 0.9, u - band * 0.70)) - 0.018;
        m = max(m, 1.0 - smoothstep(-aa, aa, dd));
    }
    return m;
}

vec3 mon_hind_color(vec2 q, MonVar v, bool under, float d, float aa, uint seed) {
    vec2 rq = q - MON_HW_ROOT;
    float r = length(rq);
    float a = atan(rq.y, rq.x);
    const float A0 = -1.52;
    const float A1 = -0.17;
    float an = clamp((a - A0) / (A1 - A0), 0.0, 1.0);
    float r_edge = 0.78 * v.hw;
    float rn = r / r_edge;
    vec3 c = mon_orange(rn, v.hue, under, false);

    // Radiating veins + closed discal cell
    float an_c = an + 0.04 * sin(rn * 4.0);
    float dA = A1 - A0;
    float cell = 0.44;
    float vd = 1e3;
    if (rn > cell - 0.02) {
        float k = clamp(floor(an_c * 7.0 + 0.5), 1.0, 6.0);
        vd = abs(an_c - k / 7.0) * dA * r;
    }
    vd = min(vd, abs(an_c - 0.28) * dA * r);
    vd = min(vd, abs(an_c - 0.72) * dA * r);
    if (an_c > 0.28 && an_c < 0.72) {
        vd = min(vd, abs(rn - cell) * r_edge);
    }
    float vw = v.vein * (0.80 + 0.5 * (1.0 - clamp(rn, 0.0, 1.0))) * (v.male > 0.5 ? 0.80 : 1.10);
    float vein = 1.0 - smoothstep(vw - aa, vw + aa, vd);
    if (under) {
        c = mix(c, vec3(1.0, 0.93, 0.78), 0.55 * (1.0 - smoothstep(vw + aa, vw * 2.2 + aa, vd)));
    }
    c = mix(c, MON_BLACK, vein);

    // Male androconial scent patch on the upper hindwing
    if (v.male > 0.5 && !under) {
        vec2 sp = MON_HW_ROOT + vec2(cos(A0 + dA * (2.0 / 7.0)), sin(A0 + dA * (2.0 / 7.0))) * (0.58 * r_edge);
        float ds = length(mon_rot(q - sp, -(A0 + dA * (2.0 / 7.0))) / vec2(1.0, 0.55)) - 0.026;
        c = mix(c, MON_BLACK, 1.0 - smoothstep(-aa, aa, ds));
    }

    // Black border with two rows of white dots
    float band = v.band * 1.15;
    float u = -d;
    c = mix(c, MON_BLACK, 1.0 - smoothstep(band - aa, band + aa, u));
    if (u < band + aa && r > 0.30) {
        vec2 ec = mon_rot(q - vec2(0.31, -0.44) * v.hw, 0.30);
        float s = (atan(ec.y, ec.x) + 3.14159265) * 0.33;
        float dots = mon_dot_rows(s, u, band, aa, v.spot_p, seed, 2u);
        c = mix(c, vec3(0.97, 0.96, 0.92), dots);
    }
    return c;
}

vec3 mon_fore_color(vec2 q, MonVar v, bool under, float d, float aa, uint seed) {
    vec2 ca = v.apex - MON_FW_ROOT;
    vec2 ct = v.tornus - MON_FW_ROOT;
    vec2 rq = q - MON_FW_ROOT;
    float r = length(rq);
    float a = atan(rq.y, rq.x);
    float a_ap = atan(ca.y, ca.x);
    float a_to = atan(ct.y, ct.x);
    float dA = a_ap - a_to;
    float an = clamp((a_ap - a) / dA, 0.0, 1.0);
    float r_edge = mix(length(ca), length(ct), an);
    float rn = r / max(r_edge, 1e-3);
    float t_ap = clamp(dot(rq, ca) / dot(ca, ca), 0.0, 1.2);
    vec3 c = mon_orange(rn, v.hue, under, true);

    // Veins: long discal cell from the root, then 6 sectors fanning to the margin
    float an_c = an + 0.05 * sin(rn * 3.0);
    float cell = 0.52;
    float vd = 1e3;
    if (rn > cell - 0.02) {
        float k = clamp(floor(an_c * 6.0 + 0.5), 1.0, 5.0);
        vd = abs(an_c - k / 6.0) * dA * r;
    }
    vd = min(vd, abs(an_c - 0.17) * dA * r);
    vd = min(vd, abs(an_c - 0.66) * dA * r);
    if (an_c > 0.17 && an_c < 0.66) {
        vd = min(vd, abs(rn - cell) * r_edge);
    }
    float vw = v.vein * (0.80 + 0.5 * (1.0 - clamp(rn, 0.0, 1.0))) * (v.male > 0.5 ? 0.85 : 1.10);
    float vein = 1.0 - smoothstep(vw - aa, vw + aa, vd);
    if (under) {
        c = mix(c, vec3(1.0, 0.92, 0.76), 0.45 * (1.0 - smoothstep(vw + aa, vw * 2.2 + aa, vd)));
    }
    c = mix(c, MON_BLACK, vein);

    // Black border widening into the apical patch
    float apex_zone = smoothstep(0.62, 1.0, t_ap) * (1.0 - smoothstep(0.15, 0.62, an));
    float band = v.band * (1.0 + 1.25 * apex_zone);
    float u = -d;
    c = mix(c, MON_BLACK, 1.0 - smoothstep(band - aa, band + aa, u));

    // Sub-apical pale orange & white spots
    for (int j = 0; j < 4; ++j) {
        if (j == 3 && mon_h(seed, 51u) > v.spot_p) {
            break;
        }
        vec2 m = mix(v.apex, v.tornus, 0.07 + 0.12 * float(j));
        vec2 cj = m + normalize(MON_FW_ROOT - m) * (0.135 + 0.018 * float(j));
        float dj = length(q - cj) - (0.027 - 0.003 * float(j));
        vec3 sc = (j < 2) ? vec3(1.0, 0.78, 0.42) : vec3(0.97, 0.96, 0.92);
        c = mix(c, sc, 1.0 - smoothstep(-aa, aa, dj));
    }

    // Marginal dot rows along the outer margin (apex -> tornus)
    vec2 om = v.tornus - v.apex;
    float L = length(om);
    vec2 od = om / max(L, 1e-4);
    vec2 n_in = vec2(-od.y, od.x);
    if (dot(MON_FW_ROOT - v.apex, n_in) < 0.0) {
        n_in = -n_in;
    }
    float s = dot(q - v.apex, od);
    float u_m = dot(q - v.apex, n_in) + 0.035;
    if (s > -0.01 && s < L + 0.02 && u_m < v.band + aa) {
        float dots = mon_dot_rows(s + 0.02, u_m, v.band, aa, v.spot_p, seed, 1u);
        c = mix(c, vec3(0.97, 0.96, 0.92), dots);
    }
    // A short row of tiny dots along the costa near the apex
    if (t_ap > 0.55 && u < v.band * 0.6) {
        float sc_c = t_ap * length(ca);
        float cc = floor(sc_c / 0.05);
        float dd = length(vec2(sc_c - (cc + 0.5) * 0.05, u - v.band * 0.32)) - 0.011;
        if (mon_h(seed ^ 0x77u, uint(int(cc) + 512)) < v.spot_p) {
            c = mix(c, vec3(0.97, 0.96, 0.92), 1.0 - smoothstep(-aa, aa, dd));
        }
    }
    return c;
}

struct MonWingProj25D {
    bool hit;
    vec2 w;
    bool under;
    float sp_mag;
    float u0;
    float chord_lag;
    float phi_root;
    float z_total;
};

MonWingProj25D mon_project_wing_25d(
    vec2 q,
    float s,
    float elev,
    float omega,
    float alpha,
    float roll,
    float pitch,
    float sweep_extra,
    bool is_fore
) {
    MonWingProj25D res;
    res.hit = false;
    res.w = vec2(0.0);
    res.under = false;
    res.sp_mag = 1.0;
    res.u0 = 0.0;
    res.chord_lag = 0.0;
    res.phi_root = 0.0;
    res.z_total = 0.0;

    float phi_root = elev - s * roll;
    float c_r = cos(phi_root);
    float s_r = sin(phi_root);
    float sp_mag = sqrt(c_r * c_r + 0.085 * 0.085);
    bool under = (c_r < 0.0);
    float dir_x = under ? -s : s;
    float dir_sign = under ? -1.0 : 1.0;
    float dx = (q.x - s * MON_X_HINGE * cos(roll)) * dir_x;
    if (dx < -0.24) {
        return res;
    }

    // Surface-normal 3D span arch (exact quadratic inverse)
    float bend_tip = MON_FLEX * (-0.30 * omega + 0.22 * alpha + 0.05);
    float kappa = max(-dir_sign * bend_tip * s_r, -0.37 * sp_mag);
    float dx_pos = max(dx, 0.0);
    float u0 = (2.0 * dx_pos) / (sp_mag + sqrt(max(sp_mag * sp_mag + 4.0 * kappa * dx_pos, 1e-6)));
    if (u0 > 1.52) {
        return res;
    }

    // Quadrature drag + turnaround whip, chordwise sail billow & travelling ripple
    float cp = cos(pitch);
    float sp_p = sin(pitch);
    float cp_safe = max(cp, 0.25);
    float wy_lin = (q.y - u0 * s_r * sp_p) / cp_safe;
    float y_spar = 0.09 - 0.07 * min(u0, 1.1);
    float chord_lag = clamp(y_spar - wy_lin, 0.0, 0.88);
    float c_norm = min(chord_lag / 0.62, 1.0);
    float u_el = min(u0, 1.28);
    float u_el_15 = u_el * sqrt(u_el);
    float u_el_25 = u_el * u_el_15;
    float sail = 4.0 * c_norm * (1.0 - c_norm) * u_el_15;

    float w_perp = MON_FLEX * (
        -0.34 * omega * u_el * u_el
        + 0.24 * alpha * u_el_25
        + 0.065 * u_el * (1.0 - 0.58 * u_el)
        - 0.27 * (omega - 0.45 * alpha) * u_el * chord_lag
        - 0.16 * omega * sail
    );
    float z_total = -s * MON_X_HINGE * sin(roll) + u0 * s_r + w_perp * c_r;
    float persp = 1.0 / (1.0 + 0.135 * clamp(z_total, -0.65, 0.95));
    float slope = MON_FLEX * (-0.68 * omega * u_el + 0.60 * alpha * u_el_15 - 0.27 * omega * chord_lag);

    float rip_arg = 3.5 * u_el + 4.4 * chord_lag;
    float ripple = 0.028 * u_el_15 * chord_lag * (-alpha * cos(rip_arg) - omega * sin(rip_arg));
    float u_arc = u0 * persp * (1.0 + 0.11 * min(slope * slope, 1.8))
        + MON_FLEX * (-0.092 * omega + 0.060 * alpha) * sail
        + ripple;

    float u_cl = min(u0, 1.0);
    float dy_cant = MON_FLEX * (
        (0.135 * omega - 0.095 * alpha) * (0.40 * u_el * u_el + 0.85 * u_el_25)
        - 0.052 * (omega + 0.45 * alpha) * 4.0 * u_cl * (1.0 - u_cl)
        + 0.056 * (omega - 0.45 * alpha) * u_el * chord_lag
    );

    vec2 w = vec2(
        MON_X_HINGE + max(u_arc, 0.0) + min(dx, 0.0) * persp / sp_mag,
        ((q.y - z_total * sp_p) / cp_safe) * persp - dy_cant
    );

    if (!is_fore) {
        w = MON_PIVOT + mon_rot(w - MON_PIVOT, sweep_extra);
    }

    // Anatomical monarch silhouette curve (forewing arched costa + S-curved termen, hindwing arch)
    if (is_fore) {
        float un = clamp((w.x - 0.05) / 0.96, 0.0, 1.0);
        w.y -= 0.070 * MON_ANAT * 4.0 * un * (1.0 - un) * (1.16 - 0.32 * un);
        float tm = clamp((0.05 - w.y) / 0.48, 0.0, 1.0);
        float bell = 4.0 * tm * (1.0 - tm);
        float s_curve = bell * (0.5 - tm) * 4.0;
        w.x -= MON_ANAT * (0.045 * bell + 0.026 * s_curve) * smoothstep(0.26, 0.68, un);
    } else {
        float hun = clamp((w.x - 0.04) / 0.66, 0.0, 1.0);
        w.y -= 0.038 * MON_ANAT * 4.0 * hun * (1.0 - hun);
    }

    res.hit = true;
    res.w = w;
    res.under = under;
    res.sp_mag = sp_mag;
    res.u0 = u0;
    res.chord_lag = chord_lag;
    res.phi_root = phi_root;
    res.z_total = z_total;
    return res;
}

vec3 mon_shade_wing_3d(
    vec3 base_c,
    MonWingProj25D proj,
    float s,
    float elev,
    float omega,
    float alpha,
    float pitch,
    float ao_ov,
    vec3 L
) {
    float u_el = min(proj.u0, 1.28);
    float u_el_15 = u_el * sqrt(u_el);
    float d_phi = (-(0.52 * omega * u_el - 0.36 * alpha * u_el_15) + 0.34 * omega * proj.chord_lag) * MON_FLEX;
    float cp = cos(pitch);
    float sp_p = sin(pitch);
    float phi = proj.phi_root + d_phi;
    float c_phi = cos(phi);
    float s_phi = sin(phi);
    vec3 n_dorsal = normalize(vec3(
        -s * s_phi,
        ((-0.26 * omega + 0.18 * alpha) * u_el - 0.22 * omega * proj.chord_lag) * MON_FLEX * cp + c_phi * sp_p,
        c_phi * cp
    ));
    vec3 N = proj.under ? -n_dorsal : n_dorsal;

    float ao_root = 1.0 - 0.20 * clamp(elev, 0.0, 1.35) * (1.0 - smoothstep(0.02, 0.22, proj.w.x - MON_X_HINGE));
    float ao = ao_root * ao_ov;

    float ndl = dot(N, L);
    float diff = 0.62 + 0.34 * max(ndl, 0.0) + 0.08 * max(-ndl, 0.0);
    vec3 H = normalize(L + vec3(0.0, 0.0, 1.0));
    float ndh = max(dot(N, H), 0.0);
    float ndh2 = ndh * ndh;
    float ndh4 = ndh2 * ndh2;
    float sheen = (ndh4 * ndh2 * ndh) * 0.27;
    float graz = max(1.0 - abs(N.z), 0.0);
    vec3 trans = (graz * sqrt(graz)) * (0.24 + 0.36 * max(-ndl, 0.0)) * 0.27 * vec3(1.05, 0.68, 0.22);

    return base_c * (diff * ao)
        + sheen * ao * mix(base_c, vec3(1.0), 0.18)
        + trans * (0.22 + 0.78 * base_c.r);
}

vec4 mon_eval_wing_side_25d(
    vec2 q,
    float s,
    MonPose p,
    MonVar v,
    float aa,
    float hind_omega,
    float hind_alpha,
    float sweep_extra,
    vec3 L,
    out float z_out,
    out float wx_out
) {
    MonWingProj25D pf = mon_project_wing_25d(q, s, p.fore_elev, p.fore_omega, p.fore_alpha, p.roll, p.pitch, 0.0, true);
    MonWingProj25D ph = mon_project_wing_25d(q, s, p.hind_elev, hind_omega, hind_alpha, p.roll, p.pitch, sweep_extra, false);

    float df = 1.0;
    float aw_f = aa;
    if (pf.hit && pf.u0 <= 1.28 && (q.x - s * MON_X_HINGE * cos(p.roll)) * (pf.under ? -s : s) >= -0.05) {
        aw_f = aa * length(vec2(0.72 / pf.sp_mag, 0.70));
        df = mon_fore_sd(pf.w, v);
    }

    vec4 c_side = vec4(0.0);
    z_out = 0.0;
    wx_out = MON_X_HINGE;
    float ah = 0.0;

    if (ph.hit && ph.u0 <= 1.28 && (q.x - s * MON_X_HINGE * cos(p.roll)) * (ph.under ? -s : s) >= -0.05) {
        float aw_h = aa * length(vec2(0.72 / ph.sp_mag, 0.70));
        float dh = mon_hind_sd(ph.w, v);
        if (dh < aw_h) {
            ah = 1.0 - smoothstep(-aw_h, aw_h, dh);
            vec3 base_c = mon_hind_color(ph.w, v, ph.under, dh, aw_h, p.seed);
            float ao_ov = mix(0.82, 1.0, smoothstep(-0.02, 0.08, df));
            vec3 lit = mon_shade_wing_3d(base_c, ph, s, p.hind_elev, hind_omega, hind_alpha, p.pitch, ao_ov, L);
            c_side = mon_over(c_side, lit, ah);
            z_out = ph.z_total;
            wx_out = ph.w.x;
        }
    }

    if (df < aw_f) {
        float af = 1.0 - smoothstep(-aw_f, aw_f, df);
        vec3 base_c = mon_fore_color(pf.w, v, pf.under, df, aw_f, p.seed);
        vec3 lit = mon_shade_wing_3d(base_c, pf, s, p.fore_elev, p.fore_omega, p.fore_alpha, p.pitch, 1.0, L);
        c_side = mon_over(c_side, lit, af);
        if (ah > 0.0) {
            z_out = mix(z_out, pf.z_total, af);
            wx_out = mix(wx_out, pf.w.x, af);
        } else {
            z_out = pf.z_total;
            wx_out = pf.w.x;
        }
    }

    return c_side;
}

// Silhouette coverage used for the soft drop shadow (wings + body only).
float mon_silhouette(vec2 q, MonPose p, MonVar v, float blur) {
    float d;
    vec2 qb = q;
    if (p.side > 0.5) {
        vec2 qf = MON_PIVOT + mon_rot(q - MON_PIVOT, p.sweep - 0.06);
        vec2 qh = MON_PIVOT + mon_rot(q - MON_PIVOT, p.sweep - 0.30);
        d = min(mon_fore_sd(qf, v), mon_hind_sd(qh, v));
    } else {
        float hind_omega = 0.871 * p.fore_omega - 0.491 * p.fore_alpha;
        float hind_alpha = 0.491 * p.fore_omega + 0.871 * p.fore_alpha;
        float sweep_extra = MON_FLEX * (0.062 * p.fore_omega - 0.032 * p.fore_alpha);
        d = 1e3;
        [[dont_unroll]] for (int i = 0; i < 2; ++i) {
            float s = (i == 0) ? -1.0 : 1.0;
            MonWingProj25D pf = mon_project_wing_25d(q, s, p.fore_elev, p.fore_omega, p.fore_alpha, p.roll, p.pitch, 0.0, true);
            if (pf.hit) {
                d = min(d, mon_fore_sd(pf.w, v) * max(pf.sp_mag, 0.25));
            }
            MonWingProj25D ph = mon_project_wing_25d(q, s, p.hind_elev, hind_omega, hind_alpha, p.roll, p.pitch, sweep_extra, false);
            if (ph.hit) {
                d = min(d, mon_hind_sd(ph.w, v) * max(ph.sp_mag, 0.25));
            }
        }
        qb = vec2(q.x + 0.012 * sin(p.roll), q.y / max(cos(p.pitch * 0.65), 0.5));
    }
    float db = mon_sd_ellipse(qb - vec2(0.0, -0.20 * v.body), vec2(0.07, 0.48) * v.body);
    d = min(d, db);
    return 1.0 - smoothstep(-blur, blur, d);
}

vec4 mon_shade_body_and_antennae(vec2 qb, MonPose p, float b, float aa, bool side) {
    vec4 c_body = vec4(0.0);
    // Body: head, thorax, abdomen with white dots and a soft cylindrical highlight
    float d_head = length(qb - vec2(0.0, 0.17 * b)) - 0.056 * b;
    float d_thx = mon_sd_ellipse(qb - vec2(0.0, 0.04 * b), vec2(0.078, 0.13) * b);
    float d_abd = mon_sd_ellipse(qb - vec2(0.0, -0.37 * b), vec2(0.054, 0.30) * b);
    float d_body = min(min(d_head, d_thx), d_abd);
    if (d_body < aa) {
        float cyl = clamp(1.0 - abs(qb.x) / (0.08 * b), 0.0, 1.0);
        vec3 bc = MON_BLACK + vec3(0.10, 0.09, 0.09) * cyl * cyl;
        if (min(d_head, d_thx) < 0.0) {
            float cell_sz = 0.040 * b;
            vec2 g = qb / cell_sz;
            vec2 gi = floor(g);
            vec2 gf = fract(g) - 0.5;
            float hh = mon_h(p.seed ^ 0x51u, uint(int(gi.x) + 64) * 131u + uint(int(gi.y) + 64));
            if (hh < 0.50) {
                float dd = (length(gf) - 0.22) * cell_sz;
                bc = mix(bc, vec3(0.96), 1.0 - smoothstep(-aa, aa, dd));
            }
        } else if (d_abd < 0.0) {
            float fy = (qb.y + 0.14 * b) / (0.065 * b);
            float ring = abs(fract(fy) - 0.5) * 0.065 * b;
            float side_x = abs(abs(qb.x) - 0.040 * b);
            float dd = length(vec2(side_x, ring)) - 0.010 * b;
            if (qb.y < -0.12 * b && qb.y > -0.62 * b) {
                bc = mix(bc, vec3(0.92), (1.0 - smoothstep(-aa, aa, dd)) * 0.85);
            }
        }
        c_body = mon_over(c_body, bc, 1.0 - smoothstep(-aa, aa, d_body));
    }

    // Clubbed antennae
    vec2 a_base = vec2(0.018, 0.21 * b);
    float d_ant;
    if (side) {
        vec2 t1 = vec2(0.17, 0.64 * b);
        vec2 t2 = vec2(0.08, 0.66 * b);
        d_ant = min(min(mon_seg(qb, a_base, t1), mon_seg(qb, a_base, t2)) - 0.0085,
                    min(length(qb - t1), length(qb - t2)) - 0.020);
    } else {
        vec2 qa = vec2(abs(qb.x), qb.y);
        vec2 tip = vec2(0.17, 0.62 * b);
        d_ant = min(mon_seg(qa, a_base, tip) - 0.0085, length(qa - tip) - 0.020);
    }
    if (d_ant < aa) {
        float lw_a = 1.0 - smoothstep(-aa, aa, d_ant);
        c_body = mon_over(c_body, MON_BLACK, lw_a);
    }
    return c_body;
}

// Shades one butterfly in its local frame `q` (x = dorsal/right, y = head), returns premultiplied RGBA.
vec4 mon_shade(vec2 q, MonPose p, MonVar v, float aa, vec2 anchor_q) {
    vec4 acc = vec4(0.0);
    bool side = p.side > 0.5;
    float b = v.body;

    // 0. Empty chrysalis shell hanging from the icon edge (behind the butterfly)
    if (p.chrys > 0.5) {
        vec2 cq = q - anchor_q;  // y points to head (= up); chrysalis hangs below the anchor
        float stalk = mon_seg(cq, vec2(0.0, 0.0), vec2(0.0, -0.10)) - 0.012;
        vec2 cc = cq - vec2(0.0, -0.40);
        float shell = mon_sd_ellipse(cc, vec2(0.17, 0.30));
        // split open at the bottom where the butterfly emerged
        float split = cc.y + 0.17 + 0.05 * sin(cc.x * 40.0);
        float shell_d = max(shell, -split);
        if (shell_d < aa) {
            float rim = smoothstep(-0.06, 0.0, shell_d);
            float crumple = 0.5 + 0.5 * sin(cc.x * 55.0 + cc.y * 21.0) * sin(cc.y * 37.0 - cc.x * 13.0);
            vec3 sc = mix(vec3(0.80, 0.86, 0.80), vec3(0.97, 0.98, 0.95), crumple * 0.6 + rim * 0.4);
            float gold = 0.0;
            for (int g = -1; g <= 1; g += 2) {
                gold = max(gold, 1.0 - smoothstep(-aa, aa, length(cc - vec2(0.085 * float(g), 0.20)) - 0.014));
                gold = max(gold, 1.0 - smoothstep(-aa, aa, length(cc - vec2(0.06 * float(g), -0.05)) - 0.010));
            }
            sc = mix(sc, vec3(0.96, 0.78, 0.28), gold);
            float sa = (0.30 + 0.45 * rim + 0.25 * gold) * (1.0 - smoothstep(-aa, aa, shell_d));
            acc = mon_over(acc, sc, sa);
        }
        if (stalk < aa) {
            acc = mon_over(acc, MON_BLACK, 1.0 - smoothstep(-aa, aa, stalk));
        }
    }

    // 1. Legs gripping the perch
    if (p.legs > 0.5) {
        float dl = 1e3;
        vec2 hips[3] = vec2[3](vec2(-0.05, 0.09 * b), vec2(-0.06, 0.03 * b), vec2(-0.05, -0.03 * b));
        // Hanging from a chrysalis: the legs grip the lower half of the empty shell
        vec2 grip = (p.chrys > 0.5) ? anchor_q + vec2(0.07, -0.60) : anchor_q;
        for (int i = 0; i < 3; ++i) {
            vec2 foot = grip + vec2(0.0, (float(i) - 1.0) * 0.07);
            vec2 knee = mix(hips[i], foot, 0.5) + vec2(-0.06, 0.03 * (float(i) - 1.0));
            dl = min(dl, min(mon_seg(q, hips[i], knee), mon_seg(q, knee, foot)));
        }
        float lw = 0.010;
        if (dl < lw + aa) {
            acc = mon_over(acc, MON_BLACK, 1.0 - smoothstep(lw - aa, lw + aa, dl));
        }
    }

    // 2. Closed-wing side view (perched / hanging styles 3 and 4)
    if (side) {
        vec2 qf = MON_PIVOT + mon_rot(q - MON_PIVOT, p.sweep - 0.06);
        vec2 qh = MON_PIVOT + mon_rot(q - MON_PIVOT, p.sweep - 0.30);
        float dh = mon_hind_sd(qh, v);
        if (dh < aa) {
            vec3 c = mon_hind_color(qh, v, true, dh, aa, p.seed) * p.light;
            acc = mon_over(acc, c, 1.0 - smoothstep(-aa, aa, dh));
        }
        float df = mon_fore_sd(qf, v);
        if (df < aa) {
            vec3 c = mon_fore_color(qf, v, true, df, aa, p.seed) * p.light;
            acc = mon_over(acc, c, 1.0 - smoothstep(-aa, aa, df));
        }
        vec4 c_body = mon_shade_body_and_antennae(q, p, b, aa, true);
        return mon_premul_over(c_body, acc);
    }

    // 3. Top-view 2.5D aeroelastic wing evaluation in back-to-front roll order
    vec3 L = normalize(vec3(dot(-MON_SHADOW_DIR, p.dorsal), dot(-MON_SHADOW_DIR, p.head), 1.25));
    float hind_omega = 0.871 * p.fore_omega - 0.491 * p.fore_alpha;
    float hind_alpha = 0.491 * p.fore_omega + 0.871 * p.fore_alpha;
    float sweep_extra = MON_FLEX * (0.062 * p.fore_omega - 0.032 * p.fore_alpha);

    float far_sgn = (p.roll >= 0.0) ? 1.0 : -1.0;
    vec4 c_far = vec4(0.0);
    vec4 c_near = vec4(0.0);
    float z_near = 0.0;
    float wx_near = MON_X_HINGE;
    [[dont_unroll]] for (int side_idx = 0; side_idx < 2; ++side_idx) {
        float sgn = (side_idx == 0) ? far_sgn : -far_sgn;
        float z_tmp;
        float wx_tmp;
        vec4 c_tmp = mon_eval_wing_side_25d(q, sgn, p, v, aa, hind_omega, hind_alpha, sweep_extra, L, z_tmp, wx_tmp);
        if (side_idx == 0) {
            c_far = c_tmp;
        } else {
            c_near = c_tmp;
            z_near = z_tmp;
            wx_near = wx_tmp;
        }
    }

    vec2 qb = vec2(q.x + 0.012 * sin(p.roll), q.y / max(cos(p.pitch * 0.65), 0.5));
    vec4 c_body = mon_shade_body_and_antennae(qb, p, b, aa, false);
    float over_body = smoothstep(0.22, 0.44, z_near) * smoothstep(0.04, 0.16, wx_near - MON_X_HINGE);
    vec4 top_comp = mix(
        mon_premul_over(c_body, mon_premul_over(c_near, c_far)),
        mon_premul_over(c_near, mon_premul_over(c_body, c_far)),
        over_body
    );
    return mon_premul_over(top_comp, acc);
}

vec4 mon_render_pose(vec2 px, MonPose p, float irreg, float eff_int) {
    if (p.alpha <= 0.003) {
        return vec4(0.0);
    }
    vec2 d = px - p.pos;
    float S = max(p.scale, 1.0);
    float reach = S * ((p.chrys > 0.5) ? 2.1 : 1.60) + length(p.shadow_off) + 4.0;
    if (dot(d, d) > reach * reach) {
        return vec4(0.0);
    }
    MonVar v = mon_variation(p.seed, irreg);
    float aa = mix(2.4, 0.9, p.z) / S;
    vec2 q = vec2(dot(d, p.dorsal), dot(d, p.head)) / S;
    vec2 anchor_q = vec2(dot(p.anchor - p.pos, p.dorsal), dot(p.anchor - p.pos, p.head)) / S;

    vec4 body = mon_shade(q, p, v, aa, anchor_q);

    // Depth: farther butterflies are smaller (via scale), softer, slightly hazier and more translucent
    vec3 rgb = (body.a > 1e-4) ? body.rgb / body.a : vec3(0.0);
    float lum = dot(rgb, vec3(0.299, 0.587, 0.114));
    rgb = mix(rgb, vec3(lum), (1.0 - p.z) * 0.28);
    rgb *= mix(0.60, 1.10, eff_int);
    float a_mul = mix(0.50, 1.0, eff_int) * mix(0.66, 1.0, p.z) * p.alpha;
    vec4 res = vec4(rgb * body.a * a_mul, body.a * a_mul);

    if (p.shadow > 0.003 && res.a < 0.995) {
        vec2 ds = d - p.shadow_off;
        vec2 qs = vec2(dot(ds, p.dorsal), dot(ds, p.head)) / S;
        float blur = 0.04 + length(p.shadow_off) / S * 0.18;
        float sil = mon_silhouette(qs, p, v, blur);
        float sa = sil * p.shadow * mix(0.55, 1.0, eff_int) * p.alpha;
        res = vec4(res.rgb + vec3(0.01, 0.008, 0.02) * sa * (1.0 - res.a), res.a + sa * (1.0 - res.a));
    }
    return res;
}

MonPose mon_unpack_pose(SdfInstance d) {
    MonPose p;
    p.pos = d.corner_radii.xy;
    p.head = d.corner_radii.zw;
    p.dorsal = d.fill_color_start.xy;
    p.scale = d.fill_color_start.z;
    p.fore_elev = d.fill_color_start.w;
    p.side = d.fill_color_end.x;
    p.sweep = d.fill_color_end.y;
    p.hind_elev = d.fill_color_end.y;
    p.z = d.fill_color_end.z;
    p.alpha = d.fill_color_end.w;
    p.light = d.border_color.x;
    p.fore_omega = d.border_color.x;
    p.chrys = d.border_color.y;
    p.legs = d.border_color.z;
    p.seed = uint(d.border_color.w + 0.5);
    p.anchor = d.shadow_color.xy;
    p.shadow = d.shadow_color.z;
    p.shadow_off = MON_SHADOW_DIR * d.shadow_color.w;
    p.fore_alpha = d.params.x - 2.0;
    p.roll = d.params.y - 2.0;
    p.pitch = d.params.z;
    return p;
}

vec4 evaluate_global_monarchs(vec2 screen_px, uint self_idx, vec4 count_and_magic, float intensity, float irreg_in) {
    if (abs(count_and_magic.y - MON_POSE_MAGIC) > 0.01) {
        return vec4(0.0);
    }
    int n = min(int(count_and_magic.x + 0.5), min(MON_MAX_POSES, int(self_idx)));
    float eff_int = clamp(intensity, 0.12, 1.0);
    float irreg = clamp(irreg_in, 0.0, 1.0);
    vec4 acc = vec4(0.0);
    [[dont_unroll]] for (int j = 0; j < n; ++j) {
        SdfInstance d = u_instances.instances[self_idx - uint(n) + uint(j)];
        // Cheap bounding-circle cull before unpacking & shading
        vec2 dp = screen_px - d.corner_radii.xy;
        float reach = d.fill_color_start.z * ((d.border_color.y > 0.5) ? 2.1 : 1.60) + d.shadow_color.w + 4.0;
        if (dot(dp, dp) > reach * reach) {
            continue;
        }
        vec4 c = mon_render_pose(screen_px, mon_unpack_pose(d), irreg, eff_int);
        acc = c + acc * (1.0 - c.a);
    }
    if (acc.a <= 0.002) {
        return vec4(0.0);
    }
    return vec4(clamp(acc.rgb / acc.a, 0.0, 1.0), clamp(acc.a, 0.0, 1.0));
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
            discard;
        }
        vec2 uv = clamp((v_px - inst.rect.xy) / max(inst.rect.zw, vec2(1.0)), 0.0, 1.0);
        vec2 atlas_uv = mix(inst.corner_radii.xy, inst.corner_radii.zw, uv);
        float cov = texture(u_glyph_atlas, atlas_uv).r;
        if (cov <= 0.01) {
            discard;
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
        c_min.y -= (rises_up ? 128.0 : 52.0);
        c_max += vec2(52.0);
    } else if (clip_is_self && is_theme_ctrl_clip) {
        c_min.x -= 24.0;
        c_min.y -= 28.0;
        c_max += vec2(24.0);
    }
    if (v_px.x < c_min.x || v_px.y < c_min.y || v_px.x > c_max.x || v_px.y > c_max.y) {
        discard;
    }

    float px = v_px.x;
    float py = v_px.y;
    float cx = inst.rect.x + inst.rect.z * 0.5;
    float cy = inst.rect.y + inst.rect.w * 0.5;
    float border_w = inst.params.x;
    float shadow_blur = inst.params.y;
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
    float fire_alpha_scale = mix(0.12, 1.00, pow(fire_int_t, 0.86)) * fire_min_dist_vis;
    float other_bright_mul = (bright_gain <= 0.50)
        ? mix(0.64, 1.00, clamp((bright_gain - 0.10) / 0.40, 0.0, 1.0))
        : mix(1.00, 1.32, clamp((bright_gain - 0.50) / 0.50, 0.0, 1.0));

    // 3. Outside the SDF boundary: analytic drop shadow + optional external fire/smoke/candle/aura/frost corona
    if (dist > 0.5) {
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
        } else if (has_fire_border && dist < 124.0) {
            // Slender, vertical, candle-tapered flame tongues (`flame_tongue.jpg`):
            // - Tight against horizontal sides & bottom; rises vertically and tapers narrower as height and distance increase.
            // - Intensity drives transparency; Brightness sweeps from Embers (`flame_embers`) -> Flame Tongue -> Bonfire (`flame_bonfire`).
            float icon_phase = inst.rect.x * 0.031 + inst.rect.y * 0.047;
            float wind = clamp((px - pc.pointer.x) * 0.0012, -0.14, 0.14);
            float sway_scale = is_theme_control_fire ? 0.28 : 0.85;
            float spine_roll = sin(above_y * 0.078 - t_sec * 2.85 + icon_phase * 1.3) * min(above_y * 0.15, 5.2) * sway_scale;
            float sway_px = (sin(t_sec * 1.05 - above_y * 0.038 + icon_phase) * min(above_y * 0.14, 8.0)
                + wind * above_y * 0.20) * sway_scale + spine_roll;

            float aspect = inst.rect.z / max(inst.rect.w, 1.0);
            float wide_shape = smoothstep(1.45, 2.80, aspect);
            float target_flame_h = is_theme_control_fire
                ? max(10.5 * ctrl_reach_mul, 1.5)
                : max(70.0 * reach_mul, 3.5);
            float h_frac = clamp(above_y / target_flame_h, 0.0, 1.30);

            // Sinuous teardrop candle-taper: gently rounded lower belly that tapers smoothly into a slender rolling spire
            float belly = 1.0 + 0.18 * sin(clamp(h_frac, 0.0, 1.0) * 3.14159) * (1.0 - 0.55 * clamp(h_frac, 0.0, 1.0));
            float candle_taper = belly * pow(clamp(1.0 - pow(clamp(h_frac, 0.0, 1.25), 1.15) * mix(0.56, 0.86, dist_t), 0.08, 1.0), 0.84);
            float icon_base_span = half_w * mix(0.76, 0.54, dist_t);
            float x_rel_center = abs((px + sway_px) - cx);
            float icon_local_span = max(icon_base_span * candle_taper, 2.0) + 4.0 * candle_taper + 1.4;
            float arch_u = clamp(x_rel_center / icon_local_span, 0.0, 1.0);
            float icon_col_mask = pow(cos(arch_u * 1.5707963), mix(1.25, 1.85, dist_t));

            // For wide horizontal pills/bars/docks, inset from rounded ends and taper vertical tongues along the top span
            float bar_inset_span = max(half_w - min(inst.rect.w * 0.36, 14.0), 4.0) * mix(1.0, 0.82, h_frac * 0.6);
            float dx_bar = max(x_rel_center - bar_inset_span, 0.0);
            float bar_end_mask = clamp(1.0 - dx_bar / (is_theme_control_fire ? 5.0 : 9.0), 0.0, 1.0);
            float bar_clusters = 0.62 + 0.38 * cos((px + sway_px * 0.5 - cx) * 0.14 + sin(t_sec * 0.85 + icon_phase) * 0.7);
            float bar_col_mask = bar_end_mask * mix(1.0, bar_clusters, clamp(h_frac * 1.2, 0.0, 1.0));

            float col_mask = mix(icon_col_mask, bar_col_mask, wide_shape);

            // 1. Narrow rising warm charcoal/ash smoke plume emerging strictly above the tapered flame spire
            float smoke_sway = sway_px * 1.15 + sin(t_sec * 0.58 - above_y * 0.026 + icon_phase * 1.7) * min(above_y * 0.12, 7.5) * sway_scale;
            float smoke_span = mix(max(icon_base_span * mix(0.85, 0.45, clamp(h_frac * 0.75, 0.0, 1.0)), 4.5), bar_inset_span * 0.92, wide_shape);
            float dx_smoke = max(abs((px + smoke_sway) - cx) - smoke_span, 0.0);
            float smoke_col = clamp(1.0 - dx_smoke / (is_theme_control_fire ? 6.0 : 12.0), 0.0, 1.0);
            float smoke_top = (1.0 - smoothstep(-0.04, 0.22, raw_uv.y)) * smoke_col;

            // 2. Vertical-only tall reach (`raw_uv.y` is 0.0 at top edge, 0.5 at mid-side, 1.0 at bottom)
            float top_face = 1.0 - smoothstep(-0.02, 0.22, raw_uv.y);
            float upper_side_lick = (1.0 - smoothstep(0.16, 0.68, raw_uv.y)) * (1.0 - top_face);
            float top_boost = top_face * col_mask;
            float base_up = is_theme_control_fire
                ? (0.55 + 0.85 * upper_side_lick + 9.8 * top_boost) * ctrl_reach_mul
                : (((mat == 2u)
                    ? (2.2 + 2.2 * upper_side_lick + 70.0 * top_boost)
                    : (1.8 + 2.0 * upper_side_lick + 68.5 * top_boost)) * reach_mul);
            float flame_reach = base_up * (0.92 + 0.08 * fire_int_t);
            float raw_smoke_reach = is_theme_control_fire
                ? (1.2 + 14.5 * smoke_top) * ctrl_reach_mul
                : ((4.0 + 94.0 * smoke_top) * reach_mul);
            float smoke_reach = min(raw_smoke_reach * (0.90 + 0.10 * fire_int_t), is_theme_control_fire ? 26.0 : 112.0);

            // Slow, vertically-oriented noise for the calm ambient glow
            float fnx = (px - inst.rect.x + sway_px * 0.35) * 0.020 + wind * 0.26 * top_boost + icon_phase * 0.15;
            float fny = (py - inst.rect.y) * 0.011 + t_sec * 0.46;
            float broad_turb = sample_turbulence(fnx, fny);
            float gentle_warp = sample_warped_fire(fnx * 0.68, fny * 0.68);
            float glow_shape = smoothstep(0.18, 0.84, broad_turb * 0.54 + gentle_warp * 0.46);
            float glow_reach = flame_reach * (0.72 + 0.24 * glow_shape);

            if (dist < smoke_reach) {
                float snx = (px - inst.rect.x + smoke_sway * 0.38) * 0.017 + icon_phase * 0.23;
                float sny = (py - inst.rect.y) * 0.010 + t_sec * 0.32;
                float smoke_n = smoothstep(
                    0.16,
                    0.76,
                    sample_turbulence(snx, sny) * 0.64 + sample_warped_fire(snx * 0.62 + 1.7, sny * 0.62) * 0.36
                );
                float max_s_cap = is_theme_control_fire ? 26.5 : 116.0;
                float local_smoke_reach = min(smoke_reach * (0.82 + 0.22 * smoke_n), max_s_cap);
                if (dist < local_smoke_reach) {
                    float smoke_emerge = smoothstep(0.16, 0.58, dist / max(flame_reach, 1.0)) * (0.15 + 0.85 * smoke_top);
                    float s_falloff = pow(clamp(1.0 - dist / max(local_smoke_reach, 1e-3), 0.0, 1.0), 1.35);
                    float top_guard = is_theme_control_fire
                        ? (1.0 - smoothstep(18.0, 26.5, dist))
                        : (1.0 - smoothstep(82.0, 116.0, dist));
                    float smoke_scale = is_theme_control_fire ? 0.50 : 0.88;
                    float smoke_a = clamp((0.26 + 0.74 * smoke_n) * s_falloff * top_guard * smoke_emerge * smoke_scale * fire_alpha_scale, 0.0, 0.78);
                    if (smoke_a > 0.005) {
                        float ember_lit = clamp(1.0 - max(dist - glow_reach * 0.52, 0.0) / max(flame_reach * 0.65, 6.0), 0.0, 1.0);
                        vec3 ash_rgb = mix(vec3(0.24, 0.22, 0.26), vec3(0.54, 0.52, 0.57), smoke_n);
                        vec3 ember_tint = eval_complex_fire_palette(0.64, smoke_n, 0.15, 0.18, bright_gain, glow_gain);
                        vec3 smoke_rgb = mix(ash_rgb, ember_tint, ember_lit * ember_lit * 0.56);
                        float combined_s = sh_alpha * (1.0 - smoke_a) + smoke_a;
                        sh_col = mix(sh_col, vec4(smoke_rgb, 1.0), clamp(smoke_a / max(combined_s, 1e-4), 0.0, 1.0));
                        sh_alpha = clamp(combined_s, 0.0, 1.0);
                    }
                }
            }

            // 3A. Calm overall ambient glow closely hugging the tapered flame spine
            if (dist < glow_reach) {
                float glow_falloff = pow(clamp(1.0 - (dist / max(glow_reach, 1e-3)), 0.0, 1.0), 1.55);
                vec3 glow_rgb = eval_complex_fire_palette(
                    glow_falloff * (0.44 + 0.36 * glow_shape),
                    broad_turb,
                    0.22 * (1.0 - glow_falloff),
                    0.0,
                    bright_gain,
                    glow_gain
                );
                float glow_a = clamp(glow_falloff * 0.46 * fire_alpha_scale, 0.0, 0.54);
                if (glow_a > 0.004) {
                    float combined_g = sh_alpha * (1.0 - glow_a) + glow_a;
                    sh_col = mix(sh_col, vec4(glow_rgb, 1.0), clamp(glow_a / max(combined_g, 1e-4), 0.0, 1.0));
                    sh_alpha = clamp(combined_g, 0.0, 1.0);
                }
            }

            // 3B. Crisp-edged, vertically-stretched rolling flame ribbons (`flame_tongue.jpg`) with lively flicker & roll
            float max_tongue_bound = flame_reach * 1.18;
            if (dist < max_tongue_bound && flame_reach > 0.35) {
                float norm_d = clamp(dist / max(flame_reach, 0.6), 0.0, 1.25);
                float edge_accel = smoothstep(0.02, 0.55, norm_d);
                float side_damp = 0.25 + 0.75 * top_face;
                float whip_amp = (is_theme_control_fire ? (0.9 + min(above_y * 0.13, 2.8)) : (2.2 + min(above_y * 0.17, 8.5))) * side_damp;
                float tip_whip = (
                    sin(t_sec * 3.80 - (cy - py) * 0.085 + px * 0.052 + icon_phase) * 0.62
                    + sin(t_sec * 5.70 - (cy - py) * 0.135 - px * 0.037 + icon_phase * 1.9) * 0.38
                ) * whip_amp * edge_accel;

                // Higher horizontal frequency + lower vertical frequency elongates FBM ridges into vertical candle/wood ribbons
                float freq_scale = is_theme_control_fire ? 1.45 : 1.0;
                float tnx1 = (px - inst.rect.x + sway_px * 0.32 + tip_whip * 0.52) * (0.046 * freq_scale) + wind * 0.22 * top_boost + icon_phase * 0.31;
                float tny1 = (py - inst.rect.y) * (0.021 * freq_scale) + t_sec * 2.10;
                float n_tongue = sample_warped_fire(tnx1, tny1);

                float tnx2 = (px - inst.rect.x - tip_whip * 0.78) * (0.082 * freq_scale) - icon_phase * 0.47;
                float tny2 = (py - inst.rect.y) * (0.040 * freq_scale) + t_sec * 3.50;
                float n_edge = sample_warped_fire(tnx2, tny2);

                float ridge1 = 1.0 - abs(2.0 * n_tongue - 1.0);
                float ridge2 = 1.0 - abs(2.0 * n_edge - 1.0);
                float ang = atan(py - cy, px - cx);
                float u_perim = (px + sway_px * 0.36 - cx) / max(half_w * 0.75, 8.0);
                float perim_tongues = 0.50
                    + 0.25 * cos(u_perim * 3.2 + sin(t_sec * 2.20 - above_y * 0.05 + icon_phase) * 1.1)
                    + 0.15 * cos(u_perim * 7.4 - ang * 4.0 - t_sec * 3.30 + icon_phase * 2.3)
                    + 0.10 * sin(ang * 8.0 + t_sec * 4.60 - icon_phase * 1.4);

                float raw_tongue = n_tongue * 0.36 + ridge1 * 0.30 + n_edge * 0.14 + perim_tongues * 0.28;
                float sculpted = pow(clamp((raw_tongue - 0.20) / 0.68, 0.0, 1.0), 1.48);
                float tongue_reach = flame_reach * (0.12 + 1.02 * sculpted);

                float serr_amp = (is_theme_control_fire ? 0.40 : 0.88) * (0.30 + 0.70 * top_face);
                float serration_px = ((n_edge - 0.48) * (2.2 + 6.0 * edge_accel) + (ridge2 - 0.5) * 2.0 * edge_accel) * serr_amp;
                float signed_outer_px = (tongue_reach - dist) + serration_px;
                if (signed_outer_px > 0.0) {
                    float aa_span = (is_theme_control_fire ? 1.2 : 1.7) + 0.8 * clamp(norm_d, 0.0, 1.0);
                    float outer_aa = smoothstep(0.0, aa_span, signed_outer_px);

                    float n_swirl = sample_turbulence(tnx1 * 0.72 + 3.1, tny1 * 0.68 - t_sec * 0.48);
                    float smoke_veil = smoothstep(0.46, 0.88, sample_turbulence(tnx1 * 1.15 - 1.7, tny1 * 0.92 + 0.9));
                    float interior_depth = smoothstep(0.0, max(tongue_reach * 0.56, 2.5), signed_outer_px);

                    // Deeper ruby/sienna in the hollow inner folds, warmer vermilion/amber along rolling sheets
                    float body_heat = clamp(
                        0.22 + 0.36 * (1.0 - interior_depth * 0.62) + 0.32 * ridge1 + 0.14 * (n_swirl - 0.45),
                        0.08,
                        0.98
                    );

                    // Luminous vertical ribbon highlights + crisp oxygen-lit curling edge crests
                    float filament_hl = pow(clamp(ridge1 * (0.50 + 0.50 * ridge2), 0.0, 1.0), 2.15) * 0.96;
                    float crest_glint = exp(-max(signed_outer_px - 1.0, 0.0) * 0.38)
                        * pow(clamp(0.50 * ridge1 + 0.50 * n_edge, 0.0, 1.0), 1.60)
                        * (0.46 + 0.48 * clamp(norm_d, 0.0, 1.0));
                    float highlight = clamp(filament_hl + crest_glint * 0.78, 0.0, 1.0);

                    vec3 flame_rgb = eval_complex_fire_palette(body_heat, n_swirl, smoke_veil, highlight, bright_gain, glow_gain);

                    float fold_density = clamp(0.60 + 0.40 * (0.54 * ridge1 + 0.46 * n_tongue) - 0.18 * smoke_veil, 0.24, 1.0);
                    float shaped_density = pow(fold_density, mix(0.86, 0.56, fire_int_t));
                    float tongue_alpha = clamp(
                        outer_aa * shaped_density * (0.98 - 0.14 * min(norm_d, 1.0)) * 0.98 * fire_alpha_scale,
                        0.0,
                        0.96
                    );
                    float combined_alpha = sh_alpha * (1.0 - tongue_alpha) + tongue_alpha;
                    if (combined_alpha > 1e-4) {
                        sh_col = mix(sh_col, vec4(flame_rgb, 1.0), clamp(tongue_alpha / combined_alpha, 0.0, 1.0));
                        sh_alpha = clamp(combined_alpha, 0.0, 1.0);
                    }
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

        if (sh_alpha <= 0.002) {
            discard;
        }
        out_color = vec4(clamp(sh_col.rgb, 0.0, 1.0), sh_alpha);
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
        // ProceduralFire: deep crimson/garnet hearth billows with complex folds, slender highlights, and warm dark smoke above
        float wind = clamp((px - pc.pointer.x) * 0.0012, -0.14, 0.14);
        float nx = (px - inst.rect.x) * 0.014 + wind * (1.0 - uv_y);
        float ny = (py - inst.rect.y) * 0.016 + t_sec * 0.42;
        float turb = sample_turbulence(nx, ny);
        float warp = sample_warped_fire(nx * 0.68, ny * 0.68);
        float fbm = smoothstep(0.16, 0.86, turb * 0.58 + warp * 0.42);
        float ridge = 1.0 - abs(2.0 * warp - 1.0);

        float rim_t = clamp(1.0 - clamp(-dist * (1.0 / 22.0), 0.0, 1.0), 0.0, 1.0);
        float rim_factor = rim_t * rim_t;
        float hearth_factor = 0.28 + 0.72 * uv_y;
        float body_heat = clamp(hearth_factor * (0.30 + fbm * 0.62) + rim_factor * 0.26, 0.0, 0.94);
        float smoke_n = sample_turbulence(nx * 0.85 + 2.1, ny * 0.75 - t_sec * 0.10);
        float hl = pow(clamp(ridge * fbm, 0.0, 1.0), 2.3) * hearth_factor;
        vec4 fire_col = vec4(eval_complex_fire_palette(body_heat, turb, smoke_n * (1.0 - uv_y) * 0.6, hl, bright_gain, glow_gain), 1.0);

        float upper_smoke = smoothstep(0.72, 0.06, uv_y) * (0.45 + 0.55 * smoke_n);
        vec4 smoke_base = vec4(mix(vec3(0.11, 0.08, 0.10), vec3(0.27, 0.24, 0.28), smoke_n), 1.0);
        float ember_blend = clamp(body_heat * (1.0 - upper_smoke * 0.48) * 0.92, 0.14, 0.92);
        vec4 fire_fill = mix(smoke_base, fire_col, ember_blend);
        if (border_fx == 1u) {
            // Modifier.fireBorder on glass cards: subtle deep-crimson ember glass tint near edges
            float edge_mix = clamp(0.20 + 0.56 * rim_factor, 0.0, 0.82);
            vec4 card_glass = mix(fill, fire_fill, edge_mix * fire_alpha_scale);
            card_glass.a = clamp(max(fill.a, rim_factor * 0.68 * fire_alpha_scale), 0.06, 0.88);
            fill = card_glass;
        } else {
            fire_fill.a = clamp(fill.a, 0.62, 0.85);
            fill = fire_fill;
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
        if (mat == 17u) {
            // GlobalRaindrops: 3D refractive sticky raindrops with adjustable size, density & irregularity (zero fade-in, drips off bottom)
            fill = evaluate_global_raindrops(v_px, v_px - inst.rect.xy, inst.rect.zw, t_sec, start_c.a, atmo_density, atmo_irreg, atmo_scale, v_inst_idx);
        } else if (mat == 18u) {
            // GlobalFog: Drifting atmospheric fog banks with adjustable scale, coverage density & turbulent wisp irregularity
            fill = evaluate_global_fog(v_px - inst.rect.xy, uv, pc.pointer - inst.rect.xy, t_sec, start_c.a, atmo_density, atmo_irreg, atmo_scale);
        } else if (mat == 19u) {
            // GlobalRisingSmoke: Billowing rising smoke plumes with adjustable scale, plume density & vortex curl irregularity
            fill = evaluate_global_rising_smoke(v_px - inst.rect.xy, uv, pc.pointer - inst.rect.xy, t_sec, start_c.a, atmo_density, atmo_irreg, atmo_scale);
        } else {
            // GlobalCandlelight: Reflected candlelight flames with adjustable flame size, density & draft flicker irregularity
            fill = evaluate_global_candlelight(v_px - inst.rect.xy, uv, inst.rect.zw, t_sec, start_c.a, atmo_density, atmo_irreg, atmo_scale);
        }
    } else if (mat == 21u) {
        // TranslucentJellyfish: Swimming bioluminescent medusa bells & trailing tentacles over existing wallpaper
        fill = evaluate_translucent_jellyfish(v_px - inst.rect.xy, inst.rect.zw, t_sec, start_c, end_c);
    } else if (mat == 22u) {
        // GlobalMonarchButterflies: depth-layered monarchs that fly across, bask, perch on and hang from icons
        float mon_irreg = (end_c.a > 1.5) ? clamp(end_c.y, 0.0, 1.0) : 0.50;
        fill = evaluate_global_monarchs(v_px, v_inst_idx, inst.shadow_color, start_c.a, mon_irreg);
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
            float wind = clamp((px - pc.pointer.x) * 0.0012, -0.12, 0.12);
            float nx = (px - inst.rect.x) * 0.018 + wind * (1.0 - uv_y);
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
    if (border_w > 0.0 && dist >= -border_w) {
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
        float next_a = max(fill.a, bc.a);
        fill = mix(fill, bc, bc.a);
        fill.a = next_a;
    }

    float edge_aa = clamp(0.5 - dist, 0.0, 1.0);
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
    if (total_alpha <= 0.002) {
        discard;
    }
    out_color = vec4(clamp(fill.rgb, 0.0, 1.0), total_alpha);
}
