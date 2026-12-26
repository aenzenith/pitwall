// Claude Code's offers after a turn (lib/blockedOffer: a command auto mode blocked, a path its sandbox
// keeps closed) on the Overview: in the call of a session whose turn finished
// or whose card is in review (OverviewCall, BlockedOffer), answered there by the offer's own keys,
// written into the tab as typed; and on the road, whose light says "Blocked" instead of "Finished"
// while one stands (lib/night/paint). Both read the tab's own screen, the one the page holds, and
// keep nothing of it.

import { onBeforeUnmount, ref, shallowRef, watch, type Ref } from "vue";

import { partOf } from "../../lib/agentParts";
import { blockedSessions, keysOf, readOffer, type Answer, type Offer } from "../../lib/blockedOffer";
import { lanes } from "../../lib/overview";
import { panelMeasure } from "../../lib/panel";
import { api } from "../../lib/store";
import { followScreen, screenOf } from "../../lib/terminals";
import { sessionTab } from "./acts";

/** Between the two keys of an answer, so that the TUI takes each alone. */
const KEY_GAP_MS = 120;
/** How long the offer stays off the screen after an answer before the answer counts as taken. */
const GONE_MS = 500;
/** An answer the screen didn't take: it can be given again. */
const RETRY_MS = 2500;

/** The terminal tab a Claude session runs in, its screen to be read: none for a chat (Claude Code
 * makes it no offer), a tab whose session rests, an administrator's. */
export function offerTab(session: string | null): number | null {
  const view = session ? sessionTab(session) : null;
  return view && view.kind !== "chat" && !view.elevated && !view.rest ? view.id : null;
}

function read(id: number | null): Offer | null {
  const screen = id === null ? null : screenOf(id);
  return screen ? readOffer(screen.lines) : null;
}

const same = (a: Offer | null, b: Offer | null): boolean => JSON.stringify(a) === JSON.stringify(b);

/** A tab's offer as its screen shows it, and its answers: `sent`, the one on its way; `taken`, once
 * allowing took it off the screen (a new turn began). Denied, it only goes: the call stays. */
export function useBlockedOffer(id: () => number | null): { offer: Ref<Offer | null>; sent: Ref<Answer | null>; taken: Ref<boolean>; allow: (which: Answer) => void } {
  const offer = shallowRef<Offer | null>(null);
  const sent = ref<Answer | null>(null);
  const taken = ref(false);
  let stop: (() => void) | null = null;
  let frame = 0;
  let keyTimer: number | undefined;
  let retryTimer: number | undefined;
  let goneTimer: number | undefined;

  function reread(): void {
    frame = 0;
    const found = read(id());
    if (sent.value) {
      // Answered: what is shown stays until the answer is known to be taken, or not.
      window.clearTimeout(goneTimer);
      goneTimer = found ? undefined : window.setTimeout(gone, GONE_MS);
    } else if (!same(offer.value, found)) offer.value = found;
  }

  function gone(): void {
    if (sent.value !== "deny") {
      taken.value = true;
      return;
    }
    // Another path the same turn was refused may be asked about next.
    window.clearTimeout(retryTimer);
    goneTimer = undefined;
    sent.value = null;
    reread();
  }

  function letGo(): void {
    stop?.();
    stop = null;
    window.cancelAnimationFrame(frame);
    frame = 0;
    window.clearTimeout(keyTimer);
    window.clearTimeout(retryTimer);
    window.clearTimeout(goneTimer);
  }

  watch(
    id,
    (tab) => {
      letGo();
      offer.value = null;
      sent.value = null;
      taken.value = false;
      if (tab === null) return;
      stop = followScreen(tab, panelMeasure.size(), () => {
        if (!frame) frame = window.requestAnimationFrame(reread);
      });
      reread();
    },
    { immediate: true },
  );
  onBeforeUnmount(letGo);

  /** The offer's keys into the tab, only while the very offer shown still stands on its screen:
   * looked at again before each. */
  function allow(which: Answer): void {
    const tab = id();
    const shown = offer.value;
    const keys = shown && keysOf(shown, which);
    if (tab === null || !keys || sent.value) return;
    const stands = (): boolean => id() === tab && same(shown, read(tab));
    const press = (at: number): void => {
      if (!stands()) return;
      void api.writeTerminal(tab, keys[at]).catch(() => undefined);
      if (at + 1 < keys.length) keyTimer = window.setTimeout(() => press(at + 1), KEY_GAP_MS);
    };
    if (!stands()) return reread();
    sent.value = which;
    retryTimer = window.setTimeout(() => {
      if (taken.value || goneTimer !== undefined) return;
      sent.value = null;
      reread();
    }, RETRY_MS);
    press(0);
  }

  return { offer, sent, taken, allow };
}

