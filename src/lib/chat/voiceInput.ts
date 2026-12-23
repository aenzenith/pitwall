import { computed, onBeforeUnmount, onMounted, ref, watch, type Ref } from "vue";

import { language, t, type Key } from "../i18n";
import { composing, isLinux, isMac, keys } from "../platform";
import { api } from "../store";
import {
  cancelDownload,
  cancelTake,
  downloadModel,
  holdTake,
  HOLD_MS,
  isVoiceKey,
  megabytes,
  modelBytes,
  modelReady,
  onDownloaded,
  startTake,
  stopTake,
  takeTime,
  tapTake,
  useVoice,
  voice,
  type DownloadProblem,
  type TakeEnd,
  type VoiceModel,
  type VoiceProblem,
} from "./voice";
import { voiceDelayOf } from "./wire";

/*
 * A voice message's way in, the chat's composer's and Delta's bar's alike (SM2 + SM3 + SMK + SMD,
 * the user's word, 20 Nov; Delta's bar the same on 13 Dec: "ne özellik varsa aynısını"). Tapped,
 * the take ends by itself once the speaker is quiet; held, it ends when let go, and nothing goes
 * when it is let go away from the button or after Esc. The text lands in the field and, unless the
 * surface's settings say otherwise, goes after their wait (`voiceDelay`; none at all sends it at
 * once), shown as a ring on Send: a key, a click in the field or Send itself ends the wait, and Esc
 * takes the text back out. Without the model picked, the first press offers it on a card (SMK).
 */

/** What a surface's settings say of its voice messages: the chat's (Settings › Terminal ›
 * Sohbet), or Delta's (Settings › Asistan). The language spoken is the core's to read. Pitwall's
 * own models write a take down, never macOS's dictation (the user's word, 13 Dec). */
export type VoicePrefs = { voiceModel: VoiceModel; voiceSend: boolean; voiceDelay: number };

/** A notice's way out, a link at its end (the microphone's permission: the system's page). */
export type VoiceAction = { label: string; run: () => void };

export type VoiceHost = {
  /** The chat a take is for: a chat's id, or Delta's bar's (`DELTA_TAKE`). */
  chat: () => number;
  /** The mic is offered (the shortcut does nothing without it). */
  shown: () => boolean;
  disabled: () => boolean;
  prefs: () => VoicePrefs;
  /** The words whisper is given: the project's folder name. */
  prompt: () => string;
  field: Ref<HTMLElement | null>;
  mic: Ref<HTMLElement | null>;
  /** The keyboard is in this surface: the shortcut and Esc are its own then. */
  ours: () => boolean;
  /** What is typed for `chat`. */
  text: (chat: number) => string;
  /** A take's text (or the words before it, Esc in the wait) put in for `chat`: into the field
   * while the surface still shows that chat (`here`), else kept for it. */
  put: (chat: number, text: string, here: boolean) => void;
  /** The field's words go, as Send sends them. */
  send: () => void;
  say: (text: string, action?: VoiceAction | null) => void;
};

/** The speech model's card (SMK), as `VoiceModelCard` draws it. */
export type VoiceCard = {
  model: VoiceModel;
  download: { done: number; total: number } | null;
  /** Why the last fetch failed, in the card's words. */
  problem: Key | null;
  size: string;
  share: number;
  progress: string;
  fetch: () => void;
  close: () => void;
};

/** A hold let go this far (px) out of the mic's box goes for nothing. */
const CANCEL_REACH = 40;
const MODIFIERS = new Set(["Shift", "Meta", "Control", "Alt", "CapsLock", "Fn"]);
const DOWNLOAD_PROBLEMS: Record<DownloadProblem, Key> = {
  network: "chatInput.voice.download.network",
  http: "chatInput.voice.download.http",
  size: "chatInput.voice.download.size",
  hash: "chatInput.voice.download.size",
  write: "chatInput.voice.download.write",
};

function stop(event: KeyboardEvent, then?: () => void): void {
  event.preventDefault();
  event.stopPropagation();
  then?.();
}

