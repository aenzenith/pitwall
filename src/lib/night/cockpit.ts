// The Overview's cockpit (P1 · Kokpit hologramı) on the HUD kit (lib/hud/kit). The kit draws its
// sheets, rows, dials, buttons and rules from the page's own markup (window/overview, `data-h`);
// this adds what is the Overview's alone: the entrance that waits for the road's fly-in, the tower's
// bars and ports and the lower sheet's lines and card strips (KIT.paint), Ver's card flying as a
// light to its lane (KIT.comet), and the lower sheet turning over between Yolda and Şerit n
// (KIT.fold). Every word, button, focus and scroll stays the page's HTML. Without WebGL the kit's
// CSS glass shows the same markup, and the tower keeps its bars in CSS (`.tbar`).

import { reactive } from "vue";

import { pace } from "../fuel";
import { KIT } from "../hud/kit";
import type { HudPaint } from "../hud/types";
import type { AgentFuel } from "../overview";
import { liveScene, look } from "./live";
import { HEAD, laneX } from "./paint";
import { road } from "./road";

/** `on`: the page is mounted with its cockpit; `entered`: its entrance has begun (the page's words
 * show); `rolled`: the fuel's odometers have rolled in. */
export const cockpit = reactive({ on: false, entered: false, rolled: false });

const clamp = (x: number, a = 0, b = 1): number => Math.max(a, Math.min(b, x));
const mix = (a: number, b: number, t: number): number => a + (b - a) * t;

/* ---------- the page ---------- */

let root: HTMLElement | null = null;
let timers: number[] = [];
/** Until the entrance, what the page draws meanwhile (its sheets come with its data, after it
 * mounted) waits too. */
let held: MutationObserver | null = null;
/** Far ahead (s): a birth that waits for `cockpitBegin`. */
const WAIT = 600;

function letGo(): void {
  held?.disconnect();
  held = null;
}

/** The Overview's cockpit from now on, over `el` (its page): its sheets are born as the road's
 * fly-in comes down (`cockpitBegin`). Returns its end. */
export function mountCockpit(el: HTMLElement): () => void {
  root = el;
  cockpit.on = true;
  cockpit.entered = false;
  cockpit.rolled = false;
  // Until the road has come down the sheets wait, born far ahead: those there now and those added
  // before it (a mutation's callback runs before the kit's next frame).
  KIT.enter(el, WAIT);
  letGo();
  held = new MutationObserver(() => KIT.enter(el, WAIT));
  held.observe(el, { childList: true, subtree: true });
  return () => {
    letGo();
    for (const id of timers) clearTimeout(id);
    timers = [];
    if (root === el) root = null;
    cockpit.on = false;
    cockpit.entered = false;
    cockpit.rolled = false;
  };
}

/** The entrance, now (the road's fly-in has come down): the sheets come, then the words, then the
 * fuel's digits roll in. */
export function cockpitBegin(): void {
  if (!root || cockpit.entered) return;
  letGo();
  KIT.enter(root, 0);
  cockpit.entered = true;
  timers.push(window.setTimeout(() => (cockpit.rolled = true), KIT.still ? 0 : 620));
}

/* ---------- Ver ---------- */

/** Where a lane's head stands on the page, from the road's own camera. */
function laneHead(path: string): [number, number] | null {
  const scene = liveScene.value;
  const index = road.value.lanes.findIndex((lane) => lane.path === path);
  if (!scene || index < 0) return null;
  const p = scene.project(laneX(road.value, index), 0.1, HEAD);
  if (!p) return null;
  const c = scene.canvas.getBoundingClientRect();
  return [c.left + p[0], c.top + p[1]];
}

/** Ver has fired (the kit charged its button, `data-hold`): the card's strip goes as a light to its
 * lane, and `act` gives it as it lands. With motion reduced, at once. Should the card stay on the
 * page after all (the give was refused), its words come back. */
