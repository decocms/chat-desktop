//! The rail's home mark: the web's agent cube (web/features/home/cube.ts mountRailCube, RailCube.svelte), its own
//! fragment shader (`assets/cube.frag`, verbatim from decocms/chat cubeShader.ts) drawn by a glow paint callback at
//! the window's pixel density, so it is as crisp as the web's canvas. It stands still in the web's rest pose and turns
//! slowly (one turn every 6 s, about Y) while an agent works in one of your rooms; when that stops it finishes the
//! turn it is in and rests.

use eframe::egui_glow;
use eframe::glow::{self, HasContext};
use egui::Rect;
use std::sync::Mutex;

const VERT: &str = "void main() { vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2)); gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0); }";
const FRAG: &str = include_str!("../assets/cube.frag");
/// CUBE.rest (cubeShader.ts): the pose the cube rests in, its numbers as the web writes them.
#[allow(clippy::approx_constant)]
const REST: [f32; 9] = [
    0.707_106_8, 0.0, 0.707_106_8, -0.363_869_5, 0.857_436_9, 0.363_869_5, -0.606_299_4, -0.514_589_2, 0.606_299_4,
];
const TURN: f32 = std::f32::consts::TAU;
/// One turn every 6 s (mountRailCube's SPEED).
const SPEED: f32 = TURN / 6.0;

/// The cube's turn: the angle about Y, and whether it is still turning.
#[derive(Default)]
pub struct Spin {
    angle: f32,
    last: Option<std::time::Instant>,
}

impl Spin {
    /// Advances the turn while `working` (or until the turn in progress ends); true while it moves.
    pub fn tick(&mut self, working: bool) -> bool {
        let now = std::time::Instant::now();
        if !working && self.angle == 0.0 {
            self.last = None;
            return false;
        }
        let dt = self.last.map_or(0.0, |l| (now - l).as_secs_f32().min(0.05));
        self.last = Some(now);
        self.angle += SPEED * dt;
        if self.angle >= TURN {
            self.angle -= TURN;
            if !working {
                (self.angle, self.last) = (0.0, None);
                return false;
            }
        }
        true
    }
}

fn mul(a: &[f32; 9], b: &[f32; 9]) -> [f32; 9] {
    std::array::from_fn(|i| {
        let (r, c) = (i / 3, i % 3);
        a[r * 3] * b[c] + a[r * 3 + 1] * b[3 + c] + a[r * 3 + 2] * b[6 + c]
    })
}

fn rot_y(t: f32) -> [f32; 9] {
    let (s, c) = t.sin_cos();
    [c, 0.0, s, 0.0, 1.0, 0.0, -s, 0.0, c]
}

struct Gl {
    prog: glow::Program,
    vao: glow::VertexArray,
}

static STATE: Mutex<Option<Result<Gl, String>>> = Mutex::new(None);

/// The cube over `rect` (the web's 48 px canvas around the 36 px tile), turned `spin`, in the dark theme's light or not.
pub fn callback(rect: Rect, spin: &Spin, dark: bool) -> egui::PaintCallback {
    let rot = mul(&rot_y(spin.angle), &REST);
    egui::PaintCallback {
        rect,
        callback: std::sync::Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
            let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
            let gl = painter.gl();
            match st.get_or_insert_with(|| unsafe { Gl::new(gl) }) {
                Ok(g) => unsafe {
                    let v = info.viewport_in_pixels();
                    gl.use_program(Some(g.prog));
                    gl.bind_vertex_array(Some(g.vao));
                    let u = |n: &str| gl.get_uniform_location(g.prog, n);
                    gl.uniform_2_f32(u("uOff").as_ref(), v.left_px as f32, v.from_bottom_px as f32);
                    gl.uniform_2_f32(u("uRes").as_ref(), v.width_px as f32, v.height_px as f32);
                    gl.uniform_matrix_3_f32_slice(u("uRot").as_ref(), false, &rot);
                    gl.uniform_1_f32(u("uDark").as_ref(), if dark { 1.0 } else { 0.0 });
                    gl.uniform_1_f32(u("uTime").as_ref(), 0.0);
                    gl.enable(glow::BLEND); // egui's premultiplied blend; the shader's output is premultiplied too
                    gl.draw_arrays(glow::TRIANGLES, 0, 3);
                    gl.bind_vertex_array(None);
                },
                Err(e) if !e.is_empty() => {
                    eprintln!("cube: {e}");
                    *e = String::new();
                }
                Err(_) => {}
            }
        })),
    }
}

impl Gl {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let v = egui_glow::ShaderVersion::get(gl);
            if !v.is_new_shader_interface() {
                return Err(format!("{v:?}: needs GLSL 1.40 / ES 3.0"));
            }
            let head = format!("{}{}", v.version_declaration(), if v.is_embedded() { "precision highp float;\n" } else { "" });
            // WebGL 1 → GLSL 1.40: the output variable, and gl_FragCoord relative to the callback's rect (the web's canvas)
            let frag = format!("uniform vec2 uOff;\nout vec4 fragOut;\n{}", FRAG.replace("gl_FragColor", "fragOut").replace("gl_FragCoord.xy", "(gl_FragCoord.xy - uOff)"));
            let prog = gl.create_program()?;
            for (kind, src) in [(glow::VERTEX_SHADER, VERT), (glow::FRAGMENT_SHADER, frag.as_str())] {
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
            Ok(Self { prog, vao: gl.create_vertex_array()? })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spin_finishes_its_turn() {
        let mut s = Spin::default();
        assert!(!s.tick(false), "at rest and idle: still");
        assert!(s.tick(true));
        s.angle = TURN - 0.001;
        s.last = Some(std::time::Instant::now() - std::time::Duration::from_millis(40));
        assert!(!s.tick(false), "stopping ends the turn in the rest pose");
        assert_eq!(s.angle, 0.0);
        s.angle = 1.0;
        assert!(s.tick(false), "a turn in progress goes on after the work stops");
    }
}