/** The voice of a surface that holds a field, a mic and Send. Called in a component's setup. */
export function useVoiceInput(host: VoiceHost) {
  useVoice();
  let alive = true;

  const myTake = computed(() => (voice.take?.chat === host.chat() ? voice.take : null));
  const recording = computed(() => myTake.value?.phase === "recording");
  const writing = computed(() => myTake.value?.phase === "transcribing");
  const cancelArmed = computed(() => !!myTake.value?.cancelArmed);
  /** What the row's end can say: a tap ends on quiet, a hold when let go (for nothing once armed so).
   * All of them stand in one cell, the one in force seen, so the row keeps its width as it changes. */
  const rowHints = computed((): Key[] => [
    "chatInput.voice.endsOnQuiet",
    host.prefs().voiceSend ? "chatInput.voice.letGoSends" : "chatInput.voice.letGoWrites",
    "chatInput.voice.letGoCancels",
  ]);
  const rowHint = computed((): Key | null => {
    const take = myTake.value;
    if (!take) return null;
    if (take.cancelArmed) return "chatInput.voice.letGoCancels";
    if (take.how === "hold") return rowHints.value[1];
    return take.how === "tap" ? "chatInput.voice.endsOnQuiet" : null;
  });
  const micTitle = computed(() => (recording.value ? t("chatInput.voice.stop") : t("chatInput.voice.title", { keys: keys("mod+Shift+M") })));

  const tick = ref(Date.now());
  let ticking: ReturnType<typeof setInterval> | undefined;
  watch(recording, (on) => {
    clearInterval(ticking);
    if (!on) return;
    tick.value = Date.now();
    ticking = setInterval(() => (tick.value = Date.now()), 250);
  });
  const takeClock = computed(() => (myTake.value ? takeTime(tick.value - myTake.value.started) : ""));

  /* The model's card (SMK): offered at the first press without the model, fetched from it. */

  const cardOpen = ref(false);
  /** The model fetched from this card: a take starts once it is in. One fetched elsewhere (the
   * settings, another chat's card) starts none here. */
  let takeAfter = false;
  /** The model the card fetches: the one picked. */
  const cardModel = computed<VoiceModel>(() => host.prefs().voiceModel);

  function offerModel(): void {
    cardOpen.value = true;
    takeAfter = false;
  }

  function closeCard(): void {
    if (voice.download?.model === cardModel.value) cancelDownload();
    cardOpen.value = false;
    takeAfter = false;
  }

  const card = computed<VoiceCard | null>(() => {
    if (!cardOpen.value) return null;
    const model = cardModel.value;
    const download = voice.download?.model === model ? voice.download : null;
    const failed = voice.downloadFailed?.model === model ? voice.downloadFailed.problem : null;
    return {
      model,
      download,
      problem: failed ? DOWNLOAD_PROBLEMS[failed] : null,
      size: megabytes(modelBytes(model), language.value),
      share: download?.total ? Math.min(1, download.done / download.total) : 0,
      progress: download ? t("chatInput.voice.card.progress", { done: megabytes(download.done, language.value), total: megabytes(download.total, language.value) }) : "",
      fetch: () => {
        takeAfter = true;
        // Refused (another model's fetch goes): nothing starts from here.
        void downloadModel(model).then(() => {
          if (voice.download?.model !== model) takeAfter = false;
        });
      },
      close: closeCard,
    };
  });

  const offDownloaded = onDownloaded((model, ok) => {
    if (!cardOpen.value || model !== cardModel.value) return;
    // A fetch that failed starts no take, nor does a later one made elsewhere.
    if (!ok) {
      takeAfter = false;
      return;
    }
    cardOpen.value = false;
    if (takeAfter && alive && host.shown()) begin("tap");
    takeAfter = false;
  });

  /* A take. */

  /** The press under way: the mic's (the pointer's) or the shortcut's (`key`). */
  let press: { id: string; at: number; key: boolean; timer: ReturnType<typeof setTimeout> } | null = null;

  /** Starts a take for the surface's chat; a press is followed until it is let go. */
  function begin(how: "press" | "tap", key = false): void {
    if (host.disabled()) return;
    if (!modelReady(host.prefs().voiceModel)) return offerModel();
    stopCountdown(false);
    // The keyboard stays in the surface, so Esc and the shortcut reach the take.
    host.field.value?.focus();
    const chat = host.chat();
    void startTake(chat, how, language.value, host.prompt(), (end) => took(chat, end)).then((word) => word && unstarted(word));
    const id = voice.take?.chat === chat ? voice.take.id : null;
    if (how !== "press" || !id) return;
    press = { id, at: Date.now(), key, timer: setTimeout(() => holdTake(id), HOLD_MS) };
  }

  /** The press ends: a tap goes on by itself, a hold is stopped, or cancelled when it was armed so. */
  function letGo(): void {
    if (!press) return;
    const { id, at, timer } = press;
    press = null;
    clearTimeout(timer);
    const take = voice.take;
    if (take?.id !== id || take.phase !== "recording") return;
    if (take.cancelArmed) cancelTake(id);
    else if (take.how === "press" && Date.now() - at < HOLD_MS) tapTake(id);
    else stopTake(id);
  }

  /** The press is lost to the system (its permission question took the window): the take goes on by itself. */
  function pressLost(): void {
    if (!press) return;
    const { id, timer } = press;
    press = null;
    clearTimeout(timer);
    tapTake(id);
  }

  function micDown(event: PointerEvent): void {
    if (event.button !== 0 || host.disabled()) return;
    // The field keeps the keyboard.
    event.preventDefault();
    const take = myTake.value;
    if (take) {
      if (take.phase === "recording" && !press) stopTake(take.id);
      return;
    }
    if (press) return;
    try {
      host.mic.value?.setPointerCapture(event.pointerId);
    } catch {
      // A pointer the page doesn't know: the press is followed all the same.
    }
    begin("press");
  }

  function micMove(event: PointerEvent): void {
    const take = myTake.value;
    if (!press || press.key || take?.id !== press.id || take.how !== "hold") return;
    const edge = host.mic.value?.getBoundingClientRect();
    if (!edge) return;
    take.cancelArmed =
      event.clientX < edge.left - CANCEL_REACH || event.clientX > edge.right + CANCEL_REACH || event.clientY < edge.top - CANCEL_REACH || event.clientY > edge.bottom + CANCEL_REACH;
  }

  function micUp(): void {
    if (press && !press.key) letGo();
  }

  function micCancelled(): void {
    if (!press || press.key) return;
    const { id, timer } = press;
    press = null;
    clearTimeout(timer);
    cancelTake(id);
  }

  /** Return or Space on the mic: a tap. */
  function micKey(): void {
    const take = myTake.value;
    if (take) {
      if (take.phase === "recording") stopTake(take.id);
    } else begin("tap");
  }

  // On the window and before anyone else: the shortcut works from anywhere in the surface, and Esc
  // ends a take before it would do anything else there (stop Claude's turn, put Delta's talk away).
  function onWindowKey(event: KeyboardEvent): void {
    if (composing(event)) return;
    if (isVoiceKey(event, isMac)) {
      if (!host.ours()) return;
      stop(event);
      if (event.repeat || press || !host.shown()) return;
      const take = myTake.value;
      if (take) {
        if (take.phase === "recording") stopTake(take.id);
        return;
      }
      begin("press", true);
      return;
    }
    if (!host.ours()) return;
    if (event.key === "Escape") {
      const take = myTake.value;
      if (take) {
        stop(event);
        // Held, it is let go for nothing; tapped or being written down, it ends now.
        if (press?.id === take.id) take.cancelArmed = true;
        else cancelTake(take.id);
        return;
      }
      if (countdown.value) stop(event, () => stopCountdown(true));
      return;
    }
    if (countdown.value && !MODIFIERS.has(event.key)) stopCountdown(false);
  }

  // The shortcut held: let go when any of its keys is (⌘ held, macOS sends no key up for M).
  function onWindowKeyUp(event: KeyboardEvent): void {
    if (press?.key && (event.code === "KeyM" || MODIFIERS.has(event.key))) letGo();
  }

  /* What a take came to. */

  function took(chat: number, end: TakeEnd): void {
    const here = alive && chat === host.chat();
    if (end.kind === "text") return placeText(chat, end.text, end.limit, here);
    if (!here) return;
    if (end.kind === "empty") host.say(t("chatInput.voice.nothing"));
    else if (end.kind === "failed") failed(end.problem);
  }

  /** The text after what is typed; it waits a moment and goes, unless the settings keep it in the field. */
  function placeText(chat: number, text: string, limit: boolean, here: boolean): void {
    const before = host.text(chat);
    const joined = before.trim() ? `${before.trimEnd()} ${text}` : text;
    host.put(chat, joined, here);
    if (!here) return;
    host.field.value?.focus();
    if (limit) host.say(t("chatInput.voice.limit"));
    const prefs = host.prefs();
    if (!prefs.voiceSend || host.disabled()) return;
    const wait = voiceDelayOf(prefs.voiceDelay);
    if (wait) startCountdown(before, wait);
    else host.send();
  }

  function failed(problem: VoiceProblem): void {
    if (problem === "missing") return offerModel();
    if (problem === "noDevice") return host.say(t("chatInput.voice.noDevice"));
    if (problem === "failed") return host.say(t("chatInput.voice.failed"));
    if (isLinux) return host.say(t("chatInput.voice.micFailed"));
    host.say(t("chatInput.voice.denied"), { label: t(isMac ? "chatInput.voice.privacy" : "chatInput.voice.privacy.windows"), run: () => void api.voicePrivacy() });
  }

  function unstarted(word: string): void {
    if (word === "missing") offerModel();
    else if (word === "unsupported") host.say(t("chatInput.voice.unsupported"));
    else host.say(t("chatInput.voice.failed"));
  }

  /* The moment in the field (SM3). */

  /** Counting down to the send (`ms` long from `from`, the epoch milliseconds it began: the kit's
   * light round Send, `data-trace`, or the ring's turn without it), with the text as it was before
   * the take (Esc puts it back). */
  const countdown = ref<{ before: string; ms: number; from: number } | null>(null);
  let countdownTimer: ReturnType<typeof setTimeout> | undefined;

  function startCountdown(before: string, ms: number): void {
    clearTimeout(countdownTimer);
    countdown.value = { before, ms, from: Date.now() };
    countdownTimer = setTimeout(() => {
      countdown.value = null;
      host.send();
    }, ms);
  }

  function stopCountdown(revert: boolean): void {
    if (!countdown.value) return;
    clearTimeout(countdownTimer);
    if (revert) host.put(host.chat(), countdown.value.before, true);
    countdown.value = null;
  }

  /** A take or a press left behind when the surface shows another chat or goes. */
  function leave(chat: number): void {
    stopCountdown(false);
    if (press) {
      clearTimeout(press.timer);
      cancelTake(press.id);
      press = null;
    }
    const take = voice.take;
    if (take?.chat === chat && take.phase === "recording") cancelTake(take.id);
    cardOpen.value = false;
    takeAfter = false;
  }

  watch(
    () => host.chat(),
    (_, before) => leave(before),
  );

  onMounted(() => {
    window.addEventListener("keydown", onWindowKey, true);
    window.addEventListener("keyup", onWindowKeyUp, true);
    window.addEventListener("blur", pressLost);
  });

  onBeforeUnmount(() => {
    alive = false;
    leave(host.chat());
    offDownloaded();
    clearInterval(ticking);
    window.removeEventListener("keydown", onWindowKey, true);
    window.removeEventListener("keyup", onWindowKeyUp, true);
    window.removeEventListener("blur", pressLost);
  });

  return {
    myTake,
    recording,
    writing,
    cancelArmed,
    rowHints,
    rowHint,
    micTitle,
    takeClock,
    card,
    countdown,
    stopCountdown,
    leave,
    micDown,
    micMove,
    micUp,
    micCancelled,
    micKey,
  };
}
