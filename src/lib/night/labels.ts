// The words on the night's road: HTML over the canvas, each label placed every frame where its
// point of the world falls (lib/night/paint: `labelItems`). An element is made once per label and
// kept while the label is there; only what changed is written to it. A label that would lie under
// one of the page's panels (or off its room) isn't shown, nor a time ahead that would lie under a
// word standing on the road: a word half covered reads as a stray letter; one that calls for you, or
// the one pointed at, is moved off the panel instead. The page fits the road into its room from the
// boxes the words that stand still would be drawn in at rest, the camera not leaned (`fitScale`), so
// that none of them has to hide. A label comes in rising out of nothing and goes sinking into it,
// where it stood: an agent's word turns into its next one as its light turns. A word that may stand
// elsewhere (`alts`: a light's minutes or beacon beside others in a split lane) steps up there rather
// than hide when the one beside it is in the way, gliding to it, tied to its light by a hairline.
// While the lanes move into new places, which word hides or steps up is weighed where each will
// stand once there (`rest`): words of lanes sliding past each other pass, and one coming in with its
// sub-lane takes the step it will keep, never one only because its sub-lane hasn't opened yet. Two
// words passing each other on their way (lights trading sub-lanes, lanes trading places) fade as they
// near each other on screen and come back as they part, so none is read over another (`pass`). A
// word with a place under another (`under`: a lap's sign at now, off the road's left edge, which a
// tall tower would cover) goes there when its own place meets a panel, and the road is fitted to
// whichever of the two is clear: no sign makes the road smaller while the other place is free.

import type { LabelItem } from "./paint";

/** A rectangle on the layer, in CSS pixels; an edge may be infinite. */
export type Rect = { left: number; top: number; right: number; bottom: number };

/** A label as it was drawn: where its point fell (`x`, `y`) and its edges around that point; `or`,
 * its other place (under another word, around that word's point), when it may stand there instead;
 * `id`, its label's; `from`, the scale (to the road as drawn, 1) above which alone it counts: a
 * lane's name as it would stand on a road drawn larger (`Labels.frame`). */
export type Box = { x: number; y: number; left: number; top: number; right: number; bottom: number; or?: Box; id?: string; from?: number };

/** `nat`: the label's own width, all of its text shown; `cap`: the width it is held to (0: none);
 * `rest`: its size the last time it wasn't the one pointed at or looked at (null: not shown then);
 * `item`: what it last showed and `dx` how far it was moved off a panel; `out`: its fade once it is
 * no longer on the road. `alt`: which of its places it stands at, `dy` how far up it is this frame
 * (gliding to that place) and `lead` its hairline as last written. */
type Placed = {
  el: HTMLElement;
  html: string;
  cls: string;
  act: string | null;
  cap: number;
  nat: number;
  h: number;
  sized: boolean;
  rest: { w: number; h: number } | null;
  item: LabelItem | null;
  dx: number;
  out: Animation | null;
  alt: number;
  dy: number;
  lead: string;
  fresh: boolean;
  /** The opacity it shows now, easing toward what it should (FADE). */
  op: number;
};

/** How a label comes and goes: out of nothing a little below where it stands, and back, on the
 * curves an agent's light turns on (lib/night/paint): quick to come, lingering a moment to go. */
const COMING: Keyframe[] = [{ opacity: 0, translate: "0 6px" }, { translate: "0 0" }];
const GOING: Keyframe[] = [{ translate: "0 0" }, { opacity: 0, translate: "0 6px" }];
const COME: KeyframeAnimationOptions = { duration: 400, easing: "cubic-bezier(0.2, 0.8, 0.2, 1)" };
const GO: KeyframeAnimationOptions = { duration: 320, easing: "cubic-bezier(0.4, 0, 1, 1)", fill: "forwards" };
/** How quickly a label's opacity follows what it should show (s): about as its CSS transition of a
 * quarter second did. Eased here, as its place is: a transition started by each frame's write cut
 * the one before short, and WebKit kept every transition it cut, thousands in an afternoon. */
const FADE = 0.08;

const motionQuery = typeof window !== "undefined" && typeof window.matchMedia === "function" ? window.matchMedia("(prefers-reduced-motion: reduce)") : null;

/** Whether a label may come and go gently: the system doesn't ask for less motion, and the engine
 * animates elements. */
