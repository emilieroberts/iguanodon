// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
#version 450
#extension GL_EXT_control_flow_attributes : enable

#include "include/fx_common.glsl"
#include "include/fx_monarchs_lib.glsl"

void main() {
    SdfInstance inst = u_instances.instances[v_inst_idx];
    float dist;
    float px_scale;
    float edge_aa;
    if (!eval_clipped_shape_aa(inst, inst.corner_radii, dist, px_scale, edge_aa)) {
        out_color = vec4(0.0);
        return;
    }
    float mon_irreg = (inst.fill_color_end.a > 1.5) ? clamp(inst.fill_color_end.y, 0.0, 1.0) : 0.50;
    vec4 fill = evaluate_global_monarchs(v_px, v_inst_idx, inst.shadow_color, inst.fill_color_start.a, mon_irreg);
    write_effect_color(fill, edge_aa);
}
