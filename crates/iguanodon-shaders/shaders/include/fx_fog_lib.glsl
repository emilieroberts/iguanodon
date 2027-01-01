// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
vec4 evaluate_global_fog(
    vec2 px,
    vec2 uv,
    vec2 rect_sz,
    vec2 pointer_pos,
    float t_sec,
    float intensity,
    float density_in,
    float irreg_in,
    float scale_in,
    float page_seed
) {
    float eff_int = clamp(intensity, 0.12, 1.0);
    float int_t = clamp((eff_int - 0.15) / 0.85, 0.0, 1.0);
    float dens = clamp((density_in - 0.10) / 0.90, 0.0, 1.0);
    float wind_amt = clamp(irreg_in, 0.0, 1.0);
    float sc = clamp(scale_in, 0.40, 2.00);

    // Slowly wandering 2D wind compass: incommensurate X/Y weather frequencies (~48s & ~59s + ~21s/26s meanders)
    // smoothly steer fog across left, right, up, down, and all four diagonals without any secular t*d(dir)/dt whip.
    float px1 = page_seed * 2.399 + 0.65;
    float px2 = page_seed * 1.173 + 2.10;
    float px3 = page_seed * 3.110 + 0.30;
    float py1 = page_seed * 1.847 + 1.95;
    float py2 = page_seed * 2.913 + 0.40;
    float py3 = page_seed * 1.530 + 2.60;

    vec2 slow_v = vec2(
        0.72 * cos(0.131 * t_sec + px1) + 0.36 * cos(0.293 * t_sec + px2),
        0.72 * sin(0.107 * t_sec + py1) + 0.36 * cos(0.241 * t_sec + py2)
    );
    float wind_speed = mix(0.065, 1.15, pow(wind_amt, 0.85));
    // Exact analytical time integral of instantaneous 2D wind velocity: d(disp)/dt == wind_speed * v_inst(t)
    vec2 disp = wind_speed * vec2(
        (0.72 / 0.131) * sin(0.131 * t_sec + px1)
            + (0.36 / 0.293) * sin(0.293 * t_sec + px2)
            + (0.18 * wind_amt / 0.710) * sin(0.710 * t_sec + px3),
        -(0.72 / 0.107) * cos(0.107 * t_sec + py1)
            + (0.36 / 0.241) * sin(0.241 * t_sec + py2)
            - (0.18 * wind_amt / 0.630) * cos(0.630 * t_sec + py3)
    );

    // Align cloud streak elongation & cross-shear dynamically with the instantaneous 2D wind direction
    vec2 w_axis = slow_v / max(length(slow_v), 0.45);
    vec2 w_perp = vec2(-w_axis.y, w_axis.x);
    vec2 cpx = (px - 0.5 * rect_sz) / sc;
    float along_w = dot(cpx, w_axis);
    float across_w = dot(cpx, w_perp);
    vec2 seed_ofs = vec2(page_seed * 1.731, page_seed * 0.897);

    vec2 p_b1 = (cpx + w_axis * (-along_w * 0.38 + across_w * 0.14) * wind_amt) * 0.0038 + seed_ofs - disp * 0.65;
    vec2 p_b2 = (cpx + w_axis * (-along_w * 0.45 + across_w * 0.22) * wind_amt) * 0.0064 + seed_ofs * 1.7 - disp * 1.12;
    float bank1 = sample_warped_fire(p_b1.x, p_b1.y);
    float bank2 = sample_turbulence(p_b2.x, p_b2.y);

    float wisp_freq = 0.0086 + 0.0046 * wind_amt;
    vec2 p_w = (cpx + w_axis * (-along_w * 0.52 + across_w * 0.30) * wind_amt) * wisp_freq
        + seed_ofs * 2.3
        - disp * 1.72
        + w_perp * ((bank2 - 0.5) * (0.24 + 0.88 * wind_amt));
    float wisps = sample_warped_fire(p_w.x, p_w.y);

    float laminar_sheet = clamp(0.50 + (bank1 - 0.5) * 0.58 + (bank2 - 0.5) * 0.24, 0.0, 1.15);
    float turbulent_fog = clamp(bank1 * 0.52 + bank2 * 0.36 + wisps * 0.54 - 0.10, 0.0, 1.35);
    float raw_fog = mix(laminar_sheet, turbulent_fog, 0.22 + 0.78 * wind_amt);

    float strata = mix(
        0.58 + 0.42 * smoothstep(0.04, 0.95, uv.y),
        0.92 + 0.08 * uv.y,
        dens * int_t
    );
    float ptr_clear = 1.0 - 0.46 * exp(-distance(px, pointer_pos) * 0.0085);
    float low_cut = mix(0.54, -0.18, dens);
    float high_cut = mix(0.96, 0.52, dens);
    float fog_cov = clamp(smoothstep(low_cut, high_cut, raw_fog) * strata * ptr_clear, 0.0, 1.0);

    vec3 mist_low = mix(vec3(0.66, 0.75, 0.86), vec3(0.42, 0.50, 0.62), dens * int_t);
    vec3 mist_high = vec3(0.96, 0.985, 1.00);
    float ridge_lit = clamp(bank1 * 0.46 + wisps * 0.58 - 0.06, 0.0, 1.0);
    vec3 col = mix(mist_low, mist_high, mix(0.52, ridge_lit, 0.30 + 0.70 * max(wind_amt, int_t)));

    float power_gain = mix(0.24, 1.34, pow(int_t, 0.88)) * mix(0.45, 1.16, dens);
    float a = clamp(fog_cov * power_gain, 0.0, 0.97);
    return vec4(col, a);
}
