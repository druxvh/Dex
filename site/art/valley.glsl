// The valley on the landing page: a lake between mountains, by day and by night.
//
// Nothing here is a photo. `render.html` draws the pictures in site/public with it, once, and the
// hero uses its sky and its water while the page is open (src/valley.frag). Distances are in
// something like 10 metres. The visitor stands at the origin and looks along z, y is up.

// Whoever includes this sets them: 0 is day and 1 is night, and seconds.
float night = 0.0;
float time = 40.0;

/// How many layers the aurora is made of.
#ifndef CURTAINS
#define CURTAINS 56
#endif

const vec3 EYE = vec3(0.0, 4.1, -1.5);
/// Where the far horizon is in the picture, which reaches from -0.5 to 0.5.
const float HORIZON = -0.14;

/// The direction from the eye through a spot of the picture.
vec3 look(vec2 at) {
  return normalize(vec3(at.x, at.y - HORIZON, 1.02));
}

// ---- chance ----

float hash(ivec2 p) {
  uvec2 q = uvec2(p) * uvec2(1597334677u, 3812015801u);
  uint n = (q.x ^ q.y) * 1597334677u;
  n ^= n >> 15;
  n *= 2246822519u;
  n ^= n >> 13;
  return float(n) / 4294967295.0;
}

float hash(ivec3 p) {
  uvec3 q = uvec3(p) * uvec3(1597334677u, 3812015801u, 2798796415u);
  uint n = (q.x ^ q.y ^ q.z) * 1597334677u;
  n ^= n >> 15;
  n *= 2246822519u;
  n ^= n >> 13;
  return float(n) / 4294967295.0;
}

vec2 hash2(ivec2 p) {
  return vec2(hash(p), hash(p + ivec2(57, 113)));
}

/// Smooth noise from 0 to 1, and its slope.
vec3 noised(vec2 at) {
  ivec2 i = ivec2(floor(at));
  vec2 f = fract(at);
  vec2 u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
  vec2 du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
  float a = hash(i);
  float b = hash(i + ivec2(1, 0));
  float c = hash(i + ivec2(0, 1));
  float d = hash(i + ivec2(1, 1));
  float value = a + (b - a) * u.x + (c - a) * u.y + (a - b - c + d) * u.x * u.y;
  return vec3(value, du * (vec2(b - a, c - a) + (a - b - c + d) * u.yx));
}

float noise(vec2 at) {
  return noised(at).x;
}

float noise(vec3 at) {
  ivec3 i = ivec3(floor(at));
  vec3 f = fract(at);
  f = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
  vec2 u = vec2(0.0, 1.0);
  vec4 near = vec4(hash(i), hash(i + ivec3(1, 0, 0)), hash(i + ivec3(0, 1, 0)), hash(i + ivec3(1, 1, 0)));
  vec4 far = vec4(hash(i + ivec3(0, 0, 1)), hash(i + ivec3(1, 0, 1)), hash(i + ivec3(0, 1, 1)), hash(i + ivec3(1)));
  vec4 plane = mix(near, far, f.z);
  vec2 row = mix(plane.xy, plane.zw, f.y);
  return mix(row.x, row.y, f.x);
}

const mat2 TURN = mat2(0.8, 0.6, -0.6, 0.8);
const mat3 TWIST = mat3(0.0, 0.8, 0.6, -0.8, 0.36, -0.48, -0.6, -0.48, 0.64);

/// Noise with finer and finer waves on top.
float fbm(vec2 p, int waves) {
  float sum = 0.0;
  float height = 0.5;
  for (int i = 0; i < waves; i++) {
    sum += height * noise(p);
    height *= 0.5;
    p = TURN * p * 2.03;
  }
  return sum;
}

/// Rock that water has worn: the steeper it already is, the less the finer waves add.
float worn(vec2 p, int waves) {
  float sum = 0.0;
  float height = 1.0;
  vec2 slope = vec2(0.0);
  for (int i = 0; i < waves; i++) {
    vec3 wave = noised(p);
    slope += wave.yz;
    sum += height * wave.x / (1.0 + dot(slope, slope));
    height *= 0.5;
    p = TURN * p * 2.02;
  }
  return sum;
}

