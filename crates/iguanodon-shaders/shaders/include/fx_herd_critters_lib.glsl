// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
// ============================================================================
// Top-Down 3/4 Herd Movement (`mat == 28u`): Critters, Tracks & Billowing Dust
// ============================================================================
void herd_composite_depth(
    inout vec3 premul,
    inout float acc_a,
    inout float acc_z,
    vec3 rgb,
    float cov,
    float z_new
) {
    if (cov <= 0.001) {
        return;
    }
    if (acc_a <= 0.001) {
        premul = rgb * cov;
        acc_a = cov;
        acc_z = z_new;
        return;
    }
    float front_w = smoothstep(-0.055, 0.055, z_new - acc_z);
    vec3 new_over = rgb * cov + premul * (1.0 - cov);
    vec3 acc_over = premul + rgb * cov * (1.0 - acc_a);
    premul = mix(acc_over, new_over, front_w);
    float out_a = acc_a + cov * (1.0 - acc_a);
    float z_blend = clamp(cov * mix(1.0 - acc_a, 1.0, front_w) / max(out_a, 1e-4), 0.0, 1.0);
    acc_z = mix(acc_z, z_new, z_blend);
    acc_a = out_a;
}

vec3 herd_proj_3d(vec3 p3, vec2 f2, vec2 r2, float roll, float bounce_z) {
    float lift = (p3.z > 0.04) ? (bounce_z * clamp((p3.z - 0.04) * 3.5, 0.0, 1.0)) : 0.0;
    float w_eff = max(p3.z + lift + p3.y * roll * clamp(p3.z * 2.0, 0.0, 1.0), 0.0);
    float wx = f2.x * p3.x + r2.x * p3.y;
    float wy = f2.y * p3.x + r2.y * p3.y;
    return vec3(wx, wy - 0.62 * w_eff, 0.62 * wy + 0.784 * w_eff);
}

vec2 herd_bell(float h, float c, float inv_w) {
    float t = (h - c) * inv_w;
    if (abs(t) >= 1.0) {
        return vec2(0.0);
    }
    float b = 1.0 - t * t;
    return vec2(b * b, -4.0 * inv_w * t * b);
}

void herd_add_curved_capsule_ext(
    inout vec3 premul,
    inout float acc_a,
    inout float acc_z,
    vec2 q,
    vec2 f2,
    vec2 r2,
    float roll,
    float bounce_z,
    float aa,
    float indiv,
    vec3 p0,
    float r0,
    vec3 p1,
    float r1,
    float arch_w,
    int anat_style,
    vec3 col0,
    vec3 col1,
    int pat_mode,
    float sheen,
    float z_bias
) {
    vec3 a3 = herd_proj_3d(p0, f2, r2, roll, bounce_z);
    vec3 b3 = herd_proj_3d(p1, f2, r2, roll, bounce_z);
    vec2 pa = q - a3.xy;
    vec2 ba = b3.xy - a3.xy;
    float ba_len2 = max(dot(ba, ba), 1e-6);
    float h = clamp(dot(pa, ba) / ba_len2, 0.0, 1.0);

    float dz_arch = 4.0 * arch_w * h * (1.0 - h);
    float b_hip = 0.0;
    float b_waist = 0.0;
    float b_rib = 0.0;
    float b_sh = 0.0;
    float dr_dh = 0.0;
    float rad_mul = 1.0;

    if (anat_style != 0) {
        float k_hip = 0.15;
        float k_waist = 0.038;
        float k_rib = 0.09;
        float k_sh = 0.18;
        float z_croup = 0.038;
        float z_tuck = -0.010;
        float z_sh = 0.070;
        if (anat_style == 1) {
            k_hip = 0.10; k_waist = 0.16; k_rib = 0.07; k_sh = 0.14;
            z_croup = 0.026; z_tuck = 0.018; z_sh = 0.044;
        } else if (anat_style == 2) {
            k_hip = 0.08; k_waist = 0.19; k_rib = 0.08; k_sh = 0.19;
            z_croup = 0.020; z_tuck = 0.024; z_sh = 0.066;
        } else if (anat_style == 3) {
            k_hip = 0.12; k_waist = 0.038; k_rib = 0.08; k_sh = 0.13;
            z_croup = 0.032; z_tuck = 0.004; z_sh = 0.040;
        } else if (anat_style == 4) {
            k_hip = 0.07; k_waist = 0.020; k_rib = 0.07; k_sh = 0.08;
            z_croup = 0.018; z_tuck = 0.002; z_sh = 0.020;
        } else if (anat_style == 5) {
            k_hip = 0.09; k_waist = 0.045; k_rib = 0.09; k_sh = 0.17;
            z_croup = 0.020; z_tuck = 0.005; z_sh = 0.056;
        }
        vec2 bh = herd_bell(h, 0.10, 3.1);
        vec2 bw = herd_bell(h, 0.36, 2.9);
        vec2 br = herd_bell(h, 0.64, 2.5);
        vec2 bs = herd_bell(h, 0.87, 3.6);
        b_hip = bh.x;
        b_waist = bw.x;
        b_rib = br.x;
        b_sh = bs.x;
        rad_mul = 1.0 + k_hip * bh.x - k_waist * bw.x + k_rib * br.x + k_sh * bs.x;
        dr_dh = k_hip * bh.y - k_waist * bw.y + k_rib * br.y + k_sh * bs.y;
        dz_arch += z_croup * bh.x + z_tuck * bw.x + z_sh * bs.x;
    }

    vec2 delta = pa - ba * h + vec2(0.0, 0.62 * dz_arch);
    float dist_ax = length(delta);
    float rad_base = mix(r0, r1, h);
    float rad = rad_base * rad_mul;
    if (anat_style != 0) {
        float v_down = clamp(delta.y / max(rad_base, 0.04), -1.0, 1.0);
        float v_belly = max(v_down, 0.0);
        float v_back = max(-v_down, 0.0);
        float waist_ventral = -0.11;
        if (anat_style >= 3 && anat_style <= 5) {
            waist_ventral = -0.025;
        } else if (anat_style == 6) {
            waist_ventral = 0.032;
        }
        float vert_asym = (0.10 * (b_rib * 0.75 + b_sh * 0.55) + waist_ventral * b_waist) * v_belly
            + 0.07 * (b_sh + 0.60 * b_hip) * v_back;
        rad += rad_base * vert_asym;
    }
    if (pat_mode == 5) {
        rad *= 1.0 + 0.085 * sin(h * 18.5 + (delta.x - delta.y) * 11.0 + indiv * 6.0);
    }
    float d = dist_ax - rad;
    if (d >= aa) {
        return;
    }
    float cov = 1.0 - smoothstep(-aa * 0.45, aa, d);
    vec2 lat = delta / max(rad, 1e-3);
    float r2_lat = min(dot(lat, lat), 0.96);
    float nz = sqrt(max(1.0 - r2_lat, 0.04));
    float z_cam = mix(a3.z, b3.z, h) + 0.784 * dz_arch + 0.32 * rad * nz + z_bias;

    vec3 alb = mix(col0, col1, h);
    if (pat_mode == 1) {
        float freq = 23.0 + 6.0 * indiv;
        float wave = sin(h * freq + nz * 1.45 + indiv * 6.2831853);
        float st = smoothstep(-0.16, 0.16, wave);
        alb = mix(col1, col0, st);
    } else if (pat_mode == 2) {
        float m = 0.96 + 0.065 * sin(h * 19.0 + sin(lat.y * 6.0) * 1.3 + indiv * 5.0) * cos(lat.y * 8.5 + h * 4.5);
        alb *= m;
    } else if (pat_mode == 3) {
        float rump_flash = 1.0 - smoothstep(0.08, 0.22, h);
        float flank_band = smoothstep(0.24, 0.58, lat.y + (1.0 - nz) * 0.35);
        alb = mix(col0, col1, max(rump_flash, flank_band * 0.92));
    } else if (pat_mode == 4) {
        float br = 0.85 + 0.15 * sin(h * 28.0 + nz * 1.2 + indiv * 4.0);
        alb *= br;
    } else if (pat_mode == 5) {
        float puff = 0.95 + 0.07 * sin(h * 19.0 + lat.x * 9.0);
        alb *= puff;
    } else if (pat_mode == 6) {
        float r_avg = 0.5 * (r0 + r1);
        float cell_sz = 0.072 + 0.22 * r_avg;
        float body_cells = (r_avg > 0.13) ? 4.45 : 7.80;
        float ba_len = sqrt(ba_len2);
        vec2 stable_ba = (ba_len > 0.05) ? (ba / ba_len) : normalize(ba + f2 * 0.06);
        vec2 perp_dir = vec2(-stable_ba.y, stable_ba.x);

        float ax_over = (ba_len > 1e-3) ? dot(pa - ba * h, stable_ba) : 0.0;
        float cap_sin = clamp(ax_over / max(rad, 1e-3), -0.94, 0.94);
        float u_cap_cells = (rad / cell_sz) * asin(cap_sin);
        float lat_perp = clamp(dot(lat, perp_dir), -0.94, 0.94);

        float u_hex = h * body_cells + u_cap_cells + indiv * 5.3;
        float v_hex = asin(lat_perp) * 1.96 + indiv * 2.9;
        float u_raw = u_hex;
        u_hex += 0.13 * sin(v_hex * 1.8 + indiv * 6.2831853);
        v_hex += 0.13 * cos(u_raw * 1.6 - indiv * 4.1);

        vec2 s_hex = vec2(1.0, 1.7320508);
        vec2 p_hex = vec2(u_hex, v_hex);
        vec2 id_a = floor(p_hex / s_hex);
        vec2 gv_a = p_hex - (id_a + 0.5) * s_hex;
        vec2 p_b = p_hex - 0.5 * s_hex;
        vec2 id_b = floor(p_b / s_hex);
        vec2 gv_b = p_b - (id_b + 0.5) * s_hex;

        bool pick_a = dot(gv_a, gv_a) < dot(gv_b, gv_b);
        vec2 gv = pick_a ? gv_a : gv_b;
        vec2 cid = pick_a ? id_a : (id_b + 0.5);

        float cell_jit = sin(cid.x * 12.7 + cid.y * 7.3 + indiv * 6.2831853);
        float r_in = 0.250 + 0.026 * cell_jit;
        float r_round = 0.118;
        vec3 k_hex = vec3(-0.8660254, 0.5, 0.57735026);
        vec2 ph = abs(gv.yx);
        ph -= 2.0 * min(dot(k_hex.xy, ph), 0.0) * k_hex.xy;
        ph -= vec2(clamp(ph.x, -k_hex.z * r_in, k_hex.z * r_in), r_in);
        float d_hex = length(ph) * ((ph.y < 0.0) ? -1.0 : 1.0) - r_round;

        float hex_fw = clamp(aa * max(body_cells / max(ba_len, 0.14), 3.2) * 0.52, 0.042, 0.24);
        float spot = 1.0 - smoothstep(-hex_fw, hex_fw * 0.85, d_hex);
        float patch_shade = 0.90 + 0.14 * cell_jit;
        vec3 patch_col = clamp(col1 * patch_shade, vec3(0.04, 0.03, 0.02), vec3(1.0));
        alb = mix(col0, patch_col, spot);
    } else if (pat_mode == 7) {
        float k_ring = sin(h * 25.0 + lat.y * 5.5 + indiv * 6.2831853);
        float k_strk = cos(lat.y * 11.0 - h * 9.0 + indiv * 3.7);
        float k_mot = 0.84 + 0.14 * k_ring * k_strk + 0.08 * sin(h * 13.0 - indiv * 5.1);
        alb = clamp(alb * vec3(k_mot, k_mot * 0.98, k_mot * 0.94), vec3(0.04, 0.04, 0.03), vec3(1.0));
    } else if (pat_mode == 8) {
        alb = mix(col0, col1, smoothstep(0.56, 0.65, h));
    }

    vec2 n_lat = lat;
    if (anat_style != 0) {
        vec2 ba_dir = ba * inversesqrt(ba_len2);
        n_lat -= ba_dir * clamp(dr_dh * 0.10, -0.13, 0.13);
    }
    float ndl = clamp(-0.36 * n_lat.x - 0.48 * n_lat.y + 0.80 * nz, 0.0, 1.0);
    float ndl2 = ndl * ndl;
    float spec = (ndl2 * ndl2) * sheen;
    float shade = 0.54 + 0.48 * ndl;
    float rim = (1.0 - nz) * clamp(-n_lat.y * 0.5 + 0.5, 0.0, 1.0) * 0.08;
    vec3 lit = clamp(alb * shade + vec3(spec, spec, spec * 0.92) + vec3(rim), 0.0, 1.0);
    herd_composite_depth(premul, acc_a, acc_z, lit, cov, z_cam);
}