/* ---------- the road ---------- */

/** An offer comes with the turn's end: a finished session's screen that shows none this long after
 * it was first looked at isn't followed any longer (its terminal may sleep again). */
const SETTLE_MS = 15_000;
/** A light that goes out keeps its word while it fades. */
const FADE_MS = 1500;

type Followed = { session: string; stop: () => void; frame: number; timer: number | undefined; on: boolean };

/** Keeps `blockedSessions` while the page is up: the finished sessions of the lanes, each by its
 * tab's screen. */
export function useBlockedMarks(): void {
  const followed = new Map<string, Followed>();
  const settled = new Set<string>();
  const fading = new Map<string, number>();

  function mark(session: string, on: boolean): void {
    window.clearTimeout(fading.get(session));
    fading.delete(session);
    if (blockedSessions.value.has(session) === on) return;
    const next = new Set(blockedSessions.value);
    if (on) next.add(session);
    else next.delete(session);
    blockedSessions.value = next;
  }

  function release(key: string): void {
    const each = followed.get(key);
    if (!each) return;
    followed.delete(key);
    each.stop();
    window.cancelAnimationFrame(each.frame);
    window.clearTimeout(each.timer);
  }

  function follow(key: string, session: string, tab: number): void {
    const each: Followed = { session, stop: () => undefined, frame: 0, timer: undefined, on: false };
    const look = (): void => {
      each.frame = 0;
      const found = read(tab) !== null;
      each.on ||= found;
      mark(session, found);
    };
    followed.set(key, each);
    each.stop = followScreen(tab, panelMeasure.size(), () => {
      if (!each.frame) each.frame = window.requestAnimationFrame(look);
    });
    each.timer = window.setTimeout(() => {
      look();
      if (each.on) return;
      settled.add(key);
      release(key);
    }, SETTLE_MS);
    look();
  }

  // A turn is told apart by when it finished: the session's next one is looked at anew.
  watch(
    () =>
      lanes.value
        .flatMap((lane) => lane.agents)
        .flatMap((agent) => {
          const tab = partOf(agent.agent).blockedOffer && agent.state === "finished" ? offerTab(agent.session) : null;
          return tab === null ? [] : [`${agent.session} ${agent.since} ${tab}`];
        })
        .join("\n"),
    (list) => {
      const keys = new Set(list.split("\n").filter(Boolean));
      for (const key of settled) if (!keys.has(key)) settled.delete(key);
      const now = new Set([...keys].map((key) => key.split(" ")[0]));
      for (const [key, each] of [...followed]) {
        if (keys.has(key)) continue;
        release(key);
        if (each.on && !now.has(each.session)) fading.set(each.session, window.setTimeout(() => mark(each.session, false), FADE_MS));
      }
      for (const key of keys) {
        if (followed.has(key) || settled.has(key)) continue;
        const [session, , tab] = key.split(" ");
        follow(key, session, Number(tab));
      }
    },
    { immediate: true },
  );

  onBeforeUnmount(() => {
    for (const key of [...followed.keys()]) release(key);
    for (const timer of fading.values()) window.clearTimeout(timer);
    blockedSessions.value = new Set();
  });
}
