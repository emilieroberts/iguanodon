// Copyright 2026 Emilie Roberts
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
//
// SPDX-License-Identifier: Apache-2.0

//! CPU reference mirror of the `GlobalMonarchButterflies` (`mat == 22`) material in
//! `shaders/sdf_uber.frag`.
//!
//! Up to [`MAX_SLOTS`] depth-layered monarch butterflies fly in from any screen edge
//! (biased to enter from the left and to leave upward off the top), alternate flapping
//! with glides, and occasionally pause: basking open-winged on the glass or on an app
//! icon, perching closed-winged on an icon's top edge, or hanging beneath an icon,
//! sometimes from a freshly eclosed empty chrysalis.
//!
//! The flight simulation (life cycles, flight paths, wing beats and icon perch selection) runs
//! once per frame on the CPU: [`pose_instances`] packs one zero-area "pose data"
//! [`SdfPrimitiveInstance`] per visible butterfly, to be placed immediately before the overlay
//! instance, whose `shadow_color` must then be `[pose_count, POSE_MAGIC, 0, 0]`. The fragment
//! shader only shades the pixels near each pose. [`evaluate_global_monarchs`] is the matching
//! CPU reference used by the software fallback and unit tests.

use crate::{SdfPrimitiveInstance, ShaderMaterialId};

/// Maximum number of simultaneously simulated butterflies (density = 100%).
pub const MAX_SLOTS: usize = 14;
/// Maximum number of pose records (each butterfly may cross-fade between two poses).
pub const MAX_POSES: usize = MAX_SLOTS * 2;
/// Marker stored in the overlay instance's `shadow_color.y` when pose records precede it.
pub const POSE_MAGIC: f32 = 22.0;
/// Unit direction of the soft drop shadow cast by every butterfly.
const SHADOW_DIR: V2 = V2(0.48, 0.877);

const BLACK: V3 = V3(0.045, 0.034, 0.032);
const FW_ROOT: V2 = V2(0.05, 0.10);
const HW_ROOT: V2 = V2(0.04, -0.02);
const PIVOT: V2 = V2(0.05, 0.06);
const TAU: f32 = std::f32::consts::TAU;
const PI: f32 = std::f32::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct V2(f32, f32);