export function cockpitGive(el: HTMLElement, act: () => void): void {
  const row = el.closest<HTMLElement>(".prow.card");
  const path = look.focus;
  const to = path ? laneHead(path) : null;
  if (KIT.still || !row || !to) return act();
  const r = row.getBoundingClientRect();
  // Its words fade (`.gone`) and its buttons' plates go with them: the kit draws what is marked.
  const marks = [...row.querySelectorAll<HTMLElement>("[data-h]")].map((mark) => [mark, mark.dataset.h ?? ""] as const);
  for (const [mark] of marks) delete mark.dataset.h;
  row.classList.add("gone");
  KIT.comet([r.left + 2, r.top + r.height / 2], to, el.dataset.tone || "claude", () => {
    act();
    timers.push(
      window.setTimeout(() => {
        if (!row.isConnected) return;
        for (const [mark, kind] of marks) mark.dataset.h = kind;
        row.classList.remove("gone");
      }, 2500),
    );
  });
}

/* ---------- the lower sheet's turn ---------- */

let rescan: Element | null = null;

/** The lower sheet's face leaves (window/overview/OverviewView's Transition): from Yolda to a lane's
 * Şerit or back the sheet turns over, its face changing edge on; from one lane to another it is
 * filled again, a bar of light reading it. */
export function cockpitLeave(el: Element, done: () => void): void {
  const sheet = el.parentElement;
  const wasLane = el.classList.contains("proj");
  if (!sheet || !cockpit.entered || KIT.still || wasLane === !!look.focus) {
    rescan = sheet && wasLane && look.focus ? sheet : null;
    // An out-in Transition told it is done within its own leave hook breaks its patch.
    queueMicrotask(done);
    return;
  }
  rescan = null;
  KIT.touch(700);
  KIT.fold(sheet, done);
}

export function cockpitEnter(_el: Element, done: () => void): void {
  done();
  KIT.touch(400);
  if (rescan) KIT.rescan(rescan);
  rescan = null;
}

/* ---------- the page's own marks ---------- */

/** The tower's row classes (window/overview/OverviewTower) and their bars' tones. */
const STATES = ["w", "cr", "rv", "k", "lp", "rn", "id", "off"] as const;
const BAR: Record<(typeof STATES)[number], string> = { w: "agent", cr: "bad", rv: "white", k: "agent", lp: "lap", rn: "run", id: "idle", off: "off" };

/** The tower's marks: a tick at each row's place, a thin line between rows, each row's bars (one
 * for each session at work, pulsing while one waits on you) and its lane's port on the outer edge,
 * full for the lane looked at. */
export function towerPainter(sheet: HTMLElement): HudPaint {
  return (c) => {
    const K = c.R;
    const box = sheet.querySelector(".rows")?.getBoundingClientRect();
    const a = c.ent;
    sheet.querySelectorAll<HTMLElement>(".trow").forEach((row, i) => {
      const r = row.getBoundingClientRect();
      if (!r.height || (box && (r.bottom < box.top + 4 || r.top > box.bottom - 4))) return;
      const y = r.top + r.height / 2;
      // The line between two rows, in the middle of the 3 px between their boxes.
      if (i > 0) c.put(0, K.x + 140, r.top - 1.5, 90, 0.25, c.ink, 0.075 * a, 1);
      c.put(0, K.x + 5.5, y, 2.5, 0.25, c.ink, 0.3 * a, 0, 0, 0, -80, 1);
      const cls = row.classList;
      const state = STATES.find((each) => cls.contains(each)) ?? "id";
      const tone = BAR[state] === "agent" ? (cls.contains("codex") ? "codex" : "claude") : BAR[state];
      const waits = state === "w";
      const n = state === "w" || state === "k" ? Math.max(1, Number(row.dataset.n) || 1) : state === "off" ? 0 : 1;
      if (waits && n) c.breathe();
      for (let q = 0; q < n; q++) c.put(0, K.x + 6, y + (q - (n - 1) / 2) * 4, 3, 0.35, tone, (waits ? 0.95 : state === "id" ? 0.3 : 0.62) * a, 0, 0, waits ? 0.8 : 0, -80, 1, 5);
      const on = cls.contains("on");
      c.put(9, K.x + K.w - 5.5, y, 2.2, 2.8, c.ink, (on ? 0.95 : cls.contains("hot") ? 0.62 : 0.26) * a, 1, on ? 0 : 1, 0);
    });
  };
}

