<script setup lang="ts">
import { getVersion } from "@tauri-apps/api/app";
import { computed, defineComponent, h, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";

import ClaudeLogo from "../components/ClaudeLogo.vue";
import Icon from "../components/Icon.vue";
import PitwallGlyph from "../components/PitwallGlyph.vue";
import Rich from "../components/Rich.vue";
import Spinner from "../components/Spinner.vue";
import ThemeSwitch from "../components/ThemeSwitch.vue";
import { askLoginEnds } from "../lib/accounts";
import { useBackdropClose } from "../lib/dialog";
import { KIT } from "../lib/hud/kit";
import { clock } from "../lib/day";
import KitSelect, { type KitOption } from "../components/KitSelect.vue";
import { DELTA_OUTLINE } from "../lib/deltaFace";
import { chatSettings } from "../lib/chat/open";
import { agentKey, agentsKey, agentsTab, ago, agoDays, editorName, guideUrl, megabytes, shortcutLabel, updateError } from "../lib/format";
import { LANGUAGES, languageName, t, type Key } from "../lib/i18n";
import { OPEN_LABELS, OPEN_TARGETS, type OpenFrom } from "../lib/open";
import { desk, deskGivesKeys, shortcutShown, useDesk } from "../lib/desk";
import { isLinux, isMac, isWindows, keys, shortcutModifiers } from "../lib/platform";
import { FUEL_IN_BAR } from "../lib/barWords";
import { dropRecording, recordingEnded, recordingStarts } from "../lib/shortcutRecording";
import { canvasHost } from "../lib/invoke";
import { api, now, snapshot, update } from "../lib/store";
import { tabKey } from "../lib/tabs";
import { IDLES, motionIn } from "../lib/night/rest";
import { groundIn, resolveLook } from "../lib/theme";
import { DOUBLE_CLICKS, doubleClickAgent, readTerminal, type DoubleClick, type TerminalSettings } from "../lib/terminalSettings";
import { agentCan, agentOn, agents } from "../lib/agents";
import type { Agent, AgentDetail, ExtensionStatus, Ground, Look, OpenTarget, RoadMotion, SessionsAtQuit, Settings, Theme } from "../lib/types";
import BackupSection from "./backup/BackupSection.vue";
import NotificationsPage from "./settings/NotificationsPage.vue";
import AccountsSection from "./settings/AccountsSection.vue";
import AssistantPart from "./settings/AssistantPart.vue";
import AgentHead from "./settings/AgentHead.vue";
import AgentList from "./settings/AgentList.vue";
import CodexDetail from "./settings/CodexDetail.vue";
import AntigravityDetail from "./settings/AntigravityDetail.vue";
import ChatSection from "./settings/ChatSection.vue";
import CliSection from "./settings/CliSection.vue";
import FlagSection from "./settings/FlagSection.vue";
import PhoneDoorPart from "./settings/PhoneDoorPart.vue";
import RadioSection from "./settings/RadioSection.vue";
import TowerSection from "./settings/TowerSection.vue";
import WaitingShortcut from "./settings/WaitingShortcut.vue";
import MissingProjects from "./backup/MissingProjects.vue";
import IntegrationList from "./settings/IntegrationList.vue";
import ClickUpPart from "./settings/ClickUpPart.vue";
import ClickUpMark from "./settings/ClickUpMark.vue";
import CalendarMark from "./settings/CalendarMark.vue";
import CalendarPart from "./settings/CalendarPart.vue";
import MailPart from "./settings/MailPart.vue";
import GoogleChatPart from "./settings/GoogleChatPart.vue";
import CodeHostPart from "./settings/CodeHostPart.vue";
import HostMark from "./settings/HostMark.vue";
import { clickupConnecting, clickupOn, clickupView, forgetClickUpLists } from "../lib/clickup";
import { HOST_NAMES, bitbucketConnecting, hostsView, loadHostsView } from "../lib/checkpoint";
import { calendarAsking, calendarSettings, calendarView, loadCalendarView } from "../lib/calendar";
import type { IntegrationRow } from "../lib/integrations";
import { turnIntegration } from "../lib/integrationSwitch";
import { gchatOn, gchatSettings, gchatSettingsAsked, loadView as loadGchatView, view as gchatView } from "../lib/gchat/store";
import { loadMailView, mailOn, mailSettings, mailSettingsAsked, mailView, needsUser } from "../lib/mail";

type Tab = "phone" | "general" | "appearance" | "projects" | "servers" | "editor" | "terminal" | "files" | "claude" | "assistant" | "integrations" | "notifications" | "about";

/** `startTab`: the tab it opens on (the Sessions page's "Add hook" opens Claude's); `startPart`: a
 * part of it scrolled to the top (the first run's phone row asks for the phone's, the Fuel page's
 * account panel for the accounts', with the add dialog open for `addAccount`); `startAgent`: with
 * the tab Agents, the agent whose part it shows (Claude's unless said). `openSetup`: the first
 * run's steps are asked for again; `openWhatsNew`: this version's notes. */
const props = defineProps<{ startTab?: Tab; startPart?: "phone" | "accounts" | "addAccount"; startAgent?: Agent }>();
const emit = defineEmits<{ close: []; openUpdate: []; openSetup: []; openWhatsNew: [] }>();

/** Settings › Agents (lib/format `agentsTab`): until another agent shows, the tab is Claude's as it
 * always was, and nothing else of the agents shows. */

/** Each tab with its icon; Claude's is Claude's mark, in the same colour as the others, and the
 * Agents tab's a pinned chip. */
const tabs = computed<Array<{ id: Tab; label: Key; icon: "settings" | "monitor" | "grid" | "server" | "editor" | "terminal" | "files" | "claude" | "agents" | "delta" | "link" | "phone" | "bell" }>>(() => [
  { id: "general", label: "settings.general", icon: "settings" },
  { id: "appearance", label: "settings.appearance", icon: "monitor" },
  { id: "projects", label: "common.projects", icon: "grid" },
  { id: "servers", label: "settings.servers", icon: "server" },
  { id: "editor", label: "settings.editor", icon: "editor" },
  agentsTab.value ? { id: "claude", label: "settings.agents", icon: "agents" } : { id: "claude", label: "settings.claude", icon: "claude" },
  // Delta, Pitwall's assistant (settings/AssistantPart), right after the agents it runs as.
  { id: "assistant", label: "settings.assistant", icon: "delta" },
  { id: "integrations", label: "settings.integrations", icon: "link" },
  { id: "terminal", label: "settings.terminal", icon: "terminal" },
  { id: "files", label: "settings.files", icon: "files" },
  { id: "phone", label: "phoneDoor.title", icon: "phone" },
  { id: "notifications", label: "settings.notifications", icon: "bell" },
]);

/** Pitwall's sounds (src-tauri/sounds). */
const soundOptions: Array<{ id: string; label: Key }> = [
  { id: "boxbox", label: "sound.boxbox" },
  { id: "limiter", label: "sound.limiter" },
  { id: "purple", label: "sound.purple" },
  { id: "lightsout", label: "sound.lightsout" },
  { id: "yellowflag", label: "sound.yellowflag" },
  { id: "wheelgun", label: "sound.wheelgun" },
  { id: "pitboard", label: "sound.pitboard" },
  { id: "radio", label: "sound.radio" },
  { id: "lights", label: "sound.lights" },
  { id: "chime", label: "sound.chime" },
  { id: "envelope", label: "sound.envelope" },
  { id: "droplet", label: "sound.droplet" },
  { id: "kalimba", label: "sound.kalimba" },
  { id: "knock", label: "sound.knock" },
];

/** What can make a sound; Claude's come with its notifications. */
const soundEvents: Array<{ id: keyof Settings["sounds"]; label: Key; claude: boolean }> = [
  { id: "claudeFinished", label: "sound.event.claudeFinished", claude: true },
  { id: "claudeAsking", label: "sound.event.claudeAsking", claude: true },
  { id: "serverCrashed", label: "sound.event.serverCrashed", claude: false },
  { id: "serverReady", label: "sound.event.serverReady", claude: false },
  { id: "commandDone", label: "sound.event.commandDone", claude: false },
  { id: "mailNew", label: "sound.event.mailNew", claude: false },
  { id: "chatMessage", label: "sound.event.chatMessage", claude: false },
];
/** The sounds offered: Posta's and Google Chat's while they are on. */
const shownSounds = computed(() => soundEvents.filter((event) => (event.id !== "mailNew" || mailOn.value) && (event.id !== "chatMessage" || gchatOn.value)));

/** The sounds the user added, as the core lists them now. */
const customSounds = computed(() => snapshot.value?.settings.customSounds ?? []);
/** An event's last choice, "Add a sound file…": no sound of its own. */
const ADD_SOUND = "add-sound-file";
const soundAdding = ref(false);
const soundError = ref("");

function soundName(id: string): string {
  const custom = customSounds.value.find((sound) => sound.id === id);
  if (custom) return custom.name;
  return t(soundOptions.find((sound) => sound.id === id)?.label ?? "sound.none");
}

/** What an event may play: nothing, Pitwall's sounds, the user's own, or another file to add. */
const soundPicks = computed<KitOption[]>(() => [
  { value: "", label: t("sound.none") },
  ...soundOptions.map((sound) => ({ value: sound.id, label: t(sound.label) })),
  ...customSounds.value.map((sound) => ({ value: sound.id, label: sound.name, group: t("settings.customSounds") })),
  { value: ADD_SOUND, label: t("settings.customSoundAdd"), disabled: soundAdding.value },
]);

/** An event's sound picked: it plays, and is saved. "Add a sound file…" opens the system's dialog
 *  and, once a file is added, gives it to the event. */
function pickSound(event: keyof Settings["sounds"], id: string): void {
  if (id === ADD_SOUND) {
    void addCustomSound(event);
    return;
  }
  form.sounds[event] = id;
  void api.playSound(id);
  void save();
}

async function addCustomSound(event?: keyof Settings["sounds"]): Promise<void> {
  if (soundAdding.value) return;
  soundAdding.value = true;
  soundError.value = "";
  try {
    const sound = await api.pickCustomSound();
    if (!sound) return;
    if (event) {
      form.sounds[event] = sound.id;
      await save();
    }
    void api.playSound(sound.id);
  } catch (reason) {
    soundError.value = String(reason);
  } finally {
    soundAdding.value = false;
  }
}

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);
/** The tab picked on the rail; its light glides there at once. */
const tab = ref<Tab>(props.startTab ?? "general");
// Asked for another tab while it is open (the popover's "Quiet hours…"): that one comes up.
watch(
  () => props.startTab,
  (asked) => {
    if (asked) tab.value = asked;
  },
);
/** The rail top to bottom: the sections, then About. */
const railOrder: Tab[] = [...tabs.value.map((section) => section.id), "about"];

/** ↑/↓ (or ←/→), Home and End move along the rail. */
function onRailKey(event: KeyboardEvent, id: Tab): void {
  const next = tabKey(event, railOrder.length, railOrder.indexOf(id));
  if (next !== null) tab.value = railOrder[next];
}

/** The tab's room: a long tab (General) scrolls in it, and each tab opens at its top. */
const body = ref<HTMLFormElement | null>(null);

/* ---------- the sheet turning over to the next tab (the canvas's win/settings.js: go) ---------- */

/** The tab the sheet shows: the one picked, from the moment the sheet stands edge on. A new pick
 * turns the sheet over its middle (KIT.fold, the kit's own 0.38 s): the old tab fades as it turns
 * and the new one is put in at the half, at its top. A pick made while it turns is shown at the
 * half when it came before it, else by a turn of its own once this one ends. The tabs are only
 * hidden, never made anew: what is typed, opened or asked in one stays as it was. Reduced motion
 * (the kit's `still`) shows the new tab at once. */
const shown = ref<Tab>(tab.value);
const sheet = ref<HTMLElement | null>(null);
let turning = false;
let alive = true;

/** Turns `el` over to the face `swap` puts in; `done` once it lies flat again. Without the kit (or
 * with it held still) the face comes in at once; a turn the kit never ends is ended a moment late. */
function turnOver(el: HTMLElement | null, swap: () => void, done: () => void, dur?: number): void {
  if (!el || !KIT.started) {
    swap();
    done();
    return;
  }
  let swapped = false;
  let over = false;
  const put = (): void => {
    if (swapped) return;
    swapped = true;
    swap();
  };
  const end = (): void => {
    if (over) return;
    over = true;
    clearTimeout(late);
    put();
    done();
  };
  const late = setTimeout(end, ((dur ?? 0.38) + 0.6) * 1000);
  KIT.fold(el, put, { dur, done: end });
}

function showTab(): void {
  shown.value = tab.value;
  void nextTick(() => {
    if (body.value) body.value.scrollTop = 0;
  });
}

function turnTab(): void {
  if (turning || !alive || tab.value === shown.value) return;
  turning = true;
  turnOver(sheet.value, showTab, () => {
    turning = false;
    turnTab();
  });
}
watch(tab, turnTab);
// The tabs are only hidden: a shortcut being recorded in one would go on taking every key.
watch(tab, dropRecording);

/* ---------- the projects folder ---------- */

/** Another projects folder, or none, closes the tabs open in the old one (core/root.rs:
 * `root_left`): with some open, the field asks first, and the same button again goes on. */
const rootAsk = ref<"pick" | "clear" | null>(null);
const rootTabs = computed(() => snapshot.value?.root?.terminals.length ?? 0);

