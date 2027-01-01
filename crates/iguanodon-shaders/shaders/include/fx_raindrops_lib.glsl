// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
float rain_linear_hold_ramp(float u) {
    const float e = 0.08;
    const float inv_1_minus_e = 1.0 / (1.0 - e);
    if (u < e) {
        return 0.5 * inv_1_minus_e * (u * u / e);
    } else if (u < 1.0 - e) {
        return inv_1_minus_e * (u - 0.5 * e);
    } else {
        float d = 1.0 - u;
        return 1.0 - 0.5 * inv_1_minus_e * (d * d / e);
    }
}

float rain_sticky_saw(float b, float ti) {
    if (ti < b) {
        return rain_linear_hold_ramp(clamp(ti / max(b, 1e-3), 0.0, 1.0));
    } else {
        float s = clamp((ti - b) / max(1.0 - b, 1e-3), 0.0, 1.0);
        return 1.0 - s * s * (3.0 - 2.0 * s);
    }
}

float rain_n11(float p) {
    float q = fract(p * 0.1031);
    q *= q + 33.33;
    q *= q + q;
    return fract(q);
}

vec3 rain_n13(float p) {
    vec3 p3 = fract(vec3(p) * vec3(0.1031, 0.11369, 0.13787));
    p3 += dot(p3, p3.yzx + 19.19);
    return fract(vec3((p3.x + p3.y) * p3.z, (p3.x + p3.z) * p3.y, (p3.y + p3.z) * p3.x));
}

// Zero-preserving C1 liquid coalescing smooth-maximum for non-negative water heightfields:
// - Strictly 0.0 when `a <= 0.0 && b <= 0.0` (preventing any background height floor or cell-border seams!)
// - Forms a plump, smooth surface-tension meniscus bridge wherever two positive liquid domes overlap.
float rain_smax(float a, float b, float k) {
    if (a <= 0.0) {
        return max(b, 0.0);
    }
    if (b <= 0.0) {
        return a;
    }
    float kk = max(k, 1e-4);
    float h = clamp(0.5 + 0.5 * (b - a) / kk, 0.0, 1.0);
    float poly = mix(a, b, h) + kk * h * (1.0 - h);
    float overlap = smoothstep(0.0, kk * 0.42, min(a, b));
    return mix(max(a, b), poly, overlap);
}

// High-volume 3D liquid meniscus dome profile: steep ~78-deg contact wall at the glass triple-line
// and plump, thick liquid arch in Z so irregular coalesced drops stand proud off the glass in 3D!
float rain_dome_profile(float d, float rad) {
    float u = clamp(d / max(rad, 1e-4), 0.0, 1.0);
    float edge_aa = smoothstep(1.0, 0.85, u);
    return pow(max(1.0 - u * u, 0.0), 0.42) * edge_aa;
}

