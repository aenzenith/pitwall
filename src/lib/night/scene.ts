// The night's road, drawn with WebGL 2 (Gece yayını): the Overview's own page, and what the main
// window stands on in the dark theme. Now is the bright line across the road; what is ahead comes in
// from the horizon, what is done slides under the camera. Everything that glows is a point sprite:
// at night it is light added to the dark, drawn twice (once mirrored under the road and stretched,
// for the wet asphalt, then as itself). The light theme (`DAY`) has the dusk instead (G2
// Alacakaranlık, the user's pick of 28 Nov): a blue-grey evening over a mid-tone asphalt, dark enough
// that the same sprites are still light added to it, with a fainter mirror; it fades in from the
// light window's own ground.
//
// The canvas covers the whole window, while the road is centred on the page's own room: the lens is
// shifted by the sidebar's width and the terminal panel's height (`shift`), so nothing has to be
// laid out twice. Pure drawing: what is on the road comes from the painter (lib/night/paint).

/** How far the road reaches, in world units: the horizon. */
export const FAR = 66;
/** The vertical field of view, in radians (50°). */
export const FOV = 0.87;

const SKY_VS = `in vec2 aP; out vec2 vP;
void main(){ vP = aP; gl_Position = vec4(aP, 0., 1.); }`;

const SKY_FS = `precision highp float;
in vec2 vP; out vec4 o;
uniform mat4 uInv; uniform vec3 uEye; uniform float uTime; uniform float uIntro;
float h21(vec2 p){ p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }
void main(){
  vec4 w = uInv * vec4(vP, 1., 1.);
  vec3 d = normalize(w.xyz / w.w - uEye);
  float y = d.y;
#ifdef DAY
  // The dusk: a warm grey along the skyline under a blue-grey evening, the first few stars high up.
  vec3 top = vec3(.36, .41, .52), mid = vec3(.55, .57, .65), hor = vec3(.78, .70, .66);
  vec3 c = mix(hor, mid, smoothstep(-.02, .14, y));
  c = mix(c, top, smoothstep(.12, .6, y));
  c += vec3(.10, .055, .02) * exp(-abs(y - .004) * 26.);
  vec2 sp = vec2(atan(d.x, -d.z) * 320., y * 320.);
  vec2 id = floor(sp); vec2 f = fract(sp) - .5;
  float s = h21(id);
  float star = step(.996, s) * smoothstep(.42, 0., length(f)) * smoothstep(.18, .5, y);
  c += vec3(.85, .9, 1.) * star * (.5 + .5 * sin(uTime * (.7 + s * 2.4) + s * 50.)) * .35;
  o = vec4(mix(vec3(.969, .973, .976), c, uIntro), 1.);
#else
  vec3 top = vec3(.006, .008, .015), mid = vec3(.018, .027, .048), hor = vec3(.050, .073, .114);
  vec3 c = mix(hor, mid, smoothstep(-.02, .11, y));
  c = mix(c, top, smoothstep(.09, .55, y));
  c += vec3(.050, .072, .112) * exp(-abs(y - .004) * 30.);
  c += vec3(.030, .022, .016) * exp(-abs(y - .002) * 90.) * smoothstep(.9, .2, abs(d.x));
  vec2 sp = vec2(atan(d.x, -d.z) * 320., y * 320.);
  vec2 id = floor(sp); vec2 f = fract(sp) - .5;
  float s = h21(id);
  float star = step(.9875, s) * smoothstep(.42, 0., length(f)) * smoothstep(.03, .32, y);
  float tw = .55 + .45 * sin(uTime * (.7 + s * 2.4) + s * 50.);
  c += vec3(.72, .80, 1.) * star * tw * (.22 + .78 * fract(s * 97.));
  o = vec4(c * uIntro, 1.);
#endif
}`;

const ROAD_VS = `in vec2 aP; uniform mat4 uVP; out vec3 vW;
void main(){ vW = vec3(aP.x, 0., aP.y); gl_Position = uVP * vec4(vW, 1.); }`;

