// "Seni bekleyenler" (the user's pick, 14 Dec): what waits on the user now, one row each, drawn
// from what the window holds already (the Overview's radio, the checkpoint, the laps, the snapshot's
// meetings and mail counts) and never from Delta's words, so every row goes where its own click on
// the Overview goes and the list stays live. Nothing is read or kept for it: the page's memory.

import { computed } from "vue";

import type Icon from "../../components/Icon.vue";
import { assistantSettings } from "../../lib/assistant";
import { codes, isHidden, isRed, pageAsked, runCall } from "../../lib/checkpoint";
import { agentKey } from "../../lib/format";
import { t } from "../../lib/i18n";
import { asks as chatAsks, gchatFresh, gchatOn, openChat } from "../../lib/gchat/store";
import { mailOn, mailSummary } from "../../lib/mail";
import { join, meetings, SERVICE_NAMES } from "../../lib/meetings";
import { lapList, radio, unreadRun, type RadioItem } from "../../lib/overview";
import { api, now, sessions, snapshot } from "../../lib/store";
import { answer, answersHere, fly, lapOpen, review, selectLane, showCrash } from "../overview/acts";

type IconName = InstanceType<typeof Icon>["$props"]["name"];

export type WaitTone = "warn" | "bad" | "ok" | "muted";

export type WaitRow = {
  key: string;
  icon: IconName;
  tone: WaitTone;
  /** The project's name, or the place it is of (Posta, the calendar). */
  place: string;
  what: string;
  /** What it is about, fainter: a session's name, a card's title, a tool, an error. */
  sub: string;
  /** Since when it waits (ms); a meeting's start, ahead, in `ahead`. */
  at: number | null;
  ahead: number | null;
  /** What the click does, in a word or two, on the row picked. */
  verb: string;
  /** Its click opens over the Overview (a call, a lane): the window turns to it first. */
  overview: boolean;
  go: () => void;
  /** A meeting's "Katıl": what its word alone does, the row's click only showing it on the road. */
  join?: () => void;
};

/** A meeting this close, or under way, waits on the user. */
const MEETING_AHEAD_MS = 60 * 60_000;

/** The order the rows come in: what blocks an agent first, what can wait last. */
const RANK = { ask: 0, crash: 1, red: 2, lapWait: 3, finished: 4, review: 5, pr: 6, held: 7, lapFailed: 8, meeting: 9, mail: 10, gchat: 11 } as const;

/** A session's name, where the sessions page has it. */
function titleOf(session: string | null): string {
  if (!session) return "";
  return (sessions.value?.sessions ?? []).find((row) => row.id === session)?.title ?? "";
}

function fromRadio(item: RadioItem): { rank: number; row: WaitRow } {
  const place = item.lane.name;
  if (item.kind === "crash") {
    return {
      rank: RANK.crash,
      row: { key: item.key, icon: "server", tone: "bad", place, what: t("assistant.waiting.crash"), sub: item.lane.project.issue?.text ?? "", at: item.at, ahead: null, verb: t("assistant.waiting.go.output"), overview: false, go: () => showCrash(item.lane.path) },
    };
  }
  if (item.kind === "review") {
    const card = item.card;
    return {
      rank: RANK.review,
      row: { key: item.key, icon: "board", tone: "muted", place, what: t("assistant.waiting.review"), sub: card.title, at: item.at, ahead: null, verb: t("assistant.waiting.go.review"), overview: true, go: () => review(card) },
    };
  }
  if (item.kind === "held") {
    const path = item.lane.path;
    return {
      rank: RANK.held,
      row: { key: item.key, icon: "terminal", tone: "warn", place, what: t("assistant.waiting.held"), sub: item.command.name, at: item.at, ahead: null, verb: t("assistant.waiting.go.show"), overview: true, go: () => selectLane(path) },
    };
  }
  // A session: a permission, a question, a turn over and not looked at.
  const agent = item.agent;
  const finished = item.kind === "finished";
  const what = item.kind === "permission" ? "assistant.waiting.permission" : item.kind === "asking" ? "assistant.waiting.asking" : "assistant.waiting.finished";
  const sub = [item.kind === "permission" ? agent.tool : null, titleOf(agent.session)].filter(Boolean).join(" · ");
  return {
    rank: finished ? RANK.finished : RANK.ask,
    row: {
      key: item.key,
      icon: item.kind === "permission" ? "shield" : item.kind === "asking" ? "chat" : "check",
      tone: finished ? "ok" : "warn",
      place,
      what: t(agentKey(what, agent.agent)),
      sub,
      at: item.at,
      ahead: null,
      verb: t(finished ? "assistant.waiting.go.read" : "assistant.waiting.go.answer"),
      overview: answersHere(agent),
      go: () => answer(item),
    },
  };
}