function gentle(el: HTMLElement): boolean {
  return !motionQuery?.matches && typeof el.animate === "function";
}

/** A world point on the layer, in CSS pixels, with its depth; null behind the camera. `still`: where
 * it would be without the pointer's lean (lib/night/scene: `project`). */
export type Project = (x: number, y: number, z: number, still?: boolean) => [number, number, number] | null;

/** A label this frame shows: its lane's width on screen (`pitch`, for a lane's name; `cramped` when
 * too narrow to name it at all), its box, how far it was moved off a panel (`dx`), how strongly it
 * shows. */
type Shown = {
  item: LabelItem;
  entry: Placed;
  at: [number, number, number];
  pitch: number;
  cramped: boolean;
  left: number;
  top: number;
  w: number;
  dx: number;
  alpha: number;
  /** Where it goes up (or across) to, of its places (`alts`). */
  ax: number;
  ay: number;
  /** How far across it will stand once the lanes are in their places (CSS pixels from where it is). */
  rd: number;
  /** A lane's name too cramped to show: how much larger the road would be drawn before it shows. */
  show: number;
};

/** Which of two labels that would lie on each other shows: what calls for you first (a wait, a
 * crash, a review, now, a card's pad) and the lane pointed at or looked at, then what stands still
 * on the road, then what a click acts on, then the hours. */
const rank = (item: LabelItem): number => (item.keep || item.lead ? 0 : item.fixed ? 1 : item.act ? 2 : 3);

const clamp = (x: number, from: number, to: number): number => Math.max(from, Math.min(to, x));

/** What keeps two lanes' names apart, and the least room a name is shown in. */
const NAME_GAP = 4;
const NAME_LEAST = 40;
/** What keeps a label moved off a panel from its edge. */
const CLEAR_GAP = 6;
/** How much more room a word that stepped up asks to come back down: one on the edge stays put. */
const STEP_BACK = 4;
/** What keeps a word standing under another (`under`) from it. */
const UNDER_GAP = 4;
/** How quickly a word glides to its new place (ms, the time it takes to get most of the way). */
const GLIDE = 90;

const meets = (a: Rect, b: Rect): boolean => a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top;

/** How near two words passing each other come before they begin to fade (CSS pixels apart), and how
 * much of the smaller they may cover before both are gone. */
const PASS_NEAR = 24;
const PASS_MOST = 0.1;
/** The pixels that covering `PASS_MOST` weighs as: the fade runs on into the meeting at the pace it
 * had before it. */
const PASS_DEPTH = 8;

/** How far apart two rectangles are (CSS pixels): the gap along the axis they are furthest apart on;
 * under 0 once they meet, by how much of the smaller one they share (`PASS_DEPTH` at `PASS_MOST`). */
function apart(a: Rect, b: Rect): number {
  const w = Math.min(a.right, b.right) - Math.max(a.left, b.left);
  const h = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
  if (w <= 0 || h <= 0) return Math.max(-w, -h);
  const least = Math.min((a.right - a.left) * (a.bottom - a.top), (b.right - b.left) * (b.bottom - b.top));
  return least > 0 ? (-PASS_DEPTH * (w * h)) / least / PASS_MOST : -PASS_DEPTH;
}

/** How much of a word passing another shows, by how far apart they are now (`now`) and will be once
 * there (`rest`): whole that far apart or `PASS_NEAR`, whichever is nearer, none once they share
 * `PASS_MOST`, eased between. */
function passing(now: number, rest: number): number {
  const t = clamp((now + PASS_DEPTH) / (Math.min(PASS_NEAR, Math.max(0, rest)) + PASS_DEPTH), 0, 1);
  return t * t * (3 - 2 * t);
}

/** How far across `rect` moves to meet none of `avoid`, the least way, at most `most`; 0 when no
 * such move clears it. */
function clear(rect: Rect, avoid: readonly Rect[], most: number): number {
  const met = avoid.filter((r) => meets(rect, r));
  if (!met.length) return 0;
  const tries = met
    .flatMap((r) => [r.right + CLEAR_GAP - rect.left, r.left - CLEAR_GAP - rect.right])
    .filter((dx) => Number.isFinite(dx) && Math.abs(dx) <= most)
    .sort((a, b) => Math.abs(a) - Math.abs(b));
  return tries.find((dx) => !avoid.some((r) => meets({ ...rect, left: rect.left + dx, right: rect.right + dx }, r))) ?? 0;
}