const ROAD_FS = `precision highp float;
in vec3 vW; out vec4 o;
uniform vec3 uEye;
uniform float uNow, uK, uKp, uIntro, uFar;
// The road's edges across; the lines between its lanes (four to a vector, uEdges of them); the
// lane pointed at and the one looked at, by their edges (none: an empty span).
uniform vec2 uRoad, uHot, uFocus;
uniform vec4 uEdge[8]; uniform float uEdges;
// The lines between a lane's sub-lanes: where, and how strongly each shows (two to a vector); and
// where, nearer the camera than now, they are gone.
uniform vec4 uDiv[16]; uniform float uDivs, uDivNear;
uniform vec4 uDrop; uniform vec3 uDropCol; uniform vec2 uPads;
uniform vec3 uDry;
// Each lane's pool of light, and its middle and width.
uniform vec4 uPool[8]; uniform vec2 uPoolAt[8]; uniform float uPools;
float h21(vec2 p){ p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }
float line(float d, float w, float fw){ return 1. - smoothstep(w - fw, w + fw, d); }
// The sky as SKY_FS draws it along a look (its stars left out): the ground far off melts into it,
// so the skyline's glow goes on over the ground with no edge where the asphalt ends.
vec3 skyAt(vec3 d){
  float y = d.y;
#ifdef DAY
  vec3 top = vec3(.36, .41, .52), mid = vec3(.55, .57, .65), hor = vec3(.78, .70, .66);
  vec3 c = mix(hor, mid, smoothstep(-.02, .14, y));
  c = mix(c, top, smoothstep(.12, .6, y));
  return c + vec3(.10, .055, .02) * exp(-abs(y - .004) * 26.);
#else
  vec3 top = vec3(.006, .008, .015), mid = vec3(.018, .027, .048), hor = vec3(.050, .073, .114);
  vec3 c = mix(hor, mid, smoothstep(-.02, .11, y));
  c = mix(c, top, smoothstep(.09, .55, y));
  c += vec3(.050, .072, .112) * exp(-abs(y - .004) * 30.);
  return c + vec3(.030, .022, .016) * exp(-abs(y - .002) * 90.) * smoothstep(.9, .2, abs(d.x));
#endif
}
void main(){
  float x = vW.x;
  float z = vW.z;
  float tAbs = uNow + (z <= 0. ? -z / uK : -z / uKp);
  float dist = length(vW - uEye);
  vec2 g = vec2(vW.x, z - uNow * uK);
  float n = h21(floor(g * 34.)) * .5 + h21(floor(g * 7.)) * .5;
  bool road = x >= uRoad.x && x <= uRoad.y;
  vec3 v = normalize(vW - uEye);
  float graze = pow(1. - abs(v.y), 7.);
  bool hot = x >= uHot.x && x < uHot.y;
  bool focus = x >= uFocus.x && x < uFocus.y;
  float fwx = fwidth(x);
  float fwz = fwidth(z);
#ifdef DAY
  // A mid-tone asphalt, darker than the field beside it; its marks pale paint, the evening's
  // skyline where it grazes the eye.
  vec3 haze = vec3(.78, .70, .66);
  vec3 ink = vec3(.86, .88, .92);
  vec3 c = road ? vec3(.285, .300, .345) + n * .022 : vec3(.355, .365, .395) + n * .02;
  c = mix(c, haze, graze * (road ? .55 : .7));
#else
  vec3 c = road ? vec3(.019, .023, .030) + n * .010 : vec3(.009, .011, .015) + n * .006;
  c += vec3(.050, .072, .110) * graze * (road ? .9 : .5);
#endif
  if (road) {
    float ds = 1e3;
    for (int i = 0; i < 32; i++) {
      if (float(i) >= uEdges) break;
      ds = min(ds, abs(x - uEdge[i >> 2][i & 3]));
    }
    float sep = line(ds, .014, fwx);
    float de = min(x - uRoad.x, uRoad.y - x);
    float edge = line(de, .03, fwx);
    float k = z <= 0. ? uK : uKp;
    float dh = abs(fract(tAbs / 30. + .5) - .5) * 30. * k;
    float hour = abs(fract(tAbs / 60. + .5) - .5) < .26 ? 1. : 0.;
#ifdef DAY
    if (hot) c += vec3(.018, .02, .026);
    c = mix(c, ink, sep * .28 + edge * .62);
    c = mix(c, ink, line(dh, .012, fwz) * mix(.06, .15, hour));
#else
    if (hot) c += vec3(.010, .014, .022);
    c += vec3(.30, .34, .40) * sep * .30 + vec3(.55, .60, .68) * edge * .42;
    c += vec3(.40, .46, .56) * line(dh, .012, fwz) * mix(.07, .20, hour);
#endif
    // A lane split into sub-lanes: an unbroken hairline between them, thinner and dimmer than the
    // lines between lanes, strongest at now where the lights stand, gone a little way ahead
    // (DIV_FAR, the same on the screen whatever the horizon) and a third of the way from now down
    // to the room's bottom (uDivNear).
    const float DIV_FAR = 5.5;
    if (uDivs > 0. && z > -DIV_FAR && z < uDivNear) {
      float dv = 0.;
      for (int i = 0; i < 32; i++) {
        if (float(i) >= uDivs) break;
        vec4 p = uDiv[i >> 1];
        vec2 d = (i & 1) == 0 ? p.xy : p.zw;
        dv = max(dv, line(abs(x - d.x), .008, fwx) * d.y);
      }
      float near = smoothstep(-DIV_FAR, -.5, z) * (1. - smoothstep(.15, uDivNear, z));
#ifdef DAY
      c = mix(c, ink, dv * near * .16);
#else
      c += vec3(.36, .40, .48) * dv * near * .14;
#endif
    }
    if (uDrop.w > 0. && x >= uDrop.x && x < uDrop.y) {
      float inNow = step(uPads.x, z) * step(z, .9);
      float inRef = step(abs(z - uPads.y), 1.1);
      float on = uDrop.z > .5 ? inRef : inNow;
      float off = uDrop.z > .5 ? inNow : inRef;
#ifdef DAY
      c += uDropCol * (on * .2 + off * .06 + .026) * uDrop.w;
#else
      c += uDropCol * (on * .17 + off * .05 + .022) * uDrop.w;
#endif
    }
    if (uDry.z > .5 && z < uDry.x && z > uDry.y) {
      float st = step(.5, fract((vW.x + z - uNow * uK) * 1.4));
#ifdef DAY
      c += vec3(.62, .10, .10) * (.05 + .06 * st);
#else
      c += vec3(.55, .09, .09) * (.04 + .05 * st);
#endif
    }
#ifdef DAY
    if (focus) c += vec3(.034, .038, .05);
#else
    if (focus) c += vec3(.024, .030, .044);
#endif
  }
  for (int i = 0; i < 8; i++) {
    if (float(i) >= uPools) break;
    vec4 p = uPool[i];
    if (p.a <= 0.) continue;
    vec2 q = vec2((vW.x - uPoolAt[i].x) / uPoolAt[i].y, (z + .25) * .5);
#ifdef DAY
    c += p.rgb * p.a * exp(-dot(q, q) * 1.5) * .26;
#else
    c += p.rgb * p.a * exp(-dot(q, q) * 1.5) * .20;
#endif
  }
  float dn = abs(z);
  float onRoad = road ? 1. : 0.;
#ifdef DAY
  c = mix(c, vec3(.99, .97, .94), line(dn, max(.02, fwz * .9), fwz) * onRoad * .85);
  c += vec3(.55, .5, .45) * exp(-dn * 2.4) * .06 * mix(.3, 1., onRoad);
  if (z > 0.) c *= mix(1., .8, smoothstep(0., 3.2, z));
  c = mix(c, skyAt(v), smoothstep(uFar * .28, uFar, dist));
  o = vec4(mix(vec3(.969, .973, .976), c, uIntro), 1.);
#else
  c += vec3(.85, .90, 1.) * line(dn, .022, fwz) * onRoad * .72 + vec3(.25, .32, .45) * exp(-dn * 2.4) * .10 * mix(.3, 1., onRoad);
  if (z > 0.) c *= mix(1., .6, smoothstep(0., 3.2, z));
  c = mix(c, skyAt(v), smoothstep(uFar * .30, uFar, dist));
  o = vec4(c * uIntro, 1.);
#endif
}`;

