// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
// Returns `vec2(shape_half_w, roof_deck_half_w)` at the shape's equator/top so flames stay strictly
// narrower than narrow polygons (e.g. pointed-top Hexagon where horizontal half-width is ~0.88 * half_w).
vec2 eval_shape_flame_spans(vec4 rect, vec4 radii, float exponent_p) {
    vec2 half_sz = rect.zw * 0.5;
    if (exponent_p >= 5.5) {
        float r_box = max(min(half_sz.x, half_sz.y), 1.0);
        float n = clamp(floor(exponent_p + 0.5), 5.0, 24.0);
        float cr = clamp(abs(radii.x), 0.0, r_box * 0.35);
        float an = 3.14159265359 / n;
        int n_int = int(n);
        float apothem = ((n_int & 3) == 0)
            ? max(r_box - cr, 0.5)
            : max((r_box - cr) * cos(an), 0.5);
        float poly_half_w = apothem + cr;
        // Keep the active flame deck comfortably inside the polygon's angled upper roof
        return vec2(poly_half_w, apothem * 0.80 + cr * 0.35);
    }
    float r = clamp(max(abs(radii.x), abs(radii.y)), 0.0, min(half_sz.x, half_sz.y));
    float round_ratio = clamp(r / max(half_sz.x, 1.0), 0.0, 1.0);
    // Narrower deck on full circles / steep chamfers, wider on flat-topped squircles
    float icon_deck = half_sz.x * mix(0.76, 0.68, round_ratio);
    return vec2(half_sz.x, icon_deck);
}

// Evaluates the exact upper boundary Y coordinate `y_surf(qpx)` of any SDF superellipse, circle,
// chamfer, or regular N-gon (Hexagon, Octagon, Dodecagon) so flame tongues move down and hug sloping
// or curved top edges seamlessly without assuming a flat horizontal line.
float eval_shape_top_y(float qpx, vec4 rect, vec4 radii, float exponent_p) {
    vec2 half_sz = rect.zw * 0.5;
    float cx = rect.x + half_sz.x;
    float cy = rect.y + half_sz.y;
    if (exponent_p >= 5.5) {
        float cr = abs(radii.x);
        float y_lo = rect.y - 1.0;
        float y_hi = cy;
        float d_hi = eval_sdf_regular_polygon(vec2(qpx, y_hi), rect, cr, exponent_p);
        if (d_hi >= 0.0) {
            return y_hi;
        }
        float d_lo = eval_sdf_regular_polygon(vec2(qpx, y_lo), rect, cr, exponent_p);
        for (int i = 0; i < 6; ++i) {
            float y_mid = 0.5 * (y_lo + y_hi);
            float d_mid = eval_sdf_regular_polygon(vec2(qpx, y_mid), rect, cr, exponent_p);
            if (d_mid > 0.0) {
                y_lo = y_mid;
                d_lo = d_mid;
            } else {
                y_hi = y_mid;
                d_hi = d_mid;
            }
        }
        float t = clamp(d_lo / max(d_lo - d_hi, 1e-4), 0.0, 1.0);
        return mix(y_lo, y_hi, t);
    }
    float r = clamp(max(abs(radii.x), abs(radii.y)), 0.0, min(half_sz.x, half_sz.y));
    float dx = abs(qpx - cx);
    float flat_span = max(half_sz.x - r, 0.0);
    if (dx <= flat_span || r <= 0.01) {
        return rect.y;
    }
    float qx = dx - flat_span;
    if (qx >= r) {
        return rect.y + r;
    }
    float p = clamp(exponent_p, 1.0, 4.75);
    float u = clamp(qx / r, 0.0, 1.0);
    float qy = r * pow(max(1.0 - pow(u, p), 0.0), 1.0 / p);
    return rect.y + (r - qy);
}

vec4 blackbody_fire_color(float temp) {
    float t = clamp(temp, 0.0, 1.0);
    float r = pow(clamp(t * 2.1, 0.0, 1.0), 0.75);
    float g = pow(clamp((t - 0.22) * 1.45, 0.0, 1.0), 1.35);
    float b = pow(clamp((t - 0.62) * 2.4, 0.0, 1.0), 1.8);
    return vec4(r, g, b, 1.0);
}

