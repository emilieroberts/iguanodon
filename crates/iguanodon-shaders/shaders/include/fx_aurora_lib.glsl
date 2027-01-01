// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
vec4 evaluate_aurora_luminosity(
    float uv_x,
    float uv_y,
    vec2 px_pos,
    vec2 pointer_pos,
    float t_sec,
    vec4 base_fill
) {
    float base_luma = (base_fill.r + base_fill.g + base_fill.b) * 0.3333;
    bool dark_mode = base_luma < 0.52;
    vec3 sky = dark_mode
        ? mix(vec3(0.03, 0.05, 0.11), vec3(0.06, 0.09, 0.19), clamp(uv_y * 0.85 + uv_x * 0.15, 0.0, 1.0))
        : mix(vec3(0.88, 0.94, 1.00), vec3(0.95, 0.91, 1.00), clamp(uv_y * 0.75 + uv_x * 0.25, 0.0, 1.0));

    float curtain1 = sin(uv_x * 4.8 + t_sec * 0.38 + sin(uv_y * 3.1 - t_sec * 0.22) * 1.25);
    float curtain2 = cos(uv_x * 6.2 - t_sec * 0.31 + cos(uv_y * 2.6 + t_sec * 0.19) * 1.15);
    float ribbon_a = pow(clamp(0.5 + 0.5 * curtain1, 0.0, 1.0), 2.4) * smoothstep(0.98, 0.12, uv_y);
    float ribbon_b = pow(clamp(0.5 + 0.5 * curtain2, 0.0, 1.0), 2.8) * smoothstep(0.92, 0.05, 1.0 - uv_y * 0.65);

    vec3 cyan_glow = dark_mode ? vec3(0.14, 0.94, 0.84) : vec3(0.10, 0.76, 0.88);
    vec3 violet_glow = dark_mode ? vec3(0.62, 0.32, 1.00) : vec3(0.58, 0.42, 0.98);
    vec3 gold_caustic = dark_mode ? vec3(1.00, 0.72, 0.36) : vec3(1.00, 0.78, 0.44);

    float fbm = sample_turbulence(px_pos.x * 0.015 + t_sec * 0.12, px_pos.y * 0.015 - t_sec * 0.08);
    vec3 col = sky;
    col = mix(col, cyan_glow, clamp(ribbon_a * (0.46 + 0.34 * fbm), 0.0, 0.82));
    col = mix(col, violet_glow, clamp(ribbon_b * (0.42 + 0.32 * (1.0 - fbm)), 0.0, 0.76));

    float ptr_d = distance(px_pos, pointer_pos);
    float ptr_bloom = exp(-ptr_d * 0.0042) * 0.34;
    col = clamp(col + gold_caustic * (ptr_bloom + pow(ribbon_a * ribbon_b, 1.35) * 0.45), 0.0, 1.0);

    float eff_a = (base_fill.a >= 0.999) ? 0.90 : clamp(base_fill.a, 0.04, 0.98);
    return vec4(col, eff_a);
}