/// The larger of two, without an edge where they meet.
float larger(float a, float b, float soft) {
  float h = max(soft - abs(a - b), 0.0) / soft;
  return max(a, b) + h * h * soft * 0.25;
}

// ---- land ----

/// Distance from the middle of the lake: 1 is the shore, less is water.
float shore(vec2 p) {
  p.x += 3.2 * sin(p.y * 0.11 + 1.3) + 1.6 * sin(p.y * 0.29) + 5.0 * (noise(p * 0.11) - 0.5);
  p.y += 2.4 * sin(p.x * 0.13 + 0.6) + 4.5 * (noise(p * 0.13 + 8.0) - 0.5);
  return length((p - vec2(-1.0, 40.0)) / vec2(27.0, 25.0));
}

/// Soft hills, and the meadow in front.
float ground(vec2 p) {
  float edge = shore(p);
  float height = min((edge - 1.0) * 3.4, 2.2 + 0.9 * (edge - 1.0));
  float side = smoothstep(10.0, 46.0, abs(p.x + 2.0));
  float far = smoothstep(26.0, 60.0, p.y);
  height += side * (3.5 + 9.0 * noise(p * 0.045 + 7.0)) * smoothstep(1.0, 1.5, edge) * mix(0.45, 1.0, far);
  height += far * smoothstep(1.0, 1.7, edge) * 5.0 * noise(p * 0.05 + 3.0);
  return larger(height, 1.15 - 0.012 * p.y * p.y + 0.9 * noise(p * 0.16 + 2.0), 1.2);
}

float cone(vec2 p, vec2 at, vec2 wide, float high, float steep) {
  return high * pow(max(0.0, 1.0 - length((p - at) / wide)), steep);
}

/// The mountains in broad strokes.
float peaks(vec2 p) {
  float h = cone(p, vec2(62.0, 132.0), vec2(84.0, 84.0), 47.0, 1.02);
  h = larger(h, cone(p, vec2(-80.0, 128.0), vec2(88.0, 80.0), 43.0, 1.0), 10.0);
  h = larger(h, cone(p, vec2(128.0, 150.0), vec2(80.0, 80.0), 44.0, 1.0), 10.0);
  h = larger(h, cone(p, vec2(-34.0, 214.0), vec2(100.0, 70.0), 43.0, 1.05), 10.0);
  return larger(h, cone(p, vec2(22.0, 250.0), vec2(120.0, 70.0), 36.0, 1.0), 10.0);
}

float land(vec2 p, int waves) {
  float height = ground(p);
  float dry = smoothstep(1.25, 2.1, shore(p));
  float peak = peaks(p + vec2(16.0 * noise(p * 0.022), 14.0 * noise(p * 0.022 + 9.0)) - 7.0) * dry;
  if (peak < 0.2) return height;
  float rock = worn(p * 0.027, waves);
  float ridge = 1.0 - abs(2.0 * noise(p * 0.030 + 4.0) - 1.0);
  float mountain = peak * (0.38 + 0.42 * rock + 0.36 * ridge * ridge);
  mountain += (rock - 0.75) * 6.0 * smoothstep(2.0, 16.0, peak) - 3.0 * (1.0 - dry) - 1.0;
  return larger(height, mountain, 4.0);
}

/// How high the firs are at a place, and whether there is one.
float firs(vec2 p, out float is) {
  is = 0.0;
  float wood = smoothstep(1.12, 1.3, shore(p)) * smoothstep(34.0, 44.0, p.y) * (1.0 - smoothstep(150.0, 170.0, p.y));
  wood *= 1.0 - smoothstep(11.0, 19.0, peaks(p));
  wood *= smoothstep(0.38, 0.52, noise(p * 0.07 + 21.0) + 0.25 * smoothstep(14.0, 30.0, abs(p.x)));
  if (wood < 0.02) return 0.0;
  float best = 0.0;
  vec2 grid = p * 1.22;
  ivec2 cell = ivec2(floor(grid));
  for (int j = -1; j <= 1; j++) {
    for (int i = -1; i <= 1; i++) {
      ivec2 tree = cell + ivec2(i, j);
      if (hash(tree + 31) > wood * 1.15) continue;
      float away = length(grid - (vec2(tree) + 0.2 + 0.6 * hash2(tree)));
      best = max(best, (1.0 - away / 0.56) * (1.1 + 1.25 * hash(tree + 77)));
    }
  }
  is = step(0.05, best);
  return max(best, 0.0);
}