function changeProjectsDir(how: "pick" | "clear"): void {
  if (rootTabs.value && rootAsk.value !== how) {
    rootAsk.value = how;
    return;
  }
  rootAsk.value = null;
  void (how === "pick" ? api.pickProjectsDir() : api.clearProjectsDir());
}
onBeforeUnmount(() => (alive = false));
// ClickUp's lists, read once while Settings was open (ClickUpPart), go with it.
onBeforeUnmount(forgetClickUpLists);

/* ---------- Agents ---------- */

/** The agent whose part shows, beside the list. */
const agentPicked = ref<Agent>(props.startAgent ?? "claude");
watch(
  () => props.startAgent,
  (asked) => {
    if (asked) agentPicked.value = asked;
  },
);
const codexInfo = computed(() => agents.value.find((info) => info.id === "codex") ?? null);
/** The agent whose part the pane shows: the one picked, from the moment the pane stands edge on
 * (the canvas's foldPart: the pane turns over, 0.34 s, its new part at its top). */
const agentShown = ref<Agent>(agentPicked.value);
const agentPane = ref<HTMLElement | null>(null);
/** The part's room: it scrolls by itself in the pane. */
const agentRoom = ref<HTMLElement | null>(null);
let agentTurning = false;

function showAgent(): void {
  agentShown.value = agentPicked.value;
  void nextTick(() => {
    if (agentRoom.value) agentRoom.value.scrollTop = 0;
  });
}

function turnAgent(): void {
  if (agentTurning || !alive || agentPicked.value === agentShown.value) return;
  // Not on the sheet: nothing to see turn.
  if (shown.value !== "claude" || !agentsTab.value) {
    showAgent();
    return;
  }
  agentTurning = true;
  turnOver(
    agentPane.value,
    showAgent,
    () => {
      agentTurning = false;
      turnAgent();
    },
    0.34,
  );
}
watch(agentPicked, turnAgent);
/** The Agents tab shows the list and one agent's part, which scrolls by itself; so does Integrations. */
const split = computed(() => (shown.value === "claude" && agentsTab.value) || shown.value === "integrations");

/** Settings › Integrations: the integration whose part shows (Posta's or Google Chat's when its
 * page asked). */
const integration = ref(gchatSettingsAsked.value ? "gchat" : mailSettingsAsked.value ? "mail" : "clickup");
mailSettingsAsked.value = false;
gchatSettingsAsked.value = false;
/** ClickUp's row: how it stands, and its switch once a token is kept. */
const clickupRow = computed<IntegrationRow>(() => {
  const connected = !!clickupView.value?.connected;
  const on = clickupOn(snapshot.value);
  const refused = !!snapshot.value?.clickup?.refused;
  let line = t("clickup.state.none");
  if (clickupConnecting.value) line = t("clickup.state.checking");
  else if (connected && !on) line = t("clickup.state.off");
  else if (connected && refused) line = t("clickup.state.refused");
  else if (connected) line = clickupView.value?.user ?? "";
  return {
    id: "clickup",
    name: t("clickup.name"),
    mark: ClickUpMark,
    line,
    warn: connected && on && refused && !clickupConnecting.value,
    faded: connected && !on,
    on: connected ? on : null,
  };
});
/** The calendar's row (macOS only so far): how it stands, and its switch once macOS lets Pitwall
 * read the calendars (the first time, its part's button has macOS ask), or while it is on. */
const calendarRow = computed<IntegrationRow>(() => {
  const own = calendarSettings.value;
  const access = calendarView.value?.access ?? null;
  const allowed = access === "allowed";
  let line = t("calendar.state.none");
  if (calendarAsking.value) line = t("calendar.state.asking");
  else if (own.on && access !== null && !allowed) line = t("calendar.state.denied");
  else if (own.on) line = own.calendars?.length ? t("calendar.state.some", { count: own.calendars.length }) : t("calendar.state.all");
  else if (allowed) line = t("calendar.state.off");
  return {
    id: "calendar",
    name: t("calendar.name"),
    mark: CalendarMark,
    line,
    warn: own.on && access !== null && !allowed,
    faded: !own.on,
    on: allowed || own.on ? own.on : null,
  };
});
// The calendar's row says how macOS stands on it: asked as the tab shows.
watch(
  () => shown.value === "integrations",
  (seen) => {
    if (seen) void loadCalendarView();
  },
  { immediate: true },
);
/** Posta's row: how its accounts stand, and its switch. */
const MailMark = defineComponent({ props: { size: Number }, setup: (props) => () => h(Icon, { name: "mail", size: props.size }) });
const mailRow = computed<IntegrationRow>(() => {
  const own = mailSettings.value;
  const accounts = mailView.value?.accounts ?? [];
  const missing = accounts.filter((account) => account.on && needsUser(account.state));
  const lost = missing.length > 0;
  let line = t("mail.settings.off");
  // A mailbox that didn't open needs IMAP turned on, not a new sign-in.
  if (own.on && lost) line = missing.every((account) => account.state === "noMailbox") ? t("mail.state.noMailbox") : t("mail.settings.lost");
  else if (own.on) line = accounts.length ? t("mail.subtitle.accounts", { count: accounts.length }) : t("mail.settings.noAccounts");
  return { id: "mail", name: t("mail.nav"), mark: MailMark, line, warn: own.on && lost, faded: !own.on, on: own.on };
});
// Posta's row says how its accounts stand: asked as the tab shows.
watch(
  () => shown.value === "integrations",
  (seen) => {
    if (seen) void loadMailView();
  },
  { immediate: true },
);
/** Google Chat's row: its account, or how it stands, and its switch. */
const ChatMark = defineComponent({ props: { size: Number }, setup: (props) => () => h(Icon, { name: "chat", size: props.size }) });
const gchatRow = computed<IntegrationRow>(() => {
  const own = gchatSettings.value;
  const stand = gchatView.value?.stand;
  const lost = own.on && (stand === "expired" || stand === "refused");
  let line = t("gchat.settings.off");
  if (lost) line = t("gchat.stand.expired");
  else if (own.on) line = own.account?.address ?? t("clickup.state.none");
  return { id: "gchat", name: t("gchat.nav"), mark: ChatMark, line, warn: lost, faded: !own.on, on: own.on };
});
watch(
  () => shown.value === "integrations",
  (seen) => {
    if (seen) void loadGchatView();
  },
  { immediate: true },
);
/** Bitbucket's and GitHub's marks, as the list draws a row's mark. */
const BitbucketMark = defineComponent({ props: { size: Number }, setup: (props) => () => h(HostMark, { host: "bitbucket", size: props.size }) });
const GithubMark = defineComponent({ props: { size: Number }, setup: (props) => () => h(HostMark, { host: "github", size: props.size }) });
/** Bitbucket's row (Kontrol noktası): how its token stands, and its switch once one is kept. */
const bitbucketRow = computed<IntegrationRow>(() => {
  const view = hostsView.value?.bitbucket;
  const connected = !!view?.connected;
  const on = !!snapshot.value?.settings.integrations?.bitbucket?.on;
  let line = t("hosts.state.none");
  if (bitbucketConnecting.value) line = t("hosts.state.checking");
  else if (connected && !on) line = t("hosts.state.off");
  else if (connected && view?.refused) line = t("hosts.state.refused");
  else if (connected) line = view?.name || view?.email || "";
  return { id: "bitbucket", name: HOST_NAMES.bitbucket, mark: BitbucketMark, line, warn: connected && on && !!view?.refused && !bitbucketConnecting.value, faded: connected && !on, on: connected ? on : null };
});
/** GitHub's row: whether gh is there and signed in, and its switch once it is. */
const githubRow = computed<IntegrationRow>(() => {
  const gh = hostsView.value?.github;
  const ready = !!gh?.found && !!gh.login;
  const on = !!snapshot.value?.settings.integrations?.github?.on;
  let line = "";
  if (gh && !gh.found) line = t("hosts.gh.missing");
  else if (gh && !gh.login) line = t("hosts.gh.signedOut");
  else if (ready && !on) line = t("hosts.state.off");
  else if (ready) line = t("hosts.gh.as", { login: gh?.login ?? "" });
  return { id: "github", name: HOST_NAMES.github, mark: GithubMark, line, faded: ready && !on, on: ready ? on : null };
});
// The hosts' rows say how they stand: asked as the tab shows.
watch(
  () => shown.value === "integrations",
  (seen) => {
    if (seen) void loadHostsView();
  },
  { immediate: true },
);
/** Every integration's row, in the list's order. */
const integrationRows = computed<IntegrationRow[]>(() => [bitbucketRow.value, githubRow.value, clickupRow.value, ...(isMac ? [calendarRow.value] : []), mailRow.value, gchatRow.value]);
/** An integration's switch: each goes to the core by its own command (`turnIntegration`). */
function turnOn(id: string, on: boolean): void {
  void turnIntegration[id]?.(on);
}
/** The tab's name over its sheet, as its row on the rail says it. */
const tabLabel = computed<Key>(() => tabs.value.find((section) => section.id === shown.value)?.label ?? "settings.about");

/** Each agent's version and home folder: asked of the core (and so of the CLIs) as the tab
 * opens and as an agent is turned on or off, found or lost; good until then. */
const details = ref<AgentDetail[]>([]);
const detailOf = (agent: Agent): AgentDetail | null => details.value.find((detail) => detail.id === agent) ?? null;
watch(
  [split, () => agents.value.map((info) => `${info.id}:${info.on}:${info.found}`).join()],
  ([shown]) => {
    if (!shown) return;
    void api.agentDetails().then(
      (listed) => (details.value = listed ?? []),
      () => undefined,
    );
  },
  { immediate: true },
);

// Claude's part shown: when each of its accounts' sign-in ends, as the core has it (good 10 minutes).
watch(
  () => tab.value === "claude" && (!agentsTab.value || agentPicked.value === "claude"),
  (shown) => {
    if (shown) void askLoginEnds();
  },
  { immediate: true },
);

// Opening the Claude tab looks for the agents' home folders again: one just installed shows.
watch(
  () => tab.value === "claude",
  (open) => {
    if (open) void api.lookForAgents().catch(() => undefined);
  },
  { immediate: true },
);

/** An agent's part, for a part of it to be scrolled to: the one shown. */
const claudePart = ref<HTMLElement | null>(null);
const codexPart = ref<InstanceType<typeof CodexDetail> | null>(null);

const version = ref("");
const form = reactive<Settings>({
  phoneDoor: { on: false, lan: true, tailscale: true, port: 47631, shells: true, grantIdle: 5, grantMax: 30 },
  language: "system",
  script: "dev",
  packageManager: "auto",
  editor: "vscode",
  openUrlOnStart: false,
  notify: true,
  fuelAlert: true,
  fuelInBar: true,
  fuelInPopover: true,
  fuelInOverview: true,
  barProjects: "working",
  terminalProjects: "open",
  fuelEvery: 15,
  serversInBar: true,
  claudesInBar: true,
  sounds: { claudeFinished: "boxbox", claudeAsking: "limiter", serverCrashed: "yellowflag", serverReady: "lightsout", commandDone: "", mailNew: "envelope", chatMessage: "envelope" },
  launchAtLogin: false,
  shortcut: true,
  shortcutKeys: isMac ? "Alt+Shift+KeyP" : "Ctrl+Alt+KeyP",
  autoUpdate: true,
  projects: {},
  order: [],
  theme: "dark",
  resume: "ask",
  onboarded: false,
  suggestProjects: false,
  gitFetch: true,
  open: { list: "terminal", pages: "terminal", outside: "terminal" },
});
const error = ref("");
const hookBusy = ref(false);

/** How often the core may ask Anthropic for the limits, in minutes: the paces it takes. */
const FUEL_EVERY = [1, 5, 15];
/** The bounds on the idle sessions' memory, in GB (`REST_ABOVE` in settings.rs): 0 is none. */
const REST_ABOVE = [0, 2, 3, 6];

/** What was open at the last quit, at the next start: asked for, put back, or left. */
const RESUME: Array<{ id: Settings["resume"]; label: Key }> = [
  { id: "ask", label: "settings.resume.ask" },
  { id: "always", label: "settings.resume.always" },
  { id: "never", label: "settings.resume.never" },
];

/** How the windows are drawn (lib/theme: `look`). */
const LOOKS: Array<{ id: Look; label: Key }> = [
  { id: "quality", label: "settings.look.quality" },
  { id: "performance", label: "settings.look.performance" },
];

/** What the main window stands on in the dark theme (lib/theme: `ground`). */
const GROUNDS: Array<{ id: Ground; label: Key }> = [
  { id: "scene", label: "settings.ground.scene" },
  { id: "frozen", label: "settings.ground.frozen" },
  { id: "plain", label: "settings.ground.plain" },
];

/** Which projects the menu bar's window lists: every one, or the favourites and those at work. */
const BAR_PROJECTS: Array<{ id: string; label: Key }> = [
  { id: "all", label: "settings.barAll" },
  { id: "working", label: "settings.barWorking" },
];

/** Which projects the terminal panel's picker lists: every one, or the favourites and those open
 * or at work, as the list's "Favourites and open". */
const TERMINAL_PROJECTS: Array<{ id: string; label: Key }> = [
  { id: "all", label: "settings.barAll" },
  { id: "open", label: "window.scopeOpen" },
];

/* ---------- Settings › Terminal ---------- */

/** The tab's own choices as the form holds them, read as the panel reads them. */
const terminal = computed(() => readTerminal(form.terminal));