export class Labels {
  private placed = new Map<string, Placed>();
  private last = 0;
  /** A word is still gliding to its place: frames are wanted until it is there. */
  moving = false;

  constructor(private layer: HTMLElement) {}

  /** Places this frame's labels, none where it would meet one of `avoid` (nor one of `reserved`,
   * room something else stands in: the name over the light pointed at), and gives back the boxes,
   * as they would stand at rest with the camera not leaned, of those that stand still on the road
   * (`fixed`) and are near enough to show. */
  frame(items: LabelItem[], project: Project, avoid: readonly Rect[] = [], reserved: readonly Rect[] = []): Box[] {
    const stamp = typeof performance !== "undefined" ? performance.now() : Date.now();
    const dt = this.last ? Math.min(100, stamp - this.last) : 0;
    this.last = stamp;
    const seen = new Set<string>();
    const shown: Shown[] = [];
    // Everything written first, then the sizes read: one layout for all that changed.
    for (const item of items) {
      let entry = this.placed.get(item.id);
      if (!entry) {
        const el = document.createElement("div");
        // Out of nothing: its size is read before it is shown, and its first opacity eases from 0.
        if (gentle(el)) el.style.opacity = "0";
        this.layer.appendChild(el);
        entry = { el, html: "", cls: "", act: null, cap: 0, nat: 0, h: 0, sized: false, rest: null, item: null, dx: 0, out: null, alt: 0, dy: 0, lead: "", fresh: true, op: 0 };
        this.placed.set(item.id, entry);
        // A word that fades with its light's look (`fade`) needs no fade of its own.
        if (gentle(el) && item.fade === undefined) el.animate(COMING, COME);
      } else if (entry.out) {
        // Back before it had gone: it comes in again from where its fade had got to.
        entry.out.cancel();
        entry.out = null;
        entry.el.style.pointerEvents = "";
        if (gentle(entry.el) && item.fade === undefined) entry.el.animate(COMING, COME);
      }
      entry.item = item;
      seen.add(item.id);
      const { el } = entry;
      if (entry.html !== item.html) {
        // Escaped where it was made (`esc`): names, tools and times only.
        el.innerHTML = item.html;
        entry.html = item.html;
        entry.sized = false;
      }
      const cls = `lb ${item.cls}${item.act ? " act" : ""}`;
      if (entry.cls !== cls) {
        el.className = cls;
        entry.cls = cls;
        entry.sized = false;
        // Its hairline's class went with the old ones: written again below.
        entry.lead = "";
      }
      const act = item.act ?? null;
      if (entry.act !== act) {
        if (act) el.dataset.act = act;
        else delete el.dataset.act;
        entry.act = act;
      }
      const at = project(item.x, item.y, item.z);
      if (!at || at[2] < 0.4) {
        el.style.visibility = "hidden";
        continue;
      }
      let pitch = 0;
      if (item.span) {
        const a = project(item.x - item.span / 2, item.y, item.z);
        const b = project(item.x + item.span / 2, item.y, item.z);
        if (a && b) pitch = Math.abs(b[0] - a[0]);
      }
      let rd = 0;
      if (item.rest !== undefined && Math.abs(item.rest - item.x) > 1e-4) {
        const rest = project(item.rest, item.y, item.z);
        if (rest) rd = rest[0] - at[0];
      }
      shown.push({ item, entry, at, pitch, cramped: false, left: 0, top: 0, w: 0, dx: 0, alpha: 0, ax: 0, ay: 0, rd, show: 1 });
    }
    for (const { entry } of shown) {
      if (entry.sized) continue;
      // Its whole width, whatever width it is held to now: its text's own beside its padding.
      const inner = entry.el.firstElementChild instanceof HTMLElement && entry.cap ? entry.el.firstElementChild : null;
      entry.nat = inner ? entry.el.offsetWidth - inner.offsetWidth + inner.scrollWidth : entry.el.offsetWidth;
      entry.h = entry.el.offsetHeight;
      entry.sized = true;
    }
    this.fitNames(shown);
    const boxes: Box[] = [];
    /** The boxes by their labels: a word under another is fitted under that one's. */
    const boxOf = new Map<string, Box>();
    const standing: Rect[] = [];
    for (const each of shown) {
      const { item, entry, at } = each;
      each.w = entry.cap ? Math.min(entry.nat, entry.cap) : entry.nat;
      each.left = at[0] + ((item.ax ?? -50) / 100) * each.w;
      each.top = at[1] + ((item.ay ?? -100) / 100) * entry.h;
      // Far away a label fades, but for those that call for you; an agent's word fades with its
      // light's look.
      const fade = (item.keep ? 1 : 1 - clamp((at[2] - 18) / 22, 0, 1)) * (item.fade ?? 1);
      // The road is fitted to its words at rest: the one pointed at or looked at, grown for the
      // moment (a lane's whole name), counts as it stood before.
      if (!item.lead) entry.rest = each.cramped ? null : { w: each.w, h: entry.h };
      const rest = entry.rest;
      // A lane's name grows with the road (its lane wider, its name cut less, or shown at all where
      // it is too cramped now): on a road drawn larger it is fitted whole, from where it would show,
      // so a road grown never finds a name under a panel that the smaller one couldn't see.
      const name = !!item.span && item.fixed && fade >= 0.03;
      const still = item.fixed && (rest || name) && fade >= 0.03 ? project(item.x, item.y, item.z, true) : null;
      if (still && rest) {
        const left = ((item.ax ?? -50) / 100) * rest.w;
        const top = ((item.ay ?? -100) / 100) * rest.h;
        const box = { x: still[0], y: still[1], left, top, right: left + rest.w, bottom: top + rest.h, id: item.id };
        boxes.push(box);
        boxOf.set(item.id, box);
      }
      if (still && name && (!rest || entry.nat > rest.w + 0.5)) {
        const left = ((item.ax ?? -50) / 100) * entry.nat;
        const top = ((item.ay ?? -100) / 100) * entry.h;
        boxes.push({ x: still[0], y: still[1], left, top, right: left + entry.nat, bottom: top + entry.h, id: item.id, from: rest ? 1 : each.show });
      }
      const rect = { left: each.left, top: each.top, right: each.left + each.w, bottom: each.top + entry.h };
      // One that calls for you, or the one pointed at, is moved off a panel it would meet (the lean
      // can take it there), never so far that its point leaves it; one with a place under another
      // word goes there instead (below).
      if ((item.keep || item.lead) && !item.under) {
        each.dx = clear(rect, avoid, each.w / 2);
        each.left += each.dx;
        rect.left += each.dx;
        rect.right += each.dx;
      }
      // One with other places to stand is kept off the panels where it stands (below).
      each.alpha = each.cramped || (!item.alts?.length && !item.under && avoid.some((r) => meets(rect, r))) ? 0 : fade;
    }
    // Fitted to the place under the other word as well: around that word's point, right edges
    // together.
    for (const { item } of shown) {
      const box = item.under ? boxOf.get(item.id) : undefined;
      const over = item.under ? boxOf.get(item.under) : undefined;
      if (!box || !over) continue;
      const top = over.bottom + UNDER_GAP;
      box.or = { x: over.x, y: over.y, left: over.right - (box.right - box.left), top, right: over.right, bottom: top + (box.bottom - box.top) };
    }
    const byId = new Map(shown.map((each) => [each.item.id, each]));
    standing.push(...reserved);
    // Of two that would lie on each other, the one that matters more shows. An agent's word turning
    // with its light (`fade` under 1) neither hides nor is hidden for that moment: its light's two
    // words cross where they meet instead of one going out at once.
    for (const each of [...shown].sort((a, b) => rank(a.item) - rank(b.item))) {
      const under = each.item.under;
      const alts = each.item.alts ?? (under ? this.under(each, byId.get(under)) : undefined);
      if (alts?.length && each.alpha >= 0.03) {
        this.step(each, alts, avoid, standing);
        continue;
      }
      if (each.alpha < 0.03 || (each.item.fade ?? 1) < 1) continue;
      const rect = { left: each.left + each.rd, top: each.top, right: each.left + each.rd + each.w, bottom: each.top + each.entry.h };
      if (standing.some((r) => meets(rect, r))) each.alpha = 0;
      // A lane's name grown whole for the pointer lies over its neighbours' names without hiding
      // them: they show as they did before it grew.
      else if (!(each.item.span && each.item.lead)) standing.push(rect);
    }
    const snap = !!motionQuery?.matches;
    this.moving = false;
    for (const each of shown) {
      const { entry } = each;
      // Up to its place, gliding (at once the first time, while it doesn't show, or with Reduce
      // Motion); moved off a panel at once.
      const k = snap || entry.fresh || each.alpha < 0.03 || entry.el.style.visibility === "hidden" ? 1 : 1 - Math.exp(-dt / GLIDE);
      entry.fresh = false;
      entry.dy = Math.abs(each.ay - entry.dy) < 0.3 ? each.ay : entry.dy + (each.ay - entry.dy) * k;
      if (entry.dy !== each.ay) this.moving = true;
    }
    this.pass(shown, reserved);
    for (const each of shown) {
      const { item, entry, at, alpha } = each;
      const shows = alpha >= 0.03;
      entry.dx = each.dx + each.ax;
      entry.el.style.visibility = shows ? "visible" : "hidden";
      // Hidden at once, as before; shown, eased toward its alpha (FADE).
      const to = shows ? alpha : 0;
      entry.op = !shows || snap ? to : entry.op + (to - entry.op) * (1 - Math.exp(-dt / 1000 / FADE));
      if (Math.abs(entry.op - to) < 0.003) entry.op = to;
      else this.moving = true;
      entry.el.style.opacity = entry.op.toFixed(3);
      entry.el.style.transform = `translate(${(at[0] + entry.dx).toFixed(1)}px,${(at[1] + entry.dy).toFixed(1)}px) translate(${item.ax ?? -50}%,${item.ay ?? -100}%)`;
      this.lead(each, project);
    }
    for (const [id, entry] of this.placed) {
      if (!seen.has(id)) this.leave(id, entry, project);
    }
    return boxes;
  }