void herd_add_curved_capsule(
    inout vec3 premul,
    inout float acc_a,
    inout float acc_z,
    vec2 q,
    vec2 f2,
    vec2 r2,
    float roll,
    float bounce_z,
    float aa,
    float indiv,
    vec3 p0,
    float r0,
    vec3 p1,
    float r1,
    float arch_w,
    int anat_style,
    vec3 col0,
    vec3 col1,
    int pat_mode,
    float sheen
) {
    herd_add_curved_capsule_ext(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
        p0, r0, p1, r1, arch_w, anat_style, col0, col1, pat_mode, sheen, 0.0);
}

void herd_add_capsule(
    inout vec3 premul,
    inout float acc_a,
    inout float acc_z,
    vec2 q,
    vec2 f2,
    vec2 r2,
    float roll,
    float bounce_z,
    float aa,
    float indiv,
    vec3 p0,
    float r0,
    vec3 p1,
    float r1,
    vec3 col0,
    vec3 col1,
    int pat_mode,
    float sheen
) {
    herd_add_curved_capsule_ext(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
        p0, r0, p1, r1, 0.0, 0, col0, col1, pat_mode, sheen, 0.0);
}

void herd_add_marking_capsule(
    inout vec3 premul,
    inout float acc_a,
    inout float acc_z,
    vec2 q,
    vec2 f2,
    vec2 r2,
    float roll,
    float bounce_z,
    float aa,
    float indiv,
    vec3 p0,
    float r0,
    vec3 p1,
    float r1,
    vec3 col0,
    vec3 col1,
    float sheen
) {
    herd_add_curved_capsule_ext(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
        p0, r0, p1, r1, 0.0, 0, col0, col1, 0, sheen, 0.075);
}

void herd_add_tri_plate(
    inout vec3 premul,
    inout float acc_a,
    inout float acc_z,
    vec2 q,
    vec2 f2,
    vec2 r2,
    float roll,
    float bounce_z,
    float aa,
    float indiv,
    vec3 p0,
    vec3 p1,
    vec3 p2,
    float round_r,
    vec3 col_inner,
    vec3 col_rim,
    bool scallop
) {
    vec3 a3 = herd_proj_3d(p0, f2, r2, roll, bounce_z);
    vec3 b3 = herd_proj_3d(p1, f2, r2, roll, bounce_z);
    vec3 c3 = herd_proj_3d(p2, f2, r2, roll, bounce_z);
    vec2 rel = q - a3.xy;
    float fu = dot(rel, f2);
    float fv = dot(rel, r2);
    float epoc_phase = fv * 29.0 + fu * 9.0 + indiv * 5.0;
    float r_eff = round_r + (scallop ? (0.017 * sin(epoc_phase)) : 0.0);
    float d = mon_sd_tri(q, a3.xy, b3.xy, c3.xy) - r_eff;
    if (d >= aa) {
        return;
    }
    float cov = 1.0 - smoothstep(-aa * 0.45, aa, d);
    float z_mean = (a3.z + b3.z + c3.z) * (1.0 / 3.0) + 0.02;
    float rim_t = smoothstep(-0.075, 0.0, d);
    vec3 col;
    if (scallop) {
        float m1 = sin(fv * 15.0 + fu * 11.0 + indiv * 6.2831853) * cos(fv * 9.5 - fu * 14.0);
        float m2 = sin(fv * 31.0 - fu * 22.0 + indiv * 3.7);
        float shield_var = clamp(0.88 + 0.13 * m1 + 0.06 * m2, 0.70, 1.12);
        float warm_spot = smoothstep(0.25, 0.78, m1 * 0.7 + 0.35 * cos(abs(fv) * 11.0 - 1.2));
        vec3 inner_mot = mix(col_inner * shield_var, col_rim * vec3(0.90, 0.88, 0.85), vec3(0.24, 0.22, 0.20) * warm_spot);
        float epoc_node = 0.5 + 0.5 * sin(epoc_phase);
        float blotch = 0.5 + 0.5 * sin(fv * 13.5 - fu * 17.0 + indiv * 4.3) * cos(fv * 21.0 + indiv * 2.1);
        float rim_bone_w = clamp((0.18 + 0.52 * epoc_node) * (0.42 + 0.58 * blotch), 0.08, 0.78);
        vec3 dark_groove = col_inner * vec3(0.68, 0.66, 0.64);
        vec3 rim_mot = mix(dark_groove, col_rim, rim_bone_w);
        col = mix(inner_mot, rim_mot, rim_t * 0.78);
    } else {
        col = mix(col_inner, col_rim, rim_t * 0.65);
    }
    float tilt_light = clamp(0.76 + 0.24 * clamp((p1.z + p2.z) * 0.5 - p0.z, -0.5, 0.8), 0.55, 1.08);
    herd_composite_depth(premul, acc_a, acc_z, clamp(col * tilt_light, 0.0, 1.0), cov, z_mean);
}