// Evaluates an organic, contact-line-pinned irregular 3D water blob height dome
// parameterized by `irreg in [0.0, 1.0]`:
// - `irreg == 0.0`: 100% perfectly round 3D isotropic circular dome (`length(dp_uv)`).
// - `irreg == 1.0`: maximum organic contact-line-pinned asymmetry (shear + 2nd/3rd/4th harmonics + dual glass FBM + slump).
float rain_irregular_blob_dome(
    vec2 dp_uv,
    float rad_uv,
    vec2 glass_uv,
    vec3 seed_n,
    float gravity_slump,
    float irreg
) {
    if (irreg <= 0.002) {
        float r0 = length(dp_uv);
        return (r0 > rad_uv) ? 0.0 : rain_dome_profile(r0, rad_uv);
    }

    // Laplace surface-tension flexibility: large heavy drops deform strongly over glass imperfections,
    // while tiny condensation beads keep smoother liquid rims without pixel-scale jaggedness!
    float size_flex = smoothstep(0.008, 0.034, rad_uv);
    float flex_hi = 0.28 + 0.72 * size_flex;

    // Per-drop asymmetric diagonal shear & squash scaled continuously by `irreg`
    float shear_x = (seed_n.x - 0.5) * 0.34 * irreg;
    float aspect_x = mix(1.0, mix(0.84, 1.20, fract(seed_n.y * 9.17)), irreg);
    vec2 q = vec2((dp_uv.x + dp_uv.y * shear_x) * aspect_x, dp_uv.y);

    float r_raw = length(q);
    if (r_raw > rad_uv * (1.02 + 0.46 * irreg)) {
        return 0.0;
    }
    // Direction cosines (cx, sy) without any atan() seam, faded smoothly to 0 at center for C^inf 3D apex!
    float inv_r = 1.0 / max(r_raw, rad_uv * 0.18);
    float cx = q.x * inv_r;
    float sy = q.y * inv_r;
    float rim_t = smoothstep(0.05, 0.72, r_raw / max(rad_uv, 1e-4)) * irreg;

    // Per-drop 2-lobe, 3-lobe, and 4-lobe irregular contact-line pinning harmonics
    float c2 = cx * cx - sy * sy;
    float s2 = 2.0 * cx * sy;
    float c3 = cx * (cx * cx - 3.0 * sy * sy);
    float s3 = sy * (3.0 * cx * cx - sy * sy);
    float c4 = c2 * c2 - s2 * s2;
    float s4 = 2.0 * c2 * s2;

    float ph2 = seed_n.x * 6.2831853;
    float ph3 = seed_n.y * 6.2831853;
    float ph4 = fract(seed_n.z * 3.71) * 6.2831853;
    float harmonic_2 = (c2 * cos(ph2) + s2 * sin(ph2)) * (0.12 + 0.10 * seed_n.z);
    float harmonic_3 = (c3 * cos(ph3) + s3 * sin(ph3)) * (0.10 + 0.09 * fract(seed_n.z * 7.3)) * flex_hi;
    float harmonic_4 = (c4 * cos(ph4) + s4 * sin(ph4)) * (0.04 + 0.05 * fract(seed_n.x * 11.7)) * flex_hi;

    // Dual-scale glass-surface hydrophobic/hydrophilic pinning warp (anchored to screen glass_uv so drops morph as they creep!)
    float fbm_macro = sample_turbulence(
        glass_uv.x * 22.0 + seed_n.x * 4.7,
        glass_uv.y * 22.0 + seed_n.y * 4.7
    ) - 0.5;
    float fbm_micro = sample_turbulence(
        glass_uv.x * 46.0 + seed_n.z * 7.1,
        glass_uv.y * 46.0 + seed_n.x * 7.1
    ) - 0.5;

    // Gravity puddle slump: heavier, wider swollen bottom belly (sy < 0), narrower pinned upper tail (sy > 0)
    float slump = -sy * gravity_slump + cx * sy * (seed_n.y - 0.5) * 0.20;

    float eff_rad = rad_uv * clamp(
        1.0 + rim_t * (harmonic_2 + harmonic_3 + harmonic_4 + fbm_macro * 0.34 + fbm_micro * 0.18 * flex_hi + slump),
        0.68,
        1.34
    );
    return rain_dome_profile(r_raw, eff_rad);
}

