// @ts-nocheck
// Ported unchanged from the approved HUD canvas (~/Downloads/pitwall-hud-uygulama/core/kit.js) but
// where the app differs: NightGround's road drives the frames (attach, before, after), the app's
// theme and ground say night or dusk and still or not, the shell's fade and modal dim live here.
// Its inside is unchecked; its edge is typed (./types.ts). See KIT-READY for the contract.
// The HUD kit: P1's holo layer made general. One WebGL 2 context (the road's: NightGround's Scene)
// draws the road, then every holo element found in the DOM (`data-h`), each placed from its own CSS box,
// read again whenever the DOM, a scroll, a transition or the window says it may have moved. Words
// are never drawn here: they are the page's HTML at depth 0, where an element with no curve and no
// depth falls exactly on its CSS pixel whatever the eye does. Sheets bend behind the words only.
//
// Layers: every element belongs to its root (`data-hroot`: the sidebar, the page, the terminal
// panel, a window, a dialog, a menu, a tooltip); roots are drawn in their `z` order, each one's
// sheets first and its marks over them, so a window's flat pane covers what lies under it. The
// words of a lower root are masked out (CSS mask) where a higher root's pane stands, so they never
// show through a window.
//
// Kinds (data-h=…): sheet, pane, list, row, btn, seg, field, bar, dial, spark, dot, rule. See KIT.md.
import type { HudKit } from "./types";

