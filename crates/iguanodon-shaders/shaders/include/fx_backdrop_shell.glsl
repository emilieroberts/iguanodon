// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
// Lightweight SDF card/backdrop shell (drop shadow + optional border stroke + anti-aliased edge).
bool eval_backdrop_clip_and_shadow(SdfInstance inst, out float dist, out float px_scale, out vec2 uv) {
    if (v_px.x < inst.clip_rect.x || v_px.y < inst.clip_rect.y ||
        v_px.x > inst.clip_rect.x + inst.clip_rect.z ||
        v_px.y > inst.clip_rect.y + inst.clip_rect.w) {
        out_color = vec4(0.0);
        dist = 1e6;
        px_scale = 1.0;
        uv = vec2(0.0);
        return false;
    }
    dist = eval_sdf_shape(v_px, inst.rect, inst.corner_radii, inst.params.z);
    px_scale = max(pc.pixel_scale, 1.0);
    if (dist * px_scale > 0.5) {
        float shadow_blur = inst.params.y;
        float sh_alpha = 0.0;
        if (shadow_blur > 0.5 && dist < shadow_blur * 2.0) {
            float t = 1.0 - (dist / (shadow_blur * 2.0));
            sh_alpha = clamp(t * t * inst.shadow_color.a, 0.0, 1.0);
        }
        out_color = (sh_alpha <= 0.002)
            ? vec4(0.0)
            : vec4(clamp(inst.shadow_color.rgb, 0.0, 1.0), sh_alpha);
        uv = vec2(0.0);
        return false;
    }
    uv = clamp((v_px - inst.rect.xy) / max(inst.rect.zw, vec2(1.0)), 0.0, 1.0);
    return true;
}

void finish_backdrop_with_border(SdfInstance inst, float dist, float px_scale, vec2 uv, vec4 fill) {
    float border_w = inst.params.x;
    if (border_w > 0.0) {
        float glow_gain = (inst.border_color.a > 0.01 && inst.border_color.a <= 1.20)
            ? clamp(inst.border_color.a, 0.08, 1.15)
            : 0.75;
        float dist_gain = (inst.corner_radii.w < -0.01)
            ? clamp(-inst.corner_radii.w, 0.08, 1.15)
            : 0.50;
        float dist_t = clamp((dist_gain - 0.10) / 0.90, 0.0, 1.0);
        float ctrl_reach_mul = 0.018 + 0.830 * pow(dist_t, 0.96);
        if (dist > -border_w - 3.0 * ctrl_reach_mul) {
            float rim_t = clamp(1.0 - clamp((-dist) / (border_w + 3.0 * ctrl_reach_mul), 0.0, 1.0), 0.0, 1.0);
            vec3 fiery_rgb = evaluate_pulsing_rotating_fiery_border(uv.x, uv.y, pc.time_sec);
            float prev_a = fill.a;
            fill = mix(fill, vec4(fiery_rgb, 1.0), clamp(rim_t * rim_t * 0.52 * glow_gain, 0.0, 0.82));
            fill.a = max(prev_a, rim_t * 0.80 * glow_gain);
        }
        if ((dist + border_w) * px_scale > -0.5) {
            float inner_aa = clamp((dist + border_w) * px_scale + 0.5, 0.0, 1.0);
            float stroke_scale = clamp(0.24 + 0.76 * glow_gain, 0.16, 1.0);
            vec3 fiery_rgb = evaluate_pulsing_rotating_fiery_border(uv.x, uv.y, pc.time_sec);
            float bc_a = (inst.border_color.a <= 1.20) ? inst.border_color.a : 0.75;
            vec4 bc = vec4(fiery_rgb, clamp(max(bc_a, 0.35), 0.20, 0.96) * stroke_scale);
            float eff_ba = bc.a * inner_aa;
            float next_a = max(fill.a, eff_ba);
            fill = mix(fill, bc, eff_ba);
            fill.a = next_a;
        }
    }
    float edge_aa = clamp(0.5 - dist * px_scale, 0.0, 1.0);
    write_effect_color(fill, edge_aa);
}