// True Snell's-law scene refraction through the spherical water droplet:
// bends & magnifies underlying app icons (`u_icon_atlas`), text glyphs (`u_glyph_atlas`),
// frosted glass cards/dock, bioluminescent jellyfish, and Vulkan backdrops — including while
// co-rotating in 3D Cube or 2D Wheel mode on the same Home Screen page!
vec4 sample_refracted_scene_under_rain(vec2 refr_px, uint rain_inst_idx, float self_params_w) {
    uint self_raw = uint(floor(self_params_w + 0.001));
    float self_rot = self_params_w - float(self_raw);
    uint self_mode = self_raw / 1000u;
    bool self_is_rot = (self_rot > 0.01 && self_rot < 0.99);

    vec3 acc_rgb = vec3(0.0);
    float rem_a = 1.0;
    int start_k = int(rain_inst_idx) - 1;
    int min_k = max(start_k - 160, 0);
    [[dont_unroll]] for (int k = start_k; k >= min_k; --k) {
        SdfInstance other = u_instances.instances[uint(k)];
        uint o_raw = uint(floor(other.params.w + 0.001));
        float o_rot = other.params.w - float(o_raw);
        uint o_mode = o_raw / 1000u;
        bool o_is_rot = (o_rot > 0.01 && o_rot < 0.99);
        vec4 r = other.rect;
        bool same_page_rot = (!self_is_rot && !o_is_rot)
            || (self_is_rot && o_is_rot && o_mode == self_mode && abs(o_rot - self_rot) < 0.004);
        bool is_global_bg = !o_is_rot && r.z >= pc.viewport.x * 0.92 && r.w >= pc.viewport.y * 0.85;
        if (!same_page_rot && !is_global_bg) {
            continue;
        }
        if (refr_px.x < r.x || refr_px.y < r.y || refr_px.x > r.x + r.z || refr_px.y > r.y + r.w) {
            continue;
        }
        if (refr_px.x < other.clip_rect.x || refr_px.y < other.clip_rect.y ||
            refr_px.x > other.clip_rect.x + other.clip_rect.z ||
            refr_px.y > other.clip_rect.y + other.clip_rect.w) {
            continue;
        }
        uint omat = o_raw % 100u;
        if ((omat >= 17u && omat <= 20u) || (omat >= 22u && omat <= 28u)) {
            continue;
        }
        vec2 o_uv = clamp((refr_px - r.xy) / max(r.zw, vec2(1.0)), 0.0, 1.0);
        vec4 s_col = vec4(0.0);
        if (omat == 14u) {
            vec2 a_uv = mix(other.corner_radii.xy, other.corner_radii.zw, o_uv);
            float cov = textureLod(u_glyph_atlas, a_uv, 0.0).r;
            s_col = vec4(other.fill_color_start.rgb, other.fill_color_start.a * cov);
        } else if (omat == 15u) {
            float od = eval_sdf_shape(refr_px, r, vec4(other.fill_color_end.x), other.params.z);
            if (od < 0.5) {
                vec2 a_uv = mix(other.corner_radii.xy, other.corner_radii.zw, o_uv);
                vec4 tex = textureLod(u_icon_atlas, a_uv, 0.0);
                float e_aa = clamp(0.5 - od, 0.0, 1.0);
                s_col = vec4(tex.rgb * other.fill_color_start.rgb, tex.a * other.fill_color_start.a * e_aa);
            }
        } else if (omat == 21u) {
            s_col = evaluate_translucent_jellyfish(
                refr_px - r.xy,
                r.zw,
                pc.time_sec,
                other.fill_color_start,
                other.fill_color_end
            );
        } else {
            float od = eval_sdf_shape(refr_px, r, other.corner_radii, other.params.z);
            if (od < 0.5) {
                float e_aa = clamp(0.5 - od, 0.0, 1.0);
                vec4 fc = mix(other.fill_color_start, other.fill_color_end, o_uv.y);
                if (omat == 16u) {
                    fc = evaluate_aurora_luminosity(
                        o_uv.x,
                        o_uv.y,
                        refr_px - r.xy,
                        pc.pointer - r.xy,
                        pc.time_sec,
                        other.fill_color_start
                    );
                } else if (omat == 12u) {
                    bool dt = ((other.fill_color_start.r + other.fill_color_start.g + other.fill_color_start.b) < 1.5);
                    fc = evaluate_electric_jellyfish_backdrop(o_uv.x, o_uv.y, max(r.z, 1.0), max(r.w, 1.0), pc.time_sec, dt);
                    fc.a = 0.94;
                } else if (omat == 1u || omat == 9u || omat == 13u) {
                    fc.rgb = clamp(fc.rgb + vec3(0.06 * (1.0 - o_uv.y)), 0.0, 1.0);
                }
                float obw = other.params.x;
                if (obw > 0.0 && od >= -obw) {
                    float ba = clamp(other.border_color.a, 0.0, 1.0);
                    fc.rgb = mix(fc.rgb, other.border_color.rgb, ba);
                    fc.a = max(fc.a, ba);
                }
                s_col = vec4(fc.rgb, clamp(fc.a * e_aa, 0.0, 1.0));
            }
        }
        if (s_col.a > 0.005) {
            acc_rgb += rem_a * s_col.rgb * s_col.a;
            rem_a *= (1.0 - s_col.a);
            if (rem_a < 0.02) {
                break;
            }
        }
    }
    float cov_a = clamp(1.0 - rem_a, 0.0, 1.0);
    if (cov_a <= 0.005) {
        return vec4(0.0);
    }
    return vec4(clamp(acc_rgb / cov_a, 0.0, 1.0), cov_a);
}

float rain_static_drops(vec2 uv_raw, float dens, float irreg, float size_scale, float page_seed) {
    // Ultra-fine stationary physical condensation micro-dew on unwiped glass (NO fade-in, NO fade-out —
    // persists at constant volume until physically swept clean by a passing raindrop's trail!)
    vec2 uv = vec2(uv_raw.x + page_seed * 3.71, uv_raw.y);
    float g1 = 44.0 / size_scale;
    float thresh1 = mix(0.93, 0.38, dens);
    vec2 uv1 = uv * g1;
    vec2 id1 = floor(uv1);
    vec2 st1 = fract(uv1) - 0.5;
    vec3 n1 = rain_n13(id1.x * 107.45 + id1.y * 3543.654);
    float c1 = 0.0;
    if (n1.z > thresh1) {
        vec2 p1 = (n1.xy - 0.5) * 0.46;
        float r1 = (0.10 + 0.13 * fract(n1.z * 9.73)) / g1;
        vec2 dp1 = (st1 - p1) / g1;
        c1 = rain_irregular_blob_dome(dp1, r1, uv, n1, 0.09, irreg) * (0.11 + 0.12 * (r1 * g1 / 0.23));
    }

    float g2 = 72.0 / size_scale;
    float thresh2 = mix(0.96, 0.46, dens);
    vec2 uv2 = uv * g2 + vec2(4.17, 7.31);
    vec2 id2 = floor(uv2);
    vec2 st2 = fract(uv2) - 0.5;
    vec3 n2 = rain_n13(id2.x * 193.17 + id2.y * 2189.43);
    float c2 = 0.0;
    if (n2.z > thresh2) {
        vec2 p2 = (n2.xy - 0.5) * 0.48;
        float r2 = (0.09 + 0.12 * fract(n2.z * 13.37)) / g2;
        vec2 dp2 = (st2 - p2) / g2;
        c2 = rain_irregular_blob_dome(dp2, r2, uv, n2, 0.07, irreg) * 0.09;
    }
    return rain_smax(c1, c2, 0.024);
}