const SPR_VS = `in vec4 aP; in vec4 aC;
uniform mat4 uVP; uniform float uScale, uMirror, uFar, uIntro, uMaxPx; uniform vec3 uEye;
out vec4 vC; out float vM;
void main(){
  vec3 p = aP.xyz; float a = aC.a; float size = abs(aP.w);
  if (uMirror > .5) { a *= .30 * exp(-p.y * .32); p.y = -p.y; }
#ifdef DAY
  // The dusk's road is lit already: a little less of each light, and half the night's mirror.
  a *= uMirror > .5 ? .35 : .76;
#endif
  gl_Position = uVP * vec4(p, 1.);
  float w = max(gl_Position.w, .001);
  float px = size * uScale / w;
  if (uMirror > .5) px *= 1.3;
  a *= min(1., px * px / 9.);
  px = clamp(px, 3., uMaxPx);
  if (aP.w >= 0.) a *= 1. - smoothstep(uFar * .42, uFar, length(p - uEye));
  gl_PointSize = px;
  a *= uIntro;
  vC = vec4(aC.rgb * a, a); vM = uMirror;
}`;

const SPR_FS = `precision mediump float;
in vec4 vC; in float vM; out vec4 o;
void main(){
  vec2 q = gl_PointCoord - .5;
  // A reflection is drawn long down its square; its light runs out before the square's top and
  // bottom, so no edge of the square shows across the glow.
  float edge = 1.;
  if (vM > .5) { edge = 1. - smoothstep(.15, 1., abs(q.y) * 2.); q.y *= .42; }
  float r = length(q) * 2.;
  float a = exp(-r * r * 4.6) * (1. - smoothstep(.85, 1., r)) * edge;
  o = vec4(vC.rgb * a, vC.a * a);
}`;

