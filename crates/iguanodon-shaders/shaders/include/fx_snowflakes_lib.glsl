// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
// ============================================================================
// Global Snowflakes (`mat == 24u`)
// ============================================================================
const float SNOW_SUB_FLAKE_QUAD = 10.0;
const float SNOW_SUB_CAP_QUAD = 11.0;

float snow_hash(int ix, int iy, uint salt) {
    uint ux = uint(ix) * 0x9e3779b9u;
    uint uy = uint(iy) * 0x85ebca6bu;
    uint h = mon_hash_u(ux ^ mon_hash_u(uy + salt * 0xc2b2ae35u));
    return float(h & 0x00ffffffu) * (1.0 / 16777215.0);
}

float snow_branch_dist(float px, float py, float root_x, float len_b, float thick) {
    float u = px - root_x;
    float t = clamp(u * 0.5 + py * 0.8660254, 0.0, len_b);
    return length(vec2(u - 0.5 * t, py - 0.8660254 * t)) - thick;
}

float snow_crystal_coverage_8(
    vec2 q_in,
    float r_flake,
    float detail,
    uint archetype,
    float var_a,
    float var_b
) {
    float inv_r = 1.0 / max(r_flake, 1.0);
    vec2 rxy = q_in * inv_r;
    float rad = length(rxy);
    if (rad > 1.08) {
        return 0.0;
    }
    float aa = clamp(1.15 / (max(r_flake, 1.5) * max(pc.pixel_scale, 1.0)), 0.015, 0.38);

    if (detail < 0.25) {
        float k = max(1.0 - min(rad / 0.92, 1.0), 0.0);
        return clamp(k * k * 0.84, 0.0, 1.0);
    }

    uint arch = archetype % 8u;
    // Archetype 7: Fluffy multi-lobed rimed graupel / aggregate snow clump
    if (arch == 7u) {
        float ang = atan(rxy.y, rxy.x);
        float lobes = 0.70
            + 0.12 * sin(3.0 * ang + var_a * 6.2831853)
            + 0.09 * cos(5.0 * ang - var_b * 6.2831853)
            + 0.06 * sin(8.0 * ang + 1.2);
        float core = 1.0 - smoothstep(lobes - aa * 1.5, lobes + aa * 0.9, rad);
        float inner_tex = 0.82 + 0.18 * cos(6.0 * rxy.x + 5.0 * rxy.y);
        return clamp(core * inner_tex, 0.0, 1.0);
    }

    // D6 hexagonal fold into [0, pi/6] sector
    vec2 p = abs(rxy);
    float d60 = -0.8660254 * p.x + 0.5 * p.y;
    if (d60 > 0.0) {
        p -= 2.0 * vec2(-0.8660254, 0.5) * d60;
    }
    p.y = abs(p.y);
    float d30 = -0.5 * p.x + 0.8660254 * p.y;
    if (d30 > 0.0) {
        p -= 2.0 * vec2(-0.5, 0.8660254) * d30;
    }
    p.y = abs(p.y);

    float s30 = 0.8660254 * p.x + 0.5 * p.y;
    float p30 = abs(-0.5 * p.x + 0.8660254 * p.y);

    float interior_plate_fill = 0.0;
    float dist = 1.0;

    if (arch == 0u) {
        // 0. Lush 3-tier fernlike stellar dendrite
        float arm_w = mix(0.078, 0.032, clamp(p.x / 0.96, 0.0, 1.0));
        dist = length(vec2(abs(p.x - clamp(p.x, 0.0, 0.95)), max(p.y - arm_w, 0.0)));
        dist = min(dist, s30 - (0.13 + 0.05 * var_a));
        dist = min(dist, snow_branch_dist(p.x, p.y, 0.24 + 0.04 * var_a, 0.26 + 0.10 * var_b, 0.038));
        dist = min(dist, snow_branch_dist(p.x, p.y, 0.48 + 0.04 * var_b, 0.33 + 0.09 * var_a, 0.040));
        dist = min(dist, snow_branch_dist(p.x, p.y, 0.70 + 0.04 * var_a, 0.19 + 0.06 * var_b, 0.032));
    } else if (arch == 1u) {
        // 1. Ribbed concentric hexagonal ice plate
        float hex_r = 0.58 + 0.16 * var_a;
        float d_hex = s30 - hex_r;
        if (d_hex < aa) {
            interior_plate_fill = (1.0 - smoothstep(-aa * 0.4, aa, d_hex)) * (0.68 + 0.18 * var_b);
        }
        float d_outer_rim = abs(d_hex) - 0.048;
        float d_inner_ring = abs(s30 - hex_r * (0.46 + 0.12 * var_b)) - 0.034;
        float corner_len = min(hex_r / 0.8660254 + 0.12 * var_b, 0.94);
        float d_rib = length(vec2(abs(p.x - clamp(p.x, 0.0, corner_len)), max(p.y - 0.036, 0.0)));
        dist = min(min(d_outer_rim, d_inner_ring), d_rib);
    } else if (arch == 2u) {
        // 2. Broad diamond-petal sectored star with hollow hexagonal center
        float arm_len = 0.90 + 0.06 * var_a;
        float swell = sin(clamp(p.x / arm_len, 0.0, 1.0) * 3.14159265);
        float petal_w = 0.032 + (0.14 + 0.07 * var_b) * swell;
        float d_petal = length(vec2(abs(p.x - clamp(p.x, 0.14, arm_len)), max(p.y - petal_w, 0.0)));
        float d_ring = abs(s30 - 0.18) - 0.042;
        dist = min(d_petal, d_ring);
    } else if (arch == 3u) {
        // 3. Capped / T-plate hexagonal column star
        float stalk_len = 0.76 + 0.10 * var_a;
        dist = length(vec2(abs(p.x - clamp(p.x, 0.0, stalk_len)), max(p.y - 0.040, 0.0)));
        dist = min(dist, s30 - (0.16 + 0.06 * var_b));
        float d_cap = max(abs(p.x - (stalk_len - 0.04)) - 0.055, p.y - (0.19 + 0.08 * var_b));
        dist = min(dist, d_cap);
    } else if (arch == 4u) {
        // 4. 12-branched double star
        dist = length(vec2(abs(p.x - clamp(p.x, 0.0, 0.94)), max(p.y - 0.044, 0.0)));
        dist = min(dist, snow_branch_dist(p.x, p.y, 0.54 + 0.06 * var_a, 0.24, 0.034));
        float sec_len = 0.64 + 0.16 * var_b;
        float d_sec = length(vec2(abs(s30 - clamp(s30, 0.0, sec_len)), max(p30 - 0.038, 0.0)));
        dist = min(min(dist, d_sec), s30 - 0.16);
    } else if (arch == 5u) {
        // 5. Hollow-center split-fork swallowtail crystal
        float ring_r = 0.20 + 0.05 * var_a;
        float d_ring = abs(s30 - ring_r) - 0.044;
        float fork_root = 0.64 + 0.08 * var_b;
        float d_stalk = length(vec2(abs(p.x - clamp(p.x, ring_r, fork_root + 0.04)), max(p.y - 0.044, 0.0)));
        float d_fork = snow_branch_dist(p.x, p.y, fork_root, 0.26, 0.038);
        dist = min(min(d_ring, d_stalk), d_fork);
    } else {
        // 6. Delicate minimalist fine 6-ray needle asterisk
        float needle_len = 0.78 + 0.12 * var_a;
        float needle_w = mix(0.034, 0.014, clamp(p.x / needle_len, 0.0, 1.0));
        dist = length(vec2(abs(p.x - clamp(p.x, 0.0, needle_len)), max(p.y - needle_w, 0.0)));
    }

    float crystal = max(1.0 - smoothstep(-aa * 0.35, aa, dist), interior_plate_fill);
    float frosty_glow = (1.0 - smoothstep(0.0, 0.22, max(dist, 0.0))) * 0.14;
    return clamp(crystal + frosty_glow * (1.0 - crystal), 0.0, 1.0);
}