float surface(vec2 p, int waves) {
  float is;
  return land(p, waves) + firs(p, is);
}

// ---- sky ----

/// Where the light comes from: the sun, or at night the moon.
vec3 lamp() {
  return normalize(mix(vec3(-0.66, 0.46, -0.56), vec3(0.52, 0.42, -0.38), night));
}

/// Thin clouds, high up.
float veil(vec2 p, int waves) {
  vec2 bend = vec2(fbm(p * 0.9 + time * 0.012, 4), fbm(p * 0.9 + 5.2, 4));
  return fbm(p + 1.6 * bend + vec2(time * 0.02, 0.0), waves);
}

vec3 daySky(vec3 ray, int waves) {
  float up = max(ray.y, 0.0);
  vec3 c = mix(vec3(1.05, 0.88, 0.80), vec3(0.90, 0.92, 0.99), smoothstep(0.02, 0.27, up));
  c = mix(c, vec3(0.49, 0.72, 0.98), smoothstep(0.13, 0.78, up));
  if (ray.y <= 0.0) return c;
  vec2 p = ray.xz / (ray.y + 0.16) * 0.85;
  float thick = veil(p, waves);
  float light = (thick - veil(p + vec2(-0.22, -0.12), max(waves - 2, 3))) * 3.2 + 0.62;
  vec3 cloud = mix(vec3(0.80, 0.82, 0.95), vec3(1.05, 1.02, 0.99), clamp(light, 0.0, 1.0));
  return mix(c, cloud, smoothstep(0.55, 0.86, thick) * 0.78 * smoothstep(0.05, 0.35, ray.y));
}

vec3 nightSky(vec3 ray) {
  float up = max(ray.y, 0.0);
  vec3 c = mix(vec3(0.13, 0.17, 0.34), vec3(0.045, 0.06, 0.15), smoothstep(0.0, 0.45, up));
  return mix(c, vec3(0.018, 0.022, 0.07), smoothstep(0.3, 0.95, up));
}

vec3 stars(vec3 ray) {
  vec2 p = vec2(atan(ray.x, ray.z), asin(ray.y)) * 150.0;
  ivec2 cell = ivec2(floor(p));
  float away = length(fract(p) - 0.2 - 0.6 * hash2(cell));
  float bright = smoothstep(0.985 - 0.03 * ray.y, 1.0, hash(cell + 9)) * exp(-away * away * 38.0) * 2.4;
  return mix(vec3(0.75, 0.85, 1.0), vec3(1.0, 0.9, 0.8), hash(cell + 3)) * bright;
}

/// The northern lights: a wavy sheet, looked at in many heights at once.
vec3 aurora(vec3 ray, float jitter) {
  if (ray.y < 0.03) return vec3(0.0);
  vec3 sum = vec3(0.0);
  for (int i = 0; i < CURTAINS; i++) {
    float high = (float(i) + jitter) / float(CURTAINS);
    vec2 p = ray.xz / (ray.y + 0.10) * (1.0 + high * 1.5) * 0.72;
    float bend = 1.5 * fbm(vec2(p.x * 0.42 + time * 0.01, 1.0), 3);
    bend += 0.38 * sin(p.x * 1.15 + time * 0.05) + 0.10 * sin(p.x * 3.4 - time * 0.09);
    float front = p.y - 0.62 - bend * 0.85;
    float back = p.y - 1.75 - bend * 1.25;
    float fold = 0.42 + 0.9 * pow(noise(vec2(p.x * 6.0 + time * 0.12, p.y * 0.3)), 2.0);
    fold += 0.35 * noise(vec2(p.x * 17.0, 3.0));
    float sheet = exp(-front * front * 26.0) + 0.62 * exp(-back * back * 12.0);
    vec3 tone = mix(vec3(0.30, 0.55, 1.0), vec3(0.72, 0.38, 1.0), smoothstep(0.35, 0.95, high));
    tone = mix(vec3(0.24, 1.0, 0.74), tone, smoothstep(0.10, 0.6, high));
    sum += tone * sheet * fold * (exp(-high * 2.6) + 0.9 * exp(-high * 14.0)) * smoothstep(0.0, 0.03, high);
  }
  return sum / float(CURTAINS) * 3.6 * smoothstep(0.03, 0.2, ray.y);
}