/** What a frame draws besides the sprites: the clock, the road's scale and lanes, and the marks the
 * road itself carries (the lane pointed at, the one looked at, a card held over its lane, the fuel's
 * dry stretch, each lane's pool of light). */
export type Frame = {
  /** Seconds the scene has run: what twinkles and pulses. */
  time: number;
  /** 0–1: the scene fading in. */
  intro: number;
  /** Now, in minutes (the road's own clock: lib/night/paint). */
  now: number;
  /** World units a minute ahead, and behind. */
  k: number;
  kp: number;
  /** The road's edges across (lib/night/layout: the lanes as they stand this frame), the lines
   * between its lanes (`edgeCount` of them) and those between a lane's sub-lanes, each with how
   * strongly it shows (`divCount` pairs). */
  road: [number, number];
  edges: Float32Array;
  edgeCount: number;
  divs: Float32Array;
  divCount: number;
  /** Where, nearer the camera than now (z), the lines between sub-lanes are gone. */
  divNear: number;
  /** The lane pointed at, and the one looked at, by their edges across (none: [1, 0]). */
  hot: [number, number];
  focus: [number, number];
  /** A card held over its lane: [its lane's edges across, 1 at the refill / 0 now, 1 while held]. */
  drop: [number, number, number, number];
  dropCol: [number, number, number];
  /** Where now's pad begins, and the refill's pad's middle (z). */
  pads: [number, number];
  /** The dry stretch before a refill: [from z, to z, 1 when there is one]. */
  dry: [number, number, number];
  /** Each lane's pool of light: rgb and strength, 8 lanes; its middle and width (`pools` of them). */
  pool: Float32Array;
  poolAt: Float32Array;
  pools: number;
};

type Program = { program: WebGLProgram; at: (name: string) => WebGLUniformLocation | null };

function compile(gl: WebGL2RenderingContext, type: number, source: string): WebGLShader {
  const shader = gl.createShader(type);
  if (!shader) throw new Error("night: no shader");
  gl.shaderSource(shader, source);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
    const log = gl.getShaderInfoLog(shader);
    gl.deleteShader(shader);
    throw new Error(`night: ${log}`);
  }
  return shader;
}

/** A program from its two sources, the day's with `DAY` defined (after the version line, which must
 * come first). */
function program(gl: WebGL2RenderingContext, vertex: string, fragment: string, day: boolean): Program {
  const head = `#version 300 es\n${day ? "#define DAY\n" : ""}`;
  const vs = compile(gl, gl.VERTEX_SHADER, head + vertex);
  const fs = compile(gl, gl.FRAGMENT_SHADER, head + fragment);
  const made = gl.createProgram();
  if (!made) throw new Error("night: no program");
  gl.attachShader(made, vs);
  gl.attachShader(made, fs);
  gl.linkProgram(made);
  // Linked (or not), the shaders aren't needed on their own.
  gl.deleteShader(vs);
  gl.deleteShader(fs);
  if (!gl.getProgramParameter(made, gl.LINK_STATUS)) {
    const log = gl.getProgramInfoLog(made);
    gl.deleteProgram(made);
    throw new Error(`night: ${log}`);
  }
  const cache = new Map<string, WebGLUniformLocation | null>();
  return {
    program: made,
    at: (name) => {
      if (!cache.has(name)) cache.set(name, gl.getUniformLocation(made, name));
      return cache.get(name) ?? null;
    },
  };
}

