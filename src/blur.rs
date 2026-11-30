//! Backdrop blur (macOS vibrancy) for a rounded panel, as a glow paint callback: egui has none.
//! Mid-frame, everything painted so far is in the window's framebuffer. The callback copies the region behind the
//! panel into a texture, blurs it with the dual-Kawase filter (3 passes down to 1/8, 2 back up to 1/2), then draws
//! it back inside the panel's rounded rect (saturated a little, like vibrancy) with a soft shadow outside it.
//! The tint, border and content are ordinary egui shapes painted after the callback.

use eframe::egui_glow;
use eframe::glow::{self, HasContext};
use egui::Rect;
use std::sync::Mutex;

const VERT: &str = "void main() { vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2)); gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0); }";
const FRAG: &str = r#"
uniform sampler2D t;
uniform int mode;      // 0 down, 1 up, 2 composite
uniform vec2 dst;      // passes: target size (px)
uniform vec2 texel;    // passes: 1 / source size
uniform vec4 cap;      // composite: captured region (origin, size) in window px, GL y-up
uniform vec4 box;      // composite: panel centre and half size
uniform vec4 look;     // composite: corner radius, shadow radius, shadow strength, opacity
out vec4 o;
float sd(vec2 p, vec2 b, float r) { vec2 q = abs(p) - b + r; return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r; }
void main() {
    if (mode == 2) {
        vec2 f = gl_FragCoord.xy;
        float a = clamp(0.5 - sd(f - box.xy, box.zw, look.x), 0.0, 1.0);
        vec3 c = texture(t, (f - cap.xy) / cap.zw).rgb;
        c = clamp(mix(vec3(dot(c, vec3(0.2126, 0.7152, 0.0722))), c, 1.6), 0.0, 1.0);
        float ds = sd(f - box.xy + vec2(0.0, look.y * 0.3), box.zw, look.x);
        float s = look.z * pow(1.0 - clamp(ds / look.y, 0.0, 1.0), 3.0);
        o = (vec4(c, 1.0) * a + vec4(0.0, 0.0, 0.0, s) * (1.0 - a)) * look.w;
        return;
    }
    vec2 uv = gl_FragCoord.xy / dst;
    vec2 h = texel;
    if (mode == 0) {
        o = (texture(t, uv) * 4.0 + texture(t, uv - h) + texture(t, uv + h) + texture(t, uv + vec2(h.x, -h.y)) + texture(t, uv - vec2(h.x, -h.y))) / 8.0;
    } else {
        o = (texture(t, uv + vec2(-2.0 * h.x, 0.0)) + texture(t, uv + vec2(2.0 * h.x, 0.0)) + texture(t, uv + vec2(0.0, 2.0 * h.y)) + texture(t, uv + vec2(0.0, -2.0 * h.y))
            + 2.0 * (texture(t, uv + h) + texture(t, uv - h) + texture(t, uv + vec2(h.x, -h.y)) + texture(t, uv + vec2(-h.x, h.y)))) / 12.0;
    }
}
"#;

/// How far outside the panel the blur reads (points), so its edge blends in what is next to it.
const MARGIN: f32 = 24.0;
/// The shadow's reach outside the panel (points); the callback's rect is the panel grown by it.
pub const SHADOW: f32 = 28.0;

struct Gl {
    prog: glow::Program,
    vao: glow::VertexArray,
    tex: [glow::Texture; 4],
    fbo: [glow::Framebuffer; 4],
    size: [(i32, i32); 4],
}

static STATE: Mutex<Option<Result<Gl, String>>> = Mutex::new(None);
/// DECO_BLUR_TIME: (frames, total) of the callback's GPU time (glFinish on both sides); printed every 120 frames.
static TIMED: Mutex<(u32, std::time::Duration)> = Mutex::new((0, std::time::Duration::ZERO));

/// The callback for `panel` (scaled by the open animation) over the screen region `behind`, faded by `opacity`.
pub fn callback(panel: Rect, behind: Rect, radius: f32, shadow: f32, opacity: f32) -> egui::PaintCallback {
    egui::PaintCallback {
        rect: panel.expand(SHADOW),
        callback: std::sync::Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
            let timed = std::env::var_os("DECO_BLUR_TIME").is_some();
            if timed {
                unsafe { painter.gl().finish() };
            }
            let t0 = std::time::Instant::now();
            let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
            let gl = painter.gl();
            match st.get_or_insert_with(|| unsafe { Gl::new(gl) }) {
                Ok(g) => unsafe { g.draw(gl, &info, painter.intermediate_fbo(), panel, behind, [radius, SHADOW, shadow, opacity]) },
                Err(e) if !e.is_empty() => {
                    eprintln!("blur: {e}"); // once; the panel's tint is then opaque enough on its own
                    *e = String::new();
                }
                Err(_) => {}
            }
            if timed {
                unsafe { gl.finish() };
                let mut t = TIMED.lock().unwrap_or_else(|e| e.into_inner());
                t.0 += 1;
                t.1 += t0.elapsed();
                if t.0 % 120 == 0 {
                    println!("blur: {:?} per frame (mean of {})", t.1 / t.0, t.0);
                }
            }
        })),
    }
}

