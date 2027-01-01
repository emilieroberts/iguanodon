// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
// ============================================================================
// Global Monarch Butterflies (`mat == 22u`)
// ----------------------------------------------------------------------------
// Depth-layered monarch butterflies (Danaus plexippus) that flutter in from any screen edge
// (biased to enter from the left and to leave upward off the top), alternate flapping with
// glides, and occasionally pause: basking open-winged on the glass or on an app icon, perching
// closed-winged on an icon's top edge, or hanging beneath an icon, sometimes from a freshly
// eclosed, empty chrysalis.
//
// The flight simulation (life cycles, paths, wing beats, icon perch selection) runs once per
// frame on the CPU in `iguanodon_shaders::monarch` and is uploaded as one zero-area "pose data"
// instance per visible butterfly, placed immediately before the overlay instance. The overlay
// stores the record count in `shadow_color.x` and `MON_POSE_MAGIC` in `shadow_color.y`.
// Pose record layout (see `monarch::pack_pose`):
//   corner_radii     = [pos.x, pos.y, head.x, head.y]       (screen px / unit vector)
//   fill_color_start = [dorsal.x, dorsal.y, scale, fore_elev (side==0) | 1 (side==1)]
//   fill_color_end   = [side, hind_elev (side==0) | sweep (side==1), z, alpha]
//   border_color     = [fore_omega (side==0) | light (side==1), chrysalis, legs, seed]
//   shadow_color     = [anchor.x, anchor.y, shadow, shadow_offset_px]
//   params           = [2+fore_alpha, 2+roll, pitch, 22] (side==0) | [0, 0, 0, 22] (side==1)
//                      (non-negative params[0..1] keep halo > 0 so zero-area rect & clip_rect never rasterize)
//
// Inputs: start_c.a = brightness / intensity, end_c.y = individual variation (wing shape,
// body:wing ratio, spot count, hue, vein weight). Density and size shape the CPU simulation.
//
// NOTE: everything below MUST stay in sync with the CPU mirror in
// `iguanodon-shaders/src/monarch.rs`.
// ============================================================================
const int MON_MAX_POSES = 28;
const float MON_POSE_MAGIC = 22.0;
const vec2 MON_SHADOW_DIR = vec2(0.48, 0.877);
const vec3 MON_BLACK = vec3(0.045, 0.034, 0.032);
const vec2 MON_FW_ROOT = vec2(0.05, 0.10);
const vec2 MON_HW_ROOT = vec2(0.04, -0.02);
const vec2 MON_PIVOT = vec2(0.05, 0.06);
const float MON_X_HINGE = 0.038;
const float MON_FLEX = 1.35;
const float MON_ANAT = 1.20;

struct MonPose {
    vec2 pos;         // thorax centre (overlay-local px)
    vec2 head;        // unit vector thorax -> head
    vec2 dorsal;      // unit local +x (right wing in top view / dorsal side in side view)
    float scale;      // px per forewing length
    float fore_elev;  // signed forewing elevation angle in radians (top view)
    float hind_elev;  // signed hindwing elevation angle in radians (top view)
    float fore_omega; // signed normalized forewing angular velocity (top view)
    float fore_alpha; // signed normalized forewing angular acceleration (top view)
    float roll;       // signed turn bank / profile roll angle in radians (> 0 = right wing dips)
    float pitch;      // signed body/view pitch angle in radians
    float side;       // 0 = 2.5D top/folding view, 1 = stationary closed-wing side view
    float fold;       // 0..1 = continuous 3D wing-fold & profile-settle blend
    float sweep;      // wing sweep-back angle (radians)
    float z;          // depth: 0 far .. 1 near the glass
    float alpha;      // pose opacity weight
    float light;      // side-view wing tilt lighting
    float chrys;      // 0 = no cocoon; 0..1 = cocoon growth/presence hanging from `anchor`
    float chrys_stage;// 0..1 = closed jade maturing; 1..2 = splitting open into translucent husk
    float wing_unfurl;// 0..1 = side-view wing expansion factor (`1.0` = full size)
    float bfly_alpha; // 0..1 = butterfly & legs visibility relative to cocoon
    float legs;       // 0..1 = leg extension reaching from thorax to `anchor`
    vec2 anchor;      // leg / silk attachment point (overlay-local px)
    float shadow;     // drop-shadow strength
    vec2 shadow_off;  // drop-shadow offset (px)
    uint seed;        // per-butterfly variation seed
};

struct MonVar {
    vec2 apex;
    vec2 tornus;
    float hw;
    float body;
    float spot_p;
    float hue;
    float vein;
    float band;
    float male;
};

MonVar mon_variation(uint seed, float irreg) {
    MonVar v;
    float fl = 1.0 + (mon_h(seed, 31u) - 0.5) * 0.20 * irreg;
    v.apex = (vec2(1.00, 0.02) + vec2(mon_h(seed, 32u) - 0.5, mon_h(seed, 33u) - 0.5) * vec2(0.12, 0.24) * irreg) * fl;
    v.tornus = (vec2(0.62, -0.40) + vec2(mon_h(seed, 34u) - 0.5, mon_h(seed, 35u) - 0.5) * vec2(0.14, 0.12) * irreg) * fl;
    v.hw = 1.0 + (mon_h(seed, 36u) - 0.5) * 0.30 * irreg;
    v.body = 1.0 + (mon_h(seed, 37u) - 0.5) * 0.70 * irreg;
    v.spot_p = clamp(0.95 - mon_h(seed, 38u) * 0.85 * irreg, 0.10, 1.0);
    v.hue = (mon_h(seed, 39u) - 0.5) * irreg;
    v.vein = 0.013 * (1.0 + (mon_h(seed, 40u) - 0.5) * 0.9 * irreg);
    v.band = 0.082 * (1.0 + (mon_h(seed, 41u) - 0.5) * 0.6 * irreg);
    v.male = (mon_h(seed, 42u) < 0.5) ? 1.0 : 0.0;
    return v;
}

float mon_fore_sd(vec2 q, MonVar v) {
    float d = mon_sd_tri(q, MON_FW_ROOT, v.apex, v.tornus) - 0.035;
    if (d < 0.08 && q.x > 0.28 && q.y < 0.04) {
        vec2 rq = q - MON_FW_ROOT;
        d -= 0.0042 * cos(atan(rq.y, rq.x) * 34.0) * smoothstep(0.28, 0.55, q.x);
    }
    return d;
}

