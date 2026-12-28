<script setup lang="ts">
import { computed, defineAsyncComponent, nextTick, onBeforeUnmount, onMounted, ref, toRaw, watch } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Icon from "../../components/Icon.vue";
import { agentsFor } from "../../lib/agents";
import { inDelta } from "../../lib/assistant";
import { clock } from "../../lib/day";
import { filesKey, showFiles } from "../../lib/explorer";
import { codeOf, runCall, seeGreen } from "../../lib/checkpoint";
import { lapNewIn } from "../../lib/laps";
import { join, live, nearMeeting } from "../../lib/meetings";
import { agentKey } from "../../lib/format";
import { language, t } from "../../lib/i18n";
import { KIT } from "../../lib/hud/kit";
import { altPainter, cockpit, cockpitBegin, cockpitEnter, cockpitLeave, mountCockpit } from "../../lib/night/cockpit";
import { Labels, type Rect } from "../../lib/night/labels";
import { flyBack, horizon, landed, lean, liveScene, look, onFrame, setHorizon, wake } from "../../lib/night/live";
import { dropTarget, headAt, hit, labelItems, laneAt, minutes, WORD_Y, workWord, type LabelItem, type Look, type Words } from "../../lib/night/paint";
import type { Scene } from "../../lib/night/scene";
import { hasGlyph, ripple, rowsFor, setGlyph, stack, type GlyphPoint } from "../../lib/night/stack";
import { HOURS_LEAST, HOURS_MOST, road } from "../../lib/night/road";
import { pickRequest } from "../../lib/open";
import { agentTitle, ahead, fuels, isWait, lanes, lapList, lapOn, radio, tower, trayAgent, type Lane, type Serving } from "../../lib/overview";
import type { View } from "../../lib/pages";
import { isPlusKind, openAsPlus, openPanelOn, panelOver, panelPicked, panelTyping, terminalRequest, usePanelFollow, type PlusKind } from "../../lib/panel";
import { dragRegion, isMac, isWindows, keys } from "../../lib/platform";
import { projectAgent, projectForeign } from "../../lib/start";
import { api, board, laps as lapState, now, sessions, snapshot } from "../../lib/store";
import { partOf } from "../../lib/agentParts";
import { isAgent, type Agent, type Card } from "../../lib/types";
import { answer, answersHere, call, cardEdit, fly, focusLane, giveAtRefill, giveNow, lapOpen, openAgent, readRun, restart, review, selectLane, setGo, showCrash } from "./acts";
import { useBlockedMarks } from "./blocked";
import HorizonRuler from "./HorizonRuler.vue";
import LanePanel from "./LanePanel.vue";
import OverviewCall from "./OverviewCall.vue";
import { keyOf } from "./walk";
import OverviewAhead from "./OverviewAhead.vue";
import OverviewFuel from "./OverviewFuel.vue";
import OverviewRadio from "./OverviewRadio.vue";
import OverviewTower from "./OverviewTower.vue";
import OverviewTray from "./OverviewTray.vue";
import { around, length, sayMoment } from "./words";
import { gchatFresh, gchatSettings } from "../../lib/gchat/store";
import { mailSettings, mailSummary } from "../../lib/mail";

/** The radio (OverviewRadio) and the cards up next (OverviewTray) in the lower corners: hidden for
 * now, the user's word 2026-11-28 (to be looked at again). Return still answers the radio's first
 * call and a waiting light still opens it; a card can't be driven onto its lane meanwhile. */
const LOWER_PANELS = false;

/** The card a lane's "Kart ekle" writes, here on the page (the Board page's own dialog). */
const CardDialog = defineAsyncComponent(() => import("../board/CardDialog.vue"));

/**
 * The Overview (Genel bakış), where the window opens: the night's road (window/night/NightGround,
 * behind the whole window) looked at from the pit wall, and over it the broadcast: the bar with the
 * day's clock and counts, the tower in the order the projects need you, the radio's calls, the
 * fuel, what is ahead on the road (or the lane looked at), the cards up next to drive onto their
 * lanes, and a lower third when something changes. Everything comes from what the window holds
 * (lib/overview); nothing on it is simulated. The road's words and its pointer are laid over the
 * ground's canvas from here, placed by the scene each frame (lib/night/live).
 */
const emit = defineEmits<{ openProject: [path: string]; openPage: [page: View] }>();

const root = ref<HTMLElement | null>(null);
const hits = ref<HTMLElement | null>(null);
const layer = ref<HTMLElement | null>(null);

/** The system asks for less motion: the camera doesn't lean after the pointer. Followed as it changes. */
const motionQuery = typeof window.matchMedia === "function" ? window.matchMedia("(prefers-reduced-motion: reduce)") : null;
const reduce = ref(motionQuery?.matches ?? false);

function onMotion(event: MediaQueryListEvent): void {
  reduce.value = event.matches;
  if (!event.matches) return;
  lean.x = 0;
  lean.y = 0;
  wake();
}

/* ---------- the bar ---------- */

const dateFormats = new Map<string, Intl.DateTimeFormat>();
const date = computed(() => {
  const lang = language.value;
  let format = dateFormats.get(lang);
  if (!format) {
    format = new Intl.DateTimeFormat(lang, { weekday: "long", day: "numeric", month: "long" });
    dateFormats.set(lang, format);
  }
  return format.format(now.value);
});

const workingCount = computed(() => lanes.value.reduce((n, lane) => n + lane.agents.filter((agent) => agent.state === "working").length, 0));
const waitCount = computed(() => snapshot.value?.waiting ?? 0);
const serverCount = computed(() => lanes.value.filter((lane) => lane.serving === "running").length);
const crashCount = computed(() => lanes.value.filter((lane) => lane.serving === "crashed").length);

const working = computed(() => around(t("overview.working", { count: workingCount.value }), String(workingCount.value)));
const waits = computed(() => around(t("popover.waiting", { count: waitCount.value }), String(waitCount.value)));
const servers = computed(() => around(t("flag.servers", { count: serverCount.value }), String(serverCount.value)));
/** Posta's count (while it is on and the Overview shows it): the new mail written to the user. */
const mailFreshCount = computed(() => (mailSettings.value.overview ? (mailSummary.value?.fresh ?? 0) : 0));
/** Google Chat's, the same way: the messages written to the user. */
const chatFreshCount = computed(() => (gchatSettings.value.overview ? gchatFresh.value : 0));
const chatFreshWords = computed(() => around(t("gchat.chip.fresh", { count: chatFreshCount.value }), String(chatFreshCount.value)));
const mailFreshWords = computed(() => around(t("mail.chip.fresh", { count: mailFreshCount.value }), String(mailFreshCount.value)));

/* ---------- the bar's room ---------- */

/** How far the bar's words have given way, for what they say in full to be said on hover: 1, the
 * mail's and the chats' counts are a mark and a number; 2, the page's name and day are gone; 3, the
 * agents at work and the servers a mark and a number; 4, the ruler without its reading; 5, the
 * agents waiting so too, and the meeting's name takes what is left. The meeting's time and Katıl,
 * and the ruler, always stand whole. */
const tight = ref(0);
const barEl = ref<HTMLElement | null>(null);
const TIGHTEST = 5;
/** The meeting's name keeps this much of itself while something else can still give way. */
const NAME_LEAST = 90;

/** The first step at which everything on the bar fits, measured on the bar itself: how long its
 * words are is the language's. */
function fitBar(): void {
  const bar = barEl.value;
  if (!bar?.clientWidth) return;
  const head = bar.querySelector<HTMLElement>(".tt");
  const title = bar.querySelector<HTMLElement>(".t1");
  const name = bar.querySelector<HTMLElement>(".mn");
  const last = bar.lastElementChild;
  const edge = bar.getBoundingClientRect().right - parseFloat(getComputedStyle(bar).paddingRight) + 0.5;
  const fits = (step: number): boolean =>
    (last?.getBoundingClientRect().right ?? 0) <= edge && (step >= 2 || !head || !title || head.clientWidth >= title.offsetWidth) && (step >= TIGHTEST || !name || name.clientWidth + 1 >= Math.min(name.scrollWidth, NAME_LEAST));
  for (let step = 0; step <= TIGHTEST; step++) {
    bar.dataset.tight = Array.from({ length: step }, (_, i) => i + 1).join(" ");
    if (step === TIGHTEST || fits(step)) {
      tight.value = step;
      return;
    }
  }
}

/** How long a meeting under way has left, or how soon one begins. */
function meetWhen(meeting: NonNullable<typeof nearMeeting.value>): string {
  return live(meeting, now.value) ? t("overview.meeting.left", { time: length(meeting.end - now.value) }) : t("overview.ahead.in", { time: length(meeting.start - now.value) });
}

/** The day, the counts and the meeting as the bar says them: another length, another fit. */
watch(
  () => [language.value, date.value, working.value, waits.value, servers.value, crashCount.value, mailFreshWords.value, chatFreshWords.value, nearMeeting.value?.title, nearMeeting.value ? meetWhen(nearMeeting.value) : ""].join("|"),
  fitBar,
  { flush: "post" },
);

/* ---------- the lane looked at ---------- */

const focused = computed<Lane | null>(() => lanes.value.find((lane) => lane.path === look.focus) ?? null);

// A lane that left the road is no longer looked at.
watch(lanes, (list) => {
  if (look.focus && !list.some((lane) => lane.path === look.focus)) look.focus = null;
});

// The terminal panel under the page shows the lane looked at (lib/panel).
usePanelFollow(() => (look.focus ? { path: look.focus, tab: null } : null));

/** A light clicked on the road brings its session's tab up without its lane looked at (acts:
 * `openAgent`): what that click brings back from the core a moment later (`reveal-terminal`, which
 * asks for the tab and picks the project on the page: WindowApp `revealTerminal`) is let be, each
 * of the two once, for a few seconds. */
let quietTab: { path: string; until: number; echoes: Set<"tab" | "pick"> } | null = null;
const QUIET_MS = 3000;

/** Whether a request to bring up `path` is the echo of a light's own click; any other request ends
 * the quiet. */
function quiet(path: string, echo: "tab" | "pick"): boolean {
  const q = quietTab;
  if (!q || q.path !== path || Date.now() >= q.until || !q.echoes.has(echo)) {
    quietTab = null;
    return false;
  }
  q.echoes.delete(echo);
  if (!q.echoes.size) quietTab = null;
  return true;
}

// A session in one of Pitwall's terminals brought up, or a project brought up on its terminal from
// outside the window: its lane is looked at, as the panel shows it (but for a light's own click).
// Heard as it is asked: the panel clears the request in its own watcher, which runs first once this
// page was mounted after it (a page shown again).
watch(
  terminalRequest,
  (request) => {
    if (!request) return;
    if (!quiet(request.path, "tab") && lanes.value.some((lane) => lane.path === request.path)) selectLane(request.path);
  },
  { immediate: true, flush: "sync" },
);
watch(pickRequest, (asked) => {
  if (asked && !quiet(asked.path, "pick") && lanes.value.some((lane) => lane.path === asked.path)) selectLane(asked.path);
});
// A project or the projects folder picked in the panel itself (its column, its head's picker): its
// lane is looked at, as the panel shows it.
watch(panelPicked, (picked) => {
  if (picked && lanes.value.some((lane) => lane.path === picked.path)) selectLane(picked.path);
});

/* ---------- the road's words and its pointer ---------- */

/** The labels wait for the fly-in, the first time the page shows on a moving ground (lib/night/live:
 * `landed`). */
const labelsOn = ref(landed.value);
watch(landed, (on) => {
  if (!on || labelsOn.value) return;
  labelsOn.value = true;
  wake();
});

/** The cockpit's sheets (lib/night/cockpit) come in with the road's words, once each time the page
 * shows; until they can be drawn the panels keep their glass. */
let stopCockpit: (() => void) | null = null;

/** The lower sheet's own marks (Yolda's scale, Şerit's strips) on the kit's sheet, while it stands. */
const altEl = ref<HTMLElement | null>(null);
watch(altEl, (el, was) => {
  if (was) KIT.paint(was, null);
  if (el) KIT.paint(el, altPainter(el));
});
watch(
  () => labelsOn.value && cockpit.on,
  (go) => {
    if (go) void nextTick(cockpitBegin);
  },
);

let labels: Labels | null = null;
/** The ground's box on screen, and the page's place on it: the scene's points are the box's. */
let box = { left: 0, top: 0 };
let page = { left: 0, top: 0, width: 1, height: 1 };
/** The look of the last frame drawn: where a card held over the road would go. */
let lastLook: Look | null = null;

function measure(): void {
  const scene = liveScene.value;
  const el = root.value;
  if (!el) return;
  const r = el.getBoundingClientRect();
  page = { left: r.left, top: r.top, width: Math.max(1, r.width), height: Math.max(1, r.height) };
  if (scene) {
    const g = (scene.canvas.parentElement ?? scene.canvas).getBoundingClientRect();
    box = { left: g.left, top: g.top };
  }
}

const words: Words = { clock: (at) => clock(at), length: (ms) => length(ms) };

/** The page's panels over the road (and the hint of a lane looked at, which stays in its corner)
 * and the edges of the room it is seen in (the bar along the top, the terminal panel's folded row
 * along the bottom, the sides), on the page: no word of the road shows under them. The open panel
 * is none of them: what it covers only hides. */
function obstacles(): Rect[] {
  const el = root.value;
  if (!el) return [];
  const out: Rect[] = [];
  // Delta's bar (window/assistant) and what rises over it, beside the page.
  const delta = el.closest(".pages")?.querySelectorAll<HTMLElement>(".delta > [data-h]") ?? [];
  for (const panel of [...el.querySelectorAll<HTMLElement>(".lcol > .glass, .rcol > .glass, .fhint"), ...delta]) {
    const r = panel.getBoundingClientRect();
    if (r.width && r.height) out.push({ left: r.left - page.left, top: r.top - page.top, right: r.right - page.left, bottom: r.bottom - page.top });
  }
  const bar = el.querySelector(".gbar")?.getBoundingClientRect();
  const top = bar ? bar.bottom - page.top : 0;
  const bottom = page.height;
  out.push(
    { left: -Infinity, top: -Infinity, right: Infinity, bottom: top },
    { left: -Infinity, top: bottom, right: Infinity, bottom: Infinity },
    { left: -Infinity, top: -Infinity, right: 0, bottom: Infinity },
    { left: page.width, top: -Infinity, right: Infinity, bottom: Infinity },
  );
  return out;
}

/* ---------- an agent's name, over its light ---------- */

/** The light the pointer is over: its lane (by path) and its agent's key. */
const pointed = ref<{ path: string; key: string } | null>(null);
const tip = ref<HTMLElement | null>(null);

/** Going up from the light pointed at: its head, at least `TIP_GAP` over it its name (a chip
 * `TIP_H` tall), and `TIP_STACK` over that its minutes, where a working light's stand (lib/night/
 * paint: `WORD_Y`); in CSS pixels. */
const TIP_GAP = 8;
const TIP_H = 19;
const TIP_STACK = 4;

/** What the agent whose light the pointer is over is called. None while the call is open over the
 * page, a moment is flown to or a card is held. */
const pointedName = computed(() => {
  const at = pointed.value;
  if (!at || call.value || look.fly || drag.value) return null;
  const agent = lanes.value.find((lane) => lane.path === at.path)?.agents.find((each) => each.key === at.key);
  return agent ? agentTitle(agent, board.value ?? [], sessions.value?.sessions ?? []) : null;
});

/** The light a hit names (`agent:lane:j`), by its lane's path and its agent's key. */
function lightOfHit(what: string | null): { path: string; key: string } | null {
  if (!what?.startsWith("agent:")) return null;
  const [, a, b] = what.split(":");
  const lane = road.value.lanes[Number(a)];
  const key = lane?.agents[Number(b)]?.key;
  return lane && key ? { path: lane.path, key } : null;
}

function point(at: { path: string; key: string } | null): void {
  const was = pointed.value;
  if (at?.path === was?.path && at?.key === was?.key) return;
  pointed.value = at;
}

/**
 * Where the light pointed at stands on the ground's box this frame (the lean too): its head, and
 * the foot of its minutes, as the road puts them (`WORD_Y`) or, where the road is drawn too small
 * for its name to fit under them, lifted until it does; `y`, that foot's height on the road. The
 * name sits under the minutes whether they show or not. Null with none, or behind the camera.
 */
function stackOf(scene: Scene): { head: [number, number, number]; foot: [number, number, number]; y: number } | null {
  const at = pointed.value;
  const i = at ? road.value.lanes.findIndex((lane) => lane.path === at.path) : -1;
  if (!at || i < 0) return null;
  const [hx, hy, hz] = headAt(road.value, i, at.key);
  const head = scene.project(hx, hy, hz);
  let y = WORD_Y;
  let foot = scene.project(hx, y, hz);
  if (!head || !foot) return null;
  // On screen, the height over the head grows with the height on the road.
  const room = head[1] - foot[1];
  const want = TIP_GAP + TIP_H + TIP_STACK;
  if (room < want && room > 1) {
    y = hy + ((y - hy) * want) / room;
    foot = scene.project(hx, y, hz) ?? foot;
  }
  return { head, foot, y };
}

/** Where the name over the light pointed at stands on the page this frame (null: none): the road's
 * words keep out of it, a neighbour's minutes stepping up over it. */
let tipBox: Rect | null = null;

/** The name just under its light's minutes, on the same middle, where the camera shows the light
 * this frame; hidden while the light is behind the camera. */
function placeTip(scene: Scene | null = liveScene.value): void {
  const el = tip.value;
  tipBox = null;
  if (!el || !pointed.value || !scene) return;
  const stack = stackOf(scene);
  if (!stack) {
    el.style.visibility = "hidden";
    return;
  }
  const x = stack.foot[0] - (page.left - box.left);
  const y = stack.foot[1] + TIP_STACK - (page.top - box.top);
  el.style.visibility = "";
  el.style.transform = `translate(${x.toFixed(1)}px,${y.toFixed(1)}px) translate(-50%,0)`;
  const w = el.offsetWidth;
  tipBox = { left: x - w / 2, top: y, right: x + w / 2, bottom: y + el.offsetHeight };
}

/** While its name shows, the minutes of the light pointed at stand where `stackOf` puts them, over
 * the name, for this frame, first of the words beside them (a neighbour's step up around them). */
function liftMinutes(scene: Scene, items: LabelItem[]): void {
  const at = pointed.value;
  if (!at || !pointedName.value) return;
  const item = items.find((each) => each.id === workWord(at.key));
  const stack = item ? stackOf(scene) : null;
  if (item && stack) {
    item.y = stack.y;
    item.lead = true;
  }
}

watch([tip, pointed], () => placeTip(), { flush: "post" });
// The chip goes with a moment flown to and with the call opened over the page.
watch(
  () => look.fly,
  () => point(null),
);
watch(call, (open) => {
  if (open) point(null);
});

/** The docked terminal panel open over the page: the lower panels step aside. A flag, so the page
 * isn't drawn again for each frame of the panel's slide. */
const panelUp = computed(() => panelOver.value > 0);

const stopFrames = onFrame((scene, frame) => {
  lastLook = frame;
  placeTip(scene);
  stackFrame(scene, obstacles());
  if (!labels) return;
  if (!labelsOn.value) {
    labels.frame([], () => null);
    return;
  }
  const dx = page.left - box.left;
  const dy = page.top - box.top;
  const avoid = obstacles();
  const items = labelItems(road.value, frame, words);
  liftMinutes(scene, items);
  labels.frame(
    items,
    (x, y, z) => {
      const at = scene.project(x, y, z);
      return at ? [at[0] - dx, at[1] - dy, at[2]] : null;
    },
    avoid,
    tipBox && pointedName.value ? [tipBox] : [],
  );
  // A word stepping up beside its neighbour glides there: frames until it is in its place.
  if (labels.moving) wake();
});

// No scene (another page took it, the context was lost, no WebGL 2): no words on the road.
watch(liveScene, (scene) => {
  if (!scene) labels?.clear();
  measure();
});

