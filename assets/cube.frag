
precision highp float;
uniform vec2 uRes;
uniform mat3 uRot;
uniform float uDark;
uniform float uTime;

const float TAU = 6.2831853;
float fh(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
float fn(vec2 p) {
  vec2 i = floor(p);
  vec2 f = fract(p);
  f = f * f * (3.0 - 2.0 * f);
  return mix(mix(fh(i), fh(i + vec2(1.0, 0.0)), f.x), mix(fh(i + vec2(0.0, 1.0)), fh(i + vec2(1.0, 1.0)), f.x), f.y);
}
vec2 frot(vec2 p, float a) {
  float c = cos(a);
  float k = sin(a);
  return vec2(c * p.x - k * p.y, k * p.x + c * p.y);
}
/** Coverage of a shape from its signed distance, softened over one pixel's footprint. */
float ink(float d, float aa) { return smoothstep(-aa, aa, d); }


const float HALF = 0.56;
const float ZOOM = 0.75;
const float R = 0.195;
const float CAM = 7.827;
const float IOR = 1.47;
const float SCATTER = 2.3;
const vec3 ABSORB_LOW = vec3(1.15, 0.1, 5.0);
const vec3 ABSORB_HIGH = vec3(1.5, 1.85, 0.08);
const float BAND = 0.2;
const vec3 ABSORB_SIDE = vec3(0.05, 0.75, 5.2);
const vec3 POUR_NORMAL = vec3(0.2353, 0.9412, -0.2424);
const vec3 KEY_DIR = vec3(-0.3863, 0.8111, 0.4394);
const vec3 STREAK = vec3(-0.7926, 0.5518, 0.2589);
const int STEPS = 22;

float sdBox(vec3 p, vec3 b, float r) {
  vec3 q = abs(p) - b + r;
  return length(max(q, 0.0)) + min(max(q.x, max(q.y, q.z)), 0.0) - r;
}

vec3 shellNormal(vec3 p) {
  vec2 e = vec2(0.002, 0.0);
  return normalize(vec3(
    sdBox(p + e.xyy, vec3(HALF), R) - sdBox(p - e.xyy, vec3(HALF), R),
    sdBox(p + e.yxy, vec3(HALF), R) - sdBox(p - e.yxy, vec3(HALF), R),
    sdBox(p + e.yyx, vec3(HALF), R) - sdBox(p - e.yyx, vec3(HALF), R)));
}

/** Signed height above the seam where the second pour settled on the first: slanted, with a slow fold. */
float seam(vec3 p) {
  return dot(p, POUR_NORMAL) + 0.03
    - 0.055 * sin(p.x * 4.6 + 0.8 + uTime * 0.11)
    - 0.04 * sin(p.z * 6.3 - p.x * 2.7 + 2.1 - uTime * 0.07);
}

vec3 blend(vec3 a, vec3 b, float t) {
  return -log(mix(exp(-a), exp(-b), t));
}

vec3 absorption(vec3 p) {
  float side = (p.x + p.z) * 0.7071 + 0.05 * sin(p.y * 5.2 + 1.3 + uTime * 0.09);
  vec3 low = blend(ABSORB_LOW, ABSORB_SIDE, smoothstep(-BAND - 0.14, BAND + 0.14, side));
  return blend(low, ABSORB_HIGH, smoothstep(-0.3 - BAND, 0.34 + BAND, seam(p)));
}

/** How much material the key light crosses to reach p: the three slab exits, blended so no crease shows. */
float lightDepth(vec3 p, vec3 l) {
  vec3 safe = sign(l) * max(abs(l), 0.02);
  vec3 d = (sign(l) * HALF - p) / safe;
  return -log(exp(-7.0 * d.x) + exp(-7.0 * d.y) + exp(-7.0 * d.z)) / 7.0;
}

void main() {
  float scale = uRes.y * 0.5 * ZOOM;
  vec2 uv = (gl_FragCoord.xy - uRes * 0.5) / scale;
  vec3 ro = uRot * vec3(0.0, 0.0, CAM);
  vec3 rd = uRot * normalize(vec3(uv, -CAM));

  float t = 0.0;
  float minD = 1e9;
  bool hit = false;
  for (int i = 0; i < 72; i++) {
    float d = sdBox(ro + rd * t, vec3(HALF), R);
    minD = min(minD, d);
    if (d < 0.0006) { hit = true; break; }
    t += d;
    if (t > CAM + 3.0) break;
  }
  float edge = hit ? 1.0 : 1.0 - smoothstep(0.0, 1.5 / scale, minD);
  if (edge <= 0.0) { gl_FragColor = vec4(0.0); return; }

  vec3 rim = mix(vec3(0.84, 0.82, 0.74), vec3(0.42, 0.4, 0.5), uDark);
  if (!hit) { gl_FragColor = vec4(rim, 1.0) * edge; return; }

  vec3 p0 = ro + rd * t;
  vec3 n = shellNormal(p0);
  vec3 dir = refract(rd, n, 1.0 / IOR);
  vec3 key = uRot * KEY_DIR;
  float breath = 0.5 + 0.5 * sin(uTime * 0.8);

  // Path length through the rounded box: walk the inside of the shell to the far wall.
  float len = 0.01;
  for (int i = 0; i < 28; i++) {
    float d = -sdBox(p0 + dir * len, vec3(HALF), R);
    if (d < 0.001) break;
    len += d;
  }

  vec3 page = mix(vec3(0.94, 0.96, 0.97), vec3(0.05, 0.06, 0.075), uDark);
  vec3 keyCol = mix(vec3(0.96, 0.94, 0.9), vec3(0.34, 0.4, 0.5), uDark);
  vec3 skyCol = mix(vec3(0.86, 0.84, 0.9), vec3(0.1, 0.13, 0.18), uDark);
  vec3 coreCol = vec3(1.0, 0.98, 0.9) * uDark * (2.7 + 0.7 * breath);

  // Flux entering through a face falls with its angle to the key, which is what tells the three faces apart.
  float facing = mix(1.0, 0.42 + 0.58 * smoothstep(-0.3, 0.95, dot(n, key)), 1.0 - 0.6 * uDark);
  vec3 through = vec3(1.0);
  vec3 col = vec3(0.0);
  float ds = len / float(STEPS);
  for (int i = 0; i < STEPS; i++) {
    vec3 p = p0 + dir * (float(i) + 0.5) * ds;
    vec3 sa = absorption(p);
    float depth = max(-sdBox(p, vec3(HALF), R), 0.0);
    // Scattered light keeps travelling, so it dies with the absorption and only a part of the scattering.
    vec3 light = keyCol * facing * exp(-(sa + 0.8) * lightDepth(p, key));
    light += skyCol * exp(-(sa * 1.6 + 0.4) * depth);
    float core = length((p - vec3(0.0, 0.04, 0.0)) * vec3(1.0, 1.2, 1.0));
    light += coreCol * exp(-sa * core * 1.1) / (1.0 + 13.0 * core * core);
    vec3 st = sa + SCATTER;
    vec3 seg = exp(-st * ds);
    col += through * light * (1.0 - seg) * SCATTER / st;
    through *= seg;
  }
  col += through * page;

  // The seam itself: a faint veil of trapped haze, met once by the ray and brighter where it is crossed at a slant.
  float sv = clamp(-seam(p0) / dot(dir, POUR_NORMAL), 0.0, len);
  for (int i = 0; i < 2; i++) {
    float g = seam(p0 + dir * sv);
    float g2 = seam(p0 + dir * (sv + 0.01));
    sv = clamp(sv - g * 0.01 / (g2 - g + 1e-5), 0.0, len);
  }
  vec3 pv = p0 + dir * sv;
  float onSeam = smoothstep(0.03, 0.0, abs(seam(pv))) * smoothstep(0.0, 0.05, sv) * smoothstep(0.0, 0.06, len - sv);
  float folds = 0.55 + 0.45 * sin(pv.x * 17.0 + 3.0 * sin(pv.z * 6.0) + uTime * 0.2) * sin(pv.z * 13.0 - 1.3);
  float slant = 1.0 / (0.55 + abs(dot(dir, POUR_NORMAL)));
  vec3 veilCol = mix(vec3(1.0), vec3(0.75, 0.95, 0.9), uDark);
  col += veilCol * onSeam * folds * slant * exp(-(SCATTER * 0.7 + absorption(pv) * 0.6) * sv) * mix(0.085, 0.11, uDark) * (0.85 + 0.3 * breath);

  

  // The polished skin: a gentle Fresnel rim over the body, and one strip light the fillet sweeps into a streak.
  float cosi = clamp(dot(n, -rd), 0.0, 1.0);
  float fres = 0.04 + 0.96 * pow(1.0 - cosi, 5.0);
  vec3 refl = reflect(rd, n) * uRot;
  vec3 env = mix(rim, mix(vec3(0.93, 0.97, 1.0), vec3(0.5, 0.62, 0.74), uDark), smoothstep(-0.2, 0.9, refl.y) * cosi);
  col = mix(col, env, clamp(fres * 0.75, 0.0, 1.0));
  float strip = 0.8 * pow(max(dot(refl, STREAK), 0.0), 60.0) + 0.2 * pow(max(dot(refl, STREAK), 0.0), 12.0);
  // A flat face only flashes faintly when it swings through the light; the fillets hold the streak.
  vec3 an = abs(n);
  strip *= mix(0.22, 1.0, smoothstep(0.0, 0.07, 1.0 - max(an.x, max(an.y, an.z))));
  col += mix(vec3(1.0, 1.0, 0.96), vec3(0.8, 0.95, 0.9), uDark) * strip * mix(0.95, 0.5, uDark);

  gl_FragColor = vec4(col, 1.0);
}