  /** A label no longer on the road: it fades where its point still falls, then goes. Nothing acts
   * on a click on it meanwhile. */
  private leave(id: string, entry: Placed, project: Project): void {
    const { el, item } = entry;
    if (!entry.out) {
      if (!item || el.style.visibility === "hidden" || !gentle(el)) {
        el.remove();
        this.placed.delete(id);
        return;
      }
      delete el.dataset.act;
      entry.act = null;
      el.style.pointerEvents = "none";
      const out = el.animate(GOING, GO);
      out.onfinish = () => {
        if (this.placed.get(id) !== entry) return;
        el.remove();
        this.placed.delete(id);
      };
      entry.out = out;
    }
    if (!item) return;
    const at = project(item.x, item.y, item.z);
    if (!at || at[2] < 0.4) el.style.visibility = "hidden";
    else el.style.transform = `translate(${(at[0] + entry.dx).toFixed(1)}px,${(at[1] + entry.dy).toFixed(1)}px) translate(${item.ax ?? -50}%,${item.ay ?? -100}%)`;
  }

  /** The places of a word that may stand under another (`under`): its own, then under that word,
   * their right edges together, while that one shows. */
  private under(each: Shown, over: Shown | undefined): ReadonlyArray<readonly [number, number]> {
    if (!over || over.alpha < 0.03) return [[0, 0]];
    return [
      [0, 0],
      [over.left + over.w - (each.left + each.w), over.top + over.entry.h + UNDER_GAP - each.top],
    ];
  }

