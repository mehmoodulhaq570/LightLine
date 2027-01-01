// The hero in 3D: the logo's bolt falls onto the editor, knocks it apart into its panels, and they
// snap back together. Plain WebGL 2, no libraries. Frames are drawn only while something moves.
// Without WebGL or JavaScript the page keeps its picture of the editor.
// Units: the editor window is 1000 wide and its centre is 0,0,0. x right, y up, z to the viewer.

const stage = document.querySelector('.stage'), picture = stage.querySelector('img');
const replay = document.getElementById('replay');
const still = matchMedia('(prefers-reduced-motion: reduce)');
const W = 1000, H = 678, THICK = 9;
// The canvas is this much larger than the window, so nothing is cut off when it comes apart.
const WIDE = 1.5, TALL = 1.9;

// The editor's panels: left, top, width, height in the picture, then how far each one is thrown out.
const PANELS = [
  [0, 0, 1000, 35, 150],       // title bar
  [0, 35, 49, 643, 40],        // activity bar
  [49, 35, 285, 150, 195],     // commit box
  [49, 185, 285, 132, 95],     // staged and changed files
  [49, 317, 285, 361, 150],    // stash and history
  [334, 35, 666, 62, 75],      // tabs and breadcrumbs
  [334, 97, 666, 111, 165],    // struct Rectangle
  [334, 208, 666, 110, 90],    // fn area
  [334, 318, 666, 70, 200],    // fn is_square
  [334, 388, 666, 290, 120],   // fn grown
];
const STRIKE = [165, -20];     // where the bolt lands on the window
const HIT = .75, END = 3.4;    // seconds

// --- Small maths -------------------------------------------------------------------------------
const clamp = (v, a = 0, b = 1) => Math.min(b, Math.max(a, v));
const mix = (a, b, t) => a + (b - a) * t;
const part = (t, from, to) => clamp((t - from) / (to - from));
const smooth = t => t * t * (3 - 2 * t);
const out = t => 1 - (1 - t) ** 3;
const rad = d => d * Math.PI / 180;
// Column-major 4x4: turn by rx, ry, rz (degrees; z first), scale, then move.
function pose(rx, ry, rz, s, x, y, z) {
  const [a, b, c, d, e, f] = [rx, ry, rz].flatMap(v => [Math.cos(rad(v)), Math.sin(rad(v))]);
  return [
    s * c * e, s * (a * f + b * d * e), s * (b * f - a * d * e), 0,
    -s * c * f, s * (a * e - b * d * f), s * (b * e + a * d * f), 0,
    s * d, -s * b * c, s * a * c, 0, x, y, z, 1];
}
const times = (a, b) => b.map((_, i) => [0, 1, 2, 3].reduce((n, k) => n + a[k * 4 + i % 4] * b[(i >> 2) * 4 + k], 0));

// --- Shapes ------------------------------------------------------------------------------------
// A panel: corner (x, y), direction of the corner's curve (x, y), front or back, side or face.
function panelMesh() {
  const rim = [], v = [], N = 6;
  [[1, 1], [-1, 1], [-1, -1], [1, -1]].forEach(([x, y], q) => {
    for (let i = 0; i <= N; i++) { const a = (q + i / N) * Math.PI / 2; rim.push([x, y, Math.cos(a), Math.sin(a)]); }
  });
  rim.forEach((p, i) => {
    const n = rim[(i + 1) % rim.length];
    v.push(0, 0, 0, 0, 1, 0, ...p, 1, 0, ...n, 1, 0);
    v.push(...p, 1, 1, ...p, 0, 1, ...n, 1, 1, ...n, 1, 1, ...p, 0, 1, ...n, 0, 1);
  });
  return v;
}