/** A pick into the form; it is no `change` for the form, so it saves here. */
function setTerminal(patch: Partial<TerminalSettings>): void {
  form.terminal = { ...terminal.value, ...patch };
  void save();
}

/** The click that opens the folded panel. */
const UNFOLDS: Array<{ id: TerminalSettings["unfold"]; label: Key }> = [
  { id: "click", label: "settings.terminal.unfoldClick" },
  { id: "double", label: "settings.terminal.unfoldDouble" },
];

/** What a finished session clicked on the Overview opens. */
const FINISHED_OPENS: Array<{ id: TerminalSettings["finished"]; label: Key }> = [
  { id: "call", label: "settings.terminal.finishedCall" },
  { id: "terminal", label: "settings.terminal.finishedTerminal" },
];

/** What each double click is called; the new tabs as "+" names them. */
const DOUBLE_LABELS: Record<DoubleClick, Key> = {
  none: "settings.terminal.double.none",
  claude: "settings.terminal.double.claude",
  tab: "terminal.newTab",
  newClaude: "terminal.newClaude",
  codex: "terminal.newCodex",
  chat: "chat.new",
  fill: "settings.terminal.double.fill",
  stand: "settings.terminal.double.stand",
};

/** The double click's menu: a choice whose agent is off stays in it, greyed and saying so. */
const doubleChoices = computed<KitOption[]>(() =>
  DOUBLE_CLICKS.map((id) => {
    const agent = doubleClickAgent(id);
    const off = agent !== null && !agentOn(agent);
    const label = t(DOUBLE_LABELS[id]);
    return { value: id, disabled: off, label: off && agent ? t(agentKey("settings.terminal.optionOff", agent), { option: label }) : label };
  }),
);

/** The agent of the choice made, while it is off: the double click does nothing until it is on. */
const doubleOff = computed(() => {
  const agent = doubleClickAgent(terminal.value.doubleClick);
  return agent && !agentOn(agent) ? agent : null;
});

function pickDouble(value: string): void {
  const choice = DOUBLE_CLICKS.find((each) => each === value);
  if (choice) setTerminal({ doubleClick: choice });
}

/** "Claude açılınca" (Settings › Claude › Sohbet's until 2026-11-14): the chat's own setting, saved
 * by its own command; shown as clicked until the core's answer comes back. It also says where an
 * ended Claude session opens at a click (`sessionsOpenInChat`). */
const CHAT_OPENS: Array<{ id: "terminal" | "chat"; label: Key }> = [
  { id: "terminal", label: "chatSurface.settings.openTerminal" },
  { id: "chat", label: "chatSurface.settings.openChat" },
];
const chatOpenPicked = ref<"terminal" | "chat" | null>(null);
watch(
  () => snapshot.value?.settings.chat?.open,
  () => (chatOpenPicked.value = null),
);
const chatOpen = computed(() => chatOpenPicked.value ?? chatSettings.value.open);

async function setChatOpen(choice: "terminal" | "chat"): Promise<void> {
  if (chatOpen.value === choice) return;
  error.value = "";
  chatOpenPicked.value = choice;
  try {
    await api.setChatSettings({ open: choice });
  } catch (reason) {
    chatOpenPicked.value = null;
    error.value = String(reason);
  }
}

/** "Codex açılınca" (K4): the same choice for Codex's buttons and its ended sessions, apart from
 * Claude's, Terminal until the user picks Sohbet. Listed while Codex is on. */
const codexChatOn = computed(() => agentOn("codex") && agentCan("codex", "chat"));
const codexOpenPicked = ref<"terminal" | "chat" | null>(null);
watch(
  () => snapshot.value?.settings.chat?.codexOpen,
  () => (codexOpenPicked.value = null),
);
const codexOpen = computed(() => codexOpenPicked.value ?? chatSettings.value.codexOpen);

async function setCodexOpen(choice: "terminal" | "chat"): Promise<void> {
  if (codexOpen.value === choice) return;
  error.value = "";
  codexOpenPicked.value = choice;
  try {
    await api.setChatSettings({ codexOpen: choice });
  } catch (reason) {
    codexOpenPicked.value = null;
    error.value = String(reason);
  }
}

/** "Antigravity açılınca": the same choice for Antigravity's buttons and its ended sessions,
 * Terminal until the user picks Sohbet. Listed while Antigravity is on and has a chat. */
const antigravityChatOn = computed(() => agentOn("antigravity") && agentCan("antigravity", "chat"));
const antigravityOpenPicked = ref<"terminal" | "chat" | null>(null);
watch(
  () => snapshot.value?.settings.chat?.antigravityOpen,
  () => (antigravityOpenPicked.value = null),
);
const antigravityOpen = computed(() => antigravityOpenPicked.value ?? chatSettings.value.antigravityOpen);

async function setAntigravityOpen(choice: "terminal" | "chat"): Promise<void> {
  if (antigravityOpen.value === choice) return;
  error.value = "";
  antigravityOpenPicked.value = choice;
  try {
    await api.setChatSettings({ antigravityOpen: choice });
  } catch (reason) {
    antigravityOpenPicked.value = null;
    error.value = String(reason);
  }
}

/** Where a project opens from each place unless it chose its own (lib/open); `hint` says what
 * opens it there. */
const OPEN_FROM: Array<{ from: OpenFrom; label: Key; hint: Key }> = [
  { from: "list", label: "open.from.list", hint: "open.listHint" },
  { from: "pages", label: "open.from.pages", hint: "open.pagesHint" },
  { from: "outside", label: isMac ? "open.from.outside" : "open.from.outside.tray", hint: isMac ? "open.outsideHint" : "open.outsideHint.tray" },
];

/** The form's choice for `from`, read as lib/open reads it. */
function openChoice(from: OpenFrom): OpenTarget {
  return OPEN_TARGETS[from].find((target) => target === form.open?.[from]) ?? OPEN_TARGETS[from][0];
}

/** A pick goes into the form, which is saved. */
function pickOpen(from: OpenFrom, value: string): void {
  form.open = { ...form.open, [from]: OPEN_TARGETS[from].find((target) => target === value) };
  void save();
}

/** The form's own picks from a list: no `change` for the form to save on, so it saves here. */
function pickOf(field: "packageManager" | "editor" | "language", value: string): void {
  Object.assign(form, { [field]: value });
  void save();
}

/** The package managers a server may run with, by their own names. */
const packageManagers = computed<KitOption[]>(() => [
  { value: "auto", label: t("settings.packageManagerAuto") },
  ...["npm", "pnpm", "yarn", "bun"].map((name) => ({ value: name, label: name })),
]);

const EDITORS: KitOption[] = [
  { value: "vscode", label: "VS Code" },
  { value: "vscode-insiders", label: "VS Code Insiders" },
  { value: "cursor", label: "Cursor" },
  { value: "windsurf", label: "Windsurf" },
];

const languages = computed<KitOption[]>(() => [
  { value: "system", label: t("settings.languageSystem", { language: languageName(snapshot.value?.systemLanguage ?? "en") }) },
  ...LANGUAGES.map((option) => ({ value: option.code, label: option.name })),
]);

/** The moved folders' list (backup/MissingProjects): an import may bring in projects whose folder
 * isn't on this machine. */
const missing = ref<InstanceType<typeof MissingProjects> | null>(null);

/** This version has notes to show: asked of the core when About opens, and the way to them is
 * there only then. */
const hasNotes = ref(false);
watch(
  tab,
  (shown) => {
    if (shown !== "about") return;
    void api.whatsNew().then(
      (news) => (hasNotes.value = !!news?.notes?.length),
      () => (hasNotes.value = false),
    );
  },
  { immediate: true },
);

/* ---------- shortcut recorder ---------- */

useDesk();
const recording = ref(false);
/** What the keyboard is sending right now, shown live while recording. */
const held = ref("");
const shortcutError = ref("");

function modifiers(event: KeyboardEvent): string[] {
  const mods: string[] = [];
  if (event.ctrlKey) mods.push("Ctrl");
  if (event.altKey) mods.push("Alt");
  if (event.shiftKey) mods.push("Shift");
  if (event.metaKey) mods.push("Super");
  return mods;
}

function startRecording(): void {
  // One recording at a time: the mini tower's (settings/TowerSection), if under way, ends here.
  recordingStarts(stopRecording);
  shortcutError.value = "";
  held.value = "";
  recording.value = true;
  // The current shortcut must not fire while its replacement is typed.
  void api.suspendShortcut();
  window.addEventListener("keydown", onRecordKey, true);
  window.addEventListener("keyup", onRecordKeyUp, true);
}

function stopRecording(): void {
  recordingEnded(stopRecording);
  recording.value = false;
  held.value = "";
  window.removeEventListener("keydown", onRecordKey, true);
  window.removeEventListener("keyup", onRecordKeyUp, true);
}

function cancelRecording(): void {
  stopRecording();
  void api.resumeShortcut();
}

function onRecordKeyUp(event: KeyboardEvent): void {
  held.value = shortcutLabel(modifiers(event).join("+"));
}

async function onRecordKey(event: KeyboardEvent): Promise<void> {
  event.preventDefault();
  event.stopPropagation();
  const mods = modifiers(event);

  if (event.key === "Escape" && !mods.length) {
    cancelRecording();
    return;
  }

  // Only modifiers so far: show them and wait for the key.
  if (/^(Shift|Control|Alt|Meta|OS)(Left|Right)?$/.test(event.code)) {
    held.value = shortcutLabel(mods.join("+"));
    return;
  }

  const keys = [...mods, event.code].join("+");
  held.value = shortcutLabel(keys);

  if (!mods.some((m) => m !== "Shift")) {
    shortcutError.value = t("settings.shortcutNeedsModifier", shortcutModifiers());
    return;
  }

  stopRecording();
  try {
    await api.setShortcut(keys);
    shortcutError.value = "";
  } catch (reason) {
    shortcutError.value = String(reason);
  }
}

/** The parts a start can ask for, by their labels' ids. */
const PARTS = { phone: "phone-section", accounts: "accounts-section", addAccount: "accounts-section" } as const;

/** Scrolls the part whose label is `id` to the top of the tab, a little room above it, once it is
 * drawn (the phone's waits for the core's answer); not looked for after two seconds. */
function revealPart(id: string): void {
  const reveal = (): boolean => {
    // On the Agents tab, the shown agent's part scrolls by itself in its pane, and holds the part.
    const part = split.value ? (agentShown.value === "codex" ? (codexPart.value?.$el as HTMLElement | undefined) : claudePart.value) : null;
    const room = part ? (agentRoom.value ?? part) : body.value;
    const label = part ? part.querySelector<HTMLElement>(`#${id}`) : document.getElementById(id);
    if (label && room) room.scrollTop += label.getBoundingClientRect().top - room.getBoundingClientRect().top - 16;
    return !!label;
  };
  if (reveal() || !body.value) return;
  const watcher = new MutationObserver(() => {
    if (reveal()) watcher.disconnect();
  });
  watcher.observe(body.value, { childList: true, subtree: true });
  setTimeout(() => watcher.disconnect(), 2000);
}

// showModal focuses the first control; settings open with nothing focused.
onMounted(() => {
  dialog.value?.showModal();
  (document.activeElement as HTMLElement | null)?.blur();
  void getVersion().then((v) => (version.value = v));
  if (props.startPart) revealPart(PARTS[props.startPart]);
});

onBeforeUnmount(() => {
  if (recording.value) cancelRecording();
});

/** Esc while recording a shortcut cancels the recording, not the dialog. */
function onCancel(event: Event): void {
  if (recording.value) event.preventDefault();
}
const hookError = ref("");
/** Installed, but from before the hooks that report Claude's state at once. */
const hookOutdated = computed(() => !!snapshot.value?.claudeHook && !!snapshot.value.claudeHookOutdated);
/** When the hook's latest event came (the core's, to the minute), for "The last event came…". */
const claudeHeard = computed(() => snapshot.value?.claudeHeard ?? null);
/** Since when a turn has gone on with nothing of it from the hook (ten minutes at least): it may not run. */
const claudeQuiet = computed(() => (snapshot.value?.claudeHook ? (snapshot.value.claudeQuiet ?? null) : null));
const quietMinutes = computed(() => (claudeQuiet.value === null ? 0 : Math.max(1, Math.floor((now.value - claudeQuiet.value) / 60_000))));

async function setHook(on: boolean): Promise<void> {
  hookBusy.value = true;
  hookError.value = "";
  try {
    await (on ? api.installClaudeHook() : api.uninstallClaudeHook());
  } catch (reason) {
    hookError.value = String(reason);
  } finally {
    hookBusy.value = false;
  }
}

/** Claude turned off (Settings › Agents): nothing of it is read, so its hook's state isn't either;
 * once "Remove hook" did its work there, it is gone. What Pitwall put into it stays till then. */
const claudeOn = computed(() => agentOn("claude"));
const claudeHookTakenOut = ref(false);
const claudeRadioOn = computed(() => !!snapshot.value?.settings.radio?.on);
const radioBusy = ref(false);
watch(claudeOn, (on) => {
  if (on) claudeHookTakenOut.value = false;
});

async function removeOffHook(): Promise<void> {
  await setHook(false);
  if (!hookError.value) claudeHookTakenOut.value = true;
}

