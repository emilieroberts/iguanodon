// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
vec4 evaluate_global_rising_smoke(
    vec2 px,
    vec2 uv,
    vec2 pointer_pos,
    float t_sec,
    float intensity,
    float density_in,
    float irreg_in,
    float scale_in,
    float page_seed,
    vec3 primary_rgb,
    vec3 secondary_rgb,
    float blackness_in,
    bool rainbow_cycle
) {
    float eff_int = clamp(intensity, 0.12, 1.0);
    float int_t = clamp((eff_int - 0.15) / 0.85, 0.0, 1.0);
    float dens = clamp((density_in - 0.10) / 0.90, 0.0, 1.0);
    float wind_amt = clamp(irreg_in, 0.0, 1.0);
    float sc = clamp(scale_in, 0.40, 2.00);
    float blackness = clamp(blackness_in, 0.0, 1.0);
    vec2 spx = px / sc + vec2(page_seed * 137.9, page_seed * 61.3);
    float rise_alt = clamp(1.0 - uv.y, 0.0, 1.0);

    // Zero-mean signed crosswind using sin^3(theta) = 0.75*sin(theta) - 0.25*sin(3*theta) + gentle secondary breeze:
    // Smoothly cycles between Right Diagonal (+), a natural Straight-Up plateau (0), and Left Diagonal (-),
    // integrated analytically so d(x_lat)/dt == v_lat(t) with zero secular whipback at arbitrary uptime.
    float phi1 = page_seed * 2.199 + 0.85;
    float phi2 = page_seed * 1.371 + 2.05;
    float w1 = 0.165;
    float w2 = 0.370;
    float th1 = w1 * t_sec + phi1;
    float th2 = w2 * t_sec + phi2;
    float x_lat = (-0.75 * cos(th1) + (1.0 / 12.0) * cos(3.0 * th1)) / w1
        - (0.20 / w2) * cos(th2);

    // Retarded altitude phase so wind-direction shifts propagate naturally upward from base to top of plumes
    float t_ret = t_sec - rise_alt * 0.85;
    float rth1 = w1 * t_ret + phi1;
    float rth2 = w2 * t_ret + phi2;
    float v_lean = (0.75 * sin(rth1) - 0.25 * sin(3.0 * rth1)) + 0.20 * sin(rth2);

    float ptr_wind = clamp((px.x - pointer_pos.x) * 0.0011, -0.45, 0.45);
    float crosswind_speed = wind_amt * 1.06;
    float lat_disp = crosswind_speed * x_lat;
    float altitude_bend = pow(rise_alt, 1.18) * wind_amt * 1.50 * v_lean + ptr_wind * rise_alt;

    float rise_speed1 = mix(0.32, 0.74, wind_amt);
    float rise_speed2 = mix(0.50, 1.18, wind_amt);
    float curl_scale = 0.10 + 1.35 * wind_amt;
    // +uv.y phase ensures serpentine smoke curls travel upward with the rising plume
    float sway1 = sin(t_sec * (0.62 + 0.95 * wind_amt) + uv.y * 4.6 + page_seed * 1.9)
        * (0.12 + 0.38 * rise_alt) * curl_scale;
    float sway2 = cos(t_sec * (0.50 + 0.85 * wind_amt) + uv.y * 6.4 + 1.7 + page_seed * 2.7)
        * (0.09 + 0.30 * rise_alt) * curl_scale;

    float p1 = sample_warped_fire(
        spx.x * 0.0050 - altitude_bend - lat_disp * 0.58 + sway1,
        spx.y * 0.0054 + t_sec * rise_speed1
    );
    float p2 = sample_warped_fire(
        spx.x * 0.0102 - altitude_bend * 1.25 - lat_disp * 0.98 - sway2 + 4.3,
        spx.y * 0.0108 + t_sec * rise_speed2
    );
    float p3 = sample_turbulence(
        spx.x * 0.0175 - altitude_bend * 1.45 - lat_disp * 1.42,
        spx.y * 0.0165 + t_sec * (rise_speed2 * 1.28) + (p1 - 0.5) * 0.65
    );

    float laminar_ribbons = 0.52 + 0.38 * sin(spx.x * 0.022 - altitude_bend * 2.4) * (0.65 + 0.35 * p1);
    float turbulent_plumes = clamp(p1 * 0.56 + p2 * 0.46 + p3 * 0.36 - 0.06, 0.0, 1.35);
    float plume_field = mix(laminar_ribbons, turbulent_plumes, 0.18 + 0.82 * wind_amt);

    float tendril = smoothstep(mix(0.62, -0.14, dens), mix(0.96, 0.54, dens), plume_field);
    float vertical_env = mix(
        0.40 + 0.60 * smoothstep(0.0, 0.76, uv.y),
        0.86 + 0.14 * smoothstep(0.0, 0.55, uv.y),
        dens * int_t
    ) * smoothstep(0.0, 0.06, uv.y + 0.03);
    float smoke_cov = clamp(tendril * vertical_env, 0.0, 1.0);

    vec3 pri_c = primary_rgb;
    vec3 sec_c = secondary_rgb;
    if (rainbow_cycle) {
        float hue_base = fract(t_sec * 0.045 + uv.y * 0.32 + uv.x * 0.14 + page_seed * 0.17);
        pri_c = color_cycling_spectrum(hue_base).rgb;
        sec_c = color_cycling_spectrum(fract(hue_base + 0.14)).rgb * 0.58;
    }

    // Blackness slider (0% = airy soot-free coloured vapor; 35% = balanced classic smoke; 100% = thick pitch-black soot)
    vec3 light_fold = clamp(mix(sec_c, pri_c, 0.52) * 0.86 + pri_c * 0.16, 0.0, 1.0);
    vec3 mid_ash = sec_c * mix(0.64, 0.36, dens * int_t);
    vec3 pitch_soot = vec3(0.008, 0.010, 0.014) + pri_c * 0.016;
    vec3 dark_core = (blackness < 0.35)
        ? mix(light_fold, mid_ash, blackness / 0.35)
        : mix(mid_ash, pitch_soot, (blackness - 0.35) / 0.65);

    float crest_dim = 1.0 - 0.58 * smoothstep(0.36, 1.0, blackness);
    float airy_lift = 0.06 * (1.0 - smoothstep(0.0, 0.38, blackness));
    vec3 lit_vapor = clamp(pri_c * crest_dim + vec3(airy_lift), 0.0, 1.0);

    float lit_smoke = clamp(p1 * 0.46 + p3 * 0.52 - 0.12 * smoke_cov, 0.0, 1.0);
    float soot_lo = mix(0.06, 0.28, blackness);
    float soot_hi = mix(0.78, 0.90, blackness);
    vec3 col = mix(dark_core, lit_vapor, smoothstep(soot_lo, soot_hi, lit_smoke));

    float smoke_gain = mix(0.26, 1.38, pow(int_t, 0.88)) * mix(0.46, 1.16, dens);
    float a = clamp(smoke_cov * smoke_gain, 0.0, 0.97);
    return vec4(col, a);
}
