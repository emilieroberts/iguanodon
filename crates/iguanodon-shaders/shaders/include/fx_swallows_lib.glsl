// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
// ============================================================================
// Global Swallows (`mat == 25u`)
// ============================================================================
const int SWALLOW_MAX_POSES = 36;
const float SWALLOW_POSE_MAGIC = 25.0;


vec4 sw_eval_wing_3d(
    vec2 q,
    float sgn,
    vec3 right_v,
    vec3 up_v,
    vec3 fwd_v,
    float flap,
    float tuck,
    float aa,
    vec3 sun,
    out float z_mean
) {
    vec3 rs = right_v * sgn;
    float a_in = flap;
    float a_out = flap * 1.28 - 0.14;
    float c_in = cos(a_in);
    float s_in = sin(a_in);
    float c_out = cos(a_out);
    float s_out = sin(a_out);

    vec3 w_in = rs * c_in + up_v * s_in;
    vec3 w_out = rs * c_out + up_v * s_out;
    vec3 n_wing = up_v * c_in - rs * s_in;

    float camber = 0.18 + 0.82 * abs(n_wing.z);
    vec3 p0 = rs * 0.055 + up_v * 0.015 + fwd_v * 0.11;
    vec3 p1 = p0 + w_in * (0.44 - 0.05 * tuck) + fwd_v * (0.05 - 0.07 * tuck);
    vec3 p2 = p1 + w_out * (0.74 - 0.07 * tuck) - fwd_v * (0.50 + 0.24 * tuck);
    vec3 p3 = rs * 0.045 - up_v * 0.01 - fwd_v * 0.22;
    vec3 p4 = p1 - fwd_v * (0.26 * camber + 0.04) - w_in * 0.05 - up_v * 0.015;

    z_mean = (p0.z + p1.z + p2.z) * (1.0 / 3.0);

    float d_arm1 = mon_sd_tri(q, p0.xy, p1.xy, p4.xy);
    float d_arm2 = mon_sd_tri(q, p0.xy, p4.xy, p3.xy);
    float d_prim = mon_sd_tri(q, p1.xy, p2.xy, p4.xy);
    vec2 le1 = sw_sd_seg(q, p0.xy, p1.xy);
    vec2 le2 = sw_sd_seg(q, p1.xy, p2.xy);
    float d_camber = min(le1.x - 0.025, le2.x - mix(0.023, 0.008, le2.y));

    float d_wing = min(sw_smin(min(d_arm1, d_arm2), d_prim, 0.024), d_camber) - 0.007;
    if (d_wing > aa) {
        return vec4(0.0);
    }

    float cov = 1.0 - smoothstep(-aa * 0.45, aa, d_wing);
    float dorsal_vis = smoothstep(-0.14, 0.14, n_wing.z);
    vec3 n_vis = (n_wing.z >= 0.0) ? n_wing : -n_wing;
    float diff = clamp(dot(n_vis, sun), 0.0, 1.0);
    float spec = pow(diff, 5.0) * dorsal_vis;

    vec2 span_v = p2.xy - p0.xy;
    float tip_t = clamp(dot(q - p0.xy, span_v) / max(dot(span_v, span_v), 0.05), 0.0, 1.0);

    vec3 dor_rgb = vec3(mix(0.11, 0.06, tip_t), mix(0.18, 0.09, tip_t), mix(0.34, 0.18, tip_t))
        + vec3(0.14, 0.18, 0.28) * diff
        + vec3(0.20, 0.30, 0.44) * spec;
    vec3 ven_rgb = vec3(mix(0.66, 0.28, tip_t), mix(0.62, 0.27, tip_t), mix(0.57, 0.30, tip_t))
        * (0.68 + 0.36 * diff);

    vec3 w_rgb = clamp(mix(ven_rgb, dor_rgb, dorsal_vis), 0.0, 1.0);
    return vec4(w_rgb * cov, cov);
}