void herd_eval_articulated_limb(
    inout vec3 premul,
    inout float acc_a,
    inout float acc_z,
    vec2 q,
    vec2 f2,
    vec2 r2,
    float roll,
    float bounce_z,
    float aa,
    vec3 p_root,
    vec3 p_knee,
    vec3 p_ankle,
    vec3 p_foot,
    float r_top,
    float r_hoof,
    vec3 leg_col,
    vec3 hoof_col
) {
    vec3 a0 = herd_proj_3d(p_root, f2, r2, roll, bounce_z);
    vec3 a1 = herd_proj_3d(p_knee, f2, r2, roll, bounce_z);
    vec3 a2 = herd_proj_3d(p_ankle, f2, r2, roll, bounce_z);
    vec3 a3 = herd_proj_3d(p_foot, f2, r2, roll, bounce_z);

    float r_knee = mix(r_top, r_hoof, 0.44);
    float r_ankle = mix(r_top, r_hoof, 0.78);

    vec2 pa0 = q - a0.xy;
    vec2 ba0 = a1.xy - a0.xy;
    float h0 = clamp(dot(pa0, ba0) / max(dot(ba0, ba0), 1e-6), 0.0, 1.0);
    vec2 del0 = pa0 - ba0 * h0;
    float rad0 = mix(r_top, r_knee, h0);
    float d0 = length(del0) - rad0;

    vec2 pa1 = q - a1.xy;
    vec2 ba1 = a2.xy - a1.xy;
    float h1 = clamp(dot(pa1, ba1) / max(dot(ba1, ba1), 1e-6), 0.0, 1.0);
    vec2 del1 = pa1 - ba1 * h1;
    float rad1 = mix(r_knee, r_ankle, h1);
    float d1 = length(del1) - rad1;

    vec2 pa2 = q - a2.xy;
    vec2 ba2 = a3.xy - a2.xy;
    float h2 = clamp(dot(pa2, ba2) / max(dot(ba2, ba2), 1e-6), 0.0, 1.0);
    vec2 del2 = pa2 - ba2 * h2;
    float rad2 = mix(r_ankle, r_hoof, h2);
    float d2 = length(del2) - rad2;

    float d_leg = sw_smin(sw_smin(d0, d1, 0.010), d2, 0.008);
    if (d_leg >= aa) {
        return;
    }

    vec2 delta;
    float rad;
    float z_axis;
    float seg_t;
    if (d0 <= d1 && d0 <= d2) {
        delta = del0;
        rad = rad0;
        z_axis = mix(a0.z, a1.z, h0);
        seg_t = h0 * 0.42;
    } else if (d1 <= d2) {
        delta = del1;
        rad = rad1;
        z_axis = mix(a1.z, a2.z, h1);
        seg_t = 0.42 + h1 * 0.36;
    } else {
        delta = del2;
        rad = rad2;
        z_axis = mix(a2.z, a3.z, h2);
        seg_t = 0.78 + h2 * 0.22;
    }

    float cov = 1.0 - smoothstep(-aa * 0.45, aa, d_leg);
    vec2 lat = delta / max(rad, 1e-3);
    float nz = sqrt(max(1.0 - min(dot(lat, lat), 0.96), 0.04));
    float z_cam = z_axis + 0.30 * rad * nz;

    float hoof_mix = smoothstep(0.72, 0.92, seg_t);
    vec3 alb = mix(leg_col, hoof_col, hoof_mix);
    float ndl = clamp(-0.36 * lat.x - 0.48 * lat.y + 0.80 * nz, 0.0, 1.0);
    float shade = 0.52 + 0.48 * ndl;
    herd_composite_depth(premul, acc_a, acc_z, clamp(alb * shade, 0.0, 1.0), cov, z_cam);
}

void herd_add_quadruped_legs(
    inout vec3 premul,
    inout float acc_a,
    inout float acc_z,
    vec2 q,
    vec2 f2,
    vec2 r2,
    float roll,
    float bounce_z,
    float aa,
    float u_hip,
    float u_sh,
    float v_w,
    float w_hip,
    float w_sh,
    float stride_amp,
    float lift_amp,
    float r_top,
    float r_hoof,
    float sp,
    float cp,
    int gait_style,
    vec3 leg_col,
    vec3 hoof_col
) {
    vec3 mid3 = herd_proj_3d(vec3((u_hip + u_sh) * 0.5, 0.0, (w_hip + w_sh) * 0.35), f2, r2, roll, bounce_z);
    float reach = abs(u_sh - u_hip) * 0.5 + stride_amp * 1.35 + v_w + max(w_sh, w_hip) * 0.65 + r_top + 0.14;
    vec2 dq = q - mid3.xy;
    if (dot(dq, dq) > reach * reach) {
        return;
    }

    vec2 cs0 = vec2(1.0, 0.0);
    vec2 cs1 = vec2(-1.0, 0.0);
    vec2 cs2 = vec2(-1.0, 0.0);
    vec2 cs3 = vec2(1.0, 0.0);
    if (gait_style == 1) {
        cs2 = vec2(0.9759, 0.2182);
        cs3 = vec2(-0.9759, -0.2182);
    } else if (gait_style == 2) {
        cs1 = vec2(0.8139, 0.5810);
        cs2 = vec2(-0.9888, -0.1494);
        cs3 = vec2(-0.6822, -0.7311);
    } else if (gait_style == 3) {
        cs2 = vec2(0.0, 1.0);
        cs3 = vec2(0.0, -1.0);
    }

    vec2 cs_arr[4] = vec2[4](cs0, cs1, cs2, cs3);
    float u_roots[4] = float[4](u_hip, u_hip, u_sh, u_sh);
    float v_sides[4] = float[4](-v_w, v_w, -v_w, v_w);
    float w_roots[4] = float[4](w_hip, w_hip, w_sh, w_sh);

    for (int i = 0; i < 4; ++i) {
        float co = cs_arr[i].x;
        float so = cs_arr[i].y;
        float s_i = sp * co + cp * so;
        float c_i = cp * co - sp * so;
        float lift_k = max(c_i, 0.0);
        float push_k = max(-s_i, 0.0);

        float u_r = u_roots[i];
        float v_s = v_sides[i];
        float w_r = w_roots[i];

        float u_foot = u_r + s_i * stride_amp - 0.12 * stride_amp * lift_k;
        float w_foot = lift_amp * lift_k * (0.70 + 0.30 * push_k);
        vec3 p_root = vec3(u_r, v_s, w_r);
        vec3 p_foot = vec3(u_foot, v_s * 0.93, w_foot);
        vec3 p_knee;
        vec3 p_ankle;

        if (i < 2) {
            float uk = mix(u_r, u_foot, 0.36) + stride_amp * (0.15 + 0.18 * lift_k);
            float wk = mix(w_r, w_foot, 0.44) + lift_amp * 0.24 * lift_k;
            float ua = mix(u_r, u_foot, 0.70) - stride_amp * (0.20 + 0.24 * lift_k);
            float wa = mix(w_r, w_foot, 0.74) + lift_amp * 0.30 * lift_k;
            p_knee = vec3(uk, v_s * 0.98, wk);
            p_ankle = vec3(ua, v_s * 0.95, wa);
        } else {
            float uk = mix(u_r, u_foot, 0.44) + stride_amp * (0.13 + 0.38 * lift_k);
            float wk = mix(w_r, w_foot, 0.46) + lift_amp * 0.40 * lift_k;
            float ua = mix(u_r, u_foot, 0.76) - stride_amp * (0.26 * lift_k - 0.05 * (1.0 - lift_k));
            float wa = mix(w_r, w_foot, 0.77) + lift_amp * 0.22 * lift_k;
            p_knee = vec3(uk, v_s * 0.97, wk);
            p_ankle = vec3(ua, v_s * 0.94, wa);
        }

        herd_eval_articulated_limb(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa,
            p_root, p_knee, p_ankle, p_foot, r_top, r_hoof, leg_col, hoof_col);
    }
}