// Multi-layered physically-inspired flame colour & heat spectrum driven by `brightness` (0.10..1.00):
// - 0.10 (Deep Red): deep oxblood/garnet inner folds, rich ruby-crimson flame sheets, and scarlet-ember crests.
// - 0.50 (Amber Flame): classic wood/campfire flame with burnt-sienna folds, marigold-orange sheets, and ivory-gold crests.
// - 1.00 (Yellow Flame): vibrant golden-yellow flame body with warm honey-amber folds and sunlit lemon-ivory peaks.
vec3 eval_complex_fire_palette(
    float body_heat,
    float swirl,
    float smoke_veil,
    float highlight,
    float brightness,
    float intensity
) {
    float b = clamp(brightness, 0.08, 1.05);
    float low_k = clamp((0.50 - b) / 0.40, 0.0, 1.0);
    float high_k = clamp((b - 0.50) / 0.50, 0.0, 1.0);
    float int_t = clamp((clamp(intensity, 0.08, 1.15) - 0.10) / 0.90, 0.0, 1.0);

    vec3 stop0 = mix(mix(vec3(0.46, 0.065, 0.008), vec3(0.14, 0.004, 0.004), low_k), vec3(0.76, 0.400, 0.020), high_k);
    vec3 stop1 = mix(mix(vec3(0.92, 0.280, 0.020), vec3(0.56, 0.018, 0.008), low_k), vec3(1.00, 0.730, 0.060), high_k);
    vec3 stop2 = mix(mix(vec3(1.00, 0.560, 0.055), vec3(0.88, 0.050, 0.012), low_k), vec3(1.00, 0.890, 0.180), high_k);
    vec3 stop3 = mix(mix(vec3(1.00, 0.820, 0.220), vec3(1.00, 0.120, 0.018), low_k), vec3(1.00, 0.960, 0.460), high_k);

    float heat_curve = mix(mix(0.98, 1.42, low_k), 0.76, high_k);
    float h = clamp(pow(clamp(body_heat, 0.0, 1.0), heat_curve) * (0.98 + 0.02 * int_t), 0.0, 1.0);
    vec3 core_rgb;
    if (h < 0.34) {
        core_rgb = mix(stop0, stop1, h / 0.34);
    } else if (h < 0.68) {
        core_rgb = mix(stop1, stop2, (h - 0.34) / 0.34);
    } else {
        core_rgb = mix(stop2, stop3, (h - 0.68) / 0.32);
    }

    vec3 ruby_undertone = mix(mix(vec3(0.50, 0.055, 0.012), vec3(0.18, 0.006, 0.006), low_k), vec3(0.88, 0.56, 0.035), high_k);
    vec3 tangerine_eddy = mix(mix(vec3(1.00, 0.540, 0.055), vec3(0.86, 0.055, 0.012), low_k), vec3(1.00, 0.880, 0.240), high_k);
    core_rgb = mix(core_rgb, ruby_undertone, clamp((1.0 - swirl) * 0.18 * (1.0 - 0.25 * high_k), 0.0, 0.20));
    core_rgb = mix(core_rgb, tangerine_eddy, clamp((swirl - 0.46) * 0.48, 0.0, 0.26));

    // Inner hollow folds shift from deep dark oxblood (at Deep Red) -> burnt sienna (Amber) -> warm golden honey (at Yellow)
    vec3 dark_garnet = mix(mix(vec3(0.28, 0.036, 0.005), vec3(0.06, 0.003, 0.003), low_k), vec3(0.68, 0.360, 0.018), high_k);
    float veil_strength = mix(mix(0.32, 0.56, low_k), 0.26, high_k);
    core_rgb = mix(core_rgb, dark_garnet, clamp(smoke_veil * veil_strength, 0.0, 0.62));

    float hl_exp = mix(mix(1.08, 1.12, low_k), 0.88, high_k);
    float hl_gain = mix(mix(0.90, 0.98, low_k), 1.00, high_k);
    float hl = clamp(pow(clamp(highlight, 0.0, 1.0), hl_exp) * hl_gain, 0.0, 1.0);
    vec3 hl_mid  = mix(mix(vec3(1.00, 0.78, 0.16), vec3(0.98, 0.11, 0.018), low_k), vec3(1.00, 0.93, 0.36), high_k);
    vec3 hl_peak = mix(mix(vec3(1.00, 0.96, 0.64), vec3(1.00, 0.58, 0.060), low_k), vec3(1.00, 0.99, 0.82), high_k);
    float peak_lo = mix(0.26, 0.58, low_k);
    float peak_hi = mix(0.84, 0.92, low_k);
    vec3 hl_rgb = mix(hl_mid, hl_peak, smoothstep(peak_lo, peak_hi, hl));
    core_rgb = mix(core_rgb, hl_rgb, clamp(hl * mix(0.92, 0.99, high_k), 0.0, 0.99));

    float lum_scale = (0.98 + 0.02 * int_t) * mix(mix(1.00, 0.96, low_k), 1.05, high_k);
    return clamp(core_rgb * lum_scale, 0.0, 1.0);
}

