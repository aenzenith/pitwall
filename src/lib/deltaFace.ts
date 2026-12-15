import type { Agent } from "./types";
import type { DeltaMood } from "./assistant";

/**
 * Delta's mark as the user picked it on the canvas (14 Dec: "Y6 · Yüz ve tur" with "I · Karanlık
 * pist"): a soft triangle with two eyes in its agent's colour. While Delta thinks, a light laps its
 * edge and the eyes follow it; the edge turns into a dark track so the light reads, the light
 * crisp and solid, starting at the edge's own width and thickening to its rounded head, a glow
 * under it. While a tool runs a second light joins half a lap on. An answer not seen yet smiles
 * and hops now and then, a card waiting widens the eyes and turns them yellow, a Delta that can't
 * run lies flat and red. Idle, the eyes follow the pointer and blink.
 *
 * Nothing starts or ends in a jump (the user's word, 13 Dec): every value eases to where its state
 * wants it, and a lap let go slows from the speed it had to rest at the top, never backwards. The
 * frames run only while something moves; a mark at rest draws nothing. Under reduced motion each
 * state is only its pose and colour.
 *
 * Drawn into a 24 × 24 view box, at whatever size the SVG is given. Colours come from the page's
 * tokens (`--text`, `--claude`, `--codex`, `--warn`, `--bad`, and the mark's own `--dm-glass` and
 * `--dm-track`), read again when the theme changes.
 */

const NS = "http://www.w3.org/2000/svg";

type Pt = [number, number];

const KEYS = ["warn", "bad", "cx", "lookx", "looky", "sway", "happy", "hop", "wide", "flat", "lift", "tint", "sink", "tilt", "follow", "tail", "chase", "glow", "two", "dim"] as const;
type Key = (typeof KEYS)[number];
type Channels = Record<Key, number>;

const REST: Channels = { warn: 0, bad: 0, cx: 0, lookx: 0, looky: 0, sway: 0, happy: 0, hop: 0, wide: 0, flat: 0, lift: 0, tint: 0, sink: 0, tilt: 0, follow: 1, tail: 0, chase: 0, glow: 0, two: 0, dim: 0 };

const STATES: Record<DeltaMood, Partial<Channels>> = {
  idle: {},
  think: { tail: 0.3, glow: 1.1, dim: 1, chase: 1, follow: 0, sway: 0.4 },
  act: { tail: 0.3, glow: 1.35, dim: 1, two: 1, chase: 1, follow: 0 },
  told: { happy: 1, hop: 1, tint: 0.45, follow: 0 },
  ask: { warn: 1, wide: 1, lift: 1, tint: 0.4, looky: -0.4, follow: 0 },
  err: { bad: 1, flat: 1, sink: 1, tint: 0.6, tilt: -7, follow: 0 },
};

/** How fast each value eases to its state's, seconds (the rest 0.3). */
const TAU: Partial<Record<Key, number>> = { dim: 0.5, glow: 0.5, warn: 0.35, bad: 0.35, cx: 0.35, tint: 0.4, tail: 0.6, tilt: 0.35, flat: 0.18, happy: 0.2, wide: 0.2, lookx: 0.3, looky: 0.3 };

/** Laps a second. */
const SPEED: Partial<Record<DeltaMood, number>> = { think: 0.3, act: 0.65 };

/** States that keep moving as long as they last (an unseen answer's hops have rests between them). */
const MOVING = new Set<DeltaMood>(["think", "act", "ask"]);
/** An unseen answer hops once a round, over the round's first part. */
const HOP_EVERY = 2.2;
const HOP_FOR = 0.24;

/** The body: a rounded equilateral triangle about (12, 13.9). */
const CX = 12;
const CY = 13.9;
const EDGE = 1.5;
/** The light's head, its glow, its trail. */
const HEAD = 2.2;
const HEAD_LEN = 0.09;
const GLOW_W = 4.2;
const SEG = 40;
const GSEG = 14;
const CAP_SEG = 12;