function perspective(fov: number, aspect: number, near: number, far: number): Float32Array {
  const t = 1 / Math.tan(fov / 2);
  const nf = 1 / (near - far);
  return new Float32Array([t / aspect, 0, 0, 0, 0, t, 0, 0, 0, 0, (far + near) * nf, -1, 0, 0, 2 * far * near * nf, 0]);
}

function lookAt(eye: number[], centre: number[], up: number[]): Float32Array {
  let zx = eye[0] - centre[0];
  let zy = eye[1] - centre[1];
  let zz = eye[2] - centre[2];
  let l = Math.hypot(zx, zy, zz);
  zx /= l;
  zy /= l;
  zz /= l;
  let xx = up[1] * zz - up[2] * zy;
  let xy = up[2] * zx - up[0] * zz;
  let xz = up[0] * zy - up[1] * zx;
  l = Math.hypot(xx, xy, xz);
  xx /= l;
  xy /= l;
  xz /= l;
  const yx = zy * xz - zz * xy;
  const yy = zz * xx - zx * xz;
  const yz = zx * xy - zy * xx;
  return new Float32Array([
    xx,
    yx,
    zx,
    0,
    xy,
    yy,
    zy,
    0,
    xz,
    yz,
    zz,
    0,
    -(xx * eye[0] + xy * eye[1] + xz * eye[2]),
    -(yx * eye[0] + yy * eye[1] + yz * eye[2]),
    -(zx * eye[0] + zy * eye[1] + zz * eye[2]),
    1,
  ]);
}

function multiply(a: Float32Array, b: Float32Array): Float32Array {
  const out = new Float32Array(16);
  for (let c = 0; c < 4; c++) {
    for (let r = 0; r < 4; r++) {
      let s = 0;
      for (let k = 0; k < 4; k++) s += a[k * 4 + r] * b[c * 4 + k];
      out[c * 4 + r] = s;
    }
  }
  return out;
}

function invert(a: Float32Array): Float32Array {
  const [a00, a01, a02, a03, a10, a11, a12, a13, a20, a21, a22, a23, a30, a31, a32, a33] = a;
  const b00 = a00 * a11 - a01 * a10;
  const b01 = a00 * a12 - a02 * a10;
  const b02 = a00 * a13 - a03 * a10;
  const b03 = a01 * a12 - a02 * a11;
  const b04 = a01 * a13 - a03 * a11;
  const b05 = a02 * a13 - a03 * a12;
  const b06 = a20 * a31 - a21 * a30;
  const b07 = a20 * a32 - a22 * a30;
  const b08 = a20 * a33 - a23 * a30;
  const b09 = a21 * a32 - a22 * a31;
  const b10 = a21 * a33 - a23 * a31;
  const b11 = a22 * a33 - a23 * a32;
  const det = 1 / (b00 * b11 - b01 * b10 + b02 * b09 + b03 * b08 - b04 * b07 + b05 * b06);
  return new Float32Array([
    (a11 * b11 - a12 * b10 + a13 * b09) * det,
    (a02 * b10 - a01 * b11 - a03 * b09) * det,
    (a31 * b05 - a32 * b04 + a33 * b03) * det,
    (a22 * b04 - a21 * b05 - a23 * b03) * det,
    (a12 * b08 - a10 * b11 - a13 * b07) * det,
    (a00 * b11 - a02 * b08 + a03 * b07) * det,
    (a32 * b02 - a30 * b05 - a33 * b01) * det,
    (a20 * b05 - a22 * b02 + a23 * b01) * det,
    (a10 * b10 - a11 * b08 + a13 * b06) * det,
    (a01 * b08 - a00 * b10 - a03 * b06) * det,
    (a30 * b04 - a31 * b02 + a33 * b00) * det,
    (a21 * b02 - a20 * b04 - a23 * b00) * det,
    (a11 * b07 - a10 * b09 - a12 * b06) * det,
    (a00 * b09 - a01 * b07 + a02 * b06) * det,
    (a31 * b01 - a30 * b03 - a32 * b00) * det,
    (a20 * b03 - a21 * b01 + a22 * b00) * det,
  ]);
}

/** Sprites a frame holds at most. */
const CAPACITY = 16000;