vec4 sw_eval_body_and_tail_3d(vec2 q, vec3 right_v, vec3 up_v, vec3 fwd_v, float tail_spread, float aa, vec3 sun) {
    vec3 tail_root = fwd_v * (-0.28);
    float spread = 0.11 + 0.11 * tail_spread;
    vec3 streamer_l = fwd_v * (-0.96) - right_v * spread - up_v * 0.02;
    vec3 streamer_r = fwd_v * (-0.96) + right_v * spread - up_v * 0.02;
    vec3 fan_l = fwd_v * (-0.54) - right_v * (spread * 0.62);
    vec3 fan_r = fwd_v * (-0.54) + right_v * (spread * 0.62);

    vec2 sl = sw_sd_seg(q, tail_root.xy, streamer_l.xy);
    vec2 sr = sw_sd_seg(q, tail_root.xy, streamer_r.xy);
    float d_fan = mon_sd_tri(q, tail_root.xy, fan_l.xy, fan_r.xy);
    float d_tail = min(min(sl.x - mix(0.030, 0.009, sl.y), sr.x - mix(0.030, 0.009, sr.y)), d_fan - 0.006);

    vec4 acc = vec4(0.0);
    if (d_tail < aa) {
        float t_cov = 1.0 - smoothstep(-aa * 0.4, aa, d_tail);
        float dor_vis = smoothstep(-0.2, 0.2, up_v.z);
        vec3 t_rgb = mix(vec3(0.24, 0.24, 0.27), vec3(0.09, 0.13, 0.24), dor_vis);
        acc = vec4(t_rgb * t_cov, t_cov);
    }

    vec3 nose = fwd_v * 0.35;
    vec3 rump = fwd_v * (-0.34);
    vec2 body_seg = sw_sd_seg(q, rump.xy, nose.xy);
    float h_body = body_seg.y;
    float prof = sqrt(max(1.0 - pow((h_body - 0.60) / 0.62, 2.0), 0.0));
    float rad_body = 0.022 + 0.098 * prof;
    float d_body = body_seg.x - rad_body;

    if (d_body < aa) {
        float b_cov = 1.0 - smoothstep(-aa * 0.45, aa, d_body);
        vec2 axis_pt = mix(rump.xy, nose.xy, h_body);
        vec2 lat = (q - axis_pt) / max(rad_body, 0.02);
        float nz = sqrt(max(1.0 - min(dot(lat, lat), 0.96), 0.04));
        vec3 n_surf = normalize(vec3(lat, nz));

        float dorsal_k = dot(n_surf, up_v);
        float dor_mask = smoothstep(-0.08, 0.22, dorsal_k);
        float diff = clamp(dot(n_surf, sun), 0.0, 1.0);
        float spec = pow(diff, 6.0) * dor_mask;

        vec3 dor_rgb = vec3(0.08, 0.14, 0.29) + vec3(0.14, 0.20, 0.30) * diff + vec3(0.22, 0.34, 0.48) * spec;

        float throat_zone = smoothstep(0.68, 0.84, h_body);
        float collar_zone = smoothstep(0.56, 0.66, h_body) * (1.0 - throat_zone);
        vec3 ven_rgb = mix(vec3(0.92, 0.87, 0.79), vec3(0.72, 0.25, 0.15), throat_zone);
        ven_rgb = mix(ven_rgb, vec3(0.12, 0.15, 0.24), collar_zone * 0.75) * (0.66 + 0.38 * diff);

        float beak = smoothstep(0.91, 0.98, h_body);
        vec3 b_rgb = clamp(mix(mix(ven_rgb, dor_rgb, dor_mask), vec3(0.08, 0.08, 0.10), beak), 0.0, 1.0);
        acc = vec4(b_rgb * b_cov + acc.rgb * (1.0 - b_cov), b_cov + acc.a * (1.0 - b_cov));
    }
    return acc;
}

vec4 sw_render_pose(vec2 px, SdfInstance d) {
    float alpha = d.shadow_color.x;
    if (alpha <= 0.003) {
        return vec4(0.0);
    }
    vec2 pos = d.corner_radii.xy;
    float s = max(d.corner_radii.z, 4.0);
    vec2 q = (px - pos) / s;
    if (dot(q, q) > 1.52 * 1.52) {
        return vec4(0.0);
    }

    float flap = d.corner_radii.w;
    vec3 right_v = d.fill_color_start.xyz;
    float tuck = d.fill_color_start.w;
    vec3 up_v = d.fill_color_end.xyz;
    float tail_spread = d.fill_color_end.w;
    vec3 fwd_v = d.border_color.xyz;
    float haze = d.border_color.w;

    float aa = clamp(1.25 / (s * max(pc.pixel_scale, 1.0)), 0.01, 0.14);
    vec3 sun = normalize(vec3(-0.38, -0.62, 0.68));

    float z_left;
    float z_right;
    vec4 w_left = sw_eval_wing_3d(q, -1.0, right_v, up_v, fwd_v, flap, tuck, aa, sun, z_left);
    vec4 w_right = sw_eval_wing_3d(q, 1.0, right_v, up_v, fwd_v, flap, tuck, aa, sun, z_right);
    vec4 body = sw_eval_body_and_tail_3d(q, right_v, up_v, fwd_v, tail_spread, aa, sun);

    vec4 far_w = (z_left <= z_right) ? w_left : w_right;
    vec4 near_w = (z_left <= z_right) ? w_right : w_left;
    vec4 comp = mon_premul_over(near_w, mon_premul_over(body, far_w));
    if (comp.a <= 0.001) {
        return vec4(0.0);
    }

    vec3 rgb = mix(comp.rgb / comp.a, vec3(0.62, 0.70, 0.84), haze * 0.24);
    float out_a = comp.a * alpha * mix(1.0, 0.80, haze);
    return vec4(rgb * out_a, out_a);
}

vec4 evaluate_swallow_quad_instance(vec2 screen_px, SdfInstance inst) {
    vec4 c = sw_render_pose(screen_px, inst);
    if (c.a <= 0.0015) {
        return vec4(0.0);
    }
    return vec4(clamp(c.rgb / c.a, 0.0, 1.0), clamp(c.a, 0.0, 1.0));
}
