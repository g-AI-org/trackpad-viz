use std::ffi::c_void;

use glow::HasContext;
#[cfg(target_os = "linux")]
use khronos_egl as egl;
#[cfg(target_os = "linux")]
use wayland_sys::client::wl_proxy;
#[cfg(target_os = "linux")]
use wayland_sys::egl as wl_egl;

use crate::font::{Face, FontAtlas, PositionedGlyph, ATLAS_H, ATLAS_W};
use crate::model::{slot_color, Rect, WorkspaceLayout};
use crate::state::{ActiveFinger, TouchpadState, TRAIL_LIFETIME_SECS};
use crate::ui::{LabelMode, Settings, ShapeKind, UiDrawList, UiPalette, UiShape, UiText};

#[cfg(target_os = "linux")]
const EGL_PLATFORM_WAYLAND_KHR: egl::Enum = 0x31D8;

pub struct RendererInfo {
    pub vendor: String,
    pub renderer: String,
    pub version: String,
}

#[derive(Debug, Clone, Copy)]
pub struct FrameReadback {
    pub min_luma: u8,
    pub max_luma: u8,
    pub min_alpha: u8,
}

#[cfg(target_os = "linux")]
struct LinuxEglState {
    egl_display: egl::Display,
    egl_context: egl::Context,
    egl_surface: egl::Surface,
    wl_egl_window: *mut wl_egl::wl_egl_window,
}

pub struct GpuRenderer {
    #[cfg(target_os = "linux")]
    egl: LinuxEglState,
    #[cfg(target_os = "macos")]
    vao: glow::VertexArray,
    gl: glow::Context,
    pub info: RendererInfo,
    logical_w: i32,
    logical_h: i32,
    scale: f32,
    pad_prog: glow::Program,
    trail_prog: glow::Program,
    finger_prog: glow::Program,
    ui_prog: glow::Program,
    text_prog: glow::Program,
    quad_vbo: glow::Buffer,
    dyn_vbo: glow::Buffer,
    font_tex: glow::Texture,
    trail_verts: Vec<f32>,
    text_verts: Vec<f32>,
    glyph_scratch: Vec<PositionedGlyph>,
}

const PAD_VS: &str = r#"
attribute vec2 a_pos;
void main() {
    gl_Position = vec4(a_pos, 0.0, 1.0);
}
"#;

const PAD_FS: &str = r#"
precision highp float;
uniform vec2 u_res;     // logical window size
uniform vec2 u_fb_res;  // physical framebuffer size
uniform vec4 u_pad;     // x, y, w, h in top-left logical pixels
uniform vec2 u_mm;      // physical pad width_mm, height_mm
uniform float u_grid;
uniform float u_clicked;
uniform float u_light;
uniform float u_scale;