// The logo's bolt, traced from icon.png, with rounded corners and a rounded edge.
const BOLT = [[133, 23], [101, 84], [143, 84], [58, 167], [91, 104], [47, 108], [75, 65]].map(([x, y]) => [x - 95.5, 95 - y]).reverse();
function boltMesh() {
  const R = 3.6, EDGE = 3.4, DEEP = 11, line = [], count = BOLT.length, v = [];
  const unit = (a, b) => { const x = b[0] - a[0], y = b[1] - a[1], l = Math.hypot(x, y); return [x / l, y / l]; };
  BOLT.forEach((p, i) => {
    const d0 = unit(BOLT[(i + count - 1) % count], p), d1 = unit(p, BOLT[(i + 1) % count]);
    const turn = Math.atan2(d0[0] * d1[1] - d0[1] * d1[0], d0[0] * d1[0] + d0[1] * d1[1]), side = Math.sign(turn);
    const back = R * Math.tan(Math.abs(turn) / 2), c = [p[0] - d0[0] * back - d0[1] * R * side, p[1] - d0[1] * back + d0[0] * R * side];
    const from = Math.atan2(-d0[0], d0[1]), steps = 10;
    for (let k = 0; k <= steps; k++) {
      const a = from + turn * k / steps, n = [Math.cos(a), Math.sin(a)];
      line.push([c[0] + n[0] * R * side, c[1] + n[1] * R * side, ...n]);
    }
  });
  // Rings from the front face round to the back one.
  const rings = [], K = 7;
  for (const s of [1, -1]) for (let k = 0; k <= K; k++) {
    const a = (s > 0 ? 1 - k / K : k / K) * Math.PI / 2, cut = EDGE * (1 - Math.cos(a)), z = s * (DEEP - EDGE + EDGE * Math.sin(a));
    rings.push(line.map(([x, y, nx, ny]) => [x - nx * cut, y - ny * cut, z, nx * Math.cos(a), ny * Math.cos(a), s * Math.sin(a)]));
  }
  for (let r = 0; r + 1 < rings.length; r++) for (let i = 0; i < line.length; i++) {
    const j = (i + 1) % line.length, a = rings[r][i], b = rings[r][j], c = rings[r + 1][i], d = rings[r + 1][j];
    v.push(...a, ...c, ...b, ...b, ...c, ...d);
  }
  // The flat faces, cut into triangles ear by ear.
  const cross = (a, b, c) => (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
  const left = line.map((_, i) => i), front = rings[0], rear = rings.at(-1);
  while (left.length > 2) {
    const at = left.findIndex((_, i) => {
      const t = [left.at(i - 1), left[i], left[(i + 1) % left.length]], [a, b, c] = t.map(k => front[k]);
      return cross(a, b, c) >= 0 && !left.some(k => !t.includes(k) && cross(a, b, front[k]) > 0 && cross(b, c, front[k]) > 0 && cross(c, a, front[k]) > 0);
    });
    if (at < 0) break;
    const [a, b, c] = [left.at(at - 1), left[at], left[(at + 1) % left.length]];
    v.push(...front[a], ...front[b], ...front[c], ...rear[a], ...rear[c], ...rear[b]);
    left.splice(at, 1);
  }
  return v;
}

// --- Shaders -----------------------------------------------------------------------------------
const HEAD = `#version 300 es
precision highp float;
uniform mat4 M; uniform vec3 eye; uniform vec2 view;
`;
const PROJECT = `
vec4 project(vec3 p) { float w = eye.z - p.z; return vec4(p.xy * eye.z / view, (w * 4100. - 800000.) / 3900., w); }
`;
const PANEL_VS = HEAD + PROJECT + `
uniform vec4 box, rest, round_; uniform float deep;
layout(location=0) in vec4 a; layout(location=1) in vec2 b;
out vec3 P, N, L; out vec2 uv, q; flat out float side;
void main() {
  float r = a.y > 0. ? (a.x > 0. ? round_.y : round_.x) : (a.x > 0. ? round_.z : round_.w);
  q = a.xy * (box.zw - r) + a.zw * r;
  L = vec3(box.xy + q, (b.x - 1.) * deep);
  uv = vec2(rest.x + q.x, rest.y - q.y);
  P = (M * vec4(L, 1)).xyz; N = mat3(M) * (b.y > 0. ? vec3(a.zw, 0) : vec3(0, 0, 1)); side = b.y;
  gl_Position = project(P);
}`;
const PANEL_FS = HEAD + `
uniform sampler2D shot; uniform vec4 box, round_; uniform mat4 toBolt; uniform vec3 lamp; uniform vec2 bolt[7];
uniform float apart, wave, flash, glow, plate;
in vec3 P, N, L; in vec2 uv, q; flat in float side; out vec4 color;
float boltEdge(vec2 p) {
  float d = dot(p - bolt[0], p - bolt[0]), s = 1.;
  for (int i = 0, j = 6; i < 7; j = i, i++) {
    vec2 e = bolt[j] - bolt[i], w = p - bolt[i], b = w - e * clamp(dot(w, e) / dot(e, e), 0., 1.);
    d = min(d, dot(b, b));
    bvec3 c = bvec3(p.y >= bolt[i].y, p.y < bolt[j].y, e.x * w.y > e.y * w.x);
    if (all(c) || all(not(c))) s = -s;
  }
  return s * sqrt(d);
}
void main() {
  vec3 tex = texture(shot, uv / vec2(1000, 678)).rgb, ink = vec3(.022, .045, .115);
  vec3 violet = vec3(.56, .42, 1.), cyan = vec3(.35, .8, 1.);
  vec3 V = normalize(eye - P), c;
  float far_ = distance(P, lamp);
  if (side > .5) {
    // The cut edge catches the bolt's light.
    float lit = max(dot(N, normalize(lamp - P)), 0.);
    c = ink * 1.6 + mix(violet, cyan, .5 + .5 * N.x) * (.16 + .75 * lit * glow / (1. + far_ * far_ / 90000.));
  } else {
    c = mix(tex, ink * .55, plate);
    // A shadow where the bolt is between this point and a light above the viewer's left shoulder.
    vec3 o = (toBolt * vec4(P, 1)).xyz, d = mat3(toBolt) * normalize(vec3(-.42, .5, 1));
    float t = -o.z / (abs(d.z) < .05 ? .05 : d.z), away = t * length(d) ;
    float soft = 5. + max(away, 0.) * .16;
    float shade = t > 0. ? 1. - smoothstep(-soft, soft, boltEdge(o.xy + d.xy * t)) : 0.;
    c *= 1. - .62 * shade * exp(-max(away, 0.) / 190.);
    c += violet * glow * (.17 + tex * .35) / (1. + pow(far_ / 105., 2.)) * (1. - shade * .6);
    // A line of light along each panel's rim once they come apart.
    vec2 k = abs(q) - box.zw; float r = 9.;
    float rim = length(max(k + r, 0.)) + min(max(k.x + r, k.y + r), 0.) - r;
    float w = fwidth(rim);
    c = mix(c, mix(violet, cyan, smoothstep(-.9, .9, q.x / box.z + q.y / box.w)) * .8, smoothstep(-2.2 - w, -1.4, rim) * apart);
    c += vec3(.5, .55, 1.) * .1 * pow(1. - abs(dot(N, V)), 2.) * apart;
  }
  // The window's own thin border.
  vec2 e = abs(uv - vec2(500, 339)) - vec2(488, 327);
  float border = length(max(e, 0.)) + min(max(e.x, e.y), 0.) - 12.;
  c = mix(c, vec3(.14, .24, .42), smoothstep(-1.6 - fwidth(border), -1., border) * (1. - apart) * (1. - side));
  // The strike runs outward through the code.
  float ring = distance(L.xy, vec2(${STRIKE})) - wave;
  float front = exp(-pow(ring / (ring > 0. ? 16. : 90.), 2.)) * flash;
  c += mix(violet, cyan, .5) * front * (.28 + 1.6 * max(tex.r, max(tex.g, tex.b)) * (1. - side));
  color = vec4(c, 1);
}`;
const BOLT_VS = HEAD + PROJECT + `
layout(location=0) in vec3 a; layout(location=1) in vec3 b; out vec3 P, N, L;
void main() { L = a; P = (M * vec4(a, 1)).xyz; N = mat3(M) * b; gl_Position = project(P); }`;
const BOLT_FS = HEAD + `
uniform float heat; in vec3 P, N, L; out vec4 color;
// A dark studio with two soft lights and a violet wall.
vec3 studio(vec3 d) {
  vec3 c = mix(vec3(.10, .05, .36), vec3(.34, .40, .95), smoothstep(-.7, .9, d.y));
  c += vec3(1., .97, 1.) * 1.5 * smoothstep(.34, .2, abs(d.y - .55)) * smoothstep(.75, .35, abs(d.x + .25)) * step(0., d.z);
  c += vec3(.25, .85, 1.) * 1.1 * smoothstep(.3, .1, abs(d.x - .78)) * smoothstep(.9, .3, abs(d.y));
  c += vec3(1., .3, .95) * .9 * smoothstep(.35, .1, abs(d.x + .85));
  return c;
}
void main() {
  vec3 n = normalize(N), v = normalize(eye - P);
  float facing = max(dot(n, v), 0.), fresnel = .06 + .94 * pow(1. - facing, 4.);
  // The logo's own colours: pink at the left, blue at the right, pale at both tips.
  float across = smoothstep(-40., 42., L.x + L.y * .12);
  vec3 body = mix(vec3(.86, .34, 1.), vec3(.42, .5, 1.), smoothstep(0., .5, across));
  body = mix(body, vec3(.16, .78, 1.), smoothstep(.5, 1., across));
  body = mix(body, vec3(.93, .93, 1.), .75 * smoothstep(34., 74., abs(L.y)));
  float key = max(dot(n, normalize(vec3(-.35, .6, .75))), 0.);
  vec3 c = body * (.34 + .72 * key);
  // Light carried through the glass from behind.
  c += body * .35 * studio(refract(-v, n, .7)) ;
  c += studio(reflect(-v, n)) * (fresnel + .13);
  c += vec3(.75, .8, 1.) * heat;
  color = vec4(1. - exp(-c * 1.45), 1);
  color.rgb = mix(c, color.rgb, .55);
}`;
// A flat square at the picture plane: the shadow under the window, and the bolt's trail.
const FLAT_VS = HEAD + PROJECT + `
uniform vec4 box; layout(location=0) in vec2 a; out vec2 q;
void main() { q = a * box.zw; gl_Position = project((M * vec4(box.xy + q, 0, 1)).xyz); }`;
const SHADOW_FS = HEAD + `
uniform vec2 size; uniform float strength, blur; in vec2 q; out vec4 color;
void main() {
  vec2 k = abs(q) - size + blur; float d = length(max(k, 0.)) + min(max(k.x, k.y), 0.) - blur;
  color = vec4(vec3(.05, .04, .1), 1) * strength * pow(1. - smoothstep(-blur, blur, d), 1.6);
}`;
const TRAIL_FS = HEAD + `
uniform vec4 box; uniform float strength; in vec2 q; out vec4 color;
void main() {
  float y = q.y / box.w * .5 + .5, x = abs(q.x) / box.z;
  float a = (exp(-x * x * 60.) + .35 * exp(-x * x * 9.)) * strength * (1. - y) * smoothstep(1., .9, x);
  color = vec4(mix(vec3(.45, .3, 1.), vec3(.85, .9, 1.), exp(-x * x * 120.)), 1) * min(a, 1.);
}`;

function start() {
  const canvas = document.createElement('canvas');
  const gl = canvas.getContext('webgl2', { antialias: true, alpha: true, premultipliedAlpha: true, powerPreference: 'low-power' });
  if (!gl) return;

  function program(vs, fs) {
    const p = gl.createProgram();
    for (const [type, text] of [[gl.VERTEX_SHADER, vs], [gl.FRAGMENT_SHADER, fs]]) {
      const s = gl.createShader(type);
      gl.shaderSource(s, text); gl.compileShader(s); gl.attachShader(p, s);
    }
    gl.linkProgram(p);
    if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw Error(gl.getProgramInfoLog(p) || 'shader');
    const at = {};
    for (let i = gl.getProgramParameter(p, gl.ACTIVE_UNIFORMS); i--;) { const n = gl.getActiveUniform(p, i).name; at[n.replace('[0]', '')] = gl.getUniformLocation(p, n); }
    return { p, at };
  }
  function mesh(data, ...sizes) {
    const vao = gl.createVertexArray(), step = sizes.reduce((a, b) => a + b);
    gl.bindVertexArray(vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(data), gl.STATIC_DRAW);
    let from = 0;
    sizes.forEach((n, i) => { gl.enableVertexAttribArray(i); gl.vertexAttribPointer(i, n, gl.FLOAT, false, step * 4, from * 4); from += n; });
    return { vao, count: data.length / step };
  }
  const panel = program(PANEL_VS, PANEL_FS), bolt = program(BOLT_VS, BOLT_FS);
  const shadow = program(FLAT_VS, SHADOW_FS), trail = program(FLAT_VS, TRAIL_FS);
  const panels = mesh(panelMesh(), 4, 2), boltShape = mesh(boltMesh(), 3, 3), flat = mesh([-1, -1, 1, -1, -1, 1, 1, 1], 2);

  gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, picture);
  gl.generateMipmap(gl.TEXTURE_2D);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  const sharp = gl.getExtension('EXT_texture_filter_anisotropic');
  if (sharp) gl.texParameterf(gl.TEXTURE_2D, sharp.TEXTURE_MAX_ANISOTROPY_EXT, 8);
  gl.enable(gl.DEPTH_TEST);
  gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);

  let time = still.matches ? END : 0, last = 0, queued = 0, eye = 2000, narrow = false, seen = false;
  const want = [0, 0], lean = [0, 0];

  function resize() {
    const w = stage.clientWidth, h = stage.clientHeight, dpr = Math.min(devicePixelRatio || 1, 2);
    canvas.width = Math.round(w * WIDE * dpr);
    canvas.height = Math.round(h * TALL * dpr);
    eye = 1300 * W / w; // the same 1300px as the picture's perspective() in the CSS
    narrow = innerWidth <= 1020;
    gl.viewport(0, 0, canvas.width, canvas.height);
    ask();
  }

  function draw() {
    const t = time, began = narrow ? [0, 0] : [-2, -5];
    const open = out(part(t, HIT, HIT + .75)), shut = part(t, HIT + .95, END - .75), thrown = open * (1 - smooth(shut));
    const settle = smooth(part(t, HIT + .9, END - .3));
    const size = narrow ? .92 : 1;
    const kick = Math.sin(part(t, HIT, HIT + .5) * Math.PI) * (1 - part(t, HIT, HIT + .5));
    const world = pose(
      mix(began[0], -3, settle) - thrown * 15 + kick * 5 - lean[1] * 4,
      mix(began[1], narrow ? -4 : -8, settle) - thrown * 20 + lean[0] * 6, thrown * 2.5,
      1 - thrown * .1, thrown * (narrow ? 0 : 14), -thrown * 18, -kick * 90);

    // The bolt: falls in turning, stands over the panels, then floats at the window's corner.
    const fall = part(t, .05, HIT) ** 1.7, rise = out(part(t, HIT, HIT + .8)), move = smooth(part(t, HIT + .85, END - .2));
    const spin = -400 * (1 - fall) + 38 * rise + 322 * smooth(part(t, HIT + .5, END)) + lean[0] * 16;
    const at = [
      mix(mix(420, STRIKE[0] + 58, fall), 398, move),
      mix(mix(900, STRIKE[1] + 130, fall) - rise * 70, -112, move),
      mix(mix(620, 62, fall) + rise * 250, 92, move)];
    const big = mix(mix(2.5, 2.1, fall), 2.35, move);
    const body = times(world, pose(-4 - lean[1] * 10 + 10 * (1 - fall), spin, mix(mix(24, -6, fall), 4, move), big, ...at));
    // Its inverse, to find the bolt's shadow on the panels.
    const s2 = body[0] ** 2 + body[1] ** 2 + body[2] ** 2, col = i => body.slice(i * 4, i * 4 + 3).map(v => v / s2), [X, Y, Z] = [0, 1, 2].map(col);
    const shift = a => -(a[0] * body[12] + a[1] * body[13] + a[2] * body[14]);
    const inverse = [X[0], Y[0], Z[0], 0, X[1], Y[1], Z[1], 0, X[2], Y[2], Z[2], 0, shift(X), shift(Y), shift(Z), 1];

    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    const use = ({ p, at }, m) => {
      gl.useProgram(p);
      gl.uniformMatrix4fv(at.M, false, m);
      gl.uniform3f(at.eye, 0, 0, eye);
      gl.uniform2f(at.view, W / 2 * WIDE, H / 2 * TALL);
      return at;
    };

    // The shadow under the window.
    gl.enable(gl.BLEND); gl.depthMask(false);
    gl.bindVertexArray(flat.vao);
    let u = use(shadow, times(world, pose(0, 0, 0, 1, 0, -44 - thrown * 40, -70 - thrown * 60)));
    gl.uniform4f(u.box, 0, 0, 720, 560); gl.uniform2f(u.size, 490, 325);
    gl.uniform1f(u.blur, 95 + thrown * 60); gl.uniform1f(u.strength, .5 - thrown * .18);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    gl.disable(gl.BLEND); gl.depthMask(true);

    // The panels, and a plate behind them that closes the seams once they're home.
    const since = t - HIT;
    u = use(panel, world);
    gl.bindVertexArray(panels.vao);
    gl.uniformMatrix4fv(u.toBolt, false, inverse);
    gl.uniform3f(u.lamp, body[12], body[13], body[14]);
    gl.uniform2fv(u.bolt, BOLT.flat());
    gl.uniform1f(u.wave, Math.max(since, 0) * 1500);
    gl.uniform1f(u.flash, since < 0 ? 0 : clamp(1 - since / .75) ** 1.5);
    gl.uniform1f(u.glow, .8 * part(t, .2, HIT) + 1.6 * clamp(1 - Math.abs(since) / .5) + thrown * .5);
    const slab = ([x, y, w, h], dx, dy, z, loose, plate) => {
      const mid = [x + w / 2, y + h / 2], r = 11 * loose, corner = (cx, cy) => (x + cx * w) % W === 0 && (y + cy * h) % H === 0 ? Math.max(12, r) : r;
      gl.uniform4f(u.box, mid[0] - W / 2 + dx, H / 2 - mid[1] + dy, w / 2, h / 2);
      gl.uniform4f(u.rest, ...mid, 0, 0);
      gl.uniform4f(u.round_, corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1));
      gl.uniform1f(u.deep, THICK); gl.uniform1f(u.apart, loose); gl.uniform1f(u.plate, plate);
      gl.uniformMatrix4fv(u.M, false, times(world, pose(0, 0, 0, 1, 0, 0, z)));
      gl.drawArrays(gl.TRIANGLES, 0, panels.count);
    };
    let loosest = 0;
    PANELS.forEach((p, i) => {
      const x = p[0] + p[2] / 2 - W / 2, y = H / 2 - p[1] - p[3] / 2, far = Math.hypot(x - STRIKE[0], y - STRIKE[1]);
      // Each starts as the strike reaches it, and they come home one after the other.
      const up = out(part(t, HIT + far / 3200, HIT + far / 3200 + .7)), down = part(t, HIT + .95 + i * .07, HIT + 1.65 + i * .07);
      const z = up * (1 - smooth(down)), loose = clamp(up * 3) * (1 - smooth(part(down, .55, 1)));
      loosest = Math.max(loosest, loose);
      slab(p, x * .055 * z, y * .09 * z, p[4] * z, loose, 0);
    });
    slab([0, 0, W, H], 0, 0, -1.5 - 50 * thrown, 0, smooth(loosest));

    u = use(bolt, body);
    gl.bindVertexArray(boltShape.vao);
    gl.uniform1f(u.heat, .4 * clamp(1 - Math.abs(since) / .35));
    gl.drawArrays(gl.TRIANGLES, 0, boltShape.count);

    const line = since < 0 ? .75 * part(t, .05, .3) : clamp(1 - since / .4) ** 2;
    if (line > 0 && t < END) {
      gl.enable(gl.BLEND); gl.depthMask(false);
      gl.bindVertexArray(flat.vao);
      const dx = 420 - STRIKE[0] - 58, dy = 900 - STRIKE[1] - 130;
      u = use(trail, times(world, pose(0, 0, -Math.atan2(dx, dy) * 180 / Math.PI, 1, ...at)));
      gl.uniform4f(u.box, 0, 460, 85, 460); gl.uniform1f(u.strength, line);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
      gl.disable(gl.BLEND); gl.depthMask(true);
    }
  }

  function frame(now) {
    queued = 0;
    const step = last ? Math.min((now - last) / 1000, .05) : 0;
    if (seen) time = Math.min(time + step, END);
    let moving = seen && time < END;
    for (const i of [0, 1]) {
      lean[i] += (want[i] - lean[i]) * (1 - Math.exp(-step * 7));
      if (Math.abs(want[i] - lean[i]) > .002) moving = true; else lean[i] = want[i];
    }
    draw();
    if (!stage.classList.contains('live')) stage.classList.add('live');
    replay.hidden = still.matches || time < END;
    last = moving ? now : 0;
    if (moving) ask();
  }
  function ask() { queued ||= requestAnimationFrame(frame); }

  canvas.setAttribute('aria-hidden', 'true');
  canvas.style.cssText = `width: ${WIDE * 100}%; height: ${TALL * 100}%; left: ${(1 - WIDE) * 50}%; top: ${(1 - TALL) * 50}%`;
  picture.after(canvas);
  canvas.addEventListener('webglcontextlost', () => { stage.classList.remove('live'); canvas.remove(); replay.hidden = true; cancelAnimationFrame(queued); queued = 1; });
  new ResizeObserver(resize).observe(stage);
  // On a phone the window starts below the fold, so wait until most of it shows.
  new IntersectionObserver((on, watch) => {
    if (on.at(-1).isIntersecting) { seen = true; watch.disconnect(); ask(); }
  }, { threshold: .6 }).observe(stage);
  const again = () => { if (time === END && !still.matches) { time = 0; ask(); } };
  replay.onclick = again;

  // The window leans after the mouse, and comes to rest when the mouse does.
  const hero = stage.closest('.hero');
  hero.addEventListener('pointermove', e => {
    if (e.pointerType !== 'mouse' || still.matches) return;
    const r = stage.getBoundingClientRect();
    want[0] = clamp((e.clientX - r.left - r.width / 2) / r.width, -1, 1);
    want[1] = clamp((e.clientY - r.top - r.height / 2) / r.height, -1, 1);
    ask();
  });
  hero.addEventListener('pointerleave', () => { want[0] = want[1] = 0; ask(); });
}

picture.decode().then(start).catch(() => stage.classList.remove('live'));