float snow_get_bin(int idx, vec4 b_lo, vec4 b_hi) {
    if (idx <= 0) return b_lo.x;
    if (idx == 1) return b_lo.y;
    if (idx == 2) return b_lo.z;
    if (idx == 3) return b_lo.w;
    if (idx == 4) return b_hi.x;
    if (idx == 5) return b_hi.y;
    if (idx == 6) return b_hi.z;
    return b_hi.w;
}

float snow_eval_8bin_height(float u, vec4 b_lo, vec4 b_hi) {
    if (abs(u) >= 1.0) {
        return 0.0;
    }
    float t_grid = clamp((u * 0.5 + 0.5) * 7.0, 0.0, 7.0);
    int i0 = min(int(floor(t_grid)), 6);
    float frac = t_grid - float(i0);
    float s = frac * frac * (3.0 - 2.0 * frac);

    float b_m1 = (i0 > 0) ? snow_get_bin(i0 - 1, b_lo, b_hi) : (b_lo.x * 0.5);
    float b_0 = snow_get_bin(i0, b_lo, b_hi);
    float b_1 = snow_get_bin(i0 + 1, b_lo, b_hi);
    float b_2 = (i0 + 2 < 8) ? snow_get_bin(i0 + 2, b_lo, b_hi) : (b_hi.w * 0.5);

    float lin = mix(b_0, b_1, s);
    float curv = -0.12 * frac * (1.0 - frac) * ((b_m1 - b_0) + (b_2 - b_1));
    float raw_h = max(lin + curv, 0.0);
    float arch = pow(max(1.0 - min(u * u, 1.0), 0.0), 0.82);
    return raw_h * arch;
}

