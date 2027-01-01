// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
#version 450

#include "include/fx_common.glsl"
#include "include/fx_rising_smoke_lib.glsl"

void main() {
    SdfInstance inst = u_instances.instances[v_inst_idx];
    float dist;
    float px_scale;
    float edge_aa;
    if (!eval_clipped_shape_aa(inst, inst.corner_radii, dist, px_scale, edge_aa)) {
        out_color = vec4(0.0);
        return;
    }
    vec4 start_c = inst.fill_color_start;
    vec4 end_c = inst.fill_color_end;
    vec2 uv = clamp((v_px - inst.rect.xy) / max(inst.rect.zw, vec2(1.0)), 0.0, 1.0);
    float atmo_density = (end_c.a > 1.5) ? clamp(end_c.x, 0.0, 1.0) : 0.65;
    float atmo_irreg = (end_c.a > 1.5) ? clamp(end_c.y, 0.0, 1.0) : 0.70;
    float atmo_scale = (end_c.a > 1.5 && end_c.z > 0.05) ? clamp(end_c.z, 0.40, 2.00) : 1.0;
    bool has_page_meta = abs(inst.shadow_color.y - 1720.0) < 0.5;
    float stateless_spd = (inst.shadow_color.w > 0.01) ? inst.shadow_color.w : 1.0;
    float page_t = has_page_meta ? inst.shadow_color.x : (pc.time_sec * stateless_spd);
    float page_seed = has_page_meta ? inst.shadow_color.z : 0.0;
    bool has_smoke_style = inst.border_color.w >= 0.5;
    vec3 smoke_pri = has_smoke_style ? start_c.rgb : vec3(0.925, 0.949, 0.980);
    vec3 smoke_sec = has_smoke_style ? inst.border_color.rgb : vec3(0.365, 0.408, 0.471);
    float smoke_blk = has_smoke_style ? clamp(inst.border_color.w - 1.0, 0.0, 1.0) : 0.35;
    bool smoke_rainbow = has_smoke_style && (end_c.w > 2.5);
    vec4 fill = evaluate_global_rising_smoke(
        v_px - inst.rect.xy,
        uv,
        pc.pointer - inst.rect.xy,
        page_t,
        start_c.a,
        atmo_density,
        atmo_irreg,
        atmo_scale,
        page_seed,
        smoke_pri,
        smoke_sec,
        smoke_blk,
        smoke_rainbow
    );
    write_effect_color(fill, edge_aa);
}