float mon_hind_sd(vec2 q, MonVar v) {
    vec2 c = vec2(0.31, -0.44) * v.hw;
    float de = mon_sd_ellipse(mon_rot(q - c, 0.30), vec2(0.30, 0.37) * v.hw);
    float dt = mon_sd_tri(q, vec2(0.03, 0.06), vec2(0.50, -0.10) * v.hw, vec2(0.07, -0.62) * v.hw);
    float d = mon_smin(de, dt, 0.07);
    vec2 rq = q - MON_HW_ROOT;
    if (d < 0.08 && dot(rq, rq) > 0.28 * 0.28) {
        d -= 0.0048 * cos(atan(rq.y, rq.x) * 28.0);
    }
    return d;
}

vec3 mon_orange(float rn, float hue, bool under, bool fore) {
    vec3 deep = vec3(0.92, 0.35 + 0.11 * hue, 0.03);
    vec3 lite = vec3(1.00, 0.62 + 0.12 * hue, 0.15 + 0.05 * hue);
    vec3 c = mix(deep, lite, smoothstep(0.10, 1.0, rn));
    if (under) {
        vec3 tan_c = vec3(0.97, 0.74 + 0.06 * hue, 0.43);
        c = mix(c, tan_c, fore ? 0.22 : 0.80);
    }
    return c;
}

// Two rows of white marginal dots inside the black wing border.
float mon_dot_rows(float s, float u, float band, float aa, float spot_p, uint seed, uint wing) {
    float m = 0.0;
    float sp1 = 0.046;
    float cell1 = floor(s / sp1);
    if (mon_h(seed ^ (wing * 977u), uint(int(cell1) + 4096) * 2u) < spot_p) {
        float dd = length(vec2(s - (cell1 + 0.5) * sp1, u - band * 0.30)) - 0.0135;
        m = max(m, 1.0 - smoothstep(-aa, aa, dd));
    }
    float sp2 = 0.062;
    float cell2 = floor(s / sp2 + 0.5);
    if (mon_h(seed ^ (wing * 977u + 31u), uint(int(cell2) + 4096) * 2u + 1u) < spot_p) {
        float dd = length(vec2((s - cell2 * sp2) * 0.9, u - band * 0.70)) - 0.018;
        m = max(m, 1.0 - smoothstep(-aa, aa, dd));
    }
    return m;
}

vec3 mon_hind_color(vec2 q, MonVar v, bool under, float d, float aa, uint seed) {
    vec2 rq = q - MON_HW_ROOT;
    float r = length(rq);
    float a = atan(rq.y, rq.x);
    const float A0 = -1.52;
    const float A1 = -0.17;
    float an = clamp((a - A0) / (A1 - A0), 0.0, 1.0);
    float r_edge = 0.78 * v.hw;
    float rn = r / r_edge;
    vec3 c = mon_orange(rn, v.hue, under, false);

    // Radiating veins + closed discal cell
    float an_c = an + 0.04 * sin(rn * 4.0);
    float dA = A1 - A0;
    float cell = 0.44;
    float vd = 1e3;
    if (rn > cell - 0.02) {
        float k = clamp(floor(an_c * 7.0 + 0.5), 1.0, 6.0);
        vd = abs(an_c - k / 7.0) * dA * r;
    }
    vd = min(vd, abs(an_c - 0.28) * dA * r);
    vd = min(vd, abs(an_c - 0.72) * dA * r);
    if (an_c > 0.28 && an_c < 0.72) {
        vd = min(vd, abs(rn - cell) * r_edge);
    }
    float vw = v.vein * (0.80 + 0.5 * (1.0 - clamp(rn, 0.0, 1.0))) * (v.male > 0.5 ? 0.80 : 1.10);
    float vein = 1.0 - smoothstep(vw - aa, vw + aa, vd);
    if (under) {
        c = mix(c, vec3(1.0, 0.93, 0.78), 0.55 * (1.0 - smoothstep(vw + aa, vw * 2.2 + aa, vd)));
    }
    c = mix(c, MON_BLACK, vein);

    // Male androconial scent patch on the upper hindwing
    if (v.male > 0.5 && !under) {
        vec2 sp = MON_HW_ROOT + vec2(cos(A0 + dA * (2.0 / 7.0)), sin(A0 + dA * (2.0 / 7.0))) * (0.58 * r_edge);
        float ds = length(mon_rot(q - sp, -(A0 + dA * (2.0 / 7.0))) / vec2(1.0, 0.55)) - 0.026;
        c = mix(c, MON_BLACK, 1.0 - smoothstep(-aa, aa, ds));
    }

    // Black border with two rows of white dots
    float band = v.band * 1.15;
    float u = -d;
    c = mix(c, MON_BLACK, 1.0 - smoothstep(band - aa, band + aa, u));
    if (u < band + aa && r > 0.30) {
        vec2 ec = mon_rot(q - vec2(0.31, -0.44) * v.hw, 0.30);
        float s = (atan(ec.y, ec.x) + 3.14159265) * 0.33;
        float dots = mon_dot_rows(s, u, band, aa, v.spot_p, seed, 2u);
        c = mix(c, vec3(0.97, 0.96, 0.92), dots);
    }
    return c;
}

