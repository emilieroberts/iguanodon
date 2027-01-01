// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
float herd_eval_single_print_sdf(vec2 p, int animal) {
    float ax = p.x;
    float ay = abs(p.y);
    if (animal == 0) {
        float d_heel = length(vec2(ax + 0.035, p.y)) - 0.088;
        vec2 t_mid = sw_sd_seg(p, vec2(-0.01, 0.0), vec2(0.115, 0.0));
        vec2 t_side = sw_sd_seg(vec2(ax, ay), vec2(-0.01, 0.03), vec2(0.085, 0.105));
        return sw_smin(d_heel, min(t_mid.x - 0.044, t_side.x - 0.038), 0.025);
    } else if (animal == 1) {
        float d_pad = length(vec2(ax * 0.88, ay * 0.96)) - 0.112;
        float d_cleft = length(vec2(ax - 0.095, p.y * 2.4)) - 0.042;
        return max(d_pad, -d_cleft);
    } else if (animal == 2 || animal == 5) {
        float k_x = (animal == 5) ? 0.95 : 0.88;
        float d_outer = length(vec2(ax * k_x, p.y * 1.05)) - 0.096;
        float d_frog = length(vec2(ax + 0.045, p.y * 1.65)) - 0.052;
        return max(d_outer, -d_frog);
    } else if (animal == 3) {
        vec2 d_main = sw_sd_seg(p, vec2(-0.075, -0.01), vec2(0.115, -0.015));
        vec2 d_outer = sw_sd_seg(p, vec2(-0.045, 0.01), vec2(0.065, 0.085));
        return sw_smin(d_main.x - 0.030, d_outer.x - 0.023, 0.014);
    } else if (animal == 6) {
        float d_half = length(vec2(ax * 0.92, (ay - 0.048) * 1.35)) - 0.072;
        return max(d_half, 0.015 - ay);
    } else if (animal == 7) {
        float d_outer = length(vec2(ax * 0.90, ay - 0.038)) - 0.078;
        float d_inner = length(vec2(ax * 0.95 + 0.01, ay * 1.5)) - 0.036;
        float d_dew = length(vec2(ax + 0.125, ay - 0.048)) - 0.020;
        return min(max(d_outer, -d_inner), d_dew);
    } else if (animal == 8) {
        vec2 d_lobe = sw_sd_seg(vec2(ax, ay), vec2(-0.045, 0.032), vec2(0.050, 0.022));
        return max(d_lobe.x - 0.024, 0.010 - ay);
    } else if (animal == 9) {
        float r_sole = 0.128 + 0.008 * cos(p.y * 36.0) * smoothstep(0.0, 0.10, ax);
        return length(vec2(ax * 0.94, p.y)) - r_sole;
    } else if (animal == 11) {
        vec2 d_lobe = sw_sd_seg(vec2(ax, ay), vec2(-0.088, 0.044), vec2(0.092, 0.026));
        float rad = mix(0.040, 0.024, d_lobe.y);
        return max(d_lobe.x - rad, 0.013 - ay);
    } else if (animal >= 12 && animal <= 19) {
        float d_sole = length(vec2((ax + 0.032) * 1.18, p.y * 0.88)) - 0.082;
        float d_toe0 = length(vec2(ax - 0.082, p.y)) - 0.021;
        float d_toe1 = length(vec2(ax - 0.072, ay - 0.044)) - 0.020;
        float d_toe2 = length(vec2(ax - 0.046, ay - 0.084)) - 0.018;
        return min(d_sole, min(d_toe0, min(d_toe1, d_toe2)));
    } else if (animal == 20) {
        float fy = ay - 0.115;
        vec2 d_main = sw_sd_seg(vec2(ax, fy), vec2(-0.105, 0.0), vec2(0.135, -0.008));
        float d_foot = d_main.x - mix(0.030, 0.017, d_main.y);
        vec2 d_side = sw_sd_seg(vec2(ax, fy), vec2(0.01, 0.014), vec2(0.095, 0.048));
        vec2 d_tail = sw_sd_seg(vec2(ax, ay), vec2(-0.25, 0.0), vec2(-0.10, 0.0));
        return min(min(d_foot, d_side.x - 0.014), d_tail.x - 0.018);
    } else {
        float len_s = (animal == 10) ? 0.072 : 0.062;
        vec2 d_lobe = sw_sd_seg(vec2(ax, ay), vec2(-len_s, 0.038), vec2(len_s, 0.020));
        float rad = mix(0.034, 0.018, d_lobe.y);
        return max(d_lobe.x - rad, 0.011 - ay);
    }
}