/// Adds the moon to the colour of the sky behind it.
vec3 moon(vec3 behind, vec3 ray) {
  vec2 p = ray.xy / max(ray.z, 0.01) * 1.02 - vec2(0.50, 0.335);
  float away = length(p);
  behind += vec3(0.55, 0.68, 1.0) * (0.16 * exp(-away * 7.0) + 0.30 * exp(-away * 34.0));
  vec3 face = vec3(0.99, 0.98, 0.93) * (0.84 + 0.18 * noise(p * 60.0 + 3.0));
  return mix(behind, face, smoothstep(0.0315, 0.0300, away));
}

// Heaps of white, each of a few balls with a flat base. They leave the middle to the headline.
const int BALLS = 23;
const vec3 AT[BALLS] = vec3[](
  // on the left
  vec3(-520.0, 150.0, 660.0), vec3(-395.0, 128.0, 640.0), vec3(-640.0, 205.0, 680.0),
  vec3(-478.0, 222.0, 690.0), vec3(-300.0, 108.0, 650.0),
  // on the right
  vec3(470.0, 150.0, 720.0), vec3(600.0, 190.0, 720.0), vec3(355.0, 122.0, 710.0),
  vec3(520.0, 246.0, 740.0), vec3(690.0, 150.0, 730.0),
  // behind the farthest peaks
  vec3(-105.0, 132.0, 930.0), vec3(-40.0, 142.0, 940.0), vec3(30.0, 128.0, 930.0),
  // two on their own
  vec3(150.0, 246.0, 900.0), vec3(192.0, 260.0, 905.0), vec3(236.0, 250.0, 900.0),
  vec3(272.0, 242.0, 900.0), vec3(-318.0, 322.0, 820.0), vec3(-276.0, 342.0, 825.0),
  vec3(-232.0, 330.0, 820.0), vec3(-196.0, 320.0, 815.0), vec3(-214.0, 316.0, 815.0),
  vec3(-300.0, 312.0, 820.0)
);
const vec3 WIDE[BALLS] = vec3[](
  vec3(165.0, 85.0, 110.0), vec3(120.0, 62.0, 90.0), vec3(150.0, 105.0, 110.0),
  vec3(105.0, 78.0, 80.0), vec3(86.0, 34.0, 70.0),
  vec3(150.0, 78.0, 110.0), vec3(150.0, 108.0, 110.0), vec3(105.0, 48.0, 85.0),
  vec3(105.0, 80.0, 80.0), vec3(130.0, 80.0, 90.0),
  vec3(70.0, 30.0, 60.0), vec3(66.0, 42.0, 56.0), vec3(70.0, 22.0, 50.0),
  vec3(40.0, 20.0, 40.0), vec3(44.0, 34.0, 42.0), vec3(46.0, 28.0, 42.0),
  vec3(38.0, 14.0, 36.0), vec3(40.0, 18.0, 40.0), vec3(46.0, 34.0, 44.0),
  vec3(44.0, 24.0, 42.0), vec3(36.0, 13.0, 36.0), vec3(30.0, 10.0, 30.0),
  vec3(28.0, 9.0, 28.0)
);