/// False once the GL setup failed (no blur: the caller makes its tint opaque).
pub fn works() -> bool {
    !matches!(*STATE.lock().unwrap_or_else(|e| e.into_inner()), Some(Err(_)))
}

impl Gl {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let v = egui_glow::ShaderVersion::get(gl);
            if !v.is_new_shader_interface() {
                return Err(format!("{v:?}: needs GLSL 1.40 / ES 3.0"));
            }
            let head = format!("{}{}", v.version_declaration(), if v.is_embedded() { "precision highp float;\n" } else { "" });
            let prog = gl.create_program()?;
            for (kind, src) in [(glow::VERTEX_SHADER, VERT), (glow::FRAGMENT_SHADER, FRAG)] {
                let s = gl.create_shader(kind)?;
                gl.shader_source(s, &format!("{head}{src}"));
                gl.compile_shader(s);
                if !gl.get_shader_compile_status(s) {
                    return Err(gl.get_shader_info_log(s));
                }
                gl.attach_shader(prog, s);
                gl.delete_shader(s);
            }
            gl.link_program(prog);
            if !gl.get_program_link_status(prog) {
                return Err(gl.get_program_info_log(prog));
            }
            let vao = gl.create_vertex_array()?;
            let mut tex = vec![];
            let mut fbo = vec![];
            for _ in 0..4 {
                let t = gl.create_texture()?;
                gl.bind_texture(glow::TEXTURE_2D, Some(t));
                for (k, val) in [
                    (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                    (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                    (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                    (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                ] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, k, val as i32);
                }
                tex.push(t);
                fbo.push(gl.create_framebuffer()?);
            }
            Ok(Self { prog, vao, tex: tex.try_into().unwrap(), fbo: fbo.try_into().unwrap(), size: [(0, 0); 4] })
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw(&mut self, gl: &glow::Context, info: &egui::PaintCallbackInfo, target: Option<glow::Framebuffer>, panel: Rect, behind: Rect, look: [f32; 4]) {
        let ppp = info.pixels_per_point;
        let [sw, sh] = info.screen_size_px.map(|v| v as i32);
        // the region behind, in window pixels with GL's y up
        let r = behind.expand(MARGIN);
        let x0 = ((r.min.x * ppp).floor() as i32).clamp(0, sw);
        let x1 = ((r.max.x * ppp).ceil() as i32).clamp(0, sw);
        let y0 = (sh - (r.max.y * ppp).ceil() as i32).clamp(0, sh);
        let y1 = (sh - (r.min.y * ppp).floor() as i32).clamp(0, sh);
        let (w, h) = (x1 - x0, y1 - y0);
        if w < 16 || h < 16 {
            return;
        }
        let size = [0, 1, 2, 3].map(|k| ((w >> k).max(1), (h >> k).max(1)));
        unsafe {
            for k in 0..4 {
                if self.size[k] != size[k] {
                    gl.bind_texture(glow::TEXTURE_2D, Some(self.tex[k]));
                    gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, size[k].0, size[k].1, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
                    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo[k]));
                    gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(self.tex[k]), 0);
                    self.size[k] = size[k];
                }
            }
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            gl.bind_framebuffer(glow::FRAMEBUFFER, target);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.tex[0]));
            gl.copy_tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, x0, y0, w, h);
            gl.use_program(Some(self.prog));
            gl.bind_vertex_array(Some(self.vao));
            let u = |n: &str| gl.get_uniform_location(self.prog, n);
            gl.uniform_1_i32(u("t").as_ref(), 0);
            // dual Kawase: 1 → 1/2 → 1/4 → 1/8, then back up to 1/2 (the composite samples that, linearly)
            for (from, to, mode) in [(0, 1, 0), (1, 2, 0), (2, 3, 0), (3, 2, 1), (2, 1, 1)] {
                let (dw, dh) = size[to];
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo[to]));
                gl.viewport(0, 0, dw, dh);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.tex[from]));
                gl.uniform_1_i32(u("mode").as_ref(), mode);
                gl.uniform_2_f32(u("dst").as_ref(), dw as f32, dh as f32);
                gl.uniform_2_f32(u("texel").as_ref(), 1.0 / size[from].0 as f32, 1.0 / size[from].1 as f32);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }
            // back on the window: the blurred region inside the rounded rect, the shadow around it
            gl.bind_framebuffer(glow::FRAMEBUFFER, target);
            gl.viewport(0, 0, sw, sh);
            let v = info.viewport_in_pixels();
            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(v.left_px, v.from_bottom_px, v.width_px, v.height_px);
            gl.enable(glow::BLEND); // egui's premultiplied blend function is still set
            gl.bind_texture(glow::TEXTURE_2D, Some(self.tex[1]));
            gl.uniform_1_i32(u("mode").as_ref(), 2);
            gl.uniform_4_f32(u("cap").as_ref(), x0 as f32, y0 as f32, w as f32, h as f32);
            let c = panel.center();
            gl.uniform_4_f32(u("box").as_ref(), c.x * ppp, sh as f32 - c.y * ppp, panel.width() * ppp / 2.0, panel.height() * ppp / 2.0);
            gl.uniform_4_f32(u("look").as_ref(), look[0] * ppp, look[1] * ppp, look[2], look[3]);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_vertex_array(None);
        }
    }
}