// ---------- geometry

function corners(cx: number, cy: number, r: number): [Pt, Pt, Pt] {
  const s = Math.sin(Math.PI / 3) * r;
  return [
    [cx, cy - r],
    [cx + s, cy + r / 2],
    [cx - s, cy + r / 2],
  ];
}

function along(a: Pt, b: Pt, t: number): Pt {
  const dx = b[0] - a[0];
  const dy = b[1] - a[1];
  const l = Math.hypot(dx, dy);
  return [a[0] + (dx / l) * t, a[1] + (dy / l) * t];
}

function quad(a: Pt, c: Pt, b: Pt, u: number): Pt {
  const v = 1 - u;
  return [v * v * a[0] + 2 * v * u * c[0] + u * u * b[0], v * v * a[1] + 2 * v * u * c[1] + u * u * b[1]];
}

interface Outline {
  d: string;
  /** Points evenly spaced along the outline, the last one the first again. */
  pts: Pt[];
  n: number;
  /** Where along it (0–1) its top is: the lap's home. */
  home: number;
}

/** The outline as a path and as evenly spaced points, from its corners' curves worked out here. */
function outline(cx: number, cy: number, r: number, round: number, n = 600): Outline {
  const [A, B, C] = corners(cx, cy, r);
  const d0 = round * Math.sqrt(3);
  const f = (p: Pt) => p[0].toFixed(3) + " " + p[1].toFixed(3);
  const s0 = along(A, B, d0);
  const parts: Array<[Pt, Pt] | [Pt, Pt, Pt]> = [
    [s0, along(B, A, d0)],
    [along(B, A, d0), B, along(B, C, d0)],
    [along(B, C, d0), along(C, B, d0)],
    [along(C, B, d0), C, along(C, A, d0)],
    [along(C, A, d0), along(A, C, d0)],
    [along(A, C, d0), A, s0],
  ];
  const d = "M" + f(s0) + parts.map((p) => (p.length === 2 ? "L" + f(p[1]) : "Q" + f(p[1]) + " " + f(p[2]))).join("") + "Z";
  // A fine polyline, then points evenly spaced by length.
  const line: Pt[] = [s0];
  for (const p of parts) {
    if (p.length === 2) line.push(p[1]);
    else for (let i = 1; i <= 24; i++) line.push(quad(p[0], p[1], p[2], i / 24));
  }
  const at: number[] = [0];
  for (let i = 1; i < line.length; i++) at.push(at[i - 1] + Math.hypot(line[i][0] - line[i - 1][0], line[i][1] - line[i - 1][1]));
  const total = at[at.length - 1];
  const pts: Pt[] = [];
  let k = 1;
  let top = 0;
  for (let i = 0; i <= n; i++) {
    const want = (i / n) * total;
    while (k < line.length - 1 && at[k] < want) k++;
    const u = (want - at[k - 1]) / (at[k] - at[k - 1] || 1);
    pts.push([line[k - 1][0] + (line[k][0] - line[k - 1][0]) * u, line[k - 1][1] + (line[k][1] - line[k - 1][1]) * u]);
    if (pts[i][1] < pts[top][1]) top = i;
  }
  return { d, pts, n, home: top / n };
}

const BODY = outline(CX, CY, 10, 2.4);

/** The face's outline, for a still copy of it (Settings' sidebar). */
export const DELTA_OUTLINE = BODY.d;

const frac = (x: number) => x - Math.floor(x);
const wave = (x: number) => 0.5 - 0.5 * Math.cos(2 * Math.PI * x);
const clamp = (x: number, a: number, b: number) => Math.max(a, Math.min(b, x));

function pointAt(f: number): Pt {
  const x = frac(f) * BODY.n;
  const i = Math.floor(x);
  const k = x - i;
  const a = BODY.pts[i];
  const b = BODY.pts[Math.min(BODY.n, i + 1)];
  return [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k];
}