/** Everything that waits on the user, most pressing first. */
export const waitingRows = computed<WaitRow[]>(() => {
  const snap = snapshot.value;
  const projects = snap?.projects ?? [];
  const nameOf = (path: string) => projects.find((project) => project.path === path)?.name ?? null;
  const out: Array<{ rank: number; at: number; row: WaitRow }> = [];
  const add = (rank: number, row: WaitRow) => out.push({ rank, at: row.ahead ?? row.at ?? Infinity, row });

  for (const item of radio.value) {
    const { rank, row } = fromRadio(item);
    add(rank, row);
  }

  // The checkpoint: a red run the user didn't hide (the run's call over the Overview), and each
  // review asked of the user (its page in the browser).
  for (const code of codes.value) {
    const place = nameOf(code.path);
    if (!place) continue;
    const run = code.run;
    if (run && isRed(run) && !isHidden(code)) {
      const path = code.path;
      add(RANK.red, {
        key: `red:${path}`,
        icon: "pulse",
        tone: "bad",
        place,
        what: t(run.state === "nostart" ? "assistant.waiting.nostart" : "assistant.waiting.red"),
        sub: run.label,
        at: run.ended ?? run.started,
        ahead: null,
        verb: t("assistant.waiting.go.run"),
        overview: true,
        go: () => (runCall.value = path),
      });
    }
    for (const ask of code.asks) {
      const path = code.path;
      add(RANK.pr, {
        key: `pr:${path}:${ask.id}`,
        icon: "pull-request",
        tone: "muted",
        place,
        what: t("assistant.waiting.pr"),
        sub: `#${ask.id} ${ask.title}`,
        at: ask.at,
        ahead: null,
        verb: t("assistant.waiting.go.pr"),
        overview: false,
        go: () => void api.hostsOpen(path, "ask", ask.id).catch(() => undefined),
      });
    }
  }

  // The laps: a run that waits on a permission or a question, and a failed one not looked at.
  for (const lap of lapList.value) {
    const place = lap.project ?? lap.folder;
    const id = lap.id;
    const running = lap.running;
    if (running && (running.permission || running.asking)) {
      add(RANK.lapWait, {
        key: `lap:${id}:${running.run}`,
        icon: "laps",
        tone: "warn",
        place,
        what: t("assistant.waiting.lapWait"),
        sub: [lap.name, running.permission].filter(Boolean).join(" · "),
        at: running.startedAt,
        ahead: null,
        verb: t("assistant.waiting.go.answer"),
        overview: true,
        go: () => lapOpen(id),
      });
      continue;
    }
    // The newest result not looked at, as the road keeps it: a run skipped after it hides nothing.
    const last = unreadRun(lap);
    if (!running && last?.result === "failed") {
      add(RANK.lapFailed, {
        key: `lapf:${id}:${last.id}`,
        icon: "laps",
        tone: "bad",
        place,
        what: t("assistant.waiting.lapFailed"),
        sub: lap.name,
        at: last.due,
        ahead: null,
        verb: t("assistant.waiting.go.open"),
        overview: true,
        go: () => lapOpen(id),
      });
    }
  }

  // The calendar and the mail, only while Delta may read them (Settings › Asistan), as promised
  // there; what is shown comes from the snapshot all the same (the Overview's chip and road).
  const reads = assistantSettings.value.reads;
  if (reads?.calendar) {
    for (const meeting of meetings.value) {
      if (meeting.start - now.value > MEETING_AHEAD_MS) continue;
      const id = meeting.id;
      add(RANK.meeting, {
        key: `meet:${id}`,
        icon: "calendar",
        tone: meeting.start <= now.value ? "warn" : "muted",
        place: t("calendar.name"),
        what: meeting.title,
        sub: SERVICE_NAMES[meeting.service],
        at: null,
        ahead: meeting.start,
        verb: t("assistant.waiting.go.join"),
        overview: true,
        go: () => fly(`meet:${id}`),
        join: () => join(id),
      });
    }
  }
  const fresh = mailSummary.value?.fresh ?? 0;
  if (reads?.mail && mailOn.value && fresh > 0) {
    add(RANK.mail, {
      key: "mail",
      icon: "mail",
      tone: "muted",
      place: t("mail.nav"),
      what: t("mail.fresh", { count: fresh }),
      sub: "",
      at: null,
      ahead: null,
      verb: t("assistant.waiting.go.mail"),
      overview: false,
      go: () => (pageAsked.value = "mail"),
    });
  }

  // An agent's message that waits for a yes is the user's to answer whatever Delta may read.
  if (gchatOn.value && chatAsks.value.length) {
    const first = chatAsks.value[0];
    add(RANK.ask, {
      key: `gchat:${first.id}`,
      icon: "chat",
      tone: "warn",
      place: t("gchat.page"),
      what: t("gchat.ask.count", { count: chatAsks.value.length }),
      sub: first.title,
      at: null,
      ahead: null,
      verb: t("assistant.waiting.go.open"),
      overview: false,
      go: () => openChat(first.space),
    });
  }
  if (reads?.gchat && gchatOn.value && gchatFresh.value > 0) {
    add(RANK.gchat, {
      key: "gchat",
      icon: "chat",
      tone: "muted",
      place: t("gchat.page"),
      what: t("gchat.fresh", { count: gchatFresh.value }),
      sub: "",
      at: null,
      ahead: null,
      verb: t("assistant.waiting.go.open"),
      overview: false,
      go: () => (pageAsked.value = "gchat"),
    });
  }

  out.sort((a, b) => a.rank - b.rank || a.at - b.at);
  return out.map((each) => each.row);
});

/** How long it has waited, or how soon it comes: "25 s", "3 min", "1 h 05 min", "in 25 min". */
export function waitAge(row: WaitRow, at: number): string {
  if (row.ahead !== null) {
    const ms = row.ahead - at;
    return ms <= 0 ? t("assistant.waiting.now") : t("assistant.waiting.in", { time: span(ms) });
  }
  return row.at === null ? "" : span(at - row.at);
}

function span(ms: number): string {
  const sec = Math.max(0, Math.round(ms / 1000));
  if (sec < 60) return t("assistant.watch.sec", { sec });
  const minutes = Math.round(sec / 60);
  if (minutes < 60) return t("time.durationMinutes", { minutes });
  return t("time.duration", { hours: Math.floor(minutes / 60), minutes: String(minutes % 60).padStart(2, "0") });
}