float puff(vec3 p, int waves) {
  float inside = -1.0;
  for (int k = 0; k < BALLS; k++) {
    vec3 q = (p - AT[k]) / WIDE[k];
    q.y *= q.y < 0.0 ? 2.3 : 1.0;
    inside = max(inside, 1.0 - length(q));
  }
  if (inside < -0.32) return 0.0;
  float sum = 0.0;
  float height = 0.5;
  vec3 q = p * 0.0205 + vec3(time * 0.004, 0.0, 0.0);
  for (int i = 0; i < waves; i++) {
    sum += height * (1.0 - abs(2.0 * noise(q) - 1.0));
    height *= 0.52;
    q = TWIST * q * 2.09;
  }
  return smoothstep(0.02, 0.36, inside * 1.2 + (sum - 0.60) * 1.7);
}

/// The colour of the heaps in a direction, and how much they cover. Far too slow for a page.
vec4 heaps(vec3 ray, float jitter) {
  const int STEPS = 140;
  if (ray.y < 0.015 || ray.z < 0.2) return vec4(0.0);
  float from = 520.0 / ray.z;
  float pace = (1010.0 / ray.z - from) / float(STEPS);
  float at = from + pace * jitter;
  float through = 1.0;
  float weight = 0.0;
  vec3 sum = vec3(0.0);
  for (int i = 0; i < STEPS; i++) {
    vec3 p = EYE + ray * at;
    float thick = puff(p, 6);
    if (thick > 0.004) {
      float before = 0.0; // how much cloud is between here and the sun
      float reach = 6.0;
      for (int k = 0; k < 8; k++) {
        before += puff(p + lamp() * reach * float(k + 1), k < 3 ? 5 : 3) * reach;
        reach *= 1.18;
      }
      float direct = (exp(-before * 0.085) * 0.80 + 0.20 * exp(-before * 0.018)) * (1.0 - 0.45 * exp(-thick * 5.0));
      vec3 shadow = mix(vec3(0.74, 0.55, 0.70), vec3(0.62, 0.66, 0.90), smoothstep(100.0, 280.0, p.y));
      float cover = (1.0 - exp(-thick * pace * 0.085)) * through;
      sum += (vec3(1.02, 0.80, 0.62) * direct * 0.92 + shadow * 0.66) * cover;
      weight += cover;
      through -= cover;
      if (through < 0.01) break;
    }
    at += pace;
  }
  if (weight < 0.001) return vec4(0.0);
  float low = 0.52 * exp(-max(ray.y / ray.z - 0.08, 0.0) * 9.0);
  vec3 c = mix(sum / weight, vec3(1.03, 0.86, 0.80), low);
  return vec4(c, (1.0 - through) * smoothstep(0.02, 0.09, ray.y));
}

/// All of the sky, slowly.
vec3 sky(vec3 ray, float jitter) {
  if (night > 0.5) return moon(nightSky(ray) + stars(ray) * smoothstep(0.02, 0.2, ray.y) + aurora(ray, jitter), ray);
  vec4 cloud = heaps(ray, jitter);
  return mix(daySky(ray, 8), cloud.rgb, cloud.a);
}

// ---- light ----

/// What a colour looks like from far away.
vec3 air(vec3 c, float away, vec3 ray) {
  float haze = 1.0 - exp(-pow(away * 0.0052, 1.35));
  vec3 day = mix(vec3(0.98, 0.84, 0.84), vec3(0.76, 0.84, 0.98), smoothstep(-0.35, 0.6, ray.x * 0.9 + 0.25));
  return mix(c, mix(day, vec3(0.10, 0.15, 0.31), night), haze * mix(0.93, 0.9, night));
}

/// Follows a ray to the land. Returns how far that is, or -1.
float march(vec3 from, vec3 ray, float start, float end, int steps, int waves) {
  float at = start;
  float last = start;
  for (int i = 0; i < steps; i++) {
    vec3 p = from + ray * at;
    float above = p.y - surface(p.xz, waves);
    if (above < 0.0012 * at) {
      for (int k = 0; k < 7; k++) {
        float middle = 0.5 * (last + at);
        vec3 q = from + ray * middle;
        if (q.y < surface(q.xz, waves)) at = middle;
        else last = middle;
      }
      return at;
    }
    last = at;
    at += max(0.012 * (1.0 + at * 0.06), above * 0.34);
    if (at > end) break;
  }
  return -1.0;
}