vec3 mon_fore_color(vec2 q, MonVar v, bool under, float d, float aa, uint seed) {
    vec2 ca = v.apex - MON_FW_ROOT;
    vec2 ct = v.tornus - MON_FW_ROOT;
    vec2 rq = q - MON_FW_ROOT;
    float r = length(rq);
    float a = atan(rq.y, rq.x);
    float a_ap = atan(ca.y, ca.x);
    float a_to = atan(ct.y, ct.x);
    float dA = a_ap - a_to;
    float an = clamp((a_ap - a) / dA, 0.0, 1.0);
    float r_edge = mix(length(ca), length(ct), an);
    float rn = r / max(r_edge, 1e-3);
    float t_ap = clamp(dot(rq, ca) / dot(ca, ca), 0.0, 1.2);
    vec3 c = mon_orange(rn, v.hue, under, true);

    // Veins: long discal cell from the root, then 6 sectors fanning to the margin
    float an_c = an + 0.05 * sin(rn * 3.0);
    float cell = 0.52;
    float vd = 1e3;
    if (rn > cell - 0.02) {
        float k = clamp(floor(an_c * 6.0 + 0.5), 1.0, 5.0);
        vd = abs(an_c - k / 6.0) * dA * r;
    }
    vd = min(vd, abs(an_c - 0.17) * dA * r);
    vd = min(vd, abs(an_c - 0.66) * dA * r);
    if (an_c > 0.17 && an_c < 0.66) {
        vd = min(vd, abs(rn - cell) * r_edge);
    }
    float vw = v.vein * (0.80 + 0.5 * (1.0 - clamp(rn, 0.0, 1.0))) * (v.male > 0.5 ? 0.85 : 1.10);
    float vein = 1.0 - smoothstep(vw - aa, vw + aa, vd);
    if (under) {
        c = mix(c, vec3(1.0, 0.92, 0.76), 0.45 * (1.0 - smoothstep(vw + aa, vw * 2.2 + aa, vd)));
    }
    c = mix(c, MON_BLACK, vein);

    // Black border widening into the apical patch
    float apex_zone = smoothstep(0.62, 1.0, t_ap) * (1.0 - smoothstep(0.15, 0.62, an));
    float band = v.band * (1.0 + 1.25 * apex_zone);
    float u = -d;
    c = mix(c, MON_BLACK, 1.0 - smoothstep(band - aa, band + aa, u));

    // Sub-apical pale orange & white spots
    for (int j = 0; j < 4; ++j) {
        if (j == 3 && mon_h(seed, 51u) > v.spot_p) {
            break;
        }
        vec2 m = mix(v.apex, v.tornus, 0.07 + 0.12 * float(j));
        vec2 cj = m + normalize(MON_FW_ROOT - m) * (0.135 + 0.018 * float(j));
        float dj = length(q - cj) - (0.027 - 0.003 * float(j));
        vec3 sc = (j < 2) ? vec3(1.0, 0.78, 0.42) : vec3(0.97, 0.96, 0.92);
        c = mix(c, sc, 1.0 - smoothstep(-aa, aa, dj));
    }

    // Marginal dot rows along the outer margin (apex -> tornus)
    vec2 om = v.tornus - v.apex;
    float L = length(om);
    vec2 od = om / max(L, 1e-4);
    vec2 n_in = vec2(-od.y, od.x);
    if (dot(MON_FW_ROOT - v.apex, n_in) < 0.0) {
        n_in = -n_in;
    }
    float s = dot(q - v.apex, od);
    float u_m = dot(q - v.apex, n_in) + 0.035;
    if (s > -0.01 && s < L + 0.02 && u_m < v.band + aa) {
        float dots = mon_dot_rows(s + 0.02, u_m, v.band, aa, v.spot_p, seed, 1u);
        c = mix(c, vec3(0.97, 0.96, 0.92), dots);
    }
    // A short row of tiny dots along the costa near the apex
    if (t_ap > 0.55 && u < v.band * 0.6) {
        float sc_c = t_ap * length(ca);
        float cc = floor(sc_c / 0.05);
        float dd = length(vec2(sc_c - (cc + 0.5) * 0.05, u - v.band * 0.32)) - 0.011;
        if (mon_h(seed ^ 0x77u, uint(int(cc) + 512)) < v.spot_p) {
            c = mix(c, vec3(0.97, 0.96, 0.92), 1.0 - smoothstep(-aa, aa, dd));
        }
    }
    return c;
}

struct MonWingProj25D {
    bool hit;
    vec2 w;
    bool under;
    float sp_mag;
    float u0;
    float chord_lag;
    float phi_root;
    float z_total;
};

MonWingProj25D mon_project_wing_25d(
    vec2 q,
    float s,
    float elev,
    float omega,
    float alpha,
    float roll,
    float pitch,
    float fold,
    float wing_sweep,
    bool is_fore
) {
    MonWingProj25D res;
    res.hit = false;
    res.w = vec2(0.0);
    res.under = false;
    res.sp_mag = 1.0;
    res.u0 = 0.0;
    res.chord_lag = 0.0;
    res.phi_root = 0.0;
    res.z_total = 0.0;

    float flex_k = MON_FLEX * (1.0 - fold);
    float anat_k = MON_ANAT * (1.0 - fold);
    float phi_root = elev - s * roll;
    float c_r = cos(phi_root);
    float s_r = sin(phi_root);
    float edge_floor = 0.085 * (1.0 - fold);
    float sp_mag = max(sqrt(c_r * c_r + edge_floor * edge_floor), 1e-4);
    bool under = (c_r < 0.0);
    float dir_x = under ? -s : s;
    float dir_sign = under ? -1.0 : 1.0;
    float hinge_x = MON_X_HINGE * (s * cos(roll) + fold * sin(roll));
    float dx = (q.x - hinge_x) * dir_x;
    float sweep_pad = 0.90 * sin(clamp(abs(wing_sweep), 0.0, 1.57));
    if (dx < -0.24 - sweep_pad) {
        return res;
    }

    // Surface-normal 3D span arch (exact quadratic inverse)
    float bend_tip = flex_k * (-0.30 * omega + 0.22 * alpha + 0.05);
    float kappa = max(-dir_sign * bend_tip * s_r, -0.37 * sp_mag);
    float dx_pos = max(dx, 0.0);
    float u0 = (2.0 * dx_pos) / (sp_mag + sqrt(max(sp_mag * sp_mag + 4.0 * kappa * dx_pos, 1e-6)));
    if (u0 > 1.52) {
        return res;
    }

    // Quadrature drag + turnaround whip, chordwise sail billow & travelling ripple
    float cp = cos(pitch);
    float sp_p = sin(pitch);
    float cp_safe = max(cp, 0.25);
    float wy_lin = (q.y - u0 * s_r * sp_p) / cp_safe;
    float y_spar = 0.09 - 0.07 * min(u0, 1.1);
    float chord_lag = clamp(y_spar - wy_lin, 0.0, 0.88);
    float c_norm = min(chord_lag / 0.62, 1.0);
    float u_el = min(u0, 1.28);
    float u_el_15 = u_el * sqrt(u_el);
    float u_el_25 = u_el * u_el_15;
    float sail = 4.0 * c_norm * (1.0 - c_norm) * u_el_15;

    float w_perp = flex_k * (
        -0.34 * omega * u_el * u_el
        + 0.24 * alpha * u_el_25
        + 0.065 * u_el * (1.0 - 0.58 * u_el)
        - 0.27 * (omega - 0.45 * alpha) * u_el * chord_lag
        - 0.16 * omega * sail
    );
    float z_hinge = -s * MON_X_HINGE * sin(roll) * (1.0 - fold);
    float z_total = z_hinge + u0 * s_r + w_perp * c_r;
    float persp = 1.0 / (1.0 + 0.135 * clamp(z_total, -0.65, 0.95));
    float slope = flex_k * (-0.68 * omega * u_el + 0.60 * alpha * u_el_15 - 0.27 * omega * chord_lag);

    float rip_arg = 3.5 * u_el + 4.4 * chord_lag;
    float ripple = (1.0 - fold) * 0.028 * u_el_15 * chord_lag * (-alpha * cos(rip_arg) - omega * sin(rip_arg));
    float u_arc = u0 * persp * (1.0 + 0.11 * min(slope * slope, 1.8))
        + flex_k * (-0.092 * omega + 0.060 * alpha) * sail
        + ripple;

    float u_cl = min(u0, 1.0);
    float dy_cant = flex_k * (
        (0.135 * omega - 0.095 * alpha) * (0.40 * u_el * u_el + 0.85 * u_el_25)
        - 0.052 * (omega + 0.45 * alpha) * 4.0 * u_cl * (1.0 - u_cl)
        + 0.056 * (omega - 0.45 * alpha) * u_el * chord_lag
    );

    vec2 w = vec2(
        MON_X_HINGE + max(u_arc, 0.0) + min(dx, 0.0) * persp / sp_mag,
        ((q.y - z_total * sp_p) / cp_safe) * persp - dy_cant
    );

    if (abs(wing_sweep) > 1e-5) {
        w = MON_PIVOT + mon_rot(w - MON_PIVOT, wing_sweep);
    }

    // Anatomical monarch silhouette curve (forewing arched costa + S-curved termen, hindwing arch)
    if (anat_k > 1e-4) {
        if (is_fore) {
            float un = clamp((w.x - 0.05) / 0.96, 0.0, 1.0);
            w.y -= 0.070 * anat_k * 4.0 * un * (1.0 - un) * (1.16 - 0.32 * un);
            float tm = clamp((0.05 - w.y) / 0.48, 0.0, 1.0);
            float bell = 4.0 * tm * (1.0 - tm);
            float s_curve = bell * (0.5 - tm) * 4.0;
            w.x -= anat_k * (0.045 * bell + 0.026 * s_curve) * smoothstep(0.26, 0.68, un);
        } else {
            float hun = clamp((w.x - 0.04) / 0.66, 0.0, 1.0);
            w.y -= 0.038 * anat_k * 4.0 * hun * (1.0 - hun);
        }
    }

    res.hit = true;
    res.w = w;
    res.under = under;
    res.sp_mag = sp_mag;
    res.u0 = u0;
    res.chord_lag = chord_lag;
    res.phi_root = phi_root;
    res.z_total = z_total;
    return res;
}