vec4 herd_eval_track_quad(vec2 px, SdfInstance inst) {
    float base_alpha = clamp(inst.fill_color_start.w, 0.0, 0.65);
    if (base_alpha <= 0.003) {
        return vec4(0.0);
    }
    vec2 center = inst.corner_radii.xy;
    vec2 f2 = inst.corner_radii.zw;
    float s = max(inst.border_color.x, 6.0);
    float flip = (inst.border_color.y >= 0.0) ? 1.0 : -1.0;
    float jit = inst.border_color.z;
    float age_norm = clamp(inst.border_color.w, 0.0, 1.0);
    int animal = int(floor(inst.fill_color_end.w + 0.5));

    vec2 dxy = (px - center) / s;
    if (dot(dxy, dxy) > 0.62 * 0.62) {
        return vec4(0.0);
    }
    float u = dxy.x * f2.x + dxy.y * f2.y;
    float v = (-dxy.x * f2.y + dxy.y * f2.x) * flip;

    float aa = clamp(1.35 / (s * max(pc.pixel_scale, 1.0)), 0.018, 0.09) + age_norm * 0.025;
    float rim_outer = aa + 0.014;
    float max_r = 0.18 + rim_outer;

    float d;
    if (animal == 3) {
        vec2 p_sel = vec2(u, v - 0.13);
        if (dot(p_sel, p_sel) > max_r * max_r) {
            return vec4(0.0);
        }
        d = herd_eval_single_print_sdf(p_sel, 3);
    } else if (animal == 20) {
        float roo_r = 0.28 + rim_outer;
        if (u * u + v * v > roo_r * roo_r) {
            return vec4(0.0);
        }
        d = herd_eval_single_print_sdf(vec2(u, v), 20);
    } else {
        float j_off = (jit - 0.5) * 0.05;
        bool pick_fore = ((u - (0.005 + j_off)) * 0.41 + (v - 0.005) * 0.31) >= 0.0;
        vec2 p_sel = pick_fore ? vec2(u - (0.21 + j_off), v - 0.16) : vec2(u + (0.20 - j_off), v + 0.15);
        if (dot(p_sel, p_sel) > max_r * max_r) {
            return vec4(0.0);
        }
        d = herd_eval_single_print_sdf(p_sel, animal);
    }
    if (d >= rim_outer) {
        return vec4(0.0);
    }
    float inner_cov = 1.0 - smoothstep(-aa * 0.55, aa, d);
    float rim_cov = (1.0 - smoothstep(0.0, rim_outer, d)) * (1.0 - inner_cov) * 0.15;
    float tot_cov = clamp(inner_cov + rim_cov, 0.0, 1.0);
    if (tot_cov <= 0.002) {
        return vec4(0.0);
    }
    float w_rim = clamp(rim_cov / tot_cov, 0.0, 1.0);
    vec3 col = mix(inst.fill_color_start.rgb, inst.fill_color_end.rgb, w_rim);
    return vec4(col, clamp(tot_cov * base_alpha, 0.0, 1.0));
}

vec4 herd_eval_dust_quad(vec2 px, SdfInstance inst) {
    float base_alpha = clamp(inst.fill_color_start.w, 0.0, 0.80);
    if (base_alpha <= 0.003) {
        return vec4(0.0);
    }
    vec2 center = inst.corner_radii.xy;
    float rad = max(inst.corner_radii.z, 2.0);
    float rot = inst.corner_radii.w;
    vec2 dxy = (px - center) / rad;
    if (dot(dxy, dxy) > 1.22 * 1.22) {
        return vec4(0.0);
    }
    float cr = cos(rot);
    float sr = sin(rot);
    float rx = (cr * dxy.x + sr * dxy.y) / max(inst.border_color.y, 0.5);
    float ry = (-sr * dxy.x + cr * dxy.y) / max(inst.border_color.z, 0.5);
    float seed = inst.border_color.x;
    float age = clamp(inst.fill_color_end.w, 0.0, 1.0);

    float d0 = length(vec2(rx + 0.14, ry + 0.06)) - 0.66;
    float d1 = length(vec2(rx - 0.24, ry - 0.10)) - 0.54;
    float d2 = length(vec2(rx + 0.05, ry - 0.24)) - 0.50;
    float d3 = length(vec2(rx - 0.10, ry + 0.24)) - 0.46;
    float d = sw_smin(sw_smin(d0, d1, 0.28), sw_smin(d2, d3, 0.28), 0.26);
    float wisp = 0.10 * sin(rx * 5.2 + seed) * cos(ry * 5.7 - seed * 0.7);
    d += wisp * (0.6 + 0.7 * age);

    float feather = 0.44 + 0.28 * age;
    float base_cov = 1.0 - smoothstep(-0.48, feather, d);
    float cov = base_cov * sqrt(base_cov);
    if (cov <= 0.003) {
        return vec4(0.0);
    }
    float sun_t = clamp(1.0 - smoothstep(-0.55, 0.65, dxy.x * 0.45 + dxy.y * 0.75), 0.0, 1.0);
    vec3 col = mix(inst.fill_color_end.rgb, inst.fill_color_start.rgb, sun_t);
    return vec4(col, clamp(cov * base_alpha, 0.0, 1.0));
}
