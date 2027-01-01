// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
// ============================================================================
// Global 3D Hearts (`mat == 26u`)
// ============================================================================
vec4 evaluate_heart_quad_instance(vec2 px, SdfInstance inst) {
    float base_alpha = clamp(inst.fill_color_start.w, 0.0, 1.0);
    if (base_alpha <= 0.002) {
        return vec4(0.0);
    }
    vec2 center = inst.corner_radii.xy;
    float r_heart = max(inst.corner_radii.z, 1.8);
    float theta = inst.corner_radii.w;
    vec3 pri = inst.fill_color_start.rgb;
    vec3 sec = inst.fill_color_end.rgb;
    float pulse_glow = clamp(inst.fill_color_end.w, 0.0, 1.0);
    float tumble_x = clamp(inst.border_color.x, 0.60, 1.05);
    float squish_y = clamp(inst.border_color.y, 0.75, 1.10);
    float yaw_sin = clamp(inst.shadow_color.x, -1.0, 1.0);

    vec2 dd = px - center;
    float bound = r_heart * 1.22;
    if (dot(dd, dd) > bound * bound) {
        return vec4(0.0);
    }

    float ct = cos(theta);
    float st = sin(theta);
    vec2 rot_d = vec2(ct * dd.x + st * dd.y, -st * dd.x + ct * dd.y);
    vec2 q = vec2(rot_d.x / (r_heart * tumble_x), rot_d.y / (r_heart * squish_y));

    vec2 p = vec2(abs(q.x) * 0.66, -q.y * 0.66 + 0.56);
    float sd_p;
    vec2 g_p;
    if (p.y + p.x > 1.0) {
        vec2 dl = p - vec2(0.25, 0.75);
        float len_l = length(dl);
        g_p = (len_l > 1e-4) ? (dl / len_l) : vec2(0.0, 1.0);
        sd_p = len_l - 0.35355339;
    } else {
        vec2 dc = p - vec2(0.0, 1.0);
        float d2_cleft = dot(dc, dc);
        float h_proj = 0.5 * max(p.x + p.y, 0.0);
        vec2 ds = p - vec2(h_proj, h_proj);
        float d2_side = dot(ds, ds);
        float sgn = (p.x - p.y >= 0.0) ? 1.0 : -1.0;
        vec2 dm = (d2_cleft < d2_side) ? dc : ds;
        float dist = sqrt(min(d2_cleft, d2_side));
        g_p = (dist > 1e-4) ? (dm / dist * sgn) : vec2(0.0, -1.0);
        sd_p = dist * sgn;
    }

    float sd = sd_p / 0.66;
    float aa = clamp(1.15 / (r_heart * max(pc.pixel_scale, 1.0)), 0.014, 0.24);
    float halo_w = clamp(2.2 / r_heart, 0.08, 0.28);
    if (sd > halo_w) {
        return vec4(0.0);
    }

    float halo_t = clamp(1.0 - max(sd, 0.0) / halo_w, 0.0, 1.0);
    float halo_a = halo_t * halo_t * (0.10 + 0.08 * pulse_glow) * base_alpha;
    if (sd >= aa) {
        if (halo_a <= 0.002) {
            return vec4(0.0);
        }
        return vec4(pri, halo_a);
    }

    float body_cov = 1.0 - smoothstep(-aa * 0.45, aa, sd);

    float q_sgn = (q.x >= 0.0) ? 1.0 : -1.0;
    float center_blend = smoothstep(0.0, 0.16, abs(q.x));
    vec2 rim_grad = vec2(g_p.x * q_sgn * center_blend, -g_p.y);
    float rim_bevel = 1.0 - smoothstep(0.0, 0.38, -sd);

    float cleft_dx = q.x * 4.2;
    float cleft_dy = (q.y + 0.48) * 3.4;
    float cleft_env = exp(-(cleft_dx * cleft_dx + cleft_dy * cleft_dy));

    float nx_local = q.x * 1.04 + 0.20 * yaw_sin + rim_grad.x * rim_bevel * 0.52 - q.x * 1.35 * cleft_env;
    float ny_local = (q.y + 0.08) * 1.02 + rim_grad.y * rim_bevel * 0.52;

    float nx = clamp(ct * nx_local - st * ny_local, -0.96, 0.96);
    float ny = clamp(st * nx_local + ct * ny_local, -0.96, 0.96);
    float nz = sqrt(max(1.0 - min(nx * nx + ny * ny, 0.92), 0.08));
    vec3 n_surf = normalize(vec3(nx, ny, nz));

    const vec3 light_dir = vec3(-0.38, -0.56, 0.735527);
    const vec3 half_dir = vec3(-0.2003, -0.2952, 0.9342);
    float ndotl = clamp(dot(n_surf, light_dir), -1.0, 1.0);
    float wrap_diff = clamp((ndotl + 0.45) / 1.45, 0.0, 1.0);

    float ndoth = clamp(dot(n_surf, half_dir), 0.0, 1.0);
    float sheen = pow(ndoth, 16.0) * (0.10 + 0.03 * pulse_glow)
        + pow(ndoth, 6.0) * (0.04 + 0.02 * pulse_glow);
    float fresnel_rim = pow(1.0 - n_surf.z, 2.8) * (0.08 + 0.04 * pulse_glow);

    float shade_t = smoothstep(0.05, 0.88, wrap_diff);
    float pulse_lift = 1.0 + 0.03 * pulse_glow;
    vec3 sheen_rgb = mix(pri, vec3(1.0), 0.55) * sheen;
    vec3 c_rgb = mix(sec * vec3(0.54, 0.50, 0.54), pri, shade_t) * pulse_lift
        + sheen_rgb
        + pri * fresnel_rim;
    c_rgb = clamp(c_rgb, 0.0, 1.0);

    float body_a = clamp(body_cov * base_alpha, 0.0, 0.98);
    float out_a = body_a + halo_a * (1.0 - body_a);
    if (out_a <= 0.002) {
        return vec4(0.0);
    }
    vec3 out_rgb = (c_rgb * body_a + pri * (halo_a * (1.0 - body_a))) / out_a;
    return vec4(clamp(out_rgb, 0.0, 1.0), clamp(out_a, 0.0, 1.0));
}