export class Scene {
  readonly gl: WebGL2RenderingContext;
  readonly canvas: HTMLCanvasElement;
  /** The day's road (the light theme), or the night's. */
  readonly day: boolean;
  /** The canvas's size in CSS pixels, and its pixels to each. */
  w = 1;
  h = 1;
  scale = 1;
  /** The lens's shift, as shares of the canvas: the sidebar's width across, the panel's height up. */
  shift: [number, number] = [0, 0];
  /** How near the lens draws: below 1 the whole picture is smaller about the lens's centre, the
   * road and its lights alike (the Overview fits the road into the room its panels leave). */
  zoom = 1;
  eye: number[] = [0, 5, 13];
  private vp: Float32Array = new Float32Array(16);
  private inv: Float32Array = new Float32Array(16);
  /** The camera as it stands when the pointer doesn't lean it (`project`'s `still`). */
  private still: Float32Array = new Float32Array(16);
  private sky: Program;
  private road: Program;
  private sprites: Program;
  private skyArray: WebGLVertexArrayObject;
  private roadArray: WebGLVertexArrayObject;
  private spriteArray: WebGLVertexArrayObject;
  private spriteBuffer: WebGLBuffer;
  private buffers: WebGLBuffer[] = [];
  private maxPx: number;
  private data = new Float32Array(CAPACITY * 8);
  private count = 0;
  /** The sprites the wet road mirrors: those put before `unmirrored` was called (all, without). */
  private mirrored = -1;