// Unified Lagrangian 3D raindrop stream:
// - ZERO fade-in and ZERO fade-out: every single drop `(col_id, id_y)` keeps invariant Lagrangian ID `id_y`
//   and full 100% 3D volume as it slides strictly downward and drips completely off the bottom of the screen!
// - Most drops (~88..92%) originate above the top edge (`uv_half_h + 0.65`) and drip down from the top.
// - Just the occasional drop (`midscreen_prob ~ 0.08..0.12`, ~11%) lands INSTANTLY (`drop_uv_y <= birth_uv_y`, zero fade-in!)
//   at a random mid-screen point right at the start of its sticky pinning hold (`ti == 0.04`), leaves zero trail
//   above `birth_uv_y`, and then drips all the way down off the bottom of the screen!
vec2 rain_drop_layer(
    vec2 uv_in,
    float uv_half_h,
    float t,
    float seed_offset,
    vec2 grid,
    float height_scale,
    float spawn_thresh,
    float midscreen_prob,
    float dens,
    float irreg
) {
    vec2 UV = vec2(uv_in.x + seed_offset * 0.173, uv_in.y);
    float col_id = floor(UV.x * grid.x);
    float col_speed = mix(0.54, 1.44, rain_n11(col_id * 23.17 + seed_offset * 3.1));
    float col_phase = rain_n11(col_id * 7.91 + seed_offset);
    float tc = t * col_speed + col_phase * 7.0;

    // Scroll by 1.00 cell per unit `tc`: max y'(ti) = k_hold <= 0.982 < 1.00 -> NEVER moves upward!
    float uv_y_cells = UV.y * grid.y + tc + col_phase;
    float id_y = floor(uv_y_cells);
    vec3 n = rain_n13(col_id * 35.2 + id_y * 2376.1 + seed_offset * 91.7);
    if (n.y < spawn_thresh) {
        return vec2(0.0);
    }

    vec2 st = vec2(fract(UV.x * grid.x) - 0.5, fract(uv_y_cells));

    float b_stick = mix(0.76, 0.86, fract(n.z * 5.71));
    float k_hold = mix(0.88, 0.982, fract(n.x * 7.13));
    float stick_amp = b_stick * 0.92 * k_hold;

    // Decide whether this drop drips from the top (~89%) or occasionally hits mid-screen (~11%):
    float appear_roll = fract(n.x * 19.37 + n.z * 7.13);
    bool is_midscreen_hit = (appear_roll < midscreen_prob);
    float birth_uv_y = is_midscreen_hit
        ? mix(-0.26 * uv_half_h, 0.80 * uv_half_h, fract(n.z * 13.91 + n.y * 5.17))
        : (uv_half_h + 0.65);

    // Align stick-slip phase for occasional mid-screen drops so at the exact instant `drop_uv_y == birth_uv_y`,
    // `ti == 0.04` (the drop hits instantaneously at full 3D volume and clings where it hit before dripping down!)
    float ti_phase = n.z;
    if (is_midscreen_hit) {
        float y_at_04 = (rain_sticky_saw(b_stick, 0.04) - 0.5) * stick_amp + 0.49;
        float tc_birth = id_y + y_at_04 - col_phase - birth_uv_y * grid.y;
        ti_phase = 0.04 - tc_birth;
    }

    float ti = fract(tc + ti_phase);
    float y = (rain_sticky_saw(b_stick, ti) - 0.5) * stick_amp + 0.49;

    // Exact screen UV.y of the drop head center
    float drop_uv_y = (id_y + y - col_phase - tc) / grid.y;

    // Instant physical arrival: before `drop_uv_y` reaches `birth_uv_y`, drop hasn't landed yet;
    // the exact frame `drop_uv_y <= birth_uv_y`, it is 100% present on glass with ZERO fade-in!
    if (drop_uv_y > birth_uv_y) {
        return vec2(0.0);
    }

    float base_x = (n.x - 0.5) * 0.22;
    float amp_x = (0.13 - min(abs(base_x), 0.11)) * (0.45 + 0.55 * n.z);

    float wy_head = drop_uv_y * 8.6 + n.x * 6.2831853 + seed_offset;
    float wig_head = sin(wy_head + sin(wy_head + sin(wy_head) * 0.55));
    float x_head = base_x + wig_head * amp_x;

    float wy_trail = UV.y * 8.6 + n.x * 6.2831853 + seed_offset;
    float wig_trail = sin(wy_trail + sin(wy_trail + sin(wy_trail) * 0.55));
    float x_trail = base_x + wig_trail * amp_x;

    float sz = mix(0.78, 1.18, fract(n.y * 13.7));
    float age_uv = max(birth_uv_y - drop_uv_y, 0.0);
    // Crisp 30ms surface-tension splash-radius settle right on instant impact (constant 100% height, NO fade-in!)
    float splash_settle = is_midscreen_hit ? (1.0 + 0.10 * exp(-age_uv * 95.0)) : 1.0;
    float rad_uv = (0.225 * sz * splash_settle * (1.07 - 0.07 * irreg)) / grid.x;

    float surge = smoothstep(b_stick - 0.03, b_stick + 0.05, ti) * smoothstep(1.0, 0.96, ti);
    vec2 dp_uv = vec2((st.x - x_head) / grid.x, (st.y - y) / grid.y);
    vec2 dp_deformed = mix(dp_uv, vec2(dp_uv.x * (1.0 + 0.10 * surge), dp_uv.y * (0.94 - 0.16 * surge)), irreg);
    float main_blob = rain_irregular_blob_dome(dp_deformed, rad_uv, UV, n, 0.20 + 0.08 * (1.0 - surge), irreg);

    float main_drop = main_blob * sz * height_scale;
    if (irreg > 0.005) {
        float lobe_gain = smoothstep(0.0, 1.0, irreg);
        float side_sign = (fract(n.z * 9.7) < 0.5) ? -1.0 : 1.0;
        vec2 side_off = vec2(
            side_sign * (0.24 + 0.18 * fract(n.x * 13.3)),
            -0.14 + 0.30 * fract(n.y * 11.1)
        ) * rad_uv * lobe_gain;
        float side_lobe = rain_irregular_blob_dome(
            dp_uv - side_off,
            rad_uv * (0.52 + 0.14 * fract(n.z * 6.3)) * lobe_gain,
            UV + vec2(3.1, 1.4),
            n.zxy,
            0.16,
            irreg
        ) * 0.84 * lobe_gain;

        float tail_slide = is_midscreen_hit ? smoothstep(0.004, 0.045, age_uv) : 1.0;
        vec2 tail_off = vec2(
            (fract(n.y * 17.3) - 0.5) * 0.30,
            (0.36 + 0.18 * fract(n.x * 9.1) + 0.14 * surge) * tail_slide
        ) * rad_uv * lobe_gain;
        float tail_lobe = rain_irregular_blob_dome(
            dp_uv - tail_off,
            rad_uv * (0.40 + 0.12 * fract(n.y * 6.7)) * lobe_gain,
            UV + vec2(1.7, 2.3),
            n.yzx,
            0.10,
            irreg
        ) * 0.70 * lobe_gain * tail_slide;

        float merged_puddle = rain_smax(main_blob, side_lobe, 0.18 * lobe_gain);
        main_drop = rain_smax(merged_puddle, tail_lobe, 0.14 * lobe_gain) * sz * height_scale;
    }

    // Wiped wet trail, stretched sticky trailing bridge, & fine residual micro-mist
    // (For occasional mid-screen hits, `below_birth` clips the trail strictly below `birth_uv_y`!)
    float below_birth = is_midscreen_hit
        ? (smoothstep(birth_uv_y + 0.005, birth_uv_y - 0.016, UV.y) * smoothstep(0.003, 0.024, age_uv))
        : 1.0;
    float r = sqrt(smoothstep(1.0, y, st.y));
    float cd_uv = abs(st.x - x_trail) / grid.x;
    float trail_front = smoothstep(-0.015 * grid.y, 0.025 * grid.y, st.y - y) * below_birth;
    float trail = smoothstep(rad_uv * 0.94 * r, rad_uv * 0.14 * r * r, cd_uv) * trail_front * r;

    float near_head = exp(-max(st.y - y, 0.0) * (10.0 - 4.0 * surge)) * trail_front;
    float neck_rad = rad_uv * (0.28 + 0.18 * surge);
    float neck_dp_x = abs(st.x - mix(x_trail, x_head, near_head)) / grid.x;
    float liquid_neck = rain_dome_profile(neck_dp_x, neck_rad) * near_head * (0.34 + 0.18 * surge) * height_scale * irreg;

    float droplets = 0.0;
    float bead_thresh = mix(0.88, 0.42, dens);
    if (trail_front > 0.004 && cd_uv < rad_uv * 0.96) {
        float bead_freq = 16.0 * (grid.x / 6.4);
        float base_slot = floor(UV.y * bead_freq);
        for (int s_off = 0; s_off <= 1; ++s_off) {
            float slot_id = base_slot + float(s_off) - (fract(UV.y * bead_freq) < 0.5 ? 1.0 : 0.0);
            float b_hash = rain_n11(slot_id * 71.3 + col_id * 19.7 + seed_offset * 13.0);
            if (b_hash > bead_thresh) {
                float slot_y_uv = (slot_id + 0.16 + 0.68 * fract(b_hash * 9.3)) / bead_freq;
                float wy_b = slot_y_uv * 8.6 + n.x * 6.2831853 + seed_offset;
                float wig_b = sin(wy_b + sin(wy_b + sin(wy_b) * 0.55));
                float x_b = base_x + wig_b * amp_x + (fract(b_hash * 29.1) - 0.5) * 0.04 * irreg;
                vec2 bead_dp = vec2((st.x - x_b) / grid.x, UV.y - slot_y_uv);
                float bead_scale = (0.08 + 0.10 * fract(b_hash * 17.3)) * r;
                float bead_rad = rad_uv * max(bead_scale, 0.015);
                vec3 bn = vec3(b_hash, fract(b_hash * 5.7), fract(b_hash * 13.1));
                float b_dome = rain_irregular_blob_dome(bead_dp, bead_rad, UV, bn, 0.14, irreg)
                    * bead_scale * height_scale * 1.15;
                droplets = max(droplets, b_dome * trail_front);
            }
        }
    }

    float cell_edge_guard = smoothstep(0.005, 0.035, st.y) * smoothstep(0.995, 0.965, st.y);
    float head_with_neck = rain_smax(main_drop * cell_edge_guard, liquid_neck * cell_edge_guard, 0.08 * height_scale);
    float m = rain_smax(head_with_neck, droplets, 0.048 * height_scale);
    return vec2(m, trail);
}