/** The outline from `a` to `b` (laps; either may be below 0 or above 1). */
function piece(a: number, b: number): string {
  const n = BODY.n;
  const f = (q: Pt) => q[0].toFixed(3) + " " + q[1].toFixed(3);
  let d = "M" + f(pointAt(a));
  for (let k = Math.ceil(a * n + 1e-6); k < b * n; k++) d += "L" + f(BODY.pts[((k % n) + n) % n]);
  return d + "L" + f(pointAt(b));
}

// ---------- colour

function rgb(value: string): [number, number, number] {
  const v = value.trim();
  if (v.startsWith("#")) {
    const h = v.length === 4 ? v.slice(1).replace(/./g, (c) => c + c) : v.slice(1, 7);
    return [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16)) as [number, number, number];
  }
  const m = v.match(/[\d.]+/g);
  return m && m.length >= 3 ? [Number(m[0]), Number(m[1]), Number(m[2])] : [128, 128, 128];
}

function mix(a: [number, number, number], b: [number, number, number], k: number): [number, number, number] {
  const t = clamp(k, 0, 1);
  return [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
}

const css = (c: [number, number, number]) => `rgb(${Math.round(c[0])},${Math.round(c[1])},${Math.round(c[2])})`;

interface Palette {
  text: [number, number, number];
  claude: [number, number, number];
  codex: [number, number, number];
  warn: [number, number, number];
  bad: [number, number, number];
  glass: [number, number, number];
  track: [number, number, number];
}

function palette(el: Element): Palette {
  const s = getComputedStyle(el);
  const get = (name: string) => rgb(s.getPropertyValue(name) || "#808080");
  return { text: get("--text"), claude: get("--claude"), codex: get("--codex"), warn: get("--warn"), bad: get("--bad"), glass: get("--dm-glass"), track: get("--dm-track") };
}

// ---------- the lap

/** Something that laps: speeds up into a speed and, let go, eases to its next home ahead at the
 * speed it had (a Hermite curve from that speed to rest), never backwards. */
interface Mover {
  p: number;
  v: number;
  park: { from: number; to: number; T: number; m0: number; u: number } | null;
}

function drive(m: Mover, want: number, dt: number): void {
  if (want > 0) {
    m.park = null;
    m.v += (want - m.v) * (1 - Math.exp(-dt / 0.8));
    m.p += m.v * dt;
    return;
  }
  if (!m.park) {
    const off = m.p - BODY.home;
    if (m.v < 1e-4 && Math.abs(off - Math.round(off)) < 1e-5) {
      m.v = 0;
      return;
    }
    const room = Math.max(m.v * 0.3, 0.04);
    const to = BODY.home + Math.ceil(m.p + room - BODY.home);
    const d = to - m.p;
    const T = m.v > 1e-4 ? Math.min((2 * d) / m.v, 3.5) : Math.min(3.5, 0.8 + d * 2.5);
    m.park = { from: m.p, to, T, m0: m.v * T, u: 0 };
  }
  const k = m.park;
  k.u = Math.min(1, k.u + dt / k.T);
  const u = k.u;
  m.p = (2 * u ** 3 - 3 * u ** 2 + 1) * k.from + (u ** 3 - 2 * u ** 2 + u) * k.m0 + (-2 * u ** 3 + 3 * u ** 2) * k.to;
  m.v = ((6 * u * u - 6 * u) * k.from + (3 * u * u - 4 * u + 1) * k.m0 + (-6 * u * u + 6 * u) * k.to) / k.T;
  if (u >= 1) {
    m.p = k.to;
    m.v = 0;
    m.park = null;
  }
}

function path(parent: Element, attrs: Record<string, string | number>): SVGPathElement {
  const e = document.createElementNS(NS, "path");
  for (const k in attrs) e.setAttribute(k, String(attrs[k]));
  parent.appendChild(e);
  return e;
}

/** A light: its glow (blurred pieces under it), its trail (opaque pieces whose colour goes from the
 * edge's to the light's, so no seam shows) and its head (a solid piece growing from the edge's
 * width to the head's). */
interface Light {
  glow: SVGPathElement[];
  trail: SVGPathElement[];
  head: SVGPathElement[];
  on: boolean;
}

function light(g: Element, filter: string): Light {
  const gg = document.createElementNS(NS, "g");
  gg.setAttribute("filter", `url(#${filter})`);
  g.appendChild(gg);
  const many = (parent: Element, n: number) => Array.from({ length: n }, () => path(parent, { fill: "none", "stroke-linecap": "round" }));
  return { glow: many(gg, GSEG), trail: many(g, SEG), head: many(g, CAP_SEG), on: true };
}

/** `k0` is how much of the light there is (the second one's share while it joins); `tail` the
 * whole trail's length, which the head fades in with. */
function drawLight(L: Light, head: number, tail: number, k0: number, glow: number, edge: [number, number, number], col: [number, number, number]): void {
  const len = tail * k0;
  const on = len > 0.004;
  if (!on) {
    if (L.on) for (const p of [...L.glow, ...L.trail, ...L.head]) p.style.display = "none";
    L.on = false;
    return;
  }
  if (!L.on) for (const p of [...L.glow, ...L.trail, ...L.head]) p.style.display = "";
  L.on = true;
  const k = Math.min(1, len / 0.12);
  L.trail.forEach((p, i) => {
    const u0 = i / SEG;
    const u1 = (i + 1) / SEG;
    p.setAttribute("d", piece(head - len * (1 - u0), head - len * (1 - u1)));
    p.setAttribute("stroke-width", String(EDGE));
    p.setAttribute("stroke", css(mix(edge, col, Math.pow(u1, 1.5))));
  });
  const g = len * 0.7;
  L.glow.forEach((p, i) => {
    const u0 = i / GSEG;
    const u1 = (i + 1) / GSEG;
    p.setAttribute("d", piece(head - g * (1 - u0), head - g * (1 - u1)));
    p.setAttribute("stroke-width", (GLOW_W * (0.45 + 0.55 * u1)).toFixed(3));
    p.setAttribute("stroke", css(col));
    p.style.opacity = String(Math.min(1, glow * 0.9) * Math.pow(u1, 2.2) * k);
  });
  const lit = k0 * Math.min(1, tail / 0.15);
  L.head.forEach((p, i) => {
    const u0 = i / CAP_SEG;
    const u1 = (i + 1) / CAP_SEG;
    p.setAttribute("d", piece(head - HEAD_LEN * (1 - u0), head - HEAD_LEN * (1 - u1)));
    p.setAttribute("stroke-width", (EDGE + (HEAD - EDGE) * Math.pow(u1, 0.8)).toFixed(3));
    p.setAttribute("stroke", css(col));
    p.style.opacity = String(lit);
  });
}

// ---------- the face

export interface DeltaFace {
  /** The state and agent to show; the mark eases there. */
  set(state: DeltaMood, agent: Agent): void;
  destroy(): void;
}

let ids = 0;

export function deltaFace(svg: SVGSVGElement, state: DeltaMood, agent: Agent): DeltaFace {
  const filter = `delta-glow-${++ids}`;
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("fill", "none");
  svg.style.overflow = "visible";
  const defs = document.createElementNS(NS, "defs");
  defs.innerHTML = `<filter id="${filter}" filterUnits="userSpaceOnUse" x="-6" y="-6" width="36" height="36"><feGaussianBlur stdDeviation="1.1"/></filter>`;
  svg.appendChild(defs);
  const g = document.createElementNS(NS, "g");
  svg.appendChild(g);
  const body = path(g, { d: BODY.d, "stroke-width": EDGE, "stroke-linejoin": "round" });
  const lights = [light(g, filter), light(g, filter)];
  const eyes = [9.5, 14.5].map((x) => {
    const o = document.createElementNS(NS, "ellipse");
    g.appendChild(o);
    return { x, o, h: path(g, { fill: "none", "stroke-width": 1.3, "stroke-linecap": "round" }) };
  });

  let mood = state;
  let who = agent;
  const want = (): Channels => ({ ...REST, ...STATES[mood], cx: who === "codex" ? 1 : 0 });
  const ch: Channels = want();
  const lap: Mover = { p: BODY.home, v: 0, park: null };
  let colors = palette(svg);
  const reduce = matchMedia("(prefers-reduced-motion: reduce)");

  // The eyes' pull towards the pointer while idle.
  let fx = 0;
  let fy = 0;
  let pointer: Pt | null = null;
  let pointerMoved = false;
  let pointerGoal: Pt = [0, 0];
  /** Whether the mark is on screen: off it, nothing is drawn until it comes back. */
  let seen = true;

  let frame = 0;
  let last = 0;
  let wake = 0;
  let blinkAt = performance.now() / 1000 + 1.5 + Math.random() * 3;

  function run(): void {
    if (frame || !seen) return;
    clearTimeout(wake);
    wake = 0;
    last = performance.now();
    frame = requestAnimationFrame(step);
  }

  function onPointer(e: PointerEvent): void {
    pointer = [e.clientX, e.clientY];
    pointerMoved = true;
    if (mood === "idle" && !reduce.matches) run();
  }

  function step(now: number): void {
    frame = 0;
    const dt = Math.min(0.05, Math.max(0, (now - last) / 1000));
    last = now;
    const still = reduce.matches;
    const t = still ? 0 : now / 1000;
    const goal = want();
    let settled = true;
    for (const key of KEYS) {
      ch[key] += (goal[key] - ch[key]) * (1 - Math.exp(-dt / (TAU[key] ?? 0.3)));
      if (Math.abs(goal[key] - ch[key]) > 0.002) settled = false;
    }
    if (pointerMoved && pointer) {
      pointerMoved = false;
      const r = svg.getBoundingClientRect();
      const dx = pointer[0] - (r.left + r.width / 2);
      const dy = pointer[1] - (r.top + r.height / 2);
      pointerGoal = [clamp(dx / 260, -1, 1) * 0.75, clamp(dy / 260, -1, 1) * 0.5];
    }
    const pg: Pt = still ? [0, 0] : pointerGoal;
    fx += (pg[0] - fx) * (1 - Math.exp(-dt / 0.25));
    fy += (pg[1] - fy) * (1 - Math.exp(-dt / 0.25));
    if (Math.abs(pg[0] - fx) > 0.01 || Math.abs(pg[1] - fy) > 0.01) settled = false;
    drive(lap, still ? 0 : (SPEED[mood] ?? 0), dt);
    if (lap.v !== 0 || lap.park) settled = false;

    draw(t);

    // Blinks, now and then, while the eyes are open.
    let blinking = false;
    if (!still) {
      const s = now / 1000;
      if (s > blinkAt + 0.18) blinkAt = s + 2.2 + Math.random() * 3.6;
      blinking = s >= blinkAt && s <= blinkAt + 0.18;
    }
    const round = frac(now / 1000 / HOP_EVERY);
    const hopping = mood === "told" && round < HOP_FOR + 0.02;
    if (blinking || !settled || (!still && (MOVING.has(mood) || hopping))) {
      frame = requestAnimationFrame(step);
      return;
    }
    if (still) return;
    // At rest: wake for the next hop, or for the next blink while the eyes are open.
    if (mood === "told") wake = window.setTimeout(run, (1 - round) * HOP_EVERY * 1000);
    else if (ch.happy < 0.5 && ch.flat < 0.5) wake = window.setTimeout(run, Math.max(0, (blinkAt - performance.now() / 1000) * 1000));
  }

  function draw(t: number): void {
    const c = ch;
    const P = colors;
    const col = mix(mix(mix(P.claude, P.codex, c.cx), P.warn, c.warn), P.bad, c.bad);
    const edge = mix(mix(P.text, P.track, c.dim), col, c.tint);
    drawLight(lights[0], lap.p, c.tail, 1, c.glow, edge, col);
    drawLight(lights[1], lap.p + 0.5, c.tail, c.two, c.glow * c.two, edge, col);
    const [hx0, hy0] = pointAt(lap.p);
    const hd = Math.hypot(hx0 - CX, hy0 - CY) || 1;
    const hx = ((hx0 - CX) / hd) * 1.0;
    const hy = ((hy0 - CY) / hd) * 0.8;
    let blink = 1;
    const s = t;
    if (s) {
      const u = (s - blinkAt) / 0.18;
      if (u >= 0 && u <= 1) blink = 1 - 0.88 * Math.sin(Math.PI * u);
    }
    const lx = c.lookx + c.follow * fx + c.chase * hx;
    const ly = c.looky + c.follow * fy + c.chase * hy;
    const hopF = frac(t / HOP_EVERY);
    const hop = t && hopF < HOP_FOR ? Math.sin((Math.PI * hopF) / HOP_FOR) : 0;
    const y = (t ? -1.0 * c.lift * wave(t / 1.6) : 0) - c.hop * 1.3 * hop + 0.7 * c.sink;
    const rot = (t ? c.sway * 3.5 * Math.sin((2 * Math.PI * t) / 3.2) : 0) + c.tilt;
    g.setAttribute("transform", `translate(0 ${y.toFixed(3)}) rotate(${rot.toFixed(3)} 12 18.9)`);
    body.setAttribute("fill", css(P.glass));
    body.setAttribute("stroke", css(edge));
    const wide = 1 + 0.28 * c.wide;
    for (const e of eyes) {
      const ex = e.x + lx;
      const ey = 14.9 + ly;
      e.o.setAttribute("cx", ex.toFixed(3));
      e.o.setAttribute("cy", ey.toFixed(3));
      e.o.setAttribute("rx", (1.3 * wide * (1 + 0.3 * c.flat)).toFixed(3));
      e.o.setAttribute("ry", Math.max(0.12, 1.65 * wide * (1 - 0.8 * c.flat) * blink).toFixed(3));
      e.o.setAttribute("fill", css(col));
      e.o.style.opacity = String(1 - c.happy);
      e.h.setAttribute("d", `M${(ex - 1.45).toFixed(3)} ${(ey + 0.6).toFixed(3)}Q${ex.toFixed(3)} ${(ey - 1.5).toFixed(3)} ${(ex + 1.45).toFixed(3)} ${(ey + 0.6).toFixed(3)}`);
      e.h.setAttribute("stroke", css(col));
      e.h.style.opacity = String(c.happy);
    }
  }

  // The theme's tokens, read again when the page's theme changes.
  const themes = new MutationObserver(() => {
    colors = palette(svg);
    if (!frame) draw(reduce.matches ? 0 : performance.now() / 1000);
  });
  themes.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "data-surface"] });
  addEventListener("pointermove", onPointer, { passive: true });
  reduce.addEventListener("change", run);
  const sight = new IntersectionObserver(([entry]) => {
    seen = entry.isIntersecting;
    if (seen) run();
    else {
      cancelAnimationFrame(frame);
      clearTimeout(wake);
      frame = 0;
    }
  });
  sight.observe(svg);

  draw(0);
  run();

  return {
    set(next, nextAgent) {
      if (next === mood && nextAgent === who) return;
      mood = next;
      who = nextAgent;
      run();
    },
    destroy() {
      cancelAnimationFrame(frame);
      clearTimeout(wake);
      frame = 0;
      themes.disconnect();
      sight.disconnect();
      removeEventListener("pointermove", onPointer);
      reduce.removeEventListener("change", run);
      svg.replaceChildren();
    },
  };
}
