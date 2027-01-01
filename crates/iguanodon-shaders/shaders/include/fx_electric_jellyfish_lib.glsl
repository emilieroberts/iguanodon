// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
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