impl V2 {
    #[inline]
    fn add(self, o: V2) -> V2 {
        V2(self.0 + o.0, self.1 + o.1)
    }
    #[inline]
    fn sub(self, o: V2) -> V2 {
        V2(self.0 - o.0, self.1 - o.1)
    }
    #[inline]
    fn mul(self, k: f32) -> V2 {
        V2(self.0 * k, self.1 * k)
    }
    #[inline]
    fn mulv(self, o: V2) -> V2 {
        V2(self.0 * o.0, self.1 * o.1)
    }
    #[inline]
    fn divv(self, o: V2) -> V2 {
        V2(self.0 / o.0, self.1 / o.1)
    }
    #[inline]
    fn dot(self, o: V2) -> f32 {
        self.0 * o.0 + self.1 * o.1
    }
    #[inline]
    fn len(self) -> f32 {
        self.dot(self).sqrt()
    }
    #[inline]
    fn neg(self) -> V2 {
        V2(-self.0, -self.1)
    }
    #[inline]
    fn mix(self, o: V2, t: f32) -> V2 {
        V2(mix(self.0, o.0, t), mix(self.1, o.1, t))
    }
    #[inline]
    fn norm(self) -> V2 {
        let l = self.len();
        if l > 0.0 {
            self.mul(1.0 / l)
        } else {
            self
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct V3(f32, f32, f32);

impl V3 {
    #[inline]
    fn mix(self, o: V3, t: f32) -> V3 {
        V3(
            mix(self.0, o.0, t),
            mix(self.1, o.1, t),
            mix(self.2, o.2, t),
        )
    }
    #[inline]
    fn mul(self, k: f32) -> V3 {
        V3(self.0 * k, self.1 * k, self.2 * k)
    }
    #[inline]
    fn add(self, o: V3) -> V3 {
        V3(self.0 + o.0, self.1 + o.1, self.2 + o.2)
    }
}

/// Premultiplied RGBA accumulator.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct V4(f32, f32, f32, f32);

#[inline]
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn fract(x: f32) -> f32 {
    x - x.floor()
}

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn sign(x: f32) -> f32 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

#[inline]
fn rot(p: V2, a: f32) -> V2 {
    let (s, c) = a.sin_cos();
    V2(c * p.0 - s * p.1, s * p.0 + c * p.1)
}

#[inline]
fn over(dst: V4, rgb: V3, a: f32) -> V4 {
    V4(
        rgb.0 * a + dst.0 * (1.0 - a),
        rgb.1 * a + dst.1 * (1.0 - a),
        rgb.2 * a + dst.2 * (1.0 - a),
        a + dst.3 * (1.0 - a),
    )
}

// ---------------------------------------------------------------------------
// Hashes (bit-identical with `mon_hash_u` / `mon_h` in the GLSL) & life cycle
// ---------------------------------------------------------------------------

#[inline]
pub fn hash_u(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

/// Uniform hash in `[0, 1]` of two integers.
#[inline]
pub fn hash01(a: u32, b: u32) -> f32 {
    (hash_u(
        a.wrapping_mul(0x9e37_79b9)
            .wrapping_add(hash_u(b ^ 0x632b_e5ab)),
    ) & 0x00ff_ffff) as f32
        * (1.0 / 16_777_215.0)
}

/// Number of active butterflies for a normalized density in `[0, 1]`.
#[inline]
pub fn active_slots(dens: f32) -> usize {
    (mix(2.0, MAX_SLOTS as f32, dens.clamp(0.0, 1.0)) + 0.5).floor() as usize
}

#[inline]
fn period(slot: u32) -> f32 {
    mix(19.0, 31.0, hash01(slot, 7))
}

/// Returns `(cycle_index, phase_in_cycle)` for a butterfly slot at time `t`.
#[inline]
pub fn cycle(slot: u32, t: f32) -> (u32, f32) {
    let x = t.max(0.0) / period(slot) + hash01(slot, 11) + slot as f32 * 0.37;
    (x.floor() as u32, fract(x))
}

#[inline]
pub fn cycle_key(slot: u32, cyc: u32) -> u32 {
    hash_u(
        slot.wrapping_mul(7919)
            .wrapping_add(cyc.wrapping_mul(104_729))
            .wrapping_add(17),
    )
}

#[inline]
pub fn cycle_perches(key: u32) -> bool {
    hash01(key, 1) >= 0.22
}

#[inline]
pub fn cycle_wants_icon(key: u32) -> bool {
    cycle_perches(key) && hash01(key, 2) < 0.64
}

/// Normalizes the raw density slider (`0.10..1.0`) exactly like the shader.
#[inline]
pub fn normalized_density(density_in: f32) -> f32 {
    ((density_in - 0.10) / 0.90).clamp(0.0, 1.0)
}

/// For every slot that wants to land on an icon during its current life cycle, picks a visible,
/// unrotated `IconAtlas` instance among `instances_below` (everything drawn beneath the overlay)
/// by consistent hashing of the icon's atlas UV, so a butterfly keeps "its" icon while icons move,
/// appear or disappear. Returns the chosen icon rects (screen px).
pub fn select_perches(
    instances_below: &[SdfPrimitiveInstance],
    overlay_rect: [f32; 4],
    density_in: f32,
    t: f32,
) -> [Option<[f32; 4]>; MAX_SLOTS] {
    let mut out = [None; MAX_SLOTS];
    let n = active_slots(normalized_density(density_in));
    let mut target = [-1.0_f32; MAX_SLOTS];
    let mut best = [2.0_f32; MAX_SLOTS];
    let mut any = false;
    for (i, tg) in target.iter_mut().enumerate().take(n) {
        let (cyc, _) = cycle(i as u32, t);
        let key = cycle_key(i as u32, cyc);
        if cycle_wants_icon(key) {
            *tg = hash01(key, 3);
            any = true;
        }
    }
    if !any {
        return out;
    }
    let area = overlay_rect;
    for o in instances_below.iter().rev() {
        let raw = (o.params[3] + 0.001).floor();
        let o_rot = o.params[3] - raw;
        if (raw as u32) % 100 != ShaderMaterialId::IconAtlas as u32
            || (o_rot > 0.01 && o_rot < 0.99)
        {
            continue;
        }
        if o.fill_color_start[3] < 0.5 || o.rect[2] < 20.0 || o.rect[3] < 20.0 {
            continue;
        }
        let cx = o.rect[0] + 0.5 * o.rect[2];
        let cy = o.rect[1] + 0.5 * o.rect[3];
        if cx < area[0] || cy < area[1] || cx > area[0] + area[2] || cy > area[1] + area[3] {
            continue;
        }
        let cr = o.clip_rect;
        if cx < cr[0] || cy < cr[1] || cx > cr[0] + cr[2] || cy > cr[1] + cr[3] {
            continue;
        }
        let icon_key = hash01(
            o.corner_radii[0].to_bits() ^ 0x2545_f491,
            o.corner_radii[1].to_bits(),
        );
        for i in 0..MAX_SLOTS {
            if target[i] < 0.0 {
                continue;
            }
            let dd = fract(icon_key - target[i] + 1.0);
            if dd < best[i] {
                best[i] = dd;
                out[i] = Some(o.rect);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Geometry
// ---------------------------------------------------------------------------

fn sd_tri(p: V2, p0: V2, p1: V2, p2: V2) -> f32 {
    let e0 = p1.sub(p0);
    let e1 = p2.sub(p1);
    let e2 = p0.sub(p2);
    let v0 = p.sub(p0);
    let v1 = p.sub(p1);
    let v2 = p.sub(p2);
    let pq0 = v0.sub(e0.mul((v0.dot(e0) / e0.dot(e0)).clamp(0.0, 1.0)));
    let pq1 = v1.sub(e1.mul((v1.dot(e1) / e1.dot(e1)).clamp(0.0, 1.0)));
    let pq2 = v2.sub(e2.mul((v2.dot(e2) / e2.dot(e2)).clamp(0.0, 1.0)));
    let s = sign(e0.0 * e2.1 - e0.1 * e2.0);
    let a = (pq0.dot(pq0), s * (v0.0 * e0.1 - v0.1 * e0.0));
    let b = (pq1.dot(pq1), s * (v1.0 * e1.1 - v1.1 * e1.0));
    let c = (pq2.dot(pq2), s * (v2.0 * e2.1 - v2.1 * e2.0));
    let dx = a.0.min(b.0).min(c.0);
    let dy = a.1.min(b.1).min(c.1);
    -dx.sqrt() * sign(dy)
}

fn sd_ellipse(p: V2, r: V2) -> f32 {
    let k0 = p.divv(r).len();
    let k1 = p.divv(r.mulv(r)).len();
    if k1 < 1e-5 {
        -r.0.min(r.1)
    } else {
        k0 * (k0 - 1.0) / k1
    }
}

#[inline]
fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
    mix(b, a, h) - k * h * (1.0 - h)
}

#[inline]
fn seg(p: V2, a: V2, b: V2) -> f32 {
    let pa = p.sub(a);
    let ba = b.sub(a);
    let h = (pa.dot(ba) / ba.dot(ba).max(1e-6)).clamp(0.0, 1.0);
    pa.sub(ba.mul(h)).len()
}

#[derive(Debug, Clone, Copy)]
struct Var {
    apex: V2,
    tornus: V2,
    hw: f32,
    body: f32,
    spot_p: f32,
    hue: f32,
    vein: f32,
    band: f32,
    male: bool,
}

fn variation(seed: u32, irreg: f32) -> Var {
    let fl = 1.0 + (hash01(seed, 31) - 0.5) * 0.20 * irreg;
    Var {
        apex: V2(1.00, 0.02)
            .add(
                V2(hash01(seed, 32) - 0.5, hash01(seed, 33) - 0.5)
                    .mulv(V2(0.12, 0.24))
                    .mul(irreg),
            )
            .mul(fl),
        tornus: V2(0.62, -0.40)
            .add(
                V2(hash01(seed, 34) - 0.5, hash01(seed, 35) - 0.5)
                    .mulv(V2(0.14, 0.12))
                    .mul(irreg),
            )
            .mul(fl),
        hw: 1.0 + (hash01(seed, 36) - 0.5) * 0.30 * irreg,
        body: 1.0 + (hash01(seed, 37) - 0.5) * 0.70 * irreg,
        spot_p: (0.95 - hash01(seed, 38) * 0.85 * irreg).clamp(0.10, 1.0),
        hue: (hash01(seed, 39) - 0.5) * irreg,
        vein: 0.013 * (1.0 + (hash01(seed, 40) - 0.5) * 0.9 * irreg),
        band: 0.082 * (1.0 + (hash01(seed, 41) - 0.5) * 0.6 * irreg),
        male: hash01(seed, 42) < 0.5,
    }
}

fn fore_sd(q: V2, v: &Var) -> f32 {
    sd_tri(q, FW_ROOT, v.apex, v.tornus) - 0.035
}

fn hind_sd(q: V2, v: &Var) -> f32 {
    let c = V2(0.31, -0.44).mul(v.hw);
    let de = sd_ellipse(rot(q.sub(c), 0.30), V2(0.30, 0.37).mul(v.hw));
    let dt = sd_tri(
        q,
        V2(0.03, 0.06),
        V2(0.50, -0.10).mul(v.hw),
        V2(0.07, -0.62).mul(v.hw),
    );
    smin(de, dt, 0.07)
}

fn orange(rn: f32, hue: f32, under: bool, fore: bool) -> V3 {
    let deep = V3(0.92, 0.35 + 0.11 * hue, 0.03);
    let lite = V3(1.00, 0.62 + 0.12 * hue, 0.15 + 0.05 * hue);
    let mut c = deep.mix(lite, smoothstep(0.10, 1.0, rn));
    if under {
        let tan_c = V3(0.97, 0.74 + 0.06 * hue, 0.43);
        c = c.mix(tan_c, if fore { 0.22 } else { 0.80 });
    }
    c
}

fn dot_rows(s: f32, u: f32, band: f32, aa: f32, spot_p: f32, seed: u32, wing: u32) -> f32 {
    let mut m = 0.0_f32;
    let sp1 = 0.046;
    let cell1 = (s / sp1).floor();
    if hash01(
        seed ^ wing.wrapping_mul(977),
        ((cell1 as i32 + 4096) as u32).wrapping_mul(2),
    ) < spot_p
    {
        let dd = V2(s - (cell1 + 0.5) * sp1, u - band * 0.30).len() - 0.0135;
        m = m.max(1.0 - smoothstep(-aa, aa, dd));
    }
    let sp2 = 0.062;
    let cell2 = (s / sp2 + 0.5).floor();
    if hash01(
        seed ^ wing.wrapping_mul(977).wrapping_add(31),
        ((cell2 as i32 + 4096) as u32)
            .wrapping_mul(2)
            .wrapping_add(1),
    ) < spot_p
    {
        let dd = V2((s - cell2 * sp2) * 0.9, u - band * 0.70).len() - 0.018;
        m = m.max(1.0 - smoothstep(-aa, aa, dd));
    }
    m
}

const WHITE_DOT: V3 = V3(0.97, 0.96, 0.92);

fn hind_color(q: V2, v: &Var, under: bool, d: f32, aa: f32, seed: u32) -> V3 {
    let rq = q.sub(HW_ROOT);
    let r = rq.len();
    let a = rq.1.atan2(rq.0);
    const A0: f32 = -1.52;
    const A1: f32 = -0.17;
    let an = ((a - A0) / (A1 - A0)).clamp(0.0, 1.0);
    let r_edge = 0.78 * v.hw;
    let rn = r / r_edge;
    let mut c = orange(rn, v.hue, under, false);

    let an_c = an + 0.04 * (rn * 4.0).sin();
    let da = A1 - A0;
    let cell = 0.44;
    let mut vd = 1e3_f32;
    if rn > cell - 0.02 {
        let k = (an_c * 7.0 + 0.5).floor().clamp(1.0, 6.0);
        vd = (an_c - k / 7.0).abs() * da * r;
    }
    vd = vd.min((an_c - 0.28).abs() * da * r);
    vd = vd.min((an_c - 0.72).abs() * da * r);
    if an_c > 0.28 && an_c < 0.72 {
        vd = vd.min((rn - cell).abs() * r_edge);
    }
    let vw = v.vein * (0.80 + 0.5 * (1.0 - rn.clamp(0.0, 1.0))) * if v.male { 0.80 } else { 1.10 };
    let vein = 1.0 - smoothstep(vw - aa, vw + aa, vd);
    if under {
        c = c.mix(
            V3(1.0, 0.93, 0.78),
            0.55 * (1.0 - smoothstep(vw + aa, vw * 2.2 + aa, vd)),
        );
    }
    c = c.mix(BLACK, vein);

    if v.male && !under {
        let ang = A0 + da * (2.0 / 7.0);
        let sp = HW_ROOT.add(V2(ang.cos(), ang.sin()).mul(0.58 * r_edge));
        let ds = rot(q.sub(sp), -ang).divv(V2(1.0, 0.55)).len() - 0.026;
        c = c.mix(BLACK, 1.0 - smoothstep(-aa, aa, ds));
    }

    let band = v.band * 1.15;
    let u = -d;
    c = c.mix(BLACK, 1.0 - smoothstep(band - aa, band + aa, u));
    if u < band + aa && r > 0.30 {
        let ec = rot(q.sub(V2(0.31, -0.44).mul(v.hw)), 0.30);
        let s = (ec.1.atan2(ec.0) + PI) * 0.33;
        let dots = dot_rows(s, u, band, aa, v.spot_p, seed, 2);
        c = c.mix(WHITE_DOT, dots);
    }
    c
}

fn fore_color(q: V2, v: &Var, under: bool, d: f32, aa: f32, seed: u32) -> V3 {
    let ca = v.apex.sub(FW_ROOT);
    let ct = v.tornus.sub(FW_ROOT);
    let rq = q.sub(FW_ROOT);
    let r = rq.len();
    let a = rq.1.atan2(rq.0);
    let a_ap = ca.1.atan2(ca.0);
    let a_to = ct.1.atan2(ct.0);
    let da = a_ap - a_to;
    let an = ((a_ap - a) / da).clamp(0.0, 1.0);
    let r_edge = mix(ca.len(), ct.len(), an);
    let rn = r / r_edge.max(1e-3);
    let t_ap = (rq.dot(ca) / ca.dot(ca)).clamp(0.0, 1.2);
    let mut c = orange(rn, v.hue, under, true);

    let an_c = an + 0.05 * (rn * 3.0).sin();
    let cell = 0.52;
    let mut vd = 1e3_f32;
    if rn > cell - 0.02 {
        let k = (an_c * 6.0 + 0.5).floor().clamp(1.0, 5.0);
        vd = (an_c - k / 6.0).abs() * da * r;
    }
    vd = vd.min((an_c - 0.17).abs() * da * r);
    vd = vd.min((an_c - 0.66).abs() * da * r);
    if an_c > 0.17 && an_c < 0.66 {
        vd = vd.min((rn - cell).abs() * r_edge);
    }
    let vw = v.vein * (0.80 + 0.5 * (1.0 - rn.clamp(0.0, 1.0))) * if v.male { 0.85 } else { 1.10 };
    let vein = 1.0 - smoothstep(vw - aa, vw + aa, vd);
    if under {
        c = c.mix(
            V3(1.0, 0.92, 0.76),
            0.45 * (1.0 - smoothstep(vw + aa, vw * 2.2 + aa, vd)),
        );
    }
    c = c.mix(BLACK, vein);

    let apex_zone = smoothstep(0.62, 1.0, t_ap) * (1.0 - smoothstep(0.15, 0.62, an));
    let band = v.band * (1.0 + 1.25 * apex_zone);
    let u = -d;
    c = c.mix(BLACK, 1.0 - smoothstep(band - aa, band + aa, u));

    for j in 0..4 {
        if j == 3 && hash01(seed, 51) > v.spot_p {
            break;
        }
        let jf = j as f32;
        let m = v.apex.mix(v.tornus, 0.07 + 0.12 * jf);
        let cj = m.add(FW_ROOT.sub(m).norm().mul(0.135 + 0.018 * jf));
        let dj = q.sub(cj).len() - (0.027 - 0.003 * jf);
        let sc = if j < 2 {
            V3(1.0, 0.78, 0.42)
        } else {
            WHITE_DOT
        };
        c = c.mix(sc, 1.0 - smoothstep(-aa, aa, dj));
    }

    let om = v.tornus.sub(v.apex);
    let l = om.len();
    let od = om.mul(1.0 / l.max(1e-4));
    let mut n_in = V2(-od.1, od.0);
    if FW_ROOT.sub(v.apex).dot(n_in) < 0.0 {
        n_in = n_in.neg();
    }
    let s = q.sub(v.apex).dot(od);
    let u_m = q.sub(v.apex).dot(n_in) + 0.035;
    if s > -0.01 && s < l + 0.02 && u_m < v.band + aa {
        let dots = dot_rows(s + 0.02, u_m, v.band, aa, v.spot_p, seed, 1);
        c = c.mix(WHITE_DOT, dots);
    }
    if t_ap > 0.55 && u < v.band * 0.6 {
        let sc_c = t_ap * ca.len();
        let cc = (sc_c / 0.05).floor();
        let dd = V2(sc_c - (cc + 0.5) * 0.05, u - v.band * 0.32).len() - 0.011;
        if hash01(seed ^ 0x77, (cc as i32 + 512) as u32) < v.spot_p {
            c = c.mix(WHITE_DOT, 1.0 - smoothstep(-aa, aa, dd));
        }
    }
    c
}

// ---------------------------------------------------------------------------
// Poses
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct Pose {
    pos: V2,
    head: V2,
    dorsal: V2,
    scale: f32,
    span: f32,
    side: bool,
    sweep: f32,
    z: f32,
    alpha: f32,
    light: f32,
    chrys: bool,
    legs: bool,
    anchor: V2,
    shadow: f32,
    shadow_off: V2,
    seed: u32,
}

impl Pose {
    fn blank(seed: u32) -> Self {
        Self {
            pos: V2(0.0, 0.0),
            head: V2(0.0, -1.0),
            dorsal: V2(1.0, 0.0),
            scale: 1.0,
            span: 1.0,
            side: false,
            sweep: 0.0,
            z: 0.5,
            alpha: 1.0,
            light: 1.0,
            chrys: false,
            legs: false,
            anchor: V2(0.0, 0.0),
            shadow: 0.0,
            shadow_off: V2(0.0, 0.0),
            // 24-bit so the seed survives the round trip through an `f32` pose record
            seed: seed & 0x00ff_ffff,
        }
    }

    fn set_top_frame(&mut self, head: V2) {
        self.head = head;
        self.dorsal = V2(-head.1, head.0);
    }

    fn set_flight_shadow(&mut self) {
        let dz = (self.z - 0.74).abs();
        self.shadow = 0.26 * (-dz * 3.5).exp();
        self.shadow_off = SHADOW_DIR.mul(0.46 * self.scale * (0.35 + 2.6 * dz));
    }
}

fn silhouette(q: V2, p: &Pose, v: &Var, blur: f32) -> f32 {
    let mut d = if p.side {
        let qf = PIVOT.add(rot(q.sub(PIVOT), p.sweep - 0.06));
        let qh = PIVOT.add(rot(q.sub(PIVOT), p.sweep - 0.30));
        fore_sd(qf, v).min(hind_sd(qh, v))
    } else {
        let sp = p.span.max(0.07);
        let qw = V2(q.0.abs() / sp, q.1);
        fore_sd(qw, v).min(hind_sd(qw, v)) * sp.max(0.25)
    };
    let db = sd_ellipse(q.sub(V2(0.0, -0.20 * v.body)), V2(0.07, 0.48).mul(v.body));
    d = d.min(db);
    1.0 - smoothstep(-blur, blur, d)
}

fn shade(q: V2, p: &Pose, v: &Var, aa: f32, anchor_q: V2) -> V4 {
    let mut acc = V4::default();
    let b = v.body;

    if p.chrys {
        let cq = q.sub(anchor_q);
        let stalk = seg(cq, V2(0.0, 0.0), V2(0.0, -0.10)) - 0.012;
        let cc = cq.sub(V2(0.0, -0.40));
        let shell = sd_ellipse(cc, V2(0.17, 0.30));
        let split = cc.1 + 0.17 + 0.05 * (cc.0 * 40.0).sin();
        let shell_d = shell.max(-split);
        if shell_d < aa {
            let rim = smoothstep(-0.06, 0.0, shell_d);
            let crumple =
                0.5 + 0.5 * (cc.0 * 55.0 + cc.1 * 21.0).sin() * (cc.1 * 37.0 - cc.0 * 13.0).sin();
            let mut sc = V3(0.80, 0.86, 0.80).mix(V3(0.97, 0.98, 0.95), crumple * 0.6 + rim * 0.4);
            let mut gold = 0.0_f32;
            for g in [-1.0_f32, 1.0] {
                gold =
                    gold.max(1.0 - smoothstep(-aa, aa, cc.sub(V2(0.085 * g, 0.20)).len() - 0.014));
                gold =
                    gold.max(1.0 - smoothstep(-aa, aa, cc.sub(V2(0.06 * g, -0.05)).len() - 0.010));
            }
            sc = sc.mix(V3(0.96, 0.78, 0.28), gold);
            let sa = (0.30 + 0.45 * rim + 0.25 * gold) * (1.0 - smoothstep(-aa, aa, shell_d));
            acc = over(acc, sc, sa);
        }
        if stalk < aa {
            acc = over(acc, BLACK, 1.0 - smoothstep(-aa, aa, stalk));
        }
    }

    if p.legs {
        let hips = [
            V2(-0.05, 0.09 * b),
            V2(-0.06, 0.03 * b),
            V2(-0.05, -0.03 * b),
        ];
        let grip = if p.chrys {
            anchor_q.add(V2(0.07, -0.60))
        } else {
            anchor_q
        };
        let mut dl = 1e3_f32;
        for (i, hip) in hips.iter().enumerate() {
            let fi = i as f32 - 1.0;
            let foot = grip.add(V2(0.0, fi * 0.07));
            let knee = hip.mix(foot, 0.5).add(V2(-0.06, 0.03 * fi));
            dl = dl.min(seg(q, *hip, knee).min(seg(q, knee, foot)));
        }
        let lw = 0.010;
        if dl < lw + aa {
            acc = over(acc, BLACK, 1.0 - smoothstep(lw - aa, lw + aa, dl));
        }
    }

    let (qf, qh, aw) = if p.side {
        (
            PIVOT.add(rot(q.sub(PIVOT), p.sweep - 0.06)),
            PIVOT.add(rot(q.sub(PIVOT), p.sweep - 0.30)),
            aa,
        )
    } else {
        let sp = p.span.max(0.07);
        let qw = V2(q.0.abs() / sp, q.1);
        (qw, qw, aa / sp.max(0.18))
    };
    let dh = hind_sd(qh, v);
    if dh < aw {
        let c = hind_color(qh, v, p.side, dh, aw, p.seed).mul(p.light);
        acc = over(acc, c, 1.0 - smoothstep(-aw, aw, dh));
    }
    let df = fore_sd(qf, v);
    if df < aw {
        let c = fore_color(qf, v, p.side, df, aw, p.seed).mul(p.light);
        acc = over(acc, c, 1.0 - smoothstep(-aw, aw, df));
    }

    let d_head = q.sub(V2(0.0, 0.17 * b)).len() - 0.056 * b;
    let d_thx = sd_ellipse(q.sub(V2(0.0, 0.04 * b)), V2(0.078, 0.13).mul(b));
    let d_abd = sd_ellipse(q.sub(V2(0.0, -0.37 * b)), V2(0.054, 0.30).mul(b));
    let d_body = d_head.min(d_thx).min(d_abd);
    if d_body < aa {
        let cyl = (1.0 - q.0.abs() / (0.08 * b)).clamp(0.0, 1.0);
        let mut bc = BLACK.add(V3(0.10, 0.09, 0.09).mul(cyl * cyl));
        if d_head.min(d_thx) < 0.0 {
            let cell_sz = 0.040 * b;
            let g = q.mul(1.0 / cell_sz);
            let gi = V2(g.0.floor(), g.1.floor());
            let gf = V2(fract(g.0) - 0.5, fract(g.1) - 0.5);
            let hh = hash01(
                p.seed ^ 0x51,
                ((gi.0 as i32 + 64) as u32)
                    .wrapping_mul(131)
                    .wrapping_add((gi.1 as i32 + 64) as u32),
            );
            if hh < 0.50 {
                let dd = (gf.len() - 0.22) * cell_sz;
                bc = bc.mix(V3(0.96, 0.96, 0.96), 1.0 - smoothstep(-aa, aa, dd));
            }
        } else if d_abd < 0.0 {
            let fy = (q.1 + 0.14 * b) / (0.065 * b);
            let ring = (fract(fy) - 0.5).abs() * 0.065 * b;
            let side_x = (q.0.abs() - 0.040 * b).abs();
            let dd = V2(side_x, ring).len() - 0.010 * b;
            if q.1 < -0.12 * b && q.1 > -0.62 * b {
                bc = bc.mix(V3(0.92, 0.92, 0.92), (1.0 - smoothstep(-aa, aa, dd)) * 0.85);
            }
        }
        acc = over(acc, bc, 1.0 - smoothstep(-aa, aa, d_body));
    }

    let a_base = V2(0.018, 0.21 * b);
    let d_ant = if p.side {
        let t1 = V2(0.17, 0.64 * b);
        let t2 = V2(0.08, 0.66 * b);
        (seg(q, a_base, t1).min(seg(q, a_base, t2)) - 0.0085)
            .min(q.sub(t1).len().min(q.sub(t2).len()) - 0.020)
    } else {
        let qa = V2(q.0.abs(), q.1);
        let tip = V2(0.17, 0.62 * b);
        (seg(qa, a_base, tip) - 0.0085).min(qa.sub(tip).len() - 0.020)
    };
    if d_ant < aa {
        acc = over(acc, BLACK, 1.0 - smoothstep(-aa, aa, d_ant));
    }
    acc
}

fn edge_point(pick: f32, along: f32, cum: [f32; 4], vp: V2, m: f32) -> V2 {
    let a = mix(0.08, 0.92, along);
    if pick < cum[0] {
        V2(-m, a * vp.1)
    } else if pick < cum[1] {
        V2(vp.0 + m, a * vp.1)
    } else if pick < cum[2] {
        V2(a * vp.0, -m)
    } else {
        V2(a * vp.0, vp.1 + m)
    }
}

#[derive(Clone, Copy)]
struct Path {
    a: V2,
    c: V2,
    b: V2,
    perp: V2,
    amp: f32,
    k: f32,
    ph: f32,
}

impl Path {
    fn at(&self, s: f32) -> V2 {
        let is = 1.0 - s;
        let p = self
            .a
            .mul(is * is)
            .add(self.c.mul(2.0 * is * s))
            .add(self.b.mul(s * s));
        let env = (PI * s).sin();
        p.add(
            self.perp
                .mul(self.amp * env * env * (TAU * self.k * s + self.ph).sin()),
        )
    }

    fn dir(&self, s: f32) -> V2 {
        let s0 = (s - 0.012).clamp(0.0, 1.0);
        let s1 = (s + 0.012).clamp(0.0, 1.0);
        let d = self.at(s1).sub(self.at(s0));
        let l = d.len();
        if l > 1e-4 {
            d.mul(1.0 / l)
        } else {
            V2(0.0, -1.0)
        }
    }
}

/// `(span, light, bob)` for flapping flight with occasional glides.
fn flap(t: f32, seed: u32) -> (f32, f32, f32) {
    let freq = mix(2.9, 4.1, hash01(seed, 21));
    let ph = t * freq * TAU + hash01(seed, 22) * TAU;
    let gl = 0.5
        + 0.5
            * (t * 0.53 + hash01(seed, 23) * 9.0).sin()
            * (t * 0.21 + hash01(seed, 24) * 5.0).cos();
    let glide = smoothstep(0.58, 0.86, gl);
    let wave = (0.5 + 0.5 * ph.sin()).powf(0.85);
    let elev = mix(
        mix(-0.32, 1.42, wave),
        0.16 + 0.05 * (ph * 0.25).sin(),
        glide,
    );
    (
        elev.cos().max(0.07),
        0.84 + 0.20 * (elev - 0.30).cos(),
        (ph + 1.2).sin() * (1.0 - glide),
    )
}

fn bask(t: f32, seed: u32) -> (f32, f32) {
    let slow = 0.5 + 0.5 * (t * 0.8 + hash01(seed, 25) * TAU).sin();
    let spike = (t * 0.37 + hash01(seed, 26) * TAU)
        .sin()
        .max(0.0)
        .powf(18.0);
    let elev = 0.10 + 0.10 * slow + 1.25 * spike;
    (elev.cos().max(0.07), 0.84 + 0.20 * (elev - 0.30).cos())
}

#[inline]
fn dir_from_angle(a: f32) -> V2 {
    V2(a.sin(), -a.cos())
}

#[inline]
fn angle_of(d: V2) -> f32 {
    d.0.atan2(-d.1)
}

#[inline]
fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    let mut d = b - a;
    d -= TAU * ((d + PI) / TAU).floor();
    a + d * t
}

/// Returns up to two poses (flight + perch during landing / take-off cross-fades).
fn slot_poses(
    slot: u32,
    t: f32,
    vp: V2,
    base_px: f32,
    irreg: f32,
    icon: Option<[f32; 4]>,
) -> ([Pose; 2], usize) {
    let (cyc, f) = cycle(slot, t);
    let key = cycle_key(slot, cyc);
    let per = period(slot);
    let mut p0 = Pose::blank(key);
    let mut p1 = Pose::blank(key);

    let z_cyc = hash01(key, 4).powf(0.85);
    let z_out = hash01(key, 19).powf(0.85);
    let size_var = 1.0 + (hash01(key, 5) - 0.5) * 0.30 * irreg;
    let m_side = if hash01(key, 6) < 0.5 { -1.0 } else { 1.0 };
    let margin = base_px * 2.8;
    let entry = edge_point(
        hash01(key, 8),
        hash01(key, 9),
        [0.36, 0.58, 0.76, 1.0],
        vp,
        margin,
    );
    let mut exitp = edge_point(
        hash01(key, 10),
        hash01(key, 12),
        [0.20, 0.42, 0.82, 1.0],
        vp,
        margin,
    );
    if entry.sub(exitp).len() < 0.45 * vp.0.min(vp.1) {
        exitp = V2(vp.0 - entry.0, -margin);
    }
    let s_entry = base_px * mix(0.52, 1.30, z_cyc) * size_var;
    let s_exit = base_px * mix(0.52, 1.30, z_out) * size_var;
    let wav_k = 1.0 + (hash01(key, 27) * 2.0).floor();
    let wav_ph = hash01(key, 28) * TAU;

    let make_path = |a: V2, b: V2, h: f32, ph: f32| -> Path {
        let ab = b.sub(a);
        let len = ab.len();
        let perp = V2(-ab.1, ab.0).mul(1.0 / len.max(1.0));
        Path {
            a,
            c: a.mix(b, 0.5).add(perp.mul((h - 0.5) * 0.50 * len)),
            b,
            perp,
            amp: 0.07 * len,
            k: wav_k,
            ph,
        }
    };

    if !cycle_perches(key) {
        let t_th = mix(0.48, 0.34, z_cyc);
        if f >= t_th {
            return ([p0, p1], 0);
        }
        let u = f / t_th;
        let ab = exitp.sub(entry);
        let len_ab = ab.len();
        let perp = V2(-ab.1, ab.0).mul(1.0 / len_ab.max(1.0));
        let path = Path {
            a: entry,
            c: entry
                .mix(exitp, 0.5)
                .add(perp.mul((hash01(key, 29) - 0.5) * 0.55 * len_ab)),
            b: exitp,
            perp,
            amp: 0.07 * len_ab,
            k: wav_k,
            ph: wav_ph,
        };
        let (span, light, bob) = flap(t, key);
        p0.z = z_cyc;
        p0.scale = s_entry;
        p0.pos = path.at(u).add(V2(0.0, -0.10 * p0.scale * bob));
        p0.set_top_frame(path.dir(u));
        p0.span = span;
        p0.light = light;
        p0.set_flight_shadow();
        return ([p0, p1], 1);
    }

    let t_in = mix(0.30, 0.21, z_cyc);
    let t_out = mix(0.25, 0.17, z_out);
    let t_perch = mix(0.26, 0.46, hash01(key, 13)).min(0.96 - t_in - t_out);
    if f >= t_in + t_perch + t_out {
        return ([p0, p1], 0);
    }

    let sh = hash01(key, 14);
    let has_icon = icon.is_some();
    let ic = icon.unwrap_or([0.0; 4]);
    // Perch style: 0 bask on the glass, 2 bask on an icon, 3 perch on an icon's top edge, 4 hang below an icon
    let mut style = if has_icon {
        if sh < 0.34 {
            2
        } else if sh < 0.67 {
            3
        } else {
            4
        }
    } else {
        0
    };
    // Not enough room to hang below an icon near the bottom edge (e.g. the dock): perch on top instead
    if style == 4 && ic[1] + ic[3] + 2.0 * base_px > vp.1 {
        style = 3;
    }
    let z_land = if has_icon { 0.74 } else { 0.90 };
    let mut s_land = base_px * mix(0.52, 1.30, z_land) * size_var;
    if has_icon {
        s_land = s_land.min(ic[2].max(ic[3]) * 1.05) * if style == 4 { 1.12 } else { 1.0 };
    }
    let along = hash01(key, 15);
    let rest_ang = (hash01(key, 16) - 0.5) * 2.2;

    let mut perch = Pose::blank(key);
    perch.scale = s_land;
    perch.z = z_land;
    perch.side = style == 3 || style == 4;
    perch.shadow = if has_icon { 0.30 } else { 0.18 };
    perch.shadow_off = SHADOW_DIR.mul(if has_icon { 0.10 } else { 0.37 } * s_land);
    let q_pos = match style {
        0 => V2(mix(0.14, 0.86, along), mix(0.16, 0.80, hash01(key, 17))).mulv(vp),
        2 => V2(ic[0], ic[1]).add(
            V2(ic[2], ic[3]).mulv(V2(mix(0.36, 0.64, along), mix(0.38, 0.62, hash01(key, 17)))),
        ),
        3 => {
            perch.anchor = V2(ic[0] + ic[2] * mix(0.30, 0.70, along), ic[1] + 1.0);
            perch.anchor.add(V2(0.0, -0.16 * s_land))
        }
        _ => {
            perch.anchor = V2(ic[0] + ic[2] * mix(0.32, 0.68, along), ic[1] + ic[3] - 1.0);
            perch.chrys = hash01(key, 18) < 0.62;
            perch.anchor.add(
                if perch.chrys {
                    V2(0.10 * m_side, 0.90)
                } else {
                    V2(0.0, 0.25)
                }
                .mul(s_land),
            )
        }
    };
    perch.pos = q_pos;
    if style == 3 {
        perch.head = V2(m_side, 0.0);
        perch.dorsal = V2(0.0, -1.0);
        perch.sweep = 0.36 + 0.16 * (hash01(key, 20) - 0.5);
        perch.legs = true;
    } else if style == 4 {
        let sway = 0.07 * (t * 1.15 + along * TAU).sin() + 0.025 * (t * 2.7 + along * 3.0).sin();
        perch.pos = perch.anchor.add(rot(q_pos.sub(perch.anchor), sway));
        perch.head = rot(V2(0.0, -1.0), sway);
        perch.dorsal = rot(V2(m_side, 0.0), sway);
        perch.sweep = 1.32 + 0.10 * (hash01(key, 20) - 0.5);
        perch.legs = true;
    }

    let path_in = make_path(entry, q_pos, hash01(key, 29), wav_ph);
    let path_out = make_path(q_pos, exitp, hash01(key, 30), wav_ph + 1.7);
    let land_ang = angle_of(path_in.dir(1.0));
    let take_ang = angle_of(path_out.dir(0.0));
    let xf_in = (0.40 / (t_in * per).max(0.5)).clamp(0.02, 0.5);
    let xf_out = (0.40 / (t_out * per).max(0.5)).clamp(0.02, 0.5);
    let side_perch = perch.side;

    if f < t_in {
        let u = f / t_in;
        let s = 1.0 - (1.0 - u) * (1.0 - u);
        let (fspan, flight_light, bob) = flap(t, key);
        let settle = smoothstep(0.80, 1.0, u);
        p0.z = mix(z_cyc, z_land, s);
        p0.scale = mix(s_entry, s_land, s);
        p0.pos = path_in
            .at(s)
            .add(V2(0.0, -0.10 * p0.scale * bob * (1.0 - settle)));
        p0.set_top_frame(path_in.dir(s.min(0.995)));
        let (bspan, blight) = bask(t, key);
        p0.span = if side_perch {
            fspan
        } else {
            mix(fspan, bspan, settle)
        };
        p0.light = if side_perch {
            flight_light
        } else {
            mix(flight_light, blight, settle)
        };
        p0.set_flight_shadow();
        p0.shadow = mix(p0.shadow, perch.shadow, settle);
        p0.shadow_off = p0.shadow_off.mix(perch.shadow_off, settle);
        if side_perch && u > 1.0 - xf_in {
            let w = smoothstep(1.0 - xf_in, 1.0, u);
            p0.alpha = 1.0 - w;
            p1 = perch;
            p1.alpha = w;
            return ([p0, p1], 2);
        }
        return ([p0, p1], 1);
    }

    if f < t_in + t_perch {
        let u = (f - t_in) / t_perch;
        p0 = perch;
        if !side_perch {
            let rest = angle_of(V2(rest_ang.sin(), -rest_ang.cos()));
            let mut a = lerp_angle(land_ang, rest, smoothstep(0.0, 0.18, u));
            a = lerp_angle(a, take_ang, smoothstep(0.86, 1.0, u));
            p0.set_top_frame(dir_from_angle(a));
            let (bspan, blight) = bask(t, key);
            p0.span = bspan;
            p0.light = blight;
        }
        return ([p0, p1], 1);
    }

    let u = (f - t_in - t_perch) / t_out;
    let s = u * u;
    let (fspan, flight_light, bob) = flap(t, key);
    let lift = smoothstep(0.0, 0.20, u);
    p0.z = mix(z_land, z_out, s);
    p0.scale = mix(s_land, s_exit, s);
    p0.pos = path_out.at(s).add(V2(0.0, -0.10 * p0.scale * bob * lift));
    p0.set_top_frame(path_out.dir(s.max(0.005)));
    let (bspan, blight) = bask(t, key);
    p0.span = if side_perch {
        fspan
    } else {
        mix(bspan, fspan, lift)
    };
    p0.light = if side_perch {
        flight_light
    } else {
        mix(blight, flight_light, lift)
    };
    p0.set_flight_shadow();
    p0.shadow = mix(perch.shadow, p0.shadow, lift);
    p0.shadow_off = perch.shadow_off.mix(p0.shadow_off, lift);
    if side_perch && u < xf_out {
        let w = 1.0 - smoothstep(0.0, xf_out, u);
        p0.alpha = 1.0 - w;
        p1 = perch;
        p1.alpha = w;
        return ([p0, p1], 2);
    }
    ([p0, p1], 1)
}

fn render_pose(px: V2, p: &Pose, irreg: f32, eff_int: f32) -> V4 {
    if p.alpha <= 0.003 {
        return V4::default();
    }
    let d = px.sub(p.pos);
    let s = p.scale.max(1.0);
    let reach = s * if p.chrys { 2.1 } else { 1.45 } + p.shadow_off.len() + 4.0;
    if d.dot(d) > reach * reach {
        return V4::default();
    }
    let v = variation(p.seed, irreg);
    let aa = mix(2.4, 0.9, p.z) / s;
    let q = V2(d.dot(p.dorsal), d.dot(p.head)).mul(1.0 / s);
    let ad = p.anchor.sub(p.pos);
    let anchor_q = V2(ad.dot(p.dorsal), ad.dot(p.head)).mul(1.0 / s);

    let body = shade(q, p, &v, aa, anchor_q);
    let mut rgb = if body.3 > 1e-4 {
        V3(body.0 / body.3, body.1 / body.3, body.2 / body.3)
    } else {
        V3::default()
    };
    let lum = rgb.0 * 0.299 + rgb.1 * 0.587 + rgb.2 * 0.114;
    rgb = rgb.mix(V3(lum, lum, lum), (1.0 - p.z) * 0.28);
    rgb = rgb.mul(mix(0.60, 1.10, eff_int));
    let a_mul = mix(0.50, 1.0, eff_int) * mix(0.66, 1.0, p.z) * p.alpha;
    let a = body.3 * a_mul;
    let mut res = V4(rgb.0 * a, rgb.1 * a, rgb.2 * a, a);

    if p.shadow > 0.003 && res.3 < 0.995 {
        let ds = d.sub(p.shadow_off);
        let qs = V2(ds.dot(p.dorsal), ds.dot(p.head)).mul(1.0 / s);
        let blur = 0.04 + p.shadow_off.len() / s * 0.18;
        let sil = silhouette(qs, p, &v, blur);
        let sa = sil * p.shadow * mix(0.55, 1.0, eff_int) * p.alpha;
        let k = sa * (1.0 - res.3);
        res = V4(
            res.0 + 0.01 * k,
            res.1 + 0.008 * k,
            res.2 + 0.02 * k,
            res.3 + k,
        );
    }
    res
}

/// Parameters for [`evaluate_global_monarchs`] (matching the instance encoding of `mat == 22`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MonarchParams {
    /// Overall brightness / opacity (`start_c.a`), `0.12..1.0`.
    pub intensity: f32,
    /// Raw density slider (`end_c.x`), `0.10..1.0` maps to 2..14 butterflies.
    pub density: f32,
    /// Individual variation (`end_c.y`), `0..1`.
    pub variation: f32,
    /// Average size multiplier (`end_c.z`), `0.40..2.00`.
    pub size_scale: f32,
}

impl Default for MonarchParams {
    fn default() -> Self {
        Self {
            intensity: 0.68,
            density: 0.50,
            variation: 0.50,
            size_scale: 1.0,
        }
    }
}

/// Evaluates the monarch overlay at overlay-local pixel `(lx, ly)` of a `w x h` overlay.
///
/// `perch_icons[i]` optionally gives the overlay-local `[x, y, w, h]` rect of the icon slot `i`
/// is perching on during its current cycle (see [`select_perches`]); `None` makes icon-seeking
/// butterflies pause on the glass instead. Returns straight-alpha `[r, g, b, a]`.
pub fn evaluate_global_monarchs(
    lx: f32,
    ly: f32,
    w: f32,
    h: f32,
    t_sec: f32,
    params: MonarchParams,
    perch_icons: &[Option<[f32; 4]>; MAX_SLOTS],
) -> [f32; 4] {
    let eff_int = params.intensity.clamp(0.12, 1.0);
    let dens = normalized_density(params.density);
    let irreg = params.variation.clamp(0.0, 1.0);
    let size_scale = params.size_scale.clamp(0.40, 2.00);
    let vp = V2(w.max(1.0), h.max(1.0));
    let base_px = 0.072 * vp.0.min(vp.1).max(280.0) * size_scale;
    let n = active_slots(dens);
    let px = V2(lx, ly);

    let mut acc = V4::default();
    for (i, icon) in perch_icons.iter().enumerate().take(n) {
        let (poses, np) = slot_poses(i as u32, t_sec, vp, base_px, irreg, *icon);
        for pose in poses.iter().take(np) {
            let c = render_pose(px, pose, irreg, eff_int);
            acc = V4(
                c.0 + acc.0 * (1.0 - c.3),
                c.1 + acc.1 * (1.0 - c.3),
                c.2 + acc.2 * (1.0 - c.3),
                c.3 + acc.3 * (1.0 - c.3),
            );
        }
    }
    if acc.3 <= 0.002 {
        return [0.0; 4];
    }
    [
        (acc.0 / acc.3).clamp(0.0, 1.0),
        (acc.1 / acc.3).clamp(0.0, 1.0),
        (acc.2 / acc.3).clamp(0.0, 1.0),
        acc.3.clamp(0.0, 1.0),
    ]
}

fn pack_pose(p: &Pose, origin: V2) -> SdfPrimitiveInstance {
    let pos = p.pos.add(origin);
    let anchor = p.anchor.add(origin);
    SdfPrimitiveInstance {
        // Zero-area rect & clip: the record itself never rasterizes any fragment.
        rect: [0.0; 4],
        corner_radii: [pos.0, pos.1, p.head.0, p.head.1],
        clip_rect: [0.0; 4],
        fill_color_start: [p.dorsal.0, p.dorsal.1, p.scale, p.span],
        fill_color_end: [if p.side { 1.0 } else { 0.0 }, p.sweep, p.z, p.alpha],
        border_color: [
            p.light,
            if p.chrys { 1.0 } else { 0.0 },
            if p.legs { 1.0 } else { 0.0 },
            p.seed as f32,
        ],
        shadow_color: [anchor.0, anchor.1, p.shadow, p.shadow_off.len()],
        params: [
            0.0,
            0.0,
            0.0,
            ShaderMaterialId::GlobalMonarchButterflies as u32 as f32,
        ],
    }
}

/// Simulates every butterfly at time `t_sec` and packs one pose record per visible pose for the
/// overlay covering `overlay_rect` (screen px). `perch_icons` are screen-space icon rects from
/// [`select_perches`]. Push the returned records right before the overlay instance and set the
/// overlay's `shadow_color` to `[records.len(), POSE_MAGIC, 0, 0]`.
pub fn pose_instances(
    overlay_rect: [f32; 4],
    t_sec: f32,
    params: MonarchParams,
    perch_icons: &[Option<[f32; 4]>; MAX_SLOTS],
) -> Vec<SdfPrimitiveInstance> {
    let origin = V2(overlay_rect[0], overlay_rect[1]);
    let vp = V2(overlay_rect[2].max(1.0), overlay_rect[3].max(1.0));
    let dens = normalized_density(params.density);
    let irreg = params.variation.clamp(0.0, 1.0);
    let base_px = 0.072 * vp.0.min(vp.1).max(280.0) * params.size_scale.clamp(0.40, 2.00);
    let mut out = Vec::with_capacity(MAX_POSES);
    for (i, icon) in perch_icons.iter().enumerate().take(active_slots(dens)) {
        let local_icon = icon.map(|r| [r[0] - origin.0, r[1] - origin.1, r[2], r[3]]);
        let (poses, np) = slot_poses(i as u32, t_sec, vp, base_px, irreg, local_icon);
        for pose in poses.iter().take(np) {
            if pose.alpha > 0.003 && out.len() < MAX_POSES {
                out.push(pack_pose(pose, origin));
            }
        }
    }
    out
}

/// Screen-space thorax positions of all currently visible butterflies (for tests & tooling).
pub fn butterfly_positions(
    w: f32,
    h: f32,
    t_sec: f32,
    params: MonarchParams,
    perch_icons: &[Option<[f32; 4]>; MAX_SLOTS],
) -> Vec<(usize, [f32; 2], f32)> {
    let dens = normalized_density(params.density);
    let irreg = params.variation.clamp(0.0, 1.0);
    let vp = V2(w.max(1.0), h.max(1.0));
    let base_px = 0.072 * vp.0.min(vp.1).max(280.0) * params.size_scale.clamp(0.40, 2.00);
    let mut out = Vec::new();
    for (i, icon) in perch_icons.iter().enumerate().take(active_slots(dens)) {
        let (poses, np) = slot_poses(i as u32, t_sec, vp, base_px, irreg, *icon);
        if np > 0 {
            let p = if np == 2 && poses[1].alpha > poses[0].alpha {
                &poses[1]
            } else {
                &poses[0]
            };
            out.push((i, [p.pos.0, p.pos.1], p.scale));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: [Option<[f32; 4]>; MAX_SLOTS] = [None; MAX_SLOTS];

    #[test]
    fn hashes_are_stable_and_uniform() {
        assert_eq!(hash_u(0), 0);
        let mut sum = 0.0;
        for i in 0..4000u32 {
            let h = hash01(i, 3);
            assert!((0.0..=1.0).contains(&h));
            sum += h;
        }
        let mean = sum / 4000.0;
        assert!((mean - 0.5).abs() < 0.03, "mean={mean}");
    }

    #[test]
    fn density_controls_number_of_butterflies() {
        assert_eq!(active_slots(0.0), 2);
        assert_eq!(active_slots(1.0), MAX_SLOTS);
        let mut sparse = 0usize;
        let mut dense = 0usize;
        for step in 0..240 {
            let t = step as f32 * 0.75;
            let p_sparse = MonarchParams {
                density: 0.10,
                ..Default::default()
            };
            let p_dense = MonarchParams {
                density: 1.0,
                ..Default::default()
            };
            sparse += butterfly_positions(400.0, 860.0, t, p_sparse, &NONE).len();
            dense += butterfly_positions(400.0, 860.0, t, p_dense, &NONE).len();
        }
        assert!(dense > sparse * 4, "dense={dense} sparse={sparse}");
        assert!(sparse > 0);
    }

    #[test]
    fn butterflies_enter_mostly_from_the_left_and_leave_mostly_upward() {
        let mut enter = [0usize; 4];
        let mut exit = [0usize; 4];
        for key in 0..20000u32 {
            let e = hash01(key, 8);
            let x = hash01(key, 10);
            enter[if e < 0.36 {
                0
            } else if e < 0.58 {
                1
            } else if e < 0.76 {
                2
            } else {
                3
            }] += 1;
            exit[if x < 0.20 {
                0
            } else if x < 0.42 {
                1
            } else if x < 0.82 {
                2
            } else {
                3
            }] += 1;
        }
        // [left, right, top, bottom]
        assert!(
            enter[0] > enter[1] && enter[0] > enter[2] && enter[0] > enter[3],
            "{enter:?}"
        );
        assert!(
            exit[2] > exit[0] && exit[2] > exit[1] && exit[2] > exit[3],
            "{exit:?}"
        );
    }

    #[test]
    fn renders_opaque_monarch_colours_and_transparent_empty_space() {
        let params = MonarchParams {
            density: 1.0,
            intensity: 1.0,
            ..Default::default()
        };
        let (w, h) = (400.0, 860.0);
        let mut found = None;
        for step in 0..400 {
            let t = 3.0 + step as f32 * 0.37;
            if let Some((_, pos, scale)) = butterfly_positions(w, h, t, params, &NONE)
                .into_iter()
                .find(|(_, p, s)| {
                    p[0] > 40.0 && p[0] < w - 40.0 && p[1] > 40.0 && p[1] < h - 40.0 && *s > 20.0
                })
            {
                found = Some((t, pos, scale));
                break;
            }
        }
        let (t, pos, scale) = found.expect("a butterfly must cross the screen");
        let mut orange_px = 0;
        let mut black_px = 0;
        let r = (scale * 1.2) as i32;
        for dy in (-r..=r).step_by(2) {
            for dx in (-r..=r).step_by(2) {
                let c = evaluate_global_monarchs(
                    pos[0] + dx as f32,
                    pos[1] + dy as f32,
                    w,
                    h,
                    t,
                    params,
                    &NONE,
                );
                if c[3] > 0.6 && c[0] > 0.6 && c[1] > 0.2 && c[1] < 0.75 && c[2] < 0.3 {
                    orange_px += 1;
                }
                if c[3] > 0.6 && c[0] < 0.2 && c[1] < 0.2 && c[2] < 0.2 {
                    black_px += 1;
                }
            }
        }
        assert!(orange_px > 8, "orange={orange_px}");
        assert!(black_px > 4, "black={black_px}");
    }

    fn mk_icon(x: f32, y: f32, u: f32) -> SdfPrimitiveInstance {
        SdfPrimitiveInstance {
            rect: [x, y, 64.0, 64.0],
            corner_radii: [u, 0.25, u + 0.1, 0.35],
            clip_rect: [0.0, 0.0, 400.0, 860.0],
            fill_color_start: [1.0, 1.0, 1.0, 1.0],
            fill_color_end: [12.0, 0.2, 0.75, 0.0],
            border_color: [0.0; 4],
            shadow_color: [0.0; 4],
            params: [0.0, 0.0, 4.0, ShaderMaterialId::IconAtlas as u32 as f32],
        }
    }

    #[test]
    fn icon_perch_selection_is_stable_under_reordering() {
        let overlay = [0.0, 0.0, 400.0, 860.0];
        let icons: Vec<_> = (0..12)
            .map(|i| {
                mk_icon(
                    20.0 + (i % 4) as f32 * 90.0,
                    100.0 + (i / 4) as f32 * 120.0,
                    i as f32 * 0.07,
                )
            })
            .collect();
        let mut b: Vec<_> = icons.iter().rev().cloned().collect();
        b.insert(0, mk_icon(-500.0, -500.0, 0.99)); // off-screen icon must never be chosen
        let mut any = false;
        for step in 0..60 {
            let t = step as f32 * 2.3;
            let sa = select_perches(&icons, overlay, 1.0, t);
            let sb = select_perches(&b, overlay, 1.0, t);
            assert_eq!(
                sa, sb,
                "slots must keep the same icon regardless of draw order"
            );
            for r in sb.iter().flatten() {
                assert!(r[0] >= 0.0);
                any = true;
            }
        }
        assert!(any, "some butterflies must choose icons to perch on");
    }

    #[test]
    fn pose_records_never_rasterize_and_round_trip_seed() {
        let overlay = [0.0, 24.0, 400.0, 836.0];
        let icons: Vec<_> = (0..8)
            .map(|i| {
                mk_icon(
                    30.0 + (i % 4) as f32 * 90.0,
                    200.0 + (i / 4) as f32 * 150.0,
                    i as f32 * 0.1,
                )
            })
            .collect();
        let params = MonarchParams {
            density: 1.0,
            ..Default::default()
        };
        let mut total = 0;
        let mut icon_perched = 0;
        for step in 0..200 {
            let t = step as f32 * 0.9;
            let perches = select_perches(&icons, overlay, params.density, t);
            let recs = pose_instances(overlay, t, params, &perches);
            assert!(recs.len() <= MAX_POSES);
            for r in &recs {
                assert_eq!(r.rect, [0.0; 4]);
                assert_eq!(r.clip_rect, [0.0; 4]);
                assert_eq!(r.border_color[3].fract(), 0.0);
                assert!(r.border_color[3] < 16_777_216.0);
                assert!(r.fill_color_start[2] > 1.0, "scale must be positive");
                // legs/anchor of an icon perch sit on an icon edge
                if r.border_color[2] > 0.5 {
                    let (ax, ay) = (r.shadow_color[0], r.shadow_color[1]);
                    if icons.iter().any(|ic| {
                        ax >= ic.rect[0]
                            && ax <= ic.rect[0] + ic.rect[2]
                            && ((ay - ic.rect[1]).abs() < 2.0
                                || (ay - ic.rect[1] - ic.rect[3]).abs() < 2.0)
                    }) {
                        icon_perched += 1;
                    }
                }
            }
            total += recs.len();
        }
        assert!(total > 200, "total={total}");
        assert!(
            icon_perched > 0,
            "some butterflies must perch on or hang from icon edges"
        );
    }
}