/** A card strip's hover, eased (by row). */
const hovers = new WeakMap<Element, number>();

/** The lower sheet's marks. Yolda: a thin line between its rows. Şerit n: each card's strip in its
 * agent's tone, and the list as a scale (a tick for each row, lit for the part in view). */
export function altPainter(sheet: HTMLElement): HudPaint {
  return (c) => {
    const A = c.R;
    const face = sheet.firstElementChild;
    if (!(face instanceof HTMLElement)) return;
    const a = c.ent;
    if (face.classList.contains("ahead")) {
      face.querySelectorAll<HTMLElement>(".arow").forEach((b, i) => {
        if (i === 0) return;
        const r = b.getBoundingClientRect();
        c.put(0, r.left + r.width / 2, r.top, r.width / 2 - 14, 0.25, c.ink, 0.07 * a, 0.8);
      });
      return;
    }
    const sc = face.querySelector<HTMLElement>(".pscroll");
    if (!sc) return;
    const sb = sc.getBoundingClientRect();
    const clip = [sb.left - 20, sb.top, sb.right + 20, sb.bottom];
    for (const row of face.querySelectorAll<HTMLElement>(".prow.card")) {
      const r = row.getBoundingClientRect();
      if (r.bottom < sb.top || r.top > sb.bottom || r.height < 1) continue;
      const want = row.matches(":hover") ? 1 : 0;
      const h = c.still ? want : mix(hovers.get(row) ?? 0, want, 0.25);
      hovers.set(row, h);
      if (Math.abs(h - want) > 0.01) c.animate();
      const gone = row.classList.contains("gone") ? 0 : 1;
      c.put(5, r.left + r.width / 2 - 1, r.top + r.height / 2, r.width / 2 - 9, Math.max(1, r.height / 2 - 1.5), c.tone(row.dataset.strip || "white"), a * gone, h, 0, 0, 0, 0, 8, 0, 0, 0, 0, clip);
    }
    const y0 = A.y + 44;
    const y1 = A.y + A.h - 22;
    const total = Math.max(1, sc.scrollHeight);
    const seen = sc.clientHeight;
    const scrolled = sc.scrollTop;
    for (const node of sc.querySelectorAll<HTMLElement>(".pl, .prow")) {
      const at = (node.offsetTop + node.offsetHeight / 2) / total;
      const inView = at * total > scrolled && at * total < scrolled + seen;
      const label = node.classList.contains("pl");
      c.put(0, A.x + A.w - (label ? 5.5 : 4.5), mix(y0, y1, at), label ? 3 : 1.8, 0.25, c.ink, (inView ? 0.5 : 0.17) * a, 0, 0, 0, -80, 1);
    }
    if (total > seen + 2) {
      const from = mix(y0, y1, scrolled / total);
      const to = mix(y0, y1, (scrolled + seen) / total);
      c.put(0, A.x + A.w - 9.5, (from + to) / 2, 0.3, (to - from) / 2, c.ink, 0.42, 0, 0, 0.4, -80, 1, 4);
    }
  };
}

/* ---------- the fuel's ghost needle ---------- */

/** Where a dial's ghost needle stands: what will be left at the refill at the pace so far (below
 * zero, what will be missing; -20 at most), from the same reading as the fuel's words. Null with
 * no refill ahead or no pace to go by. */
export function ghostOf(f: AgentFuel, at: number): number | null {
  if (f.refill === null || f.refill <= at) return null;
  const run = pace(f.lead, at);
  if (run.kind !== "out" && run.kind !== "lasts" && run.kind !== "empty") return null;
  const rate = f.lead.used / Math.max(1, at - run.start);
  return clamp(f.left - rate * (f.refill - at), -20, 100);
}
