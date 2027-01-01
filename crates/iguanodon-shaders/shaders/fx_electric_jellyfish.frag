// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
#version 450

#include "include/fx_common.glsl"
#include "include/fx_backdrop_shell.glsl"
#include "include/fx_electric_jellyfish_lib.glsl"

void main() {
    SdfInstance inst = u_instances.instances[v_inst_idx];
    float dist;
    float px_scale;
    vec2 uv;
    if (!eval_backdrop_clip_and_shadow(inst, dist, px_scale, uv)) {
        return;
    }
    vec4 start_c = inst.fill_color_start;
    vec4 end_c = inst.fill_color_end;
    vec4 fill = mix(start_c, end_c, uv.y);
    float avg_luma = (start_c.r + start_c.g + start_c.b + end_c.r + end_c.g + end_c.b) * 0.5;
    bool dark_theme = avg_luma < 1.5;
    vec4 jelly = evaluate_electric_jellyfish_backdrop(
        uv.x,
        uv.y,
        max(inst.rect.z, 1.0),
        max(inst.rect.w, 1.0),
        pc.time_sec,
        dark_theme
    );
    if (inst.border_color.a > 1.25) {
        vec3 tint_rgb = (inst.border_color.a > 1.75)
            ? color_cycling_spectrum(fract(pc.time_sec * 0.05 + uv.x * 0.25 + uv.y * 0.15)).rgb
            : inst.border_color.rgb;
        float lum = max(jelly.r, max(jelly.g, jelly.b));
        float white_core = pow(clamp((min(jelly.r, min(jelly.g, jelly.b)) - 0.12) / 0.78, 0.0, 1.0), 1.4);
        if (dark_theme) {
            jelly.rgb = mix(tint_rgb * pow(lum, 1.12) + tint_rgb * 0.05, vec3(1.0), white_core * 0.85);
        } else {
            jelly.rgb = mix(
                mix(vec3(0.95, 0.97, 1.0), tint_rgb, clamp(1.15 - lum * 0.85, 0.25, 0.88)),
                vec3(1.0),
                white_core * 0.75
            );
        }
    }
    float grain = (sample_turbulence(v_px.x * 0.14 + pc.time_sec * 0.15, v_px.y * 0.14) - 0.5) * 0.025;
    jelly.rgb = clamp(jelly.rgb + vec3(grain), 0.0, 1.0);
    jelly.a = (fill.a >= 0.999) ? 0.90 : clamp(fill.a, 0.05, 0.98);
    finish_backdrop_with_border(inst, dist, px_scale, uv, jelly);
}