  /**
   * A word with other places to stand (`alts`, in order): the first that is clear of the panels and
   * of the words placed before it, coming back down from a step up only with a little more room. A
   * word fading in or out with its light's look (`fade` under 1) neither hides nor holds room: it
   * takes a clear place when there is one and else stays where it is. None clear: it hides.
   */
  private step(each: Shown, alts: ReadonlyArray<readonly [number, number]>, avoid: readonly Rect[], standing: Rect[]): void {
    const { entry } = each;
    const fading = (each.item.fade ?? 1) < 1;
    // Against the panels where it is; against the other words where it will stand.
    const at = (k: number, more = 0, rd = 0): Rect => ({
      left: each.left + rd + alts[k][0] - more,
      top: each.top + alts[k][1] - more,
      right: each.left + rd + alts[k][0] + each.w + more,
      bottom: each.top + alts[k][1] + entry.h + more,
    });
    const was = Math.min(entry.alt, alts.length - 1);
    let pick = -1;
    for (let k = 0; k < alts.length && pick < 0; k++) {
      if (avoid.some((r) => meets(at(k), r))) continue;
      const room = at(k, k < was ? STEP_BACK : 0, each.rd);
      if (!standing.some((r) => meets(room, r))) pick = k;
    }
    if (pick < 0 && fading && !avoid.some((r) => meets(at(was), r))) pick = was;
    if (pick < 0) {
      each.alpha = 0;
      return;
    }
    entry.alt = pick;
    each.ax = alts[pick][0];
    each.ay = alts[pick][1];
    if (!fading) standing.push(at(pick, 0, each.rd));
  }