void accumulate_flame_ribbon_branch(
    float x_local,
    float x_phase,
    float y_up,
    float x_spine,
    float w_left,
    float w_right,
    float h_norm,
    float seed1,
    float seed2,
    float t_sec,
    bool compact_mode,
    inout float tau_sum,
    inout float weighted_heat,
    inout float max_heat,
    inout float hl_accum,
    inout float fold_veil,
    inout float swirl_accum
) {
    float w_avg = 0.5 * (w_left + w_right);
    if (w_avg <= 0.04 || h_norm >= 1.04) {
        return;
    }
    // Analytical sub-pixel box-filter coverage over [x_spine - w_left, x_spine + w_right]
    float aa_half = compact_mode ? 0.52 : 0.62;
    float seg_lo = max(x_spine - w_left, x_local - aa_half);
    float seg_hi = min(x_spine + w_right, x_local + aa_half);
    float px_cov = clamp((seg_hi - seg_lo) / (2.0 * aa_half), 0.0, 1.0);
    if (px_cov <= 0.002) {
        return;
    }

    // Asymmetric normalized cross-ribbon coordinate u in [-1, +1]
    float dx = x_local - x_spine;
    float u = (dx < 0.0)
        ? clamp(dx / max(w_left, 0.28), -1.0, 0.0)
        : clamp(dx / max(w_right, 0.28), 0.0, 1.0);
    float abs_u = abs(u);

    // Rapidly upward-streaming internal fold crease & convective thermal streaks (~95-110 px/s upward)
    float crease_freq = compact_mode ? 0.34 : 0.145;
    float u_crease = 0.34 * sin(y_up * crease_freq - t_sec * (8.8 + 2.4 * seed2) + seed1 * 6.2831853);
    float crease_d = u - u_crease;
    float crease_ridge = exp(-crease_d * crease_d * 8.2);

    float up_stream = sample_warped_fire(
        (x_local + x_phase) * (compact_mode ? 0.055 : 0.032) + seed1 * 2.7,
        y_up * (compact_mode ? 0.052 : 0.030) - t_sec * 3.15 + seed2 * 4.1
    );

    float asym_side = (seed2 > 0.5) ? 1.0 : -1.0;
    float limb_d = (abs_u - 0.56) / 0.24;
    float limb_rim = exp(-limb_d * limb_d) * (0.62 + 0.38 * clamp(u * asym_side + 0.35, 0.0, 1.0));

    // Saturated fiery orange-amber outer sheath framing the bright inner core/folds (just like real diffusion flames)
    float outer_sheath = smoothstep(0.62, 0.98, abs_u);

    // Silky darker burnt-sienna/amber inner fold pocket encoded in RGB contrast while keeping body opacity high
    float trough_d = u + 0.24 * asym_side;
    float wide_enough = smoothstep(compact_mode ? 1.0 : 1.8, compact_mode ? 2.5 : 4.8, w_avg);
    float hollow_trough = exp(-trough_d * trough_d * 5.0)
        * (1.0 - crease_ridge * 0.76)
        * smoothstep(0.05, 0.25, h_norm)
        * wide_enough;

    float sheet_thick = clamp(
        1.08 + 0.52 * limb_rim + 0.56 * crease_ridge + 0.20 * (up_stream - 0.5) - 0.28 * hollow_trough - 0.22 * outer_sheath,
        0.52,
        1.95
    );
    float tip_atten = smoothstep(1.04, 0.82, h_norm);
    float tau_b = px_cov * sheet_thick * (0.55 + 0.85 * tip_atten);
    if (tau_b <= 0.002) {
        return;
    }

    float h_clamped = clamp(h_norm, 0.0, 1.0);
    float vertical_heat = mix(0.86, 0.36, pow(h_clamped, 1.18)) + (up_stream - 0.5) * 0.18;
    float heat_b = clamp(
        vertical_heat + 0.20 * crease_ridge + 0.15 * limb_rim - 0.34 * hollow_trough - 0.22 * outer_sheath,
        0.12,
        0.98
    );
    float base_glint = exp(-y_up * (compact_mode ? 0.45 : 0.14)) * 0.34;
    float hl_b = clamp(
        (0.60 * crease_ridge + 0.44 * limb_rim + 0.18 * smoothstep(0.45, 0.85, up_stream) + base_glint)
            * (1.0 - 0.65 * hollow_trough)
            * (1.0 - 0.84 * outer_sheath)
            * smoothstep(1.02, 0.24, h_clamped),
        0.0,
        1.0
    );

    tau_sum += tau_b;
    weighted_heat += heat_b * tau_b;
    max_heat = max(max_heat, heat_b);
    hl_accum += hl_b * tau_b;
    fold_veil += (hollow_trough * 0.85 + outer_sheath * 0.22) * tau_b;
    swirl_accum += clamp(0.5 * up_stream + 0.25 + 0.25 * sin(u * 2.2 + seed1 * 6.2831853), 0.0, 1.0) * tau_b;
}