export const KIT: HudKit = (() => {
  const Q = new URLSearchParams(location.search);
  // ?freeze: shots. The kit draws on, but its clock (pulses, flows, the road) stands but for
  // KIT.step, and what comes in shows whole at once: the same shot each time.
  const FREEZE = Q.has("freeze");
  let seq = 0; // under ?freeze each mark's phase is its place in line, never chance
  const RM = matchMedia("(prefers-reduced-motion: reduce)");
  const clamp = (x, a = 0, b = 1) => Math.max(a, Math.min(b, x));
  const smooth = (a, b, x) => { const t = clamp((x - a) / (b - a)); return t * t * (3 - 2 * t); };
  const out3 = (t) => 1 - (1 - clamp(t)) ** 3;
  const inOut = (t) => { t = clamp(t); return t < 0.5 ? 4 * t * t * t : 1 - (-2 * t + 2) ** 3 / 2; };
  const mix = (a, b, t) => a + (b - a) * t;
  const hex = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16) / 255);
  const now = () => performance.now() / 1000;

  /* ---------- colours: state only ---------- */

  const NIGHT_T = { claude: hex("#f0883e"), codex: hex("#c7ccd3"), antigravity: hex("#5b9dff"), run: hex("#73c991"), bad: hex("#f1564c"), warn: hex("#e2b340"), lap: hex("#9db4d6"), idle: hex("#6a717c"), off: hex("#3f4550"), white: hex("#e6e8eb"), ink: [0.74, 0.81, 0.94], lock: [0.86, 0.92, 1], red: [0.945, 0.36, 0.34] };
  const DUSK_T = { claude: hex("#ea580c"), codex: hex("#59606b"), antigravity: hex("#1f6fe5"), run: hex("#16a34a"), bad: hex("#d13b3b"), warn: hex("#c98a00"), lap: hex("#4f6d96"), idle: hex("#8a919b"), off: hex("#b9bec6"), white: hex("#3d434c"), ink: [0.17, 0.2, 0.25], lock: [0.12, 0.15, 0.2], red: hex("#d13b3b") };
  let T = NIGHT_T;
  const tone = (n) => T[n] || T.ink;

  /* ---------- state ---------- */

  const html = document.documentElement;
  // Lite: the look is Performans (data-look, lib/theme): every sheet and pane a flat plate (no grid,
  // scan, sheen or glow, no road blurred under it), and still. Its menus, tooltips and dialogs still
  // fade in (fadesOn), their rims drawn whole.
  const liteNow = () => html.dataset.look === "performance";
  let lite = liteNow();
  // Still: the system asks for less motion, the ground is Donmuş (data-ground="frozen") or the look
  // is Performans.
  const stillNow = () => RM.matches || Q.has("reduce") || html.dataset.ground === "frozen" || lite;
  let still = stillNow();
  /** Whether a menu, a tooltip or a window of the kit's fades in and out: unless still, and under
   * Performans unless the system asks for less motion. */
  const fadesOn = () => !still || (lite && !RM.matches && !Q.has("reduce"));
  // The light theme is the canvas's dusk.
  let day = html.dataset.theme === "light";
  let gl = null, holo = null, lost = true;
  const subs = { theme: [], still: [] };
  const S = new Map(); // element → item
  const painters = new WeakMap(); // element → a page's own painter (KIT.paint)
  let items = [], roots = [], allRoots = [];
  let needScan = true, needMeasure = true, measureUntil = 0, dirty = 3, time = 0;
  // attrGen: bumped by every attribute the page changes (and a box's checked state), so what an
  // element's attributes say (selected, ticked, off) is read again only then, never each frame.
  // scanGen: bumped by each scan, for what is kept per scan (a box the kit draws into).
  let attrGen = 0, scanGen = 0;
  // The boxes that scrolled since the last frame: only what lies in them is read again.
  const scrolled = new Set();
  // The sheets a fold turned in the last frame: what lies on them is read again (see placeTurned).
  const turned = new Set();
  // Every box the kit's elements scroll with (each scan's), and where it stood when last read.
  let boxes = new Map();
  /** A box scrolled by a script this frame says so only in the next frame's scroll event: each
   * frame, the boxes are looked at (where they stand: no layout). */
  function boxesMoved() {
    for (const [b, at] of boxes) {
      if (at[2] && b.checkVisibility && !b.checkVisibility({ contentVisibilityAuto: true })) continue;
      const x = b.scrollLeft, y = b.scrollTop;
      if (x !== at[0] || y !== at[1]) { at[0] = x; at[1] = y; scrolled.add(b); touched.add(b); }
    }
  }
  const hover = new Set(), focus = new Set();
  const comets = [];
  const pointer = { x: 0, y: 0, ex: 0, ey: 0, cx: null, cy: null };
  let W = innerWidth, H = innerHeight;

  /* ---------- the shaders ---------- */

  const NOCLIP = [-1e5, -1e5, 1e5, 1e5];
  /** A clip box (or none) with its top brought down to `top` (data-hfrom). */
  const cutTop = (c, top) => (c ? [c[0], Math.max(c[1], top), c[2], c[3]] : [NOCLIP[0], top, NOCLIP[2], NOCLIP[3]]);
  const OPAQUE = 100; // added to a mark's type: drawn opaque (a layer's screens, MARK_FS)
  // A plate's four cuts, each 0..31 px, packed into its one cut number past CUTS (MARK_FS `cut`).
  const CUTS = 1000;
  /** A plate's cut from data-cut: one number as before (its kind's `fallback` without one), or four
   * (tl tr br bl, as a sheet's), packed, so a plate set in its sheet's corner takes that corner's cut
   * and never stands out past it. */
  const plateCut = (el, fallback) => {
    const v = el.dataset.cut ? el.dataset.cut.trim().split(/\s+/) : [];
    if (v.length < 4) return v.length ? +v[0] || 0 : fallback;
    const [tl, tr, br, bl] = v.map((n) => clamp(Math.round(+n || 0), 0, 31));
    return CUTS + tl + tr * 32 + br * 1024 + bl * 32768;
  };
  const NS = 64; // sheets a frame (their boxes and bends: two vec4 arrays of 64 in the Frame block)
  // What every program of the kit reads alike in a frame, sent once a frame (Holo.send) and bound at
  // point 0: one call instead of the same uniforms set again at every program switch, per layer. Its
  // layout (std140) is the one FRAME_AT spells out, checked as the programs are made.
  const FRAME = `layout(std140) uniform Frame {
  highp vec2 uView, uC, uEye, uPar;
  highp vec3 uInk; highp float uTime;
  highp vec3 uRed; highp float uStill;
  highp vec2 uRes, uSoftPx;
  highp float uDpr, uFast, uLite, uFrame1;
  highp vec4 uSheet[${NS}];
  highp vec4 uBend[${NS}]; // side (-1: the outer edge is the left one, 0: flat), turn (radians), depth
};`;
  const FRAME_AT = { uView: 0, uC: 2, uEye: 4, uPar: 6, uInk: 8, uTime: 11, uRed: 12, uStill: 15, uRes: 16, uSoftPx: 18, uDpr: 20, uFast: 21, uLite: 22, "uSheet[0]": 24, "uBend[0]": 24 + NS * 4 };
  const FRAME_N = 24 + NS * 8; // floats
  // Each sheet's own numbers, SHEET_N vec4s at its slot (Holo.send), bound at point 1: a layer's
  // sheets are one instanced draw, each instance reading its own here.
  const SHEET_N = 10;
  const SHEETS = `layout(std140) uniform Sheets { highp vec4 uP[${NS * SHEET_N}]; };`;
  // Each block's binding point and size in bytes (points 0 to 3 are the kit's; the road's would be 4 on).
  const BLOCKS = { Frame: [0, FRAME_N * 4], Sheets: [1, NS * SHEET_N * 16] };
  const PLACE = `
const float D = 1500.;
vec4 place(vec2 p, float z, float ck, int s){
  vec4 r = uSheet[s]; vec4 bd = uBend[s];
  float u = bd.x == 0. ? 0. : max(0., bd.x < 0. ? (r.x + r.z - p.x) / max(r.z, 1.) : (p.x - r.x) / max(r.z, 1.));
  float w = (p.y - uC.y) / (uView.y * .5);
  float z0 = ck * bd.z * u * u;
  vec3 q = vec3(uC.x + (p.x - uC.x) * (D - z0 - z) / D, uC.y + (p.y - uC.y) * (D - z) / D, z0 * (1. + .55 * w * w) + z);
  vec2 eye = uC + uEye * (bd.x == 0. ? .35 : 1.);
  float w1 = (D - q.z) / D;
  vec2 at = eye + (q.xy - eye) / w1;
  float an = bd.y;
  if (an != 0.) {
    vec2 m = r.xy + r.zw * .5;
    float sd = bd.x == 0. ? 1. : bd.x;
    float k = 1500. / (1500. - (at.x - m.x) * sin(an) * sd);
    at = m + vec2((at.x - m.x) * cos(an), at.y - m.y) * k;
    w1 /= k;
  }
  return vec4(vec2(at.x / uView.x * 2. - 1., 1. - at.y / uView.y * 2.) * w1, 0., w1);
}`;

  const QUAD_VS = `#version 300 es
in vec2 aP; uniform vec4 uBox; out vec2 vUv;
void main(){ vUv = uBox.xy + aP * uBox.zw; gl_Position = vec4(vUv * 2. - 1., 0., 1.); }`;
  const DOWN_FS = `#version 300 es
precision mediump float;
in vec2 vUv; out vec4 o; uniform sampler2D uT; uniform vec2 uPx; uniform float uStep;
void main(){
  vec2 s = uPx * uStep;
  vec3 c = texture(uT, vUv + vec2(-s.x, -s.y)).rgb + texture(uT, vUv + vec2(s.x, -s.y)).rgb + texture(uT, vUv + vec2(-s.x, s.y)).rgb + texture(uT, vUv + s).rgb;
  if (uStep > 1.2) { vec2 t = s * 2.1; c = c * .6 + .4 * (texture(uT, vUv + vec2(t.x, 0.)).rgb + texture(uT, vUv - vec2(t.x, 0.)).rgb + texture(uT, vUv + vec2(0., t.y)).rgb + texture(uT, vUv - vec2(0., t.y)).rgb); }
  o = vec4(c * .25, 1.);
}`;
  // A plain colour over the whole window: the road dimmed behind a page, a dialog's scrim.
  const FILL_FS = `#version 300 es
precision mediump float;
in vec2 vUv; out vec4 o; uniform vec4 uCol;
void main(){ o = vec4(uCol.rgb * uCol.a, uCol.a); }`;

  // The plate's numbers are its sheet's, read from its slot (sheetOf) as its fragment begins.
  const PLATE = `vec2 uHalf; vec4 uCh, uExt; float uRise;
// The plate: its sides straight and upright, its bottom level; its top rises by |uRise| toward the
// outer side (+: the right one, -: the left); an edge without a line is pushed out of sight (uExt:
// top, right, bottom, left); uCh cuts its corners (tl, tr, br, bl).
float topAt(float x){ return uRise == 0. ? -uHalf.y : -uHalf.y - abs(uRise) * clamp(uRise > 0. ? (x + uHalf.x) / (2. * uHalf.x) : (uHalf.x - x) / (2. * uHalf.x), 0., 1.); }
float plate(vec2 p){
  float l = -uHalf.x - uExt.w, r = uHalf.x + uExt.y, b = uHalf.y + uExt.z;
  float k = uRise / (2. * uHalf.x);
  float t = topAt(p.x) - uExt.x;
  float qx = max(l - p.x, p.x - r);
  float qy = max((t - p.y) * inversesqrt(1. + k * k), p.y - b);
  float d = length(max(vec2(qx, qy), 0.)) + min(max(qx, qy), 0.);
  bool left = p.x < (l + r) * .5, up = p.y < (t + b) * .5;
  float c = left ? (up ? uCh.x : uCh.w) : (up ? uCh.y : uCh.z);
  if (c > 0.) {
    float cx = left ? l : r, cy = up ? topAt(cx) - uExt.x : b;
    d = max(d, ((left ? cx - p.x : p.x - cx) + (up ? cy - p.y : p.y - cy) + c) * .70711);
  }
  return d;
}`;
  const SHEET_OF = `${SHEETS}
${PLATE}
void sheetOf(int s){ int b = s * ${SHEET_N}; vec4 h = uP[b]; uHalf = h.xy; uRise = h.z; uCh = uP[b + 1]; uExt = uP[b + 2]; }`;
  // A sheet's inside, a little in from its edge, for the depth buffer alone (Holo.occlude).
  const OCC_FS = `#version 300 es
precision highp float;
in vec2 vL; flat in int vS; out vec4 o;
uniform float uM;
${SHEET_OF}
void main(){ sheetOf(vS); if (plate(vL) > -uM) discard; o = vec4(0.); }`;
  // The road's quarter copy where the road wasn't drawn (under an opaque sheet), for what a dusk
  // sheet lets through.
  const BLIT_FS = `#version 300 es
precision mediump float;
in vec2 vUv; out vec4 o; uniform sampler2D uT; uniform vec2 uRes;
void main(){ o = vec4(texture(uT, gl_FragCoord.xy / uRes).rgb, 1.); }`;

  // One instance a sheet: its slot (aS) says where its box and its numbers are. uRiseOn: the grid
  // reaches up over the rising top (the sheet), or not (its depth, Holo.occlude, never did).
  const SHEET_VS = `#version 300 es
in vec2 aP; in float aS; uniform float uPad, uRiseOn; out vec2 vL, vG; flat out int vS;
${FRAME}
${SHEETS}
${PLACE}
void main(){
  int s = int(aS + .5);
  vS = s;
  vec4 r = uSheet[s];
  vec2 size = r.zw + 2. * uPad;
  vec2 p = r.xy - uPad + aP * size;
  p.y -= uRiseOn * abs(uP[s * ${SHEET_N}].z) * (1. - aP.y);
  vL = p - (r.xy + r.zw * .5);
  vG = p;
  gl_Position = place(p, 0., 1., s);
}`;
  const SHEET_FS = `#version 300 es
precision highp float;
in vec2 vL, vG; flat in int vS; out vec4 o;
uniform sampler2D uRoad, uSoft;
${FRAME}
${SHEET_OF}
float h21(vec2 p){ p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }
float hair(float x, float w, float fw){ return 1. - smoothstep(w, w + fw, abs(x)); }
void main(){
  // The sheet's own numbers (Holo.send's order), under the names they had as uniforms.
  sheetOf(vS);
  int b = vS * ${SHEET_N};
  float uSide = uP[b].w;
  vec4 uClip = uP[b + 3]; // the scroller's box (left, top, right, bottom), its top and foot soft
  vec4 uGrid = uP[b + 4], uWarm = uP[b + 5];
  vec3 uWarmC = uP[b + 6].rgb; float uRim = uP[b + 6].w;
  vec4 uScan = vec4(uP[b + 7].xyz, 0.); float uFill = uP[b + 7].w;
  vec2 uSpot = uP[b + 8].xy; float uA = uP[b + 8].z, uFlat = uP[b + 8].w;
  float uLift = uP[b + 9].x, uEdgeOn = uP[b + 9].y, uFrameOnly = uP[b + 9].z;
  vec2 p = vL;
  float px = 1. / uDpr;
  float d = plate(p);
  if (d > 21.) discard;
  float ck = smoothstep(uClip.y, uClip.y + 10., vG.y) * smoothstep(uClip.w, uClip.w - 12., vG.y) * step(uClip.x, vG.x) * step(vG.x, uClip.z);
  if (ck <= 0.) discard;
  // An edge without a line ends the sheet sharp, where the next surface or the window's edge is.
  if ((uExt.x > 0. && p.y < -uHalf.y) || (uExt.y > 0. && p.x > uHalf.x) || (uExt.z > 0. && p.y > uHalf.y) || (uExt.w > 0. && p.x < -uHalf.x)) discard;
  float inside = 1. - smoothstep(-px * .5, px * .5, d);
  // A frame (data-hframe): a line and no plate. Its glass is only what its cuts take off its box, the
  // corner a cut leaves between the sheets beside it (Windows' title band and the sidebar, WindowApp).
  if (uFrameOnly > .5) { vec2 bq = uHalf - abs(p); inside = step(0., min(bq.x, bq.y)) * (1. - inside); }
  float sd = uSide == 0. ? 1. : uSide;
  float X = sd < 0. ? p.x + uHalf.x : uHalf.x - p.x;
  float W = uHalf.x * 2.;
  float u = uSide == 0. ? .25 : clamp(1. - X / W, 0., 1.);
  float dTop = uHalf.y - abs(p.y), dIn = W - X;
  float m = min(min(X, dTop), dIn);
  float s = m == X ? abs(p.y) : m == dTop ? uHalf.y + X : uHalf.y * 2. + W - abs(p.y);
  float S = uHalf.y * 2. + W;
  float headS = uRim * (S + 40.);
  float drawn = 1. - smoothstep(headS - 6., headS, s);
  // What is zero is skipped (uFast): the entrance's spark and frontier at rest, the bevel's normal
  // deep inside, a grid a pane has none of, a read and a glow that aren't there, the rim far in.
  float slow = 1. - step(.5, uFast);
  float spark = 0.;
  if (slow > .5 || (uRim < .995 && uRim > .001)) spark = exp(-abs(s - headS + 8.) / 16.) * step(uRim, .995) * step(.001, uRim);
  // A negative fill (a popup's): the glass is whole, and only the frontier's light sweeps across it.
  float sweepK = abs(uFill), fillK = uFill < 0. ? 1. : uFill;
  float front = sweepK * (W + 70.);
  float fill = (uFill < 0. ? 1. : 1. - smoothstep(front - 46., front, X)) * inside;
  float frontier = 0.;
  if (slow > .5 || (sweepK < .995 && sweepK > .001)) frontier = exp(-abs(X - front + 30.) / 9.) * inside * step(sweepK, .995) * step(.001, sweepK);

  vec2 n = vec2(0.);
  if (slow > .5 || d > -13.) { vec2 e = vec2(1., 0.); n = vec2(plate(p + e.xy) - plate(p - e.xy), plate(p + e.yx) - plate(p - e.yx)) * .5; }
  float bevel = smoothstep(13., 0., -d) * (1. - uFrameOnly);
  vec2 bend = n * bevel * bevel * 10. + vec2(uSide * u * u * 7., 0.) - uPar * 1.5;
  vec2 uv = (gl_FragCoord.xy + vec2(-bend.x, bend.y) * uDpr) / uRes;
  vec2 t = uSoftPx * .7;
  vec3 soft = (texture(uSoft, uv + t).rgb + texture(uSoft, uv - t).rgb) * .5;
  vec3 sharp = texture(uRoad, uv).rgb;

  // A frame's glass is plain, as the sheets beside it are at their edge: no flat plate's ground, no glow.
  float gFlat = uFlat * (1. - uFrameOnly);
  float own = uFrameOnly > .5 ? .006 * fill : (.006 + .075 * u * u * u * u * (1. - uFlat) + .018 * exp(d / 16.) * (.35 + u)) * fill;
  float fw = fwidth(p.y);
  float scanL = (.5 + .5 * cos(p.y * 2.0944)) * .0075 * (1. - smoothstep(.5, 1.2, fw)) * fill * (1. - .6 * uFlat);
  float by = uScan.z - p.y;
  float bandL = (exp(-by * by / 1800.) * .010 + step(0., by) * exp(-by / 70.) * .004) * fill;
  float gridL = 0.;
  if (slow > .5 || uGrid.z >= 1.) {
    vec2 g = p + uPar * 5.2 - uGrid.xy;
    vec2 gq = abs(fract(g / uGrid.zw + .5) - .5) * uGrid.zw;
    float lineX = hair(gq.x, .12, px), lineY = hair(gq.y, .12, px);
    float cross_ = max(lineX * step(gq.y, 3.5), lineY * step(gq.x, 3.5));
    float gridIn = smoothstep(2., 16., -d);
    gridL = (max(lineX, lineY) * .020 + cross_ * .085) * gridIn * fill * (.45 + .55 * u) * step(1., uGrid.z) * (1. - .55 * uFlat);
  }
  float sh = dot(p, vec2(.5, -.866)) - uPar.x * 70. * sd + uPar.y * 40. + uHalf.y * .35;
  float sheen = exp(-sh * sh / (5200. + uHalf.x * uHalf.y * .4)) * .013 * fill;
  float readL = 0.;
  if (slow > .5 || uScan.y > 0.) { float sy = p.y - uScan.x; readL = (exp(-abs(sy) / 1.1) * .34 + step(sy, 0.) * exp(sy / 34.) * .06) * uScan.y * fill; }
  float ad = abs(d + .5);
  // Thirty pixels in, the rim's light is under 1e-5: only the frontier is left of it.
  float core = 0., rimL = frontier * .10, warmK = 0.;
  if (slow > .5 || d > -30. || uWarm.z > 0.) {
    // A corner's light only where both of its edges have a line; a sheet with an edge pushed out
    // (the sidebar's, the docked panel's) keeps its one line at one brightness end to end: no
    // corner light at its ends. The pointer's spot lights it as it lights every other edge.
    float lined = (p.x < 0. ? step(uExt.w, .5) : step(uExt.y, .5)) * (p.y < 0. ? step(uExt.x, .5) : step(uExt.z, .5));
    vec2 cq = uHalf - abs(p);
    // A frame's line keeps one brightness round its cut corner: no corner light.
    float corner = lined * exp(-max(cq.x + cq.y - 16., 0.) / 8.) * (1. - uFrameOnly);
    float cw = .10 + .30 * corner;
    core = 1. - smoothstep(cw, cw + px * 1.3, ad);
    float spec = exp(-dot(p - uSpot, p - uSpot) / 30000.);
    // A frame's line is drawn as the sidebar's own line is at its edge (u 0, not flat), so the two
    // meet as one; the pointer's spot lights it as it lights every other edge.
    float ur = u * (1. - uFrameOnly);
    float rimA = .13 + .40 * ur * ur * ur + .46 * corner + .34 * spec + .10 * gFlat;
    float rim = core * rimA + exp(-ad / 3.2) * .05 * (rimA + .3) + exp(-max(d, 0.) / 10.) * .016 * step(0., d) * (1. - uFrameOnly);
    rim += hair(d + 4. - uPar.x * sd * 1.1, .1, px) * .05 * (.3 + ur);
    rimL = rim * drawn + spark * exp(-ad / 2.2) * 1.5 + frontier * .10;
    if (slow > .5 || uWarm.z > 0.) {
      vec2 wq = p - uWarm.xy;
      float near = exp(-dot(wq, wq) / (uWarm.w * uWarm.w)) * uWarm.z;
      warmK = near * (core * .85 + exp(-ad / 7.) * .22 + .030 * fill) * drawn;
    }
  }
  float edgeL = uEdgeOn * (.05 + .25 * core) * inside;
  // Performans (uLite): a flat plate under its rim; no grid, scan, sheen, read, band or glow.
  if (uLite > .5) { gridL = 0.; scanL = 0.; sheen = 0.; readL = 0.; bandL = 0.; warmK = 0.; own *= .5; }
  float shade = (1. - inside) * exp(-max(d, 0.) / 12.) * (.34 + .3 * uFlat) * smoothstep(0., 1., fillK) * (1. - uFrameOnly);
  float dither = (h21(gl_FragCoord.xy) - .5) / 255. * fill;
#ifdef DAY
  vec3 frost = mix(soft, vec3(.955, .962, .972), mix(.74, .9, gFlat) + uLift * .05);
  frost = mix(frost, sharp * .85 + .12, .16 * bevel * bevel * (1. - gFlat));
  // Performans: no road blurred under it (Holo.under isn't drawn), a plate of one tone.
  if (uLite > .5) frost = vec3(.93, .937, .947) + uLift * .01;
  float lines = clamp(gridL * 1.6 + scanL * 1.4 + rimL * .9 + edgeL + readL * .5, 0., 1.);
  float lift = clamp((own * 2.4 + sheen * 5. + bandL * 3. + readL + hair(d + 1.6, .2, px) * .55) * fill, 0., .7);
  vec3 col = frost * fill;
  float alpha = fill * mix(.93, .975, gFlat);
  col = col * (1. - lines) + uInk * lines;
  alpha = lines + alpha * (1. - lines);
  col = mix(col, vec3(alpha), lift);
  col = mix(col, uWarmC * alpha, clamp(warmK, 0., 1.));
  alpha += shade * .13 * (1. - alpha);
  o = vec4((col + dither) * uA, alpha * uA) * ck;
#else
  vec3 back = mix(soft, sharp, .05 + .65 * bevel * bevel) * mix(.50, .95, bevel * bevel);
  back = back * .92 + vec3(.0075, .0095, .0135);
  // A flat pane (a window, a dialog, a menu) has a stronger ground, so its words read.
  back = mix(back, back * .42 + vec3(.022, .026, .034), gFlat) + vec3(.004, .005, .007) * uLift;
  // Performans: no road blurred under it (Holo.under isn't drawn), a plate of one tone.
  if (uLite > .5) back = mix(vec3(.026, .031, .040), vec3(.022, .026, .034), gFlat) + vec3(.004, .005, .007) * uLift;
  vec3 c = uInk * (own + scanL + bandL + gridL + sheen + readL + rimL + edgeL);
  c += uWarmC * warmK;
  c += dither;
  float fa = mix(fill, fill * .965, gFlat);
  o = vec4((back * fill + c) * uA, (fa + shade) * uA) * ck;
#endif
}`;

  const MARK_VS = `#version 300 es
in vec2 aQ; in vec4 i0, i1, i2, i3, i4, i5;
out vec2 vP; out vec2 vW; flat out vec2 vH; flat out vec2 vQ; flat out vec4 v1, v2, v4, v5;
${FRAME}
${PLACE}
void main(){
  float pad = i3.w;
  // One pixel wider than the quad: its edge is smoothed in the fragment (no MSAA).
  vQ = i0.zw + pad;
  vP = aQ * (vQ + 1.); vH = i0.zw; v1 = i1; v2 = i2; v4 = i4; v5 = i5;
  int s = int(i3.z + .5);
  vec2 p = i0.xy + vP; vW = p;
  gl_Position = place(p, i3.x, i3.y, s);
}`;
  const MARK_FS = `#version 300 es
precision highp float;
in vec2 vP; in vec2 vW; flat in vec2 vH; flat in vec2 vQ; flat in vec4 v1, v2, v4, v5; out vec4 o;
${FRAME}
float box(vec2 p, vec2 b){ vec2 q = abs(p) - b; return length(max(q, 0.)) + min(max(q.x, q.y), 0.); }
// c > 0: its top-left and bottom-right corners cut (a control's, a card's, a screen's plate);
// c < 0: the top-left alone; 0: square; from ${CUTS} on, each corner its own (plateCut's four).
float cut(vec2 p, vec2 b, float c){
  float d = box(p, b);
  if (c >= ${CUTS}.) {
    float k = c - ${CUTS}.;
    float e = p.y < 0. ? (p.x < 0. ? mod(k, 32.) : mod(floor(k / 32.), 32.)) : (p.x > 0. ? mod(floor(k / 1024.), 32.) : floor(k / 32768.));
    return e > 0. ? max(d, (abs(p.x) + abs(p.y) - (b.x + b.y - e)) * .70711) : d;
  }
  bool on = c > 0. ? p.x * p.y > 0. : c < 0. && p.x < 0. && p.y < 0.;
  return on ? max(d, (abs(p.x) + abs(p.y) - (b.x + b.y - abs(c))) * .70711) : d;
}
float h11(float x){ return fract(sin(x * 127.1) * 43758.5453); }
void main(){
  float px = 1. / uDpr;
  vec2 p = vP, b = vH;
  int type = int(v1.x + .5);
  // A screen, drawn before its layer's marks, comes as its type + ${OPAQUE}: opaque.
  bool opaque = type >= ${OPAQUE};
  if (opaque) type -= ${OPAQUE};
  float a = 0.; vec3 c = v2.rgb;
  // The quad's own edge, smoothed over a pixel as MSAA's coverage would (the quad is drawn a pixel wider).
  vec2 fq = max(fwidth(vP), vec2(1e-4));
  vec2 eq = (vQ - abs(vP)) / fq;
  float cover = clamp(min(eq.x, eq.y) + .5, 0., 1.);
  float clip = smoothstep(v5.y, v5.y + 10., vW.y) * smoothstep(v5.w, v5.w - 12., vW.y) * step(v5.x, vW.x) * step(vW.x, v5.z) * cover;
  if (clip <= 0.) discard;
  if (type == 0) {
    float d = box(p, b);
    float x01 = (p.x + b.x) / (2. * b.x);
    a = (1. - smoothstep(-px * .5, px * .5, d)) + v1.w * exp(-max(d, 0.) / 3.) * .3;
    a *= mix(1., 1. - smoothstep(0., 1., x01), v1.y) * mix(1., smoothstep(0., .25, x01) * smoothstep(1., .75, x01), v1.z);
  } else if (type == 1) {
    float t = uTime + v4.x * 7.;
    float brk = v1.w;
    if (brk > .01 && uStill < .5) {
      float cyc = fract(uTime / 8.5 + v4.x);
      float on = step(cyc, .022) * brk * step(uStill, .001);
      p.x += (h11(floor(p.y / 3.) + floor(uTime * 22.)) - .5) * 6. * on;
    }
    float below = step(-1.5 + p.x * .6, p.y);
    p.x -= brk * mix(-1.1, 1.3, below);
    p.y -= brk * mix(-.6, .9, below);
    float d = box(p, b - 1.2) - 1.2;
    // A turn that ended (v4.z): a step shorter, a short cap above and below it, still.
    if (v4.z > .5) d = min(box(p, b - vec2(1.2, 2.2)) - 1.2, box(vec2(p.x, abs(p.y) - b.y - 2.), vec2(b.x, 1.) - .5) - .5);
    float gap = brk * (1. - smoothstep(.9, 1.6, abs(vP.y + 1.5 - vP.x * .6)));
    // At work (v1.y): one soft light climbs the whole bar, measured by the bar's own height, in
    // 3.3 s (a lap's in 6.25 s); under it the bar never dims below .42, and it keeps its agent's
    // colour (the user's word, 2026-12-03: a light every 2 s, dark gaps and a white middle were too
    // much). Drawn still, the bar is lit evenly.
    float up = clamp((b.y - p.y) / (2. * b.y), 0., 1.);
    float q = fract(up - t * mix(.30, .16, v4.y));
    float packet = mix(exp(-pow((q - .5) * 4.2, 2.)), .5, uStill);
    // Waiting on you (v1.z): the bar fades out and back in, two seconds a round (the row's wave
    // leaves it as it lights, the kit's "row").
    float br = mix(.65 + .35 * cos(t * 3.14159265), .9, uStill);
    float lit = mix(1., .42 + .78 * packet, v1.y) * mix(1., br, v1.z);
    a = (1. - smoothstep(-px * .6, px * .6, d)) * (1. - gap) * lit;
    a += exp(-max(d, 0.) / 3.4) * .20 * lit * (.35 + .65 * max(v1.y * .6, max(v1.z, brk * .8)));
#ifndef DAY
    c = mix(c, vec3(1.), .25 * (1. - smoothstep(-1.4, 0., d)) * lit);
#endif
  } else if (type == 2) {
    float r = length(p / b);
    float d = abs(r - 1.) * min(b.x, b.y);
    float an = atan(p.y / b.y, p.x / b.x);
    float arcs = mix(1., smoothstep(.25, .45, abs(cos(an * 2. + .785 * 2.))), v1.z);
    a = ((1. - smoothstep(v1.y, v1.y + px * 1.4, d)) + exp(-d / 2.4) * .22) * arcs;
  } else if (type == 3) {
    vec2 bb = b + v1.y;
    float d = abs(box(p, bb));
    vec2 q = bb - abs(p);
    float arm = step(q.x, v1.w) * step(q.y, v1.w * .62);
    float line = 1. - smoothstep(.22 + v1.z * .3, .22 + v1.z * .3 + px * 1.3, d);
    a = (line * max(arm, 0.) + exp(-d / 2.6) * (.16 + .3 * v1.z) * smoothstep(v1.w + 5., v1.w - 3., q.x) * smoothstep(v1.w * .62 + 5., v1.w * .62 - 3., q.y));
    a += (1. - smoothstep(0., px * 1.5, abs(q.x) - .3)) * step(abs(p.y), 2.) * .55 * step(12., b.x);
  } else if (type == 4) {     // a button's plate; y: pointed at, z: pressed, w: charged; v4: fill at rest, the hover's sweep, flash, cut
    float d = cut(p, b, v4.w);
    float in_ = 1. - smoothstep(-px * .5, px * .5, d);
    float x01 = (p.x + b.x) / (2. * b.x);
    float edge = 1. - smoothstep(.15, .15 + px * 1.3, abs(d + .4));
    a = edge * (.40 + .42 * v1.y + .3 * v1.w + .5 * v4.z) + in_ * (v4.x + .085 * v1.y + .07 * v1.z + .22 * v4.z);
    a += exp(-abs(d) / 3.) * (.05 * v1.y + .16 * v1.w + .2 * v4.z);
    if (v4.y < .999 && v4.y > .001) a += in_ * exp(-pow((x01 - v4.y * 1.3 + .1) * 6., 2.)) * .16 * (1. - v4.y);
    if (v1.w > .001) {
      float f = v1.w * 1.04;
      a += in_ * (1. - smoothstep(f - .02, f, x01)) * (.16 + .26 * v1.w * x01 / max(f, .01));
      a += in_ * exp(-abs(x01 - f + .01) * 2. * b.x / 1.4) * .9 * step(v1.w, .995);
    }
  } else if (type == 13) {   // a plate's edge traced (a button's data-trace); y: how far round (0-1), z: the plate's cut
    float d = cut(p, b, v1.z);
    // Each corner's cut as cut() makes it (top-left, top-right, bottom-right, bottom-left).
    vec4 e = vec4(0.);
    if (v1.z >= ${CUTS}.) { float k = v1.z - ${CUTS}.; e = vec4(mod(k, 32.), mod(floor(k / 32.), 32.), mod(floor(k / 1024.), 32.), floor(k / 32768.)); }
    else if (v1.z > 0.) e = vec4(v1.z, 0., v1.z, 0.);
    else if (v1.z < 0.) e = vec4(-v1.z, 0., 0., 0.);
    // The outline from the top's middle, clockwise: where along it the nearest point of it lies.
    vec2 P[10];
    P[0] = vec2(0., -b.y); P[1] = vec2(b.x - e.y, -b.y); P[2] = vec2(b.x, -b.y + e.y); P[3] = vec2(b.x, b.y - e.z);
    P[4] = vec2(b.x - e.z, b.y); P[5] = vec2(-b.x + e.w, b.y); P[6] = vec2(-b.x, b.y - e.w); P[7] = vec2(-b.x, -b.y + e.x);
    P[8] = vec2(-b.x + e.x, -b.y); P[9] = P[0];
    float run = 0., near = 1e9, s = 0.;
    for (int i = 0; i < 9; i++) {
      vec2 q0 = P[i], ab = P[i + 1] - q0;
      float len = length(ab);
      float h = clamp(dot(p - q0, ab) / max(len * len, 1e-4), 0., 1.);
      float dd = length(p - q0 - ab * h);
      if (dd < near) { near = dd; s = run + h * len; }
      run += len;
    }
    float at = v1.y * run;
    float on = 1. - smoothstep(at - px, at + px, s);
    float off = abs(d + .6);
    float line = 1. - smoothstep(.45, .45 + px * 1.3, off);
    // Its glow hugs the line: neither the plate's inside nor the room round it lights as a block.
    float glow = exp(-max(off - .45, 0.) / .9);
    float head = exp(-abs(s - at) / 1.8) * step(.001, v1.y) * step(v1.y, .999);
    a = (line * .95 + glow * .22) * on + head * (line * .7 + glow * .4);
#ifndef DAY
    c = mix(c, vec3(1.), .22 * line * max(on, head));
#endif
  } else if (type == 12) {   // a screen: opaque ground; y: its frame's strength, z: the inner shade, w: cut
    float d = cut(p, b, v1.w);
    a = 1. - smoothstep(-px * .5, px * .5, d);
    float frame = (1. - smoothstep(.3, .3 + px * 1.2, abs(d + .55))) * v1.y;
    float shade = exp(max(d, -60.) / 24.) * v1.z;
    c = mix(c * (1. - shade), uInk, frame * .16);
  } else if (type == 5) {
    float k = v1.z;
    vec2 bb = vec2(mix(b.x, 2., k), mix(b.y, 1.2, k));
    vec2 q = p + vec2(b.x - bb.x, 0.);
    float d = box(q, bb);
    float x01 = clamp((q.x + bb.x) / (2. * bb.x), 0., 1.);
    float dc = cut(q, bb, 5. * (1. - k));
    float edge = 1. - smoothstep(.1, .1 + px * 1.2, abs(dc + .4));
    float tick = (1. - smoothstep(.0, px, abs(q.x + bb.x - 1.2) - .6)) * step(abs(q.y), bb.y * mix(.26, .62, v1.y));
    float in_ = 1. - smoothstep(-px, 0., dc);
    a = edge * mix(.085, .03, x01) * (1. + 1.6 * v1.y) + in_ * (.016 + .03 * (1. - x01) + v1.y * .05 * (1. - .6 * x01));
    float ta = tick * (.45 + .5 * v1.y) * (1. - k) + k * (exp(-max(d, 0.) / 2.5) * 1.2 + in_);
#ifdef DAY
    float A2 = clamp(ta, 0., 1.), A1 = clamp(a * 1.4, 0., 1.) * (1. - A2);
    o = vec4((uInk * A1 + c * A2), A1 + A2) * v2.a * clip;
#else
    o = vec4((uInk * a + c * ta) * v2.a * clip, 0.);
#endif
    return;
  } else if (type == 6) {
    float r = length(p);
    a = (1. - smoothstep(v1.y - px, v1.y + px, r)) + exp(-max(r - v1.y, 0.) / max(v1.z, .1)) * .34;
  } else if (type == 7) {
    float y01 = clamp((v1.y * p.y + b.y) / (2. * b.y), 0., 1.);
    float x01 = (p.x + b.x) / (2. * b.x);
    float lines = .35 + .65 * step(.72, fract(p.x / 9.));
    a = pow(1. - y01, 2.2) * lines * (1. - smoothstep(.35, 1., x01)) * step(abs(p.x), b.x) * step(abs(p.y), b.y);
  } else if (type == 8) {     // a row's light; y: looked at, z: where its sweep is (0-1), w: how far it fades across; v4.x: the sweep keeps its light all the way across
    float x01 = (p.x + b.x) / (2. * b.x);
    float in_ = 1. - smoothstep(-px, 0., box(p, b));
    float grad = mix(1., mix(.22, .85, v1.w), smoothstep(0., 1., x01));
    a = in_ * (grad * (.6 + .4 * v1.y) + exp(-pow((x01 - v1.z * 1.3 + .1) * 7., 2.)) * .8 * mix(1. - v1.z, 1., v4.x));
  } else if (type == 9) {
    float x = p.x * v1.y;
    float d = max(abs(p.y) * .86 + x * .5 - b.x * .5, -x - b.x * .5);
    a = mix(1. - smoothstep(-px, px * .5, d), 1. - smoothstep(.1, .1 + px * 1.3, abs(d + .4)), v1.z);
  } else if (type == 10) {
    float d = abs(p.x);
    float y01 = abs(p.y) / b.y;
    a = ((1. - smoothstep(.3, .3 + px * 1.5, d)) + exp(-d / 5.) * .35 + exp(-d / 26.) * .08) * (1. - smoothstep(.75, 1., y01));
  } else if (type == 11) {    // a meter; y: its value (0-1), z: a ghost's place (<0 none), w: segments; v4.x pointed at, v4.y the ghost's strength
    float x01 = (p.x + b.x) / (2. * b.x);
    float d = box(p, b);
    float in_ = 1. - smoothstep(-px * .5, px * .5, d);
    float segs = v1.w;
    float gap = 1.;
    if (segs > 1.) { float sp = fract(x01 * segs); float pw = 2. * b.x / segs; gap = smoothstep(0., 1.4 / pw, sp) * smoothstep(1., 1. - 1.4 / pw, sp); }
    float on = 1. - smoothstep(v1.y - .002, v1.y + .002, x01);
    float head = exp(-abs(x01 - v1.y) * 2. * b.x / 1.6) * step(.004, v1.y) * step(v1.y, .996);
    float track = in_ * gap * (.10 + .05 * v4.x);
    float lit = in_ * gap * on * (.62 + .30 * smoothstep(0., 1., x01 / max(v1.y, .01)));
    a = track * (1. - on) + lit + head * .7 * in_ + exp(-max(d, 0.) / 3.) * .12 * on;
    vec3 tr = uInk;
    if (v1.z >= 0.) {
      float gx = abs(x01 - v1.z) * 2. * b.x;
      float gd = (1. - smoothstep(.45, .45 + px * 1.4, gx)) * step(.4, fract(p.y / 2.6 + .25));
      a += gd * .9 * v4.y * (1. - smoothstep(b.y + 3., b.y + 4., abs(p.y)));
    }
    c = mix(tr, c, clamp(on + head + step(0., v1.z) * .0, 0., 1.));
  }
  a *= v2.a * clip;
  if (opaque) { a = clamp(a, 0., 1.); o = vec4(c * a, a); return; }
#ifdef DAY
  a = clamp(a, 0., 1.);
  o = vec4(c * a, a);
#else
  o = vec4(c * a, 0.);
#endif
}`;

  // One instance a dial (Holo.send's order): d0 its middle, radius and sheet slot; d1 its colour and
  // strength; d2 left, ghost, refill, short; d3 burn and its scale; d4 its clip box, as a mark's.
  const DIAL_VS = `#version 300 es
in vec2 aQ; in vec4 d0, d1, d2, d3, d4; out vec2 vP, vW; flat out vec4 v1, v2, v3, v4;
${FRAME}
${PLACE}
void main(){ vP = aQ * d0.z; vW = d0.xy + vP; v1 = d1; v2 = d2; v3 = d3; v4 = d4; gl_Position = place(vW, 0., 0., int(d0.w + .5)); }`;
  const DIAL_FS = `#version 300 es
precision highp float;
in vec2 vP, vW; flat in vec4 v1, v2, v3, v4; out vec4 o;
${FRAME}
// The dial's own numbers, under the names they had as uniforms (set as main begins).
vec3 uCol; float uLeft, uGhost, uHasRefill, uShort, uBurn, uA, uK;
const float PT = .0392699;
float angOf(float v){ return (v - 40.) * PT; }
vec2 turn(vec2 p, float an){ float c = cos(an), s = sin(an); return vec2(c * p.x + s * p.y, -s * p.x + c * p.y); }
float hand(vec2 p, float v, float r0, float r1, float w, float px){
  vec2 q = turn(p, angOf(v));
  float along = -q.y;
  return (1. - smoothstep(w, w + px * 1.3, abs(q.x))) * smoothstep(r0 - px, r0 + px, along) * (1. - smoothstep(r1 - px, r1 + px, along));
}
vec3 c = vec3(0.); float al = 0.;
void add(vec3 col, float k){ c += col * k; al += k; }
void main(){
  // Cut where the box that clips it ends, as a mark (MARK_FS) and its sheet's glass (SHEET_FS) are:
  // a dial sliding or scrolled past its box never shows over what stands beside it.
  float ck = smoothstep(v4.y, v4.y + 10., vW.y) * smoothstep(v4.w, v4.w - 12., vW.y) * step(v4.x, vW.x) * step(vW.x, v4.z);
  if (ck <= 0.) discard;
  uCol = v1.rgb; uA = v1.a * ck; uLeft = v2.x; uGhost = v2.y; uHasRefill = v2.z; uShort = v2.w; uBurn = v3.x; uK = v3.y;
  float px = 1. / (uDpr * uK);
  vec3 red = uRed, ink = uInk;
  vec3 col = mix(uCol, red, uShort);
  vec2 P = vP / uK;
  vec2 p = P + uPar * 1.6;
  float r = length(p), an = atan(p.x, -p.y);
  float v = an / PT + 40.;
  float inArc = step(-20., v) * step(v, 100.);
  float c2 = (floor(v * .5) + .5) * 2.;
  float dpx = abs(v - c2) * PT * r;
  float seg = (1. - smoothstep(.62, .62 + px * 1.3, dpx)) * inArc;
  float band = smoothstep(37.5 - px, 37.5 + px, r) * (1. - smoothstep(45. - px, 45. + px, r));
  float thin = smoothstep(41.5 - px, 41.5 + px, r) * (1. - smoothstep(45. - px, 45. + px, r));
  float pos = step(0., c2);
  float lit = clamp((uLeft - c2) * .5 + .5, 0., 1.) * pos;
  float stays = clamp((uGhost - c2) * .5 + .5, 0., 1.);
  float wave = 0.;
  if (uBurn > .01 && uStill < .5 && uHasRefill > .5) {
    float at = mix(uLeft, max(uGhost, 0.), fract(uTime * .13));
    wave = exp(-pow((c2 - at) / 2.2, 2.)) * .30 * uBurn * (1. - uStill);
  }
  add(col, seg * band * lit * (mix(.40, .95, mix(1., stays, uHasRefill)) + wave));
  add(col, exp(-abs(r - 41.) / 5.) * smoothstep(-20., -18., v) * clamp((uLeft - v) * .25 + .5, 0., 1.) * step(0., v) * .085 * inArc);
  add(ink, seg * band * (1. - lit) * pos * .085);
  float missing = (1. - pos) * clamp((c2 - uGhost) * .5 + .5, 0., 1.) * uHasRefill;
  add(ink, seg * thin * (1. - pos) * .055);
  add(red, seg * thin * missing * .62);
  for (int i = 0; i < 5; i++) add(ink, hand(p, float(i) * 25., i == 0 ? 33. : 33.5, i == 0 ? 47. : 36., .2, px) * (i == 0 ? .55 : .34));
  add(ink, (1. - smoothstep(.1, .1 + px * 1.3, abs(r - 33.))) * inArc * .075);
  vec2 f = p - 50.5 * vec2(sin(angOf(100.)), -cos(angOf(100.)));
  float dia = abs(f.x) + abs(f.y);
  add(ink, (1. - smoothstep(.1, .1 + px * 1.4, abs(dia - 3.1))) * .85 * uHasRefill);
  float dots = 1. - smoothstep(.35, .35 + px * 1.3, length(vec2((fract(v / 3.) - .5) * 3. * PT * r, r - 50.5)));
  add(ink, dots * step(max(uGhost, -20.) + 3., v) * step(v, 96.) * .30 * uHasRefill);
  vec2 pn = P - uPar * 1.3;
  vec3 gc = mix(ink, red, smoothstep(.5, -.5, uGhost));
  vec2 g = turn(pn, angOf(max(uGhost, -20.)));
  float dash = step(.42, fract(-g.y / 3.4));
  add(gc, hand(pn, max(uGhost, -20.), 33., 47., .22, px) * dash * .85 * uHasRefill);
  float ty = -g.y - 48.;
  float tri = max(abs(g.x) - ty * .5, ty - 5.5);
  add(gc, (1. - smoothstep(.1, .1 + px * 1.4, abs(tri + .3))) * step(-1., ty) * .8 * uHasRefill);
  float nd = hand(pn, uLeft, 32., 48.5, .42, px);
  vec2 nq = turn(pn, angOf(uLeft));
  float glow = exp(-abs(nq.x) / 2.) * smoothstep(30., 35., -nq.y) * (1. - smoothstep(44., 51., -nq.y));
#ifdef DAY
  add(mix(col, ink, .35), nd);
  add(col, glow * .18);
  float A = min(al, 1.);
  o = vec4(c * (A / max(al, 1e-4)) * uA, A * uA);
#else
  add(mix(col, vec3(1.), .62), nd);
  add(col, glow * .30);
  o = vec4(c * uA, 0.);
#endif
}`;

  const THREAD_VS = `#version 300 es
in vec4 aP; uniform vec2 uView; out vec2 vT;
void main(){ vT = aP.zw; gl_Position = vec4(aP.x / uView.x * 2. - 1., 1. - aP.y / uView.y * 2., 0., 1.); }`;
  const THREAD_FS = `#version 300 es
precision highp float;
in vec2 vT; out vec4 o;
uniform vec4 uSpan; uniform vec3 uCol; uniform float uA, uHalfW, uComet, uTime, uStill, uLen, uCut, uDpr;
void main(){
  float t = vT.x, d = abs(vT.y) * uHalfW;
  float along = smoothstep(uSpan.x, uSpan.x + .02, t) * (1. - smoothstep(uSpan.y - .015, uSpan.y, t));
  float k = clamp((t - uSpan.x) / max(uSpan.y - uSpan.x, .001), 0., 1.);
  float a = along * (pow(k, 2.4) * ((1. - smoothstep(.2 + .9 * k, .9 + 1.1 * k, d)) + exp(-d / 3.2) * .5));
  // The strip is a pixel wider than it was: its old edge fades over a pixel, as MSAA's coverage did.
  a *= clamp((uCut - d) * uDpr + .5, 0., 1.) * clamp((1. - t) * uLen * uDpr + .5, 0., 1.);
#ifdef DAY
  a = clamp(a, 0., 1.);
  o = vec4(uCol * a * uA, a * uA);
#else
  o = vec4(uCol * a * uA, 0.);
#endif
}`;

  function program(gl, vs, fs, binds, isDay) {
    const p = gl.createProgram();
    const dayOf = (src) => (isDay ? src.replace("#version 300 es\n", "#version 300 es\n#define DAY\n") : src);
    for (const [type, src] of [[gl.VERTEX_SHADER, vs], [gl.FRAGMENT_SHADER, fs]]) {
      const s = gl.createShader(type);
      gl.shaderSource(s, dayOf(src));
      gl.compileShader(s);
      if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error("kit: " + gl.getShaderInfoLog(s));
      gl.attachShader(p, s);
      gl.deleteShader(s);
    }
    (binds || []).forEach((n, i) => gl.bindAttribLocation(p, i, n));
    gl.linkProgram(p);
    if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error("kit: " + gl.getProgramInfoLog(p));
    for (const n in BLOCKS) {
      const i = gl.getUniformBlockIndex(p, n);
      if (i === gl.INVALID_INDEX) continue;
      // A block larger than what the kit binds would draw nothing: the CSS glass then, never a wrong frame.
      if (gl.getActiveUniformBlockParameter(p, i, gl.UNIFORM_BLOCK_DATA_SIZE) > BLOCKS[n][1]) throw new Error("kit: " + n + " is laid out otherwise");
      gl.uniformBlockBinding(p, i, BLOCKS[n][0]);
    }
    const cache = {};
    p.u = (n) => (n in cache ? cache[n] : (cache[n] = gl.getUniformLocation(p, n)));
    p.cv = {}; // what its uniforms were last given (Holo.set)
    return p;
  }

  const CAP = 2400, STRIDE = 24, NX = 16, NY = 22, SEG = 56;
  // The instance buffer, sent once a frame as far as it is used: the slots of the sheets each pass
  // draws (SLOTS floats), the marks (CAP of STRIDE), then the dials (DIALS of DIAL_STRIDE).
  const SLOTS = NS * 2, DIALS = 512, DIAL_STRIDE = 20;
  // Each instanced draw's VAO, by its kind: its shape's buffer, how many vec4 (or one float, the
  // sheets' slot) it reads per instance, and their stride in floats.
  const VAOS = { occ: ["gridB", 0, 1], sheet: ["gridB", 0, 1], mark: ["quadB", 6, STRIDE], dial: ["quadB", 5, DIAL_STRIDE] };

  /** The GL side: programs for both themes, buffers, the road's small copies for what is seen
   * through a sheet. */
  class Holo {
    constructor(gl) {
      this.gl = gl;
      if (gl.getParameter(gl.MAX_UNIFORM_BLOCK_SIZE) < BLOCKS.Sheets[1] || gl.getParameter(gl.MAX_VERTEX_UNIFORM_BLOCKS) < 2 || gl.getParameter(gl.MAX_FRAGMENT_UNIFORM_BLOCKS) < 2) throw new Error("kit: uniform blocks too small");
      const set = (d) => ({
        down: program(gl, QUAD_VS, DOWN_FS, ["aP"], d), fill: program(gl, QUAD_VS, FILL_FS, ["aP"], d),
        occ: program(gl, SHEET_VS, OCC_FS, ["aP", "aS"], d), blit: program(gl, QUAD_VS, BLIT_FS, ["aP"], d),
        sheet: program(gl, SHEET_VS, SHEET_FS, ["aP", "aS"], d), mark: program(gl, MARK_VS, MARK_FS, ["aQ", "i0", "i1", "i2", "i3", "i4", "i5"], d),
        dial: program(gl, DIAL_VS, DIAL_FS, ["aQ", "d0", "d1", "d2", "d3", "d4"], d), thread: program(gl, THREAD_VS, THREAD_FS, ["aP"], d),
      });
      this.sets = [set(false), set(true)];
      this.p = this.sets[day ? 1 : 0];
      // The Frame block where the kit writes it (std140 says so; a context that lays it out otherwise
      // gets the CSS glass).
      const sp = this.sets[0].sheet, names = [...Object.keys(FRAME_AT), "uP[0]"], idx = gl.getUniformIndices(sp, names);
      names.forEach((n, k) => {
        if (idx[k] === gl.INVALID_INDEX) return;
        const [at] = gl.getActiveUniforms(sp, [idx[k]], gl.UNIFORM_OFFSET);
        const [step] = gl.getActiveUniforms(sp, [idx[k]], gl.UNIFORM_ARRAY_STRIDE);
        if (at !== (FRAME_AT[n] ?? 0) * 4 || (n.endsWith("[0]") && step !== 16)) throw new Error("kit: Frame is laid out otherwise");
      });
      // What never changes in a program is given once: the sheet's soft copy's unit, the pads, the
      // depth's inset and the soft copy's step (uRoad, uT stay on unit 0).
      for (const P of this.sets) {
        gl.useProgram(P.sheet);
        gl.uniform1i(P.sheet.u("uSoft"), 1);
        gl.uniform1f(P.sheet.u("uPad"), 22);
        gl.uniform1f(P.sheet.u("uRiseOn"), 1);
        gl.useProgram(P.occ);
        gl.uniform1f(P.occ.u("uM"), 1.5);
        gl.useProgram(P.down);
        gl.uniform1f(P.down.u("uStep"), 1.6);
      }
      gl.useProgram(null);
      const buffer = (data, usage, target = gl.ARRAY_BUFFER) => { const b = gl.createBuffer(); gl.bindBuffer(target, b); gl.bufferData(target, data, usage); return b; };
      this.unitV = gl.createVertexArray();
      gl.bindVertexArray(this.unitV);
      buffer(new Float32Array([0, 0, 1, 0, 0, 1, 1, 1]), gl.STATIC_DRAW);
      gl.enableVertexAttribArray(0);
      gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
      gl.bindVertexArray(null);
      const grid = [];
      for (let j = 0; j < NY; j++) for (let i = 0; i < NX; i++) { const x0 = i / NX, x1 = (i + 1) / NX, y0 = j / NY, y1 = (j + 1) / NY; grid.push(x0, y0, x1, y0, x0, y1, x1, y0, x1, y1, x0, y1); }
      this.gridN = grid.length / 2;
      this.gridB = buffer(new Float32Array(grid), gl.STATIC_DRAW);
      this.quadB = buffer(new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
      this.inst = new Float32Array(SLOTS + CAP * STRIDE + DIALS * DIAL_STRIDE);
      this.data = this.inst.subarray(SLOTS, SLOTS + CAP * STRIDE);
      this.instB = buffer(this.inst.byteLength, gl.DYNAMIC_DRAW);
      this.vaos = { occ: [], sheet: [], mark: [], dial: [] };
      this.line = new Float32Array((SEG + 1) * 8);
      this.lineV = gl.createVertexArray();
      gl.bindVertexArray(this.lineV);
      this.lineB = buffer(this.line.byteLength, gl.DYNAMIC_DRAW);
      gl.enableVertexAttribArray(0);
      gl.vertexAttribPointer(0, 4, gl.FLOAT, false, 0, 0);
      gl.bindVertexArray(null);
      // Frame and Sheets in one buffer, Sheets at the first offset the context allows after Frame.
      const al = gl.getParameter(gl.UNIFORM_BUFFER_OFFSET_ALIGNMENT);
      this.sheetsAt = Math.ceil(BLOCKS.Frame[1] / al) * al;
      this.block = new Float32Array((this.sheetsAt + BLOCKS.Sheets[1]) / 4);
      this.ubo = buffer(this.block.byteLength, gl.DYNAMIC_DRAW, gl.UNIFORM_BUFFER);
      gl.bindBuffer(gl.UNIFORM_BUFFER, null);
      this.n = 0;
      this.W = this.H = 0;
      // build() writes every sheet's box and bend straight into the Frame block.
      this.rects = this.block.subarray(FRAME_AT["uSheet[0]"], FRAME_AT["uSheet[0]"] + NS * 4);
      this.bends = this.block.subarray(FRAME_AT["uBend[0]"], FRAME_AT["uBend[0]"] + NS * 4);
      this.occ = [];
      this.st = {};
    }
    theme(d) { this.p = this.sets[d ? 1 : 0]; }
    size(w, h, scale) {
      const gl = this.gl;
      this.w = w; this.h = h; this.dpr = scale;
      const W = Math.max(1, Math.round(w * scale)), H = Math.max(1, Math.round(h * scale));
      if (W === this.W && H === this.H) return;
      this.W = W; this.H = H;
      const tex = (tw, th, old) => {
        if (old) gl.deleteTexture(old);
        const t = gl.createTexture();
        gl.bindTexture(gl.TEXTURE_2D, t);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGB8, tw, th, 0, gl.RGB, gl.UNSIGNED_BYTE, null);
        for (const [k, v] of [[gl.TEXTURE_MIN_FILTER, gl.LINEAR], [gl.TEXTURE_MAG_FILTER, gl.LINEAR], [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]]) gl.texParameteri(gl.TEXTURE_2D, k, v);
        return t;
      };
      this.w4 = Math.ceil(W / 4); this.h4 = Math.ceil(H / 4); this.w8 = Math.ceil(W / 11); this.h8 = Math.ceil(H / 11);
      this.t1 = tex(this.w4, this.h4, this.t1); this.t2 = tex(this.w8, this.h8, this.t2);
      const fbo = (t, old) => { const f = old || gl.createFramebuffer(); gl.bindFramebuffer(gl.FRAMEBUFFER, f); gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, t, 0); return f; };
      this.f1 = fbo(this.t1, this.f1); this.f2 = fbo(this.t2, this.f2);
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    }
    begin() { this.n = 0; }
    /* GL's state as the kit last set it in a pass. Between its passes another draws (the road, the
       cockpit), so each pass begins knowing nothing (fresh) and sets what it uses; within one, what
       is already so is not set again. */
    fresh() { this.st = {}; }
    cap(c, on) { const s = this.st; if (s[c] !== on) { s[c] = on; if (on) this.gl.enable(c); else this.gl.disable(c); } }
    blend(a, b) { const s = this.st; if (s.ba !== a || s.bb !== b) { s.ba = a; s.bb = b; this.gl.blendFunc(a, b); } }
    use(p) { if (this.st.p !== p) { this.st.p = p; this.gl.useProgram(p); } }
    vao(v) { if (this.st.v !== v) { this.st.v = v; this.gl.bindVertexArray(v); } }
    tex(unit, t) {
      const s = this.st, gl = this.gl;
      if (s["t" + unit] === t) return;
      if (s.unit !== unit) { s.unit = unit; gl.activeTexture(gl.TEXTURE0 + unit); }
      s["t" + unit] = t;
      gl.bindTexture(gl.TEXTURE_2D, t);
    }
    /** The depth test of what follows (nothing is written into it). */
    ztest(fn, z0, z1) {
      const s = this.st, gl = this.gl;
      this.cap(gl.DEPTH_TEST, true);
      if (s.df !== fn) { s.df = fn; gl.depthFunc(fn); }
      if (s.dm !== false) { s.dm = false; gl.depthMask(false); }
      if (s.z0 !== z0 || s.z1 !== z1) { s.z0 = z0; s.z1 = z1; gl.depthRange(z0, z1); }
    }
    /** A uniform of one of the kit's programs, one to four floats, sent only when it changed: a
     * program keeps what it was given, and nothing but the kit uses its programs. */
    set(p, n, x, y, z, w) {
      const c = p.cv[n] || (p.cv[n] = [NaN, NaN, NaN, NaN]);
      if (c[0] === x && c[1] === y && c[2] === z && c[3] === w) return;
      c[0] = x; c[1] = y; c[2] = z; c[3] = w;
      const gl = this.gl, l = p.u(n);
      if (w !== undefined) gl.uniform4f(l, x, y, z, w);
      else if (z !== undefined) gl.uniform3f(l, x, y, z);
      else if (y !== undefined) gl.uniform2f(l, x, y);
      else gl.uniform1f(l, x);
    }
    /** The VAO of a frame's i-th instanced draw of a kind, its instances read from `at` (bytes) in
     * the instance buffer. The draws of a frame are the next frame's too until the page changes, so
     * a VAO is pointed again only when its draw's offset moved. */
    vaoAt(kind, i, at) {
      const gl = this.gl, pool = this.vaos[kind], [shape, n, stride] = VAOS[kind];
      let e = pool[i];
      if (!e) {
        e = pool[i] = { v: gl.createVertexArray(), at: -1 };
        this.vao(e.v);
        gl.bindBuffer(gl.ARRAY_BUFFER, this[shape]);
        gl.enableVertexAttribArray(0);
        gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
        for (let k = 1; k <= Math.max(1, n); k++) { gl.enableVertexAttribArray(k); gl.vertexAttribDivisor(k, 1); }
      }
      this.vao(e.v);
      if (e.at === at) return;
      e.at = at;
      gl.bindBuffer(gl.ARRAY_BUFFER, this.instB);
      if (!n) gl.vertexAttribPointer(1, 1, gl.FLOAT, false, stride * 4, at);
      else for (let k = 0; k < n; k++) gl.vertexAttribPointer(k + 1, 4, gl.FLOAT, false, stride * 4, at + k * 16);
    }
    /** The two blocks at their binding points, once a frame (send): points 0 to 3 are the kit's alone
     * (the road's would be 4 and up), so they stay bound through the road's and the cockpit's passes. */
    blocks() {
      const gl = this.gl;
      gl.bindBufferRange(gl.UNIFORM_BUFFER, BLOCKS.Frame[0], this.ubo, 0, BLOCKS.Frame[1]);
      gl.bindBufferRange(gl.UNIFORM_BUFFER, BLOCKS.Sheets[0], this.ubo, this.sheetsAt, BLOCKS.Sheets[1]);
    }
    /** Once a frame, after build and before any of its passes: the Frame block (the view, the eye,
     * the clock, every sheet's box and bend), each sheet's own numbers at its slot, and the instance
     * buffer (the sheets each pass draws, the marks, the dials), each in one call. Here too is
     * decided what goes into the depth buffer (occlude) and what each layer draws: the passes then
     * only bind and draw. */
    send(s) {
      const gl = this.gl, B = this.block, I = this.inst, n = s.layers.length;
      s.layers.forEach((L, k) => { L.dz = 1 - (k + 1) / (n + 2); });
      B[0] = this.w; B[1] = this.h;
      B[2] = s.centre[0]; B[3] = s.centre[1];
      B[4] = s.eye[0]; B[5] = s.eye[1];
      B[6] = s.eye[0] / 60; B[7] = s.eye[1] / 60;
      B[8] = T.ink[0]; B[9] = T.ink[1]; B[10] = T.ink[2]; B[11] = s.time;
      B[12] = T.red[0]; B[13] = T.red[1]; B[14] = T.red[2]; B[15] = s.still;
      B[16] = this.W; B[17] = this.H; B[18] = 1 / this.w8; B[19] = 1 / this.h8;
      B[20] = this.dpr; B[21] = (PF && PF.slowSheet) || SLOW_SHEET ? 0 : 1; B[22] = lite ? 1 : 0;
      // Each sheet's numbers, SHEET_FS's order.
      const S0 = this.sheetsAt / 4;
      let top = -1;
      for (const L of s.layers) for (const q of L.sheets) {
        const o = S0 + q.slot * SHEET_N * 4, ch = q.ch, ext = q.ext, cl = q.clip || NOCLIP, g = q.grid, wm = q.warm || [0, 0, 0, 1], wc = q.warmC || [0, 0, 0];
        B[o] = q.w / 2; B[o + 1] = q.h / 2; B[o + 2] = q.rise; B[o + 3] = q.side;
        B[o + 4] = ch[0]; B[o + 5] = ch[1]; B[o + 6] = ch[2]; B[o + 7] = ch[3];
        B[o + 8] = ext[0]; B[o + 9] = ext[1]; B[o + 10] = ext[2]; B[o + 11] = ext[3];
        B[o + 12] = cl[0]; B[o + 13] = cl[1]; B[o + 14] = cl[2]; B[o + 15] = cl[3];
        B[o + 16] = g[0]; B[o + 17] = g[1]; B[o + 18] = g[2]; B[o + 19] = g[3];
        B[o + 20] = wm[0]; B[o + 21] = wm[1]; B[o + 22] = wm[2]; B[o + 23] = wm[3];
        B[o + 24] = wc[0]; B[o + 25] = wc[1]; B[o + 26] = wc[2]; B[o + 27] = q.rim;
        B[o + 28] = q.scanY || 0; B[o + 29] = q.scanA || 0; B[o + 30] = q.band ?? 1e4; B[o + 31] = q.fill;
        B[o + 32] = s.spot[0] - (q.x + q.w / 2); B[o + 33] = s.spot[1] - (q.y + q.h / 2); B[o + 34] = q.alpha; B[o + 35] = q.flat ? 1 : 0;
        B[o + 36] = q.lift || 0; B[o + 37] = q.edgeOn || 0; B[o + 38] = q.frame ? 1 : 0; B[o + 39] = 0;
        if (q.slot > top) top = q.slot;
      }
      // The sheets that go into the depth buffer, by the depth they go in at: one draw for each
      // depth, in any order (only depth is written, and the nearest wins whatever came first).
      let k = 0;
      this.occ = [];
      this.seeThrough = false;
      if (OCCLUDE_ON) {
        const roadOnly = 1 - 0.5 / (n + 2), zs = [], lists = [];
        for (const L of s.layers) {
          if (!L.root || L.a < 0.999) continue;
          for (const q of L.sheets) {
            // A frame (data-hframe) hides nothing: it has no plate.
            if (q.frame || q.rim < 0.999 || q.fill < 0.999 || q.alpha < 0.999 || q.fold || q.clip || q.w < 24 || q.h < 24) continue;
            const z = (day && !q.flat) || (q.flat && PF && PF.paneRoadOnly) ? roadOnly : L.dz;
            if (day || q.flat) this.seeThrough = true;
            let j = zs.indexOf(z);
            if (j < 0) { j = zs.length; zs.push(z); lists.push([]); }
            lists[j].push(q.slot);
          }
        }
        zs.forEach((z, j) => { this.occ.push({ z, at: k * 4, n: lists[j].length }); for (const sl of lists[j]) I[k++] = sl; });
      }
      // Each layer's sheets to draw, in their order: one instanced draw keeps it.
      for (const L of s.layers) {
        L.listAt = k * 4;
        let c = 0;
        // A popup's glass shows before its rim is drawn.
        for (const q of L.sheets) { if ((q.rim <= 0.001 && !q.pop) || q.alpha <= 0.003) continue; I[k++] = q.slot; c++; }
        L.listN = c;
      }
      // Each layer's dials, after the marks.
      let d = SLOTS + this.n * STRIDE;
      const end = d + DIALS * DIAL_STRIDE;
      for (const L of s.layers) {
        L.dialAt = d * 4;
        let c = 0;
        for (const g of L.dials || []) {
          if (g.alpha <= 0.003 || d >= end) continue;
          I[d] = g.x; I[d + 1] = g.y; I[d + 2] = g.r; I[d + 3] = g.slot;
          I[d + 4] = g.col[0]; I[d + 5] = g.col[1]; I[d + 6] = g.col[2]; I[d + 7] = g.alpha;
          I[d + 8] = g.left; I[d + 9] = g.ghost; I[d + 10] = g.refill; I[d + 11] = g.short;
          I[d + 12] = g.burn; I[d + 13] = g.r / 60; I[d + 14] = 0; I[d + 15] = 0;
          const cl = g.clip || NOCLIP;
          I[d + 16] = cl[0]; I[d + 17] = cl[1]; I[d + 18] = cl[2]; I[d + 19] = cl[3];
          d += DIAL_STRIDE; c++;
        }
        L.dialN = c;
      }
      gl.bindBuffer(gl.UNIFORM_BUFFER, this.ubo);
      gl.bufferSubData(gl.UNIFORM_BUFFER, 0, B, 0, top < 0 ? FRAME_N : S0 + (top + 1) * SHEET_N * 4);
      this.blocks();
      gl.bindBuffer(gl.ARRAY_BUFFER, this.instB);
      gl.bufferSubData(gl.ARRAY_BUFFER, 0, I, 0, d);
    }
    /** Before the road: the inside of every sheet that stands opaque goes into the depth buffer at
     * its layer's depth (a higher layer nearer), so the road and the lower layers' sheets are never
     * shaded where it covers them whole. Marks are never tested: they are cheap, and the sheets
     * drawn after them cover them as before. A sheet that isn't opaque at rest (a pane lets 3.5 %
     * through, a dusk one 2.5 %, a dusk sheet 7 %) has the road's quarter copy put under it (draw),
     * and a dusk sheet hides the road alone. Which sheets, and at what depth, send() decided.
     * Returns whether anything was written. */
    occlude() {
      const gl = this.gl, any = this.occ.length > 0;
      if (any) {
        this.fresh();
        gl.bindFramebuffer(gl.FRAMEBUFFER, null);
        gl.viewport(0, 0, this.W, this.H);
        gl.depthMask(true);
        gl.clearDepth(1);
        gl.clear(gl.DEPTH_BUFFER_BIT);
        gl.enable(gl.DEPTH_TEST);
        gl.depthFunc(gl.LESS);
        gl.colorMask(false, false, false, false);
        gl.disable(gl.BLEND);
        this.use(this.p.occ);
        this.occ.forEach((g, i) => {
          gl.depthRange(g.z, g.z);
          this.vaoAt("occ", i, g.at);
          gl.drawArraysInstanced(gl.TRIANGLES, 0, this.gridN, g.n);
        });
        gl.colorMask(true, true, true, true);
        gl.depthRange(0, 1);
        gl.depthMask(false);
        gl.disable(gl.DEPTH_TEST);
        gl.bindVertexArray(null);
      }
      this.occluded = any;
      return any;
    }
    /** Each layer's sheets test against the prepass at that layer's depth (z). The fills, the marks
     * and the dials go at depth 0, nearer than anything the prepass wrote: they pass everywhere, as
     * with no test, and the test stays on between the sheets instead of going off and on again. */
    depthAt(z) {
      if (!this.occluded) { this.cap(this.gl.DEPTH_TEST, false); return; }
      this.ztest(this.gl.LEQUAL, z, z);
    }
    /** One mark: its kind, middle and half size (CSS px), colour, strength, three numbers, sheet
     * slot, depth and curve share, glow room, four numbers more and its clip box. */
    put(type, x, y, hw, hh, col, alpha, a = 0, b = 0, c = 0, sheet = 0, z = 0, ck = 0, pad = 2, d = 0, e = 0, f = 0, g = 0, clip = null) {
      if (alpha <= 0.003 || this.n >= CAP) return;
      // Wholly outside its clip, the fragment would discard every pixel of it (MARK_FS): never sent.
      if (clip) { const ex = hw + pad + 1, ey = hh + pad + 1; if (x + ex < clip[0] || x - ex > clip[2] || y + ey < clip[1] || y - ey > clip[3]) return; }
      const o = this.n++ * STRIDE, D = this.data;
      D[o] = x; D[o + 1] = y; D[o + 2] = hw; D[o + 3] = hh;
      D[o + 4] = type; D[o + 5] = a; D[o + 6] = b; D[o + 7] = c;
      D[o + 8] = col[0]; D[o + 9] = col[1]; D[o + 10] = col[2]; D[o + 11] = alpha;
      D[o + 12] = z; D[o + 13] = ck; D[o + 14] = sheet; D[o + 15] = pad;
      D[o + 16] = d; D[o + 17] = e; D[o + 18] = f; D[o + 19] = g;
      if (clip) { D[o + 20] = clip[0]; D[o + 21] = clip[1]; D[o + 22] = clip[2]; D[o + 23] = clip[3]; }
      else { D[o + 20] = -1e5; D[o + 21] = -1e5; D[o + 22] = 1e5; D[o + 23] = 1e5; }
    }
    /** Before the frame's pass: the road under the sheets at a quarter of its pixels, then smaller and softer. */
    under(sc, args, box) {
      if (!box) return;
      const gl = this.gl, k = this.dpr, Hh = this.H;
      const [x0, y0, x1, y1] = box;
      const scale = sc.scale;
      gl.bindFramebuffer(gl.FRAMEBUFFER, this.f1);
      gl.enable(gl.SCISSOR_TEST);
      gl.scissor(Math.floor((x0 * k) / 4), Math.floor((Hh - y1 * k) / 4), Math.ceil(((x1 - x0) * k) / 4) + 1, Math.ceil(((y1 - y0) * k) / 4) + 1);
      sc.draw(args, { width: this.w4, height: this.h4, scale: scale / 4 });
      this.fresh();
      gl.disable(gl.SCISSOR_TEST);
      this.cap(gl.BLEND, false);
      const dn = this.p.down;
      this.use(dn);
      this.vao(this.unitV);
      gl.bindFramebuffer(gl.FRAMEBUFFER, this.f2);
      gl.viewport(0, 0, this.w8, this.h8);
      this.tex(0, this.t1);
      this.set(dn, "uPx", 1 / this.w4, 1 / this.h4);
      this.set(dn, "uBox", x0 / this.w, 1 - y1 / this.h, (x1 - x0) / this.w, (y1 - y0) / this.h);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      gl.bindVertexArray(null);
    }
    fillQuad(col, a) {
      if (a <= 0.003) return;
      const gl = this.gl, p = this.p.fill;
      this.cap(gl.BLEND, true);
      this.blend(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
      this.use(p);
      this.vao(this.unitV);
      this.set(p, "uBox", 0, 0, 1, 1);
      this.set(p, "uCol", col[0], col[1], col[2], a);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    }
    /** The frame's light, layer by layer: `s.layers` [{sheets, from, to, dials, scrim}], marks in
     * `this.data` between `from` and `to`; each layer's sheets, screens, marks and dials one
     * instanced draw each, as send() laid them out. */
    draw(s) {
      const gl = this.gl, P = this.p;
      this.fresh();
      gl.viewport(0, 0, this.W, this.H);
      if (this.occluded && this.seeThrough) {
        // Where the road wasn't drawn, its quarter copy (what a dusk sheet lets through).
        this.ztest(gl.GREATER, 1, 1);
        this.cap(gl.BLEND, false);
        const bp = this.p.blit;
        this.use(bp);
        this.vao(this.unitV);
        this.tex(0, this.t1);
        this.set(bp, "uRes", this.W, this.H);
        this.set(bp, "uBox", 0, 0, 1, 1);
        gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
      }
      this.depthAt(0);
      if (s.dim > 0.003) this.fillQuad(s.dimCol, s.dim);
      let si = 0, mi = 0, di = 0;
      for (const L of s.layers) {
        if (L.scrim > 0.003) this.fillQuad(day ? [0.86, 0.87, 0.89] : [0.008, 0.01, 0.016], L.scrim);
        this.cap(gl.BLEND, true);
        this.blend(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
        if (L.listN && !(PF && PF.noSheets)) {
          this.use(P.sheet);
          this.tex(0, this.t1);
          this.tex(1, this.t2);
          this.vaoAt("sheet", si++, L.listAt);
          this.depthAt(L.dz);
          gl.drawArraysInstanced(gl.TRIANGLES, 0, this.gridN, L.listN);
          this.depthAt(0);
        }
        // The marks blend as the sheets do: at night they write no alpha (MARK_FS, DIAL_FS, THREAD_FS),
        // so the source's alpha leaves all of what is under them, and they add, as ONE, ONE would.
        if (L.sTo > L.sFrom && !(PF && PF.noMarks)) {
          // The layer's screens: opaque, so its marks (drawn next) stand on them.
          this.use(P.mark);
          this.vaoAt("mark", mi++, (SLOTS + L.sFrom * STRIDE) * 4);
          gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, L.sTo - L.sFrom);
        }
        if (L.to > L.from && !(PF && PF.noMarks)) {
          this.use(P.mark);
          this.vaoAt("mark", mi++, (SLOTS + L.from * STRIDE) * 4);
          gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, L.to - L.from);
        }
        if (L.dialN) {
          this.use(P.dial);
          this.vaoAt("dial", di++, L.dialAt);
          gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, L.dialN);
        }
        for (const t of L.threads || []) this.drawThread(t, s);
      }
      if (this.occluded) { this.cap(gl.DEPTH_TEST, false); gl.depthRange(0, 1); }
      // As the passes always left it: no VAO, the first texture unit.
      gl.bindVertexArray(null);
      if (this.st.unit) gl.activeTexture(gl.TEXTURE0);
    }
    drawThread(t, s) {
      if (t.alpha <= 0.003 || t.to <= t.from) return;
      const gl = this.gl, L = this.line, [p0, p1, p2, p3] = t.p, cut = t.half || 7, hw = cut + 1;
      let len = 0, lx = p0[0], ly = p0[1];
      for (let i = 0; i <= SEG; i++) {
        const u = i / SEG, v = 1 - u, a = v * v * v, b = 3 * v * v * u, c = 3 * v * u * u, d = u * u * u;
        const x = a * p0[0] + b * p1[0] + c * p2[0] + d * p3[0], y = a * p0[1] + b * p1[1] + c * p2[1] + d * p3[1];
        let tx = 3 * (v * v * (p1[0] - p0[0]) + 2 * v * u * (p2[0] - p1[0]) + u * u * (p3[0] - p2[0])), ty = 3 * (v * v * (p1[1] - p0[1]) + 2 * v * u * (p2[1] - p1[1]) + u * u * (p3[1] - p2[1]));
        const l = Math.hypot(tx, ty) || 1; tx /= l; ty /= l;
        const o = i * 8;
        L[o] = x - ty * hw; L[o + 1] = y + tx * hw; L[o + 2] = u; L[o + 3] = -1;
        L[o + 4] = x + ty * hw; L[o + 5] = y - tx * hw; L[o + 6] = u; L[o + 7] = 1;
        len += Math.hypot(x - lx, y - ly); lx = x; ly = y;
      }
      // Its far end a pixel longer, faded at the old end in the fragment (no MSAA).
      { const ex = p3[0] - p2[0], ey = p3[1] - p2[1], el = Math.hypot(ex, ey) || 1, o = SEG * 8, ux = ex / el, uy = ey / el, du = 1 / Math.max(len, 1);
        L[o] += ux; L[o + 1] += uy; L[o + 4] += ux; L[o + 5] += uy; L[o + 2] = L[o + 6] = 1 + du; }
      const tp = this.p.thread;
      this.use(tp);
      this.set(tp, "uView", this.w, this.h);
      this.set(tp, "uSpan", t.from, t.to, 0, 0);
      this.set(tp, "uCol", t.col[0], t.col[1], t.col[2]);
      this.set(tp, "uA", t.alpha);
      this.set(tp, "uHalfW", hw);
      this.set(tp, "uCut", cut);
      this.set(tp, "uDpr", this.dpr);
      this.set(tp, "uLen", len);
      this.vao(this.lineV);
      gl.bindBuffer(gl.ARRAY_BUFFER, this.lineB);
      gl.bufferSubData(gl.ARRAY_BUFFER, 0, L);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, (SEG + 1) * 2);
    }
  }

  /* ---------- the DOM's elements ---------- */

  const KINDS = new Set(["sheet", "pane", "list", "row", "btn", "seg", "field", "bar", "dial", "spark", "dot", "rule", "switch", "check", "screen", "card"]);
  const SCREEN_N = hex("#06080c"), SCREEN_D = hex("#f7f6f3");
  /** The conversation's tone as the panel's glass shows it (measured off the night and the light
   * panel): a button root's ground (the "btn" kind). */
  const GROUND_N = hex("#0c0e11"), GROUND_D = hex("#e9ebee");
  /** A switch's or a box's state: its own aria-checked / aria-pressed, a checkbox's `checked`,
   * data-on, .on, else the nearest [aria-checked] around it (a row that toggles whole). */
  function checkedOf(el) {
    const a = el.getAttribute("aria-checked") ?? el.getAttribute("aria-pressed");
    if (a !== null) return a === "true";
    if (el.type === "checkbox" || el.type === "radio") return !!el.checked;
    if (el.dataset.on !== undefined) return el.dataset.on === "1";
    if (el.classList.contains("on")) return true;
    const o = el.parentElement && el.parentElement.closest("[aria-checked]");
    return o ? o.getAttribute("aria-checked") === "true" : false;
  }
  const offOf = (el) => !!(el.disabled || el.getAttribute("aria-disabled") === "true" || el.closest(".dis, [aria-disabled=true]"));
  /** A spark's numbers, read once per change of its attributes: values (commas, semicolons or
   * spaces between them, negatives too), spans "a-b:tone" ("!" a wait), the domain and now. */
  const NUM = "-?(?:\\d+\\.?\\d*|\\.\\d+)(?:[eE][-+]?\\d+)?";
  const SPAN_RE = new RegExp(`(${NUM})\\s*-\\s*(${NUM})(?:\\s*:\\s*([A-Za-z]+!?))?`, "g"), DOMAIN_RE = new RegExp(`^\\s*(${NUM})\\s*-\\s*(${NUM})`);
  function sparkOf(el) {
    const d = el.dataset, key = (d.values ?? "") + "|" + (d.spans ?? "\u0000") + "|" + (d.domain ?? "") + "|" + (d.now ?? "");
    let c = el._hsk;
    if (c && c.key === key) return c;
    const values = d.values ? d.values.split(/[\s,;]+/).filter(Boolean).map(Number).filter(Number.isFinite) : [];
    const dm = d.domain ? d.domain.match(DOMAIN_RE) : null;
    const d0 = dm ? +dm[1] : 0, d1r = dm ? +dm[2] : 1, d1 = d1r === d0 ? d0 + 1 : d1r;
    const spans = [];
    if (d.spans) for (const m of d.spans.matchAll(SPAN_RE)) { const t = m[3] || ""; spans.push([+m[1], +m[2], t.replace("!", "") || "ink", t.endsWith("!")]); }
    const nw = d.now !== undefined && d.now !== "" ? +d.now : NaN;
    c = el._hsk = { key, values, d0, d1, spans, now: nw, line: d.spans !== undefined || (Number.isFinite(nw) && !!d.domain) };
    return c;
  }
  const ROOT_Z = { side: 10, page: 20, panel: 40, window: 60, dialog: 80, menu: 90, tip: 100 };
  // A popup (a menu, a tooltip): its glass is whole from its first frame, never drawn in over the
  // road while its words already show; only its entrance's light (the rim drawn round, the frontier
  // sweeping across) still comes in. It fades in as it opens (popIn) and out as it closes (ghost).
  const POPUP = "[data-hroot=menu], [data-hroot=tip]";
  const DIALOG = "[data-hroot=dialog]";
  const POP_IN = 0.12, POP_OUT = 0.16;
  // Popup roots first seen by this scan: they fade in once it is done.
  const popping = new Set();
  // An element whose own root carries data-hwhole (the terminal panel's: its tab row, panes, a tab's
  // terminal, chat or empty box, the columns) has no entrance: no rim drawn round, no sweep, no fade
  // in, no data-delay; it stands whole from its first frame, every time it comes (the user's word,
  // 2026-11-30: the entrance tires the eyes there). A menu, a tooltip, a popover, a window or a dialog
  // the panel opens is a root of its own and still comes in; so do hover, press and the lock.
  const wholeRoot = (el) => { const r = el.closest("[data-hroot]"); return !!r && r.dataset.hwhole !== undefined; };
  // Under data-hsteady (a list that makes its rows as they scroll into sight, Posta's) an element
  // stands whole too, unless a root of its own (a menu) stands between them.
  const steady = (el) => { const s = el.closest("[data-hsteady]"); if (!s) return false; const r = el.closest("[data-hroot]"); return !r || r.contains(s); };
  function make(el) {
    const pop = el.closest(POPUP);
    // Under Performans a dialog fades in as a popup does, glass and words together (its own CSS
    // opening is off there: styles/hud.css), its rim drawn whole.
    const comes = pop || (lite ? el.closest(DIALOG) : null);
    if (comes && !comes._hIn) {
      comes._hIn = true;
      if (fadesOn() && !FREEZE) popping.add(comes);
      else if (comes._hA === 0) { delete comes._hA; comes.style.removeProperty("opacity"); } // held by heard, then stilled
    }
    // A closed popup's copy, fading out where it was, stands as it was: no entrance again.
    const whole = FREEZE || wholeRoot(el) || steady(el) || !!(pop && pop._hGhost);
    // A window's own glass (a root that is its pane: Files, the mail composer, the terminal's find
    // and send) comes whole with the window, as a popup's does (the user's word, 2026-12-11: the blur
    // came late); its rim still sweeps round.
    return { el, kind: el.dataset.h, pop: !!pop, win: el.dataset.hroot === "window", r: { x: 0, y: 0, w: 0, h: 0 }, hover: 0, press: 0, charge: 0, flash: 0, sweep: 1, foc: 0, born: whole ? -1e4 : time + (+el.dataset.delay || 0), v: null, vv: 0, g: null, gv: 0, lock: null, turn: 0, scanT: 1, phase: FREEZE ? (++seq * 0.6180339) % 1 : Math.random(), scrollers: null, rows: null, _g: -1 };
  }
  function scan() {
    needScan = false;
    redone.clear();
    kept.clear();
    const all = restyleAll;
    if (restyleAll) { facts.clear(); restyleAll = false; }
    const els = document.querySelectorAll("[data-h]");
    const next = [];
    const seen = new Set();
    for (const el of els) {
      if (!KINDS.has(el.dataset.h)) continue;
      let it = S.get(el);
      // An element whose kind changed (a list's card turned row, a board's columns turned lanes) is
      // made again as its new kind.
      if (!it || it.kind !== el.dataset.h) { const was = it; it = make(el); if (was) { it.born = was.born; it.phase = was.phase; } S.set(el, it); }
      seen.add(el);
      // Where an item stands among its ancestors (its root, sheet, list, clip and scrollers) is read
      // again only when it is new or something at it or above it changed since the last scan.
      if (all || it.scanned !== true || !holds(el)) {
        it.root = el.closest("[data-hroot]");
        it.content = el.closest("[data-hcontent]");
        // Under data-hfade (a box the page fades in or out with CSS: the terminal panel's empty box
        // as it leaves, a tab's view as it comes) the kit's marks take that box's opacity, so they
        // come and go with its words. Never across a root of their own: one lifted into the top
        // layer stands out of the box's opacity.
        const fe = el.closest("[data-hfade]");
        it.fadeEl = fe && (!it.root || it.root.contains(fe)) ? fe : null;
        it.sheetEl = it.kind === "sheet" || it.kind === "pane" ? el : el.parentElement && el.parentElement.closest("[data-h=sheet],[data-h=pane]");
        it.inSheet = it.kind === "sheet" || it.kind === "pane" ? (el.parentElement && el.parentElement.closest("[data-h=sheet],[data-h=pane]")) || null : null;
        it.clipEl = clipOf(el, it.root);
        it.cutBy = it.clipEl ? cutters(el, it.clipEl, it.root) : null;
        it.listEl = (it.kind === "row" || it.kind === "card") && el.parentElement ? el.parentElement.closest("[data-h=list]") : null;
        placeOf(it);
        it.scanned = true;
      }
      it.rows = null;
      it._g = -1;
      if (it.kind === "spark") {
        const f = factOf(el);
        if (f.abs === undefined) { const ps = getComputedStyle(el).position; f.abs = ps === "absolute" || ps === "fixed"; }
        if (el.classList.contains("h-abs") !== f.abs) { el.classList.toggle("h-abs", f.abs); note(el, "class"); }
      }
      next.push(it);
    }
    for (const el of [...S.keys()]) if (!seen.has(el)) S.delete(el);
    // What was read of elements no longer in the page goes with them.
    for (const n of facts.keys()) if (!n.isConnected) facts.delete(n);
    restyled.clear();
    redone.clear();
    kept.clear();
    holeSet = null;
    // Every box the kit's elements scroll with, where it stood.
    boxes = new Map();
    for (const it of next) for (const b of it.scrollers) if (!boxes.has(b)) boxes.set(b, [b.scrollLeft, b.scrollTop, b.closest("[data-hcontent]")]);
    // Each list's rows, in order, for its selection light.
    for (const it of next) if (it.listEl) { const l = S.get(it.listEl); if (l) (l.rows || (l.rows = [])).push(it); }
    scanGen++;
    attrGen++;
    const rs = new Set(next.map((it) => it.root).filter(Boolean));
    stack([...document.querySelectorAll("[data-hroot][data-modal]")].filter(isModal));
    roots = [...rs].sort((a, b) => zOf(a) - zOf(b));
    // Every root of the page, those with no kit element too (a page not ported yet), for the modal dim.
    allRoots = [...new Set([...roots, ...document.querySelectorAll("[data-hroot]")])];
    const order = new Map(roots.map((r, i) => [r, i]));
    items = next.map((it, i) => [it, i]).sort((a, b) => (order.get(a[0].root) ?? -1) - (order.get(b[0].root) ?? -1) || a[1] - b[1]).map((x) => x[0]);
    needMeasure = true;
    // A popup that came: its words and glass fade in together, from this frame on (before it is
    // painted: the scan runs in the frame that first shows it).
    for (const r of popping) if (r.isConnected) { r._hA = 0; fade(r, 1, POP_IN); }
    popping.clear();
  }
  /* What an element's own style says of it (whether it clips, whether it scrolls, whether it stands
     out of the flow), read once and kept from scan to scan. It is read again only where it may have
     changed: at an element whose class, style or attributes changed since, or that came into the page
     (restyled, from the page's changes), and everywhere below it; at an element whose children changed,
     for itself; everywhere after a resize or a change on <html> or in the style sheets (restyleAll).
     No rule of the app's style sheets that sets an overflow or a position hangs on a sibling or on
     what an element holds, so what comes beside an element leaves it as it was. */
  const facts = new Map(); // element → { clip, box, abs }, as far as read
  const restyled = new Set();
  let restyleAll = false;
  // Per scan: whether what was read of an element still holds (nothing at it or above it restyled),
  // and the elements read again in it.
  const kept = new Map(), redone = new Set();
  function holds(n) {
    let v = kept.get(n);
    if (v === undefined) { const up = n.parentElement; v = !restyled.has(n) && (!up || holds(up)); kept.set(n, v); }
    return v;
  }
  function factOf(n) {
    let f = facts.get(n);
    if (!f || (!redone.has(n) && !holds(n))) { f = {}; facts.set(n, f); redone.add(n); }
    return f;
  }
  // Whether an element is a box that scrolls (its overflow lets it).
  function scrollsBox(n) {
    const f = factOf(n);
    if (f.box === undefined) { const cs = getComputedStyle(n), ox = cs.overflowX, oy = cs.overflowY; f.box = (ox !== "visible" && ox !== "clip") || (oy !== "visible" && oy !== "clip"); }
    return f.box;
  }
  /** The boxes an element may move with when they scroll: its ancestors that scroll, up to the body
   * (one that stays put, sticky or fixed, is read again all the same and found where it was). */
  function placeOf(it) {
    const out = [];
    for (let n = it.el.parentElement; n && n !== document.body && n !== document.documentElement; n = n.parentElement) if (scrollsBox(n)) out.push(n);
    it.scrollers = out;
  }
  /** What cuts an element off: the nearest ancestor below its root, or the root itself, with
   * data-hclip or an overflow that isn't visible. A root is cut by nothing round it: one that is a
   * sheet too (the sidebar, the panel: data-hroot and data-h on one element) is never cut by the
   * window's own boxes. */
  function clipOf(el, root) {
    // The top layer (an open modal <dialog>, a shown popover) is clipped by none of its ancestors: an
    // element in it stops the walk, after its own overflow.
    if (topLayer(el) || el === root) return null;
    for (let n = el.parentElement; n && n !== document.body; n = n.parentElement) {
      const f = factOf(n);
      if (f.clip === undefined) { const cs = getComputedStyle(n); f.clip = cs.overflowX !== "visible" || cs.overflowY !== "visible"; }
      if (f.clip || n.hasAttribute("data-hclip")) return n;
      if (n === root || topLayer(n)) break;
    }
    return null;
  }
  /** The boxes round the one that cuts an element off (`first`) that cut it too, up to its root: the
   * board's own body round a column's, scrolled sideways. Null for none, as nearly always. One the
   * page cuts nothing with (a positioned element held by a box further out) is left out. */
  function cutters(el, first, root) {
    let out = null, past = false, held = 0; // held: 1 an absolute box's own, 2 a fixed one's
    for (let n = el; n && n !== document.body; n = n.parentElement) {
      const f = factOf(n);
      if (f.pos === undefined) {
        const cs = getComputedStyle(n);
        f.pos = cs.position;
        f.cutX = cs.overflowX !== "visible";
        f.cutY = cs.overflowY !== "visible";
      }
      if (held === 1 && f.pos !== "static") held = 0;
      if (past && !held && (f.cutX || f.cutY)) (out || (out = [])).push(n);
      if (n === first) past = true;
      if (f.pos === "fixed") held = 2;
      else if (f.pos === "absolute" && held !== 2) held = 1;
      if (n === root || topLayer(n)) break;
    }
    return out;
  }
  // Where such a box cuts, read once for all it holds in a pass over the items: only on the sides it
  // hides something past, so what lies flush with an edge of it keeps its light whole.
  const cuts = new Map();
  function cutOf(n) {
    let c = cuts.get(n);
    if (!c) {
      // As the last scan read it (cutters): asked outside a scan, factOf would drop what it read.
      const b = n.getBoundingClientRect(), f = facts.get(n) || {};
      c = [f.cutX && n.scrollLeft > 0 ? b.left : -1e5, f.cutY && n.scrollTop > 0 ? b.top : -1e5, f.cutX && n.scrollLeft + n.clientWidth < n.scrollWidth - 1 ? b.right : 1e5, f.cutY && n.scrollTop + n.clientHeight < n.scrollHeight - 1 ? b.bottom : 1e5];
      cuts.set(n, c);
    }
    return c;
  }
  const zOf = (root) => (root ? (root._hZ ?? +root.dataset.z) || ROOT_Z[root.dataset.hroot] || 20 : 0);
  function measure(followed = false) {
    if (!followed) follows();
    needMeasure = false;
    textChanged = false;
    wordsAgain();
    scrolled.clear();
    turned.clear();
    cuts.clear();
    for (const it of items) place(it);
    shapes();
    holes();
  }
  /** While only transforms run that move the kit's elements (a dialog's entrance, a sheet's slide):
   * what lies in what they move is read again, with what lies in the boxes that scrolled and on the
   * sheets that turn. A transform moves nothing round it, so everything else keeps the box it has. */
  function measureMoved() {
    if (follows()) { measure(true); return; }
    textChanged = false;
    cuts.clear();
    wordsAgain();
    for (const it of items) {
      let go = false;
      for (const e of moverEls) if (e.contains(it.el)) { go = true; break; }
      if (!go && scrolled.size) for (const b of it.scrollers) if (scrolled.has(b)) { go = true; break; }
      if (!go && turned.size) for (const t of turned) if (t !== it.el && t.contains(it.el)) { go = true; break; }
      if (go) place(it);
    }
    scrolled.clear();
    turned.clear();
    shapes();
    holes();
  }
  /** Whether the page hides an element with CSS visibility, its own or an ancestor's: it keeps its box
   * but nothing of it is seen (the floating terminal card minimised into the sidebar, TerminalPanel's
   * `tucked`), so the kit draws none of it and it makes no hole in the roots under it. */
  const unseen = (el) => getComputedStyle(el).visibility !== "visible";
  /** One element's box, its clip's and what hangs on it (a list's clip, a seg's selected child). */
  function place(it) {
    // A contained chat turn keeps its DOM; reading a skipped child would wake its layout.
    if (it.content && it.el.checkVisibility && !it.el.checkVisibility({ contentVisibilityAuto: true })) { it.shown = false; return; }
    {
      const b = it.el.getBoundingClientRect();
      it.r.x = b.left; it.r.y = b.top; it.r.w = b.width; it.r.h = b.height;
      if (it.clipEl) {
        const ce = it.clipEl, c = ce.getBoundingClientRect();
        it.clip = [c.left, c.top, c.right, c.bottom];
        // A box that only clips (an overflow, no data-hclip) softens its top or its foot only where
        // it hides something past it: one that hugs what it holds (the chat's pinned card, flush
        // with its scroller) keeps that card's lines whole. The soft band moves out of the box.
        if (!ce.hasAttribute("data-hclip")) {
          if (ce.scrollTop <= 0) it.clip[1] -= 10;
          if (ce.scrollTop + ce.clientHeight >= ce.scrollHeight - 1) it.clip[3] += 12;
        }
        if (it.cutBy) for (const n of it.cutBy) {
          const o = cutOf(n), k = it.clip;
          it.clip = [Math.max(k[0], o[0]), Math.max(k[1], o[1]), Math.min(k[2], o[2]), Math.min(k[3], o[3])];
        }
      } else it.clip = null;
      // A dialog on its way to a new size (data-growing: lib/slide's useGrow, the Overview's call)
      // has what it will hold laid out past its edges already: nothing of it is drawn out there.
      if (it.root && it.root !== it.el && it.root.dataset.growing !== undefined && it.root.dataset.hroot === "dialog") {
        const g = it.root.getBoundingClientRect(), c = it.clip;
        it.clip = c ? [Math.max(c[0], g.left), Math.max(c[1], g.top), Math.min(c[2], g.right), Math.min(c[3], g.bottom)] : [g.left, g.top, g.right, g.bottom];
      }
      // A list's own data-hclip clips its selection light along the way it scrolls (a row of tabs
      // across, a long list down); one that doesn't scroll keeps its light whole.
      it.lockClip = it.clip;
      if (it.kind === "list" && it.el.hasAttribute("data-hclip")) {
        const el = it.el, across = el.scrollWidth > el.clientWidth + 1, down = el.scrollHeight > el.clientHeight + 1;
        if (across || down) {
          const own = [across ? b.left : -1e5, down ? b.top : -1e5, across ? b.right : 1e5, down ? b.bottom : 1e5], c = it.clip;
          it.lockClip = c ? [Math.max(c[0], own[0]), Math.max(c[1], own[1]), Math.min(c[2], own[2]), Math.min(c[3], own[3])] : own;
        }
      }
      it.shown = b.width > 0.5 && b.height > 0.5 && it.el.isConnected && !(it.clip && (b.bottom < it.clip[1] || b.top > it.clip[3])) && !unseen(it.el);
      if (it.kind === "seg") {
        // data-multi: any number of its choices are on (a job's weekdays), each with its own plate.
        if (it.el.dataset.multi !== undefined) {
          const was = it.plates;
          it.plates = [...it.el.children].map((el) => { const q = el.getBoundingClientRect(), old = was && was.find((p) => p.el === el); return { el, x: q.left, w: q.width, k: old ? old.k : undefined }; });
        } else it.plates = null;
        const sel = segSel(it);
        if (sel) { const q = sel.getBoundingClientRect(); it.selR = { x: q.left, w: q.width }; it.selEl = sel; } else { it.selR = null; it.selEl = null; }
      }
    }
  }
  /** After a scroll: only what lies in the boxes that scrolled is read again; everything when a
   * popup that follows its frame moved (true then). */
  function placeScrolled() {
    if (follows()) { measure(true); return true; }
    cuts.clear();
    for (const it of items) {
      const sc = it.scrollers;
      if (!sc) continue;
      for (let i = 0; i < sc.length; i++) if (scrolled.has(sc[i])) { place(it); break; }
    }
    scrolled.clear();
    return false;
  }
  /** While a sheet turns, its words are scaled (the fold's scaleX on its children) and so are the
   * boxes of what lies on it: those are read again each frame, as the canvas's kit hears its own
   * fold's writes and measures, so its frames and plates turn with the words. The fold's writes ask
   * for no measure (note): only that sheet's are read, the rest of the page stays as it was. */
  function placeTurned() {
    cuts.clear();
    for (const it of items) for (const s of turned) if (s !== it.el && s.contains(it.el)) { place(it); break; }
    turned.clear();
  }
  // What follows the kit's boxes (lib/hud/follow, a lifted popup put where its frame is): told in
  // each frame that reads them again, before they are read, so a popup it moved is read where it
  // went, in the same frame. Its own writes are taken at once: they ask for no measure next frame.
  const onPlaced = new Set();
  function follows() {
    if (!onPlaced.size) return false;
    for (const f of onPlaced) { try { f(); } catch (e) { console.error(e); } }
    const recs = mo.takeRecords();
    return recs.length > 0 && heard(recs, true);
  }
  /* A sheet's shape (revisions 1 and 2): a sheet inside another is plain (no rise, its cuts kept);
     one with another right above it (the same root and sheet, across a good part of its width, its
     bottom at most 48 px over this top) is stacked: a level top, its cuts kept. data-plain and data-top
     ("flat" or "slope") say so outright. The kit adds .h-flat to both, for the CSS glass. */
  function shapes() {
    const sh = items.filter((it) => (it.kind === "sheet" || it.kind === "pane") && it.shown);
    above.clear();
    for (const it of sh) {
      const d = it.el.dataset;
      it.plain = d.plain !== undefined ? d.plain !== "0" : !!it.inSheet;
      let st = false;
      if (d.top === "flat") st = true;
      else if (d.top !== "slope" && !it.plain) {
        const a = it.r;
        for (const q of sh) {
          if (q === it || q.root !== it.root || q.inSheet !== it.inSheet) continue;
          const b = q.r, gap = a.y - (b.y + b.h), over = Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x);
          if (gap >= -4 && gap <= 48 && over > 0.3 * Math.min(a.w, b.w)) { st = true; break; }
        }
      }
      it.stacked = st;
      const flat = it.plain || st;
      if (it.el.classList.contains("h-flat") !== flat) { it.el.classList.toggle("h-flat", flat); note(it.el, "class"); }
      // A rising top: capped by the room the words and controls right above it leave.
      it.riseCap = 40;
      const bend = d.bend === "left" ? -1 : d.bend === "none" || it.kind === "pane" ? 0 : 1;
      if (!flat && bend && it.root && (d.edge === undefined || d.edge.includes("t"))) {
        const a = it.r;
        let obs = above.get(it.root);
        if (!obs) { obs = aboveOf(it.root, sh); above.set(it.root, obs); }
        for (const q of obs) {
          if (q.el === it.el || q.bottom > a.y + 2 || q.bottom < a.y - 48 || q.right <= a.x || q.left >= a.x + a.w) continue;
          const xo = bend > 0 ? Math.min(q.right, a.x + a.w) : Math.max(q.left, a.x);
          const uo = bend > 0 ? (xo - a.x) / a.w : (a.x + a.w - xo) / a.w;
          if (uo > 0.001) it.riseCap = Math.min(it.riseCap, Math.max(0, a.y - q.bottom - 4) / uo);
        }
      }
    }
  }
  /** What stands in a root outside its sheets: its words and controls (wordsOf) and its sheets themselves. */
  const above = new Map();
  function aboveOf(root, sh) {
    const out = wordsOf(root).slice();
    for (const q of sh) if (q.root === root && !q.inSheet) out.push({ left: q.r.x, right: q.r.x + q.r.w, bottom: q.r.y + q.r.h, el: q.el });
    return out;
  }
  /* A root's words (each text's box) and controls (any other data-h element, a button, a field, an
     icon, whole), kept with the root's box as they were read: read again only when they may have
     moved (wordsAgain). */
  const words = new Map(); // root → { list, box }
  // What may have moved words since the last measure: where the page changed (its records, words
  // changed in place), what scrolled or turned; every root's words after what no change tells (a
  // resize, the fonts, an animation's end, KIT.dirty, KIT.touch).
  const touched = new Set();
  let wordsAll = true;
  // Words changed in place (a record of the text, not of the elements), since the last measure: a
  // frame that reads only what transforms move reads everything then, as the text may push it.
  let textChanged = false;
  // What a size, a place or a transform animated at the last measure: words read while it ran are
  // read again once it stopped, where it came to rest.
  let geoWas = [];
  function wordsOf(root) {
    let w = words.get(root);
    if (w) return w.list;
    const out = [];
    const tw = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, { acceptNode: (n) => {
      if (n.nodeType === 1) {
        const k = n.dataset ? n.dataset.h : undefined;
        if (k === "sheet" || k === "pane") return NodeFilter.FILTER_REJECT;
        if (k || n.tagName === "svg" || n.tagName === "BUTTON" || n.tagName === "INPUT" || n.tagName === "IMG" || n.tagName === "SELECT") {
          const q = n.getBoundingClientRect();
          if (q.width && q.height) out.push({ left: q.left, right: q.right, bottom: q.bottom, el: n });
          return NodeFilter.FILTER_REJECT;
        }
        return NodeFilter.FILTER_SKIP;
      }
      return n.nodeValue.trim() ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_SKIP;
    } });
    const rg = document.createRange();
    for (let n = tw.nextNode(); n; n = tw.nextNode()) { rg.selectNodeContents(n); const q = rg.getBoundingClientRect(); if (q.width) out.push({ left: q.left, right: q.right, bottom: q.bottom, el: null }); }
    const b = root.getBoundingClientRect();
    words.set(root, { list: out, box: [b.left, b.top, b.width, b.height] });
    return out;
  }
  /** Before a measure: the words of a root are let go when the page changed in it or round it, when
   * something moves in it (a running transition or animation of a size, a place or a transform, a
   * spinner's too), or when the root itself moved or changed size. Words lie inside their root, laid
   * out by it alone: a root with none of these has them where they were. */
  function wordsAgain() {
    if (wordsAll) { words.clear(); touched.clear(); wordsAll = false; geoWas = []; if (document.getAnimations) for (const a of document.getAnimations()) if (a.playState === "running" && judge(a).geo) geoWas.push(a.effect.target); return; }
    const run = [];
    if (document.getAnimations) for (const a of document.getAnimations()) if (a.playState === "running" && judge(a).geo) run.push(a.effect.target);
    for (const e of geoWas) touched.add(e);
    for (const e of run) touched.add(e);
    geoWas = run;
    if (!words.size) { touched.clear(); return; }
    for (const [r, w] of words) {
      let go = !r.isConnected;
      if (!go) { const b = r.getBoundingClientRect(); go = b.left !== w.box[0] || b.top !== w.box[1] || b.width !== w.box[2] || b.height !== w.box[3]; }
      if (!go) for (const t of touched) if (r.contains(t) || t.contains(r)) { go = true; break; }
      if (go) words.delete(r);
    }
    touched.clear();
  }

  /* ---------- the words of a lower layer, masked where a higher pane stands ---------- */

  // The docked panel too, while it is open: the app's page lies on under it, its sheets keeping their
  // height, so the page's words are masked where the panel stands.
  const OCCLUDE = new Set(["window", "dialog", "menu", "tip", "panel"]);
  // The top layer (an open modal <dialog>, a shown popover) is drawn out of its ancestors' opacity and
  // mask, so a root holding one in its DOM may be masked and dimmed all the same.
  const topLayer = (n) => { for (const q of [":modal", ":popover-open"]) { try { if (n.matches(q)) return true; } catch { /* an engine without it */ } } return false; };
  const meets = (a, b) => a.right > b.left && a.left < b.right && a.bottom > b.top && a.top < b.bottom;
  // A pane's hole, and that of a field that is a root of its own, has its corners cut as its glass
  // has (a flat pane's data-cut, tl tr br bl, 8 each without one): what lies under a cut corner (a mail's white page under the composer) stays drawn
  // there, rather than a square of the canvas's dark showing past the pane's edge.
  const holeCut = (r) => {
    // A button that is a root of its own (the chat's way to its end): its plate's cut, top left and
    // bottom right (5 without a data-cut), so no square corner of the hole shows past the plate.
    if (r.dataset.h === "btn") { const c = Math.max(0, +(r.dataset.cut || 5) || 0); return [c, 0, c, 0]; }
    if (r.dataset.h !== "pane" && r.dataset.h !== "field") return [0, 0, 0, 0];
    const v = r.dataset.cut ? r.dataset.cut.trim().split(/\s+/).map((n) => Math.max(0, +n || 0)) : [8, 8, 8, 8];
    while (v.length < 4) v.push(v[v.length - 1] ?? 0);
    return v.slice(0, 4);
  };
  /** A hole's mask layers (each an image, its place in the root and its size): the pane's box, its cut
   * corners taken off. Gradients alone, no picture: WebKit draws nothing of an element while a picture
   * of its mask is still to load, and a picture (an SVG of the hole's polygon, each size a new one, let
   * go when memory is short) left the sidebar's words and the projects' rows gone until something drew
   * them again. A cut box is two columns of three pieces that never overlap, so a fading hole's alpha
   * adds up to its own: in each, its top corner, the middle and its bottom corner, a corner being a
   * gradient whose line cuts it off. */
  const holeLayers = (p, b) => {
    const ink = p.a >= 1 ? "#000" : `rgba(0,0,0,${p.a})`;
    const x = Math.round(p.b.left - b.left), y = Math.round(p.b.top - b.top), w = Math.round(p.b.width), h = Math.round(p.b.height);
    const plain = `linear-gradient(${ink} 0 0)`;
    const [tl, tr, br, bl] = p.cut;
    const left = Math.max(tl, bl), right = Math.max(tr, br);
    // A cut box that can't be one (cuts past its sides): its box whole, as no polygon draws it either.
    if ((!left && !right) || left + right > w || tl + bl > h || tr + br > h) return [{ img: plain, x, y, w, h }];
    // The corner's line where its gradient reaches the cut (c px along both edges): halfway through a
    // pixel's soft edge, as a drawn polygon's.
    const corner = (deg, c) => `linear-gradient(${deg}deg, transparent ${(c / Math.SQRT2 - 0.5).toFixed(2)}px, ${ink} ${(c / Math.SQRT2 + 0.5).toFixed(2)}px)`;
    const wl = Math.min(Math.max(Math.ceil(w / 2), left), w - right), out = [];
    const column = (cx, cw, top, bottom, topDeg, bottomDeg) => {
      if (cw <= 0) return;
      if (top) out.push({ img: corner(topDeg, top), x: cx, y, w: cw, h: top });
      if (h - top - bottom > 0) out.push({ img: plain, x: cx, y: y + top, w: cw, h: h - top - bottom });
      if (bottom) out.push({ img: corner(bottomDeg, bottom), x: cx, y: y + h - bottom, w: cw, h: bottom });
    };
    column(x, wl, tl, bl, 135, 45);
    column(x + wl, w - wl, tr, br, 225, 315);
    return out;
  };
  // The page's roots, and the roots and lifted elements in each, as holes() last found them: found
  // again only when elements came or went or a root was made (heard, scan). Their boxes are read each time.
  let holeSet = null;
  function holes() {
    if (!holeSet) { const rs = [...document.querySelectorAll("[data-hroot]")]; holeSet = { rs, lifted: new Map(rs.map((r) => [r, [...r.querySelectorAll("[data-hroot], [data-hlift]")]])) }; }
    const all = holeSet.rs.slice();
    // A pane on its way out (root._hLeave: the shell's fadeRoot to 0) has a hole as strong as it is
    // (its _hA, in 20 steps): a closing dialog's words go as the words under it come back. Any other
    // pane, dimmed under a modal too, keeps its full hole. So does a popup fading in once the scan has
    // it (_hIn): its glass is whole from that frame, and its fade in asks for no holes() again (only
    // one held unseen by heard, not scanned yet, has none).
    const panes = all.filter((r) => (OCCLUDE.has(r.dataset.hroot) || r.dataset.float === "1") && !r.hidden && !unseen(r)).map((r) => ({ r, z: zOf(r), b: r.getBoundingClientRect(), a: r._hLeave ? Math.round(clamp(r._hA ?? 1) * 20) / 20 : r._hIn || (r._hA ?? 1) > 0.05 ? 1 : 0, cut: holeCut(r) })).filter((p) => p.b.width > 1 && p.b.height > 1 && p.a > 0);
    const ink = document.getElementById("road-ink");
    if (ink) all.push(ink);
    for (const r of all) {
      if (r.dataset.nomask) continue;
      const z = r === ink ? 5 : zOf(r), b = r.getBoundingClientRect();
      // A mask cuts the whole subtree: a pane the root holds in its own DOM (a menu root inside a page)
      // is never a hole of it, nor a pane that a root or a `data-hlift` element of its own (a popover,
      // a drag's ghost) lies over, which the hole would cut.
      const lifted = r === ink ? [] : holeSet.lifted.get(r).filter((n) => !n.hidden).map((n) => ({ n, z: n.dataset.hroot ? zOf(n) : Infinity, b: n.getBoundingClientRect() })).filter((l) => l.b.width > 0 && l.b.height > 0);
      const over = panes.filter((p) => p.z > z && meets(p.b, b) && !(r.contains(p.r) && !topLayer(p.r)) && !lifted.some((l) => l.n !== p.r && l.z > p.z && !topLayer(l.n) && meets(l.b, p.b)));
      const key = over.map((p) => [p.b.left - b.left, p.b.top - b.top, p.b.width, p.b.height].map(Math.round).join(",") + "@" + p.a + "/" + p.cut.join(" ")).join(";");
      if (r._holes === key) continue;
      r._holes = key;
      if (!over.length) { for (const k of ["mask-image", "-webkit-mask-image", "mask-position", "-webkit-mask-position", "mask-size", "-webkit-mask-size", "mask-repeat", "-webkit-mask-repeat", "mask-composite", "-webkit-mask-composite"]) r.style.removeProperty(k); note(r, "style"); continue; }
      const layers = over.flatMap((p) => holeLayers(p, b));
      const img = ["linear-gradient(#000 0 0)", ...layers.map((l) => l.img)].join(",");
      const pos = ["0 0", ...layers.map((l) => `${l.x}px ${l.y}px`)].join(",");
      const size = ["100% 100%", ...layers.map((l) => `${l.w}px ${l.h}px`)].join(",");
      r.style.setProperty("-webkit-mask-image", img);
      r.style.setProperty("-webkit-mask-position", pos);
      r.style.setProperty("-webkit-mask-size", size);
      r.style.setProperty("-webkit-mask-repeat", "no-repeat");
      r.style.setProperty("-webkit-mask-composite", ["source-out", ...layers.map(() => "source-over")].join(","));
      r.style.setProperty("mask-image", img);
      r.style.setProperty("mask-position", pos);
      r.style.setProperty("mask-size", size);
      r.style.setProperty("mask-repeat", "no-repeat");
      r.style.setProperty("mask-composite", ["subtract", ...layers.map(() => "add")].join(","));
      note(r, "style");
    }
  }

  /* ---------- what answers the pointer and the keys ---------- */

  function chain(n) { const out = []; for (; n && n !== document; n = n.parentElement) if (n.dataset && n.dataset.h) out.push(n); return out; }
  // What lights when pointed at is what a click acts on, never the plate round it: a card or a row
  // only when it is pressed itself (a control by its tag, its role or its tabindex; data-press names
  // one that has none of them), a box to type in only without buttons in it, a seg never (its
  // choices light). What holds controls of its own lights still, no light crossing it, and nothing
  // crosses twice while the pointer moves about inside it.
  const PRESSED = "button, a[href], label, summary, [tabindex], [data-press], [role=button], [role=option], [role=tab], [role=radio], [role=checkbox], [role=treeitem], [role^=menuitem]";
  const BUTTONS = "button, a[href], select, [role=button], [data-h=btn], [data-h=seg]";
  const CONTROLS = BUTTONS + ", input, textarea, [data-h=switch], [data-h=check], [data-h=field]";
  const lights = (n) => {
    const k = n.dataset.h;
    if (k === "row" || k === "card") return n.matches(PRESSED);
    return k === "field" ? !n.querySelector(BUTTONS) : k !== "seg";
  };
  addEventListener("pointerover", (e) => {
    const was = new Set(hover);
    hover.clear();
    for (const n of chain(e.target)) {
      if (!lights(n)) continue;
      hover.add(n);
      const it = S.get(n);
      if (it && !was.has(n) && it.sweep >= 1 && !n.querySelector(CONTROLS)) it.sweep = 0;
    }
    dirty = 3;
  }, true);
  document.addEventListener("pointerleave", () => { hover.clear(); pointer.x = pointer.y = 0; dirty = 3; });
  addEventListener("pointermove", (e) => {
    const L = host ? host.lens() : { x: 0, y: 0, w: W, h: H };
    pointer.x = clamp(((e.clientX - L.x) / L.w) * 2 - 1, -1, 1); pointer.y = clamp(((e.clientY - L.y) / L.h) * 2 - 1, -1, 1);
    pointer.cx = e.clientX; pointer.cy = e.clientY; dirty = 3;
  }, { passive: true });
  addEventListener("pointerdown", (e) => {
    const n = e.target.closest && e.target.closest("[data-h=btn]"), it = n && S.get(n);
    if (!it || e.button) return;
    it.down = true;
    if (n.dataset.hold !== undefined && !n.disabled) { it.charging = true; it.release = false; try { n.setPointerCapture(e.pointerId); } catch (x) { /* none */ } }
    dirty = 3;
  }, true);
  addEventListener("pointerup", (e) => {
    for (const it of items) {
      if (!it.down) continue;
      it.down = false;
      if (it.charging) {
        const r = it.el.getBoundingClientRect();
        const inside = e.clientX >= r.left - 4 && e.clientX <= r.right + 4 && e.clientY >= r.top - 4 && e.clientY <= r.bottom + 4;
        if (inside) it.release = true; else it.charging = false;
      }
    }
    dirty = 3;
  }, true);
  addEventListener("pointercancel", () => { for (const it of items) { it.down = false; it.charging = false; } });
  addEventListener("click", (e) => {
    const n = e.target.closest && e.target.closest("[data-h=btn]"), it = n && S.get(n);
    if (!it) return;
    if (n.dataset.hold !== undefined) {
      // A key's press charges it quickly; a pointer's hold has charged it already.
      if (e.detail === 0 && !it.charging) { it.charging = true; it.release = true; }
      return;
    }
    it.flash = 1; dirty = 3;
  }, true);
  const focusShown = (a) => !!a && a.nodeType === 1 && (a.matches(":focus-visible") || a.matches("input, textarea, select, [contenteditable]:not([contenteditable=false])"));
  const refocus = () => { focus.clear(); const a = document.activeElement; if (focusShown(a)) for (const n of chain(a)) focus.add(n); dirty = 3; kick(); };
  addEventListener("focusin", refocus);
  addEventListener("focusout", () => { setTimeout(refocus, 0); });
  // A box or a switch that is an <input> changes its checked state without an attribute.
  for (const ev of ["change", "input"]) addEventListener(ev, () => { dirty = 3; attrGen++; }, true);
  // Whatever the kit heard asks for a frame: of the road while it draws, else of the CSS glass.
  for (const ev of ["pointerover", "pointermove", "pointerdown", "pointerup", "pointercancel", "click", "resize", "transitionrun", "transitionend", "animationstart", "animationend", "change", "input", "keydown"]) addEventListener(ev, () => queueMicrotask(kick), { capture: true, passive: true });
  document.addEventListener("pointerleave", () => queueMicrotask(kick));
  // A box that scrolled: what lies in it is read again next frame, and once more, whole, when the
  // scrolling has stopped a moment (a sheet's shape against what stands above it).
  let settle = 0;
  // A box nothing of the kit's scrolls with (a terminal's rows as its output runs) asks for nothing.
  addEventListener("scroll", (e) => {
    const t = e.target;
    if (!t || t.nodeType !== 1 || t === html || t === document.body) { needMeasure = true; wordsAll = true; }
    else if (boxes.has(t)) { scrolled.add(t); touched.add(t); }
    else { touched.add(t); return; }
    dirty = 3;
    queueMicrotask(kick);
    clearTimeout(settle);
    settle = setTimeout(() => { needMeasure = true; dirty = 1; kick(); }, 160);
  }, true);
  addEventListener("resize", () => { needMeasure = true; restyleAll = wordsAll = true; resize(); });
  // A picture that loaded takes its size: what is laid out round it may move, with no record of it.
  addEventListener("load", (e) => { const t = e.target; if (t && t.nodeType === 1) { touched.add(t); needMeasure = true; dirty = 3; queueMicrotask(kick); } }, true);
  // A transition or an animation that may move what the kit draws: its running is followed (moving()).
  for (const ev of ["transitionrun", "animationstart"]) addEventListener(ev, () => { watchAnims = true; dirty = 3; }, true);
  for (const ev of ["transitionend", "transitioncancel", "animationend", "animationcancel"]) addEventListener(ev, () => { watchAnims = true; dirty = 3; }, true);

  /* ---------- the wheel, turned on the page's own thread ---------- */

  // WebKit scrolls a box on a thread of its own and tells the page a frame or more later, so light
  // drawn from the boxes the page reads would trail what scrolls under it. A box the kit draws into
  // (a kit element inside it) is scrolled by the kit itself, from the wheel's own deltas as they come
  // (a trackpad's momentum too): the box and its light then move in the same frame. A gesture keeps
  // the box it began in (a pause of 200 ms begins another); a box at its end takes the gesture all
  // the same, as the system's would, so it never runs on into the box around it. Only while the GL
  // draws (the CSS glass is the elements' own) and never a wheel a page took (defaultPrevented), a
  // pinch (ctrlKey) or a box the kit draws nothing into, which keeps the system's scrolling.
  const wheel = { box: null, own: false, last: 0, axis: 0, x: 0, y: 0 };
  const drawsInto = new WeakMap();
  function scrollsKit(box) {
    let c = drawsInto.get(box);
    if (!c || c.gen !== scanGen) { c = { gen: scanGen, on: !!box.querySelector("[data-h]") }; drawsInto.set(box, c); }
    return c.on;
  }
  /** The box a gesture going (dx, dy) scrolls: the nearest one round the target that can move that
   * way; or one that can't and keeps its scrolling to itself (overscroll-behavior); else none. */
  function boxFor(target, dx, dy) {
    const down = Math.abs(dy) >= Math.abs(dx);
    for (let n = target && target.nodeType === 1 ? target : target && target.parentElement; n && n !== document.body && n !== html; n = n.parentElement) {
      const cs = getComputedStyle(n);
      const ov = down ? cs.overflowY : cs.overflowX;
      if (ov !== "auto" && ov !== "scroll") continue;
      const room = down ? n.scrollHeight - n.clientHeight : n.scrollWidth - n.clientWidth;
      if (room < 1) continue;
      const at = down ? n.scrollTop : n.scrollLeft, d = down ? dy : dx;
      if ((d > 0 && at < room - 0.5) || (d < 0 && at > 0.5)) return n;
      const ob = down ? cs.overscrollBehaviorY : cs.overscrollBehaviorX;
      if (ob && ob !== "auto") return n;
    }
    return null;
  }
  addEventListener("wheel", (e) => {
    if (!gl || lost || !host || e.defaultPrevented || e.ctrlKey || !e.cancelable) return;
    const k = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? innerHeight * 0.875 : 1;
    let dx = e.deltaX * k, dy = e.deltaY * k;
    if (!dx && !dy) return;
    const t = performance.now();
    if (t - wheel.last > 200 || !wheel.box || !wheel.box.isConnected) {
      const box = boxFor(e.target, dx, dy);
      wheel.box = box;
      wheel.own = !!box && scrollsKit(box);
      // The way it goes, held as the system's rails hold it: one way while the other is far less.
      wheel.axis = Math.abs(dy) > Math.abs(dx) * 1.5 ? 1 : Math.abs(dx) > Math.abs(dy) * 1.5 ? 2 : 0;
      if (box) { wheel.x = box.scrollLeft; wheel.y = box.scrollTop; }
    }
    wheel.last = t;
    if (!wheel.own) return;
    e.preventDefault();
    const box = wheel.box;
    if (wheel.axis === 1) dx = 0; else if (wheel.axis === 2) dy = 0;
    // Kept to the fraction (WebKit keeps whole pixels), so a slow trackpad's small deltas add up.
    if (Math.abs(box.scrollTop - Math.round(wheel.y)) > 1) wheel.y = box.scrollTop;
    if (Math.abs(box.scrollLeft - Math.round(wheel.x)) > 1) wheel.x = box.scrollLeft;
    if (dy) { wheel.y = clamp(wheel.y + dy, 0, Math.max(0, box.scrollHeight - box.clientHeight)); box.scrollTop = wheel.y; }
    if (dx) { wheel.x = clamp(wheel.x + dx, 0, Math.max(0, box.scrollWidth - box.clientWidth)); box.scrollLeft = wheel.x; }
    scrolled.add(box);
    touched.add(box);
    dirty = 3;
    kick();
  }, { passive: false });

  /* ---------- what moves without a word: animations ---------- */

  // The document's running animations (CSS transitions and animations, Web Animations), looked at
  // each frame while any may run: one that can move a kit element (a transform of an element that
  // holds one, a size or a place, which moves what follows) has the frame measure, as long as it
  // runs and once after. Each animation is judged once; a colour's, an opacity's, a spinner's never
  // measures.
  const GEO = /^(transform|translate|scale|rotate|inset|top|left|right|bottom|width|height|min-|max-|margin|padding|flex|grid|gap|font-size|line-height|letter-spacing|border(-[a-z]+)*-width|zoom|offset)/;
  const TURN = /^(transform|translate|scale|rotate)$/;
  // Each animation judged once: { geo: it animates a size, a place or a transform (a spinner's too),
  // kit: 0 when it moves nothing of the kit, 1 when it only transforms an element that holds the
  // kit's (a dialog's entrance, a sheet's slide: nothing round it moves), 2 when it moves the layout
  // (a size, a place) or can't be told }.
  const judged = new WeakMap();
  let watchAnims = false, movers = false;
  // This frame's movers: the elements transformed (kit 1), and whether any moves the layout (kit 2).
  const moverEls = [];
  let moverGeo = false;
  function judge(a) {
    let m = judged.get(a);
    if (m !== undefined) return m;
    m = { geo: false, kit: 0 };
    try {
      const ef = a.effect, el = ef && ef.target;
      if (el && el.nodeType === 1) {
        const props = [];
        if (a.transitionProperty) props.push(a.transitionProperty);
        else for (const k of ef.getKeyframes()) for (const p in k) if (p !== "offset" && p !== "computedOffset" && p !== "easing" && p !== "composite") props.push(p.replace(/[A-Z]/g, (c) => "-" + c.toLowerCase()));
        if (props.some((p) => GEO.test(p))) { m.geo = true; m.kit = props.every((p) => TURN.test(p) || !GEO.test(p)) ? (!!(el.dataset && el.dataset.h) || !!el.querySelector("[data-h]") ? 1 : 0) : 2; }
        // A data-hfade box's opacity is drawn by the kit too (its marks take it): its frames go on.
        if (!m.kit && el.dataset && el.dataset.hfade !== undefined && props.includes("opacity")) m.kit = 1;
      }
    } catch { m = { geo: true, kit: 2 }; }
    judged.set(a, m);
    return m;
  }
  /** Whether an animation that moves the kit's elements runs now (each one's element kept in
   * moverEls, moverGeo when one moves the layout); the frame after the last one ends measures once
   * more, every root's words read again. */
  function moving() {
    moverEls.length = 0;
    moverGeo = false;
    if (!watchAnims || !document.getAnimations) return false;
    let any = false;
    for (const a of document.getAnimations()) {
      if (a.playState !== "running") continue;
      const k = judge(a).kit;
      if (!k) continue;
      any = true;
      if (k === 2) moverGeo = true; else moverEls.push(a.effect.target);
    }
    if (!any) { watchAnims = false; if (movers) { needMeasure = true; wordsAll = true; } }
    movers = any;
    return any;
  }
  // A Web Animation says nothing when it starts: one made through Element.animate tells the kit.
  if (typeof Element !== "undefined" && Element.prototype.animate && !Element.prototype.animate._hud) {
    const animate = Element.prototype.animate;
    const told = function (...a) { const r = animate.apply(this, a); watchAnims = true; dirty = 3; queueMicrotask(kick); return r; };
    told._hud = true;
    Element.prototype.animate = told;
  }
  // Attributes that change only what is drawn, never where: a frame, no measure.
  const DRAWN = new Set(["data-v", "data-on", "data-state", "data-spans", "data-values", "data-tone", "data-now", "data-domain", "data-max", "data-ghost", "data-burn", "data-sel", "data-fill", "aria-checked", "data-pulse", "data-agent", "data-trace"]);
  const ownCss = (n) => n.nodeType === 1 && n.classList.contains("hsk");
  // What the kit writes itself (a root's opacity and mask, a meter's --hv, a sheet's h-flat) never
  // makes it measure: right after the write its records are taken and dropped. The page's code never
  // runs inside the kit's (the records of each callback are delivered before the next one runs), so
  // what is pending then on that element and attribute is the kit's; anything else is heard.
  function note(el, attr) {
    if (attr === "class") { restyled.add(el); touched.add(el); }
    const recs = mo.takeRecords();
    if (!recs.length) return;
    const rest = recs.filter((m) => !(m.target === el && m.attributeName === attr));
    if (rest.length) heard(rest, false);
  }
  // A box nothing of the kit's is in, whose changes move nothing of it: a terminal's own DOM, the
  // road's words (the Overview's #road-ink, placed anew each frame the road moves).
  const INERT = ".xterm, #road-ink, [data-hinert]";
  const holdsKit = (n) => n.nodeType === 1 && !ownCss(n) && (n.hasAttribute("data-h") || n.hasAttribute("data-hroot") || !!n.querySelector("[data-h], [data-hroot]"));
  const mo = new MutationObserver((list) => heard(list, false));
  /** The page's changes; `reading` when the frame reads its boxes right after (what moved is read
   * then, nothing waits for the next frame). True when something may have moved. */
  function heard(list, reading) {
    let place = false, any = false;
    // Whether a record's target is in an inert box, once per target and batch: the road's words
    // write their style each frame, and nothing of theirs reaches the kit.
    const inertOf = new Map();
    const inert = (t) => { let v = inertOf.get(t); if (v === undefined) inertOf.set(t, (v = (t.nodeType === 1 && t.closest(INERT)) || null)); return v; };
    // A node put in and taken out again within the batch, gone now: Vue's TransitionGroup clones a
    // child for a moment to read its move class. It was never painted and moves nothing.
    let came = null;
    for (const m of list) if (m.type === "childList" && m.addedNodes.length) for (const n of m.addedNodes) (came || (came = new Set())).add(n);
    const passing = (n) => ownCss(n) || (!!came && came.has(n) && !n.isConnected);
    // Popups taken out of the page (closed): each fades out as a copy where it stood.
    let gone = null;
    for (const m of list) {
      // Nothing in an inert box is the kit's or moves it: a terminal's rows, the road's words. Its
      // words moved all the same.
      const box = inert(m.target);
      if (box) { touched.add(box); continue; }
      if (m.type === "childList") {
        if (ownCss(m.target) || ([...m.addedNodes].every(passing) && [...m.removedNodes].every(passing))) continue; // the CSS spark's own bars, a passing clone
        any = true;
        facts.delete(m.target);
        for (const n of m.addedNodes) if (n.nodeType === 1) restyled.add(n);
        // A popup that came is held unseen until the kit's next frame fades it in (popIn): never a
        // frame of its words without its glass, though the road skips a frame (NightGround's cadence).
        for (const n of m.addedNodes) if (n.nodeType === 1 && fadesOn() && !FREEZE && !n._hGhost && !n._hIn && n.hasAttribute("data-h") && (n.matches(POPUP) || (lite && n.matches(DIALOG)))) { n._hA = 0; n.style.opacity = "0"; }
        touched.add(m.target);
        holeSet = null;
        if (!needScan) { for (const n of m.addedNodes) if (holdsKit(n)) { needScan = true; break; } }
        if (!needScan) { for (const n of m.removedNodes) if (holdsKit(n)) { needScan = true; break; } }
        for (const n of m.removedNodes) if (n.nodeType === 1 && !passing(n) && !n._hGhost && n.matches(POPUP)) (gone || (gone = [])).push([n, m.target, m.nextSibling]);
        place = true;
        continue;
      }
      const at = m.attributeName;
      restyled.add(m.target);
      touched.add(m.target);
      if (at === "data-hroot") holeSet = null;
      // A dialog that opened or closed: the order of the open ones is told again (stack).
      if (at === "open" && m.target.dataset.hroot !== undefined) needScan = true;
      if (at === "data-h" || at === "data-hroot" || at === "data-hcontent" || at === "data-hfade") { needScan = true; place = true; any = true; continue; }
      any = true;
      attrGen++;
      if (!DRAWN.has(at)) place = true;
    }
    if (needScan) place = true;
    if (place && !reading) needMeasure = true;
    if (any) { dirty = 3; kick(); }
    if (gone) for (const [n, parent, before] of gone) ghost(n, parent, before);
    return place;
  }
  /** A popup that closed fades out where it stood: a copy of it, which nothing reaches (no pointer,
   * no focus, no reader, no id), in its place in the DOM until it has faded. Not one that only moved,
   * one never shown, or one whose place went with it. */
  function ghost(n, parent, before) {
    // One that left through a Vue <Transition> of its own (an (i)'s note) has faded already.
    if (!fadesOn() || FREEZE || n.isConnected || !parent.isConnected || n._isLeaving !== undefined) return;
    const it = S.get(n) || S.get(n.querySelector("[data-h]"));
    if (!it || !it.shown || (n._hA ?? 1) < 0.02) return;
    const g = n.cloneNode(true);
    g._hGhost = true;
    g._hIn = true;
    g._hA = n._hA ?? 1;
    g.removeAttribute("id");
    for (const c of g.querySelectorAll("[id]")) c.removeAttribute("id");
    g.inert = true;
    g.setAttribute("aria-hidden", "true");
    g.style.pointerEvents = "none";
    // What a copy doesn't take: what was typed in its fields, and where its boxes stood scrolled (as
    // last read: a box out of the page reads 0).
    const from = [n, ...n.querySelectorAll("*")], to = [g, ...g.querySelectorAll("*")];
    for (let i = 0; i < from.length; i++) if (from[i].tagName === "INPUT" || from[i].tagName === "TEXTAREA") to[i].value = from[i].value;
    parent.insertBefore(g, before && before.parentNode === parent ? before : null);
    if (g.hasAttribute("popover")) try { g.showPopover(); } catch { /* not a popover after all */ }
    for (let i = 0; i < from.length; i++) { const at = boxes.get(from[i]); if (at) { to[i].scrollLeft = at[0]; to[i].scrollTop = at[1]; } }
    fade(g, 0, POP_OUT, () => g.remove());
  }
  RM.addEventListener("change", () => setStill(stillNow()));

  /* ---------- a frame ---------- */

  const toward = (a, b, rate, dt) => (still ? b : a + (b - a) * (1 - Math.exp(-dt * rate)));
  const spring = (o, k, v, to, stiff, damp, dt) => {
    if (still || (host && host.unwatched && host.unwatched()) || o[k] === null) { o[k] = to; o[v] = 0; return; }
    const n = Math.max(1, Math.ceil(dt / 0.008)), h = dt / n;
    for (let i = 0; i < n; i++) { o[v] += (stiff * (to - o[k]) - damp * o[v]) * h; o[k] += o[v] * h; }
    if (Math.abs(to - o[k]) < 0.002 && Math.abs(o[v]) < 0.02) { o[k] = to; o[v] = 0; }
  };
  const isOn = (el) => el.classList.contains("on") || el.getAttribute("aria-selected") === "true" || el.getAttribute("aria-current") === "page" || el.getAttribute("aria-pressed") === "true" || el.dataset.on === "1";
  /** What an item's attributes say, read again only when an attribute changed (attrGen). */
  function read(it) {
    if (it._g === attrGen) return it;
    it._g = attrGen;
    const el = it.el;
    it.isOn = isOn(el);
    if (it.kind === "switch" || it.kind === "check") it.isChecked = checkedOf(el);
    if (it.kind === "switch" || it.kind === "check" || it.kind === "card") it.isOff = offOf(el);
    if (it.kind === "seg") {
      it.segOn = el.dataset.multi !== undefined ? new Set([...el.children].filter(isOn)) : null;
      it.segSel = it.segOn ? null : [...el.children].find(isOn) || null;
    }
    return it;
  }
  const onOf = (it) => read(it).isOn;
  const segSel = (it) => read(it).segSel;
  const STATE = {
    wait: (a) => ({ col: a, flow: 0, breath: 1, brk: 0, I: 1, slow: 0 }), crash: () => ({ col: T.bad, flow: 0, breath: 0, brk: 1, I: 1, slow: 0 }),
    // A turn that ended: its agent's colour (white is Codex's), told by its capped, still bar.
    review: (a) => ({ col: a, flow: 0, breath: 0, brk: 0, I: 1, slow: 0, done: 1 }), work: (a) => ({ col: a, flow: 1, breath: 0, brk: 0, I: 1, slow: 0 }),
    lap: () => ({ col: T.lap, flow: 1, breath: 0, brk: 0, I: 0.95, slow: 1 }), run: () => ({ col: T.run, flow: 0, breath: 0, brk: 0, I: 0.9, slow: 0 }),
    warn: () => ({ col: T.warn, flow: 0, breath: 0, brk: 0, I: 0.95, slow: 0 }),
    idle: () => ({ col: T.idle, flow: 0, breath: 0, brk: 0, I: 0.8, slow: 0 }), off: () => ({ col: T.off, flow: 0, breath: 0, brk: 0, I: 0.75, slow: 0 }),
  };
  let animating = false;
  // What only breathes (a pulse, a painter's slow sine, the light climbing a tick at work): the most
  // frames a second any of it wants, 0 for none, so it goes on over a road that stands still. A
  // tick's light climbs 5 px a second: CLIMB of them draw it as smoothly as more would. Under
  // ?reduce it wants none (it is drawn still).
  let breathing = 0;
  const BREATH = 30, CLIMB = 20;
  const breathe = (fps = BREATH) => { if (!still && fps > breathing) breathing = fps; };
  /** A row's or a card's tick (STATE): its light moves at work and while it waits on you. A crash's
   * bar only flickers now and then (MARK_FS, type 1) and asks for no frame, but one drawn in the
   * middle of a flicker plays it out. */
  const tickBreathes = (b, phase) => {
    if (b.flow) breathe(CLIMB);
    else if (b.breath || (b.brk && (time / 8.5 + phase) % 1 < 0.022)) breathe();
  };
  // How far the pulses have settled while nobody is at the window (the host's `rests`,
  // lib/night/rest): 0 as they go, 1 each as it stands still, and then nothing that only breathes
  // asks for a frame. Menus, hovers and openings move as ever.
  let calm = 0;
  const SETTLE = 0.9;
  function step(dt, force) {
    time += FREEZE && !force ? 0 : dt;
    const e = 1 - Math.exp(-dt * 5);
    pointer.ex += ((still ? 0 : pointer.x) - pointer.ex) * e;
    pointer.ey += ((still ? 0 : pointer.y) - pointer.ey) * e;
    animating = Math.abs(pointer.ex - (still ? 0 : pointer.x)) > 0.002 || Math.abs(pointer.ey - (still ? 0 : pointer.y)) > 0.002;
    breathing = 0;
    const settles = host && host.rests && host.rests() ? 1 : 0;
    if (calm !== settles) { calm = clamp(calm + (settles ? dt : -dt) / SETTLE); animating = true; }
    for (const it of items) {
      const el = it.el;
      const ov = hover.has(el) && !el.disabled;
      const h0 = it.hover, p0 = it.press, f0 = it.flash, c0 = it.charge;
      it.hover = toward(it.hover, ov ? 1 : 0, 14, dt);
      it.press = toward(it.press, it.down ? 1 : 0, 26, dt);
      it.flash = Math.max(0, it.flash - dt / 0.32);
      it.sweep = still ? 1 : Math.min(1, it.sweep + dt / 0.5);
      it.foc = toward(it.foc, focus.has(el) ? 1 : 0, 14, dt);
      // A field waiting on you (data-state="wait") lights and goes out over half a second.
      if (it.kind === "field") {
        const w = el.dataset.state === "wait" ? 1 : 0;
        it.waitK = toward(it.waitK ?? 0, w, 6, dt);
        if (Math.abs(it.waitK - w) > 0.003) animating = true; else it.waitK = w;
      }
      if (it.charging) {
        it.charge = Math.min(1, it.charge + dt / (it.release ? 0.14 : 0.45));
        if (it.release && it.charge >= 1) {
          it.charging = false; it.release = false; it.spent = 1;
          el.dispatchEvent(new CustomEvent("hfire", { bubbles: true }));
        }
      } else it.charge = Math.max(0, it.charge - dt / (it.spent ? 0.12 : 0.28));
      if (it.kind === "btn" && el.dataset.hold !== undefined) { const hot = it.charge > 0.3; if (it.hot !== hot) { el.classList.toggle("hot", (it.hot = hot)); note(el, "class"); } }
      if (it.kind === "switch" || it.kind === "check") {
        const on = el.type === "checkbox" || el.type === "radio" ? !!el.checked : read(it).isChecked;
        if (it.on !== undefined && it.on !== on && !still) it.flash = 1;
        it.on = on;
        const k0 = it.swK ?? (on ? 1 : 0);
        it.swK = toward(k0, on ? 1 : 0, 16, dt);
        if (Math.abs(it.swK - (on ? 1 : 0)) > 0.003) animating = true; else it.swK = on ? 1 : 0;
      }
      if (it.lit > 0) { it.lit = Math.max(0, it.lit - dt / (it.litDur || 1.4)); animating = true; }
      if (Math.abs(it.hover - h0) + Math.abs(it.press - p0) + Math.abs(it.flash - f0) + Math.abs(it.charge - c0) > 0.0005 || it.sweep < 1 || it.charging) animating = true;
      if (it.kind === "bar" || it.kind === "dial") {
        const v = +(el.dataset.v || 0);
        if (it.v === null) it.v = still ? v : 0;
        spring(it, "v", "vv", v, it.kind === "dial" ? 46 : 60, it.kind === "dial" ? 11 : 14, dt);
        // A dial's ghost sweeps in with it; a bar's (a mark pointed at) and one that comes back after it
        // was taken away start where they are asked.
        if (el.dataset.ghost !== undefined) {
          const g = +el.dataset.ghost;
          if (it.g === null) it.g = still || it.gBack || it.kind === "bar" ? g : 0;
          it.gOut = 0; it.gA = 1;
          // A bar's follows the pointer closely; a dial's moves slowly, as the gauge does.
          if (it.kind === "bar") spring(it, "g", "gv", g, 160, 25, dt);
          else spring(it, "g", "gv", g, 30, 10, dt);
        } else if (it.g !== null) {
          // A ghost taken away leaves no mark behind. A bar's (the chat's effort meter shows one while
          // pointed at) goes back to the bar's value and fades out on its way; a dial's goes at once.
          if (it.kind === "bar" && !still) {
            it.gOut = (it.gOut || 0) + dt / 0.42;
            it.gA = 1 - smooth(0.25, 1, it.gOut);
            spring(it, "g", "gv", it.v ?? 0, 120, 22, dt);
            if (it.gOut >= 1) { it.g = null; it.gv = 0; it.gA = 1; it.gOut = 0; it.gBack = true; }
          } else { it.g = null; it.gv = 0; it.gBack = true; }
          animating = true;
        }
        if (it.vv !== 0 || it.gv !== 0) animating = true;
      }
      if (time - it.born < 1.3 && !still) animating = true;
      if (it.scanT < 1) { it.scanT = Math.min(1, it.scanT + dt / 0.42); animating = true; }
      if (it.fold) {
        const f = it.fold;
        f.t = Math.min(1, f.t + dt / f.dur);
        const k = inOut(f.t);
        if (!f.swapped && k >= 0.5) { f.swapped = true; f.swap && f.swap(); needScan = true; }
        it.turn = k < 0.5 ? k * Math.PI : (k - 1) * Math.PI;
        const faceA = k < 0.5 ? 1 - smooth(0, 0.3, k) : smooth(0.66, 1, k);
        const sx = Math.max(0.02, Math.cos(it.turn));
        for (const c of el.children) { c.style.opacity = faceA.toFixed(2); c.style.transform = f.t >= 1 ? "" : `scaleX(${sx.toFixed(3)})`; note(c, "style"); }
        turned.add(el);
        touched.add(el);
        if (f.t >= 1) {
          it.fold = null; it.turn = 0;
          for (const c of el.children) { c.style.opacity = ""; c.style.transform = ""; note(c, "style"); }
          // Measured scaled while it turned: measured again, as it stands, for a moment.
          needMeasure = true; measureUntil = Math.max(measureUntil, now() + 0.3); dirty = 3;
          f.done && f.done();
        }
        animating = true;
      }
    }
    // A list's selection light: glides to the row looked at, opens as it goes, locks with a flash. It
    // is kept as an offset from its row (ox…oh), which springs to nothing: whatever moves the row (a
    // scroll, a slide, a drag) moves the light with it in the same frame, and only a new row is
    // glided to. rx…rh: where it is drawn.
    for (const it of items) {
      if (it.kind !== "list") continue;
      if (!it.shown) {
        // A list gone from sight whose row went too (a project's tab row with no tab left): its light
        // goes out with it, so a row picked once it shows again is lit where it stands, never glided
        // to from where the light was left (another project's tab, the panel at another height).
        const L = it.lock;
        if (L && L.el && !L.el.isConnected) { L.a = 0; L.el = null; }
        continue;
      }
      const rows = it.rows || [];
      let sel = null;
      for (const r of rows) if (r.shown && onOf(r)) { sel = r; break; }
      const L = it.lock || (it.lock = { ox: 0, oy: 0, ow: 0, oh: 0, vx: 0, vy: 0, vw: 0, vh: 0, rx: 0, ry: 0, rw: 0, rh: 0, a: 0, open: 6, flash: 0, settled: true, el: null });
      const was = L.el ? S.get(L.el) : null;
      if (sel) {
        const R = sel.r;
        if (L.el !== sel.el) {
          // From where it stands now, the row it was on read this frame (or where it was drawn).
          if (L.a < 0.02 || still || !L.el) { L.ox = L.oy = L.ow = L.oh = 0; L.vx = L.vy = L.vw = L.vh = 0; }
          else {
            const at = was && was.shown ? { x: was.r.x + L.ox, y: was.r.y + L.oy, w: was.r.w + L.ow, h: was.r.h + L.oh } : { x: L.rx, y: L.ry, w: L.rw, h: L.rh };
            L.ox = at.x - R.x; L.oy = at.y - R.y; L.ow = at.w - R.w; L.oh = at.h - R.h;
          }
          L.settled = false; L.el = sel.el;
        } else if (L.a < 0.02 || still) { L.ox = L.oy = L.ow = L.oh = 0; L.vx = L.vy = L.vw = L.vh = 0; }
        spring(L, "oy", "vy", 0, 260, 23, dt); spring(L, "ox", "vx", 0, 260, 23, dt);
        spring(L, "oh", "vh", 0, 260, 23, dt); spring(L, "ow", "vw", 0, 260, 23, dt);
        L.rx = R.x + L.ox; L.ry = R.y + L.oy; L.rw = R.w + L.ow; L.rh = R.h + L.oh;
        const far = Math.abs(L.oy) + Math.abs(L.vy) * 0.03;
        L.open = toward(L.open, still ? 0 : Math.min(6, far * 0.35), 16, dt);
        if (!L.settled && far < 1.2 && L.a > 0.6) { L.settled = true; L.flash = still ? 0 : 1; }
        L.a = toward(L.a, 1, 12, dt);
        if (far > 0.3 || L.a < 0.99) animating = true;
      } else {
        // Going out on the row it was on, wherever that row goes meanwhile.
        if (was && was.shown) { L.rx = was.r.x + L.ox; L.ry = was.r.y + L.oy; L.rw = was.r.w + L.ow; L.rh = was.r.h + L.oh; }
        L.a = toward(L.a, 0, 12, dt); L.open = toward(L.open, 6, 10, dt); if (L.a > 0.01) animating = true; else L.el = null;
      }
      L.flash = Math.max(0, L.flash - dt / 0.55);
      if (L.flash > 0) animating = true;
    }
    // A seg's selected light: the same, along its row of choices.
    for (const it of items) {
      if (it.kind !== "seg" || !it.shown) continue;
      const sel = segSel(it);
      // Any number of them: each plate lights and goes out where it stands.
      if (it.plates && it.segOn) for (const p of it.plates) {
        const to = it.segOn.has(p.el) ? 1 : 0;
        p.k = p.k === undefined || still ? to : toward(p.k, to, 16, dt);
        if (Math.abs(p.k - to) > 0.003) animating = true; else p.k = to;
      }
      const L2 = it.lock || (it.lock = { ox: 0, vx: 0, ow: 0, vw: 0, rx: 0, rw: 0, el: null, dx: 0 });
      if (!sel) { L2.el = null; continue; }
      let r = it.selR;
      if (!r || it.selEl !== sel) { const q = sel.getBoundingClientRect(); r = it.selR = { x: q.left, w: q.width }; it.selEl = sel; }
      if (L2.el !== sel) {
        if (L2.el && !still) { L2.ox = it.r.x + L2.dx - r.x; L2.ow = L2.rw - r.w; } else { L2.ox = L2.ow = L2.vx = L2.vw = 0; }
        L2.el = sel;
      }
      spring(L2, "ox", "vx", 0, 320, 26, dt); spring(L2, "ow", "vw", 0, 320, 26, dt);
      L2.rx = r.x + L2.ox; L2.rw = r.w + L2.ow; L2.dx = L2.rx - it.r.x;
      if (L2.vx || L2.vw || L2.ox || L2.ow) animating = true;
    }
    for (let i = comets.length - 1; i >= 0; i--) {
      const c = comets[i];
      c.t += still ? 1 : dt / c.dur;
      if (c.t >= 1 && c.land) { c.land(); c.land = null; }
      if (c.t >= 1.35) comets.splice(i, 1);
      animating = true;
    }
  }

  /** Every mark of the frame, root by root. */
  function build(dimK) {
    const h = holo;
    h.begin();
    const I = T.ink;
    const layers = [];
    const slots = new Map();
    let slot = 1;
    h.rects.fill(0); h.bends.fill(0);
    h.rects.set([0, 0, W, H], 0);
    let L = null, lastRoot = undefined;
    const rootA = (r) => (r ? r._hA ?? 1 : 1);
    // Each data-hfade box's opacity as the page has it now (its CSS fade), read once a frame.
    const fades = new Map();
    const fadeOf = (f) => {
      let v = fades.get(f);
      if (v === undefined) { const o = f.isConnected ? parseFloat(getComputedStyle(f).opacity) : 0; v = Number.isFinite(o) ? clamp(o) : 1; fades.set(f, v); }
      return v;
    };
    // More sheets than slots: the lowest go first (a dialog's never before the page's).
    let excess = -(NS - 1);
    for (const it of items) if ((it.kind === "sheet" || it.kind === "pane") && it.shown && rootA(it.root) > 0.003) excess++;
    const close = () => {
      if (!L) return;
      L.to = h.n;
      L.sFrom = h.n;
      for (const q of L.screens) h.put(12 + OPAQUE, q[0], q[1], q[2], q[3], q[4], q[5], q[6], q[7], q[8], q[9], 0, 0, 1, 0, 0, 0, 0, q[10]);
      L.sTo = h.n;
      layers.push(L);
    };
    for (const it of items) {
      if (it.root !== lastRoot) {
        close();
        lastRoot = it.root;
        const r = it.root;
        // data-hglass, or a root dimmed under a modal: its glass stays whole while it fades (its words
        // and marks fade). The glass is the blur: faded, the sharp road would show through it.
        L = { root: r, sheets: [], dials: [], threads: [], screens: [], from: h.n, to: h.n, scrim: isModal(r) ? 0.5 * rootA(r) : 0, a: rootA(r), ga: glassWhole(r) ? 1 : rootA(r) };
      }
      if (!it.shown || L.a <= 0.003) continue;
      const el = it.el, R = it.r, cx = R.x + R.w / 2, cy = R.y + R.h / 2, own = (el.dataset.alpha ? +el.dataset.alpha : 1) * (it.fadeEl ? fadeOf(it.fadeEl) : 1), A = L.a * own;
      const sIdx = it.sheetEl ? slots.get(it.sheetEl) ?? 0 : 0;
      // data-hfrom: drawn only from so many px under its top, that edge as soft as a scroller's top
      // (what scrolls under a chat message stuck over it, ChatView's `underStuck`): read each frame,
      // as data-alpha is. One under it whole is not drawn at all, its shadow neither.
      const hfrom = el.dataset.hfrom ? +el.dataset.hfrom : 0;
      if (hfrom >= R.h) continue;
      const clip = hfrom > 0 ? cutTop(it.clip, R.y + hfrom) : it.clip;
      const ent = still ? 1 : out3((time - it.born - 0.25) / 0.3);
      switch (it.kind) {
        case "sheet": case "pane": {
          if (excess > 0) { excess--; break; }
          if (slot >= NS) break;
          const flat = it.kind === "pane" || el.dataset.bend === "none";
          const side = flat ? 0 : el.dataset.bend === "left" ? -1 : 1;
          const s = slot++;
          slots.set(el, s);
          // Revision 1: no sheet bends any more (data-depth is read no longer): its sides stand
          // straight and upright; only a fold still turns it.
          h.rects.set([R.x, R.y, R.w, R.h], s * 4);
          h.bends.set([side, it.turn, 0, 0], s * 4);
          const cut = (el.dataset.cut ? el.dataset.cut.split(/\s+/).map(Number) : flat ? [8, 8, 8, 8] : side < 0 ? [4, 14, 4, 14] : [14, 4, 14, 4]).map((v) => +v || 0);
          while (cut.length < 4) cut.push(cut[cut.length - 1] || 0);
          // The edges with a line (data-edge: t, r, b, l; all by default); one without is pushed out.
          const eg = el.dataset.edge, on = (c) => eg === undefined || eg.includes(c);
          const ext = [on("t") ? 0 : 80, on("r") ? 0 : 80, on("b") ? 0 : 80, on("l") ? 0 : 80];
          const level = it.plain || it.stacked || ext[0] > 0;
          // Every corner keeps its cut (revision 2), a level top's and the bottom's too; only a
          // corner on an edge without a line has none.
          if (ext[0] || ext[3]) cut[0] = 0;
          if (ext[0] || ext[1]) cut[1] = 0;
          if (ext[2] || ext[1]) cut[2] = 0;
          if (ext[2] || ext[3]) cut[3] = 0;
          // The top rises toward the outer side, only on a sheet with a side and nothing above.
          const rise = side === 0 || level ? 0 : side * Math.min(it.riseCap ?? 40, el.dataset.rise !== undefined ? clamp(+el.dataset.rise || 0, 0, 40) : Math.min(16, 0.055 * R.w));
          const g = el.dataset.grid ? el.dataset.grid.split(/\s+/).map(Number) : flat ? [0, 0, 0, 0] : [0, 0, 48, 40];
          const rim = still ? 1 : out3((time - it.born) / 0.55), sweep = still ? 1 : inOut((time - it.born - 0.2) / 0.55);
          // A popup's glass, and a window's own, is whole while its frontier sweeps across: SHEET_FS
          // reads a negative fill so.
          const fill = !(it.pop || it.win) ? sweep : sweep > 0.001 && sweep < 0.999 ? -sweep : 1;
          const band = still ? 1e4 : ((time * 26 + it.phase * 600) % (R.h + 420)) - R.h / 2 - 100;
          const sc = it.scanT < 1 ? { scanY: mix(-R.h / 2, R.h / 2 + 20, inOut(it.scanT)), scanA: Math.sin(Math.PI * it.scanT) ** 0.5 } : { scanY: 0, scanA: 0 };
          let warm = null, warmC = null;
          if (el.dataset.warm) { const [fx, fy, k, rr] = el.dataset.warm.split(/\s+/).map(Number); warm = [(fx - 0.5) * R.w, (fy - 0.5) * R.h, k, rr || 100]; warmC = tone(el.dataset.warmTone || "bad"); }
          // Inside a scroller (data-hclip) and reaching past its box: its glass is cut there.
          const sclip = clip && (R.x < clip[0] || R.y - Math.abs(rise) < clip[1] + 10 || R.x + R.w > clip[2] || R.y + R.h > clip[3] - 12) ? clip : null;
          L.sheets.push({ slot: s, x: R.x, y: R.y, w: R.w, h: R.h, side, flat, ch: cut, ext, rise, clip: sclip, grid: [-R.w / 2 + g[0], -R.h / 2 + g[1], g[2], g[3]], rim, fill, alpha: L.ga * own, band, ...sc, warm, warmC, pop: it.pop, lift: el.dataset.lift ? +el.dataset.lift : 0, edgeOn: it.fold ? Math.abs(Math.sin(it.turn)) ** 2 : 0, fold: !!it.fold, frame: el.dataset.hframe !== undefined });
          if (it.fold) { const ee = Math.abs(Math.sin(it.turn)) ** 6; h.put(10, cx, cy, 0.5, R.h / 2 + 4, T.lock, 0.95 * ee * A, 0, 0, 0, s, 0, 0, 40); }
          break;
        }
        case "list": {
          const Lk = it.lock;
          if (!Lk || Lk.a < 0.01) break;
          const y = Lk.ry + Lk.rh / 2, x = Lk.rx + Lk.rw / 2;
          const k = A * Lk.a * ent;
          const lc = hfrom > 0 ? cutTop(it.lockClip || it.clip, R.y + hfrom) : it.lockClip || clip;
          h.put(8, x, y, Lk.rw / 2, Lk.rh / 2, I, 0.085 * k * (1 + Lk.flash * 0.8), 1, 1, 0.3, sIdx, 0, 0, 2, 0, 0, 0, 0, lc);
          h.put(3, x, y, Lk.rw / 2, Lk.rh / 2, T.lock, 0.9 * k, Lk.open, Lk.flash, Math.min(12, Lk.rh / 2.5), sIdx, 0, 0, 10, 0, 0, 0, 0, lc);
          break;
        }
        case "row": {
          const on = onOf(it), inList = !!it.listEl;
          const k = A * ent;
          if (it.hover > 0.01 && !on) {
            h.put(8, cx, cy, R.w / 2, R.h / 2, I, 0.07 * it.hover * k, 0, it.sweep, 0.3, sIdx, 0, 0, 2, 0, 0, 0, 0, clip);
            h.put(3, cx, cy, R.w / 2, R.h / 2, I, 0.30 * it.hover * k, 2.5 * (1 - it.hover), 0, Math.min(6, R.h / 5), sIdx, 0, 0, 10, 0, 0, 0, 0, clip);
          }
          if (on && !inList) {
            h.put(8, cx, cy, R.w / 2, R.h / 2, I, 0.085 * k, 1, 1, 0.3, sIdx, 0, 0, 2, 0, 0, 0, 0, clip);
            h.put(3, cx, cy, R.w / 2, R.h / 2, T.lock, 0.75 * k, 0, 0, Math.min(10, R.h / 3), sIdx, 0, 0, 10, 0, 0, 0, 0, clip);
          }
          // One of several picked in a list (data-sel="1"): the list light's ground on each, its
          // brackets staying on the one row the light is on.
          if (inList && el.dataset.sel === "1" && S.get(it.listEl)?.lock?.el !== el) {
            h.put(8, cx, cy, R.w / 2, R.h / 2, I, 0.07 * k, 1, 1, 0.3, sIdx, 0, 0, 2, 0, 0, 0, 0, clip);
          }
          const st = el.dataset.state;
          if (st && STATE[st]) {
            const b = STATE[st](tone(el.dataset.agent || "claude"));
            const tx = R.x + (el.dataset.tick ? +el.dataset.tick : 6) + 1.5, th = Math.min(13, R.h * 0.34);
            h.put(1, tx, cy, 1.5, th, b.col, b.I * k, b.flow, b.breath, b.brk, sIdx, 0, 0, 18, it.phase, b.slow, b.done || 0, 0, clip);
            tickBreathes(b, it.phase);
            if (b.breath) {
              // Waiting on you: the whole row's ground in the agent's colour, square as a hovered
              // row's and fading to the right, and a soft wave that leaves the bar each time it
              // lights (the tick's two-second round, its phase) and crosses the row, dying out.
              h.put(8, cx, cy, R.w / 2, R.h / 2, b.col, 0.08 * k, 1, 1, 0, sIdx, 0, 0, 2, 0, 0, 0, 0, clip);
              // The wave alone: a "looked at" of -1.5 leaves the row's light no ground of its own;
              // it comes in softly at the bar rather than at once.
              const f = ((time + it.phase * 7) / 2) % 1;
              if (!still && calm < 1) h.put(8, cx, cy, R.w / 2, R.h / 2, b.col, 0.2 * k * smooth(0, 0.15, f) * (1 - calm), -1.5, inOut(f), 0, sIdx, 0, 0, 2, 0, 0, 0, 0, clip);
            } else if (b.brk) h.put(8, cx + 10, cy, R.w / 2 - 10, R.h / 2 - 1, b.col, 0.056 * k, 0, 1, 0, sIdx, 0, 0, 2, 0, 0, 0, 0, clip);
          }
          break;
        }
        case "btn": {
          const t = el.dataset.tone, col = t ? tone(t) : I, dis = el.disabled || el.getAttribute("aria-disabled") === "true";
          const rest = el.dataset.primary !== undefined ? 0.13 : t && t !== "ink" ? 0.075 : el.dataset.ghostbtn !== undefined ? 0 : 0.035;
          const quiet = el.dataset.quiet !== undefined; // an icon button: light only when pointed at
          const sel = el.dataset.sel !== undefined && (el.dataset.sel === "1" || onOf(it)); // opt-in selected state
          const a = A * ent * (dis ? 0.35 : 1) * (quiet && !sel ? clamp(it.hover + it.press + it.foc * 0.6) : 1) * (el.dataset.gone ? 0 : 1);
          // A button that is a root of its own (the chat's way to its end) stands over another
          // root's marks, which its plate's light fill let through: a message's plate and its edge
          // ran across it. It stands on an opaque ground in its plate's shape, as a screen's marks do.
          if (el === it.root) L.screens.push([cx, cy, R.w / 2, R.h / 2 - 0.5, day ? GROUND_D : GROUND_N, A * ent * (el.dataset.gone ? 0 : 1), 0, 0, +(el.dataset.cut || 5), sIdx, clip]);
          h.put(4, cx, cy, R.w / 2, R.h / 2 - 0.5, sel ? T.lock : col, sel ? 0.9 * a : a, it.hover, it.press, it.charge, sIdx, 0, 0, 8, sel ? 0.1 : quiet ? 0.02 : rest, it.hover > 0.01 ? it.sweep : 1, it.flash * (dis ? 0 : 1), +(el.dataset.cut || 5), clip);
          // A wait that ends by itself (data-trace="<from> <ms>": when it began, in the page's epoch
          // milliseconds, and how long it lasts): its light runs once round the plate's cut edge, from
          // the top's middle, clockwise, in the button's tone. The chat's voice message before it goes.
          const tr = el.dataset.trace;
          if (tr) {
            const [from, ms] = tr.trim().split(/\s+/).map(Number);
            if (ms > 0 && Number.isFinite(from)) {
              const f = clamp((Date.now() - from) / ms);
              if (f < 1) animating = true;
              h.put(13, cx, cy, R.w / 2, R.h / 2 - 0.5, col, A * ent * (el.dataset.gone ? 0 : 1), f, +(el.dataset.cut || 5), 0, sIdx, 0, 0, 8, 0, 0, 0, 0, clip);
            }
          }
          break;
        }
        case "seg": {
          h.put(4, cx, cy, R.w / 2, R.h / 2 - 0.5, I, 0.7 * A * ent, 0, 0, 0, sIdx, 0, 0, 6, 0.012, 1, 0, 6, clip);
          const L2 = it.lock;
          if (L2 && L2.el) h.put(4, L2.rx + L2.rw / 2, cy, L2.rw / 2 - 2, R.h / 2 - 3, T.lock, 0.9 * A * ent, 0.6, 0, 0, sIdx, 0, 0, 6, 0.10, 1, 0, 4, clip);
          if (it.plates) for (const p of it.plates) if (p.k > 0.01) h.put(4, p.x + p.w / 2, cy, p.w / 2 - 1.5, R.h / 2 - 3, T.lock, 0.9 * p.k * A * ent, 0.6, 0, 0, sIdx, 0, 0, 6, 0.10, 1, 0, 4, clip);
          break;
        }
        case "field": {
          const f = Math.max(it.foc, 0);
          // A root of its own (Delta's bar over a page): an opaque ground, as such a button's.
          if (el === it.root) L.screens.push([cx, cy, R.w / 2, R.h / 2 - 0.5, day ? GROUND_D : GROUND_N, A * ent, 0, 0, plateCut(el, 5), sIdx, clip]);
          h.put(4, cx, cy, R.w / 2, R.h / 2 - 0.5, f > 0.02 ? T.lock : I, A * ent * (0.55 + 0.45 * f), it.hover * 0.5 + f * 0.9, 0, 0, sIdx, 0, 0, 8, 0.018 + 0.02 * f, 1, 0, plateCut(el, 5), clip);
          // Waiting on you (data-state="wait", in data-agent's colour; Delta's answer not seen yet, the
          // user's pick, 14 Dec): its edge in that colour and a waiting row's light inside the plate,
          // its ground fading to the right and its wave crossing every two seconds, kept clear of the
          // cut corners. The wave leaves the field's start and goes past its end before it fades (the
          // user's word: never dying out on its way, as a row's does), then a breath; it rests as a
          // row's does.
          const wk = it.waitK || 0;
          if (wk > 0.003) {
            const col = tone(el.dataset.agent || "claude"), k = A * ent * wk;
            const c = Math.max(0, ...(el.dataset.cut || "5").trim().split(/\s+/).map((n) => +n || 0));
            const ix = R.w / 2 - c / 2 - 0.5, iy = R.h / 2 - c / 2 - 0.5;
            h.put(13, cx, cy, R.w / 2, R.h / 2 - 0.5, col, 0.5 * k, 1, plateCut(el, 5), 0, sIdx, 0, 0, 8, 0, 0, 0, 0, clip);
            h.put(8, cx, cy, ix, iy, col, 0.07 * k, 1, 1, 0, sIdx, 0, 0, 2, 0, 0, 0, 0, clip);
            const u = clamp((((time + it.phase * 7) / 2) % 1) / 0.85);
            if (!still && calm < 1) {
              breathe();
              const way = 0.5 * u + 0.25 - 0.25 * Math.cos(Math.PI * u);
              h.put(8, cx, cy, ix, iy, col, 0.22 * k * smooth(0, 0.1, u) * (1 - smooth(0.92, 1, u)) * (1 - calm), -1.5, way, 0, sIdx, 0, 0, 2, 1, 0, 0, 0, clip);
            }
          }
          break;
        }
        case "bar": {
          const max = +el.dataset.max || 100;
          const v = clamp(it.v / max);
          const g = it.g === null ? -1 : clamp(it.g / max);
          const hh = Math.max(1, R.h / 2);
          h.put(11, cx, cy, R.w / 2, hh, tone(el.dataset.tone || "ink"), A * ent, still ? v : v * ent, g, +(el.dataset.seg || 0), sIdx, 0, 0, 6, it.hover, it.gA ?? 1, 0, 0, clip);
          break;
        }
        case "dial": {
          const r = Math.min(R.w, R.h) / 2;
          L.dials.push({ slot: sIdx, x: cx, y: cy, r, col: tone(el.dataset.tone || "claude"), left: it.v ?? 0, ghost: it.g ?? it.v ?? 0, refill: el.dataset.refill === "0" ? 0 : el.dataset.ghost !== undefined ? 1 : 0, short: el.dataset.short === "1" ? 1 : 0, clip, burn: el.dataset.burn === undefined ? 0 : el.dataset.burn === "" || el.dataset.burn === "true" ? 1 : clamp(+el.dataset.burn || 0), alpha: A * (still ? 1 : out3((time - it.born - 0.1) / 0.4)) });
          break;
        }
        case "spark": {
          const k = A * ent;
          const col = tone(el.dataset.tone || "ink");
          const sp = sparkOf(el);
          if (sp.values.length) {
            const vs = sp.values, lo = Math.min(0, ...vs), mx = Math.max(1e-6, ...vs), n = vs.length, bw = R.w / n;
            if (lo >= 0) vs.forEach((v, i) => { const bh = Math.max(0.6, (v / mx) * R.h); h.put(0, R.x + bw * (i + 0.5), R.y + R.h - bh / 2, Math.max(0.5, bw * 0.32), bh / 2, col, (0.35 + 0.55 * (v / mx)) * k, 0, 0, 0.6, sIdx, 0, 0, 3, 0, 0, 0, 0, clip); });
            else {
              // Under zero too: the bars stand up and hang down from the zero line.
              const span = Math.max(1e-6, Math.max(0, mx) - lo), top = Math.max(Math.abs(lo), mx), y0 = R.y + (Math.max(0, mx) / span) * R.h;
              h.put(0, cx, y0, R.w / 2, 0.25, I, 0.12 * k, 0, 0, 0, sIdx, 0, 0, 2, 0, 0, 0, 0, clip);
              vs.forEach((v, i) => { const bh = Math.max(0.6, (Math.abs(v) / span) * R.h); h.put(0, R.x + bw * (i + 0.5), v >= 0 ? y0 - bh / 2 : y0 + bh / 2, Math.max(0.5, bw * 0.32), bh / 2, col, (0.35 + 0.55 * (Math.abs(v) / top)) * k, 0, 0, 0.6, sIdx, 0, 0, 3, 0, 0, 0, 0, clip); });
            }
          }
          if (sp.line) {
            const d0 = sp.d0, d1 = sp.d1;
            h.put(0, cx, cy, R.w / 2, 0.25, I, 0.12 * k, 0, 0, 0, sIdx, 0, 0, 2, 0, 0, 0, 0, clip);
            for (const [a, b, tn, wait] of sp.spans) {
              const x0 = R.x + ((a - d0) / (d1 - d0)) * R.w, x1 = R.x + ((b - d0) / (d1 - d0)) * R.w;
              h.put(0, (x0 + x1) / 2, cy, Math.max(0.8, Math.abs(x1 - x0) / 2), R.h / 2 * (wait ? 0.55 : 1), tone(tn), (wait ? 0.55 : 0.8) * k, 0, 0, 0.8, sIdx, 0, 0, 4, 0, 0, 0, 0, clip);
            }
            if (Number.isFinite(sp.now)) { const x = R.x + ((sp.now - d0) / (d1 - d0)) * R.w; h.put(0, x, cy, 0.35, R.h / 2 + 4, T.lock, 0.75 * k, 0, 0, 0.5, sIdx, 0, 0, 4, 0, 0, 0, 0, clip); }
          }
          break;
        }
        case "switch": {
          // A switch: its plate, a knob that glides and the lit track behind it when on.
          const K = it.swK ?? 0, k = A * ent * (read(it).isOff ? 0.4 : 1), col = el.dataset.tone ? tone(el.dataset.tone) : T.lock;
          h.put(4, cx, cy, R.w / 2, R.h / 2 - 0.5, I, k, it.hover, it.press, 0, sIdx, 0, 0, 8, mix(0.035, 0.13, K), it.hover > 0.01 ? it.sweep : 1, it.flash, +(el.dataset.cut || 3), clip);
          const kw = Math.min(6.5, R.w / 5), kh = Math.max(3, R.h / 2 - 4), x0 = R.x + 3.5 + kw, x1 = R.x + R.w - 3.5 - kw, x = x0 + (x1 - x0) * K;
          if (K > 0.01) h.put(0, (R.x + 3 + x - kw) / 2, cy, Math.max(0.5, (x - kw - R.x - 3) / 2), 1, col, 0.45 * K * k, 0.6, 0, 0.5, sIdx, 0, 0, 4, 0, 0, 0, 0, clip);
          h.put(0, x, cy, kw, kh, K > 0.5 ? col : I, (0.32 + 0.63 * K) * k, 0, 0, 0.35 + 0.65 * K, sIdx, 0, 0, 7, 0, 0, 0, 0, clip);
          break;
        }
        case "check": {
          // A box: its plate lights when ticked (the tick is the CSS's ::after, upright).
          const K = it.swK ?? 0, k = A * ent * (read(it).isOff ? 0.4 : 1);
          h.put(4, cx, cy, R.w / 2, R.h / 2 - 0.5, K > 0.5 ? T.lock : I, k, it.hover, it.press, 0, sIdx, 0, 0, 6, mix(0.035, 0.16, K), it.hover > 0.01 ? it.sweep : 1, it.flash, +(el.dataset.cut || 2), clip);
          break;
        }
        case "screen": {
          // An opaque ground (a terminal's, a code view's) whose marks stand on it: drawn before the
          // layer's other marks. data-fill: its colour; data-frame: the frame's strength (0–1).
          const fill = el.dataset.fill && /^#[0-9a-f]{6}$/i.test(el.dataset.fill) ? hex(el.dataset.fill) : day ? SCREEN_D : SCREEN_N;
          L.screens.push([cx, cy, R.w / 2, R.h / 2, fill, A, el.dataset.frame !== undefined ? clamp(+el.dataset.frame || 0) : 1, day ? 0.05 : 0.42, el.dataset.cut !== undefined && el.dataset.cut !== "" ? +el.dataset.cut || 0 : 3, sIdx, clip]); // 3 unless data-cut; 0 square (revision 2)
          break;
        }
        case "card": {
          // A card: a plate of its own (no sheet slot), lit when pointed at, locked when selected,
          // with a row's state tick (data-state, data-agent, data-tick).
          const on = onOf(it), t = el.dataset.tone, col = t ? tone(t) : I, dis = read(it).isOff, k = A * ent * (dis ? 0.4 : 1);
          h.put(4, cx, cy, R.w / 2, R.h / 2 - 0.5, on ? T.lock : col, (on ? 0.9 : 1) * k, it.hover, it.press, 0, sIdx, 0, 0, 8, el.dataset.primary !== undefined ? 0.1 : on ? 0.06 : 0.03, it.hover > 0.01 ? it.sweep : 1, it.flash * (dis ? 0 : 1), el.dataset.cut !== undefined && el.dataset.cut !== "" ? +el.dataset.cut || 0 : 6, clip); // 6 unless data-cut; 0 square (revision 2)
          if (on) h.put(3, cx, cy, R.w / 2, R.h / 2, T.lock, 0.55 * k, 0, 0, Math.min(10, R.h / 3), sIdx, 0, 0, 10, 0, 0, 0, 0, clip);
          const st = el.dataset.state;
          if (st && STATE[st]) {
            const b = STATE[st](tone(el.dataset.agent || "claude"));
            const tx = R.x + (el.dataset.tick ? +el.dataset.tick : 6) + 1.5, th = Math.min(13, R.h * 0.34);
            h.put(1, tx, cy, 1.5, th, b.col, b.I * k, b.flow, b.breath, b.brk, sIdx, 0, 0, 18, it.phase, b.slow, b.done || 0, 0, clip);
            tickBreathes(b, it.phase);
          }
          break;
        }
        case "dot": {
          const col = tone(el.dataset.tone || "idle"), r0 = Math.min(R.w, R.h) / 2;
          const pulse = el.dataset.pulse !== undefined ? (still ? 0.9 : mix(0.62 + 0.38 * Math.sin((time + it.phase * 5) * 2.1), 0.9, calm)) : 1;
          if (el.dataset.pulse !== undefined) breathe();
          h.put(6, cx, cy, r0 * 3, r0 * 3, col, A * ent * pulse, r0 * 0.62, el.dataset.tone === "off" || el.dataset.tone === "idle" ? 0.4 : r0 * 0.9, 0, sIdx, 0, 0, r0 * 2, 0, 0, 0, 0, clip);
          if (el.dataset.ring !== undefined) h.put(2, cx, cy, r0, r0, col, A * ent * 0.5, 0.2, 0, 0, sIdx, 0, 0, 3, 0, 0, 0, 0, clip);
          break;
        }
        case "rule": {
          const across = R.w >= R.h, fade = el.dataset.fade;
          const k = A * ent * (el.dataset.k ? +el.dataset.k : 1);
          if (across) h.put(0, cx, cy, R.w / 2, 0.25, I, 0.16 * k, fade === "right" ? 0.85 : 0, fade === "both" ? 1 : 0, 0, sIdx, 0, 0, 2, 0, 0, 0, 0, clip);
          else h.put(0, cx, cy, 0.25, R.h / 2, I, 0.12 * k, 0, 0, 0, sIdx, 0, 0, 2, 0, 0, 0, 0, clip);
          break;
        }
      }
      if (it.lit > 0.003) {
        const e = it.lit * it.lit * (3 - 2 * it.lit);
        h.put(8, cx, cy, R.w / 2, R.h / 2, it.litCol, 0.16 * e * A, 1, 1, 0.3, sIdx, 0, 0, 2, 0, 0, 0, 0, clip);
        h.put(3, cx, cy, R.w / 2, R.h / 2, it.litCol, 0.7 * e * A, 0, 0, Math.min(10, R.h / 3), sIdx, 0, 0, 10, 0, 0, 0, 0, clip);
      }
      const pf = painters.get(el);
      if (pf) {
        const slotOf = slots.get(el) ?? sIdx;
        const put = (type, x, y, hw, hh, col, a, p1 = 0, p2 = 0, p3 = 0, z = 0, ck = 0, pad = 2, d = 0, e = 0, f = 0, g = 0, cl = clip) =>
          h.put(type, x, y, hw, hh, typeof col === "string" ? tone(col) : col || I, a * A, p1, p2, p3, slotOf, z, ck, pad, d, e, f, g, cl);
        try { pf({ put, R, A, ent, slot: slotOf, clip, time, still, born: it.born, ink: I, lock: T.lock, tone, animate: () => { animating = true; }, breathe: () => breathe(), tie: (pts, alpha, col, half = 3) => { if (alpha * A > 0.003) L.threads.push({ p: pts, from: 0, to: 1.02, col: typeof col === "string" ? tone(col) : col || I, alpha: alpha * A, half, tie: true }); } }); } catch (err) { console.error(err); painters.delete(el); }
      }
    }
    close();
    // The comets fly over everything.
    const top = { sheets: [], dials: [], threads: [], from: h.n, to: h.n, scrim: 0, a: 1 };
    for (const c of comets) {
      const to = typeof c.to === "function" ? c.to() : c.to;
      if (!to) continue;
      const f = c.from, dx = to[0] - f[0], t = c.t;
      const headT = inOut(Math.min(1, t)), tail = inOut(clamp((t - 0.3) / 1.02));
      const p = [f, [f[0] + dx * 0.32, f[1] - 60], [to[0] - dx * 0.12, to[1] - Math.min(150, Math.abs(to[1] - f[1]) * 0.6 + 40)], to], v = 1 - headT;
      const at = (i) => v * v * v * p[0][i] + 3 * v * v * headT * p[1][i] + 3 * v * headT * headT * p[2][i] + headT ** 3 * p[3][i];
      h.put(6, at(0), at(1), 22, 22, c.col, (1 - smooth(0.96, 1.12, t)) * smooth(0, 0.06, t), 1.8, 5, 0, 0);
      top.threads.push({ p, from: tail, to: Math.max(tail + 0.001, headT + 0.015), col: c.col, alpha: 1.3 * (1 - smooth(1, 1.3, t)), comet: true, half: 12 });
    }
    top.to = h.n;
    if (top.to > top.from || top.threads.length) layers.push(top);
    // The road's own room for the eye: the lens's middle.
    const lens = host ? host.lens() : { x: 0, y: 0, w: W, h: H };
    const cx = lens.x + lens.w / 2, cy = lens.y + lens.h / 2;
    return {
      time: still ? 0 : time, still: still ? 1 : calm, centre: [cx, cy], eye: [pointer.ex * 60, pointer.ey * 44],
      spot: [mix(cx, pointer.cx ?? cx, 0.9), mix(H * 0.25, pointer.cy ?? H * 0.25, 0.9)],
      layers, dim: dimK, dimCol: day ? [0.93, 0.935, 0.945] : [0.006, 0.008, 0.012],
    };
  }

  /** The box of the window the sheets need the road under (union of every sheet's, a margin round it). */
  function underBox() {
    let x0 = 1e9, y0 = 1e9, x1 = -1e9, y1 = -1e9, any = false;
    for (const it of items) {
      if ((it.kind !== "sheet" && it.kind !== "pane") || !it.shown) continue;
      any = true;
      x0 = Math.min(x0, it.r.x); y0 = Math.min(y0, it.r.y); x1 = Math.max(x1, it.r.x + it.r.w); y1 = Math.max(y1, it.r.y + it.r.h);
    }
    if (!any) return null;
    const M = 40;
    return [Math.max(0, x0 - M), Math.max(0, y0 - M), Math.min(W, x1 + M), Math.min(H, y1 + M)];
  }

  /* ---------- the loop ---------- */

  // ?freeze stands the world's clock (core/world.js) and the kit's (FREEZE) for shots; the kit draws on. KIT.freeze(true)
  // still stops the loop.
  let last = 0, lastDraw = 0, frames = 0, frozen = false, times = 1, holoOff = false;
  /** A modal dialog up (its root shown, more than half in): the road under it holds still. */
  const held = () => allRoots.some((r) => isModal(r) && (r._hA ?? 1) > 0.5);
  /** A pane on its way out (root._hLeave, its _hA between 0 and 1), or one that was the frame before. */
  let wasFading = false;
  function paneFading() {
    const f = roots.some((r) => r._hLeave && r._hA !== undefined && r._hA > 0.001 && r._hA < 0.999);
    const go = f || wasFading;
    wasFading = f;
    return go;
  }
  // The bench's parts: what a measured frame leaves out (null in every real frame).
  let PF = null;
  // ?noocc and ?slowsheet draw the frame the old way, for a look against the new one.
  const OCCLUDE_ON = !Q.has("noocc"), SLOW_SHEET = Q.has("slowsheet");
  const stats = { frame: [] };
  /* The app's road drives the frames (src/window/night/NightGround.vue): it hands its scene over
     while it draws one (attach) and asks before and after each pass on every page. Without one
     (Sade off the Overview, no WebGL 2, a lost context) the kit keeps the CSS glass and draws a frame
     of its own only when something changed. */
  let host = null; // { lens(), wake(), page(), rests(), unwatched() }

  /* ---------- the road's frame, after every other one ---------- */

  // The road (NightGround) draws the kit's light from the boxes the page reads at that moment. Every
  // other requestAnimationFrame callback (a panel's glide, a tab row's scroll, a list's slide, the
  // Vue update each one makes) moves the DOM in the same frame; one that ran after the road's would
  // move it under light drawn the frame before, a frame behind. So the road's own callback (the one
  // KIT.before is first called from) runs after them all: in a ResizeObserver's turn, which comes
  // after every callback of the frame, their microtasks and the layout, and before the paint. It is
  // given the frame's time. An observer made for the frame is the last one made, so its turn comes
  // after the page's own observers of the frame too.
  const rafs = typeof window !== "undefined" && window.requestAnimationFrame ? { ask: window.requestAnimationFrame.bind(window), drop: window.cancelAnimationFrame.bind(window) } : null;
  let running = null; // the callback the kit's requestAnimationFrame runs now
  const lateFns = new WeakSet(), lateQ = new Map();
  let lateArmed = 0, lateId = 0x40000000, lateTs = 0, lateEl = null, readLate = false;
  // The observer's turn was asked for and when (lateRO, lateAt). One that doesn't come while the
  // window shows frames (whatever kept it) lets the waiting callbacks run in a plain frame; three in a
  // row and the road's frames are plain from then on: late or not, the road never stops.
  let lateRO = null, lateAt = 0, lateDog = 0, lateMiss = 0, lateOff = false;
  function lateWatch() {
    lateDog = 0;
    if (!lateRO) return;
    if (performance.now() - lateAt < 250 || document.visibilityState !== "visible") { lateDog = setTimeout(lateWatch, 300); return; }
    lateRO.disconnect();
    lateRO = null;
    if (++lateMiss >= 3) lateOff = true;
    const q = [...lateQ.values()];
    lateQ.clear();
    for (const cb of q) rafs.ask((ts) => { running = cb; try { cb(ts); } finally { running = null; } });
  }
  function runLate(entries, ro) {
    ro.disconnect();
    if (ro === lateRO) { lateRO = null; lateMiss = 0; }
    const q = [...lateQ.values()];
    lateQ.clear();
    // The page is read first, while the layout is clean: before the road writes its own words (and
    // KIT.before, inside the road's callback, reads nothing more: no layout is forced after them).
    if (gl && !lost && host) { try { read0(); readLate = true; } catch (e) { console.error(e); } }
    try { for (const cb of q) { try { cb(lateTs); } catch (e) { setTimeout(() => { throw e; }); } } } finally { readLate = false; }
  }
  function armLate() {
    if (lateArmed) return;
    lateArmed = rafs.ask((ts) => {
      lateArmed = 0;
      lateTs = ts;
      if (!lateQ.size) return;
      if (!lateEl || !lateEl.isConnected) {
        lateEl = document.createElement("div");
        lateEl.setAttribute("aria-hidden", "true");
        lateEl.style.cssText = "position:fixed;left:0;top:0;width:1px;height:1px;visibility:hidden;pointer-events:none;contain:strict";
        document.documentElement.appendChild(lateEl);
      }
      lateRO = new ResizeObserver(runLate);
      lateRO.observe(lateEl);
      lateAt = performance.now();
      if (!lateDog) lateDog = setTimeout(lateWatch, 300);
    });
  }
  function lateFrames() {
    if (!rafs || typeof ResizeObserver === "undefined" || window.requestAnimationFrame._hud) return;
    const ask = function (cb) {
      if (!lateOff && lateFns.has(cb)) { const id = ++lateId; lateQ.set(id, cb); armLate(); return id; }
      return rafs.ask((ts) => { running = cb; try { cb(ts); } finally { running = null; } });
    };
    ask._hud = true;
    window.requestAnimationFrame = ask;
    window.cancelAnimationFrame = function (id) { if (!lateQ.delete(id)) rafs.drop(id); };
  }
  let started = false, cssRaf = 0, shot = null, occScene = null;
  function kick() {
    if (!started) return;
    if (gl && !lost && host) host.wake();
    else if (!cssRaf) cssRaf = requestAnimationFrame(cssFrame);
  }
  function cssFrame(t) {
    cssRaf = 0;
    if (gl && !lost && host) return;
    read0();
    modal();
    // Woken from rest (last 0): one frame's time, as the canvas's loop, which never rests, has.
    const dt = last ? clamp((t - last) / 1000, 0, 0.05) : 1 / 60;
    last = t;
    step(dt, false);
    glass();
    frames++;
    // While something of the kit's moves (a fold, whose own writes ask for nothing), frames go on.
    if (dirty-- > 0 || animating || movers || now() < measureUntil || paneFading()) cssRaf = requestAnimationFrame(cssFrame);
    // Stopped: the next frame, woken however long after, takes one frame's time (no first leap).
    else last = 0;
  }
  /** What the frame reads of the page: everything again when anything may have moved (a change in
   * the DOM, an animation that moves, a pane's fold), else what lies in the boxes that scrolled, else
   * a fading pane's holes; nothing at all when nothing changed. */
  function read0() {
    if (needScan) scan();
    const anim = moving();
    boxesMoved();
    const told = now() < measureUntil;
    if (told) wordsAll = true;
    if (needMeasure || told || (anim && (moverGeo || textChanged))) measure();
    else if (anim) measureMoved();
    else {
      if (turned.size) placeTurned();
      if (!(scrolled.size && placeScrolled()) && paneFading()) holes();
    }
  }
  /** Before the road's pass: the page read, the road's small copy put aside (kept from the frame
   * before when the road is the `same` as in it), opaque sheets into the depth buffer. */
  function before(sc, args, same = false) {
    const t = performance.now();
    if (running && !lateFns.has(running)) lateFns.add(running);
    // Without the kit's light (?nogl, a holo that wouldn't build) the CSS glass's own frame
    // (cssFrame) reads and steps the kit: stepped here as well, a fold ran twice as fast.
    if (lost || !holo) { lastDraw = t; shot = null; occScene = null; return; }
    if (!readLate) read0();
    modal();
    const dt = clamp((t - (lastDraw || t)) / 1000, 0, 0.05);
    lastDraw = t;
    if (dirty > 0) dirty--;
    step(dt, false);
    shot = null;
    occScene = null;
    if (lost || !holo) return;
    if (holo.W !== Math.max(1, Math.round(sc.w * sc.scale)) || holo.H !== Math.max(1, Math.round(sc.h * sc.scale))) holo.size(sc.w, sc.h, sc.scale);
    if (!lite && !same) holo.under(sc, args, underBox());
    shot = build(dimNow());
    holo.send(shot);
    holo.occluded = false;
    if (OCCLUDE_ON) { occScene = sc; sc.depthTest = holo.occlude(); }
  }
  /** After it: the light. How many more frames a second the kit wants, 0 for none; what moves wakes
   * the road at once (past its page cap), what only breathes waits for its rate, and asks for none
   * at rest. */
  function after() {
    if (occScene) occScene.depthTest = false;
    occScene = null;
    if (shot) holo.draw(shot);
    shot = null;
    frames++;
    const fast = dirty > 0 || animating || movers || now() < measureUntil || paneFading() || frames < 3;
    if (fast && host) host.wake();
    return fast ? BREATH : calm < 1 ? breathing : 0;
  }
  /** The road dimmed behind a page (none on the Overview), as the canvas's road.dim. */
  const dimNow = () => smooth(0, 1, host ? host.page() : 1) * (day ? 0.42 : 0.52);
  /** Without WebGL the CSS glass draws the meters: each bar and dial gets its value as --hv (0–1). */
  function glass() {
    for (const it of items) {
      if (it.kind === "spark") { cssSpark(it.el); continue; }
      if (it.kind !== "bar" && it.kind !== "dial") continue;
      const d = it.el.dataset, max = +d.max || 100, v = clamp((+d.v || 0) / max), g = d.ghost !== undefined && d.ghost !== "" ? clamp(+d.ghost / max) : null;
      const key = v + "|" + g;
      if (it._glass === key) continue;
      it._glass = key;
      it.el.style.setProperty("--hv", v.toFixed(3));
      if (g !== null) it.el.style.setProperty("--hg", g.toFixed(3)); else it.el.style.removeProperty("--hg");
      note(it.el, "style");
    }
  }
  function cssSpark(el) {
    if (el.classList.contains("fu-css")) return;
    for (const c of el.children) if (!c.classList.contains("hsk")) return; // the page draws its own
    const sp = sparkOf(el);
    if (el._hskCss === sp.key) return;
    el._hskCss = sp.key;
    let box = el.querySelector(":scope > .hsk");
    if (!sp.values.length && !sp.spans.length && !Number.isFinite(sp.now)) { if (box) box.remove(); return; }
    if (!box) { box = document.createElement("span"); box.className = "hsk"; box.setAttribute("aria-hidden", "true"); el.appendChild(box); }
    const pc = (v) => (v * 100).toFixed(2) + "%";
    let html = "";
    if (sp.values.length) {
      const vs = sp.values, lo = Math.min(0, ...vs), mx = Math.max(1e-6, ...vs), span = Math.max(1e-6, Math.max(0, mx) - lo), top = Math.max(Math.abs(lo), mx), n = vs.length, y0 = Math.max(0, mx) / span;
      html += vs.map((v, i) => { const hh = Math.max(0.03, Math.abs(v) / span); return `<b style="left:${pc((i + 0.18) / n)};width:${pc(0.64 / n)};top:${pc(v >= 0 ? y0 - hh : y0)};height:${pc(hh)};opacity:${(0.4 + 0.6 * (Math.abs(v) / top)).toFixed(2)}"></b>`; }).join("");
    }
    const at = (v) => (v - sp.d0) / (sp.d1 - sp.d0);
    for (const [a, b, tn, wait] of sp.spans) html += `<s class="${wait ? "w" : ""}" data-tone="${tn}" style="left:${pc(Math.min(at(a), at(b)))};width:${pc(Math.abs(at(b) - at(a)))}"></s>`;
    if (Number.isFinite(sp.now)) html += `<u style="left:${pc(at(sp.now))}"></u>`;
    box.innerHTML = html;
  }
  function resize() {
    W = innerWidth; H = innerHeight;
    dirty = 3;
  }

  /* ---------- the API ---------- */

  /** Once, in the window that has the road (NightGround's mount): the kit listens to the page. */
  function start() {
    if (started) return;
    started = true;
    lateFrames();
    mo.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ["class", "style", "open", "data-h", "data-hroot", "data-hcontent", "data-v", "data-on", "aria-selected", "aria-current", "aria-pressed", "aria-expanded", "aria-disabled", "hidden", "disabled", "data-state", ...DRAWN] });
    new MutationObserver(() => {
      const d = html.dataset.theme === "light";
      if (d !== day) setDay(d);
      const l = liteNow();
      if (l !== lite) { lite = l; dirty = 4; kick(); }
      const s = stillNow();
      if (s !== still) setStill(s);
    }).observe(html, { attributes: true, attributeFilter: ["data-theme", "data-ground", "data-look"] });
    // What restyles the whole page without a record of the page's: <html>'s attributes (the theme,
    // the surface, a class), the style sheets coming or changing, a font loaded.
    const restyle = () => { restyleAll = wordsAll = true; needMeasure = true; dirty = 3; kick(); };
    new MutationObserver(restyle).observe(html, { attributes: true });
    new MutationObserver(restyle).observe(document.head, { childList: true, subtree: true, characterData: true });
    if (document.fonts) document.fonts.addEventListener("loadingdone", restyle);
    // Words changed in place (a clock's, a count's): the words of the root they are in.
    new MutationObserver((list) => {
      for (const m of list) { const up = m.target.parentElement; if (!up) continue; const box = up.closest(INERT); touched.add(box || up); if (!box) textChanged = true; }
    }).observe(document.body, { characterData: true, subtree: true });
    // The attributes the style sheets cut or lift a box by that the page's observer doesn't hear
    // (a box growing to its height, a popover, a clip asked for): what is read of the element is read
    // again. So is a dialog's or a popover's shown in the top layer or taken out of it, which changes
    // no attribute.
    new MutationObserver((list) => { for (const m of list) { restyled.add(m.target); touched.add(m.target); } }).observe(document.body, { attributes: true, subtree: true, attributeFilter: ["data-growing", "popover", "data-hclip"] });
    document.addEventListener("contentvisibilityautostatechange", () => { needMeasure = true; dirty = 3; kick(); }, true);
    document.addEventListener("toggle", (e) => { const t = e.target; if (t && t.nodeType === 1) { restyled.add(t); touched.add(t); } }, true);
    T = day ? DUSK_T : NIGHT_T;
    // The root's look and ground as they are now: set before the kit listened (main.ts).
    lite = liteNow();
    if (stillNow() !== still) setStill(stillNow());
    html.classList.toggle("h-still", still);
    html.classList.toggle("h-frozen", FREEZE);
    resize();
    kick();
  }
  /** The road's scene, drawn now (NightGround: made, a new theme, a context back). */
  function attach(sc, h) {
    host = h;
    try {
      if (Q.has("nogl")) throw new Error("asked");
      gl = sc.gl;
      holo = new Holo(gl);
      holo.theme(sc.day);
      lost = false;
    } catch (e) {
      // Asked for (?nogl) is no fault; a failure is.
      if (!Q.has("nogl")) console.warn("kit: CSS glass instead", e && e.message);
      gl = null; holo = null; lost = true;
    }
    if (sc.day !== day) setDay(sc.day);
    html.classList.toggle("h-gl", !!gl && !lost);
    needScan = true; dirty = 3;
    if (cssRaf) { cancelAnimationFrame(cssRaf); cssRaf = 0; }
    kick();
  }
  /** The scene let go of (its canvas gone, its context lost): the CSS glass until the next. */
  function detach() {
    host = null; gl = null; holo = null; lost = true; shot = null; occScene = null;
    html.classList.remove("h-gl");
    dirty = 3;
    kick();
  }
  function setDay(d) {
    day = d;
    T = day ? DUSK_T : NIGHT_T;
    if (holo) holo.theme(day);
    dirty = 4;
    for (const f of subs.theme) f(day ? "dusk" : "night");
    kick();
  }
  function setTheme(name) { setDay(name === "dusk"); }
  function setStill(s) {
    still = !!s;
    html.classList.toggle("h-still", still);
    html.classList.toggle("h-frozen", FREEZE);
    dirty = 4;
    for (const f of subs.still) f(still);
    kick();
  }
  /** A root's light and words fade together (the kit reads root._hA; root._hLeave while it fades out,
   * so the hole it makes in the roots under it fades with it). data-hglass (the sidebar): its glass
   * stays, its words fade (--hw), the kit fades its marks. */
  function fade(root, to, secs, done) {
    const from = root._hA ?? 1, t0 = performance.now();
    root._hLeave = to <= 0.001;
    const glassy = root.dataset.hglass !== undefined;
    const tick = () => {
      const k = Math.min(1, (performance.now() - t0) / (Math.max(0.001, secs) * 1000));
      root._hA = from + (to - from) * (1 - (1 - k) ** 3);
      if (glassy) root.style.setProperty("--hw", String(root._hA));
      else if (root._hA >= 0.999) root.style.removeProperty("opacity");
      else root.style.opacity = String(root._hA);
      note(root, "style");
      // Whole again (a fade in, or back from a dim); never a fade out's first frame, still at 1,
      // which would drop its _hLeave and leave its hole whole to the end.
      if (root._hA >= 0.999 && !root._hLeave) { delete root._hA; root._hLeave = false; }
      dirty = 3; kick();
      if (k < 1) requestAnimationFrame(tick); else done && done();
    };
    tick();
  }
  /** A modal root (data-modal; a <dialog> while open) dims every root under it to 0.28, and the road's
   * words (#road-ink) with them; they come back as it goes. */
  const isModal = (r) => !!r && r.dataset.modal !== undefined && r.dataset.modal !== "0" && r.isConnected && !r.hidden && (r.tagName !== "DIALOG" || r.open);
  let dimmed = new Set();
  // Roots coming back from a dim, until they are whole again (their _hA gone): their glass stays whole
  // on the way back too, else it would drop to the dim and rise with the words.
  const undim = new Set();
  /** A root whose glass the kit draws whole whatever its _hA: the sidebar's (data-hglass), and one
   * dimmed under a modal or coming back from it; never one on its way out. */
  const glassWhole = (r) => !!r && (r.dataset.hglass !== undefined || ((dimmed.has(r) || undim.has(r)) && !r._hLeave));
  // When each open modal was first seen open: of two at the same z, the later one is over the other
  // (a dialog opened from a dialog). One that closes and opens again is new.
  const modalSeq = new Map();
  let modalN = 0;
  /** The open modals, each new one put over those open already: the browser draws the <dialog> opened
   * last on top whatever its data-z, so its layer (_hZ) is raised past theirs. Without it two of one z
   * masked nothing of each other, and the lower one's words showed through the upper. */
  function stack(top) {
    for (const m of [...modalSeq.keys()]) if (!top.includes(m)) modalSeq.delete(m);
    for (const m of top) {
      if (modalSeq.has(m)) continue;
      delete m._hZ;
      if (m.tagName === "DIALOG") {
        const under = Math.max(0, ...[...modalSeq.keys()].map(zOf));
        if (under >= zOf(m)) m._hZ = under + 0.01;
      }
      modalSeq.set(m, ++modalN);
    }
  }
  function modal() {
    const top = allRoots.filter(isModal);
    stack(top);
    const want = new Set();
    if (top.length) {
      // The uppermost modal stays lit; every root under it dims, a modal under it too (a base dialog
      // under its own dialog, as the canvas's goes to about 0.3).
      const over = (a, b) => zOf(a) > zOf(b) || (zOf(a) === zOf(b) && (modalSeq.get(a) ?? 0) > (modalSeq.get(b) ?? 0));
      const m = top.reduce((a, b) => (over(b, a) ? b : a));
      // A root that holds it in its own DOM, out of the top layer, is not dimmed (its opacity would take
      // the modal along).
      for (const r of allRoots) if (r !== m && over(m, r) && !(r.contains(m) && !topLayer(m))) want.add(r);
      const ink = document.getElementById("road-ink");
      if (ink) want.add(ink);
    }
    for (const r of want) if (!dimmed.has(r)) fade(r, 0.28, fadesOn() ? 0.2 : 0.01);
    for (const r of dimmed) if (!want.has(r) && r.isConnected) { fade(r, 1, fadesOn() ? 0.18 : 0.01); undim.add(r); }
    for (const r of undim) if (want.has(r) || r._hA === undefined || r._hLeave || !r.isConnected) undim.delete(r);
    dimmed = want;
  }
  /** Turns a sheet or pane over between two faces: `swap` runs at the half, when it stands edge on. */
  function fold(el, swap, opts = {}) {
    const it = S.get(el);
    if (!it || still) { swap && swap(); opts.done && opts.done(); return; }
    it.fold = { t: 0, dur: opts.dur || 0.38, swap, done: opts.done, swapped: false };
    dirty = 3;
  }
  /** A comet of light from an element (or a point) to an element, a point, or a lane of the road. */
  function comet(from, to, toneName, land, opts = {}) {
    const pt = (x) => {
      if (!x) return null;
      if (Array.isArray(x)) return x;
      if (x.lane !== undefined) return host && host.laneAt ? host.laneAt(x.lane) : null;
      const b = x.getBoundingClientRect();
      return [b.left + (opts.fromEdge === "left" ? 2 : b.width / 2), b.top + b.height / 2];
    };
    if (opts.light && to && to.nodeType === 1) {
      const was = land, lt = opts.light === true ? toneName : opts.light;
      land = () => { light(to, lt); was && was(); };
    }
    const f = pt(from);
    if (!f) { land && land(); return; }
    const target = to && to.lane !== undefined ? () => pt(to) : pt(to);
    if (still) { land && land(); return; }
    comets.push({ t: 0, dur: opts.dur || 0.72, from: f, to: target, col: tone(toneName), land });
    dirty = 3;
  }
  /** Lights an element a moment (the nearest one of the kit's around it): a row's light and a
   * bracket in a tone, fading over `secs` (a fresh row, a comet's landing). */
  function light(el, toneName = "white", secs = 1.4) {
    let n = el;
    while (n && n.nodeType === 1 && !S.get(n)) n = n.parentElement;
    const it = n && n.nodeType === 1 ? S.get(n) : null;
    if (!it) return false;
    it.lit = 1; it.litDur = secs; it.litCol = Array.isArray(toneName) ? toneName : tone(toneName);
    dirty = 3;
    return true;
  }
  /** Puts `html` into `el` keeping the elements that are there (by data-key, else by place and
   * tag), so their light never comes in again; a style is kept (a fold writes there). Returns
   * whether anything changed. */
  function morph(el, html) {
    if (el._hmorph === html) return false;
    el._hmorph = html;
    const t = document.createElement(el.tagName);
    t.innerHTML = html;
    morphKids(el, t);
    return true;
  }
  function morphNode(a, b) {
    if (a.nodeType === 3) { if (a.nodeValue !== b.nodeValue) a.nodeValue = b.nodeValue; return; }
    for (const at of [...a.attributes]) if (!b.hasAttribute(at.name) && at.name !== "style") a.removeAttribute(at.name);
    for (const at of [...b.attributes]) if (a.getAttribute(at.name) !== at.value) a.setAttribute(at.name, at.value);
    morphKids(a, b);
  }
  function morphKids(a, b) {
    const old = [...a.childNodes], keyed = new Map(), want = [...b.childNodes];
    for (const n of old) if (n.nodeType === 1 && n.dataset.key) keyed.set(n.dataset.key, n);
    const used = new Set();
    let i = 0;
    want.forEach((n, j) => {
      let m = null;
      if (n.nodeType === 1 && n.dataset.key) m = keyed.get(n.dataset.key) || null;
      else { while (i < old.length && (used.has(old[i]) || (old[i].nodeType === 1 && old[i].dataset.key))) i++; const c = old[i]; if (c && c.nodeType === n.nodeType && (c.nodeType !== 1 || c.tagName === n.tagName)) { m = c; i++; } }
      if (m && m.nodeType === 1 && m.tagName !== n.tagName) m = null;
      const at = a.childNodes[j];
      if (m) { used.add(m); morphNode(m, n); if (m !== at) a.insertBefore(m, at || null); }
      else a.insertBefore(n.cloneNode(true), at || null);
    });
    for (const n of old) if (!used.has(n) && n.parentNode === a) a.removeChild(n);
  }
  /** Reads a sheet again: a bar of light passes down it (its content changed). */
  function rescan(el) { const it = S.get(el); if (it && !still) { it.scanT = 0; dirty = 3; } }
  /** New content under `root`: its sheets and marks come in as if just born (the entrance); those of
   * a root marked data-hwhole stand whole (wholeRoot). */
  function enter(root, delay = 0) {
    scan();
    for (const it of items) if (root.contains(it.el)) it.born = FREEZE || wholeRoot(it.el) || steady(it.el) ? -1e4 : time + delay + (+it.el.dataset.delay || 0);
    dirty = 3;
  }

  /** A window of the kit's own shown again (lib/hud/bare): its popup comes in as a menu opens (make,
   * scan's popping): the glass whole, the rim drawn round and the frontier sweeping, each element after
   * its data-delay, and unless the system fades the window in itself, glass and words over POP_IN. */
  function reopen(root, fadeIn = true) {
    if (!root) return;
    if (fadeIn && fadesOn() && !FREEZE) { root._hA = 0; root.style.opacity = "0"; fade(root, 1, POP_IN); }
    else if (root._hA !== undefined) { delete root._hA; root._hLeave = false; root.style.removeProperty("opacity"); note(root, "style"); }
    enter(root, 0);
    kick();
  }
  /** Such a window hidden: its popup unseen until reopen, so a show never starts from its last frame. */
  function shut(root) {
    if (!root || !fadesOn() || FREEZE) return;
    root._hA = 0;
    root._hLeave = false;
    root.style.opacity = "0";
    note(root, "style");
    dirty = 3;
    kick();
  }

  const api = {
    start, attach, detach, before, after, held, fade, setTheme, setStill, fold, comet, rescan, enter, reopen, shut, tone,
    /** A page's own marks for one of its `data-h` elements, drawn right after that element's own, on
     * its sheet: fn({put, R, A, ent, slot, clip, time, still, born, ink, lock, tone, animate}). `put(type,
     * x, y, hw, hh, tone|rgb, alpha, p1, p2, p3, z, ck, pad, …)` places one mark in CSS pixels (its
     * alpha times the root's). Pass null to remove it. See KIT.md for the mark types. */
    paint: (el, fn) => { if (fn) painters.set(el, fn); else painters.delete(el); dirty = 3; },
    get day() { return day; }, get still() { return still; }, get gl() { return !!gl && !lost; }, get time() { return time; },
    onTheme: (f) => { subs.theme.push(f); return () => { const i = subs.theme.indexOf(f); if (i >= 0) subs.theme.splice(i, 1); }; },
    onStill: (f) => { subs.still.push(f); return () => { const i = subs.still.indexOf(f); if (i >= 0) subs.still.splice(i, 1); }; },
    dirty: () => { needMeasure = true; wordsAll = true; dirty = 3; }, touch: (ms = 600) => { measureUntil = Math.max(measureUntil, now() + ms / 1000); dirty = 3; },
    item: (el) => S.get(el), _stats: stats, get _items() { return items; },
    /** Told in each frame that reads the kit's boxes again, before it reads them (lib/hud/follow). */
    onPlaced: (f) => { onPlaced.add(f); return () => onPlaced.delete(f); }, get started() { return started; },
    light, morph, get NS() { return NS; },
    clamp, smooth, out3, inOut, mix,
  };
  // What a page asks of the kit wants a frame.
  for (const k of ["paint", "fold", "comet", "rescan", "enter", "dirty", "touch", "light"]) { const f = api[k]; api[k] = (...a) => { const r = f(...a); kick(); return r; }; }
  return api;
})();