  /**
   * Words passing each other on their way (lights trading sub-lanes, lanes trading places), weighed
   * where they stand this frame: as two near each other more than they will once there, both fade
   * (the one that matters less alone, when one does), gone before either covers a tenth of the
   * other, and come back as they part. By how near they are on screen, never by a clock. Two that
   * will lie on each other once there are the weighing's above; a lane's name grown whole for the
   * pointer lies over the others as it does. A word on its way fades too as it meets the name over
   * the light pointed at (`reserved`).
   */
  private pass(shown: Shown[], reserved: readonly Rect[]): void {
    const on = shown.filter((each) => each.alpha >= 0.03 && !(each.item.span && each.item.lead));
    const rect = (each: Shown, rd = 0): Rect => {
      const left = each.left + each.ax + rd;
      const top = each.top + each.entry.dy;
      return { left, top, right: left + each.w, bottom: top + each.entry.h };
    };
    const keep = on.map(() => 1);
    on.forEach((a, i) => {
      const now = rect(a);
      for (let j = i + 1; j < on.length; j++) {
        const b = on[j];
        if (!a.rd && !b.rd) continue;
        const rest = apart(rect(a, a.rd), rect(b, b.rd));
        if (rest < 0) continue;
        const f = passing(apart(now, rect(b)), rest);
        if (f >= 1) continue;
        const first = rank(a.item) - rank(b.item);
        if (first >= 0) keep[i] = Math.min(keep[i], f);
        if (first <= 0) keep[j] = Math.min(keep[j], f);
      }
      if (a.rd) for (const r of reserved) keep[i] = Math.min(keep[i], passing(apart(now, r), 0));
    });
    on.forEach((each, i) => {
      each.alpha *= keep[i];
    });
  }

  /** The hairline from a word that stepped up down to its light (`leadFrom`), drawn under the word
   * (its `led` class, `--lead` long), showing as it rises. */
  private lead(each: Shown, project: Project): void {
    const { item, entry, at } = each;
    let lead = "";
    const rise = -entry.dy;
    if (item.leadFrom && rise > 2 && each.alpha >= 0.03) {
      const from = project(...item.leadFrom);
      const bottom = at[1] + entry.dy + (1 + (item.ay ?? -100) / 100) * entry.h;
      const long = from ? from[1] - bottom : 0;
      if (long > 2) lead = `${long.toFixed(1)}px|${clamp((rise - 2) / 12, 0, 1).toFixed(2)}`;
    }
    if (lead === entry.lead) return;
    entry.lead = lead;
    const { el } = entry;
    el.classList.toggle("led", !!lead);
    if (lead) {
      const [long, strength] = lead.split("|");
      el.style.setProperty("--lead", long);
      el.style.setProperty("--lead-a", strength);
    }
  }

  /**
   * The lanes' names, side by side (the labels with a `span`, in the road's order): each is whole
   * while it and its neighbours fit, else held to the width they leave it, never less than its own
   * lane's, and not at all when that is too narrow to name it; the lane pointed at or looked at is
   * named whole all the same (its neighbours give way). Each first gets its lane (or less, its own
   * width), then whatever its neighbours leave.
   */
  private fitNames(shown: Shown[]): void {
    const row = shown.filter((each) => each.item.span && each.pitch > 0);
    const base = row.map((each) => Math.min(each.entry.nat, each.pitch - NAME_GAP));
    row.forEach((each, i) => {
      const room = 2 * (each.pitch - NAME_GAP) - Math.max(base[i - 1] ?? 0, base[i + 1] ?? 0);
      each.cramped = room < NAME_LEAST && !each.item.lead;
      // Where a name too cramped now would show: its lane wide enough for the least name beside a
      // neighbour's whole one (or, beside short ones, for half of both), a little early to be safe.
      const near = Math.max(row[i - 1]?.entry.nat ?? 0, row[i + 1]?.entry.nat ?? 0);
      const show = (near >= NAME_LEAST ? NAME_LEAST + NAME_GAP : (NAME_LEAST + near) / 2 + NAME_GAP) / each.pitch;
      each.show = Math.max(1, 0.9 * show);
      const cap = each.entry.nat > room && !each.item.lead ? Math.max(NAME_LEAST, Math.floor(room)) : 0;
      if (each.entry.cap === cap) return;
      each.entry.el.style.maxWidth = cap ? `${cap}px` : "";
      each.entry.cap = cap;
    });
  }

