// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
// ============================================================================
// Per-Frond Crystalline Windowpane Frost Fern Quad (`mat == 27u`)
// Zero-loop O(1) domain-folded herringbone frost fern plume with curving main
// rachis, alternating ~51-deg secondary pinnae, serrated ~48-deg tertiary ice
// needles, sparkling micro-granular rime beds, progressive dendritic growth
// (`growth_t`), patchy sublimation melting (`melt_t`), two-tone silver-white &
// cool slate-grey facet shading, and strict translucency (`alpha <= 0.84`).
// ============================================================================
vec4 evaluate_frost_fern_quad_instance(vec2 p, SdfInstance inst) {
    if (abs(inst.shadow_color.w - 27.0) > 0.5) {
        return vec4(0.0);
    }
    float eff_opacity = clamp(inst.fill_color_start.a, 0.0, 0.84);
    float growth_t = clamp(inst.shadow_color.x, 0.0, 1.0);
    float melt_t = clamp(inst.shadow_color.y, 0.0, 1.0);
    if (eff_opacity <= 0.002 || growth_t <= 0.005 || melt_t >= 0.999) {
        return vec4(0.0);
    }

    vec2 root = inst.corner_radii.xy;
    vec2 dir = inst.corner_radii.zw;
    vec2 perp = vec2(-dir.y, dir.x);

    float len_px = max(inst.border_color.x, 8.0);
    float half_w_px = max(inst.border_color.y, 4.0);
    float bend = inst.border_color.z;
    float seed_f = inst.border_color.w;
    float pinna_freq = max(inst.shadow_color.z, 4.0);
    bool is_child_fork = (inst.fill_color_end.a >= 1.5);
    float detail_boost = clamp(is_child_fork ? (inst.fill_color_end.a - 2.0) : inst.fill_color_end.a, 0.0, 1.0);
    float root_rime_scale = is_child_fork ? 0.28 : 1.0;

    vec2 rel = p - root;
    float x_l = dot(rel, dir);
    float y_l = dot(rel, perp);
    float u = x_l / len_px;
    if (u < -0.10 || u > min(growth_t + 0.045, 1.06)) {
        return vec4(0.0);
    }
    float uc = clamp(u, 0.0, 1.0);

    float sway = 0.24 * bend * sin(uc * 4.4 + seed_f * 1.7) * uc * (1.0 - 0.45 * uc);
    float spine_y = len_px * (bend * uc * uc + sway);
    float slope = clamp(2.0 * bend * uc, -0.60, 0.60);
    float v_px = (y_l - spine_y) * inversesqrt(1.0 + slope * slope);
    float av = abs(v_px);

    // Smooth zero-at-root plume envelope (eliminates flat V-chevron cut at u=0!)
    float undul = 0.80
        + 0.20 * sin(uc * 11.7 + seed_f * 2.9)
        + 0.13 * cos(uc * 23.1 - seed_f * 1.3)
        + 0.08 * sin(uc * 37.9 + seed_f * 4.1);
    float base_taper = pow(smoothstep(-0.02, 0.24, u), 0.68);
    float tip_taper = pow(clamp(1.03 - uc, 0.0, 1.0), 0.66);
    float env_px = half_w_px * base_taper * tip_taper * undul;

    float root_rad = half_w_px * (0.24 + 0.14 * detail_boost) * root_rime_scale * clamp(growth_t * 3.2, 0.0, 1.0);
    float r_root = length(rel);
    if (av > env_px * 1.38 + 6.0 && r_root > root_rad + 2.0) {
        return vec4(0.0);
    }

    vec2 g_cell = floor(p * 0.62 + vec2(seed_f * 3.1, seed_f * 5.7));
    float g_h = fract(sin(dot(g_cell, vec2(127.1, 311.7))) * 43758.5453);
    vec2 g_cell2 = floor(p * 0.24 + vec2(-seed_f * 1.9, seed_f * 2.3));
    float g_h2 = fract(sin(dot(g_cell2, vec2(269.5, 183.3))) * 29831.7);
    float fine_wave = 0.5 + 0.5 * sin(p.x * 0.85 + p.y * 0.67 + seed_f * 5.1) * cos(p.x * 0.53 - p.y * 0.91);

    // 1. Secondary herringbone pinnae with graceful outward ostrich-feather arc (+curve_k * av^2!)
    float side = (v_px >= 0.0) ? 1.0 : -1.0;
    float sin_a = 0.76;
    float cot_a = 0.88 - 0.18 * uc;
    float curve_k = 0.30 + 0.12 * sin(seed_f * 2.3 + side);
    float arc_px = curve_k * (av * av) / max(half_w_px, 8.0) + 1.35 * sin(av * 0.18 + seed_f * 3.7);
    float u_root = u - (av * cot_a + arc_px) / len_px;
    float p_dist_px = av / sin_a;
    float side_shift = (side > 0.0) ? 0.0 : 0.5;
    float p_coord = u_root * pinna_freq + side_shift;
    float p_id = floor(p_coord);
    float p_frac = fract(p_coord) - 0.5;

    float h1 = fract(sin(p_id * 127.1 + side * 311.7 + seed_f * 19.1) * 43758.5453);
    float h2 = fract(sin(p_id * 269.5 - side * 183.3 + seed_f * 31.7) * 28471.319);

    float ur_c = clamp(u_root, 0.0, 1.0);
    float ur_undul = 0.80
        + 0.20 * sin(ur_c * 11.7 + seed_f * 2.9)
        + 0.13 * cos(ur_c * 23.1 - seed_f * 1.3)
        + 0.08 * sin(ur_c * 37.9 + seed_f * 4.1);
    float env_root_px = half_w_px
        * pow(smoothstep(-0.01, 0.22, u_root), 0.68)
        * pow(clamp(1.03 - ur_c, 0.0, 1.0), 0.66)
        * ur_undul;
    float pinna_full_len = (env_root_px / sin_a) * (0.68 + 0.52 * h1);
    float pinna_grow = pow(clamp((growth_t - max(u_root, -0.01)) * 2.35, 0.0, 1.0), 0.74);
    float melt_recede = 1.0 - 0.32 * melt_t * (0.60 + 0.40 * h2);
    float pinna_len = pinna_full_len * pinna_grow * melt_recede;

    float cell_pitch_px = (len_px / pinna_freq) * sin_a;
    float d_pinna_signed = p_frac * cell_pitch_px;
    float d_pinna_px = abs(d_pinna_signed);
    float p_norm = clamp(p_dist_px / max(pinna_len, 0.5), 0.0, 1.5);
    float in_pinna_span = smoothstep(-0.01, 0.03, u_root)
        * smoothstep(growth_t + 0.008, growth_t - 0.02, u_root);

    // 2. Lush feathery tertiary frost plume blades along each secondary pinna (O(1) second fold)
    float b_side = (d_pinna_signed >= 0.0) ? 1.0 : -1.0;
    float p_sub_root = p_dist_px - d_pinna_px * 0.72;
    float barb_pitch = clamp(cell_pitch_px * 0.30, 1.5, 3.2);
    float b_coord = p_sub_root / barb_pitch + ((b_side > 0.0) ? 0.0 : 0.5);
    float b_id = floor(b_coord);
    float b_frac = fract(b_coord) - 0.5;
    float hb = fract(sin(b_id * 73.7 + p_id * 191.3 + b_side * 57.1 + seed_f * 13.7) * 31753.91);

    float sub_norm = clamp(p_sub_root / max(pinna_len, 0.5), 0.0, 1.5);
    float barb_profile = smoothstep(-0.04, 0.12, sub_norm) * smoothstep(1.04, 0.14, sub_norm);
    float barb_max_len = cell_pitch_px
        * (0.66 + 0.34 * detail_boost)
        * (0.64 + 0.58 * hb)
        * barb_profile
        * (1.0 - 0.40 * melt_t);
    float b_dist_px = d_pinna_px * 1.24;
    float b_perp_px = abs(b_frac) * barb_pitch * 0.76;
    float serrate = 0.88 + 0.24 * sin(b_dist_px * 2.4 + hb * 6.2831853);

    // 3. Central rachis + secondary pinna midribs + lush feathery ice web + zero-leakage rime bed
    float stem_half_w = mix(1.55, 0.45, uc) * (1.0 + 0.25 * detail_boost);
    float stem_in = smoothstep(-0.02, 0.02, u) * smoothstep(growth_t + 0.008, growth_t - 0.018, u);
    float stem_cov = smoothstep(stem_half_w + 0.70, max(stem_half_w - 0.45, 0.0), av) * stem_in;

    float rib_half_w = mix(1.28, 0.36, clamp(p_norm, 0.0, 1.0)) * (0.94 + 0.26 * detail_boost);
    float rib_len_mask = (pinna_len > 0.7)
        ? smoothstep(pinna_len + 0.8, max(pinna_len - 1.2, 0.0), p_dist_px)
        : 0.0;
    float rib_cov = smoothstep(rib_half_w + 0.65, max(rib_half_w - 0.42, 0.0), d_pinna_px)
        * rib_len_mask
        * in_pinna_span;

    float barb_t = clamp(b_dist_px / max(barb_max_len, 0.4), 0.0, 1.0);
    float barb_half_w = mix(1.02, 0.28, barb_t) * serrate;
    float barb_len_mask = (barb_max_len > 0.40 && pinna_len > 1.0)
        ? (smoothstep(barb_max_len + 0.60, max(barb_max_len - 0.95, 0.0), b_dist_px)
            * smoothstep(-0.4, 0.35, p_sub_root)
            * smoothstep(pinna_len + 0.2, max(pinna_len - 0.9, 0.0), p_sub_root))
        : 0.0;
    float crystal_tex = 0.72 + 0.28 * (0.55 * g_h + 0.45 * fine_wave);
    float barb_cov = smoothstep(barb_half_w + 0.58, max(barb_half_w - 0.38, 0.0), b_perp_px)
        * barb_len_mask
        * in_pinna_span
        * crystal_tex;

    float web_reach = barb_max_len * (0.58 + 0.18 * detail_boost);
    float web_cov = (web_reach > 0.4 && pinna_len > 1.2)
        ? (smoothstep(web_reach, 0.0, b_dist_px)
            * rib_len_mask
            * in_pinna_span
            * (0.34 + 0.38 * g_h)
            * (0.55 + 0.45 * detail_boost))
        : 0.0;

    float radial_window = pow(clamp(1.0 - av / max(env_px * 1.05 + 1.5, 3.0), 0.0, 1.0), 2.1);
    float spine_window = smoothstep(-0.02, 0.08, u) * smoothstep(growth_t, max(growth_t - 0.10, 0.0), u);
    float root_window = pow(clamp(1.0 - r_root / max(root_rad, 1.0), 0.0, 1.0), 1.85);
    float rime_zone = max(radial_window * spine_window * smoothstep(0.88, 0.0, uc), root_window * 0.85)
        * (0.32 + 0.68 * g_h2);
    float rime_thresh = mix(0.62, 0.20, detail_boost);
    float rime_grain = smoothstep(rime_thresh, rime_thresh + 0.28, 0.65 * g_h + 0.35 * fine_wave)
        * rime_zone
        * (0.32 + 0.48 * detail_boost)
        * (1.0 - 0.55 * melt_t);

    float crystal_cov = max(max(stem_cov, rib_cov * 0.96), max(barb_cov * 0.90, max(web_cov, rime_grain)));
    float sublim_edge = melt_t * 0.42 * (0.55 + 0.45 * g_h2);
    float melt_erode = smoothstep(sublim_edge, sublim_edge + 0.58, crystal_cov);
    float melt_fade = smoothstep(1.0, 0.0, melt_t);
    float final_cov = crystal_cov * mix(1.0, melt_erode, 0.55 * melt_t) * melt_fade;
    if (final_cov <= 0.003) {
        return vec4(0.0);
    }

    // 4. High-contrast two-tone faceted ice shading (snow-white sunlit ridge + cool slate-grey facet)
    float stem_bevel = clamp(-v_px / max(stem_half_w + 0.45, 0.55), -1.0, 1.0);
    float pinna_bevel = clamp(-d_pinna_signed / max(rib_half_w + 0.45, 0.55), -1.0, 1.0) * side;
    float barb_bevel = clamp(-(b_frac * barb_pitch) / max(barb_half_w + 0.35, 0.45), -1.0, 1.0) * b_side;
    float bevel = mix(mix(barb_bevel, pinna_bevel, clamp(rib_cov, 0.0, 1.0)), stem_bevel, clamp(stem_cov, 0.0, 1.0));
    float facet_jitter = (g_h - 0.5) * 0.30;
    float lit_t = clamp(0.50 + 0.48 * bevel + facet_jitter, 0.0, 1.0);

    float glint = smoothstep(0.82, 0.99, g_h) * (0.35 + 0.65 * max(rib_cov, barb_cov)) * 0.30;
    float fresh_tip = smoothstep(0.14, 0.0, abs(u - growth_t))
        * (1.0 - smoothstep(0.96, 1.0, growth_t))
        * 0.16;
    float hi_lift = clamp(glint + fresh_tip, 0.0, 0.42);

    vec3 ice_rgb = mix(inst.fill_color_end.rgb, inst.fill_color_start.rgb, lit_t);
    ice_rgb = clamp(mix(ice_rgb, vec3(1.0), hi_lift), 0.0, 1.0);
    float out_a = clamp(final_cov * eff_opacity, 0.0, 0.84);
    return vec4(ice_rgb, out_a);
}