async function removeOffRadio(): Promise<void> {
  radioBusy.value = true;
  hookError.value = "";
  try {
    await api.radioSet(false);
  } catch (reason) {
    hookError.value = String(reason);
  } finally {
    radioBusy.value = false;
  }
}

/* ---------- form ← snapshot ---------- */

/** Each field as last taken from the snapshot (serialized): a field that differs from it holds
 * an edit not saved, or not back in a snapshot, yet. */
const taken: Partial<Record<keyof Settings, string>> = {};
let lastSeen = "";
/** Saves not answered yet. */
let saving = 0;

/** The text field being typed in (`data-setting`): a snapshot never writes over it. */
function focusedField(): string | undefined {
  return (document.activeElement as HTMLElement | null)?.dataset?.setting;
}

function clone<T>(value: T): T {
  return value === undefined ? value : (JSON.parse(JSON.stringify(value)) as T);
}

/**
 * Takes the snapshot's settings into the form, field by field, leaving the field being typed in
 * and any edit on its way to the core. `revert`: a save failed, so edits go back to what is
 * stored too.
 */
function takeSettings(settings: Settings, revert = false): void {
  const focused = focusedField();
  const keys = new Set([...Object.keys(form), ...Object.keys(settings)]) as Set<keyof Settings>;
  const fields = form as Record<keyof Settings, unknown>;

  for (const key of keys) {
    if (key === focused) continue;
    const theirs = JSON.stringify(settings[key]);
    const mine = JSON.stringify(fields[key]);
    if (theirs === mine) {
      taken[key] = theirs;
      continue;
    }
    // While a save is on its way, a snapshot may still be from before it.
    const edited = saving > 0 || (taken[key] !== undefined && mine !== taken[key]);
    if (edited && !revert) continue;
    fields[key] = clone(settings[key]);
    taken[key] = theirs;
  }
}

// Every `state` event brings a whole new snapshot; only a real change in the settings counts.
watch(
  () => snapshot.value?.settings,
  (settings) => {
    if (!settings) return;
    const seen = JSON.stringify(settings);
    if (seen === lastSeen) return;
    lastSeen = seen;
    takeSettings(settings);
  },
  { immediate: true },
);

/** Leaving a text field: what changed in the snapshot while it was being typed in comes in now. */
function onFieldBlur(): void {
  if (snapshot.value) takeSettings(snapshot.value.settings);
}

/* ---------- the app's own update (About) ---------- */

/** One quiet line under the version: where the update stands. Empty for a build that never asks. */
const updateLine = computed(() => {
  const state = update.value;
  if (!state) return "";
  const version = state.version ?? "";
  switch (state.status) {
    case "idle":
      if (state.offline) return t("about.update.offline");
      return state.checkedAt === null ? t("about.update.current") : t("about.update.checked", { time: ago(state.checkedAt, now.value) });
    case "checking":
      return t("about.update.checking");
    case "downloading":
      return state.total === null
        ? t("about.update.downloadingSome", { version, done: megabytes(state.downloaded) })
        : t("about.update.downloading", { version, done: megabytes(state.downloaded), total: megabytes(state.total) });
    case "ready":
      return t("about.update.ready", { version });
    case "installing":
      return t("about.update.installing", { version });
    case "available":
      return t("about.update.available", { version });
    case "failed":
      return updateError(state.error);
    default:
      return "";
  }
});

/** The rail's foot: where the update stands, on a line or two (when it was last asked, or how much
 * has come, under its own line). */
const releaseLines = computed<string[]>(() => {
  const state = update.value;
  if (!state) return [];
  switch (state.status) {
    case "idle":
      if (state.offline) return [t("about.update.offline")];
      if (state.checkedAt === null) return [t("about.update.current")];
      return [t("about.update.current"), t("settings.release.checked", { time: ago(state.checkedAt, now.value) })];
    case "downloading": {
      const version = state.version ?? "";
      const done = megabytes(state.downloaded);
      return [t("settings.release.downloading", { version }), state.total === null ? done : t("settings.release.size", { done, total: megabytes(state.total) })];
    }
    default:
      return updateLine.value ? [updateLine.value] : [];
  }
});

/** How far the download is, 0–100; null when it isn't downloading or the server gave no size. */
const downloadShare = computed(() => {
  const state = update.value;
  if (state?.status !== "downloading" || !state.total) return null;
  return Math.min(100, Math.max(0, (state.downloaded / state.total) * 100));
});

/** Asks for a new version now; the answer shows as the state changes. */
function checkUpdate(): void {
  void api.updateCheck().catch(() => undefined);
}

/* ---------- Pitwall for VS Code ---------- */

/** Whether the chosen editor has the extension; read again when the editor changes and when the
 * window comes back (after installing it there). */
const extension = ref<ExtensionStatus | null>(null);
const extensionWhy: Key[] = ["settings.extWhyServers", "settings.extWhySeen", "settings.extWhyReveal", "settings.extWhyProjects"];

async function checkExtension(): Promise<void> {
  const editor = form.editor;
  const status = await api.extensionStatus(editor);
  if (editor === form.editor) extension.value = status;
}

watch(() => form.editor, () => void checkExtension(), { immediate: true });
window.addEventListener("focus", checkExtension);
onBeforeUnmount(() => window.removeEventListener("focus", checkExtension));

async function save(): Promise<void> {
  error.value = "";
  // As the core will store it, so the snapshot that comes back matches the form.
  form.script = form.script.trim() || "dev";
  let failed = false;
  saving += 1;
  try {
    await api.setSettings({ ...form });
  } catch (reason) {
    error.value = String(reason);
    failed = true;
  } finally {
    saving -= 1;
  }
  // A failed save stored nothing: the form shows what is stored again.
  if (snapshot.value && !saving) takeSettings(snapshot.value.settings, failed);
}

/** A click on a segment is no `change` for the form to save on: it saves here. */
function setFuelEvery(minutes: number): void {
  if (form.fuelEvery === minutes) return;
  form.fuelEvery = minutes;
  void save();
}

/** The bound as the core reads it: 3 GB before one is picked, and for a value it doesn't know. */
const restAbove = computed(() => (REST_ABOVE.includes(form.restAbove ?? -1) ? form.restAbove! : 3));

function setRestAbove(gb: number): void {
  if (restAbove.value === gb) return;
  form.restAbove = gb;
  void save();
}

/** A value it doesn't know reads as `working`, as the menu bar's window reads it. */
const barProjects = computed(() => (form.barProjects === "all" ? "all" : "working"));

function setBarProjects(choice: string): void {
  if (barProjects.value === choice) return;
  form.barProjects = choice;
  void save();
}

/** A value it doesn't know reads as `open`, as the terminal panel reads it. */
const terminalProjects = computed(() => (form.terminalProjects === "all" ? "all" : "open"));

function setTerminalProjects(choice: string): void {
  if (terminalProjects.value === choice) return;
  form.terminalProjects = choice;
  void save();
}

function setResume(mode: Settings["resume"]): void {
  if (form.resume === mode) return;
  form.resume = mode;
  void save();
}

/** What a quit does to the terminal tabs, as the core reads it: none, or a word it
 * doesn't know, is the end. Picked in the Quitting part (FlagSection), saved with the form. */
const sessionsAtQuit = computed<SessionsAtQuit>(() => (form.sessionsAtQuit === "keep" ? "keep" : "end"));

function setSessionsAtQuit(choice: SessionsAtQuit): void {
  if (sessionsAtQuit.value === choice) return;
  form.sessionsAtQuit = choice;
  void save();
}

/** The theme switch's pick: saved here, whatever it is made of (its own `change`s are kept from
 * the form, which would save a second time). */
function setTheme(theme: Theme): void {
  if (form.theme === theme) return;
  form.theme = theme;
  void save();
}

/** The look the form holds, as it is drawn: none, or one it doesn't know, is the full picture. */
const lookShown = computed(() => resolveLook(form.look));

function setLook(choice: Look): void {
  if (lookShown.value === choice) return;
  form.look = choice;
  void save();
}

/** The ground the form holds, as it is drawn: none, or one it doesn't know, is the road in motion;
 * under Performans the scene stands still, as Donmuş (lib/theme `groundIn`), and can't be picked.
 * Picked meanwhile, it is the ground again once the look is Kalite. */
const groundShown = computed(() => groundIn(form.ground, form.look));

function setGround(choice: Ground): void {
  if (groundShown.value === choice) return;
  form.ground = choice;
  void save();
}

/* ---------- when the road moves (lib/night/rest) ---------- */

/** Each of the road's motion settings as a row: what it is about, and its choices in order. */
const MOTION_ROWS: Array<{ id: "behind" | "overview" | "pages"; label: Key; hint: Key; choices: Array<{ id: string; label: Key }> }> = [
  {
    id: "behind",
    label: "settings.motion.behind",
    hint: "settings.motion.behindHint",
    choices: [
      { id: "stop", label: "settings.motion.stop" },
      { id: "slow", label: "settings.motion.slow" },
      { id: "flow", label: "settings.motion.flow" },
    ],
  },
  {
    id: "overview",
    label: "settings.motion.overview",
    hint: "settings.motion.overviewHint",
    choices: [
      { id: "adaptive", label: "settings.motion.adaptive" },
      { id: "full", label: "settings.motion.full" },
    ],
  },
  {
    id: "pages",
    label: "settings.motion.pages",
    hint: "settings.motion.pagesHint",
    choices: [
      { id: "stop", label: "settings.motion.stop" },
      { id: "flow", label: "settings.motion.flow" },
    ],
  },
];

const motionShown = computed(() => motionIn(form.motion));

function setMotion(change: RoadMotion): void {
  const next = motionIn({ ...motionShown.value, ...change });
  if (JSON.stringify(next) === JSON.stringify(motionShown.value)) return;
  form.motion = next;
  void save();
}

/** The system asks for less motion: the road never moves then, whatever is picked here. */
const reducedQuery = typeof window.matchMedia === "function" ? window.matchMedia("(prefers-reduced-motion: reduce)") : null;
const reduced = ref(reducedQuery?.matches ?? false);
const onReduced = (event: MediaQueryListEvent): void => {
  reduced.value = event.matches;
};
reducedQuery?.addEventListener("change", onReduced);
onBeforeUnmount(() => reducedQuery?.removeEventListener("change", onReduced));

/** The road moves at all: the quality look on the scene. Otherwise its motion can't be picked. */
const roadMoves = computed(() => groundShown.value === "scene" && !reduced.value);
</script>

