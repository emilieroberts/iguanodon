// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
#version 450
#extension GL_EXT_control_flow_attributes : enable

#include "include/fx_common.glsl"
#include "include/fx_snowflakes_lib.glsl"

void main() {
    SdfInstance inst = u_instances.instances[v_inst_idx];
    float dist;
    float px_scale;
    float edge_aa;
    if (!eval_clipped_shape_aa(inst, vec4(0.0), dist, px_scale, edge_aa)) {
        out_color = vec4(0.0);
        return;
    }
    vec4 fill = evaluate_snowflake_quad_instance(v_px, inst);
    write_effect_color(fill, edge_aa);
}
