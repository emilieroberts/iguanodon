// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
#version 450

#include "include/fx_common.glsl"
#include "include/fx_backdrop_shell.glsl"
#include "include/fx_aurora_lib.glsl"

void main() {
    SdfInstance inst = u_instances.instances[v_inst_idx];
    float dist;
    float px_scale;
    vec2 uv;
    if (!eval_backdrop_clip_and_shadow(inst, dist, px_scale, uv)) {
        return;
    }
    vec4 fill = evaluate_aurora_luminosity(
        uv.x,
        uv.y,
        v_px - inst.rect.xy,
        pc.pointer - inst.rect.xy,
        pc.time_sec,
        inst.fill_color_start
    );
    finish_backdrop_with_border(inst, dist, px_scale, uv, fill);
}