float sdRoundBox(vec2 p, vec2 b, float r) {
    vec2 q = abs(p) - b + vec2(r);
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

void main() {
    vec2 p = vec2(gl_FragCoord.x, u_fb_res.y - gl_FragCoord.y) / max(u_scale, 1.0);
    vec2 uv = p / max(u_res, vec2(1.0));
    float aa = 0.75 / max(u_scale, 1.0);

    float vig = length((uv - vec2(0.5, 0.5)) * vec2(1.1, 1.0));
    vec3 dark_bg = mix(vec3(0.058, 0.076, 0.102), vec3(0.036, 0.047, 0.064), clamp(vig, 0.0, 1.2));
    vec3 light_bg = mix(vec3(0.945, 0.960, 0.976), vec3(0.905, 0.925, 0.948), clamp(vig, 0.0, 1.2));
    vec3 col = mix(dark_bg, light_bg, u_light);

    vec2 center = u_pad.xy + u_pad.zw * 0.5;
    vec2 half_sz = u_pad.zw * 0.5;
    float radius = clamp(min(u_pad.z, u_pad.w) * 0.044, 10.0, 26.0);
    float d = sdRoundBox(p - center, half_sz, radius);

    float shadow = exp(-max(d, 0.0) / 16.0) * mix(0.42, 0.14, u_light);
    col = mix(col, vec3(0.01, 0.015, 0.024), shadow * step(0.0, d));
    if (u_clicked > 0.5 && d > 0.0) {
        float glow = exp(-d / 14.0) * mix(0.42, 0.28, u_light);
        vec3 click_glow = mix(vec3(0.18, 0.72, 0.96), vec3(0.02, 0.52, 0.78), u_light);
        col = mix(col, click_glow, clamp(glow, 0.0, 0.7));
    }

    float inside = 1.0 - smoothstep(-aa, aa, d);
    if (inside > 0.001) {
        vec2 local = (p - u_pad.xy) / max(u_pad.zw, vec2(1.0));
        vec3 dark_glass = mix(vec3(0.098, 0.124, 0.160), vec3(0.075, 0.095, 0.125), local.y);
        vec3 light_glass = mix(vec3(0.878, 0.906, 0.937), vec3(0.836, 0.870, 0.908), local.y);
        vec3 glass = mix(dark_glass, light_glass, u_light);

        float sheen = smoothstep(0.0, 1.0, 1.0 - abs(local.x * 0.6 + local.y * 0.4 - 0.35) * 1.6);
        glass += mix(vec3(0.014, 0.018, 0.026), vec3(0.025, 0.028, 0.032), u_light) * sheen;

        if (u_clicked > 0.5) {
            glass = mix(glass, mix(vec3(0.14, 0.26, 0.36), vec3(0.70, 0.85, 0.95), u_light), 0.28);
        }

        if (u_grid > 0.5) {
            vec2 mm_pos = local * u_mm;
            vec2 px_per_mm = u_pad.zw / max(u_mm, vec2(1.0));
            vec2 cell = abs(fract(mm_pos / 10.0 + 0.5) - 0.5) * 10.0 * px_per_mm;
            float line = 1.0 - smoothstep(0.45, 0.45 + aa, min(cell.x, cell.y));
            vec3 grid_c = mix(vec3(0.16, 0.205, 0.268), vec3(0.66, 0.72, 0.79), u_light);
            glass = mix(glass, grid_c, line * mix(0.46, 0.42, u_light));

            vec2 mid_px = abs(p - center);
            float mid_line = 1.0 - smoothstep(0.5, 0.5 + aa, min(mid_px.x, mid_px.y));
            vec3 mid_c = mix(vec3(0.25, 0.33, 0.43), vec3(0.52, 0.60, 0.70), u_light);
            glass = mix(glass, mid_c, mid_line * 0.50);
        }

        float border = 1.0 - smoothstep(0.0, 1.2 + aa, abs(d + 0.75));
        vec3 idle_rim = mix(vec3(0.29, 0.36, 0.46), vec3(0.54, 0.61, 0.70), u_light);
        vec3 click_rim = mix(vec3(0.32, 0.86, 1.0), vec3(0.01, 0.52, 0.78), u_light);
        vec3 rim_col = mix(idle_rim, click_rim, u_clicked);
        glass = mix(glass, rim_col, border * 0.9);

        col = mix(col, glass, inside);
    }

    gl_FragColor = vec4(col, 1.0);
}
"#;

const TRAIL_VS: &str = r#"
attribute vec2 a_pos;
attribute vec2 a_local;
attribute vec3 a_params; // seg_len, radius, alpha
attribute vec3 a_color;

uniform vec2 u_res;

varying vec2 v_local;
varying vec3 v_params;
varying vec3 v_color;

void main() {
    vec2 ndc = vec2(
        (a_pos.x / u_res.x) * 2.0 - 1.0,
        1.0 - (a_pos.y / u_res.y) * 2.0
    );
    gl_Position = vec4(ndc, 0.0, 1.0);
    v_local = a_local;
    v_params = a_params;
    v_color = a_color;
}
"#;

const TRAIL_FS: &str = r#"
precision highp float;
varying vec2 v_local;
varying vec3 v_params;
varying vec3 v_color;

void main() {
    float seg_len = v_params.x;
    float radius = v_params.y;
    float alpha = v_params.z;

    float cx = clamp(v_local.x, 0.0, seg_len);
    float d = length(vec2(v_local.x - cx, v_local.y)) - radius;
    float cov = 1.0 - smoothstep(-0.75, 0.85, d);
    if (cov <= 0.002) {
        discard;
    }
    gl_FragColor = vec4(v_color, cov * alpha);
}
"#;

const FINGER_VS: &str = r#"
attribute vec2 a_pos;

uniform vec2 u_res;
uniform vec2 u_center;
uniform float u_extent;

varying vec2 v_delta;

void main() {
    vec2 px = u_center + a_pos * u_extent;
    vec2 ndc = vec2(
        (px.x / u_res.x) * 2.0 - 1.0,
        1.0 - (px.y / u_res.y) * 2.0
    );
    gl_Position = vec4(ndc, 0.0, 1.0);
    v_delta = a_pos * u_extent;
}
"#;

const FINGER_FS: &str = r#"
precision highp float;

uniform vec2 u_contact_r;
uniform vec2 u_halo_r;
uniform float u_angle;
uniform vec3 u_color;
uniform float u_scale;

varying vec2 v_delta;

float sdEllipseApprox(vec2 p, vec2 r) {
    vec2 k0 = p / max(r, vec2(1.0));
    float m0 = length(k0);
    if (m0 < 0.0001) {
        return -min(r.x, r.y);
    }
    vec2 k1 = p / max(r * r, vec2(1.0));
    float m1 = length(k1);
    return m0 * (m0 - 1.0) / max(m1, 0.0001);
}

void main() {
    float aa = 0.8 / max(u_scale, 1.0);
    float c = cos(u_angle);
    float s = sin(u_angle);
    vec2 q = vec2(c * v_delta.x + s * v_delta.y, -s * v_delta.x + c * v_delta.y);

    float d_halo = sdEllipseApprox(q, u_halo_r);
    float d_contact = sdEllipseApprox(q, u_contact_r);

    vec4 out_col = vec4(0.0);

    float halo_fill = (1.0 - smoothstep(-aa, aa, d_halo)) * 0.12;
    float halo_ring = (1.0 - smoothstep(0.0, 0.8 + aa, abs(d_halo))) * 0.44;
    float halo_a = max(halo_fill, halo_ring);
    if (halo_a > 0.001) {
        vec3 hc = mix(u_color * 0.85, u_color, halo_ring / max(halo_a, 0.001));
        out_col = vec4(hc, halo_a);
    }

    float contact_in = 1.0 - smoothstep(-aa, aa, d_contact);
    if (contact_in > 0.001) {
        float radial = clamp(1.0 - length(q / max(u_contact_r, vec2(1.0))), 0.0, 1.0);
        float fill_a = contact_in * (0.26 + 0.22 * radial);
        vec3 fill_c = mix(u_color, vec3(1.0), 0.16 * radial);
        out_col.rgb = mix(out_col.rgb, fill_c, fill_a / max(out_col.a + fill_a * (1.0 - out_col.a), 0.001));
        out_col.a = out_col.a + fill_a * (1.0 - out_col.a);
    }

    float axis_line = (1.0 - smoothstep(0.4, 0.4 + aa, abs(q.x)))
        * (1.0 - smoothstep(u_contact_r.y * 0.55, u_contact_r.y * 0.85, abs(q.y)))
        * contact_in * 0.36;
    if (axis_line > 0.001) {
        out_col.rgb = mix(out_col.rgb, vec3(1.0), axis_line);
        out_col.a = max(out_col.a, axis_line);
    }

    float ring = 1.0 - smoothstep(0.7, 1.3 + aa, abs(d_contact));
    if (ring > 0.001) {
        vec3 rim_c = mix(u_color, vec3(1.0), 0.28);
        float ra = ring * 0.96;
        out_col.rgb = mix(out_col.rgb, rim_c, ra);
        out_col.a = max(out_col.a, ra);
    }

    float dist_c = length(v_delta);
    float dot_rim = 1.0 - smoothstep(3.2, 3.6 + aa, dist_c);
    float dot_core = 1.0 - smoothstep(1.8, 2.2 + aa, dist_c);
    if (dot_rim > 0.001) {
        vec3 dc = mix(vec3(0.04, 0.06, 0.09), vec3(1.0), dot_core);
        out_col.rgb = mix(out_col.rgb, dc, dot_rim);
        out_col.a = max(out_col.a, dot_rim);
    }

    if (out_col.a <= 0.002) {
        discard;
    }
    gl_FragColor = out_col;
}
"#;

const UI_VS: &str = r#"
attribute vec2 a_pos;

uniform vec2 u_res;
uniform vec4 u_rect;
uniform float u_pad;

varying vec2 v_local;

void main() {
    vec2 half_sz = u_rect.zw * 0.5;
    vec2 center = u_rect.xy + half_sz;
    vec2 delta = a_pos * (half_sz + vec2(u_pad));
    vec2 px = center + delta;
    vec2 ndc = vec2(
        (px.x / u_res.x) * 2.0 - 1.0,
        1.0 - (px.y / u_res.y) * 2.0
    );
    gl_Position = vec4(ndc, 0.0, 1.0);
    v_local = delta;
}
"#;

const UI_FS: &str = r#"
precision highp float;

uniform vec2 u_half;
uniform float u_radius;
uniform vec4 u_fill;
uniform vec4 u_border;
uniform float u_border_w;
uniform float u_shadow_blur;
uniform float u_kind;
uniform float u_scale;

varying vec2 v_local;

float sdRoundBox(vec2 p, vec2 b, float r) {
    vec2 q = abs(p) - b + vec2(r);
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

float sdSegment(vec2 p, vec2 a, vec2 b) {
    vec2 pa = p - a;
    vec2 ba = b - a;
    float h = clamp(dot(pa, ba) / max(dot(ba, ba), 0.0001), 0.0, 1.0);
    return length(pa - ba * h);
}

void main() {
    float aa = 0.55 / max(u_scale, 1.0);

    if (u_kind > 1.5) {
        vec2 p = v_local;
        float r = length(p);
        float ang = atan(p.y, p.x);
        float in_arc = step(-1.05, ang) + step(ang, -2.75);
        float d_ring = abs(r - 3.35) - 0.72;
        float arc_cov = (1.0 - smoothstep(-aa, aa, d_ring)) * clamp(in_arc, 0.0, 1.0);

        vec2 tip = vec2(-2.2, -2.5);
        float d_head = min(
            sdSegment(p, tip, tip + vec2(2.4, -0.4)) - 0.62,
            sdSegment(p, tip, tip + vec2(0.4, 2.3)) - 0.62
        );
        float head_cov = 1.0 - smoothstep(-aa, aa, d_head);
        float cov = max(arc_cov, head_cov);
        if (cov <= 0.004) discard;
        gl_FragColor = vec4(u_fill.rgb, u_fill.a * cov);
        return;
    }

    if (u_kind > 0.5) {
        vec2 p = v_local;
        float r = length(p);
        float a = atan(p.y, p.x);
        float s = min(u_half.x, u_half.y) / 16.0;
        float teeth = clamp(cos(a * 8.0) * 2.4, -1.0, 1.0) * 1.45 * s;
        float outer_r = 7.45 * s + teeth;
        float inner_r = 3.25 * s;
        float d = max(r - outer_r, inner_r - r);
        float cov = 1.0 - smoothstep(-aa, aa, d);
        if (cov <= 0.004) discard;
        gl_FragColor = vec4(u_fill.rgb, u_fill.a * cov);
        return;
    }

    float rad = min(u_radius, min(u_half.x, u_half.y));
    float d = sdRoundBox(v_local, u_half, rad);

    if (u_shadow_blur > 0.5) {
        float a = (1.0 - smoothstep(-2.0, u_shadow_blur, d)) * u_fill.a;
        if (a <= 0.003) discard;
        gl_FragColor = vec4(u_fill.rgb, a);
        return;
    }

    float outer = 1.0 - smoothstep(-aa, aa, d);
    if (outer <= 0.003) discard;

    vec4 out_col = vec4(u_fill.rgb, u_fill.a * outer);
    if (u_border_w > 0.1 && u_border.a > 0.003) {
        float inner = 1.0 - smoothstep(-aa, aa, d + u_border_w);
        float ring = clamp(outer - inner, 0.0, 1.0);
        float ba = u_border.a * ring;
        float fa = u_fill.a * inner;
        float total_a = ba + fa * (1.0 - ba);
        if (total_a > 0.002) {
            vec3 rgb = (u_border.rgb * ba + u_fill.rgb * fa * (1.0 - ba)) / total_a;
            out_col = vec4(rgb, total_a);
        } else {
            out_col = vec4(0.0);
        }
    }
    if (out_col.a <= 0.003) discard;
    gl_FragColor = out_col;
}
"#;

const TEXT_VS: &str = r#"
attribute vec2 a_pos;
attribute vec2 a_uv;
attribute vec4 a_color;

uniform vec2 u_res;

varying vec2 v_uv;
varying vec4 v_color;

void main() {
    vec2 ndc = vec2(
        (a_pos.x / u_res.x) * 2.0 - 1.0,
        1.0 - (a_pos.y / u_res.y) * 2.0
    );
    gl_Position = vec4(ndc, 0.0, 1.0);
    v_uv = a_uv;
    v_color = a_color;
}
"#;

const TEXT_FS: &str = r#"
precision mediump float;
uniform sampler2D u_tex;
varying vec2 v_uv;
varying vec4 v_color;

void main() {
    float mask = texture2D(u_tex, v_uv).a;
    float a = mask * v_color.a;
    if (a <= 0.004) {
        discard;
    }
    gl_FragColor = vec4(v_color.rgb, a);
}
"#;

fn adapt_shader_source(is_vertex: bool, src: &str) -> String {
    #[cfg(target_os = "macos")]
    {
        if is_vertex {
            format!(
                "#version 150\n{}",
                src.replace("attribute ", "in ").replace("varying ", "out ")
            )
        } else {
            format!(
                "#version 150\nout vec4 tv_frag_color;\n{}",
                src.replace("precision highp float;", "")
                    .replace("precision mediump float;", "")
                    .replace("varying ", "in ")
                    .replace("texture2D(u_tex, v_uv).a", "texture(u_tex, v_uv).r")
                    .replace("gl_FragColor", "tv_frag_color")
            )
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = is_vertex;
        src.to_string()
    }
}

fn is_software_renderer(renderer: &str) -> bool {
    let lower = renderer.to_ascii_lowercase();
    lower.contains("llvmpipe")
        || lower.contains("softpipe")
        || lower.contains("swrast")
        || lower.contains("lavapipe")
        || lower.contains("apple software renderer")
}

unsafe fn compile_program(
    gl: &glow::Context,
    vs_src: &str,
    fs_src: &str,
    attribs: &[(u32, &str)],
) -> Result<glow::Program, String> {
    let vs_code = adapt_shader_source(true, vs_src);
    let fs_code = adapt_shader_source(false, fs_src);

    let vs = gl.create_shader(glow::VERTEX_SHADER)?;
    gl.shader_source(vs, &vs_code);
    gl.compile_shader(vs);
    if !gl.get_shader_compile_status(vs) {
        let log = gl.get_shader_info_log(vs);
        gl.delete_shader(vs);
        return Err(format!("vertex shader compile failed: {log}"));
    }

    let fs = gl.create_shader(glow::FRAGMENT_SHADER)?;
    gl.shader_source(fs, &fs_code);
    gl.compile_shader(fs);
    if !gl.get_shader_compile_status(fs) {
        let log = gl.get_shader_info_log(fs);
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        return Err(format!("fragment shader compile failed: {log}"));
    }

    let prog = gl.create_program()?;
    gl.attach_shader(prog, vs);
    gl.attach_shader(prog, fs);
    for &(loc, name) in attribs {
        gl.bind_attrib_location(prog, loc, name);
    }
    gl.link_program(prog);
    gl.detach_shader(prog, vs);
    gl.detach_shader(prog, fs);
    gl.delete_shader(vs);
    gl.delete_shader(fs);

    if !gl.get_program_link_status(prog) {
        let log = gl.get_program_info_log(prog);
        gl.delete_program(prog);
        return Err(format!("shader link failed: {log}"));
    }
    Ok(prog)
}

#[cfg(target_os = "macos")]
fn atlas_gl_formats() -> (i32, u32) {
    (glow::R8 as i32, glow::RED)
}

#[cfg(not(target_os = "macos"))]
fn atlas_gl_formats() -> (i32, u32) {
    (glow::ALPHA as i32, glow::ALPHA)
}

struct GlResources {
    info: RendererInfo,
    pad_prog: glow::Program,
    trail_prog: glow::Program,
    finger_prog: glow::Program,
    ui_prog: glow::Program,
    text_prog: glow::Program,
    quad_vbo: glow::Buffer,
    dyn_vbo: glow::Buffer,
    font_tex: glow::Texture,
    #[cfg(target_os = "macos")]
    vao: glow::VertexArray,
}

unsafe fn init_gl_resources(
    gl: &glow::Context,
    allow_software: bool,
    atlas: &mut FontAtlas,
) -> Result<GlResources, String> {
    let vendor = gl.get_parameter_string(glow::VENDOR);
    let renderer = gl.get_parameter_string(glow::RENDERER);
    let version = gl.get_parameter_string(glow::VERSION);

    if !allow_software && is_software_renderer(&renderer) {
        return Err(format!(
            "refusing CPU software GL renderer `{renderer}` (pass --allow-software-renderer to override)"
        ));
    }

    #[cfg(target_os = "macos")]
    let vao = {
        let v = gl.create_vertex_array()?;
        gl.bind_vertex_array(Some(v));
        v
    };

    let pad_prog = compile_program(gl, PAD_VS, PAD_FS, &[(0, "a_pos")])?;
    let trail_prog = compile_program(
        gl,
        TRAIL_VS,
        TRAIL_FS,
        &[
            (0, "a_pos"),
            (1, "a_local"),
            (2, "a_params"),
            (3, "a_color"),
        ],
    )?;
    let finger_prog = compile_program(gl, FINGER_VS, FINGER_FS, &[(0, "a_pos")])?;
    let ui_prog = compile_program(gl, UI_VS, UI_FS, &[(0, "a_pos")])?;
    let text_prog = compile_program(
        gl,
        TEXT_VS,
        TEXT_FS,
        &[(0, "a_pos"), (1, "a_uv"), (2, "a_color")],
    )?;

    let quad_vbo = gl.create_buffer()?;
    gl.bind_buffer(glow::ARRAY_BUFFER, Some(quad_vbo));
    let quad_verts: [f32; 8] = [-1.0, -1.0, 1.0, -1.0, -1.0, 1.0, 1.0, 1.0];
    gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, as_bytes(&quad_verts), glow::STATIC_DRAW);

    let dyn_vbo = gl.create_buffer()?;

    let (internal_fmt, fmt) = atlas_gl_formats();
    let font_tex = gl.create_texture()?;
    gl.bind_texture(glow::TEXTURE_2D, Some(font_tex));
    gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
    gl.tex_image_2d(
        glow::TEXTURE_2D,
        0,
        internal_fmt,
        ATLAS_W as i32,
        ATLAS_H as i32,
        0,
        fmt,
        glow::UNSIGNED_BYTE,
        glow::PixelUnpackData::Slice(Some(atlas.pixels())),
    );
    let _ = atlas.take_dirty();
    gl.bind_texture(glow::TEXTURE_2D, None);

    Ok(GlResources {
        info: RendererInfo {
            vendor,
            renderer,
            version,
        },
        pad_prog,
        trail_prog,
        finger_prog,
        ui_prog,
        text_prog,
        quad_vbo,
        dyn_vbo,
        font_tex,
        #[cfg(target_os = "macos")]
        vao,
    })
}

impl GpuRenderer {
    #[cfg(target_os = "linux")]
    pub fn new(
        wl_display_ptr: *mut c_void,
        wl_surface_ptr: *mut c_void,
        width: i32,
        height: i32,
        allow_software: bool,
        atlas: &mut FontAtlas,
    ) -> Result<Self, String> {
        let api = &egl::API;

        let egl_display = unsafe {
            api.get_platform_display(
                EGL_PLATFORM_WAYLAND_KHR,
                wl_display_ptr as egl::NativeDisplayType,
                &[egl::ATTRIB_NONE],
            )
            .or_else(|_| {
                api.get_display(wl_display_ptr as egl::NativeDisplayType)
                    .ok_or(egl::Error::BadDisplay)
            })
            .map_err(|e| format!("eglGetPlatformDisplay(Wayland) failed: {e}"))?
        };

        api.initialize(egl_display)
            .map_err(|e| format!("eglInitialize failed: {e}"))?;
        api.bind_api(egl::OPENGL_ES_API)
            .map_err(|e| format!("eglBindAPI(OPENGL_ES) failed: {e}"))?;

        let opaque_attribs = [
            egl::SURFACE_TYPE,
            egl::WINDOW_BIT,
            egl::RENDERABLE_TYPE,
            egl::OPENGL_ES2_BIT,
            egl::RED_SIZE,
            8,
            egl::GREEN_SIZE,
            8,
            egl::BLUE_SIZE,
            8,
            egl::ALPHA_SIZE,
            0,
            egl::NONE,
        ];
        let fallback_attribs = [
            egl::SURFACE_TYPE,
            egl::WINDOW_BIT,
            egl::RENDERABLE_TYPE,
            egl::OPENGL_ES2_BIT,
            egl::RED_SIZE,
            8,
            egl::GREEN_SIZE,
            8,
            egl::BLUE_SIZE,
            8,
            egl::NONE,
        ];
        let egl_config = api
            .choose_first_config(egl_display, &opaque_attribs)
            .ok()
            .flatten()
            .or_else(|| {
                api.choose_first_config(egl_display, &fallback_attribs)
                    .ok()
                    .flatten()
            })
            .ok_or_else(|| "no suitable 8-bit EGL GLES2 config found".to_string())?;

        let ctx_attribs = [egl::CONTEXT_CLIENT_VERSION, 2, egl::NONE];
        let egl_context = api
            .create_context(egl_display, egl_config, None, &ctx_attribs)
            .map_err(|e| format!("eglCreateContext(GLES2) failed: {e}"))?;

        let wl_egl_window =
            unsafe { wl_egl::wl_egl_window_create(wl_surface_ptr as *mut wl_proxy, width, height) };
        if wl_egl_window.is_null() {
            let _ = api.destroy_context(egl_display, egl_context);
            return Err("wl_egl_window_create returned null".to_string());
        }

        let egl_surface = unsafe {
            api.create_window_surface(
                egl_display,
                egl_config,
                wl_egl_window as egl::NativeWindowType,
                None,
            )
        }
        .map_err(|e| {
            unsafe { wl_egl::wl_egl_window_destroy(wl_egl_window) };
            let _ = api.destroy_context(egl_display, egl_context);
            format!("eglCreateWindowSurface failed: {e}")
        })?;

        api.make_current(egl_display, Some(egl_surface), Some(egl_surface), Some(egl_context))
            .map_err(|e| format!("eglMakeCurrent failed: {e}"))?;
        let _ = api.swap_interval(egl_display, 0);

        let gl = unsafe {
            glow::Context::from_loader_function(|sym| {
                api.get_proc_address(sym)
                    .map(|p| p as *const c_void)
                    .unwrap_or(std::ptr::null())
            })
        };

        let res = unsafe { init_gl_resources(&gl, allow_software, atlas)? };

        Ok(Self {
            egl: LinuxEglState {
                egl_display,
                egl_context,
                egl_surface,
                wl_egl_window,
            },
            gl,
            info: res.info,
            logical_w: width.max(1),
            logical_h: height.max(1),
            scale: 1.0,
            pad_prog: res.pad_prog,
            trail_prog: res.trail_prog,
            finger_prog: res.finger_prog,
            ui_prog: res.ui_prog,
            text_prog: res.text_prog,
            quad_vbo: res.quad_vbo,
            dyn_vbo: res.dyn_vbo,
            font_tex: res.font_tex,
            trail_verts: Vec::with_capacity(4096),
            text_verts: Vec::with_capacity(16384),
            glyph_scratch: Vec::with_capacity(256),
        })
    }

    #[cfg(target_os = "macos")]
    pub fn new_macos<F>(
        loader: F,
        logical_w: i32,
        logical_h: i32,
        scale: f32,
        allow_software: bool,
        atlas: &mut FontAtlas,
    ) -> Result<Self, String>
    where
        F: FnMut(&str) -> *const c_void,
    {
        let gl = unsafe { glow::Context::from_loader_function(loader) };
        let res = unsafe { init_gl_resources(&gl, allow_software, atlas)? };
        Ok(Self {
            vao: res.vao,
            gl,
            info: res.info,
            logical_w: logical_w.max(1),
            logical_h: logical_h.max(1),
            scale: scale.max(1.0),
            pad_prog: res.pad_prog,
            trail_prog: res.trail_prog,
            finger_prog: res.finger_prog,
            ui_prog: res.ui_prog,
            text_prog: res.text_prog,
            quad_vbo: res.quad_vbo,
            dyn_vbo: res.dyn_vbo,
            font_tex: res.font_tex,
            trail_verts: Vec::with_capacity(4096),
            text_verts: Vec::with_capacity(16384),
            glyph_scratch: Vec::with_capacity(256),
        })
    }

    pub fn resize(&mut self, width: i32, height: i32, scale: f32) {
        let w = width.max(1);
        let h = height.max(1);
        let s = scale.max(1.0);
        if w != self.logical_w || h != self.logical_h || (s - self.scale).abs() > 0.01 {
            self.logical_w = w;
            self.logical_h = h;
            self.scale = s;
            #[cfg(target_os = "linux")]
            unsafe {
                wl_egl::wl_egl_window_resize(
                    self.egl.wl_egl_window,
                    (w as f32 * s).round() as i32,
                    (h as f32 * s).round() as i32,
                    0,
                    0,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        state: &TouchpadState,
        layout: &WorkspaceLayout,
        settings: &Settings,
        ui_dl: &UiDrawList,
        atlas: &mut FontAtlas,
        now_secs: f64,
    ) -> Result<(), String> {
        self.render_inner(state, layout, settings, ui_dl, atlas, now_secs, false, None)?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_and_capture(
        &mut self,
        state: &TouchpadState,
        layout: &WorkspaceLayout,
        settings: &Settings,
        ui_dl: &UiDrawList,
        atlas: &mut FontAtlas,
        now_secs: f64,
        dump_ppm: Option<&std::path::Path>,
    ) -> Result<FrameReadback, String> {
        self.render_inner(state, layout, settings, ui_dl, atlas, now_secs, true, dump_ppm)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_inner(
        &mut self,
        state: &TouchpadState,
        layout: &WorkspaceLayout,
        settings: &Settings,
        ui_dl: &UiDrawList,
        atlas: &mut FontAtlas,
        now_secs: f64,
        sample_readback: bool,
        dump_ppm: Option<&std::path::Path>,
    ) -> Result<FrameReadback, String> {
        let w = self.logical_w as f32;
        let h = self.logical_h as f32;
        let scale = self.scale;
        let fb_w = (w * scale).round() as i32;
        let fb_h = (h * scale).round() as i32;
        let pad = layout.pad_rect;
        let (w_mm, h_mm) = state.info.physical_size_mm();
        let pal = UiPalette::for_theme(settings.theme);
        let fingers = state.active_fingers();

        unsafe {
            #[cfg(target_os = "macos")]
            self.gl.bind_vertex_array(Some(self.vao));

            self.gl.viewport(0, 0, fb_w, fb_h);
            self.gl.disable(glow::DEPTH_TEST);
            self.gl.disable(glow::CULL_FACE);

            // Pass 1: Opaque background + trackpad glass + 10 mm grid
            self.gl.disable(glow::BLEND);
            self.gl.use_program(Some(self.pad_prog));
            self.gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.quad_vbo));
            self.gl.enable_vertex_attrib_array(0);
            self.gl
                .vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 0, 0);

            set_uniform_2f(&self.gl, self.pad_prog, "u_res", w, h);
            set_uniform_2f(&self.gl, self.pad_prog, "u_fb_res", fb_w as f32, fb_h as f32);
            set_uniform_4f(&self.gl, self.pad_prog, "u_pad", pad.x, pad.y, pad.w, pad.h);
            set_uniform_2f(&self.gl, self.pad_prog, "u_mm", w_mm, h_mm);
            set_uniform_1f(
                &self.gl,
                self.pad_prog,
                "u_grid",
                if settings.show_grid { 1.0 } else { 0.0 },
            );
            set_uniform_1f(
                &self.gl,
                self.pad_prog,
                "u_clicked",
                if state.button_left { 1.0 } else { 0.0 },
            );
            set_uniform_1f(
                &self.gl,
                self.pad_prog,
                "u_light",
                if pal.is_light { 1.0 } else { 0.0 },
            );
            set_uniform_1f(&self.gl, self.pad_prog, "u_scale", scale);
            self.gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            self.gl.disable_vertex_attrib_array(0);

            // Preserve opaque destination alpha = 1.0 on all blended passes.
            self.gl.enable(glow::BLEND);
            self.gl.blend_func_separate(
                glow::SRC_ALPHA,
                glow::ONE_MINUS_SRC_ALPHA,
                glow::ZERO,
                glow::ONE,
            );

            // Pass 2: Finger motion trails
            if settings.show_trails {
                self.build_trail_vertices(state, &pad, now_secs);
                if !self.trail_verts.is_empty() {
                    self.gl.use_program(Some(self.trail_prog));
                    set_uniform_2f(&self.gl, self.trail_prog, "u_res", w, h);
                    self.gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.dyn_vbo));
                    self.gl.buffer_data_u8_slice(
                        glow::ARRAY_BUFFER,
                        as_bytes(&self.trail_verts),
                        glow::STREAM_DRAW,
                    );
                    let stride = (10 * std::mem::size_of::<f32>()) as i32;
                    self.gl.enable_vertex_attrib_array(0);
                    self.gl.enable_vertex_attrib_array(1);
                    self.gl.enable_vertex_attrib_array(2);
                    self.gl.enable_vertex_attrib_array(3);
                    self.gl
                        .vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, stride, 0);
                    self.gl
                        .vertex_attrib_pointer_f32(1, 2, glow::FLOAT, false, stride, 8);
                    self.gl
                        .vertex_attrib_pointer_f32(2, 3, glow::FLOAT, false, stride, 16);
                    self.gl
                        .vertex_attrib_pointer_f32(3, 3, glow::FLOAT, false, stride, 28);
                    let vert_count = (self.trail_verts.len() / 10) as i32;
                    self.gl.draw_arrays(glow::TRIANGLES, 0, vert_count);
                    self.gl.disable_vertex_attrib_array(0);
                    self.gl.disable_vertex_attrib_array(1);
                    self.gl.disable_vertex_attrib_array(2);
                    self.gl.disable_vertex_attrib_array(3);
                }
            }

            // Pass 3: Active finger ellipses
            if !fingers.is_empty() {
                self.gl.use_program(Some(self.finger_prog));
                self.gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.quad_vbo));
                self.gl.enable_vertex_attrib_array(0);
                self.gl
                    .vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 0, 0);

                set_uniform_2f(&self.gl, self.finger_prog, "u_res", w, h);
                set_uniform_1f(&self.gl, self.finger_prog, "u_scale", scale);

                for finger in &fingers {
                    let (cx, cy) = pad.norm_to_px(finger.x, finger.y);
                    let c_major = (finger.ellipse.contact_major * pad.h).max(11.0);
                    let c_minor = (finger.ellipse.contact_minor * pad.h).max(9.0);
                    let h_major = (finger.ellipse.halo_major * pad.h).max(c_major + 6.0);
                    let h_minor = (finger.ellipse.halo_minor * pad.h).max(c_minor + 6.0);
                    let extent = h_major.max(h_minor) + 12.0;
                    let rgb = slot_color(finger.slot);

                    set_uniform_2f(&self.gl, self.finger_prog, "u_center", cx, cy);
                    set_uniform_1f(&self.gl, self.finger_prog, "u_extent", extent);
                    set_uniform_2f(&self.gl, self.finger_prog, "u_contact_r", c_minor, c_major);
                    set_uniform_2f(&self.gl, self.finger_prog, "u_halo_r", h_minor, h_major);
                    set_uniform_1f(&self.gl, self.finger_prog, "u_angle", finger.ellipse.angle_rad);
                    set_uniform_3f(&self.gl, self.finger_prog, "u_color", rgb[0], rgb[1], rgb[2]);

                    self.gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
                }
                self.gl.disable_vertex_attrib_array(0);
            }

            // Pass 4: Optional on-finger Atkinson Hyperlegible labels
            if settings.labels != LabelMode::Off && !fingers.is_empty() {
                self.draw_finger_labels(&fingers, &pad, settings.labels, &pal, atlas, w, h);
            }

            // Pass 5a: Rail + anchored Help/Settings popover
            let base_shapes = &ui_dl.shapes[..ui_dl.tooltip_shape_start];
            let base_texts = &ui_dl.texts[..ui_dl.tooltip_text_start];
            self.draw_ui_shapes(base_shapes, w, h, scale);
            self.draw_ui_texts(base_texts, atlas, w, h, scale);

            // Pass 5b: Top-layer per-parameter `?` tooltip
            let tip_shapes = &ui_dl.shapes[ui_dl.tooltip_shape_start..];
            let tip_texts = &ui_dl.texts[ui_dl.tooltip_text_start..];
            if !tip_shapes.is_empty() || !tip_texts.is_empty() {
                self.draw_ui_shapes(tip_shapes, w, h, scale);
                self.draw_ui_texts(tip_texts, atlas, w, h, scale);
            }

            let err = self.gl.get_error();
            if err != glow::NO_ERROR {
                return Err(format!("OpenGL error 0x{err:04x}"));
            }
        }

        let readback = if sample_readback || dump_ppm.is_some() {
            self.readback_and_dump(fb_w, fb_h, dump_ppm)?
        } else {
            FrameReadback {
                min_luma: 0,
                max_luma: 0,
                min_alpha: 255,
            }
        };

        #[cfg(target_os = "linux")]
        egl::API
            .swap_buffers(self.egl.egl_display, self.egl.egl_surface)
            .map_err(|e| format!("eglSwapBuffers failed: {e}"))?;

        Ok(readback)
    }

    unsafe fn draw_ui_shapes(&self, shapes: &[UiShape], w: f32, h: f32, scale: f32) {
        if shapes.is_empty() {
            return;
        }
        self.gl.use_program(Some(self.ui_prog));
        self.gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.quad_vbo));
        self.gl.enable_vertex_attrib_array(0);
        self.gl
            .vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 0, 0);
        set_uniform_2f(&self.gl, self.ui_prog, "u_res", w, h);
        set_uniform_1f(&self.gl, self.ui_prog, "u_scale", scale);

        for sh in shapes {
            let pad_px = if sh.shadow_blur > 0.5 {
                sh.shadow_blur + 2.0
            } else {
                2.0
            };
            let kind = match sh.kind {
                ShapeKind::RoundRect => 0.0,
                ShapeKind::GearIcon => 1.0,
                ShapeKind::ResetIcon => 2.0,
            };
            set_uniform_4f(
                &self.gl,
                self.ui_prog,
                "u_rect",
                sh.rect.x,
                sh.rect.y,
                sh.rect.w,
                sh.rect.h,
            );
            set_uniform_1f(&self.gl, self.ui_prog, "u_pad", pad_px);
            set_uniform_2f(
                &self.gl,
                self.ui_prog,
                "u_half",
                sh.rect.w * 0.5,
                sh.rect.h * 0.5,
            );
            set_uniform_1f(&self.gl, self.ui_prog, "u_radius", sh.radius);
            set_uniform_4f(
                &self.gl,
                self.ui_prog,
                "u_fill",
                sh.fill[0],
                sh.fill[1],
                sh.fill[2],
                sh.fill[3],
            );
            set_uniform_4f(
                &self.gl,
                self.ui_prog,
                "u_border",
                sh.border[0],
                sh.border[1],
                sh.border[2],
                sh.border[3],
            );
            set_uniform_1f(&self.gl, self.ui_prog, "u_border_w", sh.border_w);
            set_uniform_1f(&self.gl, self.ui_prog, "u_shadow_blur", sh.shadow_blur);
            set_uniform_1f(&self.gl, self.ui_prog, "u_kind", kind);
            self.gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
        }
        self.gl.disable_vertex_attrib_array(0);
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_finger_labels(
        &mut self,
        fingers: &[ActiveFinger],
        pad: &Rect,
        mode: LabelMode,
        pal: &UiPalette,
        atlas: &mut FontAtlas,
        w: f32,
        h: f32,
    ) {
        let mut pill_shapes: Vec<UiShape> = Vec::new();
        let mut label_texts: Vec<UiText> = Vec::new();

        for finger in fingers {
            let (cx, cy) = pad.norm_to_px(finger.x, finger.y);
            let rgb = slot_color(finger.slot);

            match mode {
                LabelMode::Off => {}
                LabelMode::Id => {
                    let txt = format!("{}", finger.slot);
                    let tw = atlas.measure(Face::SemiBold, 13, &txt);
                    let m = atlas.metrics(Face::SemiBold, 13);
                    let c_major = (finger.ellipse.contact_major * pad.h).max(11.0);
                    let ly = (cy - c_major * 0.52).clamp(pad.y + 14.0, pad.bottom() - 8.0);
                    let lx = (cx - tw * 0.5).clamp(pad.x + 6.0, pad.right() - tw - 6.0);
                    let base = (ly + (m.ascent + m.descent) * 0.5).round();
                    label_texts.push(UiText {
                        x: lx.round() + 1.0,
                        baseline_y: base + 1.0,
                        face: Face::SemiBold,
                        px: 13,
                        color: if pal.is_light {
                            [1.0, 1.0, 1.0, 0.75]
                        } else {
                            [0.02, 0.04, 0.06, 0.85]
                        },
                        text: txt.clone(),
                    });
                    label_texts.push(UiText {
                        x: lx.round(),
                        baseline_y: base,
                        face: Face::SemiBold,
                        px: 13,
                        color: if pal.is_light {
                            [0.08, 0.12, 0.18, 0.95]
                        } else {
                            [0.95, 0.98, 1.0, 0.96]
                        },
                        text: txt,
                    });
                }
                LabelMode::Coords => {
                    let txt = format!("#{} {:4.1},{:4.1}", finger.slot, finger.x_mm, finger.y_mm);
                    let tw = atlas.measure(Face::Mono, 11, &txt);
                    let m = atlas.metrics(Face::Mono, 11);
                    let h_major = (finger.ellipse.halo_major * pad.h).max(20.0);
                    let pw = (tw + 14.0).ceil();
                    let ph = 20.0;
                    let tx = (cx - pw * 0.5)
                        .clamp(pad.x + 6.0, (pad.right() - pw - 6.0).max(pad.x + 6.0))
                        .round();
                    let mut ty = cy - h_major - ph - 6.0;
                    if ty < pad.y + 6.0 {
                        ty = (cy + h_major + 6.0).min(pad.bottom() - ph - 6.0);
                    }
                    ty = ty.round();
                    let pr = Rect::new(tx, ty, pw, ph);
                    pill_shapes.push(UiShape {
                        kind: ShapeKind::RoundRect,
                        rect: pr,
                        radius: 6.0,
                        fill: [pal.surface[0], pal.surface[1], pal.surface[2], 0.92],
                        border: [rgb[0], rgb[1], rgb[2], 0.75],
                        border_w: 1.0,
                        shadow_blur: 0.0,
                    });
                    let base = (ty + (ph + m.ascent + m.descent) * 0.5).round();
                    label_texts.push(UiText {
                        x: (tx + 7.0).round(),
                        baseline_y: base,
                        face: Face::Mono,
                        px: 11,
                        color: pal.text,
                        text: txt,
                    });
                }
            }
        }

        let scale = self.scale;
        self.draw_ui_shapes(&pill_shapes, w, h, scale);
        self.draw_ui_texts(&label_texts, atlas, w, h, scale);
    }

    unsafe fn draw_ui_texts(
        &mut self,
        texts: &[UiText],
        atlas: &mut FontAtlas,
        w: f32,
        h: f32,
        scale: f32,
    ) {
        if texts.is_empty() {
            return;
        }
        self.text_verts.clear();
        for item in texts {
            self.glyph_scratch.clear();
            atlas.layout_line_scaled(
                item.face,
                item.px,
                scale,
                item.x,
                item.baseline_y,
                &item.text,
                &mut self.glyph_scratch,
            );
            let c = item.color;
            for g in &self.glyph_scratch {
                let quad = [
                    (g.x0, g.y0, g.u0, g.v0),
                    (g.x1, g.y0, g.u1, g.v0),
                    (g.x1, g.y1, g.u1, g.v1),
                    (g.x0, g.y0, g.u0, g.v0),
                    (g.x1, g.y1, g.u1, g.v1),
                    (g.x0, g.y1, g.u0, g.v1),
                ];
                for (px, py, u, v) in quad {
                    self.text_verts
                        .extend_from_slice(&[px, py, u, v, c[0], c[1], c[2], c[3]]);
                }
            }
        }

        if self.text_verts.is_empty() {
            return;
        }

        let (_internal_fmt, fmt) = atlas_gl_formats();
        self.gl.active_texture(glow::TEXTURE0);
        self.gl.bind_texture(glow::TEXTURE_2D, Some(self.font_tex));
        if atlas.take_dirty() {
            self.gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            self.gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                0,
                0,
                ATLAS_W as i32,
                ATLAS_H as i32,
                fmt,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(atlas.pixels())),
            );
        }

        self.gl.use_program(Some(self.text_prog));
        set_uniform_2f(&self.gl, self.text_prog, "u_res", w, h);
        if let Some(loc) = self.gl.get_uniform_location(self.text_prog, "u_tex") {
            self.gl.uniform_1_i32(Some(&loc), 0);
        }

        self.gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.dyn_vbo));
        self.gl.buffer_data_u8_slice(
            glow::ARRAY_BUFFER,
            as_bytes(&self.text_verts),
            glow::STREAM_DRAW,
        );
        let stride = (8 * std::mem::size_of::<f32>()) as i32;
        self.gl.enable_vertex_attrib_array(0);
        self.gl.enable_vertex_attrib_array(1);
        self.gl.enable_vertex_attrib_array(2);
        self.gl
            .vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, stride, 0);
        self.gl
            .vertex_attrib_pointer_f32(1, 2, glow::FLOAT, false, stride, 8);
        self.gl
            .vertex_attrib_pointer_f32(2, 4, glow::FLOAT, false, stride, 16);

        let vert_count = (self.text_verts.len() / 8) as i32;
        self.gl.draw_arrays(glow::TRIANGLES, 0, vert_count);
        self.gl.disable_vertex_attrib_array(0);
        self.gl.disable_vertex_attrib_array(1);
        self.gl.disable_vertex_attrib_array(2);
        self.gl.bind_texture(glow::TEXTURE_2D, None);
    }

    fn readback_and_dump(
        &self,
        fb_w: i32,
        fb_h: i32,
        dump_ppm: Option<&std::path::Path>,
    ) -> Result<FrameReadback, String> {
        let w = fb_w.max(1) as usize;
        let h = fb_h.max(1) as usize;
        let mut rgba = vec![0u8; w * h * 4];
        unsafe {
            self.gl.finish();
            self.gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
            self.gl.read_pixels(
                0,
                0,
                fb_w,
                fb_h,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut rgba)),
            );
        }

        let mut min_luma = 255u8;
        let mut max_luma = 0u8;
        let mut min_alpha = 255u8;
        for px in rgba.chunks_exact(4) {
            let luma = ((px[0] as u16 * 54 + px[1] as u16 * 183 + px[2] as u16 * 19) >> 8) as u8;
            min_luma = min_luma.min(luma);
            max_luma = max_luma.max(luma);
            min_alpha = min_alpha.min(px[3]);
        }

        if let Some(path) = dump_ppm {
            let mut out = Vec::with_capacity(32 + w * h * 3);
            out.extend_from_slice(format!("P6\n{w} {h}\n255\n").as_bytes());
            for row in (0..h).rev() {
                let start = row * w * 4;
                for px in rgba[start..start + w * 4].chunks_exact(4) {
                    out.extend_from_slice(&px[..3]);
                }
            }
            std::fs::write(path, out)
                .map_err(|e| format!("failed to write {}: {e}", path.display()))?;
        }

        Ok(FrameReadback {
            min_luma,
            max_luma,
            min_alpha,
        })
    }

    fn build_trail_vertices(&mut self, state: &TouchpadState, pad: &Rect, now_secs: f64) {
        self.trail_verts.clear();
        for trail in &state.trails {
            if trail.points.len() < 2 {
                continue;
            }
            let rgb = slot_color(trail.slot);
            for idx in 1..trail.points.len() {
                let p0 = trail.points[idx - 1];
                let p1 = trail.points[idx];
                let age = (now_secs - p1.time_secs).max(0.0) as f32;
                let life = (1.0 - age / TRAIL_LIFETIME_SECS).clamp(0.0, 1.0);
                if life <= 0.01 {
                    continue;
                }
                let (x0, y0) = pad.norm_to_px(p0.x, p0.y);
                let (x1, y1) = pad.norm_to_px(p1.x, p1.y);
                let dx = x1 - x0;
                let dy = y1 - y0;
                let seg_len = (dx * dx + dy * dy).sqrt();
                if seg_len < 0.25 {
                    continue;
                }
                let ux = dx / seg_len;
                let uy = dy / seg_len;
                let nx = -uy;
                let ny = ux;

                let radius = 1.6 + 3.4 * life;
                let alpha = life * life * 0.56;
                let pad_ext = radius + 2.0;

                let corners = [
                    (
                        x0 - ux * pad_ext - nx * pad_ext,
                        y0 - uy * pad_ext - ny * pad_ext,
                        -pad_ext,
                        -pad_ext,
                    ),
                    (
                        x1 + ux * pad_ext - nx * pad_ext,
                        y1 + uy * pad_ext - ny * pad_ext,
                        seg_len + pad_ext,
                        -pad_ext,
                    ),
                    (
                        x1 + ux * pad_ext + nx * pad_ext,
                        y1 + uy * pad_ext + ny * pad_ext,
                        seg_len + pad_ext,
                        pad_ext,
                    ),
                    (
                        x0 - ux * pad_ext + nx * pad_ext,
                        y0 - uy * pad_ext + ny * pad_ext,
                        -pad_ext,
                        pad_ext,
                    ),
                ];

                let tris = [0usize, 1, 2, 0, 2, 3];
                for &ti in &tris {
                    let (px, py, lx, ly) = corners[ti];
                    self.trail_verts.extend_from_slice(&[
                        px, py, lx, ly, seg_len, radius, alpha, rgb[0], rgb[1], rgb[2],
                    ]);
                }
            }
        }
    }
}