vec3 mon_shade_wing_3d(
    vec3 base_c,
    MonWingProj25D proj,
    float s,
    float elev,
    float omega,
    float alpha,
    float pitch,
    float fold,
    float ao_ov,
    vec3 L
) {
    float flex_k = MON_FLEX * (1.0 - fold);
    float u_el = min(proj.u0, 1.28);
    float u_el_15 = u_el * sqrt(u_el);
    float d_phi = (-(0.52 * omega * u_el - 0.36 * alpha * u_el_15) + 0.34 * omega * proj.chord_lag) * flex_k;
    float cp = cos(pitch);
    float sp_p = sin(pitch);
    float phi = proj.phi_root + d_phi;
    float c_phi = cos(phi);
    float s_phi = sin(phi);
    vec3 n_dorsal = normalize(vec3(
        -s * s_phi,
        ((-0.26 * omega + 0.18 * alpha) * u_el - 0.22 * omega * proj.chord_lag) * flex_k * cp + c_phi * sp_p,
        c_phi * cp
    ));
    vec3 N = proj.under ? -n_dorsal : n_dorsal;

    float ao_root = 1.0 - 0.20 * (1.0 - fold) * clamp(elev, 0.0, 1.35) * (1.0 - smoothstep(0.02, 0.22, proj.w.x - MON_X_HINGE));
    float ao = ao_root * mix(ao_ov, 1.0, fold);

    float ndl = dot(N, L);
    float diff = 0.62 + 0.34 * max(ndl, 0.0) + 0.08 * max(-ndl, 0.0);
    vec3 H = normalize(L + vec3(0.0, 0.0, 1.0));
    float ndh = max(dot(N, H), 0.0);
    float ndh2 = ndh * ndh;
    float ndh4 = ndh2 * ndh2;
    float sheen = (ndh4 * ndh2 * ndh) * 0.27;
    float graz = max(1.0 - abs(N.z), 0.0);
    vec3 trans = (graz * sqrt(graz)) * (0.24 + 0.36 * max(-ndl, 0.0)) * 0.27 * vec3(1.05, 0.68, 0.22);

    return base_c * (diff * ao)
        + sheen * ao * mix(base_c, vec3(1.0), 0.18)
        + trans * (0.22 + 0.78 * base_c.r);
}

