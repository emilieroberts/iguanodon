// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
// Shared bindings, push constants, SDF shape primitives, and lightweight math utilities.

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

vec2 sw_sd_seg(vec2 p, vec2 a, vec2 b) {
    vec2 pa = p - a;
    vec2 ba = b - a;
    float h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0.0, 1.0);
    return vec2(length(pa - ba * h), h);
}

float sw_smin(float a, float b, float k) {
    float h = clamp(0.5 + 0.5 * (b - a) / max(k, 1e-4), 0.0, 1.0);
    return mix(b, a, h) - k * h * (1.0 - h);
}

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

bool eval_clipped_shape_aa(SdfInstance inst, vec4 shape_radii, out float dist, out float px_scale, out float edge_aa) {
    if (v_px.x < inst.clip_rect.x || v_px.y < inst.clip_rect.y ||
        v_px.x > inst.clip_rect.x + inst.clip_rect.z ||
        v_px.y > inst.clip_rect.y + inst.clip_rect.w) {
        dist = 1e6;
        px_scale = 1.0;
        edge_aa = 0.0;
        return false;
    }
    dist = eval_sdf_shape(v_px, inst.rect, shape_radii, inst.params.z);
    px_scale = max(pc.pixel_scale, 1.0);
    if (dist * px_scale > 0.5) {
        edge_aa = 0.0;
        return false;
    }
    edge_aa = clamp(0.5 - dist * px_scale, 0.0, 1.0);
    return true;
}

void write_effect_color(vec4 fill, float edge_aa) {
    float total_alpha = clamp(fill.a * edge_aa, 0.0, 1.0);
    out_color = (total_alpha <= 0.002)
        ? vec4(0.0)
        : vec4(clamp(fill.rgb, 0.0, 1.0), total_alpha);
}