/** What a click on the road or one of its words does (lib/night/paint: `labelItems`, `hit`). */
function act(what: string): void {
  const [kind, a, b] = what.split(":");
  const drawnLane = road.value.lanes[Number(a)];
  const lane = drawnLane ? lanes.value.find((each) => each.path === drawnLane.path) : undefined;
  if (kind === "fly") return fly(what.slice(4));
  if (kind === "lap") return lapOpen(what.slice(4));
  // A meeting's "Katıl" on the road: the core opens its link.
  if (kind === "join") return join(what.slice(5));
  if (!lane) return;
  // A CI gate (Kontrol noktası), one click: whatever its colour, the run's call opened over the
  // road, as an agent's light opens its own, its lane not looked at for it (the user's word,
  // 2026-12-09: "oturum bitti izin vs şeyine tıklayınca gibi dialog"), a green run's gate leaving
  // the road with it; a review's has no run of its own and shows the lane's panel, whose Kod
  // section holds it.
  if (kind === "code") {
    if (b || !codeOf(lane.path)?.run) return selectLane(lane.path);
    runCall.value = lane.path;
    seeGreen(lane.path);
  } else if (kind === "lane") focusLane(lane.path);
  else if (kind === "agent") {
    const key = drawnLane.agents[Number(b)]?.key;
    const agent = lane.agents.find((each) => each.key === key);
    if (!agent) return;
    // Brought up where it runs (not answered in the call): its echo is let be.
    if (agent.session && !answersHere(agent)) quietTab = { path: lane.path, until: Date.now() + QUIET_MS, echoes: new Set(["tab", "pick"]) };
    openAgent(lane, agent);
  } else if (kind === "crash") showCrash(lane.path);
  else if (kind === "review" && lane.reviews[0]) review(lane.reviews[0]);
}

/** Where on the ground's box a pointer is. */
function onBox(event: { clientX: number; clientY: number }): [number, number] {
  return [event.clientX - box.left, event.clientY - box.top];
}

function hitAt(event: PointerEvent | MouseEvent): string | null {
  const scene = liveScene.value;
  if (!scene) return null;
  const [x, y] = onBox(event);
  return hit(scene, road.value, x, y);
}

/** The lane a hit names, by path. */
function laneOfHit(what: string | null): string | null {
  if (!what) return null;
  const [kind, a] = what.split(":");
  if (kind !== "lane" && kind !== "agent") return null;
  return road.value.lanes[Number(a)]?.path ?? null;
}

function onMove(event: PointerEvent): void {
  if (!reduce.value) {
    lean.x = ((event.clientX - page.left) / page.width - 0.5) * 2;
    lean.y = ((event.clientY - page.top) / Math.max(1, page.height) - 0.5) * 2;
    wake();
  }
  if (drag.value) return point(null);
  const target = event.target as HTMLElement;
  // Over a row of the lane's stack: that lane is the one pointed at, and the row.
  const band = target.closest<HTMLElement>(".stk .band");
  hotRow.value = band ? bandEls.indexOf(band) : -1;
  if (band) {
    point(null);
    look.hot = stackPath.value;
    return;
  }
  if (target === hits.value) {
    const what = hitAt(event);
    look.hot = laneOfHit(what);
    point(lightOfHit(what));
    target.style.cursor = what ? "pointer" : "";
    return;
  }
  point(null);
  const word = target.closest<HTMLElement>(".lb.ln[data-act]");
  if (word) look.hot = laneOfHit(word.dataset.act ?? null);
  else if (!target.closest(".trow")) look.hot = null;
}

function onLeave(): void {
  lean.x = 0;
  lean.y = 0;
  wake();
  point(null);
  hotRow.value = -1;
  if (!drag.value) look.hot = null;
}

/** A click on the road: what is under it, or nothing (the camera back to the whole road: the lane
 * looked at let go, the moment flown to left). */
function onRoadClick(event: MouseEvent): void {
  const what = hitAt(event);
  if (what) return act(what);
  look.focus = null;
  flyBack();
}

function onWordClick(event: MouseEvent): void {
  const word = (event.target as HTMLElement).closest<HTMLElement>("[data-act]");
  if (word?.dataset.act) act(word.dataset.act);
}

/** A double click on a meeting's words on the road joins it, as its "Katıl" does. A CI gate takes
 * none: its one click does what it does. */
function onWordDouble(event: MouseEvent): void {
  const what = (event.target as HTMLElement).closest<HTMLElement>("[data-act]")?.dataset.act;
  if (what?.startsWith("fly:meet:")) join(what.slice("fly:meet:".length));
}

/** The wheel over the road: the horizon further or nearer, 1.5 to 12 hours. With a moment flown to
 * it does nothing, either way: the camera stays on the moment until Esc, the back button or a click
 * on the empty road. */
function onWheel(event: WheelEvent): void {
  point(null);
  if (look.fly) return;
  setHorizon(Math.min(HOURS_MOST, Math.max(HOURS_LEAST, horizon.target * (1 + event.deltaY * 0.0016))));
  wake();
}

/* ---------- a card driven onto its lane ---------- */

type Drag = { card: Card; agent: Agent; refill: number | null; sx: number; sy: number; x: number; y: number; live: boolean; off: boolean; target: "now" | "refill" | null };

const drag = ref<Drag | null>(null);

function grab(event: PointerEvent, card: Card): void {
  if (event.button !== 0) return;
  event.preventDefault();
  const agent = trayAgent(card);
  const fuel = fuels.value.find((each) => each.agent === agent);
  const refill = fuel?.schedulable && fuel.refill !== null ? fuel.refill : null;
  drag.value = { card, agent, refill, sx: event.clientX, sy: event.clientY, x: event.clientX, y: event.clientY, live: false, off: false, target: null };
  window.addEventListener("pointermove", dragMove);
  window.addEventListener("pointerup", dragEnd);
  window.addEventListener("pointercancel", dragCancel);
}

function dragMove(event: PointerEvent): void {
  const d = drag.value;
  if (!d) return;
  d.x = event.clientX;
  d.y = event.clientY;
  // With no road drawn (no WebGL 2) there is nowhere to drive it: it stays a click.
  if (!d.live && liveScene.value && Math.hypot(d.x - d.sx, d.y - d.sy) > 4) d.live = true;
  if (!d.live) return;
  const scene = liveScene.value;
  const inside = event.clientX > page.left && event.clientX < page.left + page.width && event.clientY > page.top && event.clientY < page.top + page.height;
  const [x, y] = onBox(event);
  const at = inside && scene ? scene.pick(x, y) : null;
  const own = road.value.lanes.findIndex((lane) => lane.path === d.card.path);
  const over = laneAt(road.value, at);
  d.off = over >= 0 && over !== own;
  d.target = at && over === own && lastLook ? dropTarget(lastLook, at, d.refill === null ? null : minutes(d.refill)) : null;
  look.held = { path: d.card.path, agent: d.agent, target: d.target, refill: d.refill };
}

function release(): Drag | null {
  window.removeEventListener("pointermove", dragMove);
  window.removeEventListener("pointerup", dragEnd);
  window.removeEventListener("pointercancel", dragCancel);
  const d = drag.value;
  drag.value = null;
  look.held = null;
  return d;
}

function dragEnd(): void {
  const d = release();
  if (!d) return;
  // A card clicked, not driven: its lane looked at, where its own buttons give it.
  if (!d.live) return selectLane(d.card.path);
  if (d.target === "now") giveNow(d.card);
  else if (d.target === "refill") giveAtRefill(d.card);
}

function dragCancel(): void {
  release();
}

/** What the card held over the road would do; elsewhere (another project's lane too), where it goes. */
const ghostLine = computed(() => {
  const d = drag.value;
  if (!d) return "";
  if (d.target === "now") return t(agentKey("overview.drag.now", d.agent));
  if (d.target === "refill" && d.refill !== null) return sayMoment(agentKey("overview.drag.refill", d.agent), agentKey("overview.drag.refillDay", d.agent), d.refill, now.value);
  const lane = lanes.value.find((each) => each.path === d.card.path);
  return lane ? t("overview.drag.to", { name: lane.name }) : "";
});

/* ---------- a lane's stack (C2·1 "Yalnız yol", lib/night/stack) ---------- */

/** The six jobs of a lane, under its name on the road: what its buttons do, top to bottom. The
 * projects folder's lane has four: a new session, a terminal, a job of the laps' and Finder, as its
 * row's menu in the terminal column. */
type RowId = "new" | "terminal" | "files" | "editor" | "server" | "card" | "lap" | "reveal";
type RowIcon = "plus" | "terminal" | "folder" | "editor" | "server" | "play" | "board" | "laps";
type StackRow = { id: RowId; icon: RowIcon; label: string; key: string; menu: "new" | "server" | null; run: boolean; inert: boolean };
/** What a row or a menu's item does. */
type StackAct = PlusKind | "terminal" | "files" | "editor" | "start" | "stop" | "restart" | "card" | "lap" | "reveal";

/** The icons the road draws in points of light, sampled from the app's own (`sampleGlyphs`). */
const GLYPH_ICONS: RowIcon[] = ["plus", "terminal", "folder", "editor", "server", "play", "board", "laps"];
const glyphHost = ref<HTMLElement | null>(null);

const filesKeys = keys("CmdOrCtrl+Shift+E");

/** The server's row says what it would do: a stopped (or crashed) server is started from it, a
 * running one opens its menu (a stray click never stops a server), one starting or stopping does
 * nothing until it stands. */
function rowsOf(lane: Lane): StackRow[] {
  if (lane.root) {
    return [
      { id: "new", icon: "plus", label: t("overview.stack.new"), key: "N", menu: "new", run: false, inert: false },
      { id: "terminal", icon: "terminal", label: t("overview.stack.terminal"), key: "T", menu: null, run: false, inert: false },
      { id: "lap", icon: "laps", label: t("projectMenu.addLap"), key: "", menu: null, run: false, inert: false },
      { id: "reveal", icon: "folder", label: t(isMac ? "files.reveal.mac" : isWindows ? "files.reveal.windows" : "files.reveal.linux"), key: "", menu: null, run: false, inert: false },
    ];
  }
  const busy = lane.project.status === "busy";
  const running = lane.serving === "running" && !busy;
  const server: StackRow = running
    ? { id: "server", icon: "server", label: t("overview.lane.server"), key: "", menu: "server", run: true, inert: false }
    : busy || lane.serving === "starting"
      ? { id: "server", icon: "server", label: t("overview.stack.starting"), key: "", menu: null, run: false, inert: true }
      : { id: "server", icon: "play", label: t("common.start"), key: "", menu: null, run: false, inert: false };
  return [
    { id: "new", icon: "plus", label: t("overview.stack.new"), key: "N", menu: "new", run: false, inert: false },
    { id: "terminal", icon: "terminal", label: t("overview.stack.terminal"), key: "T", menu: null, run: false, inert: false },
    { id: "files", icon: "folder", label: t("files.title"), key: filesKeys, menu: null, run: false, inert: false },
    { id: "editor", icon: "editor", label: t("common.openInEditor"), key: "E", menu: null, run: false, inert: false },
    server,
    { id: "card", icon: "board", label: t("board.addCard"), key: "K", menu: null, run: false, inert: false },
  ];
}

/** The lane whose stack shows (by path): the active one (`stackWant`). */
const stackPath = ref<string | null>(null);
const stackLane = computed<Lane | null>(() => lanes.value.find((lane) => lane.path === stackPath.value) ?? null);
const stackRows = computed<StackRow[]>(() => (stackLane.value ? rowsOf(stackLane.value) : []));
watch(stackRows, (rows) => {
  stack.icons = rows.map((row) => row.icon);
  wake();
});

/** The row the pointer is on, the one the keys are on, and the menu open beside its row. */
const hotRow = ref(-1);
const keyRow = ref(-1);
const menu = ref<{ kind: "new" | "server"; path: string; row: number } | null>(null);
const menuEl = ref<HTMLElement | null>(null);
const chip = ref<HTMLElement | null>(null);
const stackEl = ref<HTMLElement | null>(null);
/** The rows' buttons, by row, placed over their icons each frame. */
const bandEls: HTMLElement[] = [];
// What the road draws of the stack changed: a still ground (Reduce Motion) draws it once more.
watch([hotRow, keyRow, menu, stackPath], () => wake());
// The stack's lane left the road: the keys and its menu leave with it (WebKit tells no focusout of
// a row's button taken out of the page, so the stack would hold on to the lane that is gone).
watch(stackLane, (lane) => {
  if (lane || !stackPath.value) return;
  keyRow.value = -1;
  hotRow.value = -1;
  closeMenu();
});

/** The rows are drawn on the road this frame, for the lane shown (not fading out). */
const stackOn = ref(false);
/** The card a lane's "Kart ekle" opens, for its project. */
const cardFor = ref<string | null>(null);

function setBand(el: unknown, k: number): void {
  if (el instanceof HTMLElement) bandEls[k] = el;
}

/** The row whose chip shows: the one pointed at, else the one the keys are on; none while a menu is
 * open (the menu takes its place beside the icon). */
const chipRow = computed(() => (menu.value ? -1 : hotRow.value >= 0 ? hotRow.value : keyRow.value));
const chipOf = computed(() => stackRows.value[chipRow.value] ?? null);

/** The items of the new-session menu, as the panel's "+" offers them: the agents that are on, and a
 * chat with each that has one; the project's own agent marked with N. */
const newItems = computed(() => {
  const lane = stackLane.value;
  if (!lane) return [];
  const own = projectForeign(lane.project) ? null : projectAgent(lane.project);
  const out: Array<{ act: PlusKind; label: string; key: string }> = [];
  for (const agent of agentsFor("tab")) out.push({ act: agent, label: t(partOf(agent).newTab), key: own === agent ? "N" : "" });
  const chats = agentsFor("chat");
  for (const agent of chats) out.push({ act: `chat:${agent}`, label: chats.length > 1 ? `${t("chat.new")} · ${t(partOf(agent).newChat)}` : t("chat.new"), key: "" });
  return out;
});

/** Everything listed, for the card's project picker. */
const cardProjects = computed(() => (snapshot.value?.projects ?? []).map((project) => ({ path: project.path, name: project.name })));

function cardAdded(card: Card): void {
  if (board.value && !board.value.some((each) => each.id === card.id)) board.value = [...toRaw(board.value), card];
}

/** What a row or a menu's item does: each an existing call (no command of its own). */
function runAct(act: StackAct, path: string): void {
  const lane = lanes.value.find((each) => each.path === path);
  if (!lane) return;
  if (isPlusKind(act)) return openAsPlus(path, act);
  if (act === "terminal") return openPanelOn(path);
  if (act === "files") return showFiles(path);
  if (act === "editor") return void api.openEditor(path).catch(() => undefined);
  // The projects folder's: the Turlar page's new job set to it (lib/laps `lapNewIn`), and Finder.
  if (act === "lap") {
    lapNewIn.value = path;
    return;
  }
  if (act === "reveal") return void api.revealFolder(path).catch(() => undefined);
  if (act === "restart") return restart(path);
  if (act === "card") {
    hotRow.value = -1;
    cardFor.value = path;
    return;
  }
  // The server as its address line starts and stops it: one starting or stopping is let be (the
  // core holds its commands marked "ask first" for the go-ahead, as after any click).
  if (lane.project.status === "busy") return;
  if (act === "start" && lane.project.status !== "running") void api.act(path, "start").catch(() => undefined);
  else if (act === "stop" && lane.project.status === "running") void api.act(path, "stop").catch(() => undefined);
}

/** A row's own act, for a row with no menu. */
function rowAct(row: StackRow): StackAct | null {
  if (row.inert || row.menu) return null;
  if (row.id === "server") return "start";
  return row.id === "new" ? null : row.id;
}

/** A press on a row: a ring across the asphalt from its icon, then its act, or its menu opened
 * beside it (`keyboard`: with the keys in it), or closed again. */
function pressRow(k: number, event: MouseEvent): void {
  const row = stackRows.value[k];
  const path = stackPath.value;
  if (!row || !path) return;
  if (!reduce.value && !row.inert) ripple(k, performance.now());
  if (row.menu) {
    if (menu.value?.row === k) return closeMenu();
    return openMenu(row.menu, path, k, event.detail === 0);
  }
  closeMenu();
  const act = rowAct(row);
  if (act) runAct(act, path);
}

/** A menu row the keys are on is lit as the kit lights a row that is on (lib/hud lights a row's
 * hover, not its focus). */
function litRow(event: FocusEvent, on: boolean): void {
  const el = event.currentTarget as HTMLElement;
  if (on) el.dataset.on = "1";
  else delete el.dataset.on;
}

function openMenu(kind: "new" | "server", path: string, row: number, focus: boolean): void {
  menu.value = { kind, path, row };
  void nextTick(() => {
    placeMenu();
    if (focus) menuEl.value?.querySelector<HTMLElement>(".mi")?.focus({ preventScroll: true });
  });
}

function closeMenu(): void {
  if (!menu.value) return;
  menu.value = null;
  // A click gives a row's button and a menu's item the focus (WebKit focuses a button with a
  // tabindex), and WebKit tells no focusout of an item taken out of the page: once the menu is gone,
  // the keys are in the stack only if they went back to a row, else the stack would hold on to its
  // lane while another one is looked at.
  void nextTick(() => {
    const ae = document.activeElement;
    if (!(ae instanceof HTMLElement && stackEl.value?.contains(ae))) keyRow.value = -1;
  });
}

/** A menu's item: its act, the menu closed and, from the keys, the keys back on its row. */
function pickItem(act: StackAct, event: MouseEvent): void {
  const open = menu.value;
  if (!open) return;
  closeMenu();
  runAct(act, open.path);
  if (event.detail === 0) bandEls[open.row]?.focus({ preventScroll: true });
}

/** The menu back to its row, the keys with it. */
function menuBack(): void {
  const open = menu.value;
  closeMenu();
  if (open) bandEls[open.row]?.focus({ preventScroll: true });
}

/** A click anywhere else closes the menu; one on the road does nothing more. */
function onMenuOutside(event: MouseEvent): void {
  const open = menu.value;
  const target = event.target instanceof Node ? event.target : null;
  if (!open || !target || menuEl.value?.contains(target) || bandEls[open.row]?.contains(target)) return;
  closeMenu();
  const el = target instanceof HTMLElement ? target : null;
  if (el && root.value?.contains(el) && !el.closest(".glass, .gbar")) {
    event.preventDefault();
    event.stopPropagation();
  }
}

/** The keys left the stack and its menu. */
function onStackFocusOut(event: FocusEvent): void {
  const to = event.relatedTarget instanceof Node ? event.relatedTarget : null;
  if (to && (stackEl.value?.contains(to) || menuEl.value?.contains(to))) return;
  keyRow.value = -1;
}

/** A row's icon this frame on the page, by the painter's marks (null: not drawn). */
function markOf(k: number): { x: number; y: number; half: number; lane: number } | null {
  const m = stack.marks.find((each) => each.k === k);
  if (!m) return null;
  const dx = page.left - box.left;
  const dy = page.top - box.top;
  return { x: m.x - dx, y: m.y - dy, half: m.half, lane: m.lane };
}

/** The menu beside its row's icon, level with it; on the left when the right has no room. */
function placeMenu(): void {
  const el = menuEl.value;
  const open = menu.value;
  const m = open ? markOf(open.row) : null;
  if (!el || !m) return;
  const w = el.offsetWidth;
  const h = el.offsetHeight;
  let x = m.x + m.half + 12;
  if (x + w > page.width - 8) x = m.x - m.half - 12 - w;
  const y = Math.max(8, Math.min(page.height - h - 8, m.y - 15));
  el.style.transform = `translate(${x.toFixed(1)}px,${y.toFixed(1)}px)`;
  el.style.visibility = "";
}

/** The rects (on the ground's canvas) the stack keeps out of: the page's panels, edges and hint
 * (`obstacles`), the terminal panel, the back button. */
function stackAvoid(avoid: Rect[]): void {
  const dx = page.left - box.left;
  const dy = page.top - box.top;
  const on = (r: Rect): Rect => ({ left: r.left + dx, top: r.top + dy, right: r.right + dx, bottom: r.bottom + dy });
  const fromScreen = (el: Element | null | undefined): Rect | null => {
    const r = el?.getBoundingClientRect();
    return r && r.width && r.height ? { left: r.left - box.left, top: r.top - box.top, right: r.right - box.left, bottom: r.bottom - box.top } : null;
  };
  const hard = avoid.map(on);
  const panel = fromScreen(document.querySelector(".term-panel"));
  for (const r of [panel, fromScreen(root.value?.querySelector(".backbtn"))]) if (r) hard.push(r);
  stack.hard = hard;
  // Where the road seen ends: the page's foot, or the terminal panel's top over it.
  stack.foot = Math.min(page.height + dy, panel ? panel.top : Infinity);
}

/** The lane whose stack would show now: the active one alone (clicked, or picked with 1–9 or ← →;
 * the pointer opens none, the user's word, 2026-11-28), held while its menu is open, the keys are in
 * it or its card is being written. It comes once its name has room under it (the camera still
 * flying to it) and stays while the lane is looked at, so its bead runs down once. None while a
 * moment is flown to, a card is driven or the road's words wait for the fly-in. */
