// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
// ============================================================================
// Global Fireflies (`mat == 23u`)
// ============================================================================
const int FF_MAX_POSES = 32;
const float FF_POSE_MAGIC = 23.0;

vec4 ff_render_pose(vec2 px, SdfInstance d) {
    float intensity = d.fill_color_end.w;
    if (intensity <= 0.002) {
        return vec4(0.0);
    }
    vec2 pos = d.corner_radii.xy;
    vec2 head = d.corner_radii.zw;
    vec3 pri_rgb = d.fill_color_start.rgb;
    float glow = d.fill_color_start.w;
    vec3 sec_rgb = d.fill_color_end.rgb;
    float s = max(d.border_color.x, 0.90);
    float halo_rad = max(d.border_color.y, 2.0);
    float depth_near = d.border_color.z;
    float wing_phase = d.border_color.w;
    float bank_roll = d.shadow_color.y;
    float dof_blur = d.shadow_color.z;

    vec2 dp = px - pos;
    float reach = (glow > 0.002) ? max(halo_rad + s * 0.90, s * 1.48) : (s * 1.48);
    if (dot(dp, dp) > reach * reach) {
        return vec4(0.0);
    }

    vec2 right = vec2(-head.y, head.x);
    float qx = dot(dp, right) / s;
    float qy = dot(dp, head) / s;

    const float lantern_cy = -0.64;
    vec4 acc = vec4(0.0);

    // 1. Soft oval-core bioluminescent lantern aura centered on the posterior oval butt (`qy ~ -0.64`)
    if (glow > 0.002) {
        float lx = qx * s;
        float ly = (qy - lantern_cy) * s;
        float ld_out = sqrt(lx * lx + (ly * 0.90) * (ly * 0.90));
        if (ld_out < halo_rad) {
            float t_out = ld_out / halo_rad;
            float k_out = max(1.0 - t_out * t_out, 0.0);
            float outer_a = k_out * k_out * k_out * 0.34;

            float ld_mid = sqrt((lx * 1.16) * (lx * 1.16) + (ly * 0.74) * (ly * 0.74));
            float t_mid = min(ld_mid / max(halo_rad * 0.34, 0.9), 1.0);
            float k_mid = max(1.0 - t_mid * t_mid, 0.0);
            float mid_a = k_mid * k_mid * 0.46;

            float depth_gain = mix(0.54, 1.02, depth_near);
            float halo_a = clamp((outer_a + mid_a) * glow * intensity * depth_gain, 0.0, 0.86);
            if (halo_a > 0.001) {
                vec3 h_col = mix(sec_rgb, pri_rgb, smoothstep(0.86, 0.14, t_out));
                acc = vec4(h_col * halo_a, halo_a);
            }
        }
    }

    float detail = smoothstep(2.0, 3.8, s);
    float side_sign = (qx >= 0.0) ? 1.0 : -1.0;
    float roll_tilt = side_sign * bank_roll;

    // 2. Whisper-faint swept-back teardrop insect hindwing flutter blur
    if (detail > 0.02) {
        float sweep = 0.50 - 0.18 * wing_phase;
        float ca = cos(sweep);
        float sa = sin(sweep);
        float ux = abs(qx) - 0.075;
        float uy = qy - 0.14;
        float w_u = ux * ca - uy * sa;
        float w_v = ux * sa + uy * ca;
        float wing_len = clamp(0.45 * (1.0 + 0.14 * roll_tilt), 0.30, 0.54);
        if (w_u > 0.0 && w_u < wing_len) {
            float tw = clamp(w_u / wing_len, 0.0, 1.0);
            float half_chord = wing_len * 0.23 * sin(pow(tw, 0.65) * 3.14159265);
            float wing_d = abs(w_v) / max(half_chord, 0.014);
            if (wing_d < 1.0) {
                float wa_shape = (1.0 - wing_d * wing_d) * (1.0 - 0.25 * tw);
                float base_wa = mix(0.012, 0.078, glow * intensity) * detail;
                float wa = clamp(wa_shape * base_wa, 0.0, 0.09);
                vec3 w_rgb = mix(vec3(0.20, 0.21, 0.24), mix(pri_rgb, vec3(1.0), 0.42), glow);
                acc = vec4(w_rgb * wa + acc.rgb * (1.0 - wa), wa + acc.a * (1.0 - wa));
            }
        }
    }

    // 3. Delicate curved filiform antennae & tiny tucked insect legs on medium/close depth levels
    if (detail > 0.04) {
        float limb_cov = 0.0;
        if (qy > 0.56 && qy < 0.98) {
            float t_ant = clamp((qy - 0.58) / 0.36, 0.0, 1.0);
            float ant_x = max(0.038 + 0.125 * t_ant + 0.082 * t_ant * t_ant - 0.024 * side_sign * bank_roll * t_ant, 0.02);
            float ant_d = abs(abs(qx) - ant_x);
            float ant_w = max(0.024 * (1.0 - 0.30 * t_ant), 0.55 / s);
            float tip_fade = smoothstep(0.56, 0.60, qy) * (1.0 - smoothstep(0.90, 0.97, qy));
            limb_cov = (1.0 - smoothstep(ant_w * 0.30, ant_w, ant_d)) * tip_fade;
        }
        if (qy > -0.34 && qy < 0.24 && abs(qx) > 0.15 && abs(qx) < 0.30) {
            float leg1_y = 0.12 - (abs(qx) - 0.15) * 0.85;
            float leg2_y = -0.14 - (abs(qx) - 0.16) * 0.95;
            float ld = min(abs(qy - leg1_y), abs(qy - leg2_y));
            float lw = max(0.020, 0.48 / s);
            float l_cov = (1.0 - smoothstep(lw * 0.30, lw, ld))
                * smoothstep(0.15, 0.18, abs(qx))
                * (1.0 - smoothstep(0.25, 0.29, abs(qx)));
            limb_cov = max(limb_cov, l_cov * 0.72);
        }
        if (limb_cov > 0.004) {
            float unlit_la = 0.055 * mix(0.45, 1.0, depth_near) * intensity;
            float lit_la = mix(unlit_la, 0.38 * intensity, glow);
            float la = clamp(limb_cov * detail * lit_la, 0.0, 0.42);
            vec3 l_rgb = vec3(0.09, 0.08, 0.09) + 0.10 * glow * pri_rgb;
            acc = vec4(l_rgb * la + acc.rgb * (1.0 - la), la + acc.a * (1.0 - la));
        }
    }

    // 4. Articulated 3-segment insect body: tiny head + pinched pronotum/thorax + longer oval butt
    float bx = qx - 0.016 * bank_roll;
    if (abs(bx) < 0.34 && qy > -1.20 && qy < 0.70) {
        float u_abd = (qy - (-0.48)) / 0.64;
        float taper_abd = clamp(1.0 - 0.15 * clamp(u_abd, -1.1, 1.1), 0.76, 1.12);
        float abd_hw = 0.186 * taper_abd;
        float sd_abd = (sqrt((bx / abd_hw) * (bx / abd_hw) + u_abd * u_abd) - 1.0) * abd_hw;

        float u_tho = (qy - 0.32) / 0.18;
        float tho_hw = 0.154 * (1.0 - 0.15 * clamp(u_tho, -1.1, 1.1));
        float sd_tho = (sqrt((bx / tho_hw) * (bx / tho_hw) + u_tho * u_tho) - 1.0) * tho_hw;

        float u_hd = (qy - 0.545) / 0.085;
        const float hd_hw = 0.094;
        float sd_hd = (sqrt((bx / hd_hw) * (bx / hd_hw) + u_hd * u_hd) - 1.0) * hd_hw;

        float sd_body = min(sd_abd, min(sd_tho, sd_hd));
        float aa_u = clamp(0.95 / s + 0.08 * dof_blur, 0.035, 0.30);
        if (sd_body < aa_u) {
            float body_cov = 1.0 - smoothstep(-aa_u * 0.45, aa_u, sd_body);
            if (body_cov > 0.002) {
                float local_hw = (qy < 0.15) ? abd_hw : ((qy < 0.48) ? tho_hw : hd_hw);
                float nx_c = clamp(bx / max(local_hw, 0.05), -1.0, 1.0);
                float nz_b = sqrt(max(1.0 - nx_c * nx_c, 0.0));

                float is_abd = 1.0 - smoothstep(0.06, 0.17, qy);
                float lantern_seg = is_abd * (1.0 - smoothstep(-0.26, -0.06, qy));

                float ely_t = clamp((0.15 - qy) / 0.61, 0.0, 1.0);
                float ely_cx = 0.048 + 0.115 * ely_t;
                float ely_u = (qy - (-0.155)) / 0.31;
                float ely_x = (abs(bx) - ely_cx) / 0.066;
                float ely_d = sqrt(ely_x * ely_x + ely_u * ely_u);
                float ely_mask = is_abd * (1.0 - smoothstep(0.75, 1.05, ely_d)) * detail * 0.70;

                float lit = lantern_seg * (1.0 - ely_mask * 0.82) * glow;

                float unlit_alpha = 0.074 * mix(0.45, 1.05, depth_near) * intensity;
                float dark_lit_alpha = mix(unlit_alpha, 0.48 * mix(0.68, 1.0, depth_near), glow * intensity);
                float seg_alpha = mix(dark_lit_alpha, clamp(0.96 * intensity, 0.20, 0.98), lit);
                float ba = clamp(body_cov * seg_alpha, 0.0, 0.98);

                float is_tho = smoothstep(0.13, 0.20, qy) * (1.0 - smoothstep(0.45, 0.51, qy));
                float pron_rim = is_tho * (0.35 + 0.65 * (1.0 - nz_b));
                float rim_glow = (1.0 - nz_b) * glow * 0.24;
                vec3 dark_rgb = vec3(0.07 + 0.18 * pron_rim, 0.06 + 0.07 * pron_rim, 0.07 + 0.02 * pron_rim)
                    + (0.14 + rim_glow) * glow * pri_rgb;

                float sternite_rib = 0.90 + 0.10 * cos((qy + 0.52) * 21.0);
                float q_ax = (qy - (-0.64)) / 0.52;
                float oval_axial = 1.0 - min(q_ax * q_ax, 1.0) * 0.35;
                float hot_core = pow(nz_b, 1.20) * sternite_rib * oval_axial;
                vec3 lan_rgb = mix(pri_rgb, vec3(1.0), clamp(0.42 + 0.48 * hot_core, 0.0, 0.95));
                vec3 b_rgb = mix(dark_rgb, lan_rgb, lit);
                acc = vec4(b_rgb * ba + acc.rgb * (1.0 - ba), ba + acc.a * (1.0 - ba));
            }
        }
    }
    return acc;
}

vec4 evaluate_firefly_quad_instance(vec2 screen_px, SdfInstance inst) {
    vec4 c = ff_render_pose(screen_px, inst);
    if (c.a <= 0.0015) {
        return vec4(0.0);
    }
    return vec4(clamp(c.rgb / c.a, 0.0, 1.0), clamp(c.a, 0.0, 1.0));
}