vec4 mon_eval_wing_side_25d(
    vec2 q,
    float s,
    MonPose p,
    MonVar v,
    float aa,
    float hind_omega,
    float hind_alpha,
    float fore_sweep,
    float hind_sweep,
    vec3 L,
    out float z_out,
    out float wx_out
) {
    MonWingProj25D pf = mon_project_wing_25d(q, s, p.fore_elev, p.fore_omega, p.fore_alpha, p.roll, p.pitch, p.fold, fore_sweep, true);
    MonWingProj25D ph = mon_project_wing_25d(q, s, p.hind_elev, hind_omega, hind_alpha, p.roll, p.pitch, p.fold, hind_sweep, false);

    float hinge_x = MON_X_HINGE * (s * cos(p.roll) + p.fold * sin(p.roll));
    float pad_f = 0.90 * sin(clamp(abs(fore_sweep), 0.0, 1.57));
    float pad_h = 0.90 * sin(clamp(abs(hind_sweep), 0.0, 1.57));
    float flat_lit_blend = smoothstep(0.72, 1.0, p.fold);

    float df = 1.0;
    float aw_f = aa;
    if (pf.hit && pf.u0 <= 1.28 && (q.x - hinge_x) * (pf.under ? -s : s) >= -0.05 - pad_f) {
        aw_f = aa * mix(length(vec2(0.72 / pf.sp_mag, 0.70)), 1.0, p.fold);
        df = mon_fore_sd(pf.w, v);
    }

    vec4 c_side = vec4(0.0);
    z_out = 0.0;
    wx_out = MON_X_HINGE;
    float ah = 0.0;

    if (ph.hit && ph.u0 <= 1.28 && (q.x - hinge_x) * (ph.under ? -s : s) >= -0.05 - pad_h) {
        float aw_h = aa * mix(length(vec2(0.72 / ph.sp_mag, 0.70)), 1.0, p.fold);
        float dh = mon_hind_sd(ph.w, v);
        if (dh < aw_h) {
            ah = 1.0 - smoothstep(-aw_h, aw_h, dh);
            vec3 base_c = mon_hind_color(ph.w, v, ph.under, dh, aw_h, p.seed);
            float ao_ov = mix(0.82, 1.0, smoothstep(-0.02, 0.08, df));
            vec3 lit3d = mon_shade_wing_3d(base_c, ph, s, p.hind_elev, hind_omega, hind_alpha, p.pitch, p.fold, ao_ov, L);
            vec3 lit = mix(lit3d, base_c * p.light, flat_lit_blend);
            c_side = mon_over(c_side, lit, ah);
            z_out = ph.z_total;
            wx_out = ph.w.x;
        }
    }

    if (df < aw_f) {
        float af = 1.0 - smoothstep(-aw_f, aw_f, df);
        vec3 base_c = mon_fore_color(pf.w, v, pf.under, df, aw_f, p.seed);
        vec3 lit3d = mon_shade_wing_3d(base_c, pf, s, p.fore_elev, p.fore_omega, p.fore_alpha, p.pitch, p.fold, 1.0, L);
        vec3 lit = mix(lit3d, base_c * p.light, flat_lit_blend);
        c_side = mon_over(c_side, lit, af);
        if (ah > 0.0) {
            z_out = mix(z_out, pf.z_total, af);
            wx_out = mix(wx_out, pf.w.x, af);
        } else {
            z_out = pf.z_total;
            wx_out = pf.w.x;
        }
    }

    return c_side;
}

// Silhouette coverage used for the soft drop shadow (cocoon + wings + body).
float mon_silhouette(vec2 q, MonPose p, MonVar v, float blur, vec2 anchor_q) {
    float cov = 0.0;
    if (p.chrys > 0.005) {
        float g = clamp(p.chrys, 0.0, 1.0);
        float dc = mon_sd_ellipse((q - anchor_q) - vec2(0.0, -0.40 * g), vec2(0.17, 0.30) * max(g, 0.08));
        cov = (1.0 - smoothstep(-blur, blur, dc)) * smoothstep(0.0, 0.25, g);
    }
    if (p.bfly_alpha <= 0.003) {
        return cov;
    }
    float d;
    vec2 qb = q;
    if (p.side > 0.5) {
        float wf = mix(0.42, 1.0, clamp(p.wing_unfurl, 0.0, 1.0));
        vec2 qf = MON_PIVOT + mon_rot((q - MON_PIVOT) / wf, p.sweep - 0.06);
        vec2 qh = MON_PIVOT + mon_rot((q - MON_PIVOT) / wf, p.sweep - 0.30);
        d = min(mon_fore_sd(qf, v), mon_hind_sd(qh, v)) * wf;
    } else {
        float hind_omega = 0.871 * p.fore_omega - 0.491 * p.fore_alpha;
        float hind_alpha = 0.491 * p.fore_omega + 0.871 * p.fore_alpha;
        float sweep_extra = MON_FLEX * (1.0 - p.fold) * (0.062 * p.fore_omega - 0.032 * p.fore_alpha);
        float fore_sweep = mix(0.0, p.sweep - 0.06, p.fold);
        float hind_sweep = mix(sweep_extra, p.sweep - 0.30, p.fold);
        d = 1e3;
        [[dont_unroll]] for (int i = 0; i < 2; ++i) {
            float s = (i == 0) ? -1.0 : 1.0;
            MonWingProj25D pf = mon_project_wing_25d(q, s, p.fore_elev, p.fore_omega, p.fore_alpha, p.roll, p.pitch, p.fold, fore_sweep, true);
            if (pf.hit) {
                d = min(d, mon_fore_sd(pf.w, v) * max(pf.sp_mag, 0.25));
            }
            MonWingProj25D ph = mon_project_wing_25d(q, s, p.hind_elev, hind_omega, hind_alpha, p.roll, p.pitch, p.fold, hind_sweep, false);
            if (ph.hit) {
                d = min(d, mon_hind_sd(ph.w, v) * max(ph.sp_mag, 0.25));
            }
        }
        qb = vec2(q.x + 0.012 * sin(p.roll) * (1.0 - p.fold), q.y / max(cos(p.pitch * 0.65), 0.5));
    }
    float db = mon_sd_ellipse(qb - vec2(0.0, -0.20 * v.body), vec2(0.07, 0.48) * v.body);
    d = min(d, db);
    return max(cov, (1.0 - smoothstep(-blur, blur, d)) * p.bfly_alpha);
}

