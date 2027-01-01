// Copyright 2026 Emilie Roberts
// SPDX-License-Identifier: Apache-2.0
#version 450

struct SdfInstance {
    vec4 rect;             // [x, y, width, height]
    vec4 corner_radii;     // [tl, tr, br, bl] or [u0, v0, u1, v1] for glyph quads (mat == 14)
    vec4 clip_rect;        // [clip_x, clip_y, clip_w, clip_h]
    vec4 fill_color_start; // RGBA
    vec4 fill_color_end;   // RGBA
    vec4 border_color;     // RGBA
    vec4 shadow_color;     // RGBA
    vec4 params;           // [border_w, shadow_blur, exponent_p, packed_mat_border]
};

layout(std430, set = 0, binding = 0) readonly buffer InstanceBuffer {
    SdfInstance instances[];
} u_instances;

layout(push_constant) uniform PushConstants {
    vec2 viewport;
    vec2 pointer;
    float time_sec;
    uint flags;
    float pixel_scale;
    float _pad;
} pc;

layout(location = 0) in vec4 in_pos_uv;

layout(location = 0) out vec2 v_px;
layout(location = 1) flat out uint v_inst_idx;

void main() {
    uint idx = uint(gl_VertexIndex) >> 2u;
    SdfInstance inst = u_instances.instances[idx];

    uint raw_mat = uint(floor(inst.params.w + 0.001));
    float rot_frac = inst.params.w - float(raw_mat);
    uint rot_mode = raw_mat / 1000u;

    vec2 px = in_pos_uv.xy;
    if (in_pos_uv.z < -0.5) {
        // Fallback procedural quad expansion if vertex buffer is unpopulated
        uint mat = raw_mat % 100u;
        uint border_fx = (raw_mat / 100u) % 10u;

        vec2 q_min;
        vec2 q_max;
        if (mat == 14u) {
            vec2 c_min = inst.clip_rect.xy;
            vec2 c_max = inst.clip_rect.xy + inst.clip_rect.zw;
            q_min = max(inst.rect.xy, c_min);
            q_max = min(inst.rect.xy + inst.rect.zw, c_max);
        } else {
            float halo = inst.params.y * 2.5 + inst.params.x + 3.0;
            bool theme_ctrl_fire = (border_fx == 0u && mat != 2u && inst.params.x > 0.0
                && inst.border_color.r > 0.80 && inst.border_color.g < 0.22 && inst.border_color.b < 0.22);
            bool ext_halo = ((border_fx >= 1u && border_fx <= 6u) || mat == 2u || mat == 5u || mat == 7u || mat == 10u);
            bool rises_up = (border_fx == 1u || border_fx == 2u || mat == 2u || mat == 7u);
            if (ext_halo) {
                halo = max(halo, 52.0);
            } else if (theme_ctrl_fire) {
                halo = max(halo, 24.0);
            }
            float top_halo = rises_up ? max(halo, 156.0) : (theme_ctrl_fire ? max(halo, 28.0) : halo);
            q_min = vec2(inst.rect.x - halo, inst.rect.y - top_halo);
            q_max = inst.rect.xy + inst.rect.zw + vec2(halo);

            vec2 c_min = inst.clip_rect.xy;
            vec2 c_max = inst.clip_rect.xy + inst.clip_rect.zw;
            bool clip_is_self =
                abs(inst.clip_rect.x - inst.rect.x) < 1.0 &&
                abs(inst.clip_rect.y - inst.rect.y) < 1.0 &&
                abs(inst.clip_rect.z - inst.rect.z) < 1.0 &&
                abs(inst.clip_rect.w - inst.rect.w) < 1.0;
            if (clip_is_self && ext_halo) {
                c_min.x -= 52.0;
                c_min.y -= (rises_up ? 156.0 : 52.0);
                c_max += vec2(52.0);
            } else if (clip_is_self && theme_ctrl_fire) {
                c_min.x -= 24.0;
                c_min.y -= 28.0;
                c_max += vec2(24.0);
            }
            q_min = max(q_min, c_min);
            q_max = min(q_max, c_max);
        }
        px = mix(q_min, q_max, in_pos_uv.zw);
    }

    if (rot_frac > 0.01 && rot_frac < 0.99) {
        if (rot_mode == 1u) {
            // 2D Wheel Z-Rotation around middle-bottom-center axis `(0.5 * vp_w, 1.06 * vp_h)`
            float theta = (rot_frac - 0.50) * (3.14159265 / 0.96);
            float ct = cos(theta);
            float st = sin(theta);
            vec2 vp = max(pc.viewport, vec2(1.0));
            vec2 pivot = vec2(vp.x * 0.5, vp.y * 1.06);
            vec2 d = px - pivot;
            vec2 rot_px = vec2(pivot.x + d.x * ct - d.y * st, pivot.y + d.x * st + d.y * ct);
            vec2 ndc = (rot_px / vp) * 2.0 - 1.0;
            gl_Position = vec4(ndc, 0.0, 1.0);
        } else {
            float beta = (rot_frac - 0.50) * (3.14159265 / 0.96);
            float cb = cos(beta);
            float z_push_norm = 0.22 * sin(2.0 * abs(beta));
            if ((2.65 + 1.0 + z_push_norm) * cb <= 1.005) {
                // Back-facing 3D cube facet beyond perspective horizon -> cull offscreen
                gl_Position = vec4(3.0, 3.0, 0.0, 1.0);
            } else {
                float vp_w = max(pc.viewport.x, 1.0);
                float vp_h = max(pc.viewport.y, 1.0);
                float xc = vp_w * 0.5;
                float yc = vp_h * 0.46;
                float r_cube = xc;
                float d_cam = 2.65 * r_cube;
                float sb = sin(beta);
                float z0 = r_cube * (1.0 - cb) + z_push_norm * r_cube;
                float u = px.x - xc;
                float v = px.y - yc;
                float x_cam = u * cb + r_cube * sb;
                float w_clip = max(1.0 + (z0 + u * sb) / d_cam, 0.15);
                float sx_w = xc * w_clip + x_cam;
                float sy_w = yc * w_clip + v;
                vec2 ndc_w = (vec2(sx_w, sy_w) / vec2(vp_w, vp_h)) * 2.0 - vec2(w_clip);
                gl_Position = vec4(ndc_w, 0.0, w_clip);
            }
        }
    } else {
        vec2 ndc = (px / max(pc.viewport, vec2(1.0))) * 2.0 - 1.0;
        gl_Position = vec4(ndc, 0.0, 1.0);
    }
    v_px = px;
    v_inst_idx = idx;
}