vec4 herd_eval_critter_quad(vec2 px, SdfInstance inst) {
    float base_alpha = clamp(inst.fill_color_start.w, 0.0, 1.0);
    if (base_alpha <= 0.003) {
        return vec4(0.0);
    }
    vec2 center = inst.corner_radii.xy;
    float s = max(inst.border_color.x, 6.0);
    vec2 q = (px - center) / s;
    if (dot(q, q) > 2.15 * 2.15) {
        return vec4(0.0);
    }

    vec2 f2 = inst.corner_radii.zw;
    vec2 r2 = vec2(-f2.y, f2.x);
    float phase = inst.border_color.y;
    float lean = clamp(inst.border_color.z, -0.9, 0.9);
    float indiv = clamp(inst.border_color.w, 0.0, 1.0);
    float bounce_z = inst.shadow_color.y;
    int animal = int(floor(inst.fill_color_end.w + 0.5));

    vec3 pri = inst.fill_color_start.rgb;
    vec3 acc_c = inst.fill_color_end.rgb;
    vec3 dark_pri = pri * 0.68;
    vec3 hoof_dark = vec3(0.13, 0.12, 0.12);

    // Precompute gait trig once per fragment
    float sp = sin(phase);
    float cp = cos(phase);
    float sp2 = 2.0 * sp * cp;
    float cp2 = cp * cp - sp * sp;

    bool is_bear = (animal >= 12 && animal <= 19);
    float roll = lean * 0.22 + (is_bear ? (0.12 * sp) : 0.0);
    float aa = clamp(1.25 / (s * max(pc.pixel_scale, 1.0)), 0.015, 0.12);

    vec3 premul = vec3(0.0);
    float acc_a = 0.0;
    float acc_z = -20.0;

    // Ground contact shadow on z = 0 (softens as hopping kangaroos leap into the air)
    vec2 sh_q = q - vec2(0.06, 0.05);
    float sh_u = dot(sh_q, f2) / 0.56;
    float sh_v = dot(sh_q, r2) / (is_bear ? 0.36 : 0.30);
    float sh_r2 = sh_u * sh_u + sh_v * sh_v;
    if (sh_r2 < 1.32) {
        float hop_atten = clamp(1.0 - bounce_z * 1.6, 0.42, 1.0);
        float sh_cov = (1.0 - smoothstep(0.45, 1.12, sqrt(sh_r2))) * 0.28 * hop_atten;
        herd_composite_depth(premul, acc_a, acc_z, vec3(0.04, 0.04, 0.05), sh_cov, -8.0);
    }

    float neck_lat = lean * 0.18;
    float indiv_tau = indiv * 6.2831853;
    float tail_sway = (sp * cos(indiv_tau) + cp * sin(indiv_tau)) * 0.11;
    // 60% female (sex_u < 0.60), 40% male (sex_u >= 0.60) for horn dimorphism
    float sex_u = fract(indiv * 7.31 + 0.17);
    bool is_male = (sex_u >= 0.60);

    if (animal == 0) {
        // 0: TRICERATOPS (30% shorter legs, thicker waist, mottled crest & horns)
        float p_rear = -0.022 * sp2;
        float p_front = 0.022 * sp2;
        float bob = 0.032 * cp2;
        herd_add_quadruped_legs(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa,
            -0.30, 0.22, 0.20, 0.24 + p_rear, 0.24 + p_front, 0.18, 0.085, 0.105, 0.076, sp, cp, 0, dark_pri, dark_pri);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.34, 0.0, 0.28 + p_rear), 0.168, vec3(-0.96, tail_sway * 1.4, 0.12), 0.032, pri, dark_pri, 2, 0.10);
        herd_add_curved_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.33, 0.0, 0.31 + p_rear), 0.256, vec3(0.25, neck_lat * 0.3, 0.29 + p_front), 0.240,
            0.068 + 0.014 * cp2, 3, pri, pri, 2, 0.12);
        vec3 fr_col = mix(pri, acc_c, vec3(0.24, 0.22, 0.18));
        herd_add_tri_plate(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.44, neck_lat * 0.8, 0.32 + bob * 0.7),
            vec3(0.22, neck_lat * 0.5 - 0.33, 0.65 + bob * 0.5),
            vec3(0.22, neck_lat * 0.5 + 0.33, 0.65 + bob * 0.5),
            0.065, fr_col, acc_c, true);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.32, neck_lat * 0.7, 0.33 + bob * 0.6), 0.185, vec3(0.72, neck_lat * 1.25, 0.18 + bob), 0.082, pri, dark_pri, 2, 0.14);
        vec3 horn_base = mix(dark_pri, acc_c, vec3(0.36, 0.36, 0.34));
        float horn_len = 0.38 + 0.10 * indiv;
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.38, neck_lat * 0.8 - 0.13, 0.46 + bob * 0.7), 0.036, vec3(0.38 + horn_len, neck_lat * 1.3 - 0.15, 0.57 + bob), 0.012, horn_base, acc_c, 7, 0.14);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.38, neck_lat * 0.8 + 0.13, 0.46 + bob * 0.7), 0.036, vec3(0.38 + horn_len, neck_lat * 1.3 + 0.15, 0.57 + bob), 0.012, horn_base, acc_c, 7, 0.14);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.64, neck_lat * 1.15, 0.24 + bob), 0.030, vec3(0.73, neck_lat * 1.28, 0.39 + bob), 0.012, horn_base, acc_c, 7, 0.14);
    } else if (animal == 1) {
        // 1: CAMELS (30% shorter pacing legs, anatomical torso + hump)
        float p_rear = -0.028 * sp2;
        float p_front = 0.028 * sp2;
        float bob = 0.046 * cp2;
        herd_add_quadruped_legs(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa,
            -0.28, 0.25, 0.15, 0.34 + p_rear, 0.34 + p_front, 0.23, 0.105, 0.068, 0.048, sp, cp, 1, dark_pri, dark_pri);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.36, 0.0, 0.38 + p_rear), 0.042, vec3(-0.56, tail_sway, 0.18), 0.030, dark_pri, acc_c, 0, 0.05);
        herd_add_curved_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.31, 0.0, 0.39 + p_rear), 0.182, vec3(0.25, neck_lat * 0.25, 0.41 + p_front), 0.196,
            0.056 + 0.015 * cp2, 1, pri, pri, 0, 0.08);
        float hump_h = 0.64 + 0.08 * indiv;
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.10, 0.0, 0.51 + p_rear * 0.4), 0.175, vec3(0.05, 0.0, hump_h + p_front * 0.4), 0.158, pri, acc_c, 0, 0.08);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.24, neck_lat * 0.3, 0.38 + p_front), 0.105, vec3(0.47, neck_lat * 0.75, 0.30 + bob * 0.5), 0.085, pri, pri, 0, 0.06);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.47, neck_lat * 0.75, 0.30 + bob * 0.5), 0.085, vec3(0.62, neck_lat * 1.1, 0.78 + bob), 0.075, pri, pri, 0, 0.06);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.60, neck_lat * 1.1, 0.79 + bob), 0.082, vec3(0.83, neck_lat * 1.35, 0.76 + bob * 1.15), 0.052, pri, dark_pri, 0, 0.08);
    } else if (animal == 2) {
        // 2: BRUMBIES (30% shorter legs, athletic equine anatomy)
        float p_front = 0.046 * sp;
        float p_rear = -0.042 * (sp * 0.28 + cp * 0.96);
        float nod = cp * 0.068;
        herd_add_quadruped_legs(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa,
            -0.30, 0.25, 0.15, 0.31 + p_rear, 0.315 + p_front, 0.26, 0.125, 0.068, 0.042, sp, cp, 2, dark_pri, hoof_dark);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.38, 0.0, 0.365 + p_rear), 0.055, vec3(-0.96, tail_sway * 1.6, 0.265 + 0.05 * sp), 0.028, acc_c, acc_c, 0, 0.16);
        herd_add_curved_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.33, 0.0, 0.365 + p_rear), 0.186, vec3(0.26, neck_lat * 0.25, 0.385 + p_front), 0.194,
            -0.032 + 0.030 * cp, 1, pri, pri, 0, 0.18);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.22, neck_lat * 0.3, 0.405 + p_front), 0.125, vec3(0.54, neck_lat * 0.95, 0.705 + nod), 0.082, pri, pri, 0, 0.16);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.18, neck_lat * 0.25 - 0.03, 0.465 + p_front), 0.052, vec3(0.50, neck_lat * 0.85 - 0.05, 0.745 + nod), 0.044, acc_c, acc_c, 0, 0.14);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.53, neck_lat * 0.95, 0.715 + nod), 0.085, vec3(0.79, neck_lat * 1.25, 0.575 + nod * 1.25), 0.046, pri, dark_pri, 0, 0.16);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.52, neck_lat * 0.95 - 0.06, 0.765 + nod), 0.024, vec3(0.54, neck_lat * 0.95 - 0.08, 0.855 + nod), 0.010, pri, dark_pri, 0, 0.10);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.52, neck_lat * 0.95 + 0.06, 0.765 + nod), 0.024, vec3(0.54, neck_lat * 0.95 + 0.08, 0.855 + nod), 0.010, pri, dark_pri, 0, 0.10);
    } else if (animal == 3) {
        // 3: OSTRICHES (30% shorter bipedal legs)
        vec3 skin = vec3(0.80, 0.64, 0.56);
        vec3 skin_dark = vec3(0.62, 0.48, 0.42);
        for (int li = 0; li < 2; ++li) {
            float sgn = (li == 0) ? -1.0 : 1.0;
            float s_l = (li == 0) ? sp : -sp;
            float c_l = (li == 0) ? cp : -cp;
            float lift_k = max(c_l, 0.0);
            float swing = s_l * 0.31;
            float w_foot = lift_k * 0.155;
            vec3 p_hip = vec3(-0.02, sgn * 0.12, 0.335);
            vec3 p_knee = vec3(0.08 + swing * 0.32, sgn * 0.13, 0.23 + w_foot * 0.35);
            vec3 p_ankle = vec3(-0.05 + swing * 0.62 - 0.07 * lift_k, sgn * 0.125, 0.11 + w_foot * 0.72);
            vec3 p_foot = vec3(swing + 0.04 * (1.0 - lift_k), sgn * 0.12, w_foot);
            herd_eval_articulated_limb(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa,
                p_hip, p_knee, p_ankle, p_foot, 0.058, 0.028, skin, skin_dark);
        }
        float p_rear = -0.020 * sp2;
        float p_front = 0.020 * sp2;
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.24, 0.0, 0.415 + p_rear), 0.13, vec3(-0.44, tail_sway * 0.6, 0.475 + p_rear), 0.075, acc_c, acc_c, 0, 0.06);
        herd_add_curved_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.18, 0.0, 0.385 + p_rear), 0.205, vec3(0.16, neck_lat * 0.2, 0.405 + p_front), 0.188,
            0.055, 4, pri, pri, 0, 0.08);
        float wing_flare = 0.20 + 0.05 * abs(lean);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.16, -wing_flare, 0.405 + p_rear * 0.5), 0.055, vec3(0.08, -wing_flare * 0.85, 0.415 + p_front * 0.5), 0.042, acc_c, pri, 0, 0.06);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.16, wing_flare, 0.405 + p_rear * 0.5), 0.055, vec3(0.08, wing_flare * 0.85, 0.415 + p_front * 0.5), 0.042, acc_c, pri, 0, 0.06);
        float bob_u = sp2 * 0.045;
        float bob_z = cp2 * 0.052;
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.18, neck_lat * 0.3, 0.415 + p_front), 0.052, vec3(0.36 + bob_u, neck_lat * 1.0, 0.935 + bob_z), 0.038, skin, skin, 0, 0.06);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.35 + bob_u, neck_lat * 1.0, 0.945 + bob_z), 0.052, vec3(0.52 + bob_u, neck_lat * 1.2, 0.925 + bob_z * 1.15), 0.028, skin, vec3(0.74, 0.58, 0.44), 0, 0.08);
    } else if (animal == 4) {
        // 4: PRONGHORN ANTELOPE (30% shorter legs; 40% males have tall pronged horns, 60% females have small prongless horns)
        float p_front = 0.052 * sp;
        float p_rear = -0.048 * (sp * 0.22 + cp * 0.97);
        float bob = cp * 0.058;
        herd_add_quadruped_legs(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa,
            -0.28, 0.24, 0.14, 0.32 + p_rear, 0.32 + p_front, 0.28, 0.13, 0.056, 0.034, sp, cp, 2, pri, hoof_dark);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.38, 0.0, 0.38 + p_rear), 0.130, vec3(-0.30, 0.0, 0.38 + p_rear), 0.155, acc_c, acc_c, 0, 0.08);
        herd_add_curved_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.31, 0.0, 0.36 + p_rear), 0.170, vec3(0.25, neck_lat * 0.25, 0.37 + p_front), 0.176,
            -0.016 + 0.046 * cp, 1, pri, acc_c, 3, 0.12);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.22, neck_lat * 0.3, 0.39 + p_front), 0.095, vec3(0.48, neck_lat * 0.95, 0.74 + bob), 0.068, pri, acc_c, 3, 0.10);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.47, neck_lat * 0.95, 0.75 + bob), 0.072, vec3(0.70, neck_lat * 1.2, 0.68 + bob * 1.2), 0.038, pri, hoof_dark, 0, 0.10);
        for (int hi = 0; hi < 2; ++hi) {
            float sgn = (hi == 0) ? -1.0 : 1.0;
            if (is_male) {
                float h_top = 0.98 + 0.05 * sex_u + bob;
                herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
                    vec3(0.48, neck_lat * 0.95 + sgn * 0.05, 0.78 + bob), 0.025,
                    vec3(0.49, neck_lat * 0.95 + sgn * 0.105, h_top), 0.012, hoof_dark, hoof_dark, 0, 0.18);
                herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
                    vec3(0.49, neck_lat * 0.95 + sgn * 0.105, h_top), 0.012,
                    vec3(0.45, neck_lat * 0.95 + sgn * 0.08, h_top + 0.03), 0.007, hoof_dark, hoof_dark, 0, 0.18);
                herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
                    vec3(0.49, neck_lat * 0.95 + sgn * 0.082, 0.87 + bob), 0.015,
                    vec3(0.57, neck_lat * 0.95 + sgn * 0.088, 0.91 + bob), 0.007, hoof_dark, hoof_dark, 0, 0.18);
            } else {
                float h_top = 0.855 + 0.02 * sex_u + bob;
                herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
                    vec3(0.48, neck_lat * 0.95 + sgn * 0.048, 0.78 + bob), 0.014,
                    vec3(0.49, neck_lat * 0.95 + sgn * 0.072, h_top), 0.007, hoof_dark, hoof_dark, 0, 0.14);
            }
        }
    } else if (animal == 5) {
        // 5: ZEBRAS (30% shorter legs)
        float p_front = 0.042 * sp;
        float p_rear = -0.038 * (sp * 0.28 + cp * 0.96);
        float nod = cp * 0.062;
        herd_add_quadruped_legs(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa,
            -0.29, 0.24, 0.15, 0.30 + p_rear, 0.31 + p_front, 0.245, 0.12, 0.066, 0.042, sp, cp, 2, pri, acc_c);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.36, 0.0, 0.36 + p_rear), 0.044, vec3(-0.72, tail_sway * 1.3, 0.20), 0.032, pri, acc_c, 0, 0.08);
        herd_add_curved_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.32, 0.0, 0.36 + p_rear), 0.188, vec3(0.25, neck_lat * 0.25, 0.37 + p_front), 0.194,
            -0.028 + 0.028 * cp, 1, pri, acc_c, 1, 0.12);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.21, neck_lat * 0.3, 0.39 + p_front), 0.12, vec3(0.51, neck_lat * 0.95, 0.69 + nod), 0.082, pri, acc_c, 1, 0.12);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.19, neck_lat * 0.3, 0.49 + p_front), 0.038, vec3(0.49, neck_lat * 0.92, 0.77 + nod), 0.034, acc_c, acc_c, 0, 0.08);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.50, neck_lat * 0.95, 0.70 + nod), 0.084, vec3(0.75, neck_lat * 1.2, 0.58 + nod * 1.2), 0.048, pri, acc_c, 0, 0.12);
    } else if (animal == 6) {
        // 6: BUFFALO (30% shorter legs, thicker waist, horns further forward + 40% bull / 60% cow dimorphism)
        float p_front = 0.040 * sp;
        float p_rear = -0.038 * (sp * 0.30 + cp * 0.95);
        float bob = cp * 0.056;
        vec3 wool_dark = clamp(pri * vec3(0.64, 0.58, 0.54), vec3(0.06, 0.05, 0.04), vec3(0.46, 0.38, 0.35));
        vec3 wool_crown = clamp(pri * vec3(0.80, 0.70, 0.62) + vec3(0.04, 0.03, 0.02), vec3(0.10, 0.08, 0.06), vec3(0.56, 0.46, 0.40));
        herd_add_quadruped_legs(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa,
            -0.32, 0.22, 0.19, 0.26 + p_rear, 0.30 + p_front, 0.215, 0.10, 0.094, 0.060, sp, cp, 2, wool_dark, hoof_dark);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.40, 0.0, 0.33 + p_rear), 0.045, vec3(-0.68, tail_sway, 0.17), 0.032, dark_pri, hoof_dark, 0, 0.06);
        herd_add_curved_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.34, 0.0, 0.32 + p_rear), 0.214, vec3(0.06, neck_lat * 0.1, 0.42 + p_front * 0.6), 0.250,
            0.052 + 0.020 * cp, 5, pri, pri, 0, 0.10);
        herd_add_curved_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.05, 0.0, 0.41 + p_front * 0.5), 0.260, vec3(0.21, neck_lat * 0.28, 0.47 + p_front), 0.278,
            0.045, 0, wool_dark, wool_dark, 5, 0.06);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.29, neck_lat * 0.52, 0.45 + bob * 0.7), 0.305, vec3(0.74, neck_lat * 1.14, 0.32 + bob), 0.215, wool_dark, wool_dark, 5, 0.06);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.34, neck_lat * 0.68, 0.56 + bob * 0.8), 0.245, vec3(0.58, neck_lat * 0.98, 0.51 + bob), 0.210, wool_crown, wool_dark, 5, 0.07);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.45, neck_lat * 0.86, 0.23 + bob), 0.135, vec3(0.66, neck_lat * 1.10, 0.11 + bob), 0.10, wool_dark, wool_dark, 5, 0.04);
        float h_span = is_male ? (0.29 + 0.03 * sex_u) : (0.225 + 0.02 * sex_u);
        float r_base = is_male ? 0.048 : 0.030;
        float r_mid = is_male ? 0.031 : 0.019;
        float r_tip = is_male ? 0.015 : 0.010;
        float tip_z = (is_male ? 0.62 : 0.54) + bob;
        for (int hi = 0; hi < 2; ++hi) {
            float sgn = (hi == 0) ? -1.0 : 1.0;
            herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
                vec3(0.55, neck_lat * 0.95 + sgn * 0.16, 0.45 + bob * 0.9), r_base,
                vec3(0.56, neck_lat * 0.95 + sgn * h_span, 0.49 + bob * 0.95), r_mid, acc_c, acc_c, 0, 0.22);
            herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
                vec3(0.56, neck_lat * 0.95 + sgn * h_span, 0.49 + bob * 0.95), r_mid * 0.94,
                vec3(0.65, neck_lat * 1.05 + sgn * (h_span * 0.86), tip_z), r_tip, acc_c, hoof_dark, 0, 0.24);
        }
    } else if (animal == 7) {
        // 7: CARIBOU (30% shorter legs, 40% bull / 60% cow antlers)
        float p_rear = -0.028 * sp2;
        float p_front = 0.028 * sp2;
        float bob = 0.044 * cp2;
        herd_add_quadruped_legs(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa,
            -0.30, 0.24, 0.15, 0.32 + p_rear, 0.32 + p_front, 0.245, 0.125, 0.062, 0.040, sp, cp, 0, dark_pri, hoof_dark);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.38, 0.0, 0.38 + p_rear), 0.105, vec3(-0.31, 0.0, 0.37 + p_rear), 0.145, acc_c, pri, 0, 0.06);
        herd_add_curved_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.32, 0.0, 0.36 + p_rear), 0.178, vec3(0.25, neck_lat * 0.25, 0.38 + p_front), 0.188,
            -0.025 + 0.016 * cp2, 1, pri, pri, 0, 0.10);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.20, neck_lat * 0.3, 0.39 + p_front), 0.135, vec3(0.48, neck_lat * 0.9, 0.62 + bob), 0.095, acc_c, acc_c, 0, 0.08);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.47, neck_lat * 0.9, 0.63 + bob), 0.078, vec3(0.73, neck_lat * 1.2, 0.57 + bob * 1.15), 0.044, pri, dark_pri, 0, 0.10);
        float rack = is_male ? (0.98 + 0.22 * sex_u) : (0.54 + 0.16 * sex_u);
        vec3 ant_col = vec3(0.76, 0.71, 0.62);
        vec3 elb_l = vec3(0.36, neck_lat * 0.8 - 0.18 * rack, 0.82 + 0.10 * rack + bob);
        vec3 tip_l = vec3(0.56, neck_lat * 1.0 - 0.20 * rack, 1.00 + 0.14 * rack + bob);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.48, neck_lat * 0.9 - 0.05, 0.68 + bob), 0.022, elb_l, 0.017, ant_col, ant_col, 0, 0.16);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            elb_l, 0.017, tip_l, 0.011, ant_col, ant_col, 0, 0.16);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            elb_l, 0.014, vec3(0.30, neck_lat * 0.75 - 0.24 * rack, 0.98 + 0.10 * rack + bob), 0.009, ant_col, ant_col, 0, 0.16);

        vec3 elb_r = vec3(0.36, neck_lat * 0.8 + 0.18 * rack, 0.82 + 0.10 * rack + bob);
        vec3 tip_r = vec3(0.56, neck_lat * 1.0 + 0.20 * rack, 1.00 + 0.14 * rack + bob);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.48, neck_lat * 0.9 + 0.05, 0.68 + bob), 0.022, elb_r, 0.017, ant_col, ant_col, 0, 0.16);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            elb_r, 0.017, tip_r, 0.011, ant_col, ant_col, 0, 0.16);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            elb_r, 0.014, vec3(0.30, neck_lat * 0.75 + 0.24 * rack, 0.98 + 0.10 * rack + bob), 0.009, ant_col, ant_col, 0, 0.16);
    } else if (animal == 8) {
        // 8: NZ SHEEP (30% shorter legs, thicker plump woolly waist)
        float p_front = 0.038 * sp2;
        float p_rear = -0.035 * (sp2 * 0.20 + cp2 * 0.98);
        float bob = 0.046 * cp2;
        herd_add_quadruped_legs(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa,
            -0.24, 0.20, 0.14, 0.24 + p_rear, 0.24 + p_front, 0.195, 0.10, 0.052, 0.034, sp, cp, 0, acc_c, hoof_dark);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.30, 0.0, 0.32 + p_rear), 0.075, vec3(-0.42, tail_sway * 0.6, 0.25 + p_rear), 0.055, pri, pri, 5, 0.04);
        herd_add_curved_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.25, 0.0, 0.32 + p_rear), 0.266, vec3(0.20, neck_lat * 0.2, 0.33 + p_front), 0.260,
            0.058 + 0.022 * cp2, 4, pri, pri, 5, 0.04);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.24, neck_lat * 0.5, 0.42 + p_front * 0.6), 0.138, vec3(0.36, neck_lat * 0.75, 0.48 + bob), 0.118, pri, pri, 5, 0.04);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.36, neck_lat * 0.8, 0.45 + bob), 0.085, vec3(0.57, neck_lat * 1.1, 0.37 + bob * 1.15), 0.050, acc_c, acc_c, 0, 0.06);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.36, neck_lat * 0.8 - 0.08, 0.46 + bob), 0.030, vec3(0.34, neck_lat * 0.8 - 0.20, 0.44 + bob), 0.018, acc_c, acc_c, 0, 0.04);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.36, neck_lat * 0.8 + 0.08, 0.46 + bob), 0.030, vec3(0.34, neck_lat * 0.8 + 0.20, 0.44 + bob), 0.018, acc_c, acc_c, 0, 0.04);
    } else if (animal == 9) {
        // 9: ELEPHANTS (30% shorter columnar legs, thicker pachyderm waist, thinner neck pinch & distinct rounded head)
        float p_rear = -0.020 * sp2;
        float p_front = 0.020 * sp2;
        float bob = 0.030 * cp2;
        herd_add_quadruped_legs(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa,
            -0.32, 0.20, 0.20, 0.29 + p_rear, 0.31 + p_front, 0.18, 0.08, 0.11, 0.088, sp, cp, 3, dark_pri, dark_pri);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.42, 0.0, 0.37 + p_rear), 0.038, vec3(-0.64, tail_sway * 0.8, 0.14), 0.022, dark_pri, hoof_dark, 0, 0.04);
        herd_add_curved_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.34, 0.0, 0.38 + p_rear), 0.278, vec3(0.16, neck_lat * 0.16, 0.41 + p_front), 0.236,
            0.064 + 0.012 * cp2, 3, pri, pri, 2, 0.07);
        vec3 neck_shade = mix(pri, dark_pri, 0.26);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.17, neck_lat * 0.22, 0.41 + p_front * 0.8), 0.146, vec3(0.33, neck_lat * 0.48, 0.43 + bob * 0.5), 0.136, neck_shade, neck_shade, 2, 0.05);
        float flap = 0.35 + 0.08 * abs(sp2 * cos(indiv_tau) + cp2 * sin(indiv_tau));
        vec3 ear_dark = pri * vec3(0.78, 0.76, 0.76);
        herd_add_tri_plate(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.40, neck_lat * 0.62 - 0.10, 0.48 + bob * 0.7),
            vec3(0.24, neck_lat * 0.42 - flap, 0.54 + bob * 0.6),
            vec3(0.22, neck_lat * 0.42 - flap * 0.82, 0.23 + bob * 0.5),
            0.052, pri, ear_dark, false);
        herd_add_tri_plate(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.40, neck_lat * 0.62 + 0.10, 0.48 + bob * 0.7),
            vec3(0.24, neck_lat * 0.42 + flap, 0.54 + bob * 0.6),
            vec3(0.22, neck_lat * 0.42 + flap * 0.82, 0.23 + bob * 0.5),
            0.052, pri, ear_dark, false);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.37, neck_lat * 0.58, 0.46 + bob * 0.7), 0.196, vec3(0.54, neck_lat * 0.88, 0.48 + bob), 0.164, pri, pri, 2, 0.08);
        float tr_sway = neck_lat * 1.4 + (sp * cos(indiv * 4.0) + cp * sin(indiv * 4.0)) * 0.09;
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.57, neck_lat * 0.96, 0.39 + bob), 0.080, vec3(0.83, tr_sway, 0.17 + bob * 1.1), 0.050, pri, dark_pri, 2, 0.06);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.83, tr_sway, 0.17 + bob * 1.1), 0.048, vec3(0.99, tr_sway + 0.06, 0.11 + bob * 1.1), 0.030, dark_pri, dark_pri, 0, 0.06);
        if (indiv > 0.20) {
            float t_len = 0.18 + 0.14 * indiv;
            herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
                vec3(0.56, neck_lat * 0.95 - 0.10, 0.31 + bob), 0.026, vec3(0.58 + t_len, neck_lat * 1.2 - 0.13, 0.29 + bob), 0.011, acc_c, acc_c, 0, 0.26);
            herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
                vec3(0.56, neck_lat * 0.95 + 0.10, 0.31 + bob), 0.026, vec3(0.58 + t_len, neck_lat * 1.2 + 0.13, 0.29 + bob), 0.011, acc_c, acc_c, 0, 0.26);
        }
    } else if (animal == 10) {
        // 10: WILDEBEESTS (30% shorter legs, 40% prominent bull horns / 60% smaller cow horns)
        float p_front = 0.050 * sp;
        float p_rear = -0.046 * (sp * 0.24 + cp * 0.97);
        float nod = (cp * 0.92 - sp * 0.39) * 0.066;
        herd_add_quadruped_legs(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa,
            -0.30, 0.24, 0.15, 0.29 + p_rear, 0.33 + p_front, 0.245, 0.12, 0.066, 0.040, sp, cp, 2, dark_pri, acc_c);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.38, 0.0, 0.33 + p_rear), 0.048, vec3(-0.86, tail_sway * 1.4, 0.19), 0.030, acc_c, acc_c, 0, 0.10);
        herd_add_curved_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.33, 0.0, 0.31 + p_rear), 0.168, vec3(0.26, neck_lat * 0.25, 0.44 + p_front), 0.206,
            -0.022 + 0.026 * cp, 2, pri, pri, 4, 0.12);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.22, neck_lat * 0.3, 0.41 + p_front), 0.13, vec3(0.48, neck_lat * 0.9, 0.49 + nod), 0.105, pri, pri, 4, 0.10);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.18, neck_lat * 0.25, 0.51 + p_front), 0.042, vec3(0.46, neck_lat * 0.88, 0.57 + nod), 0.038, acc_c, acc_c, 0, 0.08);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.32, neck_lat * 0.6, 0.31 + p_front * 0.5), 0.048, vec3(0.50, neck_lat * 0.95, 0.27 + nod), 0.040, acc_c, acc_c, 0, 0.06);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.48, neck_lat * 0.95, 0.49 + nod), 0.092, vec3(0.72, neck_lat * 1.2, 0.31 + nod * 1.15), 0.055, acc_c, acc_c, 0, 0.12);
        float h_span = is_male ? (0.30 + 0.04 * sex_u) : (0.17 + 0.02 * sex_u);
        float r_b = is_male ? 0.035 : 0.021;
        float r_t = is_male ? 0.014 : 0.009;
        float h_z = (is_male ? 0.69 : 0.60) + nod;
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.48, neck_lat * 0.95 - 0.06, 0.54 + nod), r_b, vec3(0.47, neck_lat * 0.95 - h_span, h_z), r_t, acc_c, acc_c, 0, 0.20);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.48, neck_lat * 0.95 + 0.06, 0.54 + nod), r_b, vec3(0.47, neck_lat * 0.95 + h_span, h_z), r_t, acc_c, acc_c, 0, 0.20);
    } else if (animal == 11) {
        // 11: GIRAFFES (full long legs + dramatic real-life rocking-horse front-to-back vertical gallop!)
        float p_front = 0.145 * sp;
        float p_rear = -0.135 * (sp * 0.22 + cp * 0.97);
        float neck_ang = 0.36 + 0.125 * cp - 0.045 * sp;
        float neck_len = 0.83 + 0.07 * indiv;
        herd_add_quadruped_legs(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa,
            -0.24, 0.20, 0.135, 0.49 + p_rear, 0.55 + p_front, 0.35, 0.26, 0.056, 0.035, sp, cp, 2, pri, hoof_dark);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.30, 0.0, 0.54 + p_rear), 0.034, vec3(-0.62, tail_sway * 1.3, 0.28 + p_rear * 0.5), 0.024, pri, acc_c, 0, 0.06);
        herd_add_curved_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.27, 0.0, 0.53 + p_rear), 0.172, vec3(0.21, neck_lat * 0.25, 0.68 + p_front), 0.194,
            -0.018 + 0.036 * cp, 1, pri, acc_c, 6, 0.10);
        float neck_top_u = 0.20 + neck_len * sin(neck_ang);
        float neck_top_w = (0.72 + p_front) + neck_len * cos(neck_ang);
        herd_add_curved_capsule_ext(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.20, neck_lat * 0.26, 0.72 + p_front), 0.116, vec3(neck_top_u, neck_lat * 1.10, neck_top_w), 0.062,
            0.022, 0, pri, acc_c, 6, 0.10, 0.024);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.15, neck_lat * 0.22, 0.79 + p_front), 0.028, vec3(neck_top_u - 0.04, neck_lat * 1.05, neck_top_w + 0.02), 0.022, acc_c, acc_c, 0, 0.06);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(neck_top_u - 0.01, neck_lat * 1.10, neck_top_w + 0.01), 0.072, vec3(neck_top_u + 0.22, neck_lat * 1.32, neck_top_w - 0.06), 0.036, pri, dark_pri, 0, 0.10);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(neck_top_u, neck_lat * 1.10 - 0.04, neck_top_w + 0.04), 0.018, vec3(neck_top_u - 0.01, neck_lat * 1.10 - 0.06, neck_top_w + 0.15), 0.020, pri, acc_c, 0, 0.10);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(neck_top_u, neck_lat * 1.10 + 0.04, neck_top_w + 0.04), 0.018, vec3(neck_top_u - 0.01, neck_lat * 1.10 + 0.06, neck_top_w + 0.15), 0.020, pri, acc_c, 0, 0.10);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(neck_top_u - 0.01, neck_lat * 1.08 - 0.05, neck_top_w + 0.01), 0.020, vec3(neck_top_u - 0.04, neck_lat * 1.08 - 0.14, neck_top_w), 0.012, pri, acc_c, 0, 0.06);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(neck_top_u - 0.01, neck_lat * 1.08 + 0.05, neck_top_w + 0.01), 0.020, vec3(neck_top_u - 0.04, neck_lat * 1.08 + 0.14, neck_top_w), 0.012, pri, acc_c, 0, 0.06);
    } else if (animal >= 12 && animal <= 19) {
        // 12..19: BEARS (12=Polar, 13=Grizzly, 14=Sun, 15=Brown, 16=Black, 17=Panda, 18=Marmelade Spectacled, 19=Paddington)
        bool is_polar = (animal == 12);
        bool is_grizzly = (animal == 13);
        bool is_sun = (animal == 14);
        bool is_brown = (animal == 15);
        bool is_panda = (animal == 17);
        bool is_paddington = (animal == 19);
        bool is_spectacled = (animal == 18) || is_paddington;

        float p_rear = -0.026 * sp2;
        float p_front = 0.026 * sp2;
        float bob = 0.034 * cp2;
        float head_sway = neck_lat * 0.95 + 0.042 * sp;

        vec3 leg_col = is_panda ? acc_c : dark_pri;
        vec3 paw_col = (is_polar || is_panda) ? vec3(0.14, 0.14, 0.15) : hoof_dark;
        herd_add_quadruped_legs(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa,
            -0.29, 0.18, 0.175, 0.28 + p_rear, 0.30 + p_front, 0.21, 0.095, 0.098, 0.068, sp, cp, 3, leg_col, paw_col);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.38, 0.0, 0.33 + p_rear), 0.048, vec3(-0.44, tail_sway * 0.35, 0.30 + p_rear), 0.034, pri, dark_pri, 0, 0.04);

        float u_sh_end = is_polar ? 0.23 : 0.20;
        float sh_z = (is_grizzly || is_brown) ? 0.375 : 0.355;
        vec3 body_col1 = is_panda ? acc_c : (is_grizzly ? mix(pri, acc_c, vec3(0.38, 0.38, 0.36)) : pri);
        int body_pat = is_panda ? 8 : 0;
        herd_add_curved_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.34, 0.0, 0.33 + p_rear), 0.232, vec3(u_sh_end, neck_lat * 0.20, sh_z + p_front), 0.226,
            0.048 + 0.010 * cp2, 6, pri, body_col1, body_pat, 0.07);

        float u_neck1 = is_polar ? 0.40 : 0.35;
        vec3 neck_col0 = is_panda ? acc_c : body_col1;
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(u_sh_end - 0.02, head_sway * 0.25, sh_z + 0.02 + p_front * 0.8), is_polar ? 0.160 : 0.174,
            vec3(u_neck1, head_sway * 0.55, 0.36 + p_front * 0.3 + bob * 0.5), is_polar ? 0.140 : 0.152,
            neck_col0, pri, 0, 0.06);

        if (is_sun) {
            herd_add_marking_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
                vec3(0.24, head_sway * 0.38 - 0.085, 0.27 + p_front), 0.050,
                vec3(0.24, head_sway * 0.38 + 0.085, 0.27 + p_front), 0.050, acc_c, acc_c, 0.08);
        }

        if (is_paddington) {
            vec3 coat_blue = vec3(0.13, 0.34, 0.76);
            vec3 coat_navy = vec3(0.09, 0.24, 0.58);
            vec3 toggle_wood = vec3(0.74, 0.54, 0.28);
            herd_add_curved_capsule_ext(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
                vec3(-0.24, 0.0, 0.345 + p_rear * 0.8), 0.244, vec3(0.23, neck_lat * 0.22, 0.375 + p_front), 0.238,
                0.052 + 0.010 * cp2, 6, coat_blue, coat_navy, 0, 0.06, 0.045);
            herd_add_marking_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
                vec3(0.22, head_sway * 0.38 - 0.11, 0.45 + p_front), 0.064,
                vec3(0.22, head_sway * 0.38 + 0.11, 0.45 + p_front), 0.064, coat_blue, coat_navy, 0.05);
            herd_add_marking_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
                vec3(0.06, neck_lat * 0.12 - 0.05, 0.50 + p_front * 0.6), 0.022,
                vec3(0.06, neck_lat * 0.12 + 0.05, 0.50 + p_front * 0.6), 0.022, toggle_wood, toggle_wood, 0.14);
        }

        float head_u0 = is_polar ? 0.38 : 0.34;
        float head_u1 = is_polar ? 0.54 : 0.49;
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(head_u0, head_sway * 0.58, 0.365 + p_front * 0.3 + bob * 0.7), is_polar ? 0.148 : 0.164,
            vec3(head_u1, head_sway * 0.88, 0.35 + bob), 0.132, pri, pri, 0, 0.06);

        vec3 muz_col = (is_polar || is_panda) ? pri : acc_c;
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(head_u1 - 0.01, head_sway * 0.92, 0.32 + bob), 0.080,
            vec3(head_u1 + 0.19, head_sway * 1.15, 0.28 + bob), 0.048, muz_col, muz_col, 0, 0.07);
        vec3 nose_col = vec3(0.10, 0.10, 0.11);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(head_u1 + 0.18, head_sway * 1.16, 0.295 + bob), 0.033,
            vec3(head_u1 + 0.215, head_sway * 1.18, 0.29 + bob), 0.026, nose_col, nose_col, 0, 0.18);

        vec3 ear_col = is_panda ? acc_c : (is_polar ? mix(pri, dark_pri, 0.24) : dark_pri);
        vec3 ear_tip = is_panda ? acc_c : (is_polar ? pri : mix(pri, acc_c, vec3(0.42, 0.42, 0.38)));
        for (int ei = 0; ei < 2; ++ei) {
            float sgn = (ei == 0) ? -1.0 : 1.0;
            if (!is_paddington) {
                herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
                    vec3(head_u0 + 0.03, head_sway * 0.64 + sgn * 0.135, 0.475 + bob * 0.85), 0.042,
                    vec3(head_u0 + 0.04, head_sway * 0.66 + sgn * 0.150, 0.515 + bob * 0.85), 0.038, ear_col, ear_tip, 0, 0.05);
            }
            if (is_panda) {
                herd_add_marking_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
                    vec3(head_u1 - 0.02, head_sway * 0.90 + sgn * 0.074, 0.40 + bob), 0.038,
                    vec3(head_u1 + 0.02, head_sway * 0.94 + sgn * 0.068, 0.38 + bob), 0.032, acc_c, acc_c, 0.06);
            } else if (is_spectacled) {
                herd_add_marking_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
                    vec3(head_u1 - 0.02, head_sway * 0.89 + sgn * 0.074, 0.40 + bob), 0.040,
                    vec3(head_u1 + 0.02, head_sway * 0.94 + sgn * 0.068, 0.38 + bob), 0.035, acc_c, acc_c, 0.06);
                herd_add_marking_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
                    vec3(head_u1, head_sway * 0.91 + sgn * 0.074, 0.405 + bob), 0.019,
                    vec3(head_u1 + 0.015, head_sway * 0.93 + sgn * 0.071, 0.395 + bob), 0.017, nose_col, nose_col, 0.12);
            } else {
                herd_add_marking_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
                    vec3(head_u1 - 0.005, head_sway * 0.90 + sgn * 0.068, 0.40 + bob), 0.017,
                    vec3(head_u1 + 0.012, head_sway * 0.92 + sgn * 0.066, 0.395 + bob), 0.015, nose_col, nose_col, 0.14);
            }
        }

        if (is_paddington) {
            vec3 hat_red = vec3(0.85, 0.14, 0.15);
            vec3 hat_crimson = vec3(0.65, 0.09, 0.10);
            herd_add_curved_capsule_ext(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
                vec3(head_u0 + 0.01, head_sway * 0.66, 0.48 + bob * 0.9), 0.205,
                vec3(head_u1, head_sway * 0.90, 0.47 + bob), 0.190, 0.0, 0, hat_red, hat_crimson, 0, 0.08, 0.09);
            herd_add_curved_capsule_ext(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
                vec3(head_u0 + 0.06, head_sway * 0.72, 0.54 + bob * 0.95), 0.134,
                vec3(head_u1 - 0.02, head_sway * 0.86, 0.56 + bob), 0.120, 0.0, 0, hat_red, hat_red, 0, 0.10, 0.10);
        }
    } else {
        // 20: RED KANGAROOS (synchronized bipedal bounding hop, long counter-whipping tail,
        // pear-shaped marsupial torso, tucked forearms, upright neck, & tall pointed ears!)
        float air = max(sp, 0.0);
        float gnd = max(-sp, 0.0);
        float crouch = -0.055 * gnd;
        float p_rear = crouch + 0.025 * air;
        float p_front = -0.025 * gnd + 0.045 * cp * air + 0.030 * air;
        float bob = 0.040 * air - 0.030 * gnd + 0.024 * cp;

        float u_foot = -0.05 - 0.21 * cp + 0.05 * air;
        float w_foot = 0.17 * air;
        float u_ankle = u_foot - 0.17;
        float w_ankle = (0.04 + 0.06 * max(cp, 0.0)) * (1.0 - air) + 0.21 * air;
        float u_knee = mix(-0.14, u_ankle, 0.45) + 0.15 + 0.05 * air + 0.04 * gnd;
        float w_knee = mix(0.29 + crouch, w_ankle, 0.48) + 0.05 * air;
        for (int li = 0; li < 2; ++li) {
            float sgn = (li == 0) ? -1.0 : 1.0;
            herd_eval_articulated_limb(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa,
                vec3(-0.14, sgn * 0.125, 0.29 + crouch),
                vec3(u_knee, sgn * 0.130, w_knee),
                vec3(u_ankle, sgn * 0.120, w_ankle),
                vec3(u_foot, sgn * 0.115, w_foot),
                0.088, 0.032, pri, hoof_dark);
        }

        vec3 tail_mid = vec3(-0.58, tail_sway * 0.7, 0.18 - 0.05 * air + 0.03 * gnd);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.20, 0.0, 0.28 + p_rear), 0.092, tail_mid, 0.056, pri, pri, 0, 0.07);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            tail_mid, 0.054, vec3(-0.96, tail_sway * 1.4, 0.16 - 0.06 * air + 0.09 * gnd), 0.026, pri, dark_pri, 0, 0.06);

        herd_add_curved_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(-0.20, 0.0, 0.29 + p_rear), 0.186, vec3(0.20, neck_lat * 0.22, 0.42 + p_front), 0.124,
            0.028, 0, pri, pri, 0, 0.09);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.08, neck_lat * 0.18, 0.34 + p_front * 0.8), 0.098,
            vec3(0.22, neck_lat * 0.32, 0.43 + p_front), 0.084, acc_c, acc_c, 0, 0.06);

        for (int ai = 0; ai < 2; ++ai) {
            float sgn = (ai == 0) ? -1.0 : 1.0;
            herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
                vec3(0.19, neck_lat * 0.25 + sgn * 0.090, 0.39 + p_front), 0.038,
                vec3(0.33, neck_lat * 0.46 + sgn * 0.072, 0.29 + p_front + 0.04 * air), 0.022, pri, hoof_dark, 0, 0.06);
        }

        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.19, neck_lat * 0.28, 0.43 + p_front), 0.086,
            vec3(0.35, neck_lat * 0.85, 0.66 + bob), 0.060, pri, pri, 0, 0.08);
        herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
            vec3(0.34, neck_lat * 0.85, 0.67 + bob), 0.074,
            vec3(0.54, neck_lat * 1.15, 0.61 + bob), 0.034, pri, hoof_dark, 0, 0.09);
        for (int ei = 0; ei < 2; ++ei) {
            float sgn = (ei == 0) ? -1.0 : 1.0;
            herd_add_capsule(premul, acc_a, acc_z, q, f2, r2, roll, bounce_z, aa, indiv,
                vec3(0.33, neck_lat * 0.82 + sgn * 0.042, 0.71 + bob), 0.030,
                vec3(0.28, neck_lat * 0.78 + sgn * 0.115, 0.89 + bob), 0.013, pri, acc_c, 0, 0.07);
        }
    }

    if (acc_a <= 0.002) {
        return vec4(0.0);
    }
    return vec4(clamp(premul / acc_a, 0.0, 1.0), clamp(acc_a * base_alpha, 0.0, 1.0));
}