vec3 normalOf(vec2 p, float away, int waves) {
  float e = max(0.012, 0.0011 * away);
  float h = surface(p, waves);
  return normalize(vec3(h - surface(p + vec2(e, 0.0), waves), e, h - surface(p + vec2(0.0, e), waves)));
}

/// How much of the light gets to a place.
float lit(vec3 p) {
  vec3 l = lamp();
  float most = 1.0;
  float at = 0.25;
  for (int i = 0; i < 70; i++) {
    vec3 q = p + l * at;
    float above = q.y - surface(q.xz, 5);
    most = min(most, 14.0 * above / at);
    if (most < 0.01 || q.y > 66.0) break;
    at += clamp(above * 0.6, 0.12, 5.0);
  }
  return clamp(most, 0.0, 1.0);
}

/// The colour of the land at a place that is `away` from the eye.
vec3 paint(vec3 p, vec3 ray, float away, bool isNear) {
  vec2 g = p.xz;
  vec3 normal = normalOf(g, away, isNear ? 9 : 6);
  float edge = shore(g);
  float height = peaks(g);
  float is;
  firs(g, is);
  float patches = fbm(g * 0.55, 4);
  float fine = noise(g * 3.1);

  vec3 grass = mix(vec3(0.20, 0.47, 0.37), vec3(0.41, 0.62, 0.40), smoothstep(0.25, 0.75, patches));
  grass = mix(grass, vec3(0.60, 0.74, 0.50), 0.28 * fine);
  vec3 rock = mix(vec3(0.34, 0.30, 0.40), vec3(0.60, 0.52, 0.56), fbm(vec2(p.y * 0.5 + patches * 2.0, g.x * 0.06), 4));
  float mountain = smoothstep(3.0, 16.0, height);
  vec3 c = mix(grass, rock, smoothstep(0.0, 0.5, mountain) * smoothstep(0.86, 0.62, normal.y + 0.12 * (1.0 - mountain)));
  c = mix(c, rock, smoothstep(0.35, 0.8, mountain));
  float line = 9.0 + 9.0 * noise(g * 0.05) + 4.0 * noise(g * 0.35);
  float snow = smoothstep(line, line + 6.0, p.y) * smoothstep(0.34, 0.60, normal.y + 0.16 * noise(g * 0.45));
  c = mix(c, vec3(0.90, 0.91, 0.97), snow);
  c = mix(c, vec3(0.11, 0.33, 0.30) + 0.06 * fine, is);
  c = mix(c, vec3(0.74, 0.70, 0.62), smoothstep(1.02 + 0.09 * noise(g * 0.35), 1.0, edge) * (1.0 - mountain) * 0.8);

  float faces = max(dot(normal, lamp()), 0.0);
  float direct = faces > 0.0 ? lit(p + normal * 0.05) : 0.0;
  vec3 sun = mix(vec3(1.42, 1.15, 0.92), vec3(0.36, 0.47, 0.78), night);
  vec3 around = mix(vec3(0.46, 0.51, 0.76), vec3(0.085, 0.11, 0.23), night);
  vec3 light = sun * faces * direct + around * (0.55 + 0.45 * normal.y);
  light += mix(vec3(0.0), vec3(0.05, 0.22, 0.17), night) * max(normal.y, 0.0); // from the aurora
  light += mix(vec3(0.12, 0.10, 0.05), vec3(0.0), night) * max(0.5 - normal.y * 0.5, 0.0);
  float rim = pow(1.0 - max(dot(normal, -ray), 0.0), 2.0) * (1.0 - mountain) * (1.0 - snow);
  light += mix(vec3(0.10, 0.12, 0.04), vec3(0.0), night) * rim;
  vec3 result = c * light;

  // flowers at the visitor's feet
  if (!isNear || away > 26.0 || edge < 1.06 || is > 0.5) return result;
  float best = 0.0;
  vec3 hue = vec3(1.0);
  for (int k = 0; k < 3; k++) {
    vec2 u = g * (2.6 + float(k) * 1.7) + float(k) * 17.0;
    ivec2 cell = ivec2(floor(u));
    float grows = step(1.02 - 0.62 * smoothstep(0.35, 0.8, noise(g * 0.55 + float(k) * 4.0)), hash(cell + k * 13 + 3));
    float d = length((fract(u) - 0.25 - 0.5 * hash2(cell + k * 7)) * vec2(1.0, 0.75));
    float covers = smoothstep(0.24, 0.12, d) * grows;
    if (covers <= best) continue;
    best = covers;
    float kind = hash(cell + 91);
    hue = kind < 0.34 ? vec3(0.98, 0.42, 0.60)
      : kind < 0.60 ? vec3(1.0, 0.80, 0.30)
      : kind < 0.82 ? vec3(1.0, 0.97, 0.94)
      : vec3(0.66, 0.52, 0.98);
  }
  return mix(result, hue * (sun * (0.30 + 0.5 * direct) + around * 0.9), best * smoothstep(26.0, 14.0, away));
}

