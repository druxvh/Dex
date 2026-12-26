// The valley in dots, for the page. What comes before this is site/art/valley.glsl.
//
// Each pixel is one dot. The land and the clouds are pictures, and the rest is worked out here: the
// sky, the northern lights, the ripples on the lake, and how the dots get their colours.

out vec4 dot_;

/// Dots across and down.
uniform vec2 dots;
/// Heights of the picture in a dot, and the row of the horizon.
uniform float grain;
uniform float horizon;
/// The rows between which the picture ends.
uniform vec2 ends;
/// 0 to 1: how much of the picture is there, and how much of it is night.
uniform float shown;
uniform float dark;
/// Where the visitor switched between day and night, as a dot.
uniform vec2 origin;
/// The dot under the pointer, and how much light that has.
uniform vec3 hand;
/// The middle of the words and half of their size, in dots.
uniform vec4 words;
uniform float seconds;
uniform sampler2D landByDay;
uniform sampler2D landByNight;
uniform sampler2D clouds;

/// How many shades there are of red, green and blue.
const float SHADES = 8.0;

/// Spreads the numbers from 0 to 1 evenly over eight by eight dots.
float bayer(ivec2 p) {
  int a = p.x ^ p.y;
  int b = p.y;
  int order = ((a & 1) << 5) | ((b & 1) << 4) | ((a & 2) << 2) | ((b & 2) << 1) | ((a & 4) >> 1) | ((b & 4) >> 2);
  return (float(order) + 0.5) / 64.0;
}

/// Puts a picture over a colour. The colours of pictures are multiplied by how much they cover.
vec3 over(vec3 behind, vec4 front) {
  return behind * (1.0 - front.a) + front.rgb;
}

/// `calm` is 1 behind the words, where nothing should look like a letter.
vec3 picture(vec2 at, ivec2 cell, float calm) {
  // The chip cannot work this out by itself where the dots next to this one are not there yet.
  float detail = log2(grain * float(textureSize(landByDay, 0).y));
  vec3 ray = look(at);
  vec3 c = vec3(0.0);
  if (ray.y > 0.0) {
    if (night > 0.5) {
      c = nightSky(ray) + aurora(ray, hash(cell));
      // One dot each. Some of them flicker.
      float star = hash(cell + 900);
      float bright = smoothstep(0.9955, 1.0, star) * (0.7 + 0.3 * sin(seconds * (1.0 + 2.0 * hash(cell)) + star * 9000.0));
      c = moon(c + vec3(0.85, 0.92, 1.0) * bright * 1.3 * smoothstep(0.02, 0.2, ray.y) * (1.0 - calm), ray);
      c = develop(c);
    } else {
      c = develop(daySky(ray, 4));
      vec2 drift = at + vec2(0.035 * sin(seconds * 0.021), 0.0);
      c = over(c, textureLod(clouds, (drift - vec2(-0.9, -0.14)) / vec2(1.8, 0.64), detail));
    }
  }
  vec2 spot = at / vec2(1.6, 1.0) + 0.5;
  if (ray.y < 0.0) {
    vec3 lake = EYE - ray * (EYE.y / ray.y);
    float wet = smoothstep(1.0, 0.93, shore(lake.xz));
    vec2 wave = vec2(at.x * 24.0, at.y * 210.0) + vec2(seconds * 0.30, -seconds * 0.75);
    spot += (vec2(noise(wave), noise(wave + 7.0)) - 0.5) * vec2(0.013, 0.006) * wet;
  }
  return over(c, night > 0.5 ? textureLod(landByNight, spot, detail) : textureLod(landByDay, spot, detail));
}

void main() {
  ivec2 cell = ivec2(gl_FragCoord.x, dots.y - gl_FragCoord.y);
  vec2 here = vec2(cell) + 0.5;
  float order = bayer(cell);

  // It begins at the horizon and ends below the lake, one dot after the other.
  float born = shown * 1.7 - 0.7 * abs(here.y - horizon) / dots.y;
  if (born < order || smoothstep(ends.x, ends.y, here.y) > order) {
    dot_ = vec4(0.0);
    return;
  }

  // Night comes from where the visitor switched it on.
  float far = distance(here, origin) / length(dots);
  night = dark * 1.9 - far * 0.9 > order ? 1.0 : 0.0;
  time = seconds;
  vec2 at = vec2((here.x - dots.x * 0.5) * grain, HORIZON - (here.y - horizon) * grain);
  vec2 off = max(abs(here - words.xy) - words.zw, 0.0);
  float behind = exp(-dot(off, off) / 260.0);
  vec3 c = picture(at, cell, behind);

  // Under the pointer it is brighter, and there and behind the words the dots are finer.
  float close = hand.z * exp(-dot(here - hand.xy, here - hand.xy) / 1300.0);
  c *= 1.0 + close * mix(0.10, 0.85, night);
  float calm = max(0.62 * behind, 0.8 * close);
  vec3 coarse = floor(c * (SHADES - 1.0) + order) / (SHADES - 1.0);
  dot_ = vec4(clamp(mix(coarse, c, calm), 0.0, 1.0), 1.0);
}