vec4 mon_shade_body_and_antennae(vec2 qb, MonPose p, float b, float aa, bool side) {
    vec4 c_body = vec4(0.0);
    // Body: head, thorax, abdomen with white dots and a soft cylindrical highlight
    float d_head = length(qb - vec2(0.0, 0.17 * b)) - 0.056 * b;
    float d_thx = mon_sd_ellipse(qb - vec2(0.0, 0.04 * b), vec2(0.078, 0.13) * b);
    float d_abd = mon_sd_ellipse(qb - vec2(0.0, -0.37 * b), vec2(0.054, 0.30) * b);
    float d_body = min(min(d_head, d_thx), d_abd);
    if (d_body < aa) {
        float cyl = clamp(1.0 - abs(qb.x) / (0.08 * b), 0.0, 1.0);
        vec3 bc = MON_BLACK + vec3(0.10, 0.09, 0.09) * cyl * cyl;
        if (min(d_head, d_thx) < 0.0) {
            float cell_sz = 0.040 * b;
            vec2 g = qb / cell_sz;
            vec2 gi = floor(g);
            vec2 gf = fract(g) - 0.5;
            float hh = mon_h(p.seed ^ 0x51u, uint(int(gi.x) + 64) * 131u + uint(int(gi.y) + 64));
            if (hh < 0.50) {
                float dd = (length(gf) - 0.22) * cell_sz;
                bc = mix(bc, vec3(0.96), 1.0 - smoothstep(-aa, aa, dd));
            }
        } else if (d_abd < 0.0) {
            float fy = (qb.y + 0.14 * b) / (0.065 * b);
            float ring = abs(fract(fy) - 0.5) * 0.065 * b;
            float side_x = abs(abs(qb.x) - 0.040 * b);
            float dd = length(vec2(side_x, ring)) - 0.010 * b;
            if (qb.y < -0.12 * b && qb.y > -0.62 * b) {
                bc = mix(bc, vec3(0.92), (1.0 - smoothstep(-aa, aa, dd)) * 0.85);
            }
        }
        c_body = mon_over(c_body, bc, 1.0 - smoothstep(-aa, aa, d_body));
    }

    // Clubbed antennae (continuous 3D rotation between top V-pair and profile pair)
    float d_ant;
    if (side) {
        vec2 a_base = vec2(0.018, 0.21 * b);
        vec2 t1 = vec2(0.17, 0.64 * b);
        vec2 t2 = vec2(0.08, 0.66 * b);
        d_ant = min(min(mon_seg(qb, a_base, t1), mon_seg(qb, a_base, t2)) - 0.0085,
                    min(length(qb - t1), length(qb - t2)) - 0.020);
    } else {
        float fold_s = clamp(p.fold * sin(p.roll), -1.0, 1.0);
        float pos_f = max(fold_s, 0.0);
        float neg_f = max(-fold_s, 0.0);
        vec2 base_r = vec2(0.018 * (1.0 - 2.0 * neg_f), 0.21 * b);
        vec2 tip_r = vec2(0.17 - 0.25 * neg_f, (0.62 + 0.02 * pos_f + 0.04 * neg_f) * b);
        vec2 base_l = vec2(-0.018 * (1.0 - 2.0 * pos_f), 0.21 * b);
        vec2 tip_l = vec2(-0.17 + 0.25 * pos_f, (0.62 + 0.02 * neg_f + 0.04 * pos_f) * b);
        d_ant = min(
            min(mon_seg(qb, base_r, tip_r), mon_seg(qb, base_l, tip_l)) - 0.0085,
            min(length(qb - tip_r), length(qb - tip_l)) - 0.020
        );
    }
    if (d_ant < aa) {
        float lw_a = 1.0 - smoothstep(-aa, aa, d_ant);
        c_body = mon_over(c_body, MON_BLACK, lw_a);
    }
    return c_body;
}