/// The lake at a place, with what it reflects.
vec3 water(vec3 p, vec3 ray, float away, float jitter) {
  vec2 q = p.xz * vec2(1.1, 2.6);
  vec2 ripple = (vec2(noise(q * 1.4 + time * 0.2), noise(q * 1.4 + 9.0 - time * 0.17)) - 0.5) * 0.030;
  ripple += (vec2(noise(q * 0.35), noise(q * 0.35 + 4.0)) - 0.5) * 0.030;
  ripple *= mix(1.0, 0.45, smoothstep(8.0, 60.0, away));
  vec3 normal = normalize(vec3(ripple.x, 1.0, ripple.y));
  vec3 back = reflect(ray, normal);
  back.y = abs(back.y);
  float hit = march(p + vec3(0.0, 0.02, 0.0), back, 0.3, 260.0, 260, 7);
  vec3 image = hit > 0.0 ? air(paint(p + back * hit, back, hit + away, false), hit + away, back) : sky(back, jitter);
  float mirror = 0.10 + 0.90 * pow(1.0 - max(dot(normal, -ray), 0.0), 3.2);
  float deep = clamp(-land(p.xz, 4) * 0.55, 0.0, 1.0);
  vec3 day = mix(vec3(0.36, 0.66, 0.62), vec3(0.07, 0.30, 0.42), deep);
  vec3 body = mix(day, mix(vec3(0.04, 0.12, 0.18), vec3(0.012, 0.04, 0.10), deep), night);
  return air(mix(body, image * mix(0.96, 0.9, night), clamp(mirror, 0.0, 1.0)), away * 0.7, ray);
}

/// The picture at a spot. Without the sky, that is empty.
vec4 valley(vec2 at, bool hasSky, float jitter) {
  vec3 ray = look(at);
  float lake = ray.y < 0.0 ? -EYE.y / ray.y : -1.0;
  float away = march(EYE, ray, 0.6, 330.0, 640, 9);
  if (lake > 0.0 && (away < 0.0 || lake < away)) return vec4(water(EYE + ray * lake, ray, lake, jitter), 1.0);
  if (away > 0.0) return vec4(air(paint(EYE + ray * away, ray, away, true), away, ray), 1.0);
  return hasSky ? vec4(sky(ray, jitter), 1.0) : vec4(0.0);
}

/// From light to the colours of a screen.
vec3 develop(vec3 c) {
  c = clamp(c, 0.0, 4.0);
  c = mix(c, c * c * (3.0 - 2.0 * c), 0.18);
  c = c * (1.0 + c * 0.10) / (1.0 + c * 0.12);
  return pow(clamp(c, 0.0, 1.0), vec3(mix(0.92, 0.80, night)));
}
