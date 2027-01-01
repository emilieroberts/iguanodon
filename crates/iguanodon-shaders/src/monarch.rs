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
const MON_X_HINGE: f32 = 0.038;
const MON_FLEX: f32 = 1.35;
const MON_ANAT: f32 = 1.20;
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
    #[inline]
    fn neg(self) -> V3 {
        V3(-self.0, -self.1, -self.2)
    }
    #[inline]
    fn dot(self, o: V3) -> f32 {
        self.0 * o.0 + self.1 * o.1 + self.2 * o.2
    }
    #[inline]
    fn norm(self) -> V3 {
        let l = self.dot(self).sqrt();
        if l > 0.0 {
            self.mul(1.0 / l)
        } else {
            self
        }
    }
}

/// Premultiplied RGBA accumulator.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct V4(f32, f32, f32, f32);

impl V4 {
    #[inline]
    fn mix(self, o: V4, t: f32) -> V4 {
        V4(
            mix(self.0, o.0, t),
            mix(self.1, o.1, t),
            mix(self.2, o.2, t),
            mix(self.3, o.3, t),
        )
    }
}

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

#[inline]
fn premul_over(fg: V4, bg: V4) -> V4 {
    let k = 1.0 - fg.3;
    V4(
        fg.0 + bg.0 * k,
        fg.1 + bg.1 * k,
        fg.2 + bg.2 * k,
        fg.3 + bg.3 * k,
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
fn slot_id(slot: u32, flock_seed: u32) -> u32 {
    if flock_seed == 0 {
        slot
    } else {
        slot.wrapping_add(hash_u(flock_seed ^ 0x4d4f_4e32) & 0x00ff_ffff)
    }
}

#[inline]
fn period(slot: u32) -> f32 {
    mix(19.0, 31.0, hash01(slot, 7))
}

/// Returns `(cycle_index, phase_in_cycle)` for a butterfly slot at time `t` within `flock_seed`.
#[inline]
pub fn cycle_seeded(slot: u32, flock_seed: u32, t: f32) -> (u32, f32) {
    let sid = slot_id(slot, flock_seed);
    let x = t.max(0.0) / period(sid) + hash01(sid, 11) + slot as f32 * 0.37;
    (x.floor() as u32, fract(x))
}

/// Returns `(cycle_index, phase_in_cycle)` for a butterfly slot at time `t`.
#[inline]
pub fn cycle(slot: u32, t: f32) -> (u32, f32) {
    cycle_seeded(slot, 0, t)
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
    select_perches_seeded(instances_below, overlay_rect, density_in, t, 0)
}

/// Per-flock seeded variant of [`select_perches`]; `flock_seed == 0` matches [`select_perches`]
/// identically, while non-zero seeds (e.g. `page_index + 1`) give each home screen its own
/// independent butterfly population and icon perch preferences.
pub fn select_perches_seeded(
    instances_below: &[SdfPrimitiveInstance],
    overlay_rect: [f32; 4],
    density_in: f32,
    t: f32,
    flock_seed: u32,
) -> [Option<[f32; 4]>; MAX_SLOTS] {
    let mut out = [None; MAX_SLOTS];
    let n = active_slots(normalized_density(density_in));
    let mut target = [-1.0_f32; MAX_SLOTS];
    let mut best = [2.0_f32; MAX_SLOTS];
    let mut any = false;
    for (i, tg) in target.iter_mut().enumerate().take(n) {
        let sid = slot_id(i as u32, flock_seed);
        let (cyc, _) = cycle_seeded(i as u32, flock_seed, t);
        let key = cycle_key(sid, cyc);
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
    let mut d = sd_tri(q, FW_ROOT, v.apex, v.tornus) - 0.035;
    if d < 0.08 && q.0 > 0.28 && q.1 < 0.04 {
        let rq = q.sub(FW_ROOT);
        d -= 0.0042 * (rq.1.atan2(rq.0) * 34.0).cos() * smoothstep(0.28, 0.55, q.0);
    }
    d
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
    let mut d = smin(de, dt, 0.07);
    let rq = q.sub(HW_ROOT);
    if d < 0.08 && rq.dot(rq) > 0.28 * 0.28 {
        d -= 0.0048 * (rq.1.atan2(rq.0) * 28.0).cos();
    }
    d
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
    fore_elev: f32,
    hind_elev: f32,
    fore_omega: f32,
    fore_alpha: f32,
    roll: f32,
    pitch: f32,
    side: bool,
    /// `0.0..=1.0` continuous 3D wing-fold & profile-settle blend when `!side`.
    fold: f32,
    sweep: f32,
    z: f32,
    alpha: f32,
    light: f32,
    /// `0.0` = no cocoon; `0.0..=1.0` = cocoon growth/presence hanging from `anchor`.
    chrys: f32,
    /// `0.0..=1.0` = closed jade chrysalis maturing; `1.0..=2.0` = splitting open into translucent husk.
    chrys_stage: f32,
    /// `0.0..=1.0` = side-view wing expansion (`1.0` = full-sized butterfly).
    wing_unfurl: f32,
    /// `0.0..=1.0` = butterfly & legs visibility relative to the cocoon (`0.0` = cocoon only).
    bfly_alpha: f32,
    /// `0.0..=1.0` = leg extension reaching from thorax toward `anchor`.
    legs: f32,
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
            fore_elev: 0.20,
            hind_elev: 0.16,
            fore_omega: 0.0,
            fore_alpha: 0.0,
            roll: 0.0,
            pitch: 0.22,
            side: false,
            fold: 0.0,
            sweep: 0.0,
            z: 0.5,
            alpha: 1.0,
            light: 1.0,
            chrys: 0.0,
            chrys_stage: 0.0,
            wing_unfurl: 1.0,
            bfly_alpha: 1.0,
            legs: 0.0,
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

#[derive(Debug, Clone, Copy, Default)]
struct WingProj25D {
    hit: bool,
    w: V2,
    under: bool,
    sp_mag: f32,
    u0: f32,
    chord_lag: f32,
    phi_root: f32,
    z_total: f32,
}

#[allow(clippy::too_many_arguments)]
fn project_wing_25d(
    q: V2,
    s: f32,
    elev: f32,
    omega: f32,
    alpha: f32,
    roll: f32,
    pitch: f32,
    fold: f32,
    wing_sweep: f32,
    is_fore: bool,
) -> WingProj25D {
    let flex_k = MON_FLEX * (1.0 - fold);
    let anat_k = MON_ANAT * (1.0 - fold);
    let phi_root = elev - s * roll;
    let (s_r, c_r) = phi_root.sin_cos();
    let edge_floor = 0.085 * (1.0 - fold);
    let sp_mag = (c_r * c_r + edge_floor * edge_floor).sqrt().max(1e-4);
    let under = c_r < 0.0;
    let dir_x = if under { -s } else { s };
    let dir_sign = if under { -1.0 } else { 1.0 };
    let hinge_x = MON_X_HINGE * (s * roll.cos() + fold * roll.sin());
    let dx = (q.0 - hinge_x) * dir_x;
    let sweep_pad = 0.90 * wing_sweep.abs().clamp(0.0, 1.57).sin();
    if dx < -0.24 - sweep_pad {
        return WingProj25D::default();
    }

    // Surface-normal 3D span arch (exact quadratic inverse)
    let bend_tip = flex_k * (-0.30 * omega + 0.22 * alpha + 0.05);
    let kappa = (-dir_sign * bend_tip * s_r).max(-0.37 * sp_mag);
    let dx_pos = dx.max(0.0);
    let disc = (sp_mag * sp_mag + 4.0 * kappa * dx_pos).max(1e-6);
    let u0 = (2.0 * dx_pos) / (sp_mag + disc.sqrt());
    if u0 > 1.52 {
        return WingProj25D::default();
    }

    // Quadrature drag + turnaround whip, chordwise sail billow & travelling ripple
    let (sp_p, cp) = pitch.sin_cos();
    let cp_safe = cp.max(0.25);
    let wy_lin = (q.1 - u0 * s_r * sp_p) / cp_safe;
    let y_spar = 0.09 - 0.07 * u0.min(1.1);
    let chord_lag = (y_spar - wy_lin).clamp(0.0, 0.88);
    let c_norm = (chord_lag / 0.62).min(1.0);
    let u_el = u0.min(1.28);
    let u_el_15 = u_el * u_el.sqrt();
    let u_el_25 = u_el * u_el_15;
    let sail = 4.0 * c_norm * (1.0 - c_norm) * u_el_15;

    let w_perp = flex_k
        * (-0.34 * omega * u_el * u_el
            + 0.24 * alpha * u_el_25
            + 0.065 * u_el * (1.0 - 0.58 * u_el)
            - 0.27 * (omega - 0.45 * alpha) * u_el * chord_lag
            - 0.16 * omega * sail);
    let z_hinge = -s * MON_X_HINGE * roll.sin() * (1.0 - fold);
    let z_total = z_hinge + u0 * s_r + w_perp * c_r;
    let persp = 1.0 / (1.0 + 0.135 * z_total.clamp(-0.65, 0.95));
    let slope = flex_k * (-0.68 * omega * u_el + 0.60 * alpha * u_el_15 - 0.27 * omega * chord_lag);

    let rip_arg = 3.5 * u_el + 4.4 * chord_lag;
    let (rip_sin, rip_cos) = rip_arg.sin_cos();
    let ripple =
        (1.0 - fold) * 0.028 * u_el_15 * chord_lag * (-alpha * rip_cos - omega * rip_sin);
    let u_arc = u0 * persp * (1.0 + 0.11 * (slope * slope).min(1.8))
        + flex_k * (-0.092 * omega + 0.060 * alpha) * sail
        + ripple;

    let u_cl = u0.min(1.0);
    let dy_cant = flex_k
        * ((0.135 * omega - 0.095 * alpha) * (0.40 * u_el * u_el + 0.85 * u_el_25)
            - 0.052 * (omega + 0.45 * alpha) * 4.0 * u_cl * (1.0 - u_cl)
            + 0.056 * (omega - 0.45 * alpha) * u_el * chord_lag);

    let wx = MON_X_HINGE + u_arc.max(0.0) + dx.min(0.0) * persp / sp_mag;
    let wy = ((q.1 - z_total * sp_p) / cp_safe) * persp - dy_cant;
    let mut w = V2(wx, wy);

    if wing_sweep.abs() > 1e-5 {
        w = PIVOT.add(rot(w.sub(PIVOT), wing_sweep));
    }

    // Anatomical monarch silhouette curve (forewing arched costa + S-curved termen, hindwing arch)
    if anat_k > 1e-4 {
        if is_fore {
            let un = ((w.0 - 0.05) / 0.96).clamp(0.0, 1.0);
            w.1 -= 0.070 * anat_k * 4.0 * un * (1.0 - un) * (1.16 - 0.32 * un);
            let tm = ((0.05 - w.1) / 0.48).clamp(0.0, 1.0);
            let bell = 4.0 * tm * (1.0 - tm);
            let s_curve = bell * (0.5 - tm) * 4.0;
            w.0 -= anat_k * (0.045 * bell + 0.026 * s_curve) * smoothstep(0.26, 0.68, un);
        } else {
            let hun = ((w.0 - 0.04) / 0.66).clamp(0.0, 1.0);
            w.1 -= 0.038 * anat_k * 4.0 * hun * (1.0 - hun);
        }
    }

    WingProj25D {
        hit: true,
        w,
        under,
        sp_mag,
        u0,
        chord_lag,
        phi_root,
        z_total,
    }
}

#[allow(clippy::too_many_arguments)]
fn shade_wing_3d(
    base_c: V3,
    proj: &WingProj25D,
    s: f32,
    elev: f32,
    omega: f32,
    alpha: f32,
    pitch: f32,
    fold: f32,
    ao_ov: f32,
    key_l: V3,
) -> V3 {
    let flex_k = MON_FLEX * (1.0 - fold);
    let u_el = proj.u0.min(1.28);
    let u_el_15 = u_el * u_el.sqrt();
    let d_phi =
        (-(0.52 * omega * u_el - 0.36 * alpha * u_el_15) + 0.34 * omega * proj.chord_lag) * flex_k;
    let (sp_p, cp) = pitch.sin_cos();
    let (s_phi, c_phi) = (proj.phi_root + d_phi).sin_cos();
    let n_dorsal = V3(
        -s * s_phi,
        ((-0.26 * omega + 0.18 * alpha) * u_el - 0.22 * omega * proj.chord_lag) * flex_k * cp
            + c_phi * sp_p,
        c_phi * cp,
    )
    .norm();
    let n = if proj.under { n_dorsal.neg() } else { n_dorsal };

    let ao_root = 1.0
        - 0.20
            * (1.0 - fold)
            * elev.clamp(0.0, 1.35)
            * (1.0 - smoothstep(0.02, 0.22, proj.w.0 - MON_X_HINGE));
    let ao = ao_root * mix(ao_ov, 1.0, fold);

    let ndl = n.dot(key_l);
    let diff = 0.62 + 0.34 * ndl.max(0.0) + 0.08 * (-ndl).max(0.0);
    let h = key_l.add(V3(0.0, 0.0, 1.0)).norm();
    let ndh = n.dot(h).max(0.0);
    let ndh2 = ndh * ndh;
    let ndh4 = ndh2 * ndh2;
    let sheen = (ndh4 * ndh2 * ndh) * 0.27;
    let graz = (1.0 - n.2.abs()).max(0.0);
    let trans = V3(1.05, 0.68, 0.22).mul(
        (graz * graz.sqrt()) * (0.24 + 0.36 * (-ndl).max(0.0)) * 0.27,
    );

    base_c
        .mul(diff * ao)
        .add(base_c.mix(V3(1.0, 1.0, 1.0), 0.18).mul(sheen * ao))
        .add(trans.mul(0.22 + 0.78 * base_c.0))
}

#[allow(clippy::too_many_arguments)]
fn eval_wing_side_25d(
    q: V2,
    s: f32,
    p: &Pose,
    v: &Var,
    aa: f32,
    hind_omega: f32,
    hind_alpha: f32,
    fore_sweep: f32,
    hind_sweep: f32,
    key_l: V3,
) -> (V4, f32, f32) {
    let pf = project_wing_25d(
        q,
        s,
        p.fore_elev,
        p.fore_omega,
        p.fore_alpha,
        p.roll,
        p.pitch,
        p.fold,
        fore_sweep,
        true,
    );
    let ph = project_wing_25d(
        q,
        s,
        p.hind_elev,
        hind_omega,
        hind_alpha,
        p.roll,
        p.pitch,
        p.fold,
        hind_sweep,
        false,
    );

    let hinge_x = MON_X_HINGE * (s * p.roll.cos() + p.fold * p.roll.sin());
    let pad_f = 0.90 * fore_sweep.abs().clamp(0.0, 1.57).sin();
    let pad_h = 0.90 * hind_sweep.abs().clamp(0.0, 1.57).sin();
    let flat_lit_blend = smoothstep(0.72, 1.0, p.fold);

    let mut df = 1.0_f32;
    let mut aw_f = aa;
    if pf.hit && pf.u0 <= 1.28 && (q.0 - hinge_x) * (if pf.under { -s } else { s }) >= -0.05 - pad_f {
        aw_f = aa * mix(V2(0.72 / pf.sp_mag, 0.70).len(), 1.0, p.fold);
        df = fore_sd(pf.w, v);
    }

    let mut c_side = V4::default();
    let mut z_out = 0.0_f32;
    let mut wx_out = MON_X_HINGE;
    let mut ah = 0.0_f32;

    if ph.hit && ph.u0 <= 1.28 && (q.0 - hinge_x) * (if ph.under { -s } else { s }) >= -0.05 - pad_h {
        let aw_h = aa * mix(V2(0.72 / ph.sp_mag, 0.70).len(), 1.0, p.fold);
        let dh = hind_sd(ph.w, v);
        if dh < aw_h {
            ah = 1.0 - smoothstep(-aw_h, aw_h, dh);
            let base_c = hind_color(ph.w, v, ph.under, dh, aw_h, p.seed);
            let ao_ov = mix(0.82, 1.0, smoothstep(-0.02, 0.08, df));
            let lit3d = shade_wing_3d(
                base_c,
                &ph,
                s,
                p.hind_elev,
                hind_omega,
                hind_alpha,
                p.pitch,
                p.fold,
                ao_ov,
                key_l,
            );
            let lit = lit3d.mix(base_c.mul(p.light), flat_lit_blend);
            c_side = over(c_side, lit, ah);
            z_out = ph.z_total;
            wx_out = ph.w.0;
        }
    }

    if df < aw_f {
        let af = 1.0 - smoothstep(-aw_f, aw_f, df);
        let base_c = fore_color(pf.w, v, pf.under, df, aw_f, p.seed);
        let lit3d = shade_wing_3d(
            base_c,
            &pf,
            s,
            p.fore_elev,
            p.fore_omega,
            p.fore_alpha,
            p.pitch,
            p.fold,
            1.0,
            key_l,
        );
        let lit = lit3d.mix(base_c.mul(p.light), flat_lit_blend);
        c_side = over(c_side, lit, af);
        if ah > 0.0 {
            z_out = mix(z_out, pf.z_total, af);
            wx_out = mix(wx_out, pf.w.0, af);
        } else {
            z_out = pf.z_total;
            wx_out = pf.w.0;
        }
    }

    (c_side, z_out, wx_out)
}

fn silhouette(q: V2, p: &Pose, v: &Var, blur: f32, anchor_q: V2) -> f32 {
    let mut cov = 0.0_f32;
    if p.chrys > 0.005 {
        let g = p.chrys.clamp(0.0, 1.0);
        let dc = sd_ellipse(
            q.sub(anchor_q).sub(V2(0.0, -0.40 * g)),
            V2(0.17, 0.30).mul(g.max(0.08)),
        );
        cov = (1.0 - smoothstep(-blur, blur, dc)) * smoothstep(0.0, 0.25, g);
    }
    if p.bfly_alpha <= 0.003 {
        return cov;
    }
    let (mut d, qb) = if p.side {
        let wf = mix(0.42, 1.0, p.wing_unfurl.clamp(0.0, 1.0));
        let qf = PIVOT.add(rot(q.sub(PIVOT).mul(1.0 / wf), p.sweep - 0.06));
        let qh = PIVOT.add(rot(q.sub(PIVOT).mul(1.0 / wf), p.sweep - 0.30));
        (fore_sd(qf, v).min(hind_sd(qh, v)) * wf, q)
    } else {
        let hind_omega = 0.871 * p.fore_omega - 0.491 * p.fore_alpha;
        let hind_alpha = 0.491 * p.fore_omega + 0.871 * p.fore_alpha;
        let sweep_extra = MON_FLEX * (1.0 - p.fold) * (0.062 * p.fore_omega - 0.032 * p.fore_alpha);
        let fore_sweep = mix(0.0, p.sweep - 0.06, p.fold);
        let hind_sweep = mix(sweep_extra, p.sweep - 0.30, p.fold);
        let mut dw = 1e3_f32;
        for s in [-1.0_f32, 1.0] {
            let pf = project_wing_25d(
                q,
                s,
                p.fore_elev,
                p.fore_omega,
                p.fore_alpha,
                p.roll,
                p.pitch,
                p.fold,
                fore_sweep,
                true,
            );
            if pf.hit {
                dw = dw.min(fore_sd(pf.w, v) * pf.sp_mag.max(0.25));
            }
            let ph = project_wing_25d(
                q,
                s,
                p.hind_elev,
                hind_omega,
                hind_alpha,
                p.roll,
                p.pitch,
                p.fold,
                hind_sweep,
                false,
            );
            if ph.hit {
                dw = dw.min(hind_sd(ph.w, v) * ph.sp_mag.max(0.25));
            }
        }
        let qb = V2(
            q.0 + 0.012 * p.roll.sin() * (1.0 - p.fold),
            q.1 / (p.pitch * 0.65).cos().max(0.5),
        );
        (dw, qb)
    };
    let db = sd_ellipse(qb.sub(V2(0.0, -0.20 * v.body)), V2(0.07, 0.48).mul(v.body));
    d = d.min(db);
    cov.max((1.0 - smoothstep(-blur, blur, d)) * p.bfly_alpha)
}

fn shade_body_and_antennae(qb: V2, p: &Pose, b: f32, aa: f32) -> V4 {
    let mut c_body = V4::default();
    let d_head = qb.sub(V2(0.0, 0.17 * b)).len() - 0.056 * b;
    let d_thx = sd_ellipse(qb.sub(V2(0.0, 0.04 * b)), V2(0.078, 0.13).mul(b));
    let d_abd = sd_ellipse(qb.sub(V2(0.0, -0.37 * b)), V2(0.054, 0.30).mul(b));
    let d_body = d_head.min(d_thx).min(d_abd);
    if d_body < aa {
        let cyl = (1.0 - qb.0.abs() / (0.08 * b)).clamp(0.0, 1.0);
        let mut bc = BLACK.add(V3(0.10, 0.09, 0.09).mul(cyl * cyl));
        if d_head.min(d_thx) < 0.0 {
            let cell_sz = 0.040 * b;
            let g = qb.mul(1.0 / cell_sz);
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
            let fy = (qb.1 + 0.14 * b) / (0.065 * b);
            let ring = (fract(fy) - 0.5).abs() * 0.065 * b;
            let side_x = (qb.0.abs() - 0.040 * b).abs();
            let dd = V2(side_x, ring).len() - 0.010 * b;
            if qb.1 < -0.12 * b && qb.1 > -0.62 * b {
                bc = bc.mix(V3(0.92, 0.92, 0.92), (1.0 - smoothstep(-aa, aa, dd)) * 0.85);
            }
        }
        c_body = over(c_body, bc, 1.0 - smoothstep(-aa, aa, d_body));
    }

    let d_ant = if p.side {
        let a_base = V2(0.018, 0.21 * b);
        let t1 = V2(0.17, 0.64 * b);
        let t2 = V2(0.08, 0.66 * b);
        (seg(qb, a_base, t1).min(seg(qb, a_base, t2)) - 0.0085)
            .min(qb.sub(t1).len().min(qb.sub(t2).len()) - 0.020)
    } else {
        let fold_s = (p.fold * p.roll.sin()).clamp(-1.0, 1.0);
        let pos_f = fold_s.max(0.0);
        let neg_f = (-fold_s).max(0.0);
        let base_r = V2(0.018 * (1.0 - 2.0 * neg_f), 0.21 * b);
        let tip_r = V2(0.17 - 0.25 * neg_f, (0.62 + 0.02 * pos_f + 0.04 * neg_f) * b);
        let base_l = V2(-0.018 * (1.0 - 2.0 * pos_f), 0.21 * b);
        let tip_l = V2(-0.17 + 0.25 * pos_f, (0.62 + 0.02 * neg_f + 0.04 * pos_f) * b);
        (seg(qb, base_r, tip_r).min(seg(qb, base_l, tip_l)) - 0.0085)
            .min(qb.sub(tip_r).len().min(qb.sub(tip_l).len()) - 0.020)
    };
    if d_ant < aa {
        c_body = over(c_body, BLACK, 1.0 - smoothstep(-aa, aa, d_ant));
    }
    c_body
}

fn shade(q: V2, p: &Pose, v: &Var, aa: f32, anchor_q: V2) -> V4 {
    let mut acc = V4::default();
    let b = v.body;
    let cq = q.sub(anchor_q);
    let g_chrys = p.chrys.clamp(0.0, 1.0);
    let mut shell = 1e3_f32;
    let mut shell_d = 1e3_f32;

    if g_chrys > 0.005 {
        let mature_t = p.chrys_stage.clamp(0.0, 1.0);
        let open_t = (p.chrys_stage - 1.0).clamp(0.0, 1.0);
        let grow_fade = smoothstep(0.0, 0.25, g_chrys);
        let stalk = seg(cq, V2(0.0, 0.0), V2(0.0, -0.10 * g_chrys)) - 0.012;
        let cc = cq.sub(V2(0.0, -0.40 * g_chrys));
        let shell_r = V2(0.17, 0.30).mul(g_chrys.max(0.08));
        shell = sd_ellipse(cc, shell_r);
        let split_line = mix(-0.34, -0.17, open_t) * g_chrys;
        let split = cc.1 - split_line
            + (0.05 * open_t * g_chrys) * (cc.0 * 40.0 / g_chrys.max(0.2)).sin();
        shell_d = if open_t > 0.001 {
            shell.max(-split)
        } else {
            shell
        };
        if shell_d < aa {
            let rim = smoothstep(-0.06, 0.0, shell_d);
            let nx_c = (cc.0 / shell_r.0).clamp(-1.0, 1.0);
            let cyl_c = (1.0 - nx_c * nx_c).max(0.0).sqrt();
            let ny_c = (cc.1 / shell_r.1).clamp(-1.0, 1.0);
            let jade_c = V3(0.17, 0.48, 0.34).mix(
                V3(0.50, 0.85, 0.63),
                cyl_c * 0.80 + 0.20 * (-ny_c * 0.5 + 0.5),
            );
            let wing_glow = 0.5 + 0.5 * (cc.0 * 34.0 + cc.1 * 16.0).sin();
            let mature_c = V3(0.15, 0.17, 0.16).mix(
                V3(0.84, 0.40, 0.09),
                wing_glow * smoothstep(0.20, -0.25, ny_c) * cyl_c,
            );
            let closed_c = jade_c
                .mix(mature_c, mature_t * 0.84)
                .add(V3(0.14, 0.18, 0.15).mul(cyl_c.powf(6.0) * (1.0 - 0.5 * mature_t)));
            let crumple =
                0.5 + 0.5 * (cc.0 * 55.0 + cc.1 * 21.0).sin() * (cc.1 * 37.0 - cc.0 * 13.0).sin();
            let husk_c = V3(0.80, 0.86, 0.80).mix(V3(0.97, 0.98, 0.95), crumple * 0.6 + rim * 0.4);
            let mut sc = closed_c.mix(husk_c, open_t);
            let mut gold = 0.0_f32;
            let gs = g_chrys.max(0.25);
            for g in [-1.0_f32, 1.0] {
                gold = gold.max(
                    1.0 - smoothstep(
                        -aa,
                        aa,
                        cc.sub(V2(0.085 * g * gs, 0.20 * gs)).len() - 0.014 * gs,
                    ),
                );
                gold = gold.max(
                    1.0 - smoothstep(
                        -aa,
                        aa,
                        cc.sub(V2(0.06 * g * gs, -0.05 * gs)).len() - 0.010 * gs,
                    ),
                );
            }
            sc = sc.mix(V3(0.96, 0.78, 0.28), gold);
            let husk_a = 0.30 + 0.45 * rim + 0.25 * gold;
            let sa = mix(0.93, husk_a, open_t) * grow_fade * (1.0 - smoothstep(-aa, aa, shell_d));
            acc = over(acc, sc, sa);
        }
        if stalk < aa {
            acc = over(acc, BLACK, grow_fade * (1.0 - smoothstep(-aa, aa, stalk)));
        }
    }

    if p.bfly_alpha <= 0.002 {
        return acc;
    }

    let mut bfly_acc = V4::default();
    let leg_ext = p.legs.clamp(0.0, 1.0);
    if leg_ext > 0.015 {
        let belly_s = if !p.side && p.roll < 0.0 { -1.0 } else { 1.0 };
        let hips = [
            V2(-0.05 * belly_s, 0.09 * b),
            V2(-0.06 * belly_s, 0.03 * b),
            V2(-0.05 * belly_s, -0.03 * b),
        ];
        let grip = if g_chrys > 0.005 {
            anchor_q.add(V2(0.07 * belly_s, -0.60 * g_chrys))
        } else {
            anchor_q
        };
        let mut dl = 1e3_f32;
        for (i, hip) in hips.iter().enumerate() {
            let fi = i as f32 - 1.0;
            let target_foot = grip.add(V2(0.0, fi * 0.07));
            let foot = hip.mix(target_foot, leg_ext);
            let knee = hip.mix(foot, 0.5).add(V2(-0.06 * belly_s, 0.03 * fi).mul(leg_ext));
            dl = dl.min(seg(q, *hip, knee).min(seg(q, knee, foot)));
        }
        let lw = 0.010;
        if dl < lw + aa {
            let leg_a = (1.0 - smoothstep(lw - aa, lw + aa, dl)) * smoothstep(0.015, 0.20, leg_ext);
            bfly_acc = over(bfly_acc, BLACK, leg_a);
        }
    }

    if p.side {
        let wf = mix(0.42, 1.0, p.wing_unfurl.clamp(0.0, 1.0));
        let qf = PIVOT.add(rot(q.sub(PIVOT).mul(1.0 / wf), p.sweep - 0.06));
        let qh = PIVOT.add(rot(q.sub(PIVOT).mul(1.0 / wf), p.sweep - 0.30));
        let dh = hind_sd(qh, v) * wf;
        if dh < aa {
            let c = hind_color(qh, v, true, dh / wf, aa / wf, p.seed).mul(p.light);
            bfly_acc = over(bfly_acc, c, 1.0 - smoothstep(-aa, aa, dh));
        }
        let df = fore_sd(qf, v) * wf;
        if df < aa {
            let c = fore_color(qf, v, true, df / wf, aa / wf, p.seed).mul(p.light);
            bfly_acc = over(bfly_acc, c, 1.0 - smoothstep(-aa, aa, df));
        }
        let c_body = shade_body_and_antennae(q, p, b, aa);
        let mut bfly_comp = premul_over(c_body, bfly_acc);
        let mut emerge_clip = 0.0_f32;
        let mut clip_k = 1.0_f32;
        if g_chrys > 0.005 {
            emerge_clip = 1.0 - smoothstep(0.65, 0.95, p.wing_unfurl);
            let inside_cocoon = mix(
                1.0 - smoothstep(-aa, aa, shell),
                1.0,
                smoothstep(-0.46 * g_chrys, -0.60 * g_chrys, cq.1),
            );
            clip_k = mix(1.0, inside_cocoon, emerge_clip);
        }
        let vis_k = (p.bfly_alpha * clip_k).clamp(0.0, 1.0);
        bfly_comp = V4(
            bfly_comp.0 * vis_k,
            bfly_comp.1 * vis_k,
            bfly_comp.2 * vis_k,
            bfly_comp.3 * vis_k,
        );
        let mut out = premul_over(bfly_comp, acc);
        if emerge_clip > 0.01 && shell_d < aa {
            let veil_a = 0.34 * emerge_clip * (1.0 - smoothstep(-aa, aa, shell_d)) * bfly_comp.3;
            out = over(out, V3(0.90, 0.95, 0.90), veil_a);
        }
        return out;
    }

    // Top-view & continuous 3D wing-folding evaluation in back-to-front roll order
    let neg_sh = SHADOW_DIR.neg();
    let key_l = V3(neg_sh.dot(p.dorsal), neg_sh.dot(p.head), 1.25).norm();
    let hind_omega = 0.871 * p.fore_omega - 0.491 * p.fore_alpha;
    let hind_alpha = 0.491 * p.fore_omega + 0.871 * p.fore_alpha;
    let sweep_extra = MON_FLEX * (1.0 - p.fold) * (0.062 * p.fore_omega - 0.032 * p.fore_alpha);
    let fore_sweep = mix(0.0, p.sweep - 0.06, p.fold);
    let hind_sweep = mix(sweep_extra, p.sweep - 0.30, p.fold);

    let far_sgn = if p.roll >= 0.0 { 1.0 } else { -1.0 };
    let near_sgn = -far_sgn;
    let (c_far_raw, _, _) = eval_wing_side_25d(
        q,
        far_sgn,
        p,
        v,
        aa,
        hind_omega,
        hind_alpha,
        fore_sweep,
        hind_sweep,
        key_l,
    );
    let far_vis = 1.0 - smoothstep(0.86, 0.98, p.fold);
    let c_far = V4(
        c_far_raw.0 * far_vis,
        c_far_raw.1 * far_vis,
        c_far_raw.2 * far_vis,
        c_far_raw.3 * far_vis,
    );
    let (c_near, z_near, wx_near) = eval_wing_side_25d(
        q,
        near_sgn,
        p,
        v,
        aa,
        hind_omega,
        hind_alpha,
        fore_sweep,
        hind_sweep,
        key_l,
    );

    let qb = V2(
        q.0 + 0.012 * p.roll.sin() * (1.0 - p.fold),
        q.1 / (p.pitch * 0.65).cos().max(0.5),
    );
    let c_body = shade_body_and_antennae(qb, p, b, aa);
    let over_body = smoothstep(0.22, 0.44, z_near)
        * smoothstep(0.04, 0.16, wx_near - MON_X_HINGE)
        * (1.0 - p.fold);
    let body_over_wings = premul_over(c_body, premul_over(c_near, c_far));
    let near_over_body = premul_over(c_near, premul_over(c_body, c_far));
    let top_comp = body_over_wings.mix(near_over_body, over_body);
    let full_comp = premul_over(top_comp, bfly_acc);
    premul_over(full_comp, acc)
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
    p0: V2,
    p1: V2,
    p2: V2,
    p3: V2,
    perp: V2,
    amp: f32,
    k: f32,
    ph: f32,
}

impl Path {
    fn from_quad(a: V2, c: V2, b: V2, perp: V2, amp: f32, k: f32, ph: f32) -> Self {
        Self {
            p0: a,
            p1: a.mix(c, 2.0 / 3.0),
            p2: b.mix(c, 2.0 / 3.0),
            p3: b,
            perp,
            amp,
            k,
            ph,
        }
    }

    fn at(&self, s: f32) -> V2 {
        let is = 1.0 - s;
        let p = self
            .p0
            .mul(is * is * is)
            .add(self.p1.mul(3.0 * is * is * s))
            .add(self.p2.mul(3.0 * is * s * s))
            .add(self.p3.mul(s * s * s));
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

#[derive(Debug, Clone, Copy)]
struct FlapState {
    fore_elev: f32,
    hind_elev: f32,
    fore_omega: f32,
    fore_alpha: f32,
    pitch: f32,
    lift_bob: f32,
    surge: f32,
    glide: f32,
}

/// Asymmetric 2.5D wingbeat, phase-lagged hindwing & quadrature angular velocity/acceleration.
fn flap(t: f32, seed: u32) -> FlapState {
    let freq = mix(2.9, 4.1, hash01(seed, 21));
    let ph = t * freq * TAU
        + hash01(seed, 22) * TAU
        + 0.44 * (t * 1.17 + hash01(seed, 43) * TAU).sin();
    let gl = 0.5
        + 0.5
            * (t * 0.53 + hash01(seed, 23) * 9.0).sin()
            * (t * 0.21 + hash01(seed, 24) * 5.0).cos();
    let glide = smoothstep(0.58, 0.86, gl);

    let skew = 0.275;
    let ph_f = ph - skew * ph.sin();
    let dph_f = 1.0 - skew * ph.cos();
    let wave_f = (0.5 + 0.5 * ph_f.sin()).clamp(0.0, 1.0).powf(0.85);
    let glide_dihedral = 0.34 + 0.05 * (ph * 0.25).sin();
    let fore_elev = mix(mix(-0.36, 1.38, wave_f), glide_dihedral, glide);
    let fore_omega = (ph_f.cos() * dph_f).clamp(-1.15, 1.15) * (1.0 - glide);
    let fore_alpha = (-ph_f.sin() * dph_f).clamp(-1.15, 1.15) * (1.0 - glide);

    let ph_b = ph - 0.513;
    let ph_h = ph_b - skew * ph_b.sin();
    let wave_h = (0.5 + 0.5 * ph_h.sin()).clamp(0.0, 1.0).powf(0.85);
    let hind_elev = mix(mix(-0.34, 1.32, wave_h), glide_dihedral - 0.05, glide);

    let lift_bob = (ph_f + 1.15).sin() * (1.0 - glide);
    let surge = -(ph_f + 0.35).cos() * (1.0 - glide);
    let pitch_osc = (ph_f + 0.55).sin() * (1.0 - glide);
    let pitch = (0.26 + 0.10 * pitch_osc - 0.06 * glide) * 1.20;

    FlapState {
        fore_elev,
        hind_elev,
        fore_omega,
        fore_alpha,
        pitch,
        lift_bob,
        surge,
        glide,
    }
}

fn bask(t: f32, seed: u32) -> (f32, f32) {
    let slow = 0.5 + 0.5 * (t * 0.8 + hash01(seed, 25) * TAU).sin();
    let spike = (t * 0.37 + hash01(seed, 26) * TAU)
        .sin()
        .max(0.0)
        .powf(18.0);
    let bask_elev = 0.14 + 0.10 * slow + 1.22 * spike;
    (bask_elev, bask_elev - 0.04)
}

#[allow(clippy::too_many_arguments)]
fn apply_flight_frame(
    p: &mut Pose,
    path: &Path,
    u_path: f32,
    u_dir: f32,
    fl: &FlapState,
    t: f32,
    key: u32,
    flight_w: f32,
) -> f32 {
    let d0 = path.dir(u_path - 0.015);
    let d1 = path.dir(u_path + 0.015);
    let curv = d0.0 * d1.1 - d0.1 * d1.0;
    let roll = (curv * 9.5 + 0.08 * (t * 2.3 + hash01(key, 44) * TAU).sin())
        .clamp(-0.46, 0.46)
        * 1.20;
    let lat_wobble = (t * 3.4 + hash01(key, 45) * TAU).sin() * (1.0 - 0.6 * fl.glide);
    let yaw = 0.055 * lat_wobble * flight_w;
    p.set_top_frame(rot(path.dir(u_dir), yaw));
    let offset = p
        .head
        .mul(0.055 * p.scale * fl.surge)
        .add(p.dorsal.mul(0.03 * p.scale * lat_wobble))
        .add(V2(
            0.0,
            (-0.085 * fl.lift_bob + 0.07 * fl.glide) * p.scale,
        ));
    p.pos = path.at(u_path).add(offset.mul(flight_w));
    roll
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
    flock_seed: u32,
    t: f32,
    vp: V2,
    base_px: f32,
    irreg: f32,
    icon: Option<[f32; 4]>,
) -> ([Pose; 2], usize) {
    let sid = slot_id(slot, flock_seed);
    let (cyc, f) = cycle_seeded(slot, flock_seed, t);
    let key = cycle_key(sid, cyc);
    let per = period(sid);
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
        let c = a.mix(b, 0.5).add(perp.mul((h - 0.5) * 0.50 * len));
        Path::from_quad(a, c, b, perp, 0.07 * len, wav_k, ph)
    };

    let make_landing_path = |a: V2, b: V2, lead_off: V2, h: f32, ph: f32| -> Path {
        let ab = b.sub(a);
        let len = ab.len();
        let perp = V2(-ab.1, ab.0).mul(1.0 / len.max(1.0));
        let p2 = b.add(lead_off);
        let p1 = a.mix(p2, 0.45).add(perp.mul((h - 0.5) * 0.45 * len));
        Path {
            p0: a,
            p1,
            p2,
            p3: b,
            perp,
            amp: 0.06 * len,
            k: wav_k,
            ph,
        }
    };

    let make_takeoff_path = |a: V2, b: V2, launch_off: V2, h: f32, ph: f32| -> Path {
        let ab = b.sub(a);
        let len = ab.len();
        let perp = V2(-ab.1, ab.0).mul(1.0 / len.max(1.0));
        let p1 = a.add(launch_off);
        let p2 = p1.mix(b, 0.55).add(perp.mul((h - 0.5) * 0.45 * len));
        Path {
            p0: a,
            p1,
            p2,
            p3: b,
            perp,
            amp: 0.06 * len,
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
        let c = entry
            .mix(exitp, 0.5)
            .add(perp.mul((hash01(key, 29) - 0.5) * 0.55 * len_ab));
        let path = Path::from_quad(entry, c, exitp, perp, 0.07 * len_ab, wav_k, wav_ph);
        let fl = flap(t, key);
        p0.z = z_cyc;
        p0.scale = s_entry;
        let roll = apply_flight_frame(&mut p0, &path, u, u, &fl, t, key, 1.0);
        p0.fore_elev = fl.fore_elev;
        p0.hind_elev = fl.hind_elev;
        p0.fore_omega = fl.fore_omega;
        p0.fore_alpha = fl.fore_alpha;
        p0.roll = roll;
        p0.pitch = fl.pitch;
        p0.set_flight_shadow();
        return ([p0, p1], 1);
    }

    let t_in = mix(0.30, 0.21, z_cyc);
    let t_out = mix(0.25, 0.17, z_out);
    let t_perch = mix(0.26, 0.46, hash01(key, 13)).min(0.96 - t_in - t_out);
    let sh = hash01(key, 14);
    let has_icon = icon.is_some();
    let ic = icon.unwrap_or([0.0; 4]);
    let can_hang_below = has_icon && (ic[1] + ic[3] + 2.0 * base_px <= vp.1);
    // Perch style:
    //   0 = bask open-winged on glass
    //   2 = fly in & bask open-winged on icon
    //   3 = fly in & perch closed-winged on icon's top edge
    //   4 = fly in & hang upside-down below icon with NO cocoon
    //   5 = chrysalis/cocoon appears from bottom of icon -> butterfly slides out -> hangs -> flies off!
    let style = if has_icon {
        if can_hang_below {
            if sh < 0.24 {
                2
            } else if sh < 0.48 {
                3
            } else if sh < 0.76 {
                4
            } else {
                5
            }
        } else if sh < 0.46 {
            2
        } else {
            3
        }
    } else {
        0
    };

    let z_land = if has_icon { 0.74 } else { 0.90 };
    let mut s_land = base_px * mix(0.52, 1.30, z_land) * size_var;
    if has_icon {
        s_land =
            s_land.min(ic[2].max(ic[3]) * 1.05) * if style == 4 || style == 5 { 1.12 } else { 1.0 };
    }
    let along = hash01(key, 15);
    let rest_ang = (hash01(key, 16) - 0.5) * 2.2;

    if style == 5 {
        // Chrysalis Eclosion Episode (no flying-in butterfly!):
        //   0.00..0.08: jade chrysalis buds/descends from the bottom edge of the icon
        //   0.08..0.25: closed chrysalis sways & matures (orange/dark wing hint becomes visible)
        //   0.25..0.44: bottom splits open & butterfly slides downward out of the cocoon, unfurling wings
        //   0.44..0.78: butterfly hangs beneath the open cocoon husk drying its wings
        //   0.78..1.00: butterfly unfolds its wings, releases the cocoon rim & flies off while empty husk fades out!
        let t_eclose = mix(0.66, 0.86, hash01(key, 13));
        if f >= t_eclose {
            return ([p0, p1], 0);
        }
        let u_ec = f / t_eclose;
        let anchor = V2(ic[0] + ic[2] * mix(0.32, 0.68, along), ic[1] + ic[3] - 1.0);
        let sway = 0.065 * (t * 1.10 + along * TAU).sin() + 0.022 * (t * 2.6 + along * 3.0).sin();
        let full_hang_pos = anchor.add(rot(V2(0.10 * m_side, 0.90).mul(s_land), sway));
        let base_sweep = 1.32 + 0.10 * (hash01(key, 20) - 0.5);

        if u_ec < 0.78 {
            let chrys_grow = smoothstep(0.00, 0.08, u_ec).max(0.02);
            let mature = smoothstep(0.13, 0.24, u_ec);
            let open_t = smoothstep(0.24, 0.31, u_ec);
            let slide_t = smoothstep(0.255, 0.44, u_ec);
            let unfurl = smoothstep(0.26, 0.50, u_ec);
            let bfly_vis = smoothstep(0.245, 0.29, u_ec);

            let local_off = V2(
                mix(0.02, 0.10, slide_t) * m_side,
                mix(0.38, 0.90, slide_t),
            )
            .mul(s_land);

            let mut warm_flex = 0.0_f32;
            if u_ec > 0.66 {
                warm_flex = -0.045 * ((u_ec - 0.66) / 0.12 * PI).sin();
            }

            p0.scale = s_land;
            p0.z = z_land;
            p0.side = true;
            p0.anchor = anchor;
            p0.pos = anchor.add(rot(local_off, sway));
            p0.head = rot(V2(0.0, -1.0), sway);
            p0.dorsal = rot(V2(m_side, 0.0), sway);
            p0.sweep = mix(1.48, base_sweep, unfurl) + warm_flex;
            p0.chrys = chrys_grow;
            p0.chrys_stage = mature + open_t;
            p0.wing_unfurl = unfurl;
            p0.bfly_alpha = bfly_vis;
            p0.legs = smoothstep(0.30, 0.48, slide_t);
            p0.shadow = mix(0.16, 0.30, bfly_vis) * smoothstep(0.0, 0.08, u_ec);
            p0.shadow_off = SHADOW_DIR.mul(0.10 * s_land);
            p0.alpha = smoothstep(0.00, 0.04, u_ec);
            return ([p0, p1], 1);
        }

        // Stage 4 (0.78..1.00): butterfly continuously unfolds its wings from hanging posture,
        // releases the cocoon rim, banks level into top view, and flies off along `path_out`!
        let t_fly_sec = (0.22 * t_eclose * per).max(1.4);
        let u_out = ((u_ec - 0.78) / 0.22).clamp(0.0, 1.0);
        let u_man_out = (0.90 / t_fly_sec).clamp(0.16, 0.42);
        let m_open = smoothstep(0.0, u_man_out, u_out);
        let u_travel = ((u_out - 0.14 * u_man_out) / (1.0 - 0.14 * u_man_out).max(0.2)).clamp(0.0, 1.0);
        let s = u_travel * u_travel;

        let hang_base = anchor.add(V2(0.10 * m_side, 0.90).mul(s_land));
        let path_out = make_takeoff_path(
            hang_base,
            exitp,
            V2(0.95 * m_side * s_land, 0.42 * s_land),
            hash01(key, 30),
            wav_ph + 1.7,
        );
        let fl = flap(t, key);
        let fold = 1.0 - smoothstep(0.0, 0.80, m_open);
        let fold_h = 1.0 - smoothstep(0.04, 0.84, m_open);
        let lift = smoothstep(0.20, 1.0, m_open);
        let roll_sign = m_side;

        p0.z = mix(z_land, z_out, s);
        p0.scale = mix(s_land, s_exit, s);
        let fl_roll = apply_flight_frame(&mut p0, &path_out, s, s.max(0.005), &fl, t, key, lift);
        p0.pos = full_hang_pos.mix(p0.pos, smoothstep(0.08, 0.65, m_open));
        let start_head = rot(V2(0.0, -1.0), sway);
        let hd_ang = lerp_angle(angle_of(start_head), angle_of(p0.head), smoothstep(0.14, 0.94, m_open));
        p0.set_top_frame(dir_from_angle(hd_ang));

        let launch_fore = mix(-0.24, fl.fore_elev, smoothstep(0.35, 1.0, m_open));
        let launch_hind = mix(-0.20, fl.hind_elev, smoothstep(0.35, 1.0, m_open));
        p0.fore_elev = mix(launch_fore, PI * 0.5, fold);
        p0.hind_elev = mix(launch_hind, PI * 0.5, fold_h);
        p0.fore_omega = fl.fore_omega * (1.0 - fold);
        p0.fore_alpha = fl.fore_alpha * (1.0 - fold);
        let roll_closed_w = 1.0 - smoothstep(0.12, 0.92, m_open);
        p0.roll = mix(fl_roll * lift, roll_sign * (PI * 0.5), roll_closed_w);
        p0.pitch = fl.pitch * (1.0 - fold);
        p0.fold = fold;
        p0.sweep = base_sweep * (1.0 - smoothstep(0.0, 0.72, m_open));
        p0.anchor = anchor.add(rot(V2(0.07 * m_side, 0.60).mul(s_land), sway));
        p0.legs = 1.0 - smoothstep(0.10, 0.52, m_open);
        p0.set_flight_shadow();
        p0.shadow = mix(0.30, p0.shadow, lift);
        p0.shadow_off = SHADOW_DIR.mul(0.10 * s_land).mix(p0.shadow_off, lift);
        p0.alpha = 1.0;

        // Empty open cocoon husk lingering on the icon and gently fading out (no second ghost butterfly!)
        let husk_alpha = 1.0 - smoothstep(0.32, 0.90, u_out);
        if husk_alpha > 0.004 {
            p1.scale = s_land;
            p1.z = z_land;
            p1.side = true;
            p1.anchor = anchor;
            p1.pos = full_hang_pos;
            p1.head = rot(V2(0.0, -1.0), sway);
            p1.dorsal = rot(V2(m_side, 0.0), sway);
            p1.sweep = base_sweep;
            p1.chrys = 1.0;
            p1.chrys_stage = 2.0;
            p1.wing_unfurl = 1.0;
            p1.bfly_alpha = 0.0;
            p1.legs = 0.0;
            p1.shadow = 0.12;
            p1.shadow_off = SHADOW_DIR.mul(0.10 * s_land);
            p1.alpha = husk_alpha;
            return ([p0, p1], 2);
        }
        return ([p0, p1], 1);
    }

    if f >= t_in + t_perch + t_out {
        return ([p0, p1], 0);
    }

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
            // Flying-in hang (`style == 4`): hangs directly from the bottom edge of the icon with NO cocoon!
            perch.anchor = V2(ic[0] + ic[2] * mix(0.32, 0.68, along), ic[1] + ic[3] - 1.0);
            perch.chrys = 0.0;
            perch.anchor.add(V2(0.0, 0.25 * s_land))
        }
    };
    let sway = if style == 4 {
        0.07 * (t * 1.15 + along * TAU).sin() + 0.025 * (t * 2.7 + along * 3.0).sin()
    } else {
        0.0
    };
    perch.pos = q_pos;
    if style == 3 {
        perch.head = V2(m_side, 0.0);
        perch.dorsal = V2(0.0, -1.0);
        perch.sweep = 0.36 + 0.16 * (hash01(key, 20) - 0.5);
        perch.legs = 1.0;
    } else if style == 4 {
        perch.pos = perch.anchor.add(rot(q_pos.sub(perch.anchor), sway));
        perch.head = rot(V2(0.0, -1.0), sway);
        perch.dorsal = rot(V2(m_side, 0.0), sway);
        perch.sweep = 1.32 + 0.10 * (hash01(key, 20) - 0.5);
        perch.legs = 1.0;
    }

    let path_in = match style {
        3 => make_landing_path(
            entry,
            q_pos,
            V2(-1.25 * m_side * s_land, -0.95 * s_land),
            hash01(key, 29),
            wav_ph,
        ),
        4 => make_landing_path(
            entry,
            q_pos,
            V2(-0.45 * m_side * s_land, 1.40 * s_land),
            hash01(key, 29),
            wav_ph,
        ),
        _ => make_path(entry, q_pos, hash01(key, 29), wav_ph),
    };
    let path_out = match style {
        3 => make_takeoff_path(
            q_pos,
            exitp,
            V2(1.15 * m_side * s_land, -0.95 * s_land),
            hash01(key, 30),
            wav_ph + 1.7,
        ),
        4 => make_takeoff_path(
            q_pos,
            exitp,
            V2(0.95 * m_side * s_land, 0.42 * s_land),
            hash01(key, 30),
            wav_ph + 1.7,
        ),
        _ => make_path(q_pos, exitp, hash01(key, 30), wav_ph + 1.7),
    };
    let land_ang = angle_of(path_in.dir(1.0));
    let take_ang = angle_of(path_out.dir(0.0));
    let side_perch = perch.side;

    if f < t_in {
        let u = f / t_in;
        let s = 1.0 - (1.0 - u) * (1.0 - u);
        let fl = flap(t, key);
        if side_perch {
            // Continuous 3D landing maneuver: approach flare -> turn & roll into profile -> fold wings & reach legs!
            let u_man = (1.05 / (t_in * per).max(1.6)).clamp(0.14, 0.38);
            let m = smoothstep(1.0 - u_man, 1.0, u);
            let flight_w = 1.0 - m;
            let roll_sign = if style == 3 { -m_side } else { m_side };

            p0.z = mix(z_cyc, z_land, s);
            p0.scale = mix(s_entry, s_land, s);
            let fl_roll = apply_flight_frame(&mut p0, &path_in, s, s.min(0.995), &fl, t, key, flight_w);
            p0.pos = p0.pos.mix(perch.pos, smoothstep(0.45, 1.0, m));

            let hd_ang = lerp_angle(angle_of(p0.head), angle_of(perch.head), smoothstep(0.05, 0.92, m));
            p0.set_top_frame(dir_from_angle(hd_ang));

            let fold = smoothstep(0.20, 0.98, m);
            let fold_h = smoothstep(0.25, 1.0, m);
            let flare_w = smoothstep(0.0, 0.35, m);
            p0.fore_elev = mix(mix(fl.fore_elev, 0.95, flare_w), PI * 0.5, fold);
            p0.hind_elev = mix(mix(fl.hind_elev, 0.90, flare_w), PI * 0.5, fold_h);
            p0.fore_omega = fl.fore_omega * (1.0 - fold);
            p0.fore_alpha = fl.fore_alpha * (1.0 - fold);
            p0.roll = mix(fl_roll * flight_w, roll_sign * (PI * 0.5), smoothstep(0.16, 0.98, m));
            p0.pitch = fl.pitch * (1.0 - fold);
            p0.fold = fold;
            p0.sweep = perch.sweep * smoothstep(0.28, 1.0, m);
            p0.anchor = perch.anchor;
            p0.legs = smoothstep(0.36, 0.92, m);
            p0.set_flight_shadow();
            p0.shadow = mix(p0.shadow, perch.shadow, m);
            p0.shadow_off = p0.shadow_off.mix(perch.shadow_off, m);
            return ([p0, p1], 1);
        }

        let settle = smoothstep(0.78, 1.0, u);
        let flight_w = 1.0 - settle;
        p0.z = mix(z_cyc, z_land, s);
        p0.scale = mix(s_entry, s_land, s);
        let roll = apply_flight_frame(&mut p0, &path_in, s, s.min(0.995), &fl, t, key, flight_w);
        let (b_fore, b_hind) = bask(t, key);
        let (touch_fore, touch_hind) = if style == 2 {
            // Brief upward V-fold braking flare on icon touchdown before opening flat to bask
            (1.12, 1.06)
        } else {
            (b_fore, b_hind)
        };
        p0.fore_elev = mix(fl.fore_elev, touch_fore, settle);
        p0.hind_elev = mix(fl.hind_elev, touch_hind, settle);
        p0.fore_omega = fl.fore_omega * flight_w;
        p0.fore_alpha = fl.fore_alpha * flight_w;
        p0.roll = roll * flight_w;
        p0.pitch = mix(fl.pitch, 0.22, settle);
        p0.set_flight_shadow();
        p0.shadow = mix(p0.shadow, perch.shadow, settle);
        p0.shadow_off = p0.shadow_off.mix(perch.shadow_off, settle);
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
            let (mut b_fore, mut b_hind) = bask(t, key);
            if style == 2 {
                let perch_sec = (t_perch * per).max(1.2);
                let u_open = (0.48 / perch_sec).clamp(0.04, 0.22);
                let u_coil = (0.38 / perch_sec).clamp(0.04, 0.18);
                let open_w = smoothstep(0.0, u_open, u);
                let coil_w = smoothstep(1.0 - u_coil, 1.0, u);
                b_fore = mix(mix(1.12, b_fore, open_w), 1.08, coil_w);
                b_hind = mix(mix(1.06, b_hind, open_w), 1.02, coil_w);
            }
            p0.fore_elev = b_fore;
            p0.hind_elev = b_hind;
            p0.fore_omega = 0.0;
            p0.fore_alpha = 0.0;
            p0.roll = 0.0;
            p0.pitch = 0.22;
        }
        return ([p0, p1], 1);
    }

    let u = (f - t_in - t_perch) / t_out;
    let fl = flap(t, key);
    if side_perch {
        // Continuous 3D take-off maneuver: unfold & sweep wings open -> release legs -> roll level & climb!
        let u_man_out = (0.90 / (t_out * per).max(1.4)).clamp(0.14, 0.40);
        let m_open = smoothstep(0.0, u_man_out, u);
        let u_travel = ((u - 0.14 * u_man_out) / (1.0 - 0.14 * u_man_out).max(0.2)).clamp(0.0, 1.0);
        let s = u_travel * u_travel;
        let fold = 1.0 - smoothstep(0.0, 0.80, m_open);
        let fold_h = 1.0 - smoothstep(0.04, 0.84, m_open);
        let lift = smoothstep(0.20, 1.0, m_open);
        let roll_sign = if style == 3 { -m_side } else { m_side };

        p0.z = mix(z_land, z_out, s);
        p0.scale = mix(s_land, s_exit, s);
        let fl_roll = apply_flight_frame(&mut p0, &path_out, s, s.max(0.005), &fl, t, key, lift);
        p0.pos = perch.pos.mix(p0.pos, smoothstep(0.08, 0.65, m_open));
        let hd_ang = lerp_angle(angle_of(perch.head), angle_of(p0.head), smoothstep(0.14, 0.94, m_open));
        p0.set_top_frame(dir_from_angle(hd_ang));

        let launch_fore = mix(-0.24, fl.fore_elev, smoothstep(0.35, 1.0, m_open));
        let launch_hind = mix(-0.20, fl.hind_elev, smoothstep(0.35, 1.0, m_open));
        p0.fore_elev = mix(launch_fore, PI * 0.5, fold);
        p0.hind_elev = mix(launch_hind, PI * 0.5, fold_h);
        p0.fore_omega = fl.fore_omega * (1.0 - fold);
        p0.fore_alpha = fl.fore_alpha * (1.0 - fold);
        let roll_closed_w = 1.0 - smoothstep(0.12, 0.92, m_open);
        p0.roll = mix(fl_roll * lift, roll_sign * (PI * 0.5), roll_closed_w);
        p0.pitch = fl.pitch * (1.0 - fold);
        p0.fold = fold;
        p0.sweep = perch.sweep * (1.0 - smoothstep(0.0, 0.72, m_open));
        p0.anchor = perch.anchor;
        p0.legs = 1.0 - smoothstep(0.10, 0.52, m_open);
        p0.set_flight_shadow();
        p0.shadow = mix(perch.shadow, p0.shadow, lift);
        p0.shadow_off = perch.shadow_off.mix(p0.shadow_off, lift);
        return ([p0, p1], 1);
    }

    let s = u * u;
    let lift = smoothstep(0.0, 0.22, u);
    p0.z = mix(z_land, z_out, s);
    p0.scale = mix(s_land, s_exit, s);
    let roll = apply_flight_frame(&mut p0, &path_out, s, s.max(0.005), &fl, t, key, lift);
    let (b_fore, b_hind) = bask(t, key);
    let (start_fore, start_hind) = if style == 2 { (1.08, 1.02) } else { (b_fore, b_hind) };
    p0.fore_elev = mix(start_fore, fl.fore_elev, lift);
    p0.hind_elev = mix(start_hind, fl.hind_elev, lift);
    p0.fore_omega = fl.fore_omega * lift;
    p0.fore_alpha = fl.fore_alpha * lift;
    p0.roll = roll * lift;
    p0.pitch = mix(0.22, fl.pitch, lift);
    p0.set_flight_shadow();
    p0.shadow = mix(perch.shadow, p0.shadow, lift);
    p0.shadow_off = perch.shadow_off.mix(p0.shadow_off, lift);
    ([p0, p1], 1)
}

fn render_pose(px: V2, p: &Pose, irreg: f32, eff_int: f32) -> V4 {
    if p.alpha <= 0.003 {
        return V4::default();
    }
    let d = px.sub(p.pos);
    let s = p.scale.max(1.0);
    let reach = s * if p.chrys > 0.005 { 2.1 } else { 1.60 } + p.shadow_off.len() + 4.0;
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
        let anchor_qs = V2(
            p.anchor.sub(p.pos).sub(p.shadow_off).dot(p.dorsal),
            p.anchor.sub(p.pos).sub(p.shadow_off).dot(p.head),
        )
        .mul(1.0 / s);
        let blur = 0.04 + p.shadow_off.len() / s * 0.18;
        let sil = silhouette(qs, p, &v, blur, anchor_qs);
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
    evaluate_global_monarchs_seeded(lx, ly, w, h, t_sec, params, perch_icons, 0)
}

/// Per-flock seeded variant of [`evaluate_global_monarchs`].
#[allow(clippy::too_many_arguments)]
pub fn evaluate_global_monarchs_seeded(
    lx: f32,
    ly: f32,
    w: f32,
    h: f32,
    t_sec: f32,
    params: MonarchParams,
    perch_icons: &[Option<[f32; 4]>; MAX_SLOTS],
    flock_seed: u32,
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
        let (poses, np) = slot_poses(i as u32, flock_seed, t_sec, vp, base_px, irreg, *icon);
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
    let mat_id = ShaderMaterialId::GlobalMonarchButterflies as u32 as f32;
    let (start_w, end_x, end_y, border_x, params) = if p.side {
        let side_params = if p.chrys > 0.005 {
            [
                p.chrys_stage.clamp(0.0, 2.0),
                p.wing_unfurl.clamp(0.0, 1.0),
                p.bfly_alpha.clamp(0.0, 1.0),
                mat_id,
            ]
        } else {
            [0.0, 1.0, 1.0, mat_id]
        };
        (1.0, 2.0, p.sweep, p.light, side_params)
    } else {
        let sweep_q = (p.sweep.clamp(0.0, 2.0) * 2048.0).round();
        let packed_pitch_sweep = sweep_q * 4.0 + (p.pitch.clamp(-0.8, 1.8) + 1.0);
        (
            p.fore_elev,
            p.fold.clamp(0.0, 1.0),
            p.hind_elev,
            p.fore_omega,
            [2.0 + p.fore_alpha, 2.0 + p.roll, packed_pitch_sweep, mat_id],
        )
    };
    SdfPrimitiveInstance {
        // Zero-area rect & clip: the record itself never rasterizes any fragment.
        rect: [0.0; 4],
        corner_radii: [pos.0, pos.1, p.head.0, p.head.1],
        clip_rect: [0.0; 4],
        fill_color_start: [p.dorsal.0, p.dorsal.1, p.scale, start_w],
        fill_color_end: [end_x, end_y, p.z, p.alpha],
        border_color: [
            border_x,
            p.chrys.clamp(0.0, 1.0),
            p.legs.clamp(0.0, 1.0),
            p.seed as f32,
        ],
        shadow_color: [anchor.0, anchor.1, p.shadow, p.shadow_off.len()],
        params,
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
    pose_instances_seeded(overlay_rect, t_sec, params, perch_icons, 0)
}

/// Per-flock seeded variant of [`pose_instances`].
pub fn pose_instances_seeded(
    overlay_rect: [f32; 4],
    t_sec: f32,
    params: MonarchParams,
    perch_icons: &[Option<[f32; 4]>; MAX_SLOTS],
    flock_seed: u32,
) -> Vec<SdfPrimitiveInstance> {
    let origin = V2(overlay_rect[0], overlay_rect[1]);
    let vp = V2(overlay_rect[2].max(1.0), overlay_rect[3].max(1.0));
    let dens = normalized_density(params.density);
    let irreg = params.variation.clamp(0.0, 1.0);
    let base_px = 0.072 * vp.0.min(vp.1).max(280.0) * params.size_scale.clamp(0.40, 2.00);
    let mut out = Vec::with_capacity(MAX_POSES);
    for (i, icon) in perch_icons.iter().enumerate().take(active_slots(dens)) {
        let local_icon = icon.map(|r| [r[0] - origin.0, r[1] - origin.1, r[2], r[3]]);
        let (poses, np) = slot_poses(i as u32, flock_seed, t_sec, vp, base_px, irreg, local_icon);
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
    butterfly_positions_seeded(w, h, t_sec, params, perch_icons, 0)
}

/// Per-flock seeded variant of [`butterfly_positions`].
pub fn butterfly_positions_seeded(
    w: f32,
    h: f32,
    t_sec: f32,
    params: MonarchParams,
    perch_icons: &[Option<[f32; 4]>; MAX_SLOTS],
    flock_seed: u32,
) -> Vec<(usize, [f32; 2], f32)> {
    let dens = normalized_density(params.density);
    let irreg = params.variation.clamp(0.0, 1.0);
    let vp = V2(w.max(1.0), h.max(1.0));
    let base_px = 0.072 * vp.0.min(vp.1).max(280.0) * params.size_scale.clamp(0.40, 2.00);
    let mut out = Vec::new();
    for (i, icon) in perch_icons.iter().enumerate().take(active_slots(dens)) {
        let (poses, np) = slot_poses(i as u32, flock_seed, t_sec, vp, base_px, irreg, *icon);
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
                assert!(r.params[0] >= 0.0, "params[0] must stay non-negative");
                assert!(r.params[1] >= 0.0, "params[1] must stay non-negative");
                let halo = r.params[1] * 2.5 + r.params[0] + 3.0;
                assert!(halo > 0.0, "pose halo must stay positive so records never rasterize");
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

    #[test]
    fn distinct_flock_seeds_produce_independent_per_screen_flocks() {
        let params = MonarchParams {
            density: 0.85,
            ..Default::default()
        };
        let p0 = butterfly_positions_seeded(412.0, 860.0, 4.2, params, &NONE, 0);
        let p0_default = butterfly_positions(412.0, 860.0, 4.2, params, &NONE);
        assert_eq!(p0, p0_default, "flock_seed == 0 must match default unseeded behavior");

        let p1 = butterfly_positions_seeded(412.0, 860.0, 4.2, params, &NONE, 1);
        let p2 = butterfly_positions_seeded(412.0, 860.0, 4.2, params, &NONE, 2);
        assert_ne!(p1, p2, "different home screen flock seeds must yield distinct butterfly positions");
        assert_ne!(p0, p1, "seeded screen flock must differ from seed 0");
    }

    #[test]
    fn flying_hang_has_no_cocoon_and_cocoon_eclosion_slides_butterfly_out_hangs_and_flies_off() {
        let vp = V2(400.0, 860.0);
        let base_px = 0.072 * 400.0;
        let icon = Some([160.0, 260.0, 72.0, 72.0]);
        let mut found_fly_hang = false;
        let mut found_eclosion = false;

        // Scan cycles of slot 0 to verify both `style == 4` (fly-in hang, NEVER has cocoon) and
        // `style == 5` (cocoon appears -> butterfly slides out -> hangs -> flies off)!
        let per = period(0);
        let phase0 = hash01(0, 11);
        for cyc in 0..300u32 {
            let key = cycle_key(0, cyc);
            if !cycle_perches(key) {
                continue;
            }
            let sh = hash01(key, 14);
            let t_cyc_start = ((cyc as f32) - phase0).max(0.0) * per + 0.001;
            if (cyc as f32) < phase0 {
                continue;
            }

            if (0.48..0.76).contains(&sh) {
                // `style == 4`: flying-in hang — must fly in at start (`!side`) and hang with NO cocoon (`chrys == 0`)!
                let (p_early, n_early) = slot_poses(0, 0, t_cyc_start + 0.05 * per, vp, base_px, 0.5, icon);
                let (p_mid, n_mid) = slot_poses(0, 0, t_cyc_start + 0.42 * per, vp, base_px, 0.5, icon);
                assert!(n_early >= 1 && !p_early[0].side && p_early[0].chrys == 0.0);
                assert!(n_mid >= 1 && p_mid[0].side && p_mid[0].chrys == 0.0);
                found_fly_hang = true;
            } else if sh >= 0.76 && !found_eclosion {
                // `style == 5`: chrysalis eclosion!
                let t_eclose = mix(0.66, 0.86, hash01(key, 13));
                let t_at = |u_ec: f32| t_cyc_start + (u_ec * t_eclose) * per;

                // 1. Stage 1 (`u_ec = 0.10`): closed jade cocoon hanging at icon bottom, NO butterfly out yet!
                let (p_closed, n_closed) = slot_poses(0, 0, t_at(0.10), vp, base_px, 0.5, icon);
                assert_eq!(n_closed, 1);
                assert!(
                    p_closed[0].side
                        && p_closed[0].chrys > 0.95
                        && p_closed[0].chrys_stage < 0.5
                        && p_closed[0].bfly_alpha == 0.0,
                    "Stage 1 must show intact closed cocoon with butterfly still inside"
                );
                // Verify closed cocoon renders jade-green pixels right below the icon bottom (`y = 332 + ~12`)
                let ax = p_closed[0].anchor.0;
                let ay = p_closed[0].anchor.1;
                let c_jade = render_pose(V2(ax, ay + 0.40 * p_closed[0].scale), &p_closed[0], 0.5, 1.0);
                assert!(
                    c_jade.3 > 0.70 && c_jade.1 > c_jade.0 && c_jade.1 > c_jade.2,
                    "closed monarch chrysalis must render jade-green pixels below icon: {c_jade:?}"
                );

                // 2. Stage 2 (`u_ec = 0.30` -> `0.40`): cocoon opens and butterfly slides downward!
                let (p_slide0, _) = slot_poses(0, 0, t_at(0.28), vp, base_px, 0.5, icon);
                let (p_slide1, _) = slot_poses(0, 0, t_at(0.38), vp, base_px, 0.5, icon);
                let (p_hang, _) = slot_poses(0, 0, t_at(0.60), vp, base_px, 0.5, icon);
                assert!(
                    p_slide1[0].pos.1 > p_slide0[0].pos.1 + 3.0
                        && p_hang[0].pos.1 > p_slide1[0].pos.1 + 2.0,
                    "butterfly must slide downward out of the cocoon ({} -> {} -> {})",
                    p_slide0[0].pos.1,
                    p_slide1[0].pos.1,
                    p_hang[0].pos.1
                );
                assert!(
                    p_hang[0].chrys > 0.99
                        && p_hang[0].chrys_stage > 1.95
                        && p_hang[0].wing_unfurl > 0.99
                        && p_hang[0].bfly_alpha > 0.99,
                    "Stage 3 must hang full-sized beneath the open cocoon"
                );

                // 3. Stage 4 (`u_ec = 0.92`): butterfly has flown off (`!p0.side`, `p0.chrys == 0`)!
                let (p_fly, n_fly) = slot_poses(0, 0, t_at(0.92), vp, base_px, 0.5, icon);
                assert!(
                    n_fly >= 1 && !p_fly[0].side && p_fly[0].chrys == 0.0,
                    "Stage 4 butterfly must fly off in top-view 2.5D flight without carrying the cocoon"
                );
                found_eclosion = true;
            }
            if found_fly_hang && found_eclosion {
                break;
            }
        }
        assert!(found_fly_hang, "must observe fly-in hanging cycles without cocoon");
        assert!(found_eclosion, "must observe cocoon appearance + butterfly slide-out + hang + fly-off cycles");
    }

    #[test]
    fn wing_fold_landing_and_takeoff_animate_continuously_without_crossfade_or_snap() {
        let vp = V2(400.0, 860.0);
        let base_px = 0.072 * 400.0;
        let icon = Some([160.0, 260.0, 72.0, 72.0]);
        let per = period(0);
        let phase0 = hash01(0, 11);

        let mut checked_top_left = false;
        let mut checked_top_right = false;
        let mut checked_hang_left = false;
        let mut checked_hang_right = false;

        let mean_frame_diff = |p_a: &Pose, p_b: &Pose| -> f32 {
            let r = (p_a.scale * 1.15) as i32;
            let cx = p_a.pos.0.round() as i32;
            let cy = p_a.pos.1.round() as i32;
            let mut sum = 0.0_f32;
            let mut cnt = 0usize;
            for dy in (-r..=r).step_by(2) {
                for dx in (-r..=r).step_by(2) {
                    let px = V2((cx + dx) as f32, (cy + dy) as f32);
                    let ca = render_pose(px, p_a, 0.5, 1.0);
                    let cb = render_pose(px, p_b, 0.5, 1.0);
                    sum += ((ca.0 - cb.0).abs() + (ca.1 - cb.1).abs() + (ca.2 - cb.2).abs() + (ca.3 - cb.3).abs()) * 0.25;
                    cnt += 1;
                }
            }
            sum / (cnt.max(1) as f32)
        };

        for cyc in 1..400u32 {
            if (cyc as f32) < phase0 {
                continue;
            }
            let key = cycle_key(0, cyc);
            if !cycle_perches(key) {
                continue;
            }
            let sh = hash01(key, 14);
            let is_top = (0.24..0.48).contains(&sh);
            let is_hang = (0.48..0.76).contains(&sh);
            if !is_top && !is_hang {
                continue;
            }
            let m_neg = hash01(key, 6) < 0.5;
            if is_top && m_neg && checked_top_left {
                continue;
            }
            if is_top && !m_neg && checked_top_right {
                continue;
            }
            if is_hang && m_neg && checked_hang_left {
                continue;
            }
            if is_hang && !m_neg && checked_hang_right {
                continue;
            }

            let z_cyc = hash01(key, 4).powf(0.85);
            let z_out = hash01(key, 19).powf(0.85);
            let t_in = mix(0.30, 0.21, z_cyc);
            let t_out = mix(0.25, 0.17, z_out);
            let t_perch = mix(0.26, 0.46, hash01(key, 13)).min(0.96 - t_in - t_out);
            let t_cyc_start = ((cyc as f32) - phase0) * per;

            // 1. Landing transition: verify single-pose (no cross-fade!), intermediate wing-folding, and smooth position
            let t_land = t_cyc_start + t_in * per;
            let dt = 1.0 / 120.0;
            let mut saw_mid_fold_in = false;
            let mut prev_pos: Option<V2> = None;
            for step in -140..=24 {
                let t = t_land + (step as f32) * dt;
                let (poses, np) = slot_poses(0, 0, t, vp, base_px, 0.5, icon);
                assert_eq!(np, 1, "Landing must use a single continuous 3D butterfly pose, never a 2-pose cross-fade");
                assert!(
                    (poses[0].alpha - 1.0).abs() < 1e-4,
                    "Landing butterfly must stay at full opacity 1.0 (got {})",
                    poses[0].alpha
                );
                if !poses[0].side && (0.20..0.80).contains(&poses[0].fold) {
                    saw_mid_fold_in = true;
                }
                if let Some(pp) = prev_pos {
                    let step_dist = poses[0].pos.sub(pp).len();
                    assert!(
                        step_dist < 3.5,
                        "Landing position must move continuously without jumping (step_dist={step_dist} at step={step})"
                    );
                }
                prev_pos = Some(poses[0].pos);
            }
            assert!(saw_mid_fold_in, "Landing must pass through intermediate 3D wing-fold states");

            // Verify pixel continuity right across the `f = t_in` boundary (`!side, fold~1` -> `side == true`)
            let (p_before_land, _) = slot_poses(0, 0, t_land - 0.001, vp, base_px, 0.5, icon);
            let (p_after_land, _) = slot_poses(0, 0, t_land + 0.001, vp, base_px, 0.5, icon);
            assert!(!p_before_land[0].side && p_after_land[0].side);
            let diff_land = mean_frame_diff(&p_before_land[0], &p_after_land[0]);
            assert!(
                diff_land < 0.012,
                "Rendered butterfly must match seamlessly across touchdown boundary (diff={diff_land}, is_top={is_top}, m_neg={m_neg})"
            );

            // 2. Take-off transition: verify single-pose, intermediate wing-unfolding, and pixel continuity across liftoff
            let t_take = t_cyc_start + (t_in + t_perch) * per;
            let mut saw_mid_fold_out = false;
            prev_pos = None;
            for step in -24..=140 {
                let t = t_take + (step as f32) * dt;
                let (poses, np) = slot_poses(0, 0, t, vp, base_px, 0.5, icon);
                assert_eq!(np, 1, "Take-off must use a single continuous 3D butterfly pose, never a 2-pose cross-fade");
                assert!(
                    (poses[0].alpha - 1.0).abs() < 1e-4,
                    "Take-off butterfly must stay at full opacity 1.0 (got {})",
                    poses[0].alpha
                );
                if !poses[0].side && (0.20..0.80).contains(&poses[0].fold) {
                    saw_mid_fold_out = true;
                }
                if let Some(pp) = prev_pos {
                    let step_dist = poses[0].pos.sub(pp).len();
                    assert!(
                        step_dist < 3.5,
                        "Take-off position must move continuously without jumping (step_dist={step_dist} at step={step})"
                    );
                }
                prev_pos = Some(poses[0].pos);
            }
            assert!(saw_mid_fold_out, "Take-off must pass through intermediate 3D wing-unfold states");

            let (p_before_take, _) = slot_poses(0, 0, t_take - 0.001, vp, base_px, 0.5, icon);
            let (p_after_take, _) = slot_poses(0, 0, t_take + 0.001, vp, base_px, 0.5, icon);
            assert!(p_before_take[0].side && !p_after_take[0].side);
            let diff_take = mean_frame_diff(&p_before_take[0], &p_after_take[0]);
            assert!(
                diff_take < 0.012,
                "Rendered butterfly must match seamlessly across take-off boundary (diff={diff_take}, is_top={is_top}, m_neg={m_neg})"
            );

            if is_top && m_neg {
                checked_top_left = true;
            } else if is_top {
                checked_top_right = true;
            } else if m_neg {
                checked_hang_left = true;
            } else {
                checked_hang_right = true;
            }
            if checked_top_left && checked_top_right && checked_hang_left && checked_hang_right {
                break;
            }
        }
        assert!(
            checked_top_left && checked_top_right && checked_hang_left && checked_hang_right,
            "Must verify all 4 combinations of top/hang x left/right orientation"
        );
    }
}