// Shades one butterfly in its local frame `q` (x = dorsal/right, y = head), returns premultiplied RGBA.
vec4 mon_shade(vec2 q, MonPose p, MonVar v, float aa, vec2 anchor_q) {
    vec4 acc = vec4(0.0);
    bool side = p.side > 0.5;
    float b = v.body;
    vec2 cq = q - anchor_q;  // y points to head (= up); chrysalis hangs below the anchor
    float g_chrys = clamp(p.chrys, 0.0, 1.0);
    float shell = 1e3;
    float shell_d = 1e3;

    // 0. Chrysalis / cocoon hanging from the icon bottom edge (closed jade -> maturing -> split open husk)
    if (g_chrys > 0.005) {
        float mature_t = clamp(p.chrys_stage, 0.0, 1.0);
        float open_t = clamp(p.chrys_stage - 1.0, 0.0, 1.0);
        float grow_fade = smoothstep(0.0, 0.25, g_chrys);
        float stalk = mon_seg(cq, vec2(0.0, 0.0), vec2(0.0, -0.10 * g_chrys)) - 0.012;
        vec2 cc = cq - vec2(0.0, -0.40 * g_chrys);
        vec2 shell_r = vec2(0.17, 0.30) * max(g_chrys, 0.08);
        shell = mon_sd_ellipse(cc, shell_r);
        float split_line = mix(-0.34, -0.17, open_t) * g_chrys;
        float split = cc.y - split_line + (0.05 * open_t * g_chrys) * sin(cc.x * 40.0 / max(g_chrys, 0.2));
        shell_d = (open_t > 0.001) ? max(shell, -split) : shell;
        if (shell_d < aa) {
            float rim = smoothstep(-0.06, 0.0, shell_d);
            float nx_c = clamp(cc.x / shell_r.x, -1.0, 1.0);
            float cyl_c = sqrt(max(1.0 - nx_c * nx_c, 0.0));
            float ny_c = clamp(cc.y / shell_r.y, -1.0, 1.0);
            vec3 jade_c = mix(vec3(0.17, 0.48, 0.34), vec3(0.50, 0.85, 0.63), cyl_c * 0.80 + 0.20 * (-ny_c * 0.5 + 0.5));
            float wing_glow = 0.5 + 0.5 * sin(cc.x * 34.0 + cc.y * 16.0);
            vec3 mature_c = mix(vec3(0.15, 0.17, 0.16), vec3(0.84, 0.40, 0.09), wing_glow * smoothstep(0.20, -0.25, ny_c) * cyl_c);
            vec3 closed_c = mix(jade_c, mature_c, mature_t * 0.84)
                + vec3(0.14, 0.18, 0.15) * (pow(cyl_c, 6.0) * (1.0 - 0.5 * mature_t));
            float crumple = 0.5 + 0.5 * sin(cc.x * 55.0 + cc.y * 21.0) * sin(cc.y * 37.0 - cc.x * 13.0);
            vec3 husk_c = mix(vec3(0.80, 0.86, 0.80), vec3(0.97, 0.98, 0.95), crumple * 0.6 + rim * 0.4);
            vec3 sc = mix(closed_c, husk_c, open_t);
            float gold = 0.0;
            float gs = max(g_chrys, 0.25);
            for (int g = -1; g <= 1; g += 2) {
                gold = max(gold, 1.0 - smoothstep(-aa, aa, length(cc - vec2(0.085 * float(g) * gs, 0.20 * gs)) - 0.014 * gs));
                gold = max(gold, 1.0 - smoothstep(-aa, aa, length(cc - vec2(0.06 * float(g) * gs, -0.05 * gs)) - 0.010 * gs));
            }
            sc = mix(sc, vec3(0.96, 0.78, 0.28), gold);
            float husk_a = 0.30 + 0.45 * rim + 0.25 * gold;
            float sa = mix(0.93, husk_a, open_t) * grow_fade * (1.0 - smoothstep(-aa, aa, shell_d));
            acc = mon_over(acc, sc, sa);
        }
        if (stalk < aa) {
            acc = mon_over(acc, MON_BLACK, grow_fade * (1.0 - smoothstep(-aa, aa, stalk)));
        }
    }

    if (p.bfly_alpha <= 0.002) {
        return acc;
    }

    // 1. Legs extending from thorax to grip the perch (or lower rim of the open chrysalis shell)
    vec4 bfly_acc = vec4(0.0);
    float leg_ext = clamp(p.legs, 0.0, 1.0);
    if (leg_ext > 0.015) {
        float dl = 1e3;
        float belly_s = (!side && p.roll < 0.0) ? -1.0 : 1.0;
        vec2 hips[3] = vec2[3](vec2(-0.05 * belly_s, 0.09 * b), vec2(-0.06 * belly_s, 0.03 * b), vec2(-0.05 * belly_s, -0.03 * b));
        vec2 grip = (g_chrys > 0.005) ? anchor_q + vec2(0.07 * belly_s, -0.60 * g_chrys) : anchor_q;
        for (int i = 0; i < 3; ++i) {
            vec2 target_foot = grip + vec2(0.0, (float(i) - 1.0) * 0.07);
            vec2 foot = mix(hips[i], target_foot, leg_ext);
            vec2 knee = mix(hips[i], foot, 0.5) + vec2(-0.06 * belly_s, 0.03 * (float(i) - 1.0)) * leg_ext;
            dl = min(dl, min(mon_seg(q, hips[i], knee), mon_seg(q, knee, foot)));
        }
        float lw = 0.010;
        if (dl < lw + aa) {
            float leg_a = (1.0 - smoothstep(lw - aa, lw + aa, dl)) * smoothstep(0.015, 0.20, leg_ext);
            bfly_acc = mon_over(bfly_acc, MON_BLACK, leg_a);
        }
    }

    // 2. Closed-wing side view (perched / normal hang / emerging from cocoon)
    if (side) {
        float wf = mix(0.42, 1.0, clamp(p.wing_unfurl, 0.0, 1.0));
        vec2 qf = MON_PIVOT + mon_rot((q - MON_PIVOT) / wf, p.sweep - 0.06);
        vec2 qh = MON_PIVOT + mon_rot((q - MON_PIVOT) / wf, p.sweep - 0.30);
        float dh = mon_hind_sd(qh, v) * wf;
        if (dh < aa) {
            vec3 c = mon_hind_color(qh, v, true, dh / wf, aa / wf, p.seed) * p.light;
            bfly_acc = mon_over(bfly_acc, c, 1.0 - smoothstep(-aa, aa, dh));
        }
        float df = mon_fore_sd(qf, v) * wf;
        if (df < aa) {
            vec3 c = mon_fore_color(qf, v, true, df / wf, aa / wf, p.seed) * p.light;
            bfly_acc = mon_over(bfly_acc, c, 1.0 - smoothstep(-aa, aa, df));
        }
        vec4 c_body = mon_shade_body_and_antennae(q, p, b, aa, true);
        vec4 bfly_comp = mon_premul_over(c_body, bfly_acc);
        float emerge_clip = 0.0;
        float clip_k = 1.0;
        if (g_chrys > 0.005) {
            emerge_clip = 1.0 - smoothstep(0.65, 0.95, p.wing_unfurl);
            float inside_cocoon = mix(
                1.0 - smoothstep(-aa, aa, shell),
                1.0,
                smoothstep(-0.46 * g_chrys, -0.60 * g_chrys, cq.y)
            );
            clip_k = mix(1.0, inside_cocoon, emerge_clip);
        }
        float vis_k = clamp(p.bfly_alpha * clip_k, 0.0, 1.0);
        bfly_comp *= vis_k;
        vec4 out_c = mon_premul_over(bfly_comp, acc);
        if (emerge_clip > 0.01 && shell_d < aa) {
            float veil_a = 0.34 * emerge_clip * (1.0 - smoothstep(-aa, aa, shell_d)) * bfly_comp.a;
            out_c = mon_over(out_c, vec3(0.90, 0.95, 0.90), veil_a);
        }
        return out_c;
    }

    // 3. Top-view & continuous 3D wing-folding evaluation in back-to-front roll order
    vec3 L = normalize(vec3(dot(-MON_SHADOW_DIR, p.dorsal), dot(-MON_SHADOW_DIR, p.head), 1.25));
    float hind_omega = 0.871 * p.fore_omega - 0.491 * p.fore_alpha;
    float hind_alpha = 0.491 * p.fore_omega + 0.871 * p.fore_alpha;
    float sweep_extra = MON_FLEX * (1.0 - p.fold) * (0.062 * p.fore_omega - 0.032 * p.fore_alpha);
    float fore_sweep = mix(0.0, p.sweep - 0.06, p.fold);
    float hind_sweep = mix(sweep_extra, p.sweep - 0.30, p.fold);

    float far_sgn = (p.roll >= 0.0) ? 1.0 : -1.0;
    vec4 c_far = vec4(0.0);
    vec4 c_near = vec4(0.0);
    float z_near = 0.0;
    float wx_near = MON_X_HINGE;
    [[dont_unroll]] for (int side_idx = 0; side_idx < 2; ++side_idx) {
        float sgn = (side_idx == 0) ? far_sgn : -far_sgn;
        float z_tmp;
        float wx_tmp;
        vec4 c_tmp = mon_eval_wing_side_25d(q, sgn, p, v, aa, hind_omega, hind_alpha, fore_sweep, hind_sweep, L, z_tmp, wx_tmp);
        if (side_idx == 0) {
            c_far = c_tmp * (1.0 - smoothstep(0.86, 0.98, p.fold));
        } else {
            c_near = c_tmp;
            z_near = z_tmp;
            wx_near = wx_tmp;
        }
    }

    vec2 qb = vec2(q.x + 0.012 * sin(p.roll) * (1.0 - p.fold), q.y / max(cos(p.pitch * 0.65), 0.5));
    vec4 c_body = mon_shade_body_and_antennae(qb, p, b, aa, false);
    float over_body = smoothstep(0.22, 0.44, z_near) * smoothstep(0.04, 0.16, wx_near - MON_X_HINGE) * (1.0 - p.fold);
    vec4 top_comp = mix(
        mon_premul_over(c_body, mon_premul_over(c_near, c_far)),
        mon_premul_over(c_near, mon_premul_over(c_body, c_far)),
        over_body
    );
    vec4 full_comp = mon_premul_over(top_comp, bfly_acc);
    return mon_premul_over(full_comp, acc);
}