// Evaluates multi-tongued flames with upward-streaming convective licks, deep U-shaped catenary valleys,
// razor-sharp narrowing tips, and subtle height-proportional smoke wisps leaving from the flame tips.
vec4 evaluate_dancing_flame_tongues(
    float px,
    float cx,
    float y_up,
    float deck_half_w,
    float max_flame_h,
    float wide_shape,
    float dist_t,
    float bright_gain,
    float glow_gain,
    float fire_alpha_scale,
    float wind,
    float t_sec,
    int icon_seed_x,
    int icon_seed_y,
    bool compact_mode
) {
    float max_smoke_pad = compact_mode ? 0.0 : clamp(max_flame_h * 0.44, 0.0, 34.0);
    if (y_up < -0.5 || max_flame_h <= 0.25 || y_up > max_flame_h * 1.28 + max_smoke_pad + 2.0) {
        return vec4(0.0);
    }
    float x_local = px - cx;
    float pitch = compact_mode
        ? 11.2
        : mix(clamp(deck_half_w * 0.64, 12.5, 18.5), 23.0, wide_shape);
    if (abs(x_local) > deck_half_w + pitch * 1.75) {
        return vec4(0.0);
    }

    int base_col = int(floor(x_local / pitch + 0.5));
    float tau_sum = 0.0;
    float weighted_heat = 0.0;
    float max_heat = 0.0;
    float hl_accum = 0.0;
    float fold_veil = 0.0;
    float swirl_accum = 0.0;
    float smoke_tau = 0.0;
    float smoke_warm_acc = 0.0;
    float smoke_tex_acc = 0.0;
    float icon_phase = float(icon_seed_x) * 0.17 + float(icon_seed_y) * 0.31;
    float x_phase = float(icon_seed_x) * 17.3 + float(icon_seed_y) * 9.7;
    float y_pos = max(y_up, 0.0);

    for (int dk = -2; dk <= 2; ++dk) {
        int col = base_col + dk;
        float seed1 = hash21(col * 13 + icon_seed_x, icon_seed_y + 7);
        float seed2 = hash21(col * 29 + 19 + icon_seed_x, icon_seed_y + 43);
        float seed3 = hash21(col * 47 + 71 + icon_seed_x, icon_seed_y + 109);

        // Planted base anchor (minimal horizontal drift so flames don't rock side-to-side like trees in wind)
        float wander = sin(t_sec * (0.90 + 0.55 * seed2) + seed3 * 6.2831853) * pitch * 0.025;
        float x0 = (float(col) + (seed1 - 0.5) * 0.58) * pitch + wander;
        float u_deck = abs(x0) / max(deck_half_w, 3.5);
        if (u_deck > 1.06) {
            continue;
        }

        float icon_crown = pow(clamp(1.0 - u_deck * u_deck, 0.0, 1.0), mix(0.38, 0.82, dist_t));
        float bar_crown = smoothstep(1.06, 0.84, u_deck);
        float crown_env = mix(icon_crown, bar_crown, wide_shape);
        if (crown_env <= 0.03) {
            continue;
        }

        // Low-frequency upward-advecting buoyancy clusters creating tall flame groups & deep U-shaped valleys
        float macro_n = sample_turbulence((x0 + x_phase) * 0.011 + icon_phase * 0.2, -t_sec * 0.42 + seed3 * 0.4);
        float macro_surge = mix(1.0, 0.42 + 0.92 * smoothstep(0.18, 0.82, macro_n), wide_shape * 0.85 + 0.15);

        // Asymmetric upward-climbing height lick cycle (climbs upward then releases tip upward)
        float lick_rate = 1.50 + 0.85 * seed2;
        float lick_t = fract(t_sec * lick_rate + seed3);
        float lick_climb = smoothstep(0.0, 0.76, lick_t) - 0.78 * smoothstep(0.76, 1.0, lick_t);
        float up_buoy = sample_turbulence((x0 + x_phase) * 0.022 + seed1 * 3.1, -t_sec * 1.55 + seed2 * 5.3);

        float h_variety = (0.44 + 0.62 * seed2) * macro_surge;
        float h_pulse = 0.74 + 0.28 * lick_climb + 0.20 * up_buoy;
        float raw_h_fac = h_variety * h_pulse;
        float hero_weight = (1.0 - wide_shape) * exp(-float(col * col) * 1.35);
        float hero_lick = fract(t_sec * 1.65 + icon_phase * 0.37);
        float hero_pulse = 0.88 + 0.20 * (smoothstep(0.0, 0.75, hero_lick) - 0.75 * smoothstep(0.75, 1.0, hero_lick));
        float col_h_fac = clamp(mix(raw_h_fac, max(raw_h_fac, hero_pulse), hero_weight * 0.86), 0.20, 1.22);
        float h_col = max_flame_h * crown_env * col_h_fac;

        // Height-dependent subtle smoke trail scaling smoothly with both column & overall flame height
        float h_scale = clamp((h_col - 8.0) / 62.0, 0.0, 1.0);
        float max_h_scale = clamp((max_flame_h - 10.0) / 82.0, 0.0, 1.0);
        float col_smoke_gain = compact_mode
            ? 0.0
            : (pow(h_scale, 1.05) * (0.42 + 0.58 * max_h_scale));
        float col_smoke_len = (col_smoke_gain > 0.01)
            ? ((0.30 + 0.70 * col_smoke_gain) * clamp(h_col * 0.44, 4.0, 34.0))
            : 0.0;
        if (h_col <= 0.30 || y_up > h_col * 1.24 + col_smoke_len + 1.2) {
            continue;
        }

        float h_norm = y_pos / h_col;
        // Convective entrainment pulls flanking icon tongues gently inward toward the central updraft
        float entrain = -x0 * (0.24 * (1.0 - wide_shape)) * clamp(h_norm, 0.0, 1.15);

        // Graceful static organic curve + tight, fast-rising upward ripples (no wide side-to-side tree sway!)
        float h_grow = pow(clamp(h_norm, 0.0, 1.25), 0.88);
        float static_curve = sin(y_up * (compact_mode ? 0.17 : 0.072) + seed3 * 6.2831853)
            * pitch * (compact_mode ? 0.13 : 0.19) * h_grow;
        float wf1 = (compact_mode ? 0.34 : 0.155) * (0.86 + 0.32 * seed1);
        float wf2 = (compact_mode ? 0.62 : 0.285) * (0.86 + 0.32 * seed2);
        float ws1 = 9.4 + 3.0 * seed2;
        float ws2 = 15.8 + 4.4 * seed3;
        float s_amp = pitch * (compact_mode ? 0.075 : 0.105) * h_grow;
        float s_wave = (
            sin(y_up * wf1 - t_sec * ws1 + seed3 * 6.2831853) * 0.66
            + sin(y_up * wf2 - t_sec * ws2 + seed1 * 6.2831853) * 0.34
        ) * s_amp;
        float curl_n = sample_warped_fire(
            (x0 + x_phase) * (compact_mode ? 0.050 : 0.025) + seed1 * 3.7,
            y_up * (compact_mode ? 0.055 : 0.028) - t_sec * 3.10 + seed2 * 5.1
        ) - 0.5;
        float fluid_curl = curl_n * pitch * (compact_mode ? 0.14 : 0.18) * pow(clamp(h_norm, 0.0, 1.2), 0.78);
        float wind_shift = wind * y_up * (compact_mode ? 0.20 : 0.45);
        float x_spine = x0 + entrain + static_curve + s_wave + fluid_curl + wind_shift;

        // Sweeping concave catenary base arch + upward-propagating buoyant width boluses narrowing to a 0px needle point
        float skirt_h = clamp(h_col * 0.25, compact_mode ? 1.0 : 2.4, compact_mode ? 3.8 : 14.5);
        float base_skirt = pitch * 0.60 * exp(-y_pos / skirt_h) * smoothstep(1.06, 0.85, u_deck);
        float stem_w0 = pitch * (0.34 + 0.13 * seed3) * clamp(0.68 + 0.32 * col_h_fac, 0.58, 1.12);
        float belly_taper = pow(clamp(1.0 - pow(clamp(h_norm, 0.0, 1.0), 1.26), 0.0, 1.0), 0.80);

        float lobe_env = smoothstep(0.05, 0.40, h_norm) * smoothstep(1.0, 0.70, h_norm);
        float bolus_phase = y_up * (wf1 * 1.08) - t_sec * (ws1 * 1.15) + seed2 * 6.2831853;
        float up_pinch = sample_warped_fire(
            (x0 + x_phase) * (compact_mode ? 0.055 : 0.030) + seed2 * 3.9,
            y_up * (compact_mode ? 0.060 : 0.032) - t_sec * 3.30 + seed3 * 2.7
        ) - 0.5;
        float curl_l = 1.0 + (0.28 * sin(bolus_phase) + 0.24 * up_pinch) * lobe_env;
        float curl_r = 1.0 + (0.28 * sin(bolus_phase + 2.25) - 0.20 * up_pinch) * lobe_env;
        float vis_gate = smoothstep(0.0, 0.55, h_col);
        float w_left = (base_skirt + stem_w0 * belly_taper * curl_l) * vis_gate;
        float w_right = (base_skirt + stem_w0 * belly_taper * curl_r) * vis_gate;

        accumulate_flame_ribbon_branch(
            x_local,
            x_phase,
            y_pos,
            x_spine,
            w_left,
            w_right,
            h_norm,
            seed1,
            seed2,
            t_sec,
            compact_mode,
            tau_sum,
            weighted_heat,
            max_heat,
            hl_accum,
            fold_veil,
            swirl_accum
        );

        // Secondary forked twin ribbon climbing & pinching upward rather than flapping sideways
        if (!compact_mode && seed2 > 0.32 && h_col > 15.0 && h_norm > 0.18 && h_norm < 1.05) {
            float fork_cycle = fract(t_sec * (1.75 + 0.70 * seed3) + seed1);
            float fork_climb = 0.80 + 0.24 * (smoothstep(0.0, 0.74, fork_cycle) - 0.75 * smoothstep(0.74, 1.0, fork_cycle));
            float fork_h = h_col * (0.68 + 0.22 * seed3) * fork_climb;
            float h_fork_norm = y_pos / max(fork_h, 1.0);
            if (h_fork_norm < 1.03) {
                float fork_dir = (seed1 > 0.5) ? 1.0 : -1.0;
                float fork_open = pow(clamp((h_norm - 0.18) / 0.72, 0.0, 1.15), 1.08);
                float fork_ripple = 0.88 + 0.14 * sin(y_up * 0.165 - t_sec * 10.4 + seed3 * 6.2831853);
                float x_fork = x_spine + fork_dir * pitch * (0.23 + 0.15 * seed1) * fork_open * fork_ripple;
                float fork_taper = pow(clamp(1.0 - pow(clamp(h_fork_norm, 0.0, 1.0), 1.22), 0.0, 1.0), 0.84);
                float w_fork = stem_w0 * 0.56 * fork_taper * smoothstep(0.18, 0.34, h_norm);
                accumulate_flame_ribbon_branch(
                    x_local,
                    x_phase,
                    y_pos,
                    x_fork,
                    w_fork,
                    w_fork * 0.92,
                    h_fork_norm,
                    seed3,
                    seed1,
                    t_sec,
                    compact_mode,
                    tau_sum,
                    weighted_heat,
                    max_heat,
                    hl_accum,
                    fold_veil,
                    swirl_accum
                );
            }
        }

        // Pinched-off flamelet teardrop detaching & rising straight upward as each buoyant lick peaks
        if (!compact_mode && seed1 > 0.36 && h_col > 18.0) {
            float puff_t = fract(t_sec * lick_rate + seed3 + 0.24);
            float wisp_center_h = 0.90 + 0.32 * puff_t;
            float wisp_ry = 0.10 * (1.0 - 0.52 * puff_t);
            float dh_wisp = (h_norm - wisp_center_h) / max(wisp_ry, 0.02);
            if (abs(dh_wisp) < 1.0) {
                float wisp_env = sin(puff_t * 3.14159265);
                float v_shape = sqrt(max(1.0 - dh_wisp * dh_wisp, 0.0)) * (1.0 - 0.38 * dh_wisp);
                float w_wisp = stem_w0 * 0.36 * v_shape * wisp_env;
                float x_wisp = x_spine + sin(puff_t * 3.2 + seed1 * 6.2831853) * pitch * 0.045;
                accumulate_flame_ribbon_branch(
                    x_local,
                    x_phase,
                    y_pos,
                    x_wisp,
                    w_wisp,
                    w_wisp,
                    0.76 + 0.22 * clamp((dh_wisp + 1.0) * 0.5, 0.0, 1.0),
                    seed2,
                    seed3,
                    t_sec,
                    compact_mode,
                    tau_sum,
                    weighted_heat,
                    max_heat,
                    hl_accum,
                    fold_veil,
                    swirl_accum
                );
            }
        }

        // Subtle, wispy rising smoke trail leaving from the upper narrowing flame tip, scaled by flame height
        if (col_smoke_gain > 0.01 && y_pos > h_col * 0.68) {
            float smoke_span_y = max(h_col * 0.32 + col_smoke_len, 4.0);
            float smoke_u = (y_pos - h_col * 0.68) / smoke_span_y;
            if (smoke_u > 0.0 && smoke_u < 1.0) {
                float s_wave_smoke = sin(y_pos * 0.11 - t_sec * 4.6 + seed2 * 6.2831853) * pitch * 0.15 * smoke_u;
                float s_curl = (sample_warped_fire(
                    (x0 + x_phase) * 0.026 + seed3 * 3.1,
                    y_pos * 0.030 - t_sec * 2.35 + seed1 * 4.7
                ) - 0.5) * pitch * 0.36 * smoke_u + s_wave_smoke;
                float x_smoke = x_spine + s_curl;
                float deck_taper = mix(1.0, 0.52, smoothstep(0.60, 1.0, u_deck));
                float w_smoke = pitch * (0.14 + 0.32 * pow(smoke_u, 0.85)) * deck_taper;
                float signed_dx = (x_local - x_smoke) / max(w_smoke, 0.75);
                float dx_s = abs(signed_dx);
                if (dx_s < 1.0) {
                    float radial_s = pow(1.0 - dx_s * dx_s, 1.35);
                    float sn1 = sample_warped_fire(
                        (x_local + x_phase) * 0.042 + seed1 * 2.9,
                        y_pos * 0.036 - t_sec * 2.45 + seed2 * 3.3
                    );
                    float sn2 = sample_turbulence(
                        (x_local + x_phase) * 0.082 - seed2 * 1.7,
                        y_pos * 0.062 - t_sec * 3.10
                    );
                    float fil_pos = 0.34 * sin(y_pos * 0.14 - t_sec * 5.2 + seed1 * 6.2831853);
                    float filament = exp(-(signed_dx - fil_pos) * (signed_dx - fil_pos) * 5.5);
                    float wisp_tex = clamp(
                        smoothstep(0.18, 0.78, sn1 * 0.62 + sn2 * 0.38) * 0.72 + filament * 0.48,
                        0.0,
                        1.0
                    );
                    float top_quad_guard = 1.0 - smoothstep(126.0, 149.0, y_pos);
                    float vert_s = smoothstep(0.0, 0.24, smoke_u) * pow(1.0 - smoke_u, 1.15) * top_quad_guard;
                    float d_smoke = radial_s * (0.24 + 0.86 * wisp_tex) * vert_s * col_smoke_gain;
                    smoke_tau += d_smoke;
                    smoke_warm_acc += (1.0 - smoothstep(0.05, 0.46, smoke_u)) * d_smoke;
                    smoke_tex_acc += wisp_tex * d_smoke;
                }
            }
        }
    }

    if (tau_sum <= 0.003 && smoke_tau <= 0.003) {
        return vec4(0.0);
    }

    vec3 smoke_rgb = vec3(0.0);
    float smoke_alpha = 0.0;
    if (smoke_tau > 0.003) {
        float inv_s = 1.0 / smoke_tau;
        float s_warm = clamp(smoke_warm_acc * inv_s, 0.0, 1.0);
        float s_tex = clamp(smoke_tex_acc * inv_s, 0.0, 1.0);
        vec3 ash_rgb = mix(vec3(0.42, 0.44, 0.50), vec3(0.74, 0.77, 0.83), s_tex);
        vec3 lit_tip = eval_complex_fire_palette(0.48, s_tex, 0.26, 0.10, bright_gain, glow_gain);
        smoke_rgb = mix(ash_rgb, lit_tip, s_warm * 0.46);
        smoke_alpha = clamp((1.0 - exp(-smoke_tau * 1.85)) * 0.44 * fire_alpha_scale, 0.0, 0.38);
    }

    vec3 flame_rgb = vec3(0.0);
    float sheet_alpha = 0.0;
    if (tau_sum > 0.003) {
        float inv_tau = 1.0 / tau_sum;
        float overlap_hot = clamp((tau_sum - 1.35) * 0.42, 0.0, 0.42);
        float final_heat = clamp(mix(weighted_heat * inv_tau, max_heat, 0.52) + overlap_hot * 0.26, 0.10, 1.0);
        float final_hl = clamp(hl_accum * inv_tau + overlap_hot * 0.56, 0.0, 1.0);
        float final_veil = clamp(fold_veil * inv_tau * (1.0 - overlap_hot * 1.2), 0.0, 0.88);
        float final_swirl = clamp(swirl_accum * inv_tau, 0.0, 1.0);

        flame_rgb = eval_complex_fire_palette(
            final_heat,
            final_swirl,
            final_veil,
            final_hl,
            bright_gain,
            glow_gain
        );
        sheet_alpha = clamp((1.0 - exp(-tau_sum * 2.35)) * fire_alpha_scale, 0.0, 0.98);
    }

    // Composite untouched vivid flame over the subtle wispy smoke leaving its upper tips
    float total_a = smoke_alpha * (1.0 - sheet_alpha) + sheet_alpha;
    if (total_a <= 0.002) {
        return vec4(0.0);
    }
    vec3 out_rgb = (smoke_rgb * smoke_alpha * (1.0 - sheet_alpha) + flame_rgb * sheet_alpha) / total_a;
    return vec4(clamp(out_rgb, 0.0, 1.0), clamp(total_a, 0.0, 0.98));
}