vec2 rain_drops_field(vec2 uv, float uv_half_h, float t, float dens, float irreg, float size_scale, float page_seed) {
    float s = rain_static_drops(uv, dens, irreg, size_scale, page_seed);
    float t_sz = t / sqrt(size_scale);
    float sb = page_seed * 53.7;
    // Most drops (~89%) drip continuously from the top all the way off the bottom of the screen;
    // just the occasional drop (~11%) hits instantaneously mid-screen and drips all the way off the bottom!
    vec2 l1 = rain_drop_layer(uv, uv_half_h, t_sz, sb, vec2(6.4, 1.05) / size_scale, 0.98, mix(0.86, 0.24, dens), 0.12, dens, irreg);
    vec2 l2 = rain_drop_layer(uv, uv_half_h, t_sz * 1.16 + 7.3, 37.0 + sb, vec2(10.6, 1.45) / size_scale, 0.68, mix(0.91, 0.26, dens), 0.12, dens, irreg);
    vec2 l3 = rain_drop_layer(uv, uv_half_h, t_sz * 1.28 + 19.1, 83.0 + sb, vec2(4.6, 0.85) / size_scale, 1.16, mix(0.95, 0.60, dens), 0.08, dens, irreg);
    vec2 l4 = rain_drop_layer(uv, uv_half_h, t_sz * 0.72 + 31.7, 137.0 + sb, vec2(15.2, 2.05) / size_scale, 0.54, mix(0.91, 0.24, dens), 0.12, dens, irreg);

    float trails = max(max(l1.y, l2.y), max(l3.y, l4.y));
    s *= (1.0 - clamp(trails * 3.2, 0.0, 0.995));

    float coalesce_k = mix(0.045, 0.105, irreg);
    float m12 = rain_smax(l1.x, l2.x, coalesce_k);
    float m124 = rain_smax(m12, l4.x, coalesce_k * 0.86);
    float moving = rain_smax(m124, l3.x, coalesce_k * 1.14);
    float h = rain_smax(s, moving, mix(0.020, 0.048, irreg));
    return vec2(h, trails);
}