function stackWant(scene: Scene): string | null {
  if (menu.value) return menu.value.path;
  if (keyRow.value >= 0 && stackPath.value) return stackPath.value;
  if (cardFor.value) return stackPath.value;
  if (!labelsOn.value || look.fly || drag.value) return null;
  const path = look.focus;
  if (!path || path === stackPath.value) return path;
  const i = road.value.lanes.findIndex((lane) => lane.path === path);
  return i >= 0 && rowsFor(scene, road.value, i, stack.hard) ? path : null;
}

function setStack(path: string | null): void {
  stackPath.value = path;
  hotRow.value = -1;
  stack.path = path;
  stack.icons = stackRows.value.map((row) => row.icon);
}

/** Each frame: which lane's stack shows, the rows' buttons over their icons, the chip beside the row
 * pointed at, the menu beside its row. */
function stackFrame(scene: Scene, avoid: Rect[]): void {
  stackAvoid(avoid);
  const want = stackWant(scene);
  if (want !== stackPath.value) setStack(want);
  stack.hot = hotRow.value >= 0 ? hotRow.value : keyRow.value >= 0 ? keyRow.value : (menu.value?.row ?? -1);
  stack.pointed = (!!look.hot && look.hot === stackPath.value) || keyRow.value >= 0 || !!menu.value;
  const on = !!stackPath.value && stack.marks.length === stackRows.value.length && !!stack.shown && stack.shown === stackPath.value;
  if (stackOn.value !== on) stackOn.value = on;
  if (!on) {
    chipLit(chip.value, false);
    return;
  }
  // Each row's button: the lane's width, from halfway to the row above to halfway to the one below;
  // the first one starts under the lights of the lane (a light's own click stays the light's).
  const marks = stack.marks.map((m) => markOf(m.k)).filter((m): m is NonNullable<typeof m> => !!m);
  const floor = agentFloor(scene);
  marks.forEach((m, i) => {
    const el = bandEls[i];
    if (!el) return;
    let up = i > 0 ? (marks[i - 1].y + m.y) / 2 : m.y - (marks[1] ? (marks[1].y - m.y) / 2 : 12);
    const dn = i < marks.length - 1 ? (marks[i + 1].y + m.y) / 2 : m.y + (m.y - marks[i - 1].y) / 2;
    if (i === 0) up = Math.max(up, floor);
    el.style.transform = `translate(${(m.x - m.lane / 2).toFixed(1)}px,${up.toFixed(1)}px)`;
    el.style.width = `${m.lane.toFixed(1)}px`;
    el.style.height = `${Math.max(0, dn - up).toFixed(1)}px`;
  });
  placeChip(marks, avoid);
  if (menu.value) placeMenu();
}

/** How low on the page the lights of the stack's lane reach (a waiting one's column, its head):
 * the rows' buttons start under it. */
function agentFloor(scene: Scene): number {
  const i = road.value.lanes.findIndex((lane) => lane.path === stackPath.value);
  const lane = road.value.lanes[i];
  let floor = -Infinity;
  for (const agent of lane?.agents ?? []) {
    const head = scene.project(...headAt(road.value, i, agent.key));
    if (head) floor = Math.max(floor, head[1] - (page.top - box.top) + 16);
  }
  return floor;
}

/** The chip beside the row pointed at: its icon, name and key, on the side with room (clear of the
 * panels). */
let chipSize = { key: "", w: 0, h: 0 };

function placeChip(marks: Array<{ x: number; y: number; half: number }>, avoid: Rect[]): void {
  const el = chip.value;
  const m = chipRow.value >= 0 ? marks[chipRow.value] : null;
  if (!el || !m) {
    chipLit(el, false);
    return;
  }
  const key = el.dataset.k ?? "";
  if (key !== chipSize.key) chipSize = { key, w: el.offsetWidth, h: el.offsetHeight };
  const { w, h } = chipSize;
  const y = m.y - h / 2;
  const meets = (x: number): boolean =>
    x < 6 ||
    x + w > page.width - 6 ||
    avoid.some((r) => r.left !== -Infinity && r.right !== Infinity && x < r.right && x + w > r.left && y < r.bottom && y + h > r.top);
  let x = m.x + m.half + 12;
  if (meets(x)) x = m.x - m.half - 12 - w;
  el.style.transform = `translate(${x.toFixed(1)}px,${y.toFixed(1)}px)`;
  chipLit(el, true);
}

/** The chip shown or not: its class written only when it changes. A class list's add or remove
 * writes the attribute even when nothing changes, and every such write each frame had the HUD kit
 * measure the whole window again each frame. */
function chipLit(el: HTMLElement | null | undefined, on: boolean): void {
  if (el && el.classList.contains("on") !== on) el.classList.toggle("on", on);
}

/** The keys of a lane's stack and its menu (before the page's own): ↓ goes into the shown stack,
 * ↑ ↓ along it, → or Return opens a row's menu, Esc leaves; in a menu ↑ ↓, Return runs its item,
 * ← Esc or Tab go back to its row. n, t, e and k do their row's job on the lane looked at, N opens
 * its new-session menu. True when the key was the stack's. */
function stackKey(event: KeyboardEvent): boolean {
  const k = event.key;
  const ae = document.activeElement;
  if (menu.value && ae && menuEl.value?.contains(ae)) {
    const items = [...menuEl.value.querySelectorAll<HTMLElement>(".mi")];
    const j = items.indexOf(ae as HTMLElement);
    if (k === "ArrowDown" || k === "ArrowUp") {
      event.preventDefault();
      items[(j + (k === "ArrowDown" ? 1 : -1) + items.length) % items.length]?.focus({ preventScroll: true });
      return true;
    }
    if (k === "ArrowLeft" || k === "Escape" || k === "Tab") {
      event.preventDefault();
      menuBack();
      return true;
    }
    return k === "Enter" || k === " ";
  }
  const i = ae instanceof HTMLElement ? bandEls.indexOf(ae) : -1;
  if (i >= 0) {
    if (k === "ArrowDown" || k === "ArrowUp") {
      event.preventDefault();
      closeMenu();
      const n = stackRows.value.length;
      if (k === "ArrowUp" && i === 0) (ae as HTMLElement).blur();
      else bandEls[(i + (k === "ArrowDown" ? 1 : -1) + n) % n]?.focus({ preventScroll: true });
      return true;
    }
    const row = stackRows.value[i];
    if (k === "ArrowRight" && row?.menu && stackPath.value) {
      event.preventDefault();
      if (!reduce.value) ripple(i, performance.now());
      openMenu(row.menu, stackPath.value, i, true);
      return true;
    }
    if (k === "Escape") {
      event.preventDefault();
      closeMenu();
      (ae as HTMLElement).blur();
      return true;
    }
    if (k === "Enter" || k === " ") return true;
    // Another lane, by the arrows or the tower's numbers: the keys leave the stack with it.
    if (k === "ArrowLeft" || k === "ArrowRight" || /^[1-9]$/.test(k)) (ae as HTMLElement).blur();
  } else if (k === "ArrowDown") {
    if (!stackOn.value || !stackPath.value) return false;
    event.preventDefault();
    // The stack gone into is the lane looked at.
    if (stackPath.value !== look.focus) selectLane(stackPath.value);
    bandEls[0]?.focus({ preventScroll: true });
    return true;
  }
  if (k === "Escape" && menu.value) {
    event.preventDefault();
    closeMenu();
    return true;
  }
  const lane = focused.value;
  if (!lane) return false;
  if (k === "N" || (k === "n" && projectForeign(lane.project))) {
    // A project set to a newer Pitwall's agent starts nothing by it: its menu asks which agent.
    event.preventDefault();
    if (stackOn.value && stackPath.value === lane.path) openMenu("new", lane.path, 0, true);
    return true;
  }
  // The projects folder has no editor's row and no board.
  const keyActs = lane.root ? ({ n: projectAgent(lane.project), t: "terminal" } as const) : ({ n: projectAgent(lane.project), t: "terminal", e: "editor", k: "card" } as const);
  const act = (keyActs as Partial<Record<string, StackAct>>)[k];
  if (!act || event.shiftKey) return false;
  event.preventDefault();
  runAct(act, lane.path);
  return true;
}

/** ⇧⌘E (Ctrl+Shift+E) on the page: the files of the lane looked at (or whose stack the keys are in),
 * ahead of the window's own (the list's selection). */
function onFilesKey(event: KeyboardEvent): void {
  if (!(isMac ? event.metaKey : event.ctrlKey) || !event.shiftKey || event.altKey || event.code !== "KeyE") return;
  const path = keyRow.value >= 0 || menu.value ? stackPath.value : look.focus;
  // The projects folder has no Files window: the window's own keys go on; so they do in a Files
  // window, for the one the keyboard is in.
  if (!path || lanes.value.find((lane) => lane.path === path)?.root || panelTyping.value || document.querySelector("dialog[open]")) return;
  const target = event.target instanceof HTMLElement ? event.target : null;
  if (target?.closest("input, textarea, select, [contenteditable], .term-panel, .files-win")) return;
  event.preventDefault();
  event.stopImmediatePropagation();
  if (!event.repeat) filesKey(target, path);
}

/** The icons' strokes as points on their 24-unit box, from the app's own icons rendered out of
 * sight: each stroke sampled every 0.9 units; one too short (a lamp), a single point. */
function sampleGlyphs(): void {
  const host = glyphHost.value;
  if (!host) return;
  const ns = "http://www.w3.org/2000/svg";
  for (const svg of host.querySelectorAll<SVGSVGElement>("svg[data-glyph]")) {
    const name = svg.dataset.glyph;
    if (!name || hasGlyph(name)) continue;
    const out: GlyphPoint[] = [];
    const sample = (el: SVGGeometryElement): void => {
      if (typeof el.getTotalLength !== "function") return;
      const len = el.getTotalLength();
      if (len < 0.5) {
        const p = el.getPointAtLength(0);
        out.push({ u: p.x, v: p.y, dot: true });
        return;
      }
      const n = Math.max(2, Math.ceil(len / 0.9));
      for (let i = 0; i <= n; i++) {
        const p = el.getPointAtLength((i / n) * len);
        out.push({ u: p.x, v: p.y, dot: false });
      }
    };
    for (const el of [...svg.querySelectorAll<SVGGeometryElement>("path, rect, circle")]) {
      if (el.tagName.toLowerCase() !== "path") {
        sample(el);
        continue;
      }
      for (const part of (el.getAttribute("d") ?? "").split(/(?=M)/)) {
        const p = document.createElementNS(ns, "path");
        p.setAttribute("d", part);
        svg.appendChild(p);
        sample(p);
        p.remove();
      }
    }
    if (out.length) setGlyph(name, out);
  }
}

/* ---------- the keys ---------- */

function onKey(event: KeyboardEvent): void {
  if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey) return;
  if (panelTyping.value || document.querySelector("dialog[open]") || inDelta(event)) return;
  const target = event.target instanceof HTMLElement ? event.target : null;
  if (target?.closest("input, textarea, select, [contenteditable], .term-panel")) return;
  if (stackKey(event)) return;
  // Return answers the radio from the page itself: a control with a Return of its own (a button,
  // a row of the tower, the sidebar's) keeps it.
  const plain = !target || target === document.body || target === root.value;
  if (event.key === "Escape") {
    // One step back: a card held, the moment flown to, the lane looked at.
    if (drag.value) release();
    else if (look.fly) flyBack();
    else if (look.focus) look.focus = null;
    else return;
    event.preventDefault();
    return;
  }
  const list = lanes.value;
  if (/^[1-9]$/.test(event.key)) {
    // By the tower's numbers, the ones on screen; the arrows go along the road.
    const lane = tower.value[Number(event.key) - 1];
    if (!lane) return;
    event.preventDefault();
    focusLane(lane.path);
  } else if (event.key === "ArrowRight" || event.key === "ArrowLeft") {
    if (!list.length) return;
    event.preventDefault();
    const by = event.key === "ArrowRight" ? 1 : -1;
    const at = list.findIndex((lane) => lane.path === look.focus);
    const to = at < 0 ? (by > 0 ? 0 : list.length - 1) : (at + by + list.length) % list.length;
    selectLane(list[to].path);
  } else if (event.key === "Enter" && plain && radio.value.length) {
    event.preventDefault();
    answer(radio.value[0]);
  }
}

/* ---------- the lower thirds ---------- */

type Banner = { id: number; cls: string; agent: Agent | null; icon: "server" | "laps"; project: string; text: string };

/** The ones on screen, the newest at the bottom; those that came while the screen was full wait in
 *  line and come on, one at a time, as the ones up go. In memory only. */
const banners = ref<Banner[]>([]);
const bannerLine: Banner[] = [];
/** When each one on screen came up, and the timer that takes it down. */
const bannerUp = new Map<number, { at: number; timer: number }>();
let bannerNext = 0;
let bannerId = 0;
/** Shown together at most, and kept in line at most beyond them (the oldest waiting go first). */
const BANNERS = 3;
const BANNER_LINE = 6;
/** How long one stays up; shorter while others wait for its room. */
const BANNER_MS = 4200;
const BANNER_BUSY_MS = 2400;
/** A pause between one going and the next coming, so the two don't cross. */
const BANNER_GAP_MS = 220;

const sameBanner = (a: Omit<Banner, "id">, b: Omit<Banner, "id">): boolean => a.project === b.project && a.text === b.text && a.cls === b.cls;

/** Takes it down in `ms`, or sooner if it was already set to go sooner. */
function bannerDown(id: number, ms: number): void {
  const up = bannerUp.get(id);
  if (!up) return;
  window.clearTimeout(up.timer);
  up.timer = window.setTimeout(() => {
    bannerUp.delete(id);
    banners.value = banners.value.filter((each) => each.id !== id);
    if (bannerLine.length) {
      window.clearTimeout(bannerNext);
      bannerNext = window.setTimeout(bannerFromLine, BANNER_GAP_MS);
    }
  }, ms);
}

function bannerShow(entry: Banner): void {
  banners.value = [...banners.value, entry];
  bannerUp.set(entry.id, { at: Date.now(), timer: 0 });
  bannerDown(entry.id, bannerLine.length ? BANNER_BUSY_MS : BANNER_MS);
}

function bannerFromLine(): void {
  while (bannerLine.length && banners.value.length < BANNERS) bannerShow(bannerLine.shift() as Banner);
}

/** The line has someone in it: the oldest one up goes once it has been up a while. */
function bannerHurry(): void {
  const oldest = banners.value[0];
  const up = oldest && bannerUp.get(oldest.id);
  if (up) bannerDown(oldest.id, Math.max(0, BANNER_BUSY_MS - (Date.now() - up.at)));
}

function banner(entry: Omit<Banner, "id">): void {
  // The same news again: the one up stays longer, and a copy in line is not added.
  const shown = banners.value.find((each) => sameBanner(each, entry));
  if (shown) return bannerDown(shown.id, bannerLine.length ? BANNER_BUSY_MS : BANNER_MS);
  if (bannerLine.some((each) => sameBanner(each, entry))) return;
  const next = { ...entry, id: ++bannerId };
  if (banners.value.length < BANNERS && !bannerLine.length) return bannerShow(next);
  bannerLine.push(next);
  if (bannerLine.length > BANNER_LINE) bannerLine.shift();
  if (banners.value.length < BANNERS) {
    window.clearTimeout(bannerNext);
    bannerNext = window.setTimeout(bannerFromLine, BANNER_GAP_MS);
  } else bannerHurry();
}

const BANNER_WAITS = { permission: "overview.banner.permission", asking: "overview.banner.asking", finished: "overview.banner.finished" } as const;

/** What the road showed when it last changed: each wait by its session, each server, the crashed
 * ones until they run again, each lap's run under way. Kept here only, for the banners. */
type Seen = { waits: Map<string, string>; serving: Map<string, Serving>; down: Set<string>; runs: Map<string, string | null> | null };
let seen: Seen | null = null;

watch(
  [lanes, lapList],
  ([list, laps]) => {
    // Nothing is seen before the first snapshot, or all the road would be news at once.
    if (!snapshot.value) return;
    const waitsNow = new Map<string, string>();
    const serving = new Map<string, Serving>();
    const down = new Set(seen?.down ?? []);
    for (const lane of list) {
      serving.set(lane.path, lane.serving);
      // A wait a tab's program told of is drawn, never told: it is seen once its session tells it.
      for (const agent of lane.agents) if (isWait(agent.state) && !agent.heard) waitsNow.set(agent.key, agent.state);
    }
    // The laps come apart from the snapshot: their runs are seen once they are there.
    const runs = lapState.value ? new Map(laps.map((lap) => [lap.id, lap.running?.run ?? null])) : null;
    if (seen) {
      for (const lane of list) {
        for (const agent of lane.agents) {
          if (!isWait(agent.state) || agent.heard || seen.waits.get(agent.key) === agent.state) continue;
          banner({ cls: "hot", agent: agent.agent, icon: "server", project: lane.name, text: t(agentKey(BANNER_WAITS[agent.state], agent.agent)) });
        }
        const was = seen.serving.get(lane.path);
        if (lane.serving === "crashed" && was !== "crashed") banner({ cls: "cr", agent: null, icon: "server", project: lane.name, text: t("overview.banner.crashed") });
        if (lane.serving === "running" && down.has(lane.path)) banner({ cls: "run", agent: null, icon: "server", project: lane.name, text: t("overview.banner.up") });
      }
      for (const lap of seen.runs ? laps : []) {
        const lane = list.find((each) => lapOn(lap.place, each));
        if (!lane) continue;
        const before = seen.runs?.get(lap.id) ?? null;
        const run = lap.running?.run ?? null;
        if (before && before !== run) banner({ cls: "lap", agent: null, icon: "laps", project: lane.name, text: t("overview.banner.lapDone", { name: lap.name }) });
        if (run && run !== before) banner({ cls: "lap", agent: null, icon: "laps", project: lane.name, text: t("overview.banner.lapStarted", { name: lap.name }) });
      }
    }
    for (const lane of list) {
      if (lane.serving === "crashed") down.add(lane.path);
      else if (lane.serving !== "starting") down.delete(lane.path);
    }
    seen = { waits: waitsNow, serving, down, runs };
  },
  { immediate: true },
);

/* ---------- the looked-at lane's keys ---------- */

/** The tower reaches down to the hint's corner (many lanes): the hint stands beside it. */
const hintBeside = ref(false);
function placeHint(): void {
  const low = root.value?.querySelector(".lcol > .tower")?.getBoundingClientRect().bottom ?? 0;
  hintBeside.value = low > page.top + page.height - 44;
}
watch(() => [lanes.value.length, look.focus], placeHint, { flush: "post" });

/* ---------- the call ---------- */

/** The call's lap, as the laps' state has it now. */
const callLap = computed(() => {
  const open = call.value;
  return open?.kind === "lap" ? (lapList.value.find((lap) => lap.id === open.lap) ?? null) : null;
});

function closeCall(): void {
  call.value = null;
}

/** What keeps a call apart from another (walk): a new one opens its own dialog. */
const callKey = computed(() => keyOf(call.value));

// A run whose result shows that ends meanwhile (the user watched it) is read at once, as on the
// Laps page.
watch(
  () => {
    const open = call.value;
    return open?.kind === "lap" && callLap.value?.last.some((mark) => mark.id === open.run && mark.unread) ? open.run : null;
  },
  (run) => {
    if (run && callLap.value) readRun(callLap.value, run);
  },
);

/* ---------- life ---------- */

useBlockedMarks();

let resized: ResizeObserver | null = null;
let labelsTimer = 0;

onMounted(() => {
  setGo({ project: (path) => emit("openProject", path), page: (to) => emit("openPage", to) });
  if (layer.value) labels = new Labels(layer.value);
  if (root.value) stopCockpit = mountCockpit(root.value);
  measure();
  resized = new ResizeObserver(() => {
    measure();
    placeHint();
    fitBar();
  });
  if (root.value) resized.observe(root.value);
  fitBar();
  void document.fonts?.ready.then(fitBar);
  window.addEventListener("resize", measure);
  window.addEventListener("keydown", onKey);
  window.addEventListener("keydown", onFilesKey, true);
  window.addEventListener("click", onMenuOutside, true);
  motionQuery?.addEventListener("change", onMotion);
  void nextTick(sampleGlyphs);
  // Should the fly-in never come down (no frame drawn for it), the words come all the same.
  if (!labelsOn.value) {
    labelsTimer = window.setTimeout(() => {
      labelsOn.value = true;
      wake();
    }, 6000);
  }
  wake();
});