impl Drop for GpuRenderer {
    fn drop(&mut self) {
        unsafe {
            self.gl.delete_program(self.pad_prog);
            self.gl.delete_program(self.trail_prog);
            self.gl.delete_program(self.finger_prog);
            self.gl.delete_program(self.ui_prog);
            self.gl.delete_program(self.text_prog);
            self.gl.delete_buffer(self.quad_vbo);
            self.gl.delete_buffer(self.dyn_vbo);
            self.gl.delete_texture(self.font_tex);
            #[cfg(target_os = "macos")]
            self.gl.delete_vertex_array(self.vao);
        }
        #[cfg(target_os = "linux")]
        {
            let api = &egl::API;
            let _ = api.make_current(self.egl.egl_display, None, None, None);
            let _ = api.destroy_surface(self.egl.egl_display, self.egl.egl_surface);
            let _ = api.destroy_context(self.egl.egl_display, self.egl.egl_context);
            let _ = api.terminate(self.egl.egl_display);
            unsafe {
                wl_egl::wl_egl_window_destroy(self.egl.wl_egl_window);
            }
        }
    }
}

fn as_bytes(slice: &[f32]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(slice.as_ptr() as *const u8, std::mem::size_of_val(slice)) }
}

unsafe fn set_uniform_1f(gl: &glow::Context, prog: glow::Program, name: &str, v: f32) {
    if let Some(loc) = gl.get_uniform_location(prog, name) {
        gl.uniform_1_f32(Some(&loc), v);
    }
}

unsafe fn set_uniform_2f(gl: &glow::Context, prog: glow::Program, name: &str, x: f32, y: f32) {
    if let Some(loc) = gl.get_uniform_location(prog, name) {
        gl.uniform_2_f32(Some(&loc), x, y);
    }
}

unsafe fn set_uniform_3f(
    gl: &glow::Context,
    prog: glow::Program,
    name: &str,
    x: f32,
    y: f32,
    z: f32,
) {
    if let Some(loc) = gl.get_uniform_location(prog, name) {
        gl.uniform_3_f32(Some(&loc), x, y, z);
    }
}

unsafe fn set_uniform_4f(
    gl: &glow::Context,
    prog: glow::Program,
    name: &str,
    x: f32,
    y: f32,
    z: f32,
    w: f32,
) {
    if let Some(loc) = gl.get_uniform_location(prog, name) {
        gl.uniform_4_f32(Some(&loc), x, y, z, w);
    }
}
