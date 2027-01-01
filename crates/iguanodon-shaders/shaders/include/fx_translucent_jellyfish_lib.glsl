// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
// ============================================================================
// Translucent Bioluminescent Jellyfish Circle Lights (`mat == 21u`)
// Renders Iguanodon's signature abstract circular bioluminescent radial light
// blooms (slowly orbiting, gently breathing diffused frosted-glass light orbs
// with incandescent cores and zero legs/tentacles) with strict `alpha == 0.0`
// outside the blooms so the user's existing wallpaper shines cleanly through
// underneath all desktop icons, widgets, and dock.
// ============================================================================
vec4 evaluate_translucent_jellyfish(
    vec2 px_local,
    vec2 rect_sz,
    float t_sec,
    vec4 primary_and_int,
    vec4 secondary_and_mode
) {
    float w = max(rect_sz.x, 1.0);
    float h = max(rect_sz.y, 1.0);
    float ref_r = clamp(h * 0.215, 76.0, 245.0);
    float intensity = clamp(primary_and_int.a, 0.10, 1.0);
    bool rainbow_mode = (secondary_and_mode.a > 0.5);

    vec2 base_pos[7] = vec2[7](
        vec2(0.165, 0.295),
        vec2(0.335, 0.660),
        vec2(0.135, 0.750),
        vec2(0.485, 0.300),
        vec2(0.635, 0.710),
        vec2(0.785, 0.265),
        vec2(0.875, 0.680)
    );
    vec2 orbit[7] = vec2[7](
        vec2(0.032, 0.052),
        vec2(0.038, 0.062),
        vec2(0.030, 0.048),
        vec2(0.040, 0.065),
        vec2(0.036, 0.058),
        vec2(0.036, 0.060),
        vec2(0.032, 0.054)
    );
    float rad_fac[7] = float[7](0.86, 1.02, 0.78, 0.94, 0.88, 0.96, 0.84);
    float speed_mul[7] = float[7](1.0, -0.8, 1.1, 0.9, -1.0, -0.85, 0.95);
    float phase_off[7] = float[7](0.0, 1.4, 4.1, 2.7, 5.2, 1.9, 3.5);

    // Match the calm 22s Lissajous drift and 6s breathing pulse of Iguanodon's default ElectricJellyfish theme
    float drift_phase = t_sec * (6.28318530718 / 22.0);
    float pulse_phase = t_sec * (6.28318530718 / 6.0);

    vec3 acc_premult = vec3(0.0);
    float acc_a = 0.0;

    for (int i = 0; i < 7; ++i) {
        float angle = drift_phase * speed_mul[i] + phase_off[i];
        float pulse = 0.80 + 0.20 * sin(pulse_phase + phase_off[i]);
        float cx = w * (base_pos[i].x + orbit[i].x * cos(angle));
        float cy = h * (base_pos[i].y + orbit[i].y * sin(angle * 1.3));
        float radius = ref_r * rad_fac[i] * pulse;

        float dx = px_local.x - cx;
        float dy = px_local.y - cy;
        float d_sq = dx * dx + dy * dy;
        if (d_sq >= radius * radius) {
            continue;
        }

        float d = sqrt(d_sq);
        float t_outer = d / max(radius, 1.0);

        vec3 c_pri;
        vec3 c_sec;
        if (rainbow_mode) {
            float hue_i = fract(t_sec * 0.048 + float(i) * 0.142);
            c_pri = color_cycling_spectrum(hue_i).rgb;
            c_sec = color_cycling_spectrum(fract(hue_i + 0.16)).rgb;
        } else {
            c_pri = primary_and_int.rgb;
            c_sec = secondary_and_mode.rgb;
        }

        float orb_mix = 0.12 + 0.52 * (0.5 + 0.5 * sin(float(i) * 2.15));
        vec3 b_rim = mix(c_sec, c_pri, 0.22);
        vec3 b_mid = mix(c_pri, c_sec, orb_mix * 0.65);
        vec3 b_core = mix(mix(c_pri, c_sec, orb_mix * 0.25), vec3(1.0), 0.46);

        // Smooth C2 compact-support radial glow + soft frosted mid-disc + incandescent 42% inner core
        float s_out = max(1.0 - t_outer * t_outer, 0.0);
        float outer_glow = s_out * s_out;
        float mid_disc = smoothstep(0.76, 0.14, t_outer);

        float t_inner = clamp(d / max(radius * 0.42, 1.0), 0.0, 1.0);
        float s_in = max(1.0 - t_inner * t_inner, 0.0);
        float core_glow = s_in * s_in;

        vec3 orb_rgb = mix(b_rim, b_mid, smoothstep(0.95, 0.28, t_outer));
        orb_rgb = mix(orb_rgb, b_core, core_glow * 0.92);

        float orb_a = clamp(
            (outer_glow * 0.42 + mid_disc * 0.24 + core_glow * 0.34) * pulse * intensity,
            0.0,
            0.86
        );
        if (orb_a > 0.001) {
            acc_premult = acc_premult * (1.0 - orb_a) + orb_rgb * orb_a;
            acc_a = acc_a * (1.0 - orb_a) + orb_a;
        }
    }

    if (acc_a <= 0.002) {
        return vec4(0.0);
    }
    // Subtle frosted-glass micro-diffusion inside the glowing orbs, matching ElectricJellyfish
    float grain = (sample_turbulence(px_local.x * 0.14 + t_sec * 0.15, px_local.y * 0.14) - 0.5) * 0.022;
    vec3 out_rgb = clamp(acc_premult / max(acc_a, 1e-4) + vec3(grain), 0.0, 1.0);
    return vec4(out_rgb, clamp(acc_a, 0.0, 0.90));
}