vec4 evaluate_global_raindrops(
    vec2 screen_px,
    vec2 local_px,
    vec2 rect_sz,
    float t_sec,
    float intensity,
    float density_in,
    float irreg_in,
    float scale_in,
    uint rain_inst_idx,
    float self_params_w,
    float page_seed
) {
    float scale_ref = max(min(rect_sz.x, rect_sz.y), 320.0) * 0.94;
    float uv_half_h = (0.5 * rect_sz.y) / scale_ref;
    // Flip Y so +uv.y points UP on screen, matching Shadertoy lighting conventions
    vec2 uv = vec2(local_px.x - 0.5 * rect_sz.x, 0.5 * rect_sz.y - local_px.y) / scale_ref;
    float t = t_sec * 0.23;
    float eff_int = clamp(intensity, 0.12, 1.0);
    float dens = clamp((density_in - 0.10) / 0.90, 0.0, 1.0);
    float irreg = clamp(irreg_in, 0.0, 1.0);
    float size_scale = clamp(scale_in, 0.40, 2.00);

    vec2 c = rain_drops_field(uv, uv_half_h, t, dens, irreg, size_scale, page_seed);

    // 3D OVERHANG CAST SHADOW & FOCUSED CAUSTIC ON THE GLASS BELOW-RIGHT OF EVERY 3D DROP:
    vec2 shadow_probe_uv = uv + (vec2(-2.1, 3.6) * sqrt(size_scale)) / scale_ref;
    float h_overhang = rain_drops_field(shadow_probe_uv, uv_half_h, t, dens, irreg, size_scale, page_seed).x;

    float wipe = smoothstep(0.015, 0.26, c.y);
    float mist_grain = 0.88 + 0.12 * sample_turbulence(local_px.x * 0.035 + page_seed * 7.3, local_px.y * 0.035);
    float mist_a = 0.085 * eff_int * (0.32 + 0.68 * dens) * (1.0 - wipe) * mist_grain;
    float track_sheen = wipe * (1.0 - wipe) * 4.0 * 0.048 * eff_int;

    if (c.x <= 0.001) {
        float ext_shadow = smoothstep(0.04, 0.38, h_overhang) * 0.44 * eff_int;
        float bg_a = clamp(mist_a + track_sheen + ext_shadow, 0.0, 0.50);
        if (bg_a <= 0.002) {
            return vec4(0.0);
        }
        vec3 mist_rgb = mix(vec3(0.74, 0.83, 0.94), vec3(0.90, 0.96, 1.00), clamp(track_sheen * 12.0, 0.0, 1.0));
        vec3 ext_rgb = mix(mist_rgb, vec3(0.012, 0.025, 0.060), clamp(ext_shadow / max(bg_a, 1e-4), 0.0, 1.0));
        return vec4(ext_rgb, bg_a);
    }

    // Analytical finite-difference surface gradient across 1.15 logical pixels for deep 3D liquid normals
    float eps = 1.15 / scale_ref;
    float hx = rain_drops_field(uv + vec2(eps, 0.0), uv_half_h, t, dens, irreg, size_scale, page_seed).x;
    float hy = rain_drops_field(uv + vec2(0.0, eps), uv_half_h, t, dens, irreg, size_scale, page_seed).x;
    float dh_dx = hx - c.x;
    float dh_dy = hy - c.x;

    // Scale normal steepness with `sqrt(size_scale)` so both small and giant drops preserve steep 3D meniscus bevels!
    float z_steep = 26.0 * sqrt(size_scale);
    vec3 n3 = normalize(vec3(-dh_dx * z_steep, -dh_dy * z_steep, 1.0));
    float nz = clamp(n3.z, 0.0, 1.0);
    float slope = clamp(1.0 - nz, 0.0, 1.0);
    float dome_depth = smoothstep(0.02, 0.55, c.x);
    float edge_aa = smoothstep(0.001, 0.018, c.x);

    // 1. FULL-DOME 3D GPU SCENE REFRACTION: convex 3D liquid lens magnifies interior & bends steep meniscus walls
    float lens_disp = 34.0 * mix(0.76, 1.28, clamp((size_scale - 0.50) / 1.20, 0.0, 1.0));
    vec2 refr_offset = vec2(n3.x, -n3.y) * (lens_disp * (0.36 + 0.64 * dome_depth));
    vec4 refr_scene = sample_refracted_scene_under_rain(screen_px - refr_offset, rain_inst_idx, self_params_w);

    // 2. TRUE VOLUMETRIC 3D SHADING ACROSS THE ENTIRE DOME (no hollow-ring interior blackout!):
    // (a) Volumetric lower-right internal 3D caustic pool focused through the thick convex water volume
    vec3 l_belly_pool = normalize(vec3(0.32, -0.68, 0.66));
    float belly_caustic_pool = pow(max(dot(n3, l_belly_pool), 0.0), 3.4)
        * smoothstep(0.02, 0.34, c.x) * (0.55 + 0.45 * dome_depth) * 0.95;

    // (b) Upper-left 3D dome sky reflection + contoured glossy window ridge + crisp pinpoint highlight
    vec3 l_spec1 = normalize(vec3(-0.40, 0.62, 0.67));
    float ndotl1 = max(dot(n3, l_spec1), 0.0);
    float spec_pin = pow(ndotl1, 56.0) * 2.50;
    float spec_ridge = smoothstep(0.81, 0.95, ndotl1) * 0.92 * smoothstep(0.02, 0.16, c.x);
    float dome_sky_grad = pow(ndotl1, 5.5) * 0.34 * smoothstep(0.02, 0.25, c.x);

    // (c) Concentrated lower-right caustic rim & warm refractive dispersion glint
    vec3 l_caus = normalize(vec3(0.36, -0.76, 0.54));
    float caustic_rim = pow(max(dot(n3, l_caus), 0.0), 7.0) * smoothstep(0.015, 0.18, c.x) * (0.35 + 0.65 * slope) * 1.65;
    float caus_warm = pow(max(dot(n3, normalize(vec3(0.26, -0.68, 0.68))), 0.0), 8.5) * (0.30 + 0.70 * slope) * 0.62;

    // (d) Deep 3D upper-left total-internal-reflection meniscus wall + 360-deg surface-tension rim
    float contact_bevel = pow(slope, 1.55) * smoothstep(0.002, 0.055, c.x);
    float upper_shadow_wall = 0.30 + 0.70 * clamp(n3.y * 0.80 - n3.x * 0.32 + 0.24, 0.0, 1.0);
    float thin_fresnel = pow(slope, 2.9) * (0.34 + 0.26 * clamp(-n3.y, 0.0, 1.0));
    float total_spec = spec_pin + spec_ridge;
    float hi_mask = clamp(total_spec + caustic_rim * 0.90 + thin_fresnel * 0.60, 0.0, 1.0);
    // Internal 3D self-thickness absorption near the upper-left wall so the drop looks thick & volumetric
    float dark_w = clamp(
        (contact_bevel * upper_shadow_wall * 0.80 + dome_depth * clamp(n3.y * 0.7 - n3.x * 0.3, 0.0, 1.0) * 0.16)
        * (1.0 - hi_mask * 0.82),
        0.0,
        0.68
    );

    float light_w = clamp(
        belly_caustic_pool * 0.62 + dome_sky_grad + total_spec + caustic_rim + caus_warm * 0.38 + thin_fresnel,
        0.0,
        1.95
    );

    vec3 upper_refract_rgb = vec3(0.012, 0.030, 0.074);
    vec3 belly_sky_rgb = vec3(0.78, 0.91, 1.00);
    vec3 caustic_rgb = mix(vec3(0.86, 0.98, 1.00), vec3(1.00, 0.95, 0.84), clamp(caus_warm, 0.0, 0.70));

    float w_dark = dark_w * 0.98;
    float w_belly = 0.014 + belly_caustic_pool * 0.78 + dome_sky_grad * 0.95 + thin_fresnel * 1.10;
    float w_caus = (caustic_rim + caus_warm * 0.38) * 1.20;
    float w_pin = total_spec * 1.40;
    float weight_sum = max(w_dark + w_belly + w_caus + w_pin, 1e-4);

    vec3 glass_optics_rgb = clamp(
        (upper_refract_rgb * w_dark + belly_sky_rgb * w_belly + caustic_rgb * w_caus + vec3(1.0) * w_pin) / weight_sum,
        0.0,
        1.0
    );
    float optics_a = clamp((0.032 + dome_depth * 0.08 + dark_w * 0.90 + light_w * 0.82) * edge_aa, 0.0, 0.98);

    if (refr_scene.a > 0.01) {
        float lens_a = clamp(refr_scene.a * edge_aa * (0.90 + 0.10 * slope), 0.0, 0.98);
        // Deep 3D liquid wall darkening + volumetric lower-right caustic glow + crisp 3D dome specular
        vec3 refr_lit = refr_scene.rgb * (1.0 - dark_w * 0.66) + belly_sky_rgb * (belly_caustic_pool * 0.22);
        refr_lit = mix(refr_lit, glass_optics_rgb, clamp(optics_a * 0.62, 0.0, 0.88));
        refr_lit = clamp(refr_lit + vec3(total_spec * 0.68 + caustic_rim * 0.34), 0.0, 1.0);
        float combined_a = clamp(max(lens_a, optics_a) * clamp(eff_int * 1.18, 0.24, 1.24), 0.0, 0.98);
        return vec4(refr_lit, combined_a);
    }

    float final_a = clamp(optics_a * clamp(eff_int * 1.18, 0.22, 1.24), 0.0, 0.98);
    return vec4(glass_optics_rgb, final_a);
}