  clear(): void {
    for (const entry of this.placed.values()) entry.el.remove();
    this.placed.clear();
  }
}

/**
 * The largest scale, up to `most`, the boxes can be drawn at about `centre` (their points move with
 * the scale, their sizes don't) with none of them meeting one of `avoid`; `least` when no scale in
 * between does. Each box meets each rectangle over one stretch of scales (above its `from` alone),
 * worked out exactly: the answer is `most` or where one of those stretches begins.
 */
export function fitScale(
  boxes: readonly Box[],
  centre: readonly [number, number],
  avoid: readonly Rect[],
  least: number,
  most: number,
): number {
  /** The scales at which an edge pair overlaps along one axis: the box's `lo`..`hi` around a point
   * `k` from the centre, the rectangle's `from`..`to`, both relative to the centre. */
  const along = (k: number, lo: number, hi: number, from: number, to: number): [number, number] | null => {
    if (k === 0) return from - hi < 0 && 0 < to - lo ? [-Infinity, Infinity] : null;
    const a = (from - hi) / k;
    const b = (to - lo) / k;
    return k > 0 ? [a, b] : [b, a];
  };
  /** The stretches of scales at which a box meets one of the rectangles. */
  const stretches = (box: Box): [number, number][] => {
    const out: [number, number][] = [];
    for (const r of avoid) {
      const x = along(box.x - centre[0], box.left, box.right, r.left - centre[0], r.right - centre[0]);
      const y = x && along(box.y - centre[1], box.top, box.bottom, r.top - centre[1], r.bottom - centre[1]);
      if (!x || !y) continue;
      const from = Math.max(x[0], y[0], box.from ?? -Infinity);
      const to = Math.min(x[1], y[1]);
      if (from < to) out.push([from, to]);
    }
    return out;
  };
  const inside = (hits: readonly [number, number][], s: number): boolean => hits.some(([from, to]) => s > from && s < to);
  // A box with another place meets a panel only at the scales where both of its places do.
  const all = boxes.map((box) => ({ own: stretches(box), other: box.or ? stretches(box.or) : null }));
  const free = (s: number): boolean => !all.some(({ own, other }) => inside(own, s) && (!other || inside(other, s)));
  const starts = all.flatMap(({ own, other }) => [...own, ...(other ?? [])].map(([from]) => from));
  const candidates = [most, ...starts.filter((s) => s >= least && s < most)].sort((a, b) => b - a);
  return candidates.find(free) ?? least;
}

/** How many of the boxes meet one of `avoid` when drawn at `scale` about `centre`. */
export function clashes(boxes: readonly Box[], centre: readonly [number, number], avoid: readonly Rect[], scale: number): number {
  const meetsAt = (box: Box): boolean => {
    const x = centre[0] + (box.x - centre[0]) * scale;
    const y = centre[1] + (box.y - centre[1]) * scale;
    const rect = { left: x + box.left, top: y + box.top, right: x + box.right, bottom: y + box.bottom };
    return avoid.some((r) => meets(rect, r));
  };
  return boxes.filter((box) => (box.from === undefined || scale > box.from) && meetsAt(box) && (!box.or || meetsAt(box.or))).length;
}

/** The boxes moved by `dx`, `dy`. */
export function moved(boxes: readonly Box[], dx: number, dy: number): Box[] {
  return boxes.map((box) => ({ ...box, x: box.x + dx, y: box.y + dy, or: box.or && { ...box.or, x: box.or.x + dx, y: box.or.y + dy } }));
}