  /** Throws when the machine gives no WebGL 2, or a program can't be made: the caller draws no
   * scene then. */
  constructor(canvas: HTMLCanvasElement, day: boolean) {
    const gl = canvas.getContext("webgl2", { antialias: true, alpha: false, powerPreference: "high-performance" });
    if (!gl) throw new Error("night: no WebGL 2");
    this.gl = gl;
    this.canvas = canvas;
    this.day = day;
    this.sky = program(gl, SKY_VS, SKY_FS, day);
    this.road = program(gl, ROAD_VS, ROAD_FS, day);
    this.sprites = program(gl, SPR_VS, SPR_FS, day);
    const range = gl.getParameter(gl.ALIASED_POINT_SIZE_RANGE) as Float32Array | null;
    this.maxPx = Math.min(420, range?.[1] || 64);

    const array = (made: Program, data: Float32Array): WebGLVertexArrayObject => {
      const vao = gl.createVertexArray();
      if (!vao) throw new Error("night: no vertex array");
      gl.bindVertexArray(vao);
      const buffer = gl.createBuffer();
      if (!buffer) throw new Error("night: no buffer");
      this.buffers.push(buffer);
      gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
      gl.bufferData(gl.ARRAY_BUFFER, data, gl.STATIC_DRAW);
      const at = gl.getAttribLocation(made.program, "aP");
      gl.enableVertexAttribArray(at);
      gl.vertexAttribPointer(at, 2, gl.FLOAT, false, 0, 0);
      gl.bindVertexArray(null);
      return vao;
    };
    this.skyArray = array(this.sky, new Float32Array([-1, -1, 3, -1, -1, 3]));
    // The ground goes on a whole road's length past the furthest moment the camera flies to (it
    // stops 12 short of FAR, window/night/NightGround), and far out to the sides: its edges are
    // always deep in the haze, where it takes the sky's colours (ROAD_FS: `skyAt`), and never
    // show as a line across the road or a corner beside it.
    const X = 400;
    const near = -2 * FAR - 14;
    const far = 22;
    this.roadArray = array(this.road, new Float32Array([-X, near, X, near, X, far, -X, near, X, far, -X, far]));

    const vao = gl.createVertexArray();
    const buffer = gl.createBuffer();
    if (!vao || !buffer) throw new Error("night: no sprite buffer");
    this.spriteArray = vao;
    this.spriteBuffer = buffer;
    gl.bindVertexArray(vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
    gl.bufferData(gl.ARRAY_BUFFER, this.data.byteLength, gl.DYNAMIC_DRAW);
    const position = gl.getAttribLocation(this.sprites.program, "aP");
    const colour = gl.getAttribLocation(this.sprites.program, "aC");
    gl.enableVertexAttribArray(position);
    gl.vertexAttribPointer(position, 4, gl.FLOAT, false, 32, 0);
    gl.enableVertexAttribArray(colour);
    gl.vertexAttribPointer(colour, 4, gl.FLOAT, false, 32, 16);
    gl.bindVertexArray(null);
  }

  /** The canvas's size in CSS pixels, and how many of its own pixels to each. */
  resize(w: number, h: number, scale: number): void {
    this.w = Math.max(1, w);
    this.h = Math.max(1, h);
    this.scale = scale;
    const width = Math.max(1, Math.round(this.w * scale));
    const height = Math.max(1, Math.round(this.h * scale));
    if (this.canvas.width !== width) this.canvas.width = width;
    if (this.canvas.height !== height) this.canvas.height = height;
  }

  /** Where the camera stands and looks; `still`, where it would without the pointer's lean. */
  camera(eye: number[], at: number[], still: [number[], number[]] = [eye, at]): void {
    this.eye = eye;
    const projection = perspective(FOV, this.w / this.h, 0.1, 200);
    projection[0] *= this.zoom;
    projection[5] *= this.zoom;
    projection[8] = -this.shift[0];
    projection[9] = -this.shift[1];
    this.vp = multiply(projection, lookAt(eye, at, [0, 1, 0]));
    this.inv = invert(this.vp);
    this.still = still[0] === eye && still[1] === at ? this.vp : multiply(projection, lookAt(still[0], still[1], [0, 1, 0]));
  }

  /** Where the lens's centre falls on the canvas, in CSS pixels: what a zoom draws nearer to or
   * further from. */
  centre(): [number, number] {
    return [((this.shift[0] + 1) / 2) * this.w, (1 - (this.shift[1] + 1) / 2) * this.h];
  }

  /** A world point on the canvas, in CSS pixels, with its depth; null behind the camera. `still`:
   * where it would be without the pointer's lean. */
  project(x: number, y: number, z: number, still = false): [number, number, number] | null {
    const m = still ? this.still : this.vp;
    const cw = m[3] * x + m[7] * y + m[11] * z + m[15];
    if (cw <= 0.05) return null;
    const cx = m[0] * x + m[4] * y + m[8] * z + m[12];
    const cy = m[1] * x + m[5] * y + m[9] * z + m[13];
    return [((cx / cw) * 0.5 + 0.5) * this.w, (1 - ((cy / cw) * 0.5 + 0.5)) * this.h, cw];
  }

  /** Where a canvas point (CSS pixels) meets the road's plane, or null for the sky. */
  pick(sx: number, sy: number): { x: number; z: number } | null {
    const nx = (sx / this.w) * 2 - 1;
    const ny = 1 - (sy / this.h) * 2;
    const m = this.inv;
    const unproject = (depth: number): [number, number, number] => {
      const x = m[0] * nx + m[4] * ny + m[8] * depth + m[12];
      const y = m[1] * nx + m[5] * ny + m[9] * depth + m[13];
      const z = m[2] * nx + m[6] * ny + m[10] * depth + m[14];
      const w = m[3] * nx + m[7] * ny + m[11] * depth + m[15];
      return [x / w, y / w, z / w];
    };
    const a = unproject(-1);
    const b = unproject(1);
    const d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    if (d[1] >= -1e-6) return null;
    const t = -a[1] / d[1];
    return { x: a[0] + d[0] * t, z: a[2] + d[2] * t };
  }

  begin(): void {
    this.count = 0;
    this.mirrored = -1;
  }

  /** The sprites put from here on aren't mirrored by the wet road: a line across the road near now
   * would lie mirrored across the lanes' names. */
  unmirrored(): void {
    if (this.mirrored < 0) this.mirrored = this.count;
  }

  /** A sprite: where, how big (negative: it doesn't fade with distance), its colour and alpha. */
  put(x: number, y: number, z: number, size: number, colour: readonly number[], alpha: number): void {
    if (alpha <= 0.002 || this.count >= CAPACITY) return;
    const o = this.count++ * 8;
    const d = this.data;
    d[o] = x;
    d[o + 1] = y;
    d[o + 2] = z;
    d[o + 3] = size;
    d[o + 4] = colour[0];
    d[o + 5] = colour[1];
    d[o + 6] = colour[2];
    d[o + 7] = alpha;
  }

  /** The sprites put so far near the asphalt (under `y` 0.12) inside a stretch of the road, dimmed
   * by `f`: what is drawn over them there reads over a quiet road (the Overview's lane stack). */
  hush(x0: number, x1: number, z0: number, z1: number, f: number): void {
    const d = this.data;
    for (let i = 0; i < this.count; i++) {
      const o = i * 8;
      if (d[o + 1] > 0.12) continue;
      const x = d[o];
      const z = d[o + 2];
      if (x < x0 || x > x1 || z < z0 || z > z1) continue;
      d[o + 7] *= f;
    }
  }

  draw(u: Frame): void {
    const gl = this.gl;
    gl.viewport(0, 0, this.canvas.width, this.canvas.height);
    gl.disable(gl.DEPTH_TEST);
    gl.disable(gl.BLEND);

    const sky = this.sky;
    gl.useProgram(sky.program);
    gl.uniformMatrix4fv(sky.at("uInv"), false, this.inv);
    gl.uniform3fv(sky.at("uEye"), this.eye);
    gl.uniform1f(sky.at("uTime"), u.time);
    gl.uniform1f(sky.at("uIntro"), u.intro);
    gl.bindVertexArray(this.skyArray);
    gl.drawArrays(gl.TRIANGLES, 0, 3);

    const road = this.road;
    gl.useProgram(road.program);
    gl.uniformMatrix4fv(road.at("uVP"), false, this.vp);
    gl.uniform3fv(road.at("uEye"), this.eye);
    gl.uniform1f(road.at("uNow"), u.now);
    gl.uniform1f(road.at("uK"), u.k);
    gl.uniform1f(road.at("uKp"), u.kp);
    gl.uniform2fv(road.at("uRoad"), u.road);
    gl.uniform4fv(road.at("uEdge[0]"), u.edges);
    gl.uniform1f(road.at("uEdges"), u.edgeCount);
    gl.uniform4fv(road.at("uDiv[0]"), u.divs);
    gl.uniform1f(road.at("uDivs"), u.divCount);
    gl.uniform1f(road.at("uDivNear"), u.divNear);
    gl.uniform1f(road.at("uIntro"), u.intro);
    gl.uniform2fv(road.at("uHot"), u.hot);
    gl.uniform2fv(road.at("uFocus"), u.focus);
    gl.uniform1f(road.at("uFar"), FAR);
    gl.uniform4fv(road.at("uDrop"), u.drop);
    gl.uniform3fv(road.at("uDropCol"), u.dropCol);
    gl.uniform2fv(road.at("uPads"), u.pads);
    gl.uniform3fv(road.at("uDry"), u.dry);
    gl.uniform4fv(road.at("uPool[0]"), u.pool);
    gl.uniform2fv(road.at("uPoolAt[0]"), u.poolAt);
    gl.uniform1f(road.at("uPools"), u.pools);
    gl.bindVertexArray(this.roadArray);
    gl.drawArrays(gl.TRIANGLES, 0, 6);

    gl.enable(gl.BLEND);
    // Light added to the road, the night's and the dusk's alike.
    gl.blendFunc(gl.ONE, gl.ONE);
    const sprites = this.sprites;
    gl.useProgram(sprites.program);
    gl.uniformMatrix4fv(sprites.at("uVP"), false, this.vp);
    gl.uniform3fv(sprites.at("uEye"), this.eye);
    gl.uniform1f(sprites.at("uScale"), (this.h * this.scale * this.zoom) / (2 * Math.tan(FOV / 2)));
    gl.uniform1f(sprites.at("uFar"), FAR);
    gl.uniform1f(sprites.at("uIntro"), u.intro);
    gl.uniform1f(sprites.at("uMaxPx"), this.maxPx);
    gl.bindVertexArray(this.spriteArray);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.spriteBuffer);
    gl.bufferSubData(gl.ARRAY_BUFFER, 0, this.data, 0, this.count * 8);
    // The wet road's mirror first, under what it mirrors (fainter at dusk: SPR_VS).
    gl.uniform1f(sprites.at("uMirror"), 1);
    gl.drawArrays(gl.POINTS, 0, this.mirrored < 0 ? this.count : this.mirrored);
    gl.uniform1f(sprites.at("uMirror"), 0);
    gl.drawArrays(gl.POINTS, 0, this.count);
    gl.bindVertexArray(null);
  }

  /** Everything the scene made, let go, and the context with it: nothing of it lives on. */
  dispose(): void {
    const gl = this.gl;
    if (!gl.isContextLost()) {
      gl.deleteProgram(this.sky.program);
      gl.deleteProgram(this.road.program);
      gl.deleteProgram(this.sprites.program);
      gl.deleteVertexArray(this.skyArray);
      gl.deleteVertexArray(this.roadArray);
      gl.deleteVertexArray(this.spriteArray);
      gl.deleteBuffer(this.spriteBuffer);
      for (const buffer of this.buffers) gl.deleteBuffer(buffer);
    }
    gl.getExtension("WEBGL_lose_context")?.loseContext();
  }
}