vec4 evaluate_snowflake_quad_instance(vec2 px, SdfInstance inst) {
    float sub_kind = inst.fill_color_end.w;
    if (abs(sub_kind - SNOW_SUB_FLAKE_QUAD) < 0.25) {
        vec2 center = inst.corner_radii.xy;
        float r_flake = max(inst.corner_radii.z, 1.2);
        float theta = inst.corner_radii.w;
        float tumble = max(inst.fill_color_start.x, 0.42);
        float detail = inst.fill_color_start.y;
        float base_alpha = clamp(inst.fill_color_start.w, 0.0, 1.0);
        uint archetype = uint(max(inst.fill_color_end.x, 0.0) + 0.5);
        float var_a = inst.fill_color_end.y;
        float var_b = inst.fill_color_end.z;
        float glint = clamp(inst.border_color.y, 0.75, 1.15);

        vec2 dd = px - center;
        float bound = r_flake * 1.15;
        if (dot(dd, dd) > bound * bound) {
            return vec4(0.0);
        }
        float ct = cos(theta);
        float st = sin(theta);
        vec2 q = vec2(ct * dd.x - st * dd.y, (st * dd.x + ct * dd.y) / tumble);
        float cov = snow_crystal_coverage_8(q, r_flake, detail, archetype, var_a, var_b);
        float out_a = clamp(cov * base_alpha, 0.0, 0.96);
        if (out_a <= 0.002) {
            return vec4(0.0);
        }
        return vec4(clamp(0.93 * glint + 0.07, 0.0, 1.0), clamp(0.97 * glint + 0.03, 0.0, 1.0), 1.0, out_a);
    }

    if (abs(sub_kind - SNOW_SUB_CAP_QUAD) < 0.25) {
        float cx = inst.corner_radii.x;
        float y0 = inst.corner_radii.y;
        float dy_mid = inst.corner_radii.z;
        float dy_end = inst.corner_radii.w;
        float cap_half_w = max(inst.fill_color_start.z, 6.0);
        float eff_alpha = clamp(inst.fill_color_start.w, 0.0, 1.0);
        uint seed = uint(max(inst.fill_color_end.x, 0.0) + 0.5);

        float u = (px.x - cx) / cap_half_w;
        if (abs(u) >= 1.0) {
            return vec4(0.0);
        }
        float snow_h = snow_eval_8bin_height(u, inst.border_color, inst.shadow_color);
        if (snow_h <= 0.14) {
            return vec4(0.0);
        }

        float au = abs(u);
        float a_quad = 2.0 * dy_end - 4.0 * dy_mid;
        float b_quad = 4.0 * dy_mid - dy_end;
        float y_roof = y0 + au * (b_quad + au * a_quad);
        float arch = pow(max(1.0 - min(u * u, 1.0), 0.0), 0.82);
        float lip_down = min(snow_h * 0.34, 3.4) * arch;
        float y_top = y_roof - snow_h;
        float y_bot = y_roof + lip_down;
        if (px.y < y_top - 1.6 || px.y > y_bot + 2.8) {
            return vec4(0.0);
        }

        vec4 out_c = vec4(0.0);
        if (px.y > y_bot - 0.5 && px.y < y_bot + 2.6) {
            float sh_t = 1.0 - smoothstep(y_bot - 0.4, y_bot + 2.5, px.y);
            float sh_a = clamp(sh_t * 0.22 * min(snow_h / 6.0, 1.0), 0.0, 0.22);
            out_c = vec4(vec3(0.06, 0.12, 0.22) * sh_a, sh_a);
        }

        float cap_cov = clamp(
            smoothstep(y_top - 1.15, y_top + 0.95, px.y) * (1.0 - smoothstep(y_bot - 0.95, y_bot + 1.05, px.y)),
            0.0,
            1.0
        );
        if (cap_cov > 0.002) {
            float v = clamp((px.y - y_top) / max(y_bot - y_top, 1.0), 0.0, 1.0);
            float vp_pow = pow(v, 1.35);
            float sparkle = snow_hash(int(px.x * 0.75), int(px.y * 0.75), seed + 211u);
            float glint = (sparkle > 0.86) ? 0.06 : 0.0;
            vec3 c_rgb = clamp(mix(vec3(0.98, 0.995, 1.00), vec3(0.76, 0.87, 0.97), vp_pow) + vec3(glint), 0.0, 1.0);
            float ca = clamp(cap_cov * 0.94 * min(snow_h / 1.6, 1.0), 0.0, 0.96);
            out_c = vec4(c_rgb * ca + out_c.rgb * (1.0 - ca), ca + out_c.a * (1.0 - ca));
        }

        if (out_c.a <= 0.002) {
            return vec4(0.0);
        }
        return vec4(clamp(out_c.rgb / out_c.a, 0.0, 1.0), clamp(out_c.a * eff_alpha, 0.0, 1.0));
    }

    return vec4(0.0);
}