vec4 mon_render_pose(vec2 px, MonPose p, float irreg, float eff_int) {
    if (p.alpha <= 0.003) {
        return vec4(0.0);
    }
    vec2 d = px - p.pos;
    float S = max(p.scale, 1.0);
    float reach = S * ((p.chrys > 0.005) ? 2.1 : 1.60) + length(p.shadow_off) + 4.0;
    if (dot(d, d) > reach * reach) {
        return vec4(0.0);
    }
    MonVar v = mon_variation(p.seed, irreg);
    float aa = mix(2.4, 0.9, p.z) / (S * max(pc.pixel_scale, 1.0));
    vec2 q = vec2(dot(d, p.dorsal), dot(d, p.head)) / S;
    vec2 anchor_q = vec2(dot(p.anchor - p.pos, p.dorsal), dot(p.anchor - p.pos, p.head)) / S;

    vec4 body = mon_shade(q, p, v, aa, anchor_q);

    // Depth: farther butterflies are smaller (via scale), softer, slightly hazier and more translucent
    vec3 rgb = (body.a > 1e-4) ? body.rgb / body.a : vec3(0.0);
    float lum = dot(rgb, vec3(0.299, 0.587, 0.114));
    rgb = mix(rgb, vec3(lum), (1.0 - p.z) * 0.28);
    rgb *= mix(0.60, 1.10, eff_int);
    float a_mul = mix(0.50, 1.0, eff_int) * mix(0.66, 1.0, p.z) * p.alpha;
    vec4 res = vec4(rgb * body.a * a_mul, body.a * a_mul);

    if (p.shadow > 0.003 && res.a < 0.995) {
        vec2 ds = d - p.shadow_off;
        vec2 qs = vec2(dot(ds, p.dorsal), dot(ds, p.head)) / S;
        vec2 anchor_qs = vec2(
            dot((p.anchor - p.pos) - p.shadow_off, p.dorsal),
            dot((p.anchor - p.pos) - p.shadow_off, p.head)
        ) / S;
        float blur = 0.04 + length(p.shadow_off) / S * 0.18;
        float sil = mon_silhouette(qs, p, v, blur, anchor_qs);
        float sa = sil * p.shadow * mix(0.55, 1.0, eff_int) * p.alpha;
        res = vec4(res.rgb + vec3(0.01, 0.008, 0.02) * sa * (1.0 - res.a), res.a + sa * (1.0 - res.a));
    }
    return res;
}

MonPose mon_unpack_pose(SdfInstance d) {
    MonPose p;
    p.pos = d.corner_radii.xy;
    p.head = d.corner_radii.zw;
    p.dorsal = d.fill_color_start.xy;
    p.scale = d.fill_color_start.z;
    p.fore_elev = d.fill_color_start.w;
    p.z = d.fill_color_end.z;
    p.alpha = d.fill_color_end.w;
    p.chrys = d.border_color.y;
    p.legs = d.border_color.z;
    p.seed = uint(d.border_color.w + 0.5);
    p.anchor = d.shadow_color.xy;
    p.shadow = d.shadow_color.z;
    p.shadow_off = MON_SHADOW_DIR * d.shadow_color.w;
    if (d.fill_color_end.x > 1.5) {
        p.side = 1.0;
        p.fold = 1.0;
        p.sweep = d.fill_color_end.y;
        p.hind_elev = 0.0;
        p.light = d.border_color.x;
        p.fore_omega = 0.0;
        if (p.chrys > 0.005) {
            p.chrys_stage = d.params.x;
            p.wing_unfurl = d.params.y;
            p.bfly_alpha = d.params.z;
        } else {
            p.chrys_stage = 0.0;
            p.wing_unfurl = 1.0;
            p.bfly_alpha = 1.0;
        }
        p.fore_alpha = 0.0;
        p.roll = 0.0;
        p.pitch = 0.0;
    } else {
        p.side = 0.0;
        p.fold = clamp(d.fill_color_end.x, 0.0, 1.0);
        p.hind_elev = d.fill_color_end.y;
        p.fore_omega = d.border_color.x;
        p.light = 1.0;
        p.chrys_stage = 0.0;
        p.wing_unfurl = 1.0;
        p.bfly_alpha = 1.0;
        p.fore_alpha = d.params.x - 2.0;
        p.roll = d.params.y - 2.0;
        float sw_q = floor(d.params.z * 0.25);
        p.pitch = (d.params.z - sw_q * 4.0) - 1.0;
        p.sweep = sw_q * (1.0 / 2048.0);
    }
    return p;
}

vec4 evaluate_global_monarchs(vec2 screen_px, uint self_idx, vec4 count_and_magic, float intensity, float irreg_in) {
    if (abs(count_and_magic.y - MON_POSE_MAGIC) > 0.01) {
        return vec4(0.0);
    }
    int n = min(int(count_and_magic.x + 0.5), min(MON_MAX_POSES, int(self_idx)));
    float eff_int = clamp(intensity, 0.12, 1.0);
    float irreg = clamp(irreg_in, 0.0, 1.0);
    vec4 acc = vec4(0.0);
    [[dont_unroll]] for (int j = 0; j < n; ++j) {
        SdfInstance d = u_instances.instances[self_idx - uint(n) + uint(j)];
        // Cheap bounding-circle cull before unpacking & shading
        vec2 dp = screen_px - d.corner_radii.xy;
        float reach = d.fill_color_start.z * ((d.border_color.y > 0.005) ? 2.1 : 1.60) + d.shadow_color.w + 4.0;
        if (dot(dp, dp) > reach * reach) {
            continue;
        }
        vec4 c = mon_render_pose(screen_px, mon_unpack_pose(d), irreg, eff_int);
        acc = c + acc * (1.0 - c.a);
    }
    if (acc.a <= 0.002) {
        return vec4(0.0);
    }
    return vec4(clamp(acc.rgb / acc.a, 0.0, 1.0), clamp(acc.a, 0.0, 1.0));
}