<template>
  <dialog ref="dialog" class="settings hs" data-h="pane" data-hroot="dialog" data-modal :aria-label="t('common.settings')" @cancel="onCancel" @close="emit('close')" @pointerdown="backdrop.down" @click="backdrop.click">
    <div class="head">
      <div class="heading">{{ t("common.settings") }}</div>
      <button type="button" data-h="btn" data-quiet class="close" :aria-label="t('settings.close')" :title="t('common.close')" @click="dialog?.close()">
        <Icon name="close" :size="16" />
      </button>
    </div>

    <div class="frame">
      <nav class="rail" data-h="sheet" data-bend="left" data-cut="4 14 4 14">
        <div class="tabs" data-h="list" data-hclip role="tablist" :aria-label="t('settings.sections')" aria-orientation="vertical">
        <button
          v-for="section in tabs"
          :key="section.id"
          type="button"
          data-h="row"
          role="tab"
          :aria-selected="tab === section.id"
          :tabindex="tab === section.id ? 0 : -1"
          :class="{ on: tab === section.id }"
          @click="tab = section.id"
          @keydown="onRailKey($event, section.id)"
        >
          <span class="tab-icon">
            <ClaudeLogo v-if="section.icon === 'claude'" :size="14" color="currentColor" />
            <!-- A pinned chip: the agents'. -->
            <svg v-else-if="section.icon === 'agents'" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" aria-hidden="true">
              <rect x="6.5" y="6.5" width="11" height="11" rx="2.5" />
              <path d="M9.5 3.5v3M14.5 3.5v3M9.5 17.5v3M14.5 17.5v3M3.5 9.5h3M3.5 14.5h3M17.5 9.5h3M17.5 14.5h3" />
              <path d="M10 12h4" />
            </svg>
            <!-- Delta's face standing still (DeltaMark's outline and eyes), in the rail's one colour. -->
            <svg v-else-if="section.icon === 'delta'" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" aria-hidden="true">
              <path :d="DELTA_OUTLINE" />
              <ellipse cx="9.5" cy="14.9" rx="1.3" ry="1.65" fill="currentColor" stroke="none" />
              <ellipse cx="14.5" cy="14.9" rx="1.3" ry="1.65" fill="currentColor" stroke="none" />
            </svg>
            <Icon v-else :name="section.icon" :size="15" />
          </span>
          {{ t(section.label) }}
        </button>
        <!-- About, right after the last tab. -->
        <button
          type="button"
          data-h="row"
          role="tab"
          :aria-selected="tab === 'about'"
          :tabindex="tab === 'about' ? 0 : -1"
          :class="{ on: tab === 'about' }"
          @click="tab = 'about'"
          @keydown="onRailKey($event, 'about')"
        >
          <span class="tab-icon"><Icon name="info" :size="15" /></span>
          {{ t("settings.about") }}
        </button>
        </div>
        <!-- Pitwall's own version at the rail's foot: where its update stands, and at the right the
             one thing to do about it (check, the update's dialog, the download page). A build that
             never asks (`off`) shows none of it. -->
        <div v-if="update && update.status !== 'off'" class="release">
          <i class="release-rule" data-h="rule" aria-hidden="true"></i>
          <div class="release-row">
            <span class="release-text">
              <span class="release-version">
                <i v-if="update.status === 'ready' || update.status === 'available'" class="release-dot" data-h="dot" data-tone="run"></i>
                {{ t("about.version", { version: update.current }) }}
              </span>
              <small v-for="line in releaseLines" :key="line" :class="{ ok: update.status === 'ready' }">{{ line }}</small>
            </span>
            <button
              v-if="update.status === 'idle' || update.status === 'checking' || update.status === 'failed'"
              type="button"
              data-h="btn"
              data-quiet
              class="control release-act"
              :disabled="update.status === 'checking'"
              :aria-busy="update.status === 'checking'"
              :aria-label="t(update.status === 'failed' ? 'about.update.retry' : 'about.update.check')"
              :title="t(update.status === 'failed' ? 'about.update.retry' : 'about.update.check')"
              @click="checkUpdate"
            >
              <Spinner v-if="update.status === 'checking'" :size="12" />
              <Icon v-else name="restart" :size="14" />
            </button>
            <button
              v-else-if="update.status === 'ready' || update.status === 'installing'"
              type="button"
              data-h="btn"
              data-primary
              data-tone="run"
              data-cut="4"
              class="control release-go"
              :disabled="update.status === 'installing'"
              :aria-busy="update.status === 'installing'"
              @click="emit('openUpdate')"
            >
              <span :class="{ hidden: update.status === 'installing' }">{{ t("update.button") }}</span>
              <Spinner v-if="update.status === 'installing'" class="over" :size="11" />
            </button>
            <button
              v-else-if="update.status === 'available'"
              type="button"
              data-h="btn"
              data-quiet
              class="control release-act"
              :aria-label="t('update.openPage')"
              :title="t('update.openPage')"
              @click="api.openLink('releases')"
            >
              <Icon name="external" :size="14" />
            </button>
          </div>
          <span
            v-if="downloadShare !== null"
            class="release-bar"
            data-h="bar"
            :data-v="Math.round(downloadShare)"
            role="progressbar"
            :aria-label="t('about.update.progress')"
            :aria-valuenow="Math.round(downloadShare)"
            aria-valuemin="0"
            aria-valuemax="100"
          ></span>
        </div>
      </nav>

      <!-- The tab's sheet: it turns over to the next tab (`shown`, turnTab). -->
      <section ref="sheet" class="main" data-h="sheet" data-bend="right" data-cut="14 4 14 4" data-delay=".07">
      <header class="main-head"><h2>{{ t(tabLabel) }}</h2></header>
      <form ref="body" :class="['body', 'fadey', { split }]" data-hclip @submit.prevent="save" @change="save">
        <fieldset v-show="shown === 'projects'" :aria-label="t('common.projects')">
          <!-- Where projects come from: the tab's first part (Settings › General's until 2026-10-22). -->
          <div class="field">
            <span>{{ t("settings.projectsFolder") }}</span>
            <div class="folder">
              <span :class="['folder-path', { unset: !snapshot?.settings.projectsDir }]" :title="snapshot?.settings.projectsDir">
                {{ snapshot?.settings.projectsDir ?? t("settings.notSet") }}
              </span>
              <button type="button" data-h="btn" class="control" @click="changeProjectsDir('pick')">{{ t("settings.choose") }}</button>
              <button v-if="snapshot?.settings.projectsDir" type="button" data-h="btn" class="control" @click="changeProjectsDir('clear')">
                {{ t("settings.clear") }}
              </button>
            </div>
            <!-- Tabs open in the projects folder close with it: asked here first. -->
            <div v-if="rootAsk" class="root-ask" role="alert">
              <span class="root-ask-text">{{ t("settings.projectsFolderTabs", { count: rootTabs, folder: snapshot?.root?.name ?? "" }) }}</span>
              <button type="button" data-h="btn" class="control" @click="rootAsk = null">{{ t("common.cancel") }}</button>
              <button type="button" data-h="btn" data-tone="bad" class="control danger" @click="changeProjectsDir(rootAsk)">{{ t("settings.projectsFolderGo") }}</button>
            </div>
            <small>{{ t("settings.projectsFolderHint") }}</small>
          </div>
          <!-- Nothing to watch without a projects folder. -->
          <label data-h="row" class="check">
            <input v-model="form.suggestProjects" type="checkbox" role="switch" data-h="switch" :disabled="!snapshot?.settings.projectsDir" />
            <span>{{ t("settings.suggestProjects") }}</span>
          </label>
          <!-- Linux has a menu there, no window to list projects in. -->
          <div v-if="!isLinux" class="hook">
            <div class="hook-text">
              <span id="bar-projects">{{ t(isMac ? "settings.barProjects" : "settings.barProjects.tray") }}</span>
              <small>{{ t(isMac ? "settings.barProjectsHint" : "settings.barProjectsHint.tray") }}</small>
            </div>
            <span data-h="seg" class="seg" role="group" aria-labelledby="bar-projects">
              <button v-for="choice in BAR_PROJECTS" :key="choice.id" type="button" :aria-pressed="barProjects === choice.id" @click="setBarProjects(choice.id)">
                {{ t(choice.label) }}
              </button>
            </span>
          </div>
          <div class="hook">
            <div class="hook-text">
              <span id="terminal-projects">{{ t("settings.terminalProjects") }}</span>
              <small>{{ t("settings.terminalProjectsHint") }}</small>
            </div>
            <span data-h="seg" class="seg" role="group" aria-labelledby="terminal-projects">
              <button v-for="choice in TERMINAL_PROJECTS" :key="choice.id" type="button" :aria-pressed="terminalProjects === choice.id" @click="setTerminalProjects(choice.id)">
                {{ t(choice.label) }}
              </button>
            </span>
          </div>
          <!-- For the project column's incoming commits (core/watch.rs: fetch_remotes). -->
          <label data-h="row" class="check">
            <input type="checkbox" role="switch" data-h="switch" :checked="form.gitFetch !== false" @change="form.gitFetch = ($event.target as HTMLInputElement).checked" />
            <span>{{ t("settings.gitFetch") }}</span>
          </label>

          <div class="section section-label">{{ t("open.title") }}</div>
          <div v-for="place in OPEN_FROM" :key="place.from" class="field">
            <span>{{ t(place.label) }}</span>
            <KitSelect
              class="pick"
              align="end"
              :label="t(place.label)"
              :value="openChoice(place.from)"
              :options="OPEN_TARGETS[place.from].map((target) => ({ value: target, label: t(OPEN_LABELS[target]) }))"
              @pick="pickOpen(place.from, $event)"
            />
            <small>{{ t(place.hint, { enter: keys("Enter") }) }}</small>
          </div>
        </fieldset>

        <fieldset v-show="shown === 'servers'" :aria-label="t('settings.servers')">
          <label class="field">
            <span>{{ t("common.script") }}</span>
            <input data-h="field" v-model="form.script" data-setting="script" spellcheck="false" @blur="onFieldBlur" />
            <small>{{ t("settings.scriptHint") }}</small>
          </label>
          <div class="field">
            <span>{{ t("settings.packageManager") }}</span>
            <KitSelect class="pick" align="end" :label="t('settings.packageManager')" :value="form.packageManager" :options="packageManagers" @pick="pickOf('packageManager', $event)" />
          </div>
          <label data-h="row" class="check">
            <input v-model="form.openUrlOnStart" type="checkbox" role="switch" data-h="switch" />
            <span>{{ t("settings.openUrlOnStart") }}</span>
          </label>
          <label v-if="!isWindows" data-h="row" class="check">
            <input v-model="form.serversInBar" type="checkbox" role="switch" data-h="switch" />
            <span>{{ t(isMac ? 'settings.serversInBar' : 'settings.serversInBar.tray') }}</span>
          </label>
        </fieldset>

        <!-- Claude's, as it always was; as Agents (the canvas's), the list down the left and beside it
             a pane with the shown agent's part, which scrolls by itself in it and turns over to the
             next one picked (`agentShown`). Without Agents the pane and its room are no boxes. -->
        <fieldset v-show="shown === 'claude'" :class="{ agents: agentsTab }" :aria-label="t(agentsTab ? 'settings.agents' : 'settings.claude')">
          <AgentList v-if="agentsTab" :picked="agentPicked" :details="details" @pick="agentPicked = $event" />
          <div ref="agentPane" :class="['ag-part', { own: agentsTab }]" :data-h="agentsTab ? 'pane' : undefined" :data-cut="agentsTab ? '8 8 8 8' : undefined" :data-alpha="agentsTab ? '.72' : undefined">
          <div ref="agentRoom" :class="['ag-in', { own: agentsTab, fadey: agentsTab }]" :data-hclip="agentsTab ? '' : undefined">
          <div v-show="!agentsTab || agentShown === 'claude'" ref="claudePart" :class="['agent-part', { own: agentsTab }]">
          <AgentHead v-if="agentsTab" agent="claude" :detail="detailOf('claude')" :on="claudeOn" />
          <!-- Off by the user's word: nothing of it is read; what Pitwall put into it stays, as
               Codex's part has it. Its name and how it stands, what that means, and under them the
               ways to take out what Pitwall put into it. -->
          <template v-if="!claudeOn">
            <div class="hook stack">
              <span class="hook-title wraps">
                {{ t("settings.agents.offTitle") }}
                <span class="badge">{{ t("settings.off") }}</span>
              </span>
              <small>{{ t("settings.agents.offText") }}</small>
              <div v-if="!claudeHookTakenOut || claudeRadioOn" class="buttons">
                <button v-if="!claudeHookTakenOut" type="button" data-h="btn" class="control" :disabled="hookBusy || radioBusy" :aria-busy="hookBusy" @click="removeOffHook">
                  <span :class="{ hidden: hookBusy }">{{ t("settings.removeHook") }}</span>
                  <Spinner v-if="hookBusy" class="over" :size="12" />
                </button>
                <button v-if="claudeRadioOn" type="button" data-h="btn" class="control" :disabled="hookBusy || radioBusy" :aria-busy="radioBusy" @click="removeOffRadio">
                  <span :class="{ hidden: radioBusy }">{{ t("settings.agents.removeRadio") }}</span>
                  <Spinner v-if="radioBusy" class="over" :size="12" />
                </button>
              </div>
            </div>
            <p v-if="hookError" class="error" role="alert">{{ hookError }}</p>
          </template>
          <template v-else>
          <!-- As Agents, the menu bar's count is every agent's: it is in General. Windows shows no text
               beside a tray icon, so none of the counts has a switch there. -->
          <label v-if="!agentsTab && !isWindows" data-h="row" class="check">
            <input v-model="form.claudesInBar" type="checkbox" role="switch" data-h="switch" />
            <span>{{ t(isMac ? 'settings.claudesInBar' : 'settings.claudesInBar.tray') }}</span>
          </label>
          <label data-h="row" class="check">
            <input v-model="form.fuelInBar" type="checkbox" role="switch" data-h="switch" />
            <span>{{ t(FUEL_IN_BAR) }}</span>
          </label>
          <label v-if="!isLinux" data-h="row" class="check">
            <input v-model="form.fuelInPopover" type="checkbox" role="switch" data-h="switch" />
            <span>{{ t(isMac ? 'settings.fuelInPopover' : 'settings.fuelInPopover.tray') }}</span>
          </label>
          <label data-h="row" class="check">
            <input v-model="form.fuelInOverview" type="checkbox" role="switch" data-h="switch" />
            <span>{{ t("settings.fuelInOverview") }}</span>
          </label>
          <div class="hook">
            <div class="hook-text">
              <span id="fuel-every">{{ t("settings.fuelEvery") }}</span>
              <small>{{ t("settings.fuelEveryHint") }}</small>
            </div>
            <span data-h="seg" class="seg" role="group" aria-labelledby="fuel-every">
              <button v-for="minutes in FUEL_EVERY" :key="minutes" type="button" :aria-pressed="form.fuelEvery === minutes" @click="setFuelEvery(minutes)">
                {{ t("settings.fuelEveryMinutes", { count: minutes }) }}
              </button>
            </span>
          </div>
          <!-- The hook under its part's name, as Codex's is shown: its name and how it stands, what
               to know of it under them, and under those the one thing to do. -->
          <div v-if="agentsTab" class="section-label part-label">{{ t("setup.agents.hook") }}</div>
          <div :class="['hook', 'stack', { section: !agentsTab }]">
            <span class="hook-title wraps">
              {{ t("settings.hookTitle") }}
              <span v-if="claudeQuiet" class="badge warn">{{ t("settings.agents.hook.silent") }}</span>
              <span v-else :class="['badge', { on: snapshot?.claudeHook }]">{{ t(snapshot?.claudeHook ? "settings.on" : "settings.agents.hook.missing") }}</span>
            </span>
            <small v-if="!snapshot?.claudeHook">
              <Rich :text="t('settings.hookText')">
                <template #hook><code>Notification</code></template>
                <template #settings><code>~/.claude/settings.json</code></template>
                <template #events><code>~/.pitwall/claude-events</code></template>
                <template #backup><code>settings.json.pitwall-backup</code></template>
              </Rich>
            </small>
            <template v-else>
              <small>{{ t("settings.agents.hook.workingText") }}</small>
              <!-- When the last event came, as long ago as it is; its time of day in the tip. -->
              <small class="event">
                <span v-if="claudeHeard" :title="clock(claudeHeard)">{{ t("settings.agents.hook.lastEvent", { time: agoDays(claudeHeard, now) }) }}</span>
                <template v-else>{{ t("settings.agents.hook.noEvent") }}</template>
              </small>
              <small v-if="claudeQuiet" class="quiet-line">
                {{ t("settings.agents.hook.quiet", { count: quietMinutes }) }}
                <button type="button" class="link" @click="api.openUrl(guideUrl('troubleshooting', 'the-hook-shows-silent'))">{{ t("settings.agents.hook.why") }}</button>
              </small>
              <small v-if="hookOutdated">{{ t("settings.hookOutdated") }}</small>
            </template>
            <div class="buttons">
              <button v-if="!snapshot?.claudeHook" type="button" data-h="btn" data-primary class="control primary hook-button" :disabled="hookBusy" :aria-busy="hookBusy" @click="setHook(true)">
                <span :class="{ hidden: hookBusy }">{{ t("settings.addHook") }}</span>
                <Spinner v-if="hookBusy" class="over" :size="12" />
              </button>
              <!-- An older hook: installing again upgrades it. -->
              <button v-else-if="hookOutdated" type="button" data-h="btn" class="control hook-button" :disabled="hookBusy" :aria-busy="hookBusy" @click="setHook(true)">
                <span :class="{ hidden: hookBusy }">{{ t("settings.updateHook") }}</span>
                <Spinner v-if="hookBusy" class="over" :size="12" />
              </button>
              <button v-else type="button" data-h="btn" class="control hook-button" :disabled="hookBusy" :aria-busy="hookBusy" @click="setHook(false)">
                <span :class="{ hidden: hookBusy }">{{ t("settings.removeHook") }}</span>
                <Spinner v-if="hookBusy" class="over" :size="12" />
              </button>
            </div>
          </div>
          <p v-if="hookError" class="error">{{ hookError }}</p>
          <div v-if="agentsTab" class="section-label part-label">{{ t("radio.title") }}</div>
          <RadioSection :stacked="agentsTab" />
          <AccountsSection :start-add="startPart === 'addAccount' && (!agentsTab || agentPicked === 'claude')" />
          </template>
          </div>
          <AntigravityDetail v-if="agentsTab && agents.find((i) => i.id === 'antigravity')" v-show="agentShown === 'antigravity'" class="agent-part own" :info="agents.find((i) => i.id === 'antigravity')!" :detail="detailOf('antigravity')" />
          <CodexDetail
            v-if="agentsTab && codexInfo"
            v-show="agentShown === 'codex'"
            ref="codexPart"
            class="agent-part own"
            :info="codexInfo"
            :detail="detailOf('codex')"
            :start-add="startPart === 'addAccount' && agentPicked === 'codex'"
          />
          </div>
          </div>
        </fieldset>

        <!-- Integrations, as Agents: the list, and the picked one's part in its pane. Each part goes
             to the core by its own commands (`@change.stop`). -->
        <fieldset v-show="shown === 'assistant'" :aria-label="t('settings.assistant')" @change.stop>
          <AssistantPart @projects="tab = 'projects'" @integration="integration = $event; tab = 'integrations'" />
        </fieldset>
        <fieldset v-show="shown === 'integrations'" class="agents" :aria-label="t('settings.integrations')" @change.stop>
          <IntegrationList :items="integrationRows" :picked="integration" @pick="integration = $event" @turn="turnOn" />
          <div class="ag-part own" data-h="pane" data-cut="8 8 8 8" data-alpha=".72">
            <div class="ag-in own fadey" data-hclip>
              <div class="agent-part own">
                <CodeHostPart v-if="integration === 'bitbucket' || integration === 'github'" :key="integration" :host="integration as 'bitbucket' | 'github'" />
                <ClickUpPart v-else-if="integration === 'clickup'" :seen="shown === 'integrations'" />
                <CalendarPart v-else-if="integration === 'calendar'" :seen="shown === 'integrations'" />
                <MailPart v-else-if="integration === 'mail'" :seen="shown === 'integrations'" />
                <GoogleChatPart v-else-if="integration === 'gchat'" :seen="shown === 'integrations'" />
              </div>
            </div>
          </div>
        </fieldset>

        <fieldset v-show="shown === 'phone'" :aria-label="t('phoneDoor.title')" @change.stop>
          <PhoneDoorPart :seen="shown === 'phone'" />
        </fieldset>
        <!-- Notifications' own: each change goes to the core by its own command (`@change.stop`).
             The sounds among them are the form's: picking one plays it and saves it, the button
             plays it again. -->
        <fieldset v-show="shown === 'notifications'" :aria-label="t('settings.notifications')" @change.stop>
          <NotificationsPage>
            <template #sounds>
              <div class="rows" role="group" aria-labelledby="notif-sounds">
                <div v-for="event in shownSounds" :key="event.id" class="row sound-row">
                  <span class="name">{{ t(event.label) }}</span>
                  <KitSelect
                    class="sound-pick"
                    align="end"
                    :label="t(event.label)"
                    :value="form.sounds[event.id] ?? ''"
                    :options="soundPicks"
                    :disabled="event.claude && !form.notify"
                    @pick="pickSound(event.id, $event)"
                  />
                  <button
                    type="button"
                    data-h="btn" data-quiet class="play"
                    :disabled="!form.sounds[event.id] || (event.claude && !form.notify)"
                    :aria-label="t('settings.playSound', { name: soundName(form.sounds[event.id] ?? '') })"
                    :title="t('settings.playSound', { name: soundName(form.sounds[event.id] ?? '') })"
                    @click="api.playSound(form.sounds[event.id] ?? '')"
                  >
                    <Icon name="play" :size="12" />
                  </button>
                </div>
              </div>
              <!-- The user's own: added from a file, played and taken out here. -->
              <div class="hook custom-sounds">
                <div class="hook-text">
                  <span id="custom-sounds">{{ t("settings.customSounds") }}</span>
                  <small>{{ t("settings.customSoundsHint") }}</small>
                </div>
                <button type="button" data-h="btn" class="control" :disabled="soundAdding" @click="addCustomSound()">
                  {{ t("settings.customSoundAdd") }}
                </button>
              </div>
              <div v-if="customSounds.length" class="rows" role="list" aria-labelledby="custom-sounds">
                <div v-for="sound in customSounds" :key="sound.id" class="row sound-row" role="listitem">
                  <span class="name" :title="sound.name">{{ sound.name }}</span>
                  <button
                    type="button"
                    data-h="btn" data-quiet class="play"
                    :aria-label="t('settings.playSound', { name: sound.name })"
                    :title="t('settings.playSound', { name: sound.name })"
                    @click="api.playSound(sound.id)"
                  >
                    <Icon name="play" :size="12" />
                  </button>
                  <button
                    type="button"
                    data-h="btn" data-quiet class="play"
                    :aria-label="t('settings.customSoundRemove', { name: sound.name })"
                    :title="t('settings.customSoundRemove', { name: sound.name })"
                    @click="api.removeCustomSound(sound.id)"
                  >
                    <Icon name="close" :size="11" />
                  </button>
                </div>
              </div>
              <p v-if="soundError" class="error">{{ soundError }}</p>
            </template>
          </NotificationsPage>
        </fieldset>

        <fieldset v-show="shown === 'editor'" :aria-label="t('settings.editor')">
          <div class="field">
            <span>{{ t("settings.openProjectsIn") }}</span>
            <KitSelect class="pick" align="end" :label="t('settings.openProjectsIn')" :value="form.editor" :options="EDITORS" @pick="pickOf('editor', $event)" />
          </div>

          <!-- Pitwall for VS Code: there or not in the chosen editor, how to get it, and why. -->
          <div class="hook">
            <div class="hook-text">
              <span class="hook-title">
                Pitwall for VS Code
                <span :class="['badge', { on: extension?.version }]">
                  {{ extension?.version ? t("settings.extInstalled", { version: extension.version }) : t("settings.extMissing") }}
                </span>
              </span>
              <small>{{ t("settings.extIntro") }}</small>
              <ul class="why">
                <li v-for="key in extensionWhy" :key="key">{{ t(key) }}</li>
              </ul>
              <small v-if="extension && !extension.version && !extension.marketplace">{{ t("settings.extVsixHint", { editor: editorName(form.editor) }) }}</small>
            </div>
            <button v-if="extension && !extension.version" type="button" data-h="btn" class="control hook-button" @click="api.openExtensionPage(form.editor)">
              {{ t(extension.marketplace ? "settings.extOpenPage" : "settings.extDownload") }}
            </button>
          </div>
        </fieldset>

        <!-- The terminal panel's own ways (General's fold until 2026-11-14), where Claude's tabs
             and ended sessions open ("Claude açılınca" was Claude › Sohbet's) and, since
             2026-11-15, the chat's own (Sohbet, under Claude until then). Where the panel
             stands has no row: every start puts it along the bottom, and its row's icons move it
             for the rest of the run (the user's word, 14 Nov). -->
        <fieldset v-show="shown === 'terminal'" :aria-label="t('settings.terminal')">
          <div class="hook">
            <div class="hook-text">
              <span id="terminal-unfold">{{ t("settings.terminal.unfold") }}</span>
              <small>{{ t(terminal.unfold === "double" ? "settings.terminal.unfoldHintDouble" : "settings.terminal.unfoldHint") }}</small>
            </div>
            <span data-h="seg" class="seg" role="group" aria-labelledby="terminal-unfold">
              <button v-for="choice in UNFOLDS" :key="choice.id" type="button" :aria-pressed="terminal.unfold === choice.id" @click="terminal.unfold !== choice.id && setTerminal({ unfold: choice.id })">
                {{ t(choice.label) }}
              </button>
            </span>
          </div>
          <!-- On unless turned off: a settings file from before it holds no value. -->
          <label data-h="row" class="check">
            <input type="checkbox" role="switch" data-h="switch" :checked="form.panelFoldOutside !== false" @change="form.panelFoldOutside = ($event.target as HTMLInputElement).checked" />
            <span>{{ t("settings.panelFoldOutside") }}</span>
          </label>

          <div class="section section-label">{{ t("settings.terminal.row") }}</div>
          <div class="hook">
            <div class="hook-text">
              <span>{{ t("settings.terminal.double") }}</span>
              <small>{{ t("settings.terminal.doubleHint") }}</small>
              <small v-if="doubleOff" class="warn-line">{{ t(agentKey("settings.terminal.doubleOff", doubleOff)) }}</small>
            </div>
            <KitSelect class="double" align="end" :label="t('settings.terminal.double')" :value="terminal.doubleClick" :options="doubleChoices" @pick="pickDouble" />
          </div>

          <!-- How much the idle agents of the panel's tabs may hold before the one idle longest rests
               (core/rest.rs; the user's word, 2026-12-01: 3 GB unless changed). This Mac's own:
               saved with the form, in no backup. -->
          <div class="section section-label">{{ t("settings.terminal.memory") }}</div>
          <div class="hook">
            <div class="hook-text">
              <span id="terminal-rest-above">{{ t("settings.terminal.restAbove") }}</span>
              <small>{{ t(agentsKey("settings.terminal.restAboveHint")) }}</small>
            </div>
            <span data-h="seg" class="seg" role="group" aria-labelledby="terminal-rest-above">
              <button v-for="gb in REST_ABOVE" :key="gb" type="button" :aria-pressed="restAbove === gb" @click="setRestAbove(gb)">
                {{ gb === 0 ? t("settings.terminal.restAboveNone") : t("settings.terminal.restAboveGb", { count: gb }) }}
              </button>
            </span>
          </div>

          <div class="section section-label">{{ t(agentsKey("settings.terminal.sessions")) }}</div>
          <!-- Claude's own: dimmed while it is off, as nothing of it opens then. -->
          <div :class="['hook', { off: !claudeOn }]">
            <div class="hook-text">
              <span id="terminal-chat-open">{{ t("chatSurface.settings.open") }}</span>
              <small>{{ t("chatSurface.settings.openHint") }}</small>
            </div>
            <span data-h="seg" class="seg" role="group" aria-labelledby="terminal-chat-open">
              <button v-for="choice in CHAT_OPENS" :key="choice.id" type="button" :disabled="!claudeOn" :aria-pressed="chatOpen === choice.id" @click="setChatOpen(choice.id)">
                {{ t(choice.label) }}
              </button>
            </span>
          </div>
          <div v-if="codexChatOn" class="hook">
            <div class="hook-text">
              <span id="terminal-codex-open">{{ t("chatSurface.settings.open.codex") }}</span>
              <small>{{ t("chatSurface.settings.openHint.codex") }}</small>
            </div>
            <span data-h="seg" class="seg" role="group" aria-labelledby="terminal-codex-open">
              <button v-for="choice in CHAT_OPENS" :key="choice.id" type="button" :aria-pressed="codexOpen === choice.id" @click="setCodexOpen(choice.id)">
                {{ t(choice.label) }}
              </button>
            </span>
          </div>
          <div v-if="antigravityChatOn" class="hook">
            <div class="hook-text">
              <span id="terminal-antigravity-open">{{ t("chatSurface.settings.open.antigravity") }}</span>
              <small>{{ t("chatSurface.settings.openHint.antigravity") }}</small>
            </div>
            <span data-h="seg" class="seg" role="group" aria-labelledby="terminal-antigravity-open">
              <button v-for="choice in CHAT_OPENS" :key="choice.id" type="button" :aria-pressed="antigravityOpen === choice.id" @click="setAntigravityOpen(choice.id)">
                {{ t(choice.label) }}
              </button>
            </span>
          </div>
          <!-- A finished session clicked on the Overview: what it last said in the call over the
               page, answered there, or its tab in the terminal panel (the user's word, 2026-12-04). -->
          <div class="hook">
            <div class="hook-text">
              <span id="terminal-finished">{{ t("settings.terminal.finished") }}</span>
              <small>{{ t("settings.terminal.finishedHint") }}</small>
            </div>
            <span data-h="seg" class="seg" role="group" aria-labelledby="terminal-finished">
              <button v-for="choice in FINISHED_OPENS" :key="choice.id" type="button" :aria-pressed="terminal.finished === choice.id" @click="terminal.finished !== choice.id && setTerminal({ finished: choice.id })">
                {{ t(choice.label) }}
              </button>
            </span>
          </div>
          <!-- The chat's own (Sohbet, Claude's tab's until 2026-11-15, the user's word): saved by its
               own command, never with the form. Claude's alone, so not shown while it is off, as
               under Claude's tab. -->
          <ChatSection v-if="claudeOn" />
        </fieldset>

        <!-- The Files windows' own ways (the user's word, 2026-11-14: a group of its own, to grow
             later). -->
        <fieldset v-show="shown === 'files'" :aria-label="t('settings.files')">
          <!-- On unless turned off: a settings file from before it holds no value. -->
          <label data-h="row" class="check">
            <input type="checkbox" role="switch" data-h="switch" :checked="form.filesFoldOutside !== false" @change="form.filesFoldOutside = ($event.target as HTMLInputElement).checked" />
            <span>{{ t("settings.filesFoldOutside") }}</span>
          </label>
          <!-- The canvases' window floats beside them (the user's word, 2026-12-24); Windows' own
               window is left alone by a click outside it. -->
          <label v-if="snapshot?.canvasWindow && canvasHost() === 'main'" data-h="row" class="check">
            <input type="checkbox" role="switch" data-h="switch" :checked="form.canvasFoldOutside !== false" @change="form.canvasFoldOutside = ($event.target as HTMLInputElement).checked" />
            <span>{{ t("settings.canvasFoldOutside") }}</span>
          </label>
          <label v-if="snapshot?.canvasWindow" data-h="row" class="check">
            <input type="checkbox" role="switch" data-h="switch" :checked="form.canvasAutoOpen !== false" @change="form.canvasAutoOpen = ($event.target as HTMLInputElement).checked" />
            <span>{{ t("settings.canvasAutoOpen") }}</span>
          </label>
        </fieldset>

        <!-- How Pitwall is drawn (a tab of its own since 2026-12-13, General's first part until then):
             the theme, the look and the ground, then when the road moves. -->
        <fieldset v-show="shown === 'appearance'" :aria-label="t('settings.appearance')">
          <!-- Its pick is saved by `setTheme`: a `change` of its own never reaches the form. -->
          <div class="theme hook" role="group" aria-labelledby="settings-theme" @change.stop>
            <div class="hook-text"><span id="settings-theme">{{ t("theme.label") }}</span></div>
            <ThemeSwitch :model-value="form.theme" @update:model-value="setTheme" />
          </div>
          <!-- Kalite or Performans, in both themes: this Mac's own, in no backup. -->
          <div class="hook">
            <div class="hook-text">
              <span id="look-mode">{{ t("settings.look") }}</span>
              <small>{{ t("settings.lookHint") }}</small>
            </div>
            <span data-h="seg" class="seg" role="group" aria-labelledby="look-mode">
              <button v-for="choice in LOOKS" :key="choice.id" type="button" :aria-pressed="lookShown === choice.id" @click="setLook(choice.id)">
                {{ t(choice.label) }}
              </button>
            </span>
          </div>
          <!-- In both themes: by day the road is the dusk's. Under Performans it never moves, so its
               scene can't be picked. -->
          <div class="hook">
            <div class="hook-text">
              <span id="ground-mode">{{ t("settings.ground") }}</span>
              <small>{{ t("settings.groundHint") }}</small>
            </div>
            <span data-h="seg" class="seg" role="group" aria-labelledby="ground-mode">
              <button
                v-for="choice in GROUNDS"
                :key="choice.id"
                type="button"
                :aria-pressed="groundShown === choice.id"
                :disabled="lookShown === 'performance' && choice.id === 'scene'"
                @click="setGround(choice.id)"
              >
                {{ t(choice.label) }}
              </button>
            </span>
          </div>

          <!-- When the road moves: it can be picked only while it does (Kalite, on Sahne). -->
          <div class="section section-label">{{ t("settings.motion") }}</div>
          <div class="field motion-lead">
            <small>{{ t(roadMoves ? "settings.motionHint" : reduced && groundShown === "scene" ? "settings.motionReduced" : "settings.motionOff") }}</small>
          </div>
          <div v-for="row in MOTION_ROWS" :key="row.id" :class="['hook', { off: !roadMoves }]">
            <div class="hook-text">
              <span :id="`motion-${row.id}`">{{ t(row.label) }}</span>
              <small>{{ t(row.hint) }}</small>
            </div>
            <span data-h="seg" class="seg" role="group" :aria-labelledby="`motion-${row.id}`">
              <button v-for="choice in row.choices" :key="choice.id" type="button" :aria-pressed="motionShown[row.id] === choice.id" :disabled="!roadMoves" @click="setMotion({ [row.id]: choice.id })">
                {{ t(choice.label) }}
              </button>
            </span>
          </div>
          <div :class="['hook', { off: !roadMoves }]">
            <div class="hook-text">
              <span id="motion-idle">{{ t("settings.motion.idle") }}</span>
              <small>{{ t("settings.motion.idleHint") }}</small>
            </div>
            <span data-h="seg" class="seg" role="group" aria-labelledby="motion-idle">
              <button v-for="seconds in IDLES" :key="seconds" type="button" :aria-pressed="motionShown.idle === seconds" :disabled="!roadMoves" @click="setMotion({ idle: seconds })">
                {{ seconds ? t("settings.motion.idleAfter", { count: seconds }) : t("settings.motion.idleNever") }}
              </button>
            </span>
          </div>
        </fieldset>

        <!-- Longer than the dialog: it scrolls in the tab's room, its later parts under their labels. -->
        <fieldset v-show="shown === 'general'" :aria-label="t('settings.general')">
          <div class="field">
            <span>{{ t("settings.language") }}</span>
            <KitSelect class="pick" align="end" :label="t('settings.language')" :value="form.language ?? 'system'" :options="languages" @pick="pickOf('language', $event)" />
          </div>
          <label data-h="row" class="check">
            <input v-model="form.launchAtLogin" type="checkbox" role="switch" data-h="switch" />
            <span>{{ t("settings.launchAtLogin") }}</span>
          </label>
          <!-- With the agents, the menu bar counts every one's sessions: the count is General's. -->
          <label v-if="agentsTab && !isWindows" data-h="row" class="check">
            <input v-model="form.claudesInBar" type="checkbox" role="switch" data-h="switch" />
            <span>{{ t(isMac ? 'settings.sessionsInBar' : 'settings.sessionsInBar.tray') }}</span>
          </label>
          <label data-h="row" class="check">
            <input v-model="form.shortcut" type="checkbox" role="switch" data-h="switch" />
            <span>{{ t("settings.shortcutToggle") }}</span>
          </label>
          <div class="shortcut">
            <span class="shortcut-label">{{ t("settings.shortcut") }}</span>
            <!-- Under Wayland the desktop gives the keys: only shown here. -->
            <kbd v-if="deskGivesKeys()" data-h="field" class="recorder">{{ shortcutShown("quick-switcher", form.shortcutKeys) || t("settings.shortcutNoKeys") }}</kbd>
            <button
              v-else
              type="button"
              data-h="field" :class="['recorder', { live: recording }]"
              :aria-label="t(recording ? 'settings.shortcutRecording' : 'settings.shortcutChange')"
              @click="recording ? cancelRecording() : startRecording()"
            >
              <template v-if="recording">{{ held || t("settings.shortcutPress") }}</template>
              <template v-else>{{ shortcutLabel(form.shortcutKeys) }}</template>
            </button>
            <small v-if="recording">{{ t("settings.shortcutHint", { ...shortcutModifiers(), esc: keys("Escape") }) }}</small>
            <small v-else-if="desk?.shortcuts">{{ t(desk.shortcuts.asking ? "settings.shortcutAsking" : desk.shortcuts.portal ? "settings.shortcutSystem" : "settings.shortcutXwayland") }}</small>
          </div>
          <p v-if="shortcutError" class="error">{{ shortcutError }}</p>
          <!-- Saved by its own commands. -->
          <WaitingShortcut @change.stop />

          <button type="button" data-h="btn" data-ghostbtn class="control quiet" @click="emit('openSetup')">{{ t("settings.openSetup") }}</button>
          <div class="field">
            <label class="check">
              <input v-model="form.autoUpdate" type="checkbox" role="switch" data-h="switch" />
              <span>{{ t("settings.autoUpdate") }}</span>
            </label>
            <small>{{ t("settings.autoUpdateHint") }}</small>
          </div>

          <div class="section section-label">{{ t("settings.startup") }}</div>
          <div class="hook">
            <div class="hook-text">
              <span id="resume-mode">{{ t("resume.title") }}</span>
              <small>{{ t("settings.resumeHint") }}</small>
            </div>
            <span data-h="seg" class="seg" role="group" aria-labelledby="resume-mode">
              <button v-for="mode in RESUME" :key="mode.id" type="button" :aria-pressed="form.resume === mode.id" @click="setResume(mode.id)">
                {{ t(mode.label) }}
              </button>
            </span>
          </div>

          <!-- Each its own part, label and rows, saved by its own commands (`@change.stop`). -->
          <div @change.stop>
            <FlagSection :sessions="sessionsAtQuit" @sessions="setSessionsAtQuit" />
            <TowerSection />
            <CliSection />
          </div>

          <!-- The backup's own: its dialogs' boxes are no settings for the form to save (`@change.stop`). -->
          <div class="section section-label">{{ t("backup.section") }}</div>
          <div @change.stop>
            <BackupSection @imported="missing?.load()" />
          </div>

          <!-- Drawn only while a project's folder is gone. -->
          <MissingProjects ref="missing" :active="tab === 'general'">
            <div class="section section-label">{{ t("missing.section") }}</div>
          </MissingProjects>
        </fieldset>

        <section v-show="shown === 'about'" class="about" :aria-label="t('settings.about')">
          <div class="app">
            <PitwallGlyph :size="60" />
            <div class="app-text">
              <span class="app-name">Pitwall</span>
              <span v-if="version" class="version-row">
                <small>{{ t("about.version", { version }) }}</small>
                <button v-if="hasNotes" type="button" class="link" @click="emit('openWhatsNew')">{{ t("about.whatsNew") }}</button>
              </span>
              <!-- Where the app's own update stands, and at the row's right the one thing to do about it. -->
              <small v-if="updateLine" class="update-line">{{ updateLine }}</small>
              <span
                v-if="downloadShare !== null"
                class="update-bar"
                data-h="bar"
                :data-v="Math.round(downloadShare)"
                role="progressbar"
                :aria-label="t('about.update.progress')"
                :aria-valuenow="Math.round(downloadShare)"
                aria-valuemin="0"
                aria-valuemax="100"
              ></span>
            </div>
            <button
              v-if="update?.status === 'idle' || update?.status === 'checking'"
              type="button"
              data-h="btn" class="control about-button"
              :disabled="update.status === 'checking'"
              :aria-busy="update.status === 'checking'"
              @click="checkUpdate"
            >
              <!-- The label keeps its room under the spinner: the button never changes width. -->
              <span :class="{ hidden: update.status === 'checking' }">{{ t("about.update.check") }}</span>
              <Spinner v-if="update.status === 'checking'" class="over" :size="12" />
            </button>
            <button v-else-if="update?.status === 'ready'" type="button" data-h="btn" data-primary class="control primary about-button" @click="emit('openUpdate')">{{ t("common.restart") }}</button>
            <button v-else-if="update?.status === 'available'" type="button" data-h="btn" class="control about-button" @click="api.openLink('releases')">{{ t("update.openPage") }}</button>
            <button v-else-if="update?.status === 'failed'" type="button" data-h="btn" class="control about-button" @click="checkUpdate">{{ t("about.update.retry") }}</button>
          </div>
          <p class="about-text">{{ t(isMac ? "about.blurb" : "about.blurb.tray") }}</p>

          <div class="about-block">
            <div class="about-block-text">
              <span>{{ t("about.madeBy") }}</span>
              <small>{{ t("about.bio") }}</small>
            </div>
            <button type="button" data-h="btn" class="control about-button" @click="api.openLink('site')">
              aenzenith.com
              <Icon name="external" :size="13" />
            </button>
          </div>

          <div class="about-block">
            <div class="about-block-text">
              <span>{{ t("about.support") }}</span>
              <small>{{ t("about.supportText") }}</small>
            </div>
            <button type="button" data-h="btn" class="control about-button coffee" @click="api.openLink('coffee')">
              <Icon name="coffee" :size="15" />
              {{ t("about.coffee") }}
            </button>
          </div>
        </section>

        <p v-if="error" class="error">{{ error }}</p>
      </form>
      </section>
    </div>
  </dialog>
</template>

<style scoped src="./settings/settings.css"></style>
<style scoped>
/* A dialog over the window, like the command dialog. */
/* Fixed height, so switching tabs never resizes it. */
.settings {
  width: min(1060px, calc(100vw - 110px));
  height: min(712px, calc(100vh - 96px));
  max-width: none;
  max-height: none;
  padding: 0;
  color: var(--ink);
  font-size: 13px;
  -webkit-user-select: none;
  user-select: none;
}

.settings[open] {
  display: flex;
  flex-direction: column;
  animation: pop 0.16s ease-out;
}

/* On the night's road (styles/night.css): a sheet of glass over the window (`night-glass`: the blur
   is a layer of its own, so the (i) popovers inside it still open where they are asked to), lit
   along its top edge; its tabs' rail a shade lighter, the tab shown on a faint fill in a hairline. */



.head {
  height: 38px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 8px 0 16px;
}

.heading {
  flex-grow: 1;
  font-size: 13px;
  font-weight: 600;
  color: var(--strong);
}

.close {
  width: 26px;
  height: 26px;
}


.frame {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  gap: 12px;
  padding: 0 14px 14px;
}

.rail {
  width: 204px;
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  padding: 10px 8px;
}

/* Takes the room the version's foot leaves; in a window too short for every tab, it scrolls and the
   foot stays whole. */
.tabs {
  flex: 1 1 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
  overflow-y: auto;
  overscroll-behavior: contain;
}

.tabs button {
  height: 34px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 11px;
  padding: 0 10px 0 12px;
  font-size: 13px;
  color: var(--soft);
  text-align: left;
  white-space: nowrap;
}

.tabs button:hover {
  color: var(--lit);
}

.tabs button.on {
  color: var(--strong);
  font-weight: 500;
}

/* One width for every icon, so the labels line up. */
.tab-icon {
  width: 16px;
  display: inline-flex;
  justify-content: center;
  flex-shrink: 0;
  color: var(--muted);
}

.tabs button.on .tab-icon {
  color: var(--soft);
}

/* Pitwall's own version at the rail's foot, under the tabs' list (which takes the room left): a
   rule over it, the version and where its update stands, and at its right the one thing to do. */
.release {
  position: relative;
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  padding: 12px 2px 0;
}

.release-rule {
  position: absolute;
  left: 4px;
  right: 4px;
  top: 0;
}

.release-row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding-left: 10px;
}

/* Gives way to the button beside it; a long line wraps. */
.release-text {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.release-version {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  font-size: 12.5px;
  color: var(--ink);
}

.release-dot {
  width: 7px;
  height: 7px;
}

.release-text small {
  font-size: 11px;
  line-height: 1.35;
  color: var(--muted);
}

.release-text small.ok {
  color: var(--run-text);
}

.release-act,
.release-go {
  border: 0;
  background: transparent;
}

.release-go {
  height: 26px;
  padding: 0 10px;
  font-size: 12px;
}

.release-bar {
  height: 4px;
  margin: 8px 4px 2px 10px;
}

/* The tab's sheet: its name over it, its rows scrolling under. */
.main {
  flex: 1 1 auto;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

.main-head {
  flex-shrink: 0;
  padding: 18px 30px 8px;
}

.main-head h2 {
  margin: 0;
  font-size: 18px;
  font-weight: 600;
  letter-spacing: -0.01em;
  color: var(--strong);
}

.body {
  flex: 1 1 auto;
  min-width: 0;
  min-height: 0;
  padding: 0 30px 26px;
  display: flex;
  flex-direction: column;
  overflow-y: auto;
  overscroll-behavior: contain;
}

/* The Agents tab (the canvas's): under the tab's name, the list down its left and beside it the
   agent's part on a pane of its own, which holds still and scrolls inside, so its glass ends where
   the sheet does. */
.body.split {
  padding-bottom: 20px;
  overflow: hidden;
}

fieldset.agents {
  flex: 1 1 auto;
  min-height: 0;
  max-width: none;
  margin-top: 2px;
  display: grid;
  grid-template-columns: 196px minmax(0, 1fr);
  align-items: stretch;
  gap: 18px;
}

/* In a narrow window the list lies over the pane instead: beside it the part's words and controls
   would run over each other. */
@media (max-width: 1100px) {
  .main:has(> .split) > .main-head {
    padding-top: 12px;
  }

  fieldset.agents {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: auto minmax(0, 1fr);
    gap: 10px;
  }

  fieldset.agents > :deep(.agent-list) {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
  }

  fieldset.agents > :deep(.agent-list) .agent-row {
    height: 46px;
    gap: 6px;
    padding-right: 6px;
  }

  fieldset.agents > :deep(.agent-list) .agent-pick {
    gap: 8px;
    padding-left: 8px;
  }

  fieldset.agents > :deep(.agent-list) > :not(.agent-row) {
    grid-column: 1 / -1;
  }
}

/* Claude's tab as it always was: the pane and its room are no boxes, its rows the fieldset's own. */
.ag-part:not(.own),
.ag-in:not(.own),
.agent-part:not(.own) {
  display: contents;
}

.ag-part.own {
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

.ag-in.own {
  flex: 1 1 auto;
  min-height: 0;
  padding: 18px 22px 16px;
  overflow-x: hidden;
  overflow-y: auto;
  overscroll-behavior: contain;
}

/* The canvas's .fadey: its words fade out at the room's edges as they scroll past them. */
.ag-in.fadey {
  -webkit-mask-image: linear-gradient(180deg, transparent 0, #000 10px, #000 calc(100% - 18px), transparent 100%);
  mask-image: linear-gradient(180deg, transparent 0, #000 10px, #000 calc(100% - 18px), transparent 100%);
}

/* The part's rows stand one under the other, as the tab's own do; its parts under their names. */
.agent-part.own {
  display: flex;
  flex-direction: column;
}

.agent-part.own > * {
  flex-shrink: 0;
}

/* A part's name in the pane: as a tab's, a little closer to what came before. */
.agent-part .part-label {
  margin: 18px 0 4px;
}

/* The hook under its name: what it is and how it stands, what to know, then the one thing to do. */
.hook.stack {
  flex-direction: column;
  align-items: stretch;
  gap: 4px;
  padding: 12px 0 6px;
}

.hook.stack > .hook-title {
  margin-bottom: 2px;
  font-size: 13px;
  color: var(--ink);
}

.hook.stack > small {
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--muted);
}

.hook.stack > small.event {
  color: var(--faint);
}

.hook.stack > small.event > span {
  font-family: var(--mono, var(--font-mono));
}

.hook.stack > .buttons {
  margin-top: 12px;
  flex-wrap: wrap;
  align-items: center;
}

@keyframes pop {
  from {
    opacity: 0;
    transform: translateY(6px) scale(0.98);
  }
}

/* At its own height: a tab longer than its room scrolls there, it is never squeezed. */
fieldset {
  flex-shrink: 0;
  min-width: 0;
  max-width: 760px;
  margin: 0;
  padding: 0;
  border: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

/* A part's label sits closer to what it names than the rows do to each other. */
fieldset > .section-label {
  margin: 20px 0 2px;
}

fieldset > .section-label:first-child {
  margin-top: 6px;
}

.motion-lead {
  margin-top: -4px;
}

.theme {
  display: flex;
}

.field {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  align-items: center;
  column-gap: 18px;
  row-gap: 3px;
  min-height: 46px;
  padding: 8px 0;
  font-size: 13px;
  color: var(--ink);
}

.field > :not(span):not(small):not(.check) {
  grid-column: 2;
  grid-row: 1 / span 2;
}

.field > .check {
  grid-column: 1 / -1;
  min-height: 0;
  padding: 0;
}

.field small {
  grid-column: 1;
  font-size: 11.5px;
  color: var(--muted);
  line-height: 1.5;
}

input:not([type="checkbox"]) {
  height: 28px;
  max-width: 320px;
  padding: 0 10px;
  color: var(--ink);
  font: inherit;
  font-size: 12.5px;
  outline: none;
  -webkit-user-select: text;
  user-select: text;
}

/* A pick from a list (KitSelect) at its row's end. */
.pick {
  min-width: 168px;
  max-width: 320px;
}

.check {
  display: flex;
  flex-direction: row-reverse;
  justify-content: space-between;
  align-items: center;
  gap: 18px;
  min-height: 46px;
  padding: 8px 0;
  font-size: 13px;
  line-height: 1.35;
  color: var(--ink);
}


/* A box that can't be ticked as things stand. */
/* A line that turns its switch from end to end: the kit lights it under the pointer, a little wider
   than its words. */
.check[data-h="row"] {
  margin: 0 -12px;
  padding: 8px 12px;
}

.check:has(input:disabled) {
  color: var(--faint);
}

.hint {
  font-size: 11.5px;
  color: var(--muted);
  line-height: 1.5;
}

/* Event, its sound, and a button to hear it: a line of Notifications' list. */
.sound-pick {
  flex: none;
  width: 210px;
}

.play {
  width: 26px;
  height: 26px;
}


.play:disabled {
  opacity: 0.35;
}

kbd,
code {
  font-family: var(--font-mono);
  font-size: 12px;
}

.why {
  margin: 0;
  padding-left: 16px;
  display: flex;
  flex-direction: column;
  gap: 4px;
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--muted);
}

/* The label never wraps; the text column gives way instead. */
.hook-button {
  flex-shrink: 0;
  white-space: nowrap;
}

/* The hook gone quiet while Claude works: a warning's colour, on its badge and its line. */
.badge.warn {
  color: var(--warn-text);
}

.hook small.quiet-line {
  color: var(--warn-text);
}

/* Settings › Terminal: the double click's menu at its row's end, as wide in every language; the
   line under its name when the agent of the choice made is off. */
.double {
  flex: none;
  width: 230px;
}

.hook small.warn-line {
  color: var(--warn-text);
}

/* A row of Claude's while Claude is off. */
.hook.off .hook-text > span {
  color: var(--faint);
}

.hook.off .seg {
  opacity: 0.5;
}

/* One choice of a row that can't be picked now (Zemin's Sahne under Performans): faint, the others
   as they are. */
.seg > button:disabled {
  color: var(--off);
}

/* A whole row that can't be picked now is faint by its seg alone (.hook.off .seg, above), so what is
   picked in it can still be read. */
.hook.off .seg > button:disabled {
  color: var(--muted);
}

.hook.off .seg > button[aria-pressed="true"]:disabled {
  color: var(--strong);
}

.folder {
  display: flex;
  align-items: center;
  gap: 8px;
}

.folder-path {
  flex: 1 1 auto;
  min-width: 0;
  max-width: 320px;
  font-family: var(--mono, var(--font-mono));
  font-size: 12px;
  color: var(--soft);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.folder-path.unset {
  font-family: var(--font);
  color: var(--faint);
}

/* Asked before the projects folder changes while tabs are open in it. */
.root-ask {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 4px;
}

.root-ask-text {
  flex: 1 1 auto;
  min-width: 0;
  font-size: 12px;
  line-height: 1.45;
  color: var(--soft);
}

.shortcut {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  column-gap: 18px;
  row-gap: 3px;
  min-height: 46px;
  padding: 8px 0;
  font-size: 13px;
  color: var(--ink);
}

.shortcut-label {
  flex: 1;
  min-width: 0;
}

.shortcut small {
  flex-basis: 100%;
  font-size: 11.5px;
  color: var(--muted);
}



/* A way to somewhere else, not a setting: smaller, and no ground of its own until the pointer is
   on it. */
.control.quiet {
  align-self: flex-start;
  margin: 8px 0;
}


.about {
  padding-top: 8px;
  display: flex;
  flex-direction: column;
  gap: 18px;
  max-width: 760px;
}

.app {
  display: flex;
  align-items: center;
  gap: 14px;
  color: var(--strong);
}

.app-text {
  flex-grow: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.app-name {
  font-size: 17px;
  font-weight: 600;
}

.app-text small {
  font-size: 11.5px;
  color: var(--muted);
}

/* The version, and beside it the way to its notes. */
.version-row {
  display: flex;
  align-items: baseline;
  gap: 10px;
}

.version-row small {
  flex-shrink: 0;
  white-space: nowrap;
}

/* A link in the row's flow. */
.link {
  min-width: 0;
  padding: 0;
  border: 0;
  background: transparent;
  font-size: 12px;
  color: var(--soft);
  text-decoration: underline;
  text-decoration-color: var(--line);
  text-underline-offset: 3px;
  overflow: hidden;
  text-overflow: ellipsis;
}

.link:hover {
  color: var(--lit);
  text-decoration-color: currentColor;
}

/* A long one wraps beside its button. */
.update-line {
  line-height: 1.5;
}

/* The download so far: a thin neutral bar, no state colour. */
.update-bar {
  display: block;
  height: 6px;
  margin-top: 8px;
}


.about-text {
  margin: 0;
  font-size: 12.5px;
  line-height: 1.55;
  color: var(--muted);
}

.about-block {
  display: flex;
  align-items: center;
  gap: 18px;
  min-height: 46px;
  padding: 8px 0;
}

.about-block-text {
  flex-grow: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 3px;
  font-size: 13px;
  color: var(--ink);
}

.about-block-text small {
  font-size: 11.5px;
  color: var(--muted);
  line-height: 1.5;
}

/* Its own colour: in the app's row the name's brighter white would reach it. */
.about-button {
  position: relative;
  flex-shrink: 0;
  white-space: nowrap;
}

.coffee :deep(svg) {
  color: var(--coffee);
}
</style>