onBeforeUnmount(() => {
  // Another page: the call goes with this one (its tab back to the panel).
  call.value = null;
  cardEdit.value = null;
  stopCockpit?.();
  stopCockpit = null;
  stopFrames();
  release();
  resized?.disconnect();
  window.removeEventListener("resize", measure);
  window.removeEventListener("keydown", onKey);
  window.removeEventListener("keydown", onFilesKey, true);
  window.removeEventListener("click", onMenuOutside, true);
  motionQuery?.removeEventListener("change", onMotion);
  // The stack goes with the page: the road fades it out under the next one.
  stack.path = null;
  stack.hot = -1;
  stack.pointed = false;
  window.clearTimeout(labelsTimer);
  for (const up of bannerUp.values()) window.clearTimeout(up.timer);
  window.clearTimeout(bannerNext);
  labels?.clear();
  labels = null;
  look.hot = null;
  look.hotGate = null;
  lean.x = 0;
  lean.y = 0;
});
</script>

<template>
  <main ref="root" :class="['overview', 'holo', { dragging: !!drag?.live, 'holo-wait': !cockpit.entered }]" @pointermove="onMove" @pointerleave="onLeave">
    <!-- The road under the panels: a click, a point and the wheel reach it here. -->
    <div ref="hits" class="hits" @click="onRoadClick" @wheel.prevent="onWheel"></div>
    <div id="road-ink" ref="layer" :class="['lbls', { on: labelsOn, drag: !!drag?.live }]" aria-hidden="true" @click="onWordClick" @dblclick="onWordDouble" @wheel.prevent="onWheel"></div>
    <!-- The agent whose light the pointer is over, just above it (placed each frame). -->
    <div v-if="pointedName" ref="tip" class="ltip" aria-hidden="true">
      <span>{{ pointedName }}</span>
    </div>
    <!-- A lane's stack: its rows' buttons over the icons the road draws under its name (lib/night/
         stack), placed each frame; the chip beside the row pointed at, a row's menu beside it. -->
    <div
      ref="stackEl"
      :class="['stk', { on: stackOn }]"
      role="menu"
      :aria-label="stackLane ? t('overview.stack.label', { name: stackLane.name }) : undefined"
      @wheel.prevent="onWheel"
      @focusout="onStackFocusOut"
    >
      <button
        v-for="(row, k) in stackRows"
        :key="row.id"
        :ref="(el) => setBand(el, k)"
        type="button"
        :class="['band', { open: menu?.row === k, inert: row.inert }]"
        role="menuitem"
        tabindex="-1"
        :aria-label="row.label"
        :aria-haspopup="row.menu ? 'menu' : undefined"
        :aria-disabled="row.inert ? 'true' : undefined"
        @click="pressRow(k, $event)"
        @focus="keyRow = k"
      ></button>
    </div>
    <div ref="chip" class="gchip" :data-k="chipOf ? `${stackPath}|${chipOf.label}|${chipOf.key}|${chipOf.run}` : ''" aria-hidden="true">
      <template v-if="chipOf">
        <span class="gl"><Icon :name="chipOf.icon" :size="12" /><span>{{ chipOf.label }}</span><i v-if="chipOf.run" class="dotrun"></i></span>
        <span v-if="chipOf.key || chipOf.menu === 'server'" class="kb"><Icon v-if="chipOf.menu === 'server'" name="chevron" :size="10" /><template v-else>{{ chipOf.key }}</template></span>
      </template>
    </div>
    <div v-if="menu" ref="menuEl" class="smenu" data-hroot="menu" data-h="pane" data-cut="6 6 6 6" role="menu" style="visibility: hidden">
      <template v-if="menu.kind === 'new'">
        <button v-for="item in newItems" :key="item.act" type="button" class="mi" data-h="row" role="menuitem" tabindex="-1" @focus="litRow($event, true)" @blur="litRow($event, false)" @click="pickItem(item.act, $event)">
          <AgentMark v-if="isAgent(item.act)" :agent="item.act" :size="13" />
          <Icon v-else name="chat" :size="14" />
          <span class="ml">{{ item.label }}</span>
          <span class="kb">{{ item.key }}</span>
        </button>
      </template>
      <template v-else>
        <div class="mh"><i class="dotrun"></i>{{ t("overview.stack.running") }}</div>
        <button type="button" class="mi" data-h="row" role="menuitem" tabindex="-1" @focus="litRow($event, true)" @blur="litRow($event, false)" @click="pickItem('restart', $event)">
          <Icon name="restart" :size="14" />
          <span class="ml">{{ t("common.restart") }}</span>
        </button>
        <button type="button" class="mi" data-h="row" role="menuitem" tabindex="-1" @focus="litRow($event, true)" @blur="litRow($event, false)" @click="pickItem('stop', $event)">
          <Icon name="stop" :size="14" />
          <span class="ml">{{ t("common.stop") }}</span>
        </button>
      </template>
    </div>
    <!-- The rows' icons, out of sight: the road draws them from their strokes (`sampleGlyphs`). -->
    <div ref="glyphHost" class="glyphs" aria-hidden="true">
      <Icon v-for="name in GLYPH_ICONS" :key="name" :name="name" :size="24" :data-glyph="name" />
    </div>

    <!-- The page's bar, over the sky: its free space drags the window. -->
    <div ref="barEl" class="gbar" :data-tauri-drag-region="dragRegion">
      <div class="tt">
        <div class="t1">{{ t("overview.nav") }}</div>
        <div class="t2">{{ date }} · <span class="num">{{ clock(now) }}</span></div>
      </div>
      <span class="pill wk" :title="tight >= 3 ? working.join('') : undefined"><span :class="['spin', { still: !workingCount }]" aria-hidden="true"></span><span v-if="working[0]" class="pw">{{ working[0] }}</span><b>{{ working[1] }}</b><span v-if="working[2]" class="pw">{{ working[2] }}</span></span>
      <span :class="['pill', 'wt', { hot: waitCount }]" :title="tight >= 5 ? waits.join('') : undefined"><i :class="waitCount ? 'or' : 'gy'" aria-hidden="true"></i><span v-if="waits[0]" class="pw">{{ waits[0] }}</span><b>{{ waits[1] }}</b><span v-if="waits[2]" class="pw">{{ waits[2] }}</span></span>
      <span class="pill sv" :title="tight >= 3 ? [servers.join(''), crashCount ? t('overview.crashed', { count: crashCount }) : ''].filter(Boolean).join(' · ') : undefined">
        <i class="gd" aria-hidden="true"></i><span v-if="servers[0]" class="pw">{{ servers[0] }}</span><b>{{ servers[1] }}</b><span v-if="servers[2]" class="pw">{{ servers[2] }}</span>
        <template v-if="crashCount"><span class="pw">·</span><span class="crt pw">{{ t("overview.crashed", { count: crashCount }) }}</span><b class="crt cn" aria-hidden="true">{{ crashCount }}</b></template>
      </span>
      <!-- The calendar's meeting near or under way (lib/meetings): its name, how soon or how long
           it has left, and "Katıl", which the core opens. -->
      <span v-if="nearMeeting" :class="['pill', 'meet', { on: live(nearMeeting, now) }]">
        <Icon name="calendar" :size="13" />
        <span class="mn">{{ nearMeeting.title || t("overview.meeting.untitled") }}</span>
        <span class="mw num">{{ meetWhen(nearMeeting) }}</span>
        <button type="button" class="mb jb" data-h="btn" data-primary data-cut="4" @click="join(nearMeeting.id)">{{ t("overview.meeting.join") }}<Icon name="arrow-up-right" :size="11" /></button>
      </span>
      <!-- Posta: the new mail written to the user, a count as the others are; pointed at, the kit
           lights its plate, and a click opens Posta. -->
      <button v-if="mailFreshCount" type="button" class="pill mailp" data-h="btn" data-quiet data-cut="3" :title="tight >= 1 ? mailFreshWords.join('') : undefined" :aria-label="mailFreshWords.join('')" @click="emit('openPage', 'mail')">
        <Icon class="pi" name="mail" :size="13" /><i data-h="dot" data-tone="white" aria-hidden="true"></i><span v-if="mailFreshWords[0]" class="pw">{{ mailFreshWords[0] }}</span><b>{{ mailFreshWords[1] }}</b><span v-if="mailFreshWords[2]" class="pw">{{ mailFreshWords[2] }}</span>
      </button>
      <button v-if="chatFreshCount" type="button" class="pill mailp" data-h="btn" data-quiet data-cut="3" :title="tight >= 1 ? chatFreshWords.join('') : undefined" :aria-label="chatFreshWords.join('')" @click="emit('openPage', 'gchat')">
        <Icon class="pi" name="chat" :size="13" /><i data-h="dot" data-tone="white" aria-hidden="true"></i><span v-if="chatFreshWords[0]" class="pw">{{ chatFreshWords[0] }}</span><b>{{ chatFreshWords[1] }}</b><span v-if="chatFreshWords[2]" class="pw">{{ chatFreshWords[2] }}</span>
      </button>
      <span class="sp" :data-tauri-drag-region="dragRegion"></span>
      <HorizonRuler />
    </div>

    <!-- Lower thirds: what changed on the road, a moment each; nothing is told beyond this page.
         Out of sight while the call is up: they stand where it does, and would show over its top. -->
    <TransitionGroup name="bn" tag="div" :class="['banners', { away: !!call }]" aria-live="polite">
      <div v-for="entry in banners" :key="entry.id" :class="['bnr', entry.cls]">
        <span class="bm"><AgentMark v-if="entry.agent" :agent="entry.agent" :size="13" /><Icon v-else :name="entry.icon" :size="13" /></span>
        <span class="bp">{{ entry.project }}</span><span class="bt">{{ entry.text }}</span>
      </div>
    </TransitionGroup>

    <!-- Left the tower and under it the radio; right the fuel, what is ahead (or the lane looked
         at) and under them the tray. The radio and the tray step aside while the panel is open. -->
    <div class="lcol">
      <OverviewTower v-if="lanes.length" />
      <OverviewRadio v-if="LOWER_PANELS" v-show="!panelUp" />
    </div>
    <div class="rcol">
      <OverviewFuel />
      <!-- The lower sheet: what is ahead, or the lane looked at; in the cockpit it turns over between
           them (lib/night/cockpit), from one lane to another it fills again. -->
      <section
        v-if="focused || ahead.length"
        ref="altEl"
        class="glass alt"
        data-h="sheet"
        data-bend="right"
        data-cut="14 4 14 4"
        data-grid="0 34 67.5 42"
        :aria-label="focused ? focused.name : t('overview.ahead')"
      >
        <Transition :css="false" mode="out-in" @leave="cockpitLeave" @enter="cockpitEnter">
          <LanePanel v-if="focused" :key="focused.path" :lane="focused" />
          <OverviewAhead v-else />
        </Transition>
      </section>
      <OverviewTray v-if="LOWER_PANELS && lanes.length" v-show="!panelUp" :held="drag?.live ? drag.card.id : null" :road="!!liveScene" @grab="grab" />
    </div>

    <!-- No lane on the road: no project listed yet, or none a favourite or at work. -->
    <p v-if="snapshot && !lanes.length" class="none">{{ snapshot.projects.length ? t("popover.noneWorking") : t("window.emptyLine1") }}</p>

    <Transition name="fd">
      <button v-if="look.fly" type="button" class="backbtn" @click="flyBack()">← {{ t("overview.back") }}</button>
    </Transition>
    <Transition name="fd">
      <div v-if="focused && !look.fly" :class="['fhint', { beside: hintBeside }]">
        <kbd>←</kbd><kbd>→</kbd> {{ t("overview.hint.switch") }} · <kbd>{{ keys("Escape") }}</kbd> {{ t("overview.hint.back") }}
      </div>
    </Transition>

    <!-- The call, at the top of the page (out of the page's own styles). -->
    <Teleport to="body">
      <OverviewCall v-if="call" :key="callKey" :call="call" :page="root" :lap="callLap" :elsewhere="lapState?.elsewhere ?? false" @close="closeCall" />
    </Teleport>

    <!-- A lane's "Kart ekle": the Board page's own dialog, here (no page is gone to). -->
    <CardDialog v-if="cardFor" :card="null" :path="cardFor" :projects="cardProjects" @added="cardAdded" @close="cardFor = null" />
    <!-- A card of the lane's panel double-clicked: the same dialog, to edit it. -->
    <CardDialog v-if="cardEdit" :card="cardEdit" :path="cardEdit.path" :projects="cardProjects" @close="cardEdit = null" />

    <Teleport to="body">
      <div v-if="drag?.live" class="ov-ghost" :style="{ left: `${drag.x}px`, top: `${drag.y}px` }">
        <div class="gcard"><AgentMark :agent="drag.agent" :size="12" />{{ drag.card.title }}</div>
        <div :class="['gtgt', { off: drag.off, on: !!drag.target }]">{{ ghostLine }}</div>
      </div>
    </Teleport>
  </main>
</template>

<style>
/* The Overview's broadcast: thin glass over the road (the prototype's "Gece dili", thin), frosted
   white over the day's road in the light theme. Not scoped: the panels are components of their
   own (OverviewTower, OverviewRadio…) and the road's words are made by lib/night/labels. */
.overview {
  --ov-codex: #c7ccd3;
  --ov-codex-text: #d7dae0;
  --ov-antigravity: #5b9dff;
  --ov-antigravity-text: #8fbcff;
  --ov-lap: #9db4d6;
  --ov-ink: #e6e8eb;
  --ov-strong: #f2f3f5;
  --ov-soft: #c7ccd3;
  --ov-muted: #8a919c;
  --ov-faint: #7f8794;
  --ov-dim: #6a717c;
  --ov-line: rgba(255, 255, 255, 0.075);
  --ov-line-soft: rgba(255, 255, 255, 0.05);
  --ov-fill: rgba(255, 255, 255, 0.04);
  --ov-fill-on: rgba(255, 255, 255, 0.07);
  --ov-glass: linear-gradient(180deg, rgba(17, 21, 29, 0.66), rgba(9, 12, 17, 0.6));
  --ov-glass-shadow: 0 14px 40px rgba(0, 0, 0, 0.42), inset 0 1px 0 rgba(255, 255, 255, 0.045);
  --ov-pill: rgba(20, 24, 31, 0.6);
  position: relative;
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  color: var(--ov-ink);
  -webkit-user-select: none;
  user-select: none;
}

:root[data-theme="light"] .overview {
  --ov-codex: #59606b;
  --ov-codex-text: #3d434c;
  --ov-antigravity: #1f6fe5;
  --ov-antigravity-text: #1757b8;
  --ov-lap: #4f6d96;
  --ov-ink: var(--text);
  --ov-strong: var(--text-strong);
  --ov-soft: var(--text-soft);
  --ov-muted: var(--text-muted);
  --ov-faint: var(--text-subtle);
  --ov-dim: var(--text-faint);
  --ov-line: rgba(15, 17, 20, 0.08);
  --ov-line-soft: rgba(15, 17, 20, 0.06);
  --ov-fill: rgba(15, 17, 20, 0.04);
  --ov-fill-on: rgba(15, 17, 20, 0.07);
  --ov-glass: linear-gradient(180deg, rgba(255, 255, 255, 0.8), rgba(250, 251, 252, 0.72));
  --ov-glass-shadow: 0 12px 34px rgba(15, 17, 20, 0.1), inset 0 1px 0 rgba(255, 255, 255, 0.7);
  --ov-pill: rgba(255, 255, 255, 0.7);
}

.overview .num {
  font-variant-numeric: tabular-nums;
}

.overview kbd {
  font-family: var(--font);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 16px;
  height: 16px;
  padding: 0 4px;
  border-radius: 4px;
  border: 1px solid var(--ov-line);
  background: var(--ov-fill);
  font-size: 10.5px;
  color: var(--ov-soft);
  margin: 0 1px;
  vertical-align: 1px;
  box-sizing: border-box;
}

.overview .hits {
  position: absolute;
  inset: 0;
  z-index: 0;
}

/* ---------- glass ---------- */

.overview .glass {
  position: absolute;
  z-index: 5;
  color: var(--ov-ink);
  box-sizing: border-box;
}

.overview .gh {
  height: 30px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 0 12px;
  font-size: 10.5px;
  font-weight: 600;
  letter-spacing: 0.12em;
  text-transform: uppercase;
  color: var(--ov-faint);
  border-bottom: 1px solid var(--ov-line-soft);
  white-space: nowrap;
}

.overview .gh > span:last-child:not(:first-child) {
  letter-spacing: 0.02em;
  text-transform: none;
  font-weight: 500;
  color: var(--ov-dim);
  overflow: hidden;
  text-overflow: ellipsis;
}

.overview .gh .num {
  font-size: 11px;
}

.overview .empty {
  padding: 12px 14px 14px;
  font-size: 12.5px;
  color: var(--ov-faint);
}

.overview .more {
  padding: 2px 14px 10px;
  font-size: 12px;
  color: var(--ov-faint);
}

.overview .mb {
  height: 24px;
  padding: 0 9px;
  border-radius: 6px;
  border: 1px solid rgba(255, 255, 255, 0.11);
  background: rgba(255, 255, 255, 0.045);
  color: #d7dae0;
  font: inherit;
  font-size: 12px;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  cursor: pointer;
  white-space: nowrap;
  flex-shrink: 0;
}

.overview .mb:hover {
  background: rgba(255, 255, 255, 0.1);
  color: #fff;
}

.overview .mb.cl {
  background: rgba(240, 136, 62, 0.12);
  border-color: rgba(240, 136, 62, 0.34);
  color: var(--claude-text);
}

.overview .mb.cl:hover {
  background: rgba(240, 136, 62, 0.22);
}

.overview .mb.rn {
  background: rgba(115, 201, 145, 0.09);
  border-color: rgba(115, 201, 145, 0.28);
  color: var(--run-text);
}

.overview .mb.rn:hover {
  background: rgba(115, 201, 145, 0.18);
}

:root[data-theme="light"] .overview .mb {
  border-color: var(--line-strong);
  background: rgba(255, 255, 255, 0.8);
  color: var(--text-soft);
}

:root[data-theme="light"] .overview .mb:hover {
  background: #fff;
  color: var(--text-strong);
}

:root[data-theme="light"] .overview .mb.cl {
  background: rgba(234, 88, 12, 0.08);
  border-color: rgba(234, 88, 12, 0.3);
  color: var(--claude-text);
}

:root[data-theme="light"] .overview .mb.rn {
  background: rgba(22, 163, 74, 0.07);
  border-color: rgba(22, 163, 74, 0.28);
  color: var(--run-text);
}

.overview .ib,
.overview .xb {
  border: 0;
  background: transparent;
  color: var(--ov-muted);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  flex-shrink: 0;
  padding: 0;
}

.overview .ib {
  width: 26px;
  height: 26px;
  border-radius: 7px;
}

.overview .xb {
  width: 20px;
  height: 20px;
  border-radius: 5px;
}

.overview .ib:hover,
.overview .xb:hover,
.overview .ib.on {
  background: var(--ov-fill-on);
  color: var(--ov-strong);
}

/* ---------- the bar ---------- */

.overview .gbar {
  position: absolute;
  left: 0;
  right: 0;
  top: 0;
  height: 56px;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 18px 0 24px;
  z-index: 6;
}

/* The day gives way first (to an ellipsis) when the window is narrow, then the counts step by step
   (`fitBar`: data-tight holds the steps taken): never the meeting's time and its button. */
.overview .gbar .tt {
  flex-shrink: 1000;
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin-right: 12px;
  min-width: 0;
  overflow: hidden;
  pointer-events: none;
}

.overview .gbar .t1 {
  font-size: 15px;
  font-weight: 600;
  color: var(--ov-strong);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.overview .gbar .t2 {
  font-size: 12px;
  color: var(--ov-muted);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.overview .gbar .sp {
  flex: 1;
  align-self: stretch;
}

.overview .pill {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  height: 26px;
  padding: 0 6px;
  font-size: 12px;
  color: var(--ov-muted);
  white-space: nowrap;
  box-sizing: border-box;
}

.overview .pill b {
  color: var(--ov-strong);
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  margin: 0 -3px;
}

.overview .pill.hot {
  color: var(--claude-text);
}

.overview .pill .crt {
  color: var(--crash-text);
}

/* Posta's count: drawn as the other counts are (a light, its words, the number), as text with
   no ground or border of the system's button; a button all the same, whose plate the kit lights
   only while it is pointed at (without WebGL, the CSS glass's quiet button's ground). */
.overview .pill.mailp {
  width: auto;
  margin: 0;
  padding: 0 6px;
  border: 0;
  background: none;
  font: inherit;
  font-size: 12px;
  color: var(--ov-muted);
  cursor: pointer;
}

/* A count given way: its mark and its number, its words on hover. */
.overview .pill .pi,
.overview .pill .cn {
  display: none;
}

.overview .gbar[data-tight~="1"] .mailp .pw,
.overview .gbar[data-tight~="1"] .mailp > i,
.overview .gbar[data-tight~="2"] .tt,
.overview .gbar[data-tight~="3"] .wk .pw,
.overview .gbar[data-tight~="3"] .sv .pw,
.overview .gbar[data-tight~="4"] .hzr .read,
.overview .gbar[data-tight~="5"] .wt .pw {
  display: none;
}

.overview .gbar[data-tight~="1"] .mailp .pi,
.overview .gbar[data-tight~="3"] .sv .cn,
.overview .gbar[data-tight~="3"] .wk > .spin,
.overview .gbar[data-tight~="3"] .sv > i,
.overview .gbar[data-tight~="5"] .wt > i {
  display: block;
}

.overview .gbar[data-tight~="1"] .mailp b,
.overview .gbar[data-tight~="3"] .wk b,
.overview .gbar[data-tight~="3"] .sv b,
.overview .gbar[data-tight~="5"] .wt b {
  margin: 0;
}

.overview .pill.mailp:hover,
.overview .pill.mailp:focus-visible {
  color: var(--ov-strong);
}

html:not(.h-gl) .overview .pill.mailp:hover {
  border-radius: 6px;
  background: var(--fill);
}

/* The meeting near or under way: after the counts, a hairline before it; its "Katıl" the kit's
   primary button. */
.overview .pill.meet {
  gap: 8px;
  margin-left: 6px;
  padding: 0 0 0 12px;
  border-left: 1px solid var(--ov-line, rgba(255, 255, 255, 0.12));
  color: var(--ov-soft);
  min-width: 0;
}

.overview .pill.meet > :not(.mn) {
  flex-shrink: 0;
}

.overview .pill.meet .mn {
  min-width: 0;
  color: var(--ov-strong);
  font-weight: 500;
  max-width: 220px;
  overflow: hidden;
  text-overflow: ellipsis;
}

.overview .pill.meet .mb.jb,
:root .overview.holo .pill.meet .mb.jb,
:root .overview.holo .pill.meet .mb.jb:hover {
  color: var(--ov-strong);
}

.overview .pill i {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  flex-shrink: 0;
}

.overview .pill i.or {
  background: var(--claude);
  box-shadow: 0 0 8px rgba(240, 136, 62, 0.8);
}

.overview .pill i.gy {
  background: #5c626c;
}

.overview .pill i.gd {
  background: var(--run);
  box-shadow: 0 0 6px rgba(115, 201, 145, 0.6);
}

.overview .spin {
  width: 9px;
  height: 9px;
  border-radius: 50%;
  border: 1.6px solid rgba(240, 136, 62, 0.25);
  border-top-color: var(--claude);
  animation: ov-spin 0.9s linear infinite;
  box-sizing: border-box;
}

.overview .spin.still {
  animation: none;
  border-color: var(--ov-line);
}

@keyframes ov-spin {
  to {
    transform: rotate(360deg);
  }
}

/* ---------- the lower thirds ---------- */

.overview .banners {
  position: absolute;
  left: 50%;
  top: 74px;
  transform: translateX(-50%);
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 6px;
  z-index: 7;
  pointer-events: none;
}

.overview .banners.away {
  visibility: hidden;
}

.overview .bnr {
  display: flex;
  align-items: center;
  height: 30px;
  border-radius: 6px;
  overflow: hidden;
  /* Nearly solid and not blurred: WebKit draws a blurred backdrop at once, whatever the box's own
     fade, so a glass banner would pop in and out. */
  max-height: 30px;
  background: rgba(10, 13, 18, 0.93);
  border: 1px solid rgba(255, 255, 255, 0.08);
  box-shadow: 0 10px 30px rgba(0, 0, 0, 0.45);
  font-size: 12.5px;
  white-space: nowrap;
}

.overview .bnr .bm {
  width: 30px;
  height: 30px;
  display: flex;
  align-items: center;
  justify-content: center;
  background: rgba(255, 255, 255, 0.05);
  color: #aab0ba;
}

.overview .bnr .bp {
  padding: 0 10px 0 11px;
  font-weight: 600;
  color: var(--ov-strong);
  border-right: 1px solid rgba(255, 255, 255, 0.08);
  height: 100%;
  display: flex;
  align-items: center;
  font-family: var(--font-mono);
  font-size: 12px;
}

.overview .bnr .bt {
  padding: 0 13px 0 11px;
  color: var(--ov-soft);
}

.overview .bnr.hot {
  border-color: rgba(240, 136, 62, 0.5);
}

.overview .bnr.hot .bm {
  background: rgba(240, 136, 62, 0.16);
}

.overview .bnr.cr {
  border-color: rgba(241, 76, 76, 0.5);
}

.overview .bnr.cr .bm {
  background: rgba(241, 76, 76, 0.16);
  color: var(--crash-text);
}

.overview .bnr.run .bm {
  color: var(--run);
}

.overview .bnr.lap .bm {
  color: var(--ov-lap);
}

:root[data-theme="light"] .overview .bnr {
  background: rgba(255, 255, 255, 0.92);
  border-color: var(--line);
  box-shadow: 0 10px 28px rgba(15, 17, 20, 0.12);
}

:root[data-theme="light"] .overview .bnr .bm {
  background: rgba(15, 17, 20, 0.04);
  color: var(--text-subtle);
}

:root[data-theme="light"] .overview .bnr .bp {
  border-right-color: var(--line);
}

/* In: it drops a little into place and grows to its size, then its words follow. Out: it lifts and
   fades while its room closes, so the ones under it slide up rather than jump. Only opacity,
   transform and size move. */
.bn-enter-active {
  transition:
    transform 0.5s cubic-bezier(0.2, 0.9, 0.2, 1),
    opacity 0.35s ease-out;
}

.bn-enter-active .bp,
.bn-enter-active .bt {
  transition:
    opacity 0.35s ease-out 0.12s,
    transform 0.45s cubic-bezier(0.2, 0.9, 0.2, 1) 0.12s;
}

.bn-enter-from {
  opacity: 0;
  transform: translateY(-10px) scale(0.96);
}

.bn-enter-from .bp,
.bn-enter-from .bt {
  opacity: 0;
  transform: translateX(-6px);
}

.bn-leave-active {
  transition:
    opacity 0.32s ease-in,
    transform 0.4s cubic-bezier(0.4, 0, 0.6, 1),
    max-height 0.34s cubic-bezier(0.4, 0, 0.2, 1) 0.14s,
    margin-top 0.34s cubic-bezier(0.4, 0, 0.2, 1) 0.14s,
    border-width 0.34s 0.14s;
}

.bn-leave-to {
  opacity: 0;
  transform: translateY(-8px) scale(0.97);
  max-height: 0;
  /* The column's gap closes with it. */
  margin-top: -6px;
  border-width: 0;
}

.bn-move {
  transition: transform 0.4s;
}

/* ---------- the tower ---------- */

/* The two columns: what is in them stands on the road, the room between lets the road through. */
/* Part of the lower layer like the road: the room is the page's with the panel folded, whatever
   the panel's height; an open panel lies over these (its z-index), never squeezes them. */
.overview .lcol,
.overview .rcol {
  position: absolute;
  top: 76px;
  bottom: 14px;
  display: flex;
  flex-direction: column;
  gap: 10px;
  z-index: 5;
  pointer-events: none;
}

.overview .lcol {
  left: 14px;
  align-items: flex-start;
}

.overview .rcol {
  right: 14px;
  width: 270px;
}

.overview .lcol > .glass,
.overview .rcol > .glass {
  position: relative;
  pointer-events: auto;
  flex: 0 0 auto;
}

/* It shrinks over an open terminal panel, never below its first row. */
.overview .tower {
  width: 236px;
  flex: 0 1 auto !important;
  min-height: 70px;
  display: flex;
  flex-direction: column;
}

/* The canvas's Kule: the rows stand 9 px in from the sheet's left and 5 px from its right, each
   36 px tall on its 39 px place, so a row's box (and the kit's lock round the row looked at) sits
   inside the sheet with a clear gap between two rows; its state is the kit's tick (data-tick 30). */
.overview .tower .rows {
  position: relative;
  display: flex;
  flex-direction: column;
  gap: 3px;
  padding: 5.5px 5px 6.5px 9px;
  overflow-y: auto;
  scrollbar-width: none;
}

.overview .tower .rows::-webkit-scrollbar {
  display: none;
}

/* A row: its place, the agent's bar (the kit's tick, data-tick 30, in the gap after the place), the
   server's dot (ServerDot) and the name. */
.overview .trow {
  position: relative;
  flex-shrink: 0;
  display: grid;
  grid-template-columns: 30px 7px minmax(0, 1fr);
  align-items: center;
  gap: 0 6px;
  height: 36px;
  padding: 0 3px 0 0;
  border-radius: 6px;
  cursor: pointer;
  outline: none;
}

.overview .trow:hover,
.overview .trow.hot {
  background: var(--ov-fill);
}

.overview .trow.on {
  background: var(--ov-fill-on);
  box-shadow: inset 0 0 0 1px var(--ov-line);
}

.overview .trow:focus-visible {
  box-shadow: inset 0 0 0 2px var(--focus-ring, rgba(110, 168, 224, 0.6));
}

.overview .trow .pos {
  font-size: 12px;
  color: var(--ov-dim);
  text-align: right;
}

/* The projects folder's row: an empty place where a project's server dot stands. */
.overview .trow .srv.slot {
  width: 7px;
  height: 7px;
}

.overview .trow .nm {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}

.overview .trow .nm b {
  min-width: 0;
  font-size: 12.5px;
  font-weight: 500;
  color: var(--ov-ink);
  font-family: var(--font-mono);
  letter-spacing: -0.01em;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.overview .trow .nm small {
  display: flex;
  align-items: center;
  gap: 5px;
  font-size: 11.5px;
  color: var(--ov-muted);
  white-space: nowrap;
  overflow: hidden;
  min-width: 0;
}

/* The session's name gives way to an ellipsis; its agent's mark stays. */
.overview .trow .nm small .tx {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.overview .trow .nm small .mk {
  flex-shrink: 0;
}

/* A row that climbed says so for a moment, over its right end: it takes no room from the name. */
.overview .trow .mv {
  position: absolute;
  right: 10px;
  top: 50%;
  transform: translateY(-50%);
  color: var(--run);
  font-size: 9px;
}

.overview .trow.w .nm small {
  color: var(--claude-text);
}

.overview .trow.w.codex .nm small {
  color: var(--ov-codex-text);
}
.overview .trow.w.antigravity .nm small {
  color: var(--ov-antigravity-text);
}

.overview .trow.w .pos {
  color: var(--ov-strong);
}

.overview .trow.off {
  opacity: 0.55;
}

.tw-move {
  transition: transform 0.6s cubic-bezier(0.2, 0.8, 0.2, 1);
}

/* ---------- the right column ---------- */

.overview .frow {
  display: flex;
  align-items: center;
  gap: 11px;
  padding: 9px 12px;
}

.overview .frow + .frow {
  border-top: 1px solid var(--ov-line-soft);
}

.overview .ring {
  flex-shrink: 0;
}

.overview .ring .rtk {
  fill: none;
  stroke: rgba(255, 255, 255, 0.07);
  stroke-width: 3.5;
}

.overview .ring .rfl {
  fill: none;
  stroke: var(--claude);
  stroke-width: 3.5;
  stroke-linecap: round;
  transition: stroke-dasharray 0.4s;
  filter: drop-shadow(0 0 4px rgba(240, 136, 62, 0.6));
}

.overview .frow.codex .rfl {
  stroke: var(--ov-codex);
  filter: drop-shadow(0 0 4px rgba(199, 204, 211, 0.45));
}
.overview .frow.antigravity .rfl {
  stroke: var(--ov-antigravity);
  filter: drop-shadow(0 0 4px color-mix(in srgb, var(--ov-antigravity) 45%, transparent));
}

.overview .frow.short .rfl {
  stroke: var(--crash);
  filter: drop-shadow(0 0 5px rgba(241, 76, 76, 0.7));
}

:root[data-theme="light"] .overview .ring .rtk {
  stroke: rgba(15, 17, 20, 0.08);
}

:root[data-theme="light"] .overview .ring .rfl {
  filter: none;
}

.overview .fv {
  min-width: 0;
  flex: 1;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.overview .fl1 {
  display: flex;
  align-items: baseline;
  gap: 6px;
  white-space: nowrap;
}

.overview .fl1 .mk {
  align-self: center;
  flex-shrink: 0;
}

.overview .fl1 b {
  font-size: 19px;
  font-weight: 500;
  color: var(--ov-strong);
  letter-spacing: -0.02em;
}

.overview .fl1 span {
  font-size: 12px;
  color: var(--ov-muted);
}

.overview .fl1 .fn {
  margin-left: auto;
  font-size: 11px;
  color: var(--ov-dim);
}

.overview .fl2,
.overview .fl3 {
  font-size: 11.5px;
  color: var(--ov-muted);
}

.overview .fl3 {
  color: var(--ov-faint);
}

.overview .fl3.bad {
  color: var(--crash-text);
}

.overview .ahead {
  padding-bottom: 4px;
}

.overview .arow {
  width: 100%;
  display: grid;
  grid-template-columns: 40px 16px minmax(0, 1fr);
  align-items: center;
  gap: 8px;
  padding: 6px 12px;
  cursor: pointer;
  border: 0;
  background: transparent;
  font: inherit;
  color: inherit;
  text-align: left;
}

.overview .arow:hover,
.overview .arow.on,
.overview .arow:focus-visible {
  background: var(--ov-fill);
  outline: none;
}

.overview .arow .at {
  display: flex;
  flex-direction: column;
  font-size: 12px;
  line-height: 1.2;
  color: var(--ov-soft);
  white-space: nowrap;
}

/* Another day's moment: its day small under the clock, so the column keeps its width. */
.overview .arow .at small {
  font-size: 10px;
  color: var(--ov-faint);
}

.overview .arow .ak {
  display: flex;
  justify-content: center;
  color: var(--ov-lap);
}

.overview .arow .ax {
  display: flex;
  flex-direction: column;
  min-width: 0;
}

.overview .arow .ax b {
  font-size: 12.5px;
  font-weight: 500;
  color: var(--ov-ink);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.overview .arow .ax small {
  font-size: 11.5px;
  color: var(--ov-faint);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.overview .arow.dry .ak {
  color: var(--crash);
}

.overview .arow.dry .ax b,
.overview .arow.dry .at {
  color: var(--crash-text);
}

/* A meeting's row (OverviewAhead): its "Katıl", a button of the kit's, beside the row's own button,
   over the room the row keeps for it (`.jsz`, as wide in every language); the row lit while either
   is pointed at. One near or under way is the kit's primary. */
.overview .arw {
  position: relative;
  flex-shrink: 0;
}

.overview .arw.meet .arow {
  grid-template-columns: 40px 16px minmax(0, 1fr) auto;
}

.overview .arow .jsz {
  visibility: hidden;
}

.overview .arw.meet:hover .arow {
  background: var(--ov-fill);
}

:root.h-gl .overview.holo .arw.meet:hover .arow {
  background: none;
}

.overview .arw.meet .ak {
  color: #aebbe8;
}

.overview .arw .jbtn {
  position: absolute;
  top: 0;
  bottom: 0;
  right: 12px;
  margin: auto 0;
}

.overview .mb.jbtn.near,
:root .overview.holo .mb.jbtn.near,
:root .overview.holo .mb.jbtn.near:hover {
  color: var(--ov-strong);
}

:root[data-theme="light"] .overview .arw.meet .ak {
  color: #3f4f86;
}

/* The lower sheet (the lane looked at, or what is ahead): as much as the column has room for. Its
   face turns over between them inside it (lib/night/cockpit). */
.overview .alt {
  flex: 0 1 auto !important;
  min-height: 72px;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

.overview .alt > .proj,
.overview .alt > .ahead {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

.overview .pscroll {
  overflow-y: auto;
  padding-bottom: 10px;
  scrollbar-width: none;
}

.overview .pscroll::-webkit-scrollbar {
  display: none;
}

.overview .pn {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 8px 8px 0 14px;
}

.overview .pname {
  flex: 1;
  min-width: 0;
  font-family: var(--font-mono);
  font-size: 16px;
  font-weight: 500;
  color: var(--ov-strong);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.overview .picons {
  display: flex;
  gap: 2px;
}

.overview .pgit {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 3px 14px 2px;
  font-size: 11.5px;
  color: var(--ov-muted);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.overview .psec {
  padding: 8px 0 0;
}

.overview .psec .pl {
  padding: 4px 14px 3px;
  font-size: 10.5px;
  font-weight: 600;
  letter-spacing: 0.1em;
  text-transform: uppercase;
  color: var(--ov-dim);
}

.overview .prow {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 4px 12px 4px 14px;
  min-height: 28px;
  font-size: 12.5px;
  color: var(--ov-muted);
}

.overview .prow .pt {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  color: var(--ov-soft);
}

.overview .prow .pt b {
  font-weight: 500;
  color: var(--ov-ink);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  font-size: 12.5px;
}

.overview .prow .pt small {
  font-size: 11.5px;
  color: var(--ov-faint);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  min-width: 0;
}

.overview .prow .pt small.bad {
  color: var(--crash-text);
}

/* A lap's run whose agent waits on the user, in that agent's colour. */
.overview .prow .pt small.waits {
  color: var(--claude-text);
}

.overview .prow .pt small.waits.codex {
  color: var(--ov-ink);
}

.overview .prow .pt small.waits.antigravity {
  color: var(--ov-antigravity-text);
}

.overview .prow .pm {
  font-size: 11.5px;
  color: var(--ov-muted);
}

.overview .prow.agent.permission .pt b,
.overview .prow.agent.asking .pt b {
  color: var(--claude-text);
}

.overview .prow.agent.codex.permission .pt b,
.overview .prow.agent.codex.asking .pt b {
  color: var(--ov-codex-text);
}
.overview .prow.agent.antigravity.permission .pt b,
.overview .prow.agent.antigravity.asking .pt b {
  color: var(--ov-antigravity-text);
}

.overview .prow .dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  flex-shrink: 0;
  background: #5c626c;
}

.overview .prow .dot.running {
  background: var(--run);
  box-shadow: 0 0 6px rgba(115, 201, 145, 0.6);
}

.overview .prow .dot.crashed {
  background: var(--crash);
  box-shadow: 0 0 6px rgba(241, 76, 76, 0.6);
}

.overview .prow .dot.busy {
  background: var(--warn);
}

.overview .paddr {
  padding: 0 12px 0 14px;
}

/* A card on the lane's board: one row inside the kit's strip, as the canvas measures it (its bar
   on the left, the button well inside its right edge); in every mode, the glass's too. */
.overview .psec .prow.card {
  height: 41px;
  padding: 4px 26px 4px 18px;
}

/* A card's second way (at the refill, or no longer waiting for it) is a mark, so its title keeps
   the row: its words are its name and tooltip. */
.overview .mb.only {
  width: 24px;
  padding: 0;
  justify-content: center;
}

/* ---------- the cockpit (lib/night/cockpit) ---------- */

/* The panels as sheets of light: the road's own context draws them under these words (their rims,
   fills, grids, bars, plates, dials and strips), so the glass, its borders and the rows' and
   buttons' fills give way. Without the sheets (no WebGL 2, a lost context) none of this holds and
   the glass is back. Until their entrance the words wait unseen. */
.overview.holo .lcol > .glass,
.overview.holo .rcol > .glass {
}

.overview.holo-wait .lcol > .glass,
.overview.holo-wait .rcol > .glass {
  opacity: 0;
}

.overview.holo .gh {
  padding: 0 14px;
  letter-spacing: 0.14em;
  color: var(--ov-muted);
}

/* The heads' lines are the kit's rules (.ghr) where it draws; the CSS glass keeps the border. */
:root.h-gl .overview.holo .gh {
  border-bottom-color: transparent;
}

.overview .ghr {
  position: absolute;
  left: 8px;
  right: 8px;
  top: 30px;
  height: 1px;
  pointer-events: none;
}

.overview .vr {
  position: absolute;
  left: 50%;
  top: 48px;
  width: 1px;
  height: 140px;
  pointer-events: none;
}

.overview .pl {
  display: flex;
  align-items: center;
  gap: 8px;
}

.overview .pl > i {
  flex: 1;
  height: 1px;
}

.overview.holo .gh > span:last-child:not(:first-child) {
  font-size: 11px;
  color: var(--ov-faint);
}

/* The tower: its places stay put while a row climbs past them; the bar, the brackets and the
   lights are the sheet's. */
.overview .tower .slots {
  position: absolute;
  left: 8px;
  top: 4px;
  width: 22px;
  pointer-events: none;
}

.overview .tower .slots span {
  display: block;
  height: 39px;
  line-height: 39px;
  text-align: right;
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--ov-dim);
  transition: color 0.4s;
}

.overview .tower .slots span.off {
  color: #4c525c;
}

.overview .tower .slots span.w,
.overview .tower .slots span.on {
  color: var(--ov-strong);
}

:root.h-gl .overview.holo .trow,
:root.h-gl .overview.holo .trow:hover,
:root.h-gl .overview.holo .trow.hot,
:root.h-gl .overview.holo .trow.on {
  background: none;
  box-shadow: none;
}

.overview.holo .trow:focus-visible {
  box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.8);
}

.overview.holo .trow .pos {
  opacity: 0;
}

.overview.holo .trow .nm {
  align-self: stretch;
  justify-content: center;
  margin: 1.5px 0;
  padding-right: 10px;
  transition: opacity 0.35s;
}

.overview.holo .trow.climb {
  z-index: 3;
}

.overview.holo .trow.climb .nm {
  background: linear-gradient(90deg, rgba(7, 10, 15, 0.94) 72%, rgba(7, 10, 15, 0));
  box-shadow: -6px 0 0 rgba(7, 10, 15, 0.94);
}

.overview.holo .trow.sink .nm {
  opacity: 0.3;
}

.overview.holo .trow.on .nm b,
.overview.holo .trow:hover .nm b {
  color: #fff;
}

.overview.holo .trow.cr .nm small {
  color: var(--crash-text);
}

.overview.holo .trow.off {
  opacity: 1;
}

.overview.holo .trow.off .nm b {
  color: #8d949f;
}

.overview.holo .trow.off .nm small {
  color: #666d78;
}

.overview.holo .trow.off.on .nm b,
.overview.holo .trow.off:hover .nm b {
  color: var(--ov-ink);
}

.overview.holo .trow.off.on .nm small,
.overview.holo .trow.off:hover .nm small {
  color: var(--ov-muted);
}

.overview.holo .trow .mv {
  right: 13px;
  color: rgba(255, 255, 255, 0.9);
}

/* Three agents and more: a row each (Y2), its share and its bar on one line, the bar to the card's
   edge, how long until it refills and its moment under them; the bars start at one place in every
   row. */
.overview .fuel .rows {
  display: flex;
  flex-direction: column;
  padding: 4px 14px 10px;
}

.overview .fuel .row {
  display: grid;
  grid-template-columns: 16px 52px minmax(0, 1fr) auto;
  grid-template-areas:
    "mk share lv lv"
    ". sub sub at";
  grid-template-rows: auto 16px;
  align-items: center;
  column-gap: 12px;
  row-gap: 1px;
  padding: 9px 0;
}

.overview .fuel .row .mk {
  grid-area: mk;
}

.overview .fuel .row .share {
  grid-area: share;
  font-size: 19px;
  line-height: 22px;
  font-weight: 500;
  letter-spacing: -0.02em;
  color: var(--ov-strong);
  white-space: nowrap;
}

.overview .fuel .row .lv {
  grid-area: lv;
  height: 5px;
}

.overview .fuel .row .at {
  grid-area: at;
  align-self: baseline;
  font-size: 12px;
  line-height: 15px;
  color: var(--ov-muted);
  text-align: right;
  white-space: nowrap;
}

.overview .fuel .row .sub {
  grid-area: sub;
  align-self: baseline;
  min-width: 0;
  font-size: 11.5px;
  line-height: 15px;
  color: var(--ov-faint);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.overview .fuel .row .sub::first-letter {
  text-transform: uppercase;
}

.overview .fuel .row .sub.bad {
  color: var(--crash-text);
}

/* The sessions the limit cut, and what goes on with them (FuelCut). */
.overview .fuel .cutrow {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 7px;
  margin-top: 9px;
  font-size: 11.5px;
  line-height: 15px;
}

.overview .fuel .cutrow .cw {
  min-width: 0;
  max-width: 100%;
  color: var(--claude-text);
  overflow: hidden;
  text-overflow: ellipsis;
}
.overview .fuel .cutrow.codex .cw {
  color: var(--ov-ink);
}
.overview .fuel .cutrow.antigravity .cw {
  color: var(--ov-antigravity-text);
}

.overview .fuel .cutrow .cw.bad {
  color: var(--crash-text);
}

.overview .fuel .cutrow .mb {
  height: 26px;
}

.overview .fuel .cutrow .due {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  width: auto;
  max-width: 100%;
  height: 24px;
  padding: 0 6px;
  border: 0;
  background: transparent;
  color: var(--ov-muted);
  font: inherit;
  font-size: 11.5px;
  white-space: nowrap;
  cursor: pointer;
}

.overview .fuel .cutrow .due span {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.overview .fuel .cutrow.across {
  flex-direction: row;
  flex-wrap: wrap;
  gap: 4px 8px;
  margin-top: 0;
}

.overview .fuel .cutrow.across .cw {
  flex: 1 1 0;
  text-align: left;
  white-space: nowrap;
  color: var(--ov-muted);
}

.overview .fuel .cutrow.across .due {
  margin-left: auto;
}

.overview .fuel .row .cutline {
  grid-area: 3 / 1 / 4 / -1;
  margin-top: 6px;
}

.overview .fuel .cuts {
  display: flex;
  flex-direction: column;
  gap: 7px;
  margin: 0 14px;
  padding: 11px 0 13px;
  border-top: 1px solid var(--ov-line);
}

/* The fuel as dials: the gauge and its ghost needle are drawn round the share. */
.overview .fuel .dials {
  display: grid;
  grid-auto-flow: column;
  grid-auto-columns: minmax(0, 1fr);
}

.overview .fuel .dial {
  position: relative;
  min-height: 182px;
  padding: 108px 6px 12px;
  box-sizing: border-box;
  text-align: center;
}

.overview .dial .core {
  position: absolute;
  left: 0;
  right: 0;
  top: 30px;
  display: flex;
  flex-direction: column;
  align-items: center;
}

.overview .dial .core b {
  display: flex;
  margin-top: 3px;
  font-size: 19px;
  line-height: 22px;
  font-weight: 500;
  letter-spacing: -0.02em;
  color: var(--ov-strong);
}

.overview .dial .core small {
  font-size: 11px;
  line-height: 13px;
  color: var(--ov-muted);
}

.overview .dial .wk {
  position: absolute;
  left: 0;
  right: 0;
  top: 90px;
  font-size: 11px;
  line-height: 13px;
  color: var(--ov-faint);
}

.overview .dial .ln {
  font-size: 11.5px;
  line-height: 15px;
  color: var(--ov-muted);
  text-wrap: balance;
}

.overview .dial .ln div + div,
.overview .dial .ln .l3 {
  color: var(--ov-faint);
}

.overview .dial .ln .l3 {
  margin-top: 2px;
}

.overview .dial .ln .l3.bad {
  color: var(--crash-text);
}

/* The share's digits on their wheels: they roll in, and a blank one folds away. */
.overview .dial .dg {
  display: inline-block;
  height: 22px;
  width: 0.62em;
  overflow: hidden;
  transition:
    width 0.5s cubic-bezier(0.2, 0.8, 0.2, 1),
    opacity 0.4s;
}

.overview .dial .dg.none {
  width: 0;
  opacity: 0;
}

.overview .dial .dg i {
  display: block;
  font-style: normal;
  transition: transform 0.9s cubic-bezier(0.2, 0.85, 0.2, 1);
}

.overview .dial .dg u {
  display: block;
  height: 22px;
  text-decoration: none;
  text-align: center;
}

/* The lower sheet: its plates, strips and lights are drawn; the list fades at its ends, and the
   rows leave room for the scale on the sheet's outer edge. */
.overview.holo .pscroll {
  padding-bottom: 14px;
  -webkit-mask-image: linear-gradient(180deg, transparent 0, #000 10px, #000 calc(100% - 18px), transparent 100%);
  mask-image: linear-gradient(180deg, transparent 0, #000 10px, #000 calc(100% - 18px), transparent 100%);
}

.overview.holo .arow {
  padding: 6px 14px;
}

:root.h-gl .overview.holo .arow:hover,
:root.h-gl .overview.holo .arow.on,
:root.h-gl .overview.holo .arow:focus-visible {
  background: none;
}

.overview.holo .arow:hover .ax b {
  color: #fff;
}

.overview.holo .arow:focus-visible {
  outline: 1px solid rgba(255, 255, 255, 0.8);
  outline-offset: -2px;
}

/* Room for the scale on the sheet's edge, and no more: a long button's words still leave the
   card's title some. */
.overview.holo .prow {
  padding-right: 14px;
}

:root.h-gl .overview.holo .prow .dot {
  width: 12px;
  height: 12px;
  background: none;
  box-shadow: none;
}

.overview.holo .prow.gone > * {
  opacity: 0;
  transition: opacity 0.12s;
}

:root.h-gl .overview.holo .mb,
:root.h-gl .overview.holo .mb:hover {
  border-color: transparent;
  background: none;
  touch-action: none;
}

:root .overview.holo .mb {
  color: #d7dae0;
}

:root .overview.holo .mb:hover {
  color: #fff;
}

:root .overview.holo .mb.cl {
  color: var(--claude-text);
}

:root .overview.holo .mb.cl[data-tone="codex"] {
  color: var(--ov-codex-text);
}
:root .overview.holo .mb.cl[data-tone="antigravity"] {
  color: var(--ov-antigravity-text);
}

:root .overview.holo .mb.rn {
  color: var(--run-text);
}

:root .overview.holo .mb.hot {
  color: #fff;
  text-shadow:
    0 0 4px rgba(0, 0, 0, 0.85),
    0 0 2px rgba(0, 0, 0, 0.9);
}

:root.h-gl .overview.holo .ib:hover,
:root.h-gl .overview.holo .xb:hover,
:root.h-gl .overview.holo .ib.on {
  background: none;
  color: #fff;
}

:root .overview.holo .paddr .address:hover,
:root .overview.holo .paddr .tool:hover,
:root .overview.holo .paddr .toggle:hover {
  background: none;
}

/* The dusk's sheets are frosted and pale: their words take the light theme's ink. */
:root[data-theme="light"] .overview.holo .tower .slots span.off {
  color: #b9bec6;
}

:root[data-theme="light"] .overview.holo .trow.climb .nm {
  background: linear-gradient(90deg, rgba(246, 247, 249, 0.96) 72%, rgba(246, 247, 249, 0));
  box-shadow: -6px 0 0 rgba(246, 247, 249, 0.96);
}

:root[data-theme="light"] .overview.holo .trow.on .nm b,
:root[data-theme="light"] .overview.holo .trow:hover .nm b,
:root[data-theme="light"] .overview.holo .arow:hover .ax b {
  color: var(--text-strong);
}

:root[data-theme="light"] .overview.holo .trow.off .nm b {
  color: var(--text-subtle);
}

:root[data-theme="light"] .overview.holo .trow.off .nm small {
  color: var(--text-faint);
}

:root[data-theme="light"] .overview.holo .trow .mv {
  color: var(--text-strong);
}

:root[data-theme="light"] .overview.holo .trow:focus-visible {
  box-shadow: inset 0 0 0 1px rgba(15, 17, 20, 0.55);
}

:root[data-theme="light"] .overview.holo .arow:focus-visible {
  outline-color: rgba(15, 17, 20, 0.55);
}

:root[data-theme="light"] .overview.holo .mb {
  color: var(--text-soft);
}

:root[data-theme="light"] .overview.holo .mb:hover,
:root[data-theme="light"] .overview.holo .ib:hover,
:root[data-theme="light"] .overview.holo .xb:hover,
:root[data-theme="light"] .overview.holo .ib.on {
  color: var(--text-strong);
}

:root[data-theme="light"] .overview.holo .mb.cl {
  color: var(--claude-text);
}

:root[data-theme="light"] .overview.holo .mb.rn {
  color: var(--run-text);
}

:root[data-theme="light"] .overview.holo .mb.hot {
  color: #fff;
  text-shadow: 0 0 3px rgba(0, 0, 0, 0.45);
}

@media (prefers-reduced-motion: reduce) {
  .overview .dial .dg,
  .overview .dial .dg i,
  .overview .tower .slots span,
  .overview.holo .trow .nm {
    transition-duration: 0.15s;
  }

  .overview .dial .dg i {
    transition: none;
  }
}

/* ---------- the HUD kit's look (lib/hud) ---------- */

/* The page's head as the canvas has it: the name and the day on one line, the road's counts in
   words alone (a wait's in its colour). */
.overview.holo .gbar .tt {
  flex-direction: row;
  align-items: baseline;
  gap: 12px;
}

.overview.holo .gbar .t1 {
  flex-shrink: 0;
}

.overview.holo .pill > i,
.overview.holo .pill > .spin {
  display: none;
}

.overview.holo .pill {
  gap: 6px;
  padding: 0 8px;
}

.overview.holo .pill.hot {
  color: var(--claude-text);
}

/* Its count in its own colour, the dusk's too. */
.overview.holo .pill.hot b {
  color: inherit;
}

/* The dial's gauge: the kit's, a square round the share. */
.overview .dial .dz {
  position: absolute;
  left: 50%;
  top: -2px;
  width: 120px;
  height: 120px;
  margin-left: -60px;
  pointer-events: none;
}

/* ---------- the radio ---------- */

.overview .radio {
  width: 356px;
  margin-top: auto;
}

.overview .calls {
  position: relative;
  padding: 4px 0;
}

.overview .call {
  position: relative;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 12px 8px 14px;
  cursor: pointer;
}

.overview .call::before {
  content: "";
  position: absolute;
  left: 0;
  top: 9px;
  bottom: 9px;
  width: 2px;
  border-radius: 2px;
  background: var(--claude);
  box-shadow: 0 0 8px rgba(240, 136, 62, 0.9);
}

.overview .call.codex::before {
  background: var(--ov-codex);
  box-shadow: 0 0 8px rgba(199, 204, 211, 0.7);
}
.overview .call.antigravity::before {
  background: var(--ov-antigravity);
  box-shadow: 0 0 8px color-mix(in srgb, var(--ov-antigravity) 70%, transparent);
}

.overview .call.crash::before {
  background: var(--crash);
  box-shadow: 0 0 8px rgba(241, 76, 76, 0.8);
}

.overview .call.review::before {
  background: var(--ov-ink);
  box-shadow: none;
}

.overview .call.held::before {
  background: var(--warn);
  box-shadow: none;
}

.overview .call:hover {
  background: var(--ov-fill);
}

.overview .call .cic {
  width: 26px;
  height: 26px;
  border-radius: 7px;
  background: var(--ov-fill);
  display: flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  color: var(--ov-soft);
}

.overview .call.crash .cic {
  color: var(--crash-text);
}

.overview .call .cx {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.overview .call .c1 {
  display: flex;
  align-items: baseline;
  gap: 7px;
  white-space: nowrap;
  min-width: 0;
  overflow: hidden;
}

.overview .call .c1 b {
  font-family: var(--font-mono);
  font-size: 12.5px;
  font-weight: 500;
  color: var(--ov-strong);
  overflow: hidden;
  text-overflow: ellipsis;
}

.overview .call .cw {
  font-size: 12px;
  color: var(--claude-text);
}

.overview .call.codex .cw {
  color: var(--ov-codex-text);
}
.overview .call.antigravity .cw {
  color: var(--ov-antigravity-text);
}

.overview .call.crash .cw {
  color: var(--crash-text);
}

.overview .call.review .cw,
.overview .call.held .cw {
  color: var(--ov-soft);
}

.overview .call .c2 {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  font-size: 11.5px;
  color: var(--ov-muted);
}

.overview .call .c2 code {
  font-family: var(--font-mono);
  font-size: 11px;
  padding: 0 5px;
  height: 17px;
  display: inline-flex;
  align-items: center;
  border-radius: 4px;
  background: var(--ov-fill-on);
  color: var(--ov-ink);
}

.overview .call .ctt {
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.overview .call .cr2 {
  display: flex;
  flex-direction: column;
  align-items: flex-end;
  gap: 4px;
}

.overview .call .cago {
  font-size: 11px;
  color: var(--ov-faint);
  white-space: nowrap;
}

.overview .call .pair {
  display: flex;
  gap: 4px;
}

.rd-enter-active {
  transition:
    opacity 0.45s,
    transform 0.5s cubic-bezier(0.2, 0.9, 0.2, 1);
}

.rd-leave-active {
  transition:
    opacity 0.3s,
    transform 0.3s;
  position: absolute;
  left: 0;
  right: 0;
}

.rd-enter-from {
  opacity: 0;
  transform: translateX(-14px);
}

.rd-leave-to {
  opacity: 0;
  transform: translateX(14px);
}

.rd-move {
  transition: transform 0.4s;
}

/* ---------- the tray ---------- */

.overview .tray {
  margin-top: auto;
}

.overview .tray .cards {
  max-height: 150px;
  overflow-y: auto;
  scrollbar-width: none;
}

.overview .tray .cards::-webkit-scrollbar {
  display: none;
}

/* The tray's own cards, held to the tray: the lane panel's board rows are `.prow.card` too, and
   took this plate as a second frame inside the kit's strip. */
.overview .tray .card {
  display: flex;
  align-items: center;
  gap: 8px;
  margin: 5px 8px 0;
  padding: 6px 10px;
  border-radius: 7px;
  background: var(--ov-fill);
  border: 1px solid var(--ov-line-soft);
  cursor: grab;
  font-size: 12.5px;
  touch-action: none;
}

.overview .tray .card:hover {
  background: var(--ov-fill-on);
  border-color: var(--ov-line);
}

.overview .tray .card.held {
  opacity: 0.35;
}

.overview .tray .card .ctl {
  flex: 1;
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  color: var(--ov-ink);
}

.overview .tray .card .cpj {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--ov-faint);
  white-space: nowrap;
}

.overview .tray .hint {
  padding: 8px 12px 10px;
  font-size: 11.5px;
  line-height: 1.45;
  color: var(--ov-dim);
}

.overview.dragging,
.overview.dragging * {
  cursor: grabbing !important;
}

/* ---------- back to now, the lane looked at ---------- */

.overview .backbtn {
  position: absolute;
  left: 50%;
  bottom: 20px;
  transform: translateX(-50%);
  z-index: 6;
  height: 30px;
  padding: 0 14px;
  border-radius: 15px;
  border: 1px solid rgba(255, 255, 255, 0.14);
  background: rgba(14, 17, 23, 0.8);
  color: var(--ov-ink);
  font: inherit;
  font-size: 12.5px;
  cursor: pointer;
  -webkit-backdrop-filter: blur(10px);
  backdrop-filter: blur(10px);
  white-space: nowrap;
}

.overview .backbtn:hover {
  background: rgba(30, 34, 42, 0.9);
}

:root[data-theme="light"] .overview .backbtn {
  border-color: var(--line-strong);
  background: rgba(255, 255, 255, 0.88);
}

/* A lane looked at's keys, on one line in the page's lower left corner (where the radio stood), and
   only there: the terminal panel opens over it. The road's words and a lane's stack keep out of it
   (`obstacles`). */
.overview .fhint {
  position: absolute;
  left: 18px;
  bottom: 18px;
  z-index: 4;
  font-size: 12px;
  color: var(--ov-muted);
  white-space: nowrap;
  pointer-events: none;
}

/* Clear of the tower's column (14 px in, 236 px wide). */
.overview .fhint.beside {
  left: 264px;
}

.fd-enter-active,
.fd-leave-active {
  transition: opacity 0.3s;
}

.fd-enter-from,
.fd-leave-to {
  opacity: 0;
}

/* With no lane on the road, why, where the road would be. */
.overview .none {
  position: absolute;
  left: 0;
  right: 0;
  top: 46%;
  margin: 0;
  z-index: 4;
  text-align: center;
  font-size: 13px;
  color: var(--ov-muted);
  pointer-events: none;
}

/* ---------- the road's words ---------- */

.overview .lbls {
  position: absolute;
  inset: 0;
  pointer-events: none;
  z-index: 2;
  opacity: 0;
  transition: opacity 1.2s;
  overflow: hidden;
}

.overview .lbls.on {
  opacity: 1;
}

.overview .lb {
  position: absolute;
  left: 0;
  top: 0;
  white-space: nowrap;
  will-change: transform;
  font-size: 11px;
  color: var(--ov-soft);
  display: flex;
  align-items: center;
  gap: 6px;
}

.overview .lb.act {
  pointer-events: auto;
  cursor: pointer;
}

.overview .lbls.drag .lb {
  pointer-events: none;
}

.overview .lb b {
  font-weight: 600;
  letter-spacing: 0.08em;
  font-size: 10.5px;
  text-transform: uppercase;
}

.overview .lb .tm {
  font-family: var(--font-mono);
  font-size: 11px;
}

.overview .lb.nw {
  padding-right: 10px;
}

.overview .lb.nw b {
  color: var(--ov-strong);
}

.overview .lb.nw span {
  font-family: var(--font-mono);
  color: var(--ov-ink);
  font-size: 12px;
}

.overview .lb.tk {
  font-family: var(--font-mono);
  font-size: 10.5px;
  color: #5f6773;
  padding-right: 10px;
}

.overview .lb.tk.hr {
  color: var(--ov-muted);
}

/* No wider than its lane allows (lib/night/labels): a long name gives way to an ellipsis. */
.overview .lb.ln {
  box-sizing: border-box;
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--ov-faint);
  padding: 3px 7px;
  border-radius: 5px;
  transition:
    color 0.2s,
    background 0.2s;
}

.overview .lb.ln:hover,
.overview .lb.ln.hot {
  z-index: 4;
  padding: 3px 10px;
  color: var(--ov-ink);
  background: rgba(10, 13, 18, 0.94);
  box-shadow: 0 0 0 1px var(--ov-line);
}

.overview .lb.ln.on {
  padding: 3px 10px;
  color: #fff;
  background: rgba(10, 13, 18, 0.94);
  box-shadow: 0 0 0 1px var(--ov-line);
  z-index: 4;
}

.overview .lb.ln span {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* A lane Delta's card names (lib/assistant): its name in the waiting colour, and how many of the
   card's acts are about it beside it, as long as the card waits. */
.overview .lb.ln.dk,
:root[data-theme="light"] .overview .lb.ln.dk:not(.hot):not(.on):not(:hover) {
  color: var(--warn);
}

.overview .lb.ln i.dk {
  flex-shrink: 0;
  font-style: normal;
  font-size: 10.5px;
  color: var(--warn);
}

.overview .lb.ln i.dk::before {
  content: "Δ ";
}

/* The projects folder's lane: the app's folder mark before its name, as no project's has. */
.overview .lb.ln span.root::before {
  content: "";
  display: inline-block;
  width: 11px;
  height: 11px;
  margin-right: 5px;
  vertical-align: -1px;
  background: currentColor;
  opacity: 0.8;
  -webkit-mask: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' fill='none' stroke='%23000' stroke-width='1.8' stroke-linecap='round' stroke-linejoin='round'%3E%3Cpath d='M3.5 7a2 2 0 0 1 2-2h4l2 2.5h7a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z'/%3E%3C/svg%3E") center / contain no-repeat;
  mask: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' fill='none' stroke='%23000' stroke-width='1.8' stroke-linecap='round' stroke-linejoin='round'%3E%3Cpath d='M3.5 7a2 2 0 0 1 2-2h4l2 2.5h7a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z'/%3E%3C/svg%3E") center / contain no-repeat;
}

/* The name over the light pointed at, in a working light's chip (its minutes' ground, the look its
   title had beside them), over the road's words and under the panels. */
.overview .ltip {
  position: absolute;
  left: 0;
  top: 0;
  z-index: 3;
  display: flex;
  align-items: center;
  padding: 2px 7px;
  border-radius: 5px;
  background: rgba(10, 12, 16, 0.55);
  white-space: nowrap;
  pointer-events: none;
  will-change: transform;
}

.overview .ltip span {
  max-width: 200px;
  overflow: hidden;
  text-overflow: ellipsis;
  font-size: 11.5px;
  color: var(--ov-soft);
}

:root[data-theme="light"] .overview .ltip {
  background: rgba(255, 255, 255, 0.9);
  box-shadow: 0 6px 18px rgba(20, 22, 28, 0.28);
  -webkit-backdrop-filter: blur(10px);
  backdrop-filter: blur(10px);
}

:root[data-theme="light"] .overview .ltip span {
  color: var(--text);
}

/* ---------- a lane's stack (lib/night/stack) ---------- */

/* The rows' buttons, over the icons the road draws: the lane's width, nothing of their own drawn.
   Over the road's own hits and under its words. */
.overview .stk {
  position: absolute;
  inset: 0;
  z-index: 1;
  pointer-events: none;
}

.overview .stk .band {
  position: absolute;
  left: 0;
  top: 0;
  padding: 0;
  border: 0;
  background: none;
  cursor: pointer;
  outline: none;
  pointer-events: none;
  visibility: hidden;
}

.overview .stk.on .band {
  pointer-events: auto;
  visibility: visible;
}

.overview .stk .band.inert {
  cursor: default;
}

/* The row pointed at: its icon, name and key in a thin glass chip beside its icon, upright. */
.overview .gchip {
  position: absolute;
  left: 0;
  top: 0;
  z-index: 3;
  display: flex;
  align-items: center;
  gap: 8px;
  height: 21px;
  padding: 0 8px;
  border-radius: 5px;
  background: rgba(12, 15, 21, 0.78);
  box-shadow: 0 0 0 1px rgba(255, 255, 255, 0.08), 0 8px 18px rgba(0, 0, 0, 0.35);
  -webkit-backdrop-filter: blur(8px);
  backdrop-filter: blur(8px);
  font-size: 11.5px;
  font-weight: 450;
  color: #eef1f5;
  white-space: nowrap;
  pointer-events: none;
  opacity: 0;
  transition: opacity 0.12s;
  will-change: transform;
}

.overview .gchip.on {
  opacity: 1;
}

.overview .gchip .gl {
  display: flex;
  align-items: center;
  gap: 6px;
}

.overview .gchip .kb,
.overview .smenu .kb {
  display: flex;
  align-items: center;
  font-family: var(--font-mono);
  font-size: 10.5px;
  font-weight: 400;
  letter-spacing: 0;
  color: #8b919b;
}

.overview .gchip .dotrun,
.overview .smenu .dotrun {
  width: 5px;
  height: 5px;
  border-radius: 50%;
  background: var(--run);
  box-shadow: 0 0 6px rgba(115, 201, 145, 0.5);
  flex-shrink: 0;
}

/* A row's menu, beside its icon, level with it. */
.overview .smenu {
  position: absolute;
  left: 0;
  top: 0;
  z-index: 7;
  display: flex;
  flex-direction: column;
  min-width: 176px;
  padding: 4px;
  border: 1px solid rgba(255, 255, 255, 0.09);
  border-radius: 9px;
  background: rgba(20, 23, 29, 0.9);
  -webkit-backdrop-filter: blur(18px) saturate(1.4);
  backdrop-filter: blur(18px) saturate(1.4);
  box-shadow: 0 16px 32px -12px rgba(0, 0, 0, 0.75), inset 0 1px 0 rgba(255, 255, 255, 0.04);
  font-size: 12.5px;
  color: var(--ov-ink);
  animation: smenu-in 0.12s ease-out;
}

@keyframes smenu-in {
  from {
    opacity: 0;
  }
  to {
    opacity: 1;
  }
}

.overview .smenu .mi {
  display: flex;
  align-items: center;
  gap: 9px;
  height: 26px;
  padding: 0 9px;
  border: 0;
  border-radius: 5px;
  background: none;
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: pointer;
  white-space: nowrap;
  outline: none;
}

.overview .smenu .mi:hover,
.overview .smenu .mi:focus {
  background: rgba(255, 255, 255, 0.075);
}

.overview .smenu .mi > svg {
  color: #b4bac3;
  flex-shrink: 0;
}

.overview .smenu .ml {
  flex: 1;
}

.overview .smenu .mh {
  display: flex;
  align-items: center;
  gap: 7px;
  padding: 5px 9px 3px;
  font-size: 10.5px;
  font-weight: 600;
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: var(--ov-dim);
}

.overview .smenu .mh .dotrun {
  width: 6px;
  height: 6px;
  box-shadow: 0 0 8px rgba(115, 201, 145, 0.55);
}

:root[data-theme="light"] .overview .gchip {
  background: rgba(255, 255, 255, 0.9);
  color: var(--text);
  box-shadow: 0 0 0 1px rgba(255, 255, 255, 0.6), 0 8px 18px rgba(20, 22, 28, 0.25);
}

:root[data-theme="light"] .overview .gchip svg {
  color: var(--text-soft);
}

:root[data-theme="light"] .overview .gchip .kb,
:root[data-theme="light"] .overview .smenu .kb {
  color: var(--text-faint);
}

:root[data-theme="light"] .overview .smenu {
  background: rgba(250, 250, 252, 0.9);
  border-color: rgba(15, 17, 20, 0.08);
  box-shadow: 0 16px 32px -12px rgba(20, 22, 30, 0.4), inset 0 1px 0 rgba(255, 255, 255, 0.8);
  color: var(--text);
}

:root[data-theme="light"] .overview .smenu .mi:hover,
:root[data-theme="light"] .overview .smenu .mi:focus {
  background: rgba(15, 17, 20, 0.06);
}

:root[data-theme="light"] .overview .smenu .mi > svg {
  color: var(--text-muted);
}

/* The HUD kit draws the menu's pane and its rows' light (lib/hud); the CSS glass keeps the look above. */
:root.h-gl .overview .smenu {
  border-color: transparent;
  border-radius: 0;
  background: transparent;
  box-shadow: none;
  -webkit-backdrop-filter: none;
  backdrop-filter: none;
}

:root.h-gl .overview .smenu .mi:hover,
:root.h-gl .overview .smenu .mi:focus {
  background: transparent;
}

:root[data-theme="light"] .overview .smenu .mh {
  color: var(--text-faint);
}

/* The icons the road samples, out of sight (still laid out: their strokes are measured). */
.overview .glyphs {
  position: absolute;
  left: -9999px;
  top: 0;
  visibility: hidden;
  pointer-events: none;
}

@media (prefers-reduced-motion: reduce) {
  .overview .gchip {
    transition: none;
  }

  .overview .smenu {
    animation: none;
  }
}

.overview .lb.wrk {
  gap: 6px;
  padding: 2px 7px;
  border-radius: 5px;
  background: rgba(10, 12, 16, 0.55);
  color: var(--claude-text);
}

.overview .lb.wrk.codex {
  color: var(--ov-codex-text);
}
.overview .lb.wrk.antigravity {
  color: var(--ov-antigravity-text);
}

/* A light whose turn is over while work it left runs on (lib/night/paint): where a working one's
   word stands, in the dimmed beam's cool tone: its word, what runs and since when. */
.overview .lb.bgw {
  gap: 6px;
  padding: 2px 7px;
  border-radius: 5px;
  background: rgba(10, 12, 16, 0.6);
  color: #c9d6ea;
  line-height: 14px;
}

/* Every part one fixed height, whatever font draws it (a fallback one for Japanese or Chinese, a
   system mono): the pill then stands as far from the plate's top as from its bottom, in whole
   pixels. */
.overview .lb.bgw > * {
  height: 14px;
}

.overview .lb.bgw b {
  font-size: 10px;
}

.overview .lb.bgw .tag {
  font-family: var(--font-mono);
  font-size: 10.5px;
  color: #b8c8e2;
  background: rgba(157, 180, 214, 0.14);
  padding: 0 5px;
  border-radius: 3px;
}

/* Without its word (a thin sub-lane) the chip opens on the pill: it sits as close to the edge as
   to the top, so the plate's padding doesn't read as a gap before it. */
.overview .lb.bgw > .tag:first-child {
  margin-left: -5px;
}

/* A light's word stepped up over its neighbour's in a split lane (lib/night/labels): a hairline
   from it down to its light, showing as it rises. Whole under the word, it fades out over its
   lower half, so it melts into its light instead of starting at once. */
.overview .lb.led::after {
  content: "";
  position: absolute;
  left: 50%;
  top: 100%;
  width: 1px;
  height: var(--lead, 0);
  margin-left: -0.5px;
  background: linear-gradient(180deg, rgb(199, 204, 211) 55%, rgba(199, 204, 211, 0));
  opacity: calc(0.32 * var(--lead-a, 0));
  pointer-events: none;
}

:root[data-theme="light"] .overview .lb.led::after {
  background: linear-gradient(180deg, rgb(240, 238, 236) 55%, rgba(240, 238, 236, 0));
}

.overview .lb.bc {
  flex-direction: column;
  align-items: center;
  gap: 2px;
  padding: 4px 8px 5px;
  border-radius: 6px;
  background: rgba(32, 20, 11, 0.82);
  border: 1px solid rgba(240, 136, 62, 0.55);
  color: var(--claude-text);
  box-shadow: 0 0 22px rgba(240, 136, 62, 0.35);
  -webkit-backdrop-filter: blur(8px);
  backdrop-filter: blur(8px);
}

.overview .lb.bc.codex {
  background: rgba(24, 26, 30, 0.85);
  border-color: rgba(199, 204, 211, 0.5);
  color: var(--ov-ink);
  box-shadow: 0 0 22px rgba(199, 204, 211, 0.25);
}
.overview .lb.bc.antigravity {
  background: color-mix(in srgb, var(--ov-antigravity) 12%, rgba(16, 20, 28, 0.86));
  border-color: color-mix(in srgb, var(--ov-antigravity) 55%, transparent);
  color: var(--ov-antigravity-text);
  box-shadow: 0 0 22px color-mix(in srgb, var(--ov-antigravity) 32%, transparent);
}

/* A finished turn not looked at yet: a calmer beacon. */
.overview .lb.bc.fin {
  border-color: rgba(240, 136, 62, 0.32);
  box-shadow: none;
}

.overview .lb.bc.fin.codex {
  border-color: rgba(199, 204, 211, 0.3);
}
.overview .lb.bc.fin.antigravity {
  border-color: color-mix(in srgb, var(--ov-antigravity) 32%, transparent);
  box-shadow: none;
}

/* Finished with a command auto mode blocked: its word alone, in the warning's colour. */
.overview .lb.bc.blk b {
  color: var(--warn-text);
}

/* Finished with something for the user yet: its canvas's decisions, or its fuel gone. */
.overview .lb.bc.say b {
  color: var(--claude-text);
}

.overview .lb.bc .tool {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--ov-strong);
  background: rgba(255, 255, 255, 0.08);
  padding: 0 5px;
  border-radius: 3px;
}

.overview .lb.bc:hover {
  filter: brightness(1.25);
}

.overview .lb.bc .bl {
  display: flex;
  align-items: center;
  gap: 5px;
}

.overview .lb.bc b {
  font-size: 11px;
}

.overview .lb.cr {
  flex-direction: column;
  gap: 1px;
  align-items: center;
  padding: 3px 8px;
  border-radius: 5px;
  background: rgba(40, 14, 14, 0.8);
  border: 1px solid rgba(241, 76, 76, 0.55);
  color: var(--crash-text);
  box-shadow: 0 0 18px rgba(241, 76, 76, 0.3);
}

.overview .lb.st {
  padding: 3px 8px;
  border-radius: 5px;
  background: rgba(36, 30, 8, 0.8);
  border: 1px solid rgba(224, 180, 0, 0.5);
  color: #e8d27a;
}

.overview .lb.rv {
  padding: 2px 7px;
  border-radius: 5px;
  background: rgba(20, 22, 26, 0.8);
  border: 1px solid rgba(255, 255, 255, 0.25);
  color: var(--ov-strong);
}

.overview .lb.gt {
  font-size: 11.5px;
  color: #aebfd8;
  padding: 2px 7px;
  border-radius: 5px;
  background: rgba(12, 16, 24, 0.55);
}

.overview .lb.gt .tm {
  color: #dfe8f5;
}

.overview .lb.gt.run {
  color: #dfe8f5;
  border: 1px solid rgba(157, 180, 214, 0.45);
}

/* A lap's run that failed, its result not opened yet. */
.overview .lb.gt.done.failed b {
  color: var(--crash-text);
}

.overview .lb.gt.hot,
.overview .lb.gt:hover {
  background: rgba(157, 180, 214, 0.18);
  color: #fff;
}

/* A CI run's gate (Kontrol noktası): what it is over the branch, in its colour; a click opens the
   run's call over the road (a review's, the lane's panel). */
.overview .lb.ci {
  flex-direction: column;
  gap: 1px;
  align-items: center;
  padding: 3px 8px;
  border-radius: 5px;
  border: 1px solid rgba(209, 219, 255, 0.45);
  background: rgba(14, 18, 28, 0.82);
  color: var(--ov-ink);
  font-family: var(--font-mono);
  font-size: 11px;
  z-index: 3;
}

.overview .lb.ci span {
  max-width: 150px;
  overflow: hidden;
  text-overflow: ellipsis;
  color: var(--ov-soft);
}

.overview .lb.ci.failed {
  border-color: rgba(241, 76, 76, 0.6);
  background: rgba(40, 14, 14, 0.82);
  color: var(--crash-text);
  box-shadow: 0 0 18px rgba(241, 76, 76, 0.3);
}

.overview .lb.ci.failed span {
  color: #f0a0a0;
}

.overview .lb.ci.nostart {
  border: 1px dashed rgba(241, 76, 76, 0.55);
  background: rgba(28, 12, 12, 0.78);
  color: var(--crash-text);
}

.overview .lb.ci.nostart span {
  color: #e09a9a;
}

.overview .lb.ci.ok {
  border-color: rgba(115, 201, 145, 0.5);
  color: var(--run-text);
}

.overview .lb.ci.ask {
  border-color: rgba(224, 180, 0, 0.55);
  background: rgba(34, 28, 8, 0.82);
  color: var(--warn-text);
}

/* Pointed at: its ground a step lighter over its own colour, its words and edge brighter. */
.overview .lb.ci:hover {
  background-image: linear-gradient(rgba(255, 255, 255, 0.1), rgba(255, 255, 255, 0.1));
  filter: brightness(1.2);
}

:root[data-theme="light"] .overview .lb.ci {
  background: rgba(255, 255, 255, 0.92);
  color: var(--text-strong);
  box-shadow: 0 2px 10px rgba(20, 22, 28, 0.18);
}

:root[data-theme="light"] .overview .lb.ci span {
  color: var(--text-muted);
}

:root[data-theme="light"] .overview .lb.ci.failed,
:root[data-theme="light"] .overview .lb.ci.nostart {
  background: rgba(255, 244, 243, 0.94);
  color: var(--crash-text);
}

:root[data-theme="light"] .overview .lb.ci.ok {
  color: var(--run-text);
}

:root[data-theme="light"] .overview .lb.ci.ask {
  background: rgba(255, 250, 235, 0.94);
  color: var(--warn-text);
}

:root[data-theme="light"] .overview .lb.ci:hover {
  background-image: linear-gradient(rgba(15, 17, 20, 0.07), rgba(15, 17, 20, 0.07));
  filter: none;
}

/* A lap of no lane: its gantry's words at its left end. Quiet ahead, a chip at now. */
.overview .lb.gy {
  font-size: 11.5px;
  color: #aebfd8;
  padding: 2px 7px;
  border-radius: 5px;
  background: rgba(12, 16, 24, 0.55);
  gap: 7px;
}

.overview .lb.gy .tm {
  color: #dfe8f5;
}

.overview .lb.gy .fd {
  font-family: var(--font-mono);
  font-size: 10.5px;
  color: #6f7f97;
}

.overview .lb.gy .nt {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--crash);
  box-shadow: 0 0 6px rgba(241, 76, 76, 0.7);
}

/* At now: a sign on the gantry's left post, its name over what it is at. Its colours turn with its
   gantry (a wait into its run), never at once. */
.overview .lb.gy.at {
  flex-direction: column;
  align-items: flex-end;
  gap: 0;
  padding: 2px 7px;
  transition:
    color 0.42s cubic-bezier(0.2, 0.8, 0.2, 1),
    background-color 0.42s cubic-bezier(0.2, 0.8, 0.2, 1),
    border-color 0.42s cubic-bezier(0.2, 0.8, 0.2, 1),
    box-shadow 0.42s cubic-bezier(0.2, 0.8, 0.2, 1);
}

.overview .lb.gy .l1 {
  font-size: 11px;
  line-height: 14px;
  color: var(--ov-strong);
  white-space: nowrap;
}

.overview .lb.gy .l2 {
  display: flex;
  align-items: center;
  gap: 5px;
  font-size: 10px;
  line-height: 14px;
}

.overview .lb.gy .l2 .tm,
.overview .lb.gy .l2 .fd,
.overview .lb.gy .l2 .tool {
  font-size: 10px;
}

.overview .lb.gy .l2 b {
  font-size: 9.5px;
}

.overview .lb.gy.run {
  color: #dfe8f5;
  border: 1px solid rgba(157, 180, 214, 0.45);
  background: rgba(12, 16, 24, 0.7);
}

.overview .lb.gy.run .fd,
.overview .lb.gy.wait .fd,
.overview .lb.gy.fail .fd {
  color: #8b97a8;
}

.overview .lb.gt.waits,
.overview .lb.gy.wait {
  background: rgba(32, 20, 11, 0.82);
  border: 1px solid rgba(240, 136, 62, 0.55);
  color: var(--claude-text);
  box-shadow: 0 0 18px rgba(240, 136, 62, 0.3);
}

.overview .lb.gt.waits.codex,
.overview .lb.gy.wait.codex {
  background: rgba(24, 26, 30, 0.85);
  border-color: rgba(199, 204, 211, 0.5);
  color: var(--ov-ink);
  box-shadow: 0 0 18px rgba(199, 204, 211, 0.22);
}
.overview .lb.gt.waits.antigravity,
.overview .lb.gy.wait.antigravity {
  background: color-mix(in srgb, var(--ov-antigravity) 12%, rgba(16, 20, 28, 0.86));
  border-color: color-mix(in srgb, var(--ov-antigravity) 55%, transparent);
  color: var(--ov-antigravity-text);
  box-shadow: 0 0 18px color-mix(in srgb, var(--ov-antigravity) 28%, transparent);
}

.overview .lb.gy.wait .nm {
  color: var(--ov-strong);
}

.overview .lb.gy.wait .tm {
  color: #f6c9a3;
}

.overview .lb.gy .tool {
  font-family: var(--font-mono);
  font-size: 10.5px;
  color: var(--ov-strong);
  background: rgba(255, 255, 255, 0.08);
  padding: 0 5px;
  border-radius: 3px;
}

.overview .lb.gy.fail {
  background: rgba(40, 14, 14, 0.8);
  border: 1px solid rgba(241, 76, 76, 0.5);
  color: var(--crash-text);
}

.overview .lb.gy.fail .nm {
  color: var(--ov-strong);
}

.overview .lb.gy.fail .tm {
  color: #f6b0b0;
}

.overview .lb.gy.hot,
.overview .lb.gy:hover {
  filter: brightness(1.3);
}

.overview .lb.rf {
  padding: 4px 10px;
  border-radius: 6px;
  background: rgba(32, 20, 11, 0.7);
  border: 1px solid rgba(240, 136, 62, 0.4);
  color: var(--claude-text);
}

.overview .lb.rf .tm {
  color: #f6c9a3;
}

.overview .lb.rf .ct {
  font-size: 11px;
  color: #f6c9a3;
  padding-left: 6px;
  border-left: 1px solid rgba(240, 136, 62, 0.3);
}

.overview .lb.rf.codex {
  background: rgba(22, 24, 28, 0.7);
  border-color: rgba(199, 204, 211, 0.35);
  color: var(--ov-codex-text);
}
.overview .lb.rf.antigravity {
  background: color-mix(in srgb, var(--ov-antigravity) 10%, rgba(16, 20, 28, 0.74));
  border-color: color-mix(in srgb, var(--ov-antigravity) 38%, transparent);
  color: var(--ov-antigravity-text);
}

.overview .lb.rf.codex .tm,
.overview .lb.rf.codex .ct {
  color: var(--ov-ink);
}
.overview .lb.rf.antigravity .tm,
.overview .lb.rf.antigravity .ct {
  color: var(--ov-ink);
}

.overview .lb.rf.hot,
.overview .lb.rf:hover {
  filter: brightness(1.3);
}

/* A calendar's meeting at its start: its clock (how soon, near; "Toplantıda" under way), its name
   and its service; near, a "Katıl" the core opens. */
.overview .lb.mt {
  font-size: 11.5px;
  color: #c9d3f5;
  padding: 3px 9px;
  border-radius: 6px;
  background: rgba(14, 17, 28, 0.72);
  border: 1px solid rgba(200, 212, 255, 0.28);
  z-index: 1;
}

.overview .lb.mt.near {
  padding-right: 4px;
  border-color: rgba(220, 228, 255, 0.6);
  box-shadow: 0 0 20px rgba(200, 212, 255, 0.25);
  z-index: 2;
}

.overview .lb.mt .tm,
.overview .lb.mt b {
  color: #eef2ff;
  font-family: var(--font-mono);
}

.overview .lb.mt b {
  text-transform: uppercase;
  letter-spacing: 0.06em;
  font-size: 10.5px;
}

.overview .lb.mt .nm {
  color: #eef2ff;
  font-weight: 500;
  max-width: 240px;
  overflow: hidden;
  text-overflow: ellipsis;
}

.overview .lb.mt .sv {
  color: #8f9bc0;
  font-size: 11px;
  padding-left: 6px;
  border-left: 1px solid rgba(200, 212, 255, 0.2);
}

.overview .lb.mt .jn {
  color: #0b0e14;
  background: #dfe6ff;
  border-radius: 4px;
  padding: 2px 8px;
  font-weight: 600;
  margin-left: 2px;
}

.overview .lb.mt .jn:hover {
  filter: brightness(1.08);
}

.overview .lb.mt.hot,
.overview .lb.mt:hover {
  filter: brightness(1.2);
}

.overview .lb.dry {
  color: var(--crash-text);
  padding-left: 10px;
}

.overview .lb.dry .tm {
  color: #f6b0b0;
}

.overview .lb.pad {
  font-size: 12px;
  color: #aab0ba;
  padding: 3px 9px;
  border-radius: 5px;
  background: rgba(12, 15, 20, 0.6);
  border: 1px dashed rgba(255, 255, 255, 0.2);
}

.overview .lb.pad.on {
  color: #fff;
  border-style: solid;
  border-color: rgba(240, 136, 62, 0.7);
  background: rgba(240, 136, 62, 0.16);
}

.overview .lb.gt,
.overview .lb.gy,
.overview .lb.tk,
.overview .lb.rf {
  z-index: 1;
}

.overview .lb.gy.wait,
.overview .lb.gy.fail {
  z-index: 3;
}

.overview .lb.ln,
.overview .lb.wrk,
.overview .lb.bgw,
.overview .lb.nw,
.overview .lb.dry {
  z-index: 2;
}

.overview .lb.bc,
.overview .lb.cr,
.overview .lb.st,
.overview .lb.rv,
.overview .lb.pad {
  z-index: 3;
}

/* The light theme's road is a dusk (G2 Alacakaranlık, the user's pick of 28 Nov): the words that
   stand on the road are pale over a soft shadow, as at night; its chips are frosted white with the
   light theme's ink, lit by their light. The panels keep their white glass. The bar lies over the
   sky, a mid grey pale words are lost on: it takes the ink of what lies right on the road
   (styles/hud.css; the user's word, 28 Dec). */
:root[data-theme="light"] .overview .gbar {
  --ov-ink: var(--on-road);
  --ov-strong: var(--text-strong);
  --ov-soft: var(--on-road-soft);
  --ov-muted: var(--on-road-soft);
  --ov-faint: var(--on-road-soft);
  --ov-dim: var(--on-road-soft);
  --ov-line: rgba(15, 17, 20, 0.2);
  --ov-fill: rgba(15, 17, 20, 0.06);
}

:root[data-theme="light"] .overview .fhint,
:root[data-theme="light"] .overview .none,
:root[data-theme="light"] .overview .lbls {
  --ov-ink: #f4f1ee;
  --ov-strong: #fff;
  --ov-soft: #f2eeea;
  --ov-muted: rgba(244, 240, 236, 0.8);
  --ov-faint: rgba(240, 242, 246, 0.82);
  --ov-dim: rgba(244, 240, 236, 0.62);
  --ov-line: rgba(255, 255, 255, 0.18);
  --ov-fill: rgba(255, 255, 255, 0.1);
}

:root[data-theme="light"] .overview .fhint,
:root[data-theme="light"] .overview .none,
:root[data-theme="light"] .overview .lb.nw,
:root[data-theme="light"] .overview .lb.tk,
:root[data-theme="light"] .overview .lb.ln:not(.hot):not(.on):not(:hover),
:root[data-theme="light"] .overview .lb.dry {
  text-shadow: 0 1px 6px rgba(20, 22, 28, 0.35);
}

:root[data-theme="light"] .overview .pill.hot {
  color: var(--on-road-wait);
}

:root[data-theme="light"] .overview .pill .crt {
  color: var(--on-road-bad);
}

:root[data-theme="light"] .overview .lb.dry {
  color: #f28b8b;
}

:root[data-theme="light"] .overview .lb.dry .tm {
  color: #f6b0b0;
}

:root[data-theme="light"] .overview .lb.tk {
  color: rgba(244, 240, 236, 0.62);
}

:root[data-theme="light"] .overview .lb.tk.hr {
  color: rgba(250, 247, 244, 0.88);
}

:root[data-theme="light"] .overview .lb.ln:hover,
:root[data-theme="light"] .overview .lb.ln.hot {
  color: var(--text);
  background: rgba(255, 255, 255, 0.9);
  box-shadow: 0 4px 14px rgba(20, 22, 28, 0.25);
}

:root[data-theme="light"] .overview .lb.ln.on {
  color: var(--text-strong);
  background: rgba(255, 255, 255, 0.94);
  box-shadow: 0 4px 14px rgba(20, 22, 28, 0.25);
}

:root[data-theme="light"] .overview .lb.wrk {
  background: rgba(255, 255, 255, 0.82);
  box-shadow: 0 2px 10px rgba(20, 22, 28, 0.2);
}

:root[data-theme="light"] .overview .lb.bgw {
  background: rgba(255, 255, 255, 0.82);
  box-shadow: 0 2px 10px rgba(20, 22, 28, 0.2);
  color: var(--ov-lap);
}

:root[data-theme="light"] .overview .lb.bgw .tag {
  color: var(--ov-lap);
  background: rgba(79, 109, 150, 0.12);
}

:root[data-theme="light"] .overview .lb.bc {
  background: rgba(255, 248, 242, 0.92);
  border-color: rgba(240, 136, 62, 0.75);
  box-shadow: 0 0 20px rgba(240, 136, 62, 0.5);
}

:root[data-theme="light"] .overview .lb.bc.codex {
  background: rgba(255, 255, 255, 0.92);
  border-color: rgba(199, 204, 211, 0.9);
  color: var(--text);
  box-shadow: 0 0 20px rgba(220, 224, 232, 0.45);
}
:root[data-theme="light"] .overview .lb.bc.antigravity {
  background: rgba(255, 255, 255, 0.92);
  border-color: color-mix(in srgb, var(--ov-antigravity) 60%, transparent);
  color: var(--agy-text);
  box-shadow: 0 0 20px color-mix(in srgb, var(--ov-antigravity) 35%, transparent);
}

:root[data-theme="light"] .overview .lb.bc.fin {
  border-color: rgba(240, 136, 62, 0.45);
  box-shadow: 0 2px 10px rgba(20, 22, 28, 0.2);
}

:root[data-theme="light"] .overview .lb.bc.fin.codex {
  border-color: rgba(199, 204, 211, 0.6);
}
:root[data-theme="light"] .overview .lb.bc.fin.antigravity {
  border-color: color-mix(in srgb, var(--ov-antigravity) 40%, transparent);
}

:root[data-theme="light"] .overview .lb.bc .tool {
  background: rgba(15, 17, 20, 0.07);
  color: var(--text-strong);
}

:root[data-theme="light"] .overview .lb.cr {
  background: rgba(255, 240, 240, 0.93);
  border-color: rgba(241, 76, 76, 0.8);
  box-shadow: 0 0 18px rgba(241, 76, 76, 0.5);
}

:root[data-theme="light"] .overview .lb.st {
  background: rgba(255, 248, 225, 0.94);
  border-color: rgba(224, 180, 0, 0.7);
  color: var(--warn-text);
  box-shadow: 0 0 16px rgba(224, 180, 0, 0.4);
}

:root[data-theme="light"] .overview .lb.rv {
  background: rgba(255, 255, 255, 0.94);
  border-color: rgba(255, 255, 255, 0.6);
  color: var(--text-strong);
  box-shadow: 0 2px 10px rgba(20, 22, 28, 0.2);
}

:root[data-theme="light"] .overview .lb.gt,
:root[data-theme="light"] .overview .lb.gy {
  color: #3f5a80;
  background: rgba(238, 244, 252, 0.86);
  box-shadow: 0 2px 10px rgba(20, 22, 28, 0.18);
}

:root[data-theme="light"] .overview .lb.gt .tm,
:root[data-theme="light"] .overview .lb.gt.run,
:root[data-theme="light"] .overview .lb.gy .tm,
:root[data-theme="light"] .overview .lb.gy.run {
  color: #2c4466;
}

:root[data-theme="light"] .overview .lb.gt.run {
  border-color: rgba(157, 180, 214, 0.8);
}

:root[data-theme="light"] .overview .lb.gt.hot,
:root[data-theme="light"] .overview .lb.gt:hover {
  background: rgba(225, 235, 248, 0.95);
  color: #1d2f49;
}

:root[data-theme="light"] .overview .lb.gy .fd {
  color: #6b7a8f;
}

:root[data-theme="light"] .overview .lb.gy .l1 {
  color: var(--text-strong);
}

:root[data-theme="light"] .overview .lb.gy.run {
  border-color: rgba(157, 180, 214, 0.8);
  background: rgba(238, 244, 252, 0.92);
}

:root[data-theme="light"] .overview .lb.gt.waits,
:root[data-theme="light"] .overview .lb.gy.wait {
  background: rgba(255, 248, 242, 0.92);
  border-color: rgba(240, 136, 62, 0.75);
  color: var(--claude-text);
  box-shadow: 0 0 18px rgba(240, 136, 62, 0.45);
}

:root[data-theme="light"] .overview .lb.gt.waits.codex,
:root[data-theme="light"] .overview .lb.gy.wait.codex {
  background: rgba(255, 255, 255, 0.92);
  border-color: rgba(199, 204, 211, 0.9);
  color: var(--text);
  box-shadow: 0 0 18px rgba(220, 224, 232, 0.4);
}
:root[data-theme="light"] .overview .lb.gt.waits.antigravity,
:root[data-theme="light"] .overview .lb.gy.wait.antigravity {
  background: rgba(255, 255, 255, 0.92);
  border-color: color-mix(in srgb, var(--ov-antigravity) 60%, transparent);
  color: var(--agy-text);
  box-shadow: 0 0 18px color-mix(in srgb, var(--ov-antigravity) 32%, transparent);
}

:root[data-theme="light"] .overview .lb.gy.wait .nm,
:root[data-theme="light"] .overview .lb.gy.fail .nm {
  color: var(--text-strong);
}

:root[data-theme="light"] .overview .lb.gy.wait .tm {
  color: #9a3412;
}

:root[data-theme="light"] .overview .lb.gy .tool {
  background: rgba(15, 17, 20, 0.07);
  color: var(--text-strong);
}

:root[data-theme="light"] .overview .lb.gy.fail {
  background: rgba(255, 240, 240, 0.93);
  border-color: rgba(241, 76, 76, 0.8);
  color: var(--crash-text);
  box-shadow: 0 0 16px rgba(241, 76, 76, 0.45);
}

:root[data-theme="light"] .overview .lb.gy.fail .tm {
  color: var(--crash-text);
}

:root[data-theme="light"] .overview .lb.gy.hot,
:root[data-theme="light"] .overview .lb.gy:hover {
  filter: brightness(0.96);
}

:root[data-theme="light"] .overview .lb.rf {
  background: rgba(255, 248, 242, 0.88);
  border-color: rgba(240, 136, 62, 0.55);
  box-shadow: 0 2px 10px rgba(20, 22, 28, 0.18);
}

:root[data-theme="light"] .overview .lb.mt {
  color: #4a5578;
  background: rgba(247, 248, 255, 0.9);
  border-color: rgba(63, 79, 134, 0.35);
  box-shadow: 0 2px 10px rgba(20, 22, 28, 0.18);
}

:root[data-theme="light"] .overview .lb.mt .tm,
:root[data-theme="light"] .overview .lb.mt b,
:root[data-theme="light"] .overview .lb.mt .nm {
  color: #1f2847;
}

:root[data-theme="light"] .overview .lb.mt .sv {
  color: #66708f;
  border-left-color: rgba(63, 79, 134, 0.25);
}

:root[data-theme="light"] .overview .lb.mt .jn {
  color: #fff;
  background: #3f4f86;
}

:root[data-theme="light"] .overview .lb.rf .tm,
:root[data-theme="light"] .overview .lb.rf .ct {
  color: #9a3412;
}

:root[data-theme="light"] .overview .lb.rf .ct {
  border-left-color: rgba(234, 88, 12, 0.3);
}

:root[data-theme="light"] .overview .lb.rf.codex {
  background: rgba(255, 255, 255, 0.88);
  border-color: rgba(199, 204, 211, 0.8);
}
:root[data-theme="light"] .overview .lb.rf.antigravity {
  background: rgba(255, 255, 255, 0.88);
  border-color: color-mix(in srgb, var(--ov-antigravity) 45%, transparent);
}

:root[data-theme="light"] .overview .lb.rf.codex .tm,
:root[data-theme="light"] .overview .lb.rf.codex .ct {
  color: var(--text);
}
:root[data-theme="light"] .overview .lb.rf.antigravity .tm,
:root[data-theme="light"] .overview .lb.rf.antigravity .ct {
  color: var(--text);
}

:root[data-theme="light"] .overview .lb.rf.hot,
:root[data-theme="light"] .overview .lb.rf:hover,
:root[data-theme="light"] .overview .lb.bc:hover {
  filter: brightness(0.96);
}

:root[data-theme="light"] .overview .lb.pad {
  color: var(--text-subtle);
  background: rgba(255, 255, 255, 0.82);
  border-color: rgba(15, 17, 20, 0.25);
}

:root[data-theme="light"] .overview .lb.pad.on {
  color: var(--claude-text);
  border-color: rgba(240, 136, 62, 0.8);
  background: rgba(255, 244, 236, 0.92);
  box-shadow: 0 0 16px rgba(240, 136, 62, 0.4);
}

/* ---------- a card held over the road (on the body, over everything) ---------- */

.ov-ghost {
  position: fixed;
  z-index: 100;
  pointer-events: none;
  transform: translate(14px, 10px);
  -webkit-user-select: none;
  user-select: none;
}

.ov-ghost .gcard {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 7px 11px;
  border-radius: 8px;
  background: rgba(16, 20, 27, 0.92);
  border: 1px solid rgba(255, 255, 255, 0.14);
  box-shadow: 0 12px 30px rgba(0, 0, 0, 0.5);
  font-size: 12.5px;
  color: #f2f3f5;
  white-space: nowrap;
}

.ov-ghost .gtgt {
  margin-top: 6px;
  font-size: 11.5px;
  color: #8a919c;
  white-space: nowrap;
  padding-left: 2px;
}

.ov-ghost .gtgt.on {
  color: var(--claude-text);
}

.ov-ghost .gtgt.off {
  color: var(--crash-text);
}

:root[data-theme="light"] .ov-ghost .gcard {
  background: rgba(255, 255, 255, 0.96);
  border-color: var(--line-strong);
  box-shadow: 0 12px 30px rgba(15, 17, 20, 0.16);
  color: var(--text-strong);
}

:root[data-theme="light"] .ov-ghost .gtgt {
  color: var(--text-subtle);
}

@media (prefers-reduced-motion: reduce) {
  .overview .lbls,
  .overview .lb,
  .overview .lb.gy.at,
  .overview .ring .rfl,
  .tw-move,
  .rd-enter-active,
  .rd-leave-active,
  .rd-move,
  .bn-enter-active,
  .bn-enter-active .bp,
  .bn-enter-active .bt,
  .bn-leave-active,
  .bn-move,
  .fd-enter-active,
  .fd-leave-active {
    transition: none;
  }

  .overview .spin {
    animation: none;
  }
}
</style>
