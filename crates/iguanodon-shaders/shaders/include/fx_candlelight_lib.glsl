// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
vec4 evaluate_global_candlelight(
    vec2 px,
    vec2 uv,
    vec2 rect_sz,
    float t_in,
    float intensity,
    float density_in,
    float irreg_in,
    float scale_in,
    float page_seed
) {
    float t_sec = t_in + page_seed * 3.17;
    vec2 seed_shift = (page_seed > 0.5)
        ? vec2(sin(page_seed * 1.618) * 0.09, cos(page_seed * 2.718) * 0.05)
        : vec2(0.0);
    float dens = clamp((density_in - 0.10) / 0.90, 0.0, 1.0);
    float irreg = clamp(irreg_in, 0.0, 1.0);
    float sc = clamp(scale_in, 0.40, 2.00);
    float inv_sc = 1.0 / sc;
    float draft = (sample_turbulence(t_sec * 0.48, 1.7) - 0.5) * irreg;
    float draft2 = (sample_turbulence(3.1, t_sec * 0.62) - 0.5) * irreg;
    float raw_flicker = 0.82 + 0.10 * sin(t_sec * 6.9) + 0.06 * sin(t_sec * 14.7 + 1.1)
        + 0.04 * cos(t_sec * 23.3) + draft * 0.36;
    // At irreg == 0.0: calm, steady draft-free flame (`flicker == 1.0`); at irreg == 1.0: lively windy draft flicker
    float flicker = clamp(mix(1.0, raw_flicker, irreg), 0.48, 1.18);
    float aspect = max(rect_sz.x / max(rect_sz.y, 1.0), 0.35);
    float sway_x = (sin(t_sec * 2.2) * 0.018 + draft * 0.042) * irreg;
    float sway_y = (cos(t_sec * 3.1) * 0.010 + draft2 * 0.024) * irreg;

    // Primary reflected candle flame + density-controlled ghost, companion, and 3rd distant candle reflection
    vec2 f1 = vec2(0.74 + seed_shift.x + sway_x, 0.70 + seed_shift.y + sway_y);
    vec2 f1_ghost = f1 + vec2(0.028, -0.020) * sc;
    vec2 f2 = vec2(0.22 - seed_shift.x * 0.7 - sway_x * 0.65, 0.78 - seed_shift.y * 0.6 - sway_y * 0.5);
    vec2 f3 = vec2(0.49 + seed_shift.y + sway_x * 0.45, 0.84 + seed_shift.x * 0.4 + sway_y * 0.35);

    vec2 d1 = vec2((uv.x - f1.x) * aspect, (uv.y - f1.y) * 0.62) * inv_sc;
    if (uv.y < f1.y) {
        float tip_waver = sin(((f1.y - uv.y) * inv_sc) * 24.0 - t_sec * 7.5) * 0.018 * irreg;
        d1.x = (d1.x + tip_waver) * (1.0 + ((f1.y - uv.y) * inv_sc) * 2.6);
    }
    float r1 = length(d1);

    vec2 dg = vec2((uv.x - f1_ghost.x) * aspect, (uv.y - f1_ghost.y) * 0.65) * inv_sc;
    float rg = length(dg);

    vec2 d2 = vec2((uv.x - f2.x) * aspect, (uv.y - f2.y) * 0.68) * inv_sc;
    float r2 = length(d2);

    vec2 d3 = vec2((uv.x - f3.x) * aspect, (uv.y - f3.y) * 0.72) * inv_sc;
    float r3 = length(d3);

    float bloom_spread = 1.6 + 1.2 * (1.0 - dens);
    float core1 = exp(-r1 * 21.0) * flicker;
    float mid1 = exp(-r1 * 6.8) * flicker;
    float bloom1 = exp(-r1 * bloom_spread) * (0.75 + 0.25 * flicker) * (0.65 + 0.50 * dens);
    float ghost = exp(-rg * 13.0) * flicker * 0.34 * (0.25 + 0.90 * dens);
    float companion = (exp(-r2 * 14.0) * 0.48 + exp(-r2 * 3.0) * 0.40)
        * (1.0 + 0.18 * irreg * sin(t_sec * 5.4 + 2.0))
        * smoothstep(0.08, 0.65, dens);
    float candle3 = (exp(-r3 * 16.0) * 0.40 + exp(-r3 * 3.6) * 0.30)
        * (1.0 + 0.16 * irreg * cos(t_sec * 6.1 + 1.1))
        * smoothstep(0.48, 0.96, dens);

    // Warm glass-edge & diagonal specular reflection caustics scaled by `dens`
    float edge_x = min(uv.x, 1.0 - uv.x);
    float edge_y = min(uv.y, 1.0 - uv.y);
    float rim_warmth = exp(-min(edge_x, edge_y) * 11.0) * (0.08 + 0.22 * dens) * flicker;
    float glass_sweep = pow(clamp(1.0 - abs((uv.x * 0.65 + uv.y * 0.45) - 0.72 - sway_x * 0.8) * 3.6, 0.0, 1.0), 2.0)
        * (0.10 + 0.14 * dens) * flicker;

    vec3 deep_amber = vec3(0.92, 0.36, 0.06);
    vec3 honey_gold = vec3(1.00, 0.66, 0.20);
    vec3 candle_ivory = vec3(1.00, 0.96, 0.80);

    vec3 col = deep_amber * (bloom1 * 0.55 + (companion + candle3) * 0.45 + rim_warmth + glass_sweep)
        + honey_gold * (mid1 * 0.68 + ghost * 0.70 + (companion + candle3) * 0.35 + glass_sweep * 0.6)
        + candle_ivory * (core1 * 0.92 + ghost * 0.35 + candle3 * 0.25);
    float lum = clamp(
        bloom1 * 0.26 + mid1 * 0.34 + core1 * 0.48 + ghost * 0.22 + (companion + candle3) * 0.24 + rim_warmth + glass_sweep,
        0.0,
        0.88
    );
    vec3 norm_col = clamp(col / max(lum, 0.22), 0.0, 1.0);
    float a = clamp(lum * clamp(intensity, 0.12, 1.0), 0.0, 0.82);
    return vec4(norm_col, a);
}
