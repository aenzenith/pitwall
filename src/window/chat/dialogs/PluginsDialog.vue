<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";

import Icon from "../../../components/Icon.vue";
import KitSelect, { type KitOption } from "../../../components/KitSelect.vue";
import Spinner from "../../../components/Spinner.vue";
import { tokenText } from "../../../lib/day";
import { t, type Key } from "../../../lib/i18n";
import {
  plugins,
  PLUGIN_SCOPES,
  type InstalledPlugin,
  type Marketplace,
  type OfferedPlugin,
  type PluginAct,
  type PluginDetails,
  type PluginOption,
  type PluginOutcome,
  type PluginScope,
  type ShownCommand,
} from "../../../lib/chat/plugins";
import { api } from "../../../lib/store";
import DialogFrame from "./DialogFrame.vue";
import { errorText, projectName, useListNav, type DialogProps } from "./shared";

/**
 * Plugins (Y1): what is installed for the chat's account and project (Kurulu), what the
 * marketplaces offer (Keşfet, searched in the core, a page at a time) and the marketplaces
 * themselves. Everything is done by Claude Code's own CLI through the core (`core/plugins.rs`):
 * an install asks where first and says what a plugin may do; a command a marketplace declares is
 * shown and runs only on a yes; a plugin shared with the project is turned off for the user alone
 * or removed for everyone, as the user picks. What changed reaches this chat at Bitti
 * (`reload_plugins`): one that would empty the prompt cache asks first.
 */
const props = defineProps<DialogProps>();
const emit = defineEmits<{ close: [] }>();

type Tab = "installed" | "discover" | "markets";
type Said = { tone: "ok" | "bad"; text: string };

const frame = ref<InstanceType<typeof DialogFrame> | null>(null);
const listEl = ref<HTMLElement | null>(null);
const searchEl = ref<HTMLInputElement | null>(null);

// `/plugin marketplace …` opens the marketplaces, `/plugin install <words>` a search for them.
const argWords = (props.arg ?? "").trim().split(/\s+/).filter(Boolean);
const tab = ref<Tab>(argWords[0] === "marketplace" || argWords[0] === "marketplaces" ? "markets" : argWords[0] === "install" || argWords[0] === "discover" ? "discover" : "installed");

/** Something changed for Claude Code: this chat takes it at Bitti. */
const changed = ref(false);
/** Per row (`rowKey`): what the last act on it came to. */
const said = reactive<Record<string, Said>>({});
/** `<rowKey>:<act>` while one is under way; one at a time. */
const busy = ref<string | null>(null);

const FAILURES: Record<string, Key> = {
  not_found: "chatDialog.plugins.fail.notFound",
  error_not_found: "chatDialog.plugins.fail.notFound",
  git_missing: "chatDialog.plugins.fail.git",
  clone_timed_out: "chatDialog.plugins.fail.timeout",
};

function failText(outcome: PluginOutcome): string {
  const code = outcome.code ?? "";
  const key = FAILURES[code] ?? (code.startsWith("command_source") || code.startsWith("entry_helper") ? "chatDialog.plugins.fail.command" : "chatDialog.plugins.fail.other");
  return [t(key), outcome.detail].filter(Boolean).join(" ");
}

const SCOPE_WORDS: Record<string, Key> = {
  user: "chatDialog.plugins.scope.user",
  project: "chatDialog.plugins.scope.project",
  local: "chatDialog.plugins.scope.local",
  managed: "chatDialog.plugins.scope.managed",
};
const scopeWord = (scope: string): string => (SCOPE_WORDS[scope] ? t(SCOPE_WORDS[scope]) : scope);

const PARTS: Record<string, Key> = {
  skills: "chatDialog.plugins.part.skills",
  agents: "chatDialog.plugins.part.agents",
  commands: "chatDialog.plugins.part.commands",
  hooks: "chatDialog.plugins.part.hooks",
  mcp: "chatDialog.plugins.part.mcp",
  lsp: "chatDialog.plugins.part.lsp",
};

/* ---------- Kurulu ---------- */

const installed = ref<InstalledPlugin[] | null>(null);
const installedError = ref<string | null>(null);
const loadingInstalled = ref(false);

async function loadInstalled(): Promise<void> {
  loadingInstalled.value = true;
  installedError.value = null;
  try {
    installed.value = await plugins.installed(props.id);
  } catch (reason) {
    installedError.value = errorText(reason);
  } finally {
    loadingInstalled.value = false;
  }
}

const rowKey = (plugin: InstalledPlugin) => `${plugin.id}:${plugin.scope}`;
const own = computed(() => (installed.value ?? []).filter((plugin) => !plugin.builtin));
const builtins = computed(() => (installed.value ?? []).filter((plugin) => plugin.builtin));
/** In the list's order, for the keyboard: the user's, then Claude Code's own. */
const installedRows = computed(() => [...own.value, ...builtins.value]);
const installedIds = computed(() => new Set((installed.value ?? []).map((plugin) => plugin.id)));

/** Why a plugin didn't load, as the chat's latest `system/init` said. */
function failureOf(plugin: InstalledPlugin): string | null {
  const errors = props.info?.pluginErrors ?? [];
  const found = errors.find((error) => error.plugin === plugin.id || error.plugin === plugin.name || error.plugin.startsWith(`${plugin.name}@`));
  return found ? found.message || t("chatDialog.plugins.failed") : null;
}

const opened = ref<string | null>(null);
const details = reactive<Record<string, PluginDetails | null>>({});

async function loadDetails(id: string): Promise<void> {
  if (id in details) return;
  details[id] = null;
  try {
    details[id] = await plugins.details(props.id, id);
  } catch {
    details[id] = { parts: [], alwaysOn: null };
  }
}

function toggleOpen(key: string, id: string): void {
  opened.value = opened.value === key ? null : key;
  removing.value = null;
  if (form.value && form.value.key !== opened.value) form.value = null;
  if (opened.value) void loadDetails(id);
}

/** A command a marketplace declares, waiting for the user's yes before the act runs again. */
const confirm = ref<{ key: string; act: PluginAct; command: ShownCommand } | null>(null);

async function run(key: string, act: PluginAct): Promise<boolean> {
  if (busy.value) return false;
  busy.value = `${key}:${act.kind}`;
  delete said[key];
  try {
    const outcome = await plugins.act(props.id, act);
    if (outcome.ok) {
      if (act.kind === "update") said[key] = { tone: "ok", text: t(outcome.update === "up_to_date" ? "chatDialog.plugins.upToDate" : "chatDialog.plugins.updated") };
      if (act.kind === "install") said[key] = { tone: "ok", text: t("chatDialog.plugins.installedNow") };
      if (!(act.kind === "update" && outcome.update === "up_to_date")) changed.value = true;
      confirm.value = null;
      await loadInstalled();
      return true;
    }
    if (outcome.command && (act.kind === "install" || act.kind === "update")) confirm.value = { key, act, command: outcome.command };
    else said[key] = { tone: "bad", text: failText(outcome) };
  } catch (reason) {
    said[key] = { tone: "bad", text: errorText(reason) };
  } finally {
    busy.value = null;
  }
  return false;
}

/** The command was seen: the act again, with its hash. */
function accept(): void {
  const waiting = confirm.value;
  if (!waiting || (waiting.act.kind !== "install" && waiting.act.kind !== "update")) return;
  void run(waiting.key, { ...waiting.act, accept: waiting.command.sha });
}

const changeable = (plugin: InstalledPlugin): plugin is InstalledPlugin & { scope: PluginScope } => (PLUGIN_SCOPES as string[]).includes(plugin.scope);

function onSwitch(plugin: InstalledPlugin, event: Event): void {
  const box = event.target as HTMLInputElement;
  const on = box.checked;
  box.checked = plugin.enabled;
  if (!changeable(plugin)) return;
  void run(rowKey(plugin), { kind: on ? "enable" : "disable", plugin: plugin.id, scope: plugin.scope });
}

/** The row whose removal waits for a yes (one shared with the project: for whom). */
const removing = ref<string | null>(null);

/* ---------- Seçenekler (P2) ---------- */

type Form = { key: string; plugin: string; fields: PluginOption[]; values: Record<string, string>; first: Record<string, string>; error: string | null; saving: boolean; loading: boolean };
const form = ref<Form | null>(null);

/** One of a list: the kit's pick, with an empty first choice where it may be left out. */
const listed = (field: PluginOption): boolean => field.kind !== "boolean" && field.choices.length > 0 && !field.multiple;
function choicesOf(field: PluginOption): KitOption[] {
  const own = field.choices.map((choice) => ({ value: choice, label: choice }));
  return field.required ? own : [{ value: "", label: t("chatInput.elicit.none"), quiet: true }, ...own];
}

async function openOptions(plugin: InstalledPlugin): Promise<void> {
  const key = rowKey(plugin);
  if (form.value?.key === key) {
    form.value = null;
    return;
  }
  form.value = { key, plugin: plugin.id, fields: [], values: {}, first: {}, error: null, saving: false, loading: true };
  try {
    const fields = await plugins.options(props.id, plugin.id);
    if (form.value?.key !== key) return;
    const values: Record<string, string> = {};
    for (const field of fields) values[field.key] = field.secret ? "" : (field.value ?? (field.kind === "boolean" ? "false" : ""));
    form.value = { ...form.value, fields, values, first: { ...values }, loading: false };
  } catch (reason) {
    if (form.value?.key === key) form.value = { ...form.value, error: errorText(reason), loading: false };
  }
}

async function saveOptions(): Promise<void> {
  const current = form.value;
  if (!current || current.saving) return;
  // Only what was filled in or changed goes; a secret left empty keeps what it holds.
  const values: Record<string, string> = {};
  for (const field of current.fields) {
    const value = current.values[field.key] ?? "";
    if (field.secret ? value !== "" : value !== current.first[field.key]) values[field.key] = value;
  }
  if (!Object.keys(values).length) {
    form.value = null;
    return;
  }
  current.saving = true;
  current.error = null;
  try {
    const saved = await plugins.saveOptions(props.id, current.plugin, values);
    if (saved.ok) {
      said[current.key] = { tone: "ok", text: t("chatDialog.plugins.optionsSaved") };
      changed.value = true;
      form.value = null;
      return;
    }
    const field = current.fields.find((each) => each.key === saved.option);
    current.error = [saved.option ? t("chatDialog.plugins.optionRefused", { option: field?.title ?? saved.option }) : t("chatDialog.plugins.fail.other"), saved.detail].filter(Boolean).join(" ");
  } catch (reason) {
    current.error = errorText(reason);
  } finally {
    current.saving = false;
  }
}

/* ---------- Keşfet ---------- */

const query = ref(tab.value === "discover" ? argWords.slice(1).join(" ") : "");
const offered = ref<OfferedPlugin[]>([]);
const total = ref(0);
const finding = ref(false);
const findError = ref<string | null>(null);
const searched = ref(false);
let findSeq = 0;
let findTimer: ReturnType<typeof setTimeout> | undefined;

async function find(more = false): Promise<void> {
  const mine = ++findSeq;
  finding.value = true;
  findError.value = null;
  try {
    const page = await plugins.find(props.id, query.value.trim(), more ? offered.value.length : 0);
    if (mine !== findSeq) return;
    offered.value = more ? [...offered.value, ...page.items] : page.items;
    total.value = page.total;
    searched.value = true;
  } catch (reason) {
    if (mine === findSeq) findError.value = errorText(reason);
  } finally {
    if (mine === findSeq) finding.value = false;
  }
}

watch(query, () => {
  clearTimeout(findTimer);
  findTimer = setTimeout(() => void find(), 180);
});

/** Where the plugin opened in Keşfet goes (P1). */
const scope = ref<PluginScope>("user");
const SCOPE_CHOICES: { id: PluginScope; name: Key; note: Key }[] = [
  { id: "user", name: "chatDialog.plugins.where.user", note: "chatDialog.plugins.where.userNote" },
  { id: "project", name: "chatDialog.plugins.where.project", note: "chatDialog.plugins.where.projectNote" },
  { id: "local", name: "chatDialog.plugins.where.local", note: "chatDialog.plugins.where.localNote" },
];

/* ---------- Pazar yerleri (P5) ---------- */

const markets = ref<Marketplace[] | null>(null);
const marketsError = ref<string | null>(null);
const loadingMarkets = ref(false);
const source = ref("");
const marketSaid = reactive<Record<string, Said>>({});
const removingMarket = ref<string | null>(null);

async function loadMarkets(): Promise<void> {
  loadingMarkets.value = true;
  marketsError.value = null;
  try {
    markets.value = await plugins.marketplaces(props.id);
  } catch (reason) {
    marketsError.value = errorText(reason);
  } finally {
    loadingMarkets.value = false;
  }
}

async function market(key: string, act: Parameters<typeof plugins.market>[1]): Promise<void> {
  if (busy.value) return;
  busy.value = `market:${key}:${act.kind}`;
  delete marketSaid[key];
  try {
    const outcome = await plugins.market(props.id, act);
    if (outcome.ok) {
      changed.value = true;
      removingMarket.value = null;
      if (act.kind === "add") source.value = "";
      if (act.kind === "update") marketSaid[key] = { tone: "ok", text: t("chatDialog.plugins.marketUpdated") };
      // What the marketplaces offer changed: Keşfet asks again.
      searched.value = false;
      await loadMarkets();
    } else marketSaid[key] = { tone: "bad", text: failText(outcome) };
  } catch (reason) {
    marketSaid[key] = { tone: "bad", text: errorText(reason) };
  } finally {
    busy.value = null;
  }
}

function addMarket(): void {
  const typed = source.value.trim();
  if (!typed || typed.startsWith("-")) return;
  void market("+", { kind: "add", source: typed });
}

/* ---------- the tabs, the keyboard ---------- */


const nav = useListNav(
  () => (tab.value === "installed" ? installedRows.value.length : tab.value === "discover" ? offered.value.length : 0),
  (index) => {
    if (tab.value === "installed") {
      const plugin = installedRows.value[index];
      if (plugin) toggleOpen(rowKey(plugin), plugin.id);
    } else if (tab.value === "discover") {
      const plugin = offered.value[index];
      if (plugin) toggleOpen(plugin.id, plugin.id);
    }
  },
  listEl,
);

watch(
  tab,
  (now) => {
    opened.value = null;
    form.value = null;
    confirm.value = null;
    nav.active.value = 0;
    if (now === "installed" && !installed.value) void loadInstalled();
    if (now === "discover") {
      if (!installed.value) void loadInstalled();
      if (!searched.value) void find();
      void nextTick(() => searchEl.value?.focus());
    }
    if (now === "markets" && !markets.value) void loadMarkets();
  },
  { immediate: true },
);

function onKey(event: KeyboardEvent): void {
  // The forms' fields keep their keys (a value's caret, a choice).
  if (event.target instanceof Element && event.target.closest("[data-own-keys]")) return;
  nav.onKey(event);
}

/* ---------- Bitti: what changed reaches this chat (P4) ---------- */

const applying = ref(false);
/** The reload was held: it would empty this chat's prompt cache. */
const applyAsk = ref(false);
/** Claude is at work: nothing is reloaded while a turn runs. */
const applyBusy = ref(false);
const applyError = ref<string | null>(null);

async function reload(hold: boolean): Promise<"done" | "held" | "busy" | string> {
  try {
    const reply = await api.chatControl<{ held?: boolean } | null>(props.id, { kind: "reloadPlugins", hold });
    return reply?.held ? "held" : "done";
  } catch (reason) {
    const text = errorText(reason);
    return text.includes("reload_plugins_busy") ? "busy" : text;
  }
}

async function finish(): Promise<void> {
  if (applying.value) return;
  if (!changed.value || props.state === "exited") return frame.value?.close();
  applying.value = true;
  applyError.value = null;
  const came = await reload(true);
  applying.value = false;
  if (came === "done") {
    changed.value = false;
    return frame.value?.close();
  }
  if (came === "held") applyAsk.value = true;
  else if (came === "busy") applyBusy.value = true;
  else applyError.value = came;
}

async function applyNow(): Promise<void> {
  if (applying.value) return;
  applying.value = true;
  const came = await reload(false);
  applying.value = false;
  if (came === "done" || came === "held") {
    changed.value = false;
    return frame.value?.close();
  }
  applyAsk.value = false;
  if (came === "busy") applyBusy.value = true;
  else applyError.value = came;
}

/** Left for new chats (or until Claude's turn is over): closed without a reload. */
function later(): void {
  changed.value = false;
  frame.value?.close();
}

/** Closed another way (Esc, a click outside) with something changed: a reload that keeps the cache
 * goes; one that wouldn't is left for the next chat. */
function onClose(): void {
  if (changed.value && props.state !== "exited") void reload(true);
  emit("close");
}

onMounted(() => {
  if (tab.value === "installed") void nextTick(() => listEl.value?.focus({ preventScroll: true }));
});

onBeforeUnmount(() => {
  clearTimeout(findTimer);
  // What the marketplaces offer is let go with the dialog.
  void plugins.forget().catch(() => undefined);
});

const rowId = (index: number) => `chat-plugins-${props.id}-${index}`;
const shownName = (plugin: InstalledPlugin) => plugin.displayName || plugin.name;
function installedMeta(plugin: InstalledPlugin): string {
  return [plugin.marketplace !== "builtin" ? plugin.marketplace : "", plugin.version ? `v${plugin.version}` : "", scopeWord(plugin.scope)].filter(Boolean).join(" · ");
}
function offeredMeta(plugin: OfferedPlugin): string {
  return [plugin.marketplace, plugin.installs ? t("chatDialog.plugins.installs", { n: tokenText(plugin.installs) }) : ""].filter(Boolean).join(" · ");
}
</script>

<template>
  <DialogFrame ref="frame" :title="t('chatDialog.plugins.title')" :sub="projectName(path)" :width="580" :hold="applying" @close="onClose" @key="onKey">
    <template #tools>
      <div class="seg" data-h="seg" role="tablist" :aria-label="t('chatDialog.plugins.title')">
        <button type="button" role="tab" :aria-selected="tab === 'installed'" :aria-pressed="tab === 'installed'" @click="tab = 'installed'">{{ t("chatDialog.plugins.tab.installed") }}</button>
        <button type="button" role="tab" :aria-selected="tab === 'discover'" :aria-pressed="tab === 'discover'" @click="tab = 'discover'">{{ t("chatDialog.plugins.tab.discover") }}</button>
        <button type="button" role="tab" :aria-selected="tab === 'markets'" :aria-pressed="tab === 'markets'" @click="tab = 'markets'">{{ t("chatDialog.plugins.tab.markets") }}</button>
      </div>
    </template>

    <!-- ---------- Kurulu ---------- -->
    <template v-if="tab === 'installed'">
      <div v-if="loadingInstalled && !installed" class="state"><Spinner :size="14" /></div>
      <p v-else-if="installedError && !installed" class="state error">{{ installedError }}</p>
      <p v-else-if="!installedRows.length" class="state">{{ t("chatDialog.plugins.emptyInstalled") }}</p>

      <div v-else ref="listEl" class="scroll list" role="listbox" tabindex="0" data-focus :aria-label="t('chatDialog.plugins.tab.installed')" :aria-activedescendant="rowId(nav.active.value)">
        <template v-for="(plugin, i) in installedRows" :key="rowKey(plugin)">
          <div v-if="plugin.builtin && (i === 0 || !installedRows[i - 1].builtin)" class="group">{{ t("chatDialog.plugins.builtin") }}</div>
          <div
            :id="rowId(i)"
            :data-row="i"
            role="option"
            :aria-selected="i === nav.active.value"
            :aria-expanded="opened === rowKey(plugin)"
            data-h="row"
            :class="['row', { active: i === nav.active.value }]"
            @click="
              nav.active.value = i;
              toggleOpen(rowKey(plugin), plugin.id);
            "
          >
            <span class="mark">
              <Spinner v-if="busy?.startsWith(`${rowKey(plugin)}:`)" :size="11" />
              <span v-else :class="['dot', { off: !plugin.enabled, bad: !!failureOf(plugin) }]"></span>
            </span>
            <span class="text">
              <span class="name">{{ shownName(plugin) }}</span>
              <span class="desc one">{{ installedMeta(plugin) }}</span>
            </span>
            <span v-if="failureOf(plugin)" class="said bad">{{ t("chatDialog.plugins.failed") }}</span>
            <input
              v-if="changeable(plugin)"
              type="checkbox"
              role="switch"
              data-h="switch"
              :aria-label="t('chatDialog.plugins.on', { name: shownName(plugin) })"
              :checked="plugin.enabled"
              :disabled="!!busy"
              @click.stop
              @change="onSwitch(plugin, $event)"
            />
            <Icon name="chevron-down" :size="13" :class="['chevron', { open: opened === rowKey(plugin) }]" />
          </div>

          <div v-if="opened === rowKey(plugin)" class="details" @click.stop>
            <p v-if="failureOf(plugin)" class="error">{{ failureOf(plugin) }}</p>
            <p v-if="plugin.summary" class="about">{{ plugin.summary }}</p>
            <div v-if="details[plugin.id] === null" class="parts"><Spinner :size="11" /></div>
            <p v-else-if="details[plugin.id]?.parts.length || details[plugin.id]?.alwaysOn" class="facts">
              {{ [...(details[plugin.id]?.parts ?? []).map((part) => t(PARTS[part.kind], { count: part.count })), details[plugin.id]?.alwaysOn ? t("chatDialog.plugins.alwaysOn", { tokens: details[plugin.id]!.alwaysOn! }) : ""].filter(Boolean).join(" · ") }}
            </p>

            <!-- A command the marketplace declares (an update that runs one): shown, run on a yes. -->
            <div v-if="confirm?.key === rowKey(plugin)" class="ask">
              <p class="say">{{ t("chatDialog.plugins.commandAsk") }}</p>
              <pre class="command selectable">{{ confirm.command.command }}</pre>
              <div class="buttons">
                <button type="button" data-h="btn" data-ghostbtn class="control small" :disabled="!!busy" @click="confirm = null">{{ t("chatDialog.plugins.cancel") }}</button>
                <button type="button" data-h="btn" data-primary class="control small primary" :disabled="!!busy" @click="accept">{{ t("chatDialog.plugins.commandYes") }}</button>
              </div>
            </div>

            <!-- Removing: one shared with the project asks for whom (P6), any other asks once. -->
            <div v-else-if="removing === rowKey(plugin)" class="ask">
              <p class="say">{{ plugin.scope === "project" ? t("chatDialog.plugins.sharedAsk") : t("chatDialog.plugins.removeAsk", { name: shownName(plugin) }) }}</p>
              <div class="buttons">
                <button type="button" data-h="btn" data-ghostbtn class="control small" :disabled="!!busy" @click="removing = null">{{ t("chatDialog.plugins.cancel") }}</button>
                <template v-if="plugin.scope === 'project'">
                  <button type="button" data-h="btn" data-ghostbtn class="control small" :disabled="!!busy" @click="run(rowKey(plugin), { kind: 'disable', plugin: plugin.id, scope: 'local' }).then(() => (removing = null))">{{ t("chatDialog.plugins.offForMe") }}</button>
                  <button type="button" data-h="btn" data-tone="bad" class="control small" :disabled="!!busy" @click="run(rowKey(plugin), { kind: 'uninstall', plugin: plugin.id, scope: 'project' })">{{ t("chatDialog.plugins.removeForAll") }}</button>
                </template>
                <button v-else-if="changeable(plugin)" type="button" data-h="btn" data-tone="bad" class="control small" :disabled="!!busy" @click="run(rowKey(plugin), { kind: 'uninstall', plugin: plugin.id, scope: plugin.scope })">{{ t("chatDialog.plugins.remove") }}</button>
              </div>
            </div>

            <div v-else class="buttons left">
              <button v-if="!plugin.builtin && changeable(plugin)" type="button" data-h="btn" data-ghostbtn class="control small" :disabled="!!busy" :aria-busy="busy === `${rowKey(plugin)}:update`" @click="run(rowKey(plugin), { kind: 'update', plugin: plugin.id, scope: plugin.scope })">
                <span :class="{ hidden: busy === `${rowKey(plugin)}:update` }">{{ t("chatDialog.plugins.update") }}</span>
                <Spinner v-if="busy === `${rowKey(plugin)}:update`" class="over" :size="11" />
              </button>
              <button v-if="plugin.options" type="button" data-h="btn" data-ghostbtn class="control small" :aria-pressed="form?.key === rowKey(plugin)" @click="openOptions(plugin)">{{ t("chatDialog.plugins.options") }}</button>
              <button v-if="!plugin.builtin && changeable(plugin)" type="button" data-h="btn" data-ghostbtn class="control small" :disabled="!!busy" @click="removing = rowKey(plugin)">{{ t("chatDialog.plugins.remove") }}</button>
            </div>

            <!-- P2: the plugin's options; a secret is never shown, and left empty it keeps its value. -->
            <form v-if="form?.key === rowKey(plugin)" class="form" data-own-keys @submit.prevent="saveOptions">
              <div v-if="form.loading" class="parts"><Spinner :size="11" /></div>
              <template v-else>
                <component :is="listed(field) ? 'div' : 'label'" v-for="field in form.fields" :key="field.key" class="field">
                  <span class="label">
                    {{ field.title || field.key }}
                    <span v-if="field.required" class="req">{{ t("chatDialog.plugins.required") }}</span>
                  </span>
                  <input v-if="field.kind === 'boolean'" v-model="form.values[field.key]" type="checkbox" role="switch" data-h="switch" true-value="true" false-value="false" />
                  <KitSelect
                    v-else-if="listed(field)"
                    :options="choicesOf(field)"
                    :value="field.required && !form.values[field.key] ? null : (form.values[field.key] ?? '')"
                    :placeholder="t('chatInput.elicit.choose')"
                    :label="field.title || field.key"
                    @pick="form.values[field.key] = $event"
                  />
                  <input
                    v-else
                    v-model="form.values[field.key]"
                    data-h="field"
                    class="input"
                    :type="field.secret ? 'password' : 'text'"
                    :inputmode="field.kind === 'number' ? 'decimal' : undefined"
                    spellcheck="false"
                    autocomplete="off"
                    :placeholder="field.secret && field.set ? t('chatDialog.plugins.secretKept') : ''"
                  />
                  <span v-if="field.description" class="hint">{{ field.description }}</span>
                </component>
                <p v-if="!form.fields.length" class="note">{{ t("chatDialog.plugins.noOptions") }}</p>
                <p v-if="form.error" class="error">{{ form.error }}</p>
                <div class="buttons">
                  <button type="button" data-h="btn" data-ghostbtn class="control small" @click="form = null">{{ t("chatDialog.plugins.cancel") }}</button>
                  <button v-if="form.fields.length" type="submit" data-h="btn" data-primary class="control small primary" :disabled="form.saving" :aria-busy="form.saving">
                    <span :class="{ hidden: form.saving }">{{ t("chatDialog.plugins.save") }}</span>
                    <Spinner v-if="form.saving" class="over" :size="11" />
                  </button>
                </div>
              </template>
            </form>

            <p v-if="said[rowKey(plugin)]" :class="said[rowKey(plugin)].tone === 'bad' ? 'error' : 'done'">{{ said[rowKey(plugin)].text }}</p>
          </div>
        </template>
      </div>
    </template>

    <!-- ---------- Keşfet ---------- -->
    <template v-else-if="tab === 'discover'">
      <input
        ref="searchEl"
        v-model="query"
        data-h="field"
        class="search"
        type="search"
        spellcheck="false"
        autocomplete="off"
        :placeholder="t('chatDialog.plugins.search')"
        :aria-label="t('chatDialog.plugins.search')"
        role="combobox"
        aria-autocomplete="list"
        :aria-expanded="true"
        :aria-controls="`chat-plugins-list-${id}`"
        :aria-activedescendant="offered.length ? rowId(nav.active.value) : undefined"
      />

      <div v-if="finding && !searched" class="state column">
        <Spinner :size="14" />
        <span>{{ t("chatDialog.plugins.reading") }}</span>
      </div>
      <p v-else-if="findError && !offered.length" class="state error">{{ findError }}</p>
      <p v-else-if="!offered.length" class="state">{{ query.trim() ? t("chatDialog.noMatch", { query: query.trim() }) : t("chatDialog.plugins.emptyDiscover") }}</p>

      <div v-else :id="`chat-plugins-list-${id}`" ref="listEl" class="scroll list" role="listbox" :aria-label="t('chatDialog.plugins.tab.discover')">
        <template v-for="(plugin, i) in offered" :key="plugin.id">
          <div
            :id="rowId(i)"
            :data-row="i"
            role="option"
            :aria-selected="i === nav.active.value"
            :aria-expanded="opened === plugin.id"
            data-h="row"
            :class="['row', 'tall', { active: i === nav.active.value }]"
            @click="
              nav.active.value = i;
              toggleOpen(plugin.id, plugin.id);
            "
          >
            <span class="text">
              <span class="name">{{ plugin.name }}</span>
              <span v-if="plugin.description" :class="['desc', opened === plugin.id ? '' : 'two']">{{ plugin.description }}</span>
              <span class="desc one faint">{{ offeredMeta(plugin) }}</span>
            </span>
            <span v-if="installedIds.has(plugin.id)" class="badge">{{ t("chatDialog.plugins.installed") }}</span>
            <Icon name="chevron-down" :size="13" :class="['chevron', { open: opened === plugin.id }]" />
          </div>

          <div v-if="opened === plugin.id" class="details" @click.stop>
            <div v-if="details[plugin.id] === null" class="parts"><Spinner :size="11" /></div>
            <p v-else-if="details[plugin.id]?.parts.length || details[plugin.id]?.alwaysOn" class="facts">
              {{ [...(details[plugin.id]?.parts ?? []).map((part) => t(PARTS[part.kind], { count: part.count })), details[plugin.id]?.alwaysOn ? t("chatDialog.plugins.alwaysOn", { tokens: details[plugin.id]!.alwaysOn! }) : ""].filter(Boolean).join(" · ") }}
            </p>

            <div v-if="confirm?.key === plugin.id" class="ask">
              <p class="say">{{ t("chatDialog.plugins.commandAsk") }}</p>
              <pre class="command selectable">{{ confirm.command.command }}</pre>
              <div class="buttons">
                <button type="button" data-h="btn" data-ghostbtn class="control small" :disabled="!!busy" @click="confirm = null">{{ t("chatDialog.plugins.cancel") }}</button>
                <button type="button" data-h="btn" data-primary class="control small primary" :disabled="!!busy" :aria-busy="!!busy" @click="accept">
                  <span :class="{ hidden: !!busy }">{{ t("chatDialog.plugins.commandYes") }}</span>
                  <Spinner v-if="busy" class="over" :size="11" />
                </button>
              </div>
            </div>

            <!-- P1: where it goes, and what a plugin may do, before it is installed. -->
            <template v-else-if="!installedIds.has(plugin.id)">
              <div class="where" role="radiogroup" :aria-label="t('chatDialog.plugins.where')">
                <div class="cap">{{ t("chatDialog.plugins.where") }}</div>
                <label v-for="choice in SCOPE_CHOICES" :key="choice.id" class="choice">
                  <input v-model="scope" type="radio" data-h="check" :value="choice.id" :name="`chat-plugins-scope-${id}`" />
                  <span class="text">
                    <span class="name">{{ t(choice.name) }}</span>
                    <span class="desc">{{ t(choice.note) }}</span>
                  </span>
                </label>
              </div>
              <p class="note warn">{{ t("chatDialog.plugins.trust") }}</p>
              <div class="buttons">
                <button type="button" data-h="btn" data-primary class="control small primary" :disabled="!!busy" :aria-busy="busy === `${plugin.id}:install`" @click="run(plugin.id, { kind: 'install', plugin: plugin.id, scope })">
                  <span :class="{ hidden: busy === `${plugin.id}:install` }">{{ t("chatDialog.plugins.install") }}</span>
                  <Spinner v-if="busy === `${plugin.id}:install`" class="over" :size="11" />
                </button>
              </div>
            </template>
            <p v-else class="note">{{ t("chatDialog.plugins.alreadyInstalled") }}</p>

            <p v-if="said[plugin.id]" :class="said[plugin.id].tone === 'bad' ? 'error' : 'done'">{{ said[plugin.id].text }}</p>
          </div>
        </template>
        <button v-if="offered.length < total" type="button" data-h="btn" data-quiet class="more" :disabled="finding" @click="find(true)">
          <Spinner v-if="finding" :size="11" />
          <span v-else>{{ t("chatDialog.plugins.more", { count: total - offered.length }) }}</span>
        </button>
      </div>
    </template>

    <!-- ---------- Pazar yerleri ---------- -->
    <template v-else>
      <div v-if="loadingMarkets && !markets" class="state"><Spinner :size="14" /></div>
      <p v-else-if="marketsError && !markets" class="state error">{{ marketsError }}</p>
      <p v-else-if="!markets?.length" class="state">{{ t("chatDialog.plugins.emptyMarkets") }}</p>
      <div v-else class="scroll list">
        <template v-for="each in markets" :key="each.name">
          <div data-h="row" class="row still">
            <span class="mark"><Spinner v-if="busy?.startsWith(`market:${each.name}:`)" :size="11" /><Icon v-else name="grid" :size="13" /></span>
            <span class="text">
              <span class="name">{{ each.name }}</span>
              <span v-if="each.source" class="desc one mono">{{ each.source }}</span>
            </span>
            <template v-if="removingMarket === each.name">
              <button type="button" data-h="btn" data-ghostbtn class="control small" @click="removingMarket = null">{{ t("chatDialog.plugins.cancel") }}</button>
              <button type="button" data-h="btn" data-tone="bad" class="control small" :disabled="!!busy" @click="market(each.name, { kind: 'remove', name: each.name })">{{ t("chatDialog.plugins.remove") }}</button>
            </template>
            <template v-else>
              <button type="button" data-h="btn" data-ghostbtn class="control small" :disabled="!!busy" @click="market(each.name, { kind: 'update', name: each.name })">{{ t("chatDialog.plugins.update") }}</button>
              <button type="button" data-h="btn" data-ghostbtn class="control small" :disabled="!!busy" @click="removingMarket = each.name">{{ t("chatDialog.plugins.remove") }}</button>
            </template>
          </div>
          <p v-if="removingMarket === each.name" class="note row-note">{{ t("chatDialog.plugins.marketRemoveAsk", { name: each.name }) }}</p>
          <p v-if="marketSaid[each.name]" :class="['row-note', marketSaid[each.name].tone === 'bad' ? 'error' : 'done']">{{ marketSaid[each.name].text }}</p>
        </template>
      </div>
      <form class="add" data-own-keys @submit.prevent="addMarket">
        <input v-model="source" data-h="field" class="input" type="text" spellcheck="false" autocomplete="off" :placeholder="t('chatDialog.plugins.marketSource')" :aria-label="t('chatDialog.plugins.marketSource')" />
        <button type="submit" data-h="btn" data-ghostbtn class="control small" :disabled="!!busy || !source.trim()" :aria-busy="busy === 'market:+:add'">
          <span :class="{ hidden: busy === 'market:+:add' }">{{ t("chatDialog.plugins.marketAdd") }}</span>
          <Spinner v-if="busy === 'market:+:add'" class="over" :size="11" />
        </button>
      </form>
      <p v-if="marketSaid['+']" :class="marketSaid['+'].tone === 'bad' ? 'error' : 'done'">{{ marketSaid["+"].text }}</p>
    </template>

    <p class="note">{{ t("chatDialog.plugins.note") }}</p>

    <template #foot>
      <!-- P4: a reload that would empty the prompt cache asks first. -->
      <template v-if="applyAsk">
        <span class="foot-say">{{ t("chatDialog.plugins.applyAsk") }}</span>
        <button type="button" data-h="btn" data-ghostbtn class="control" :disabled="applying" @click="later">{{ t("chatDialog.plugins.applyLater") }}</button>
        <button type="button" data-h="btn" data-primary class="control primary" :disabled="applying" :aria-busy="applying" @click="applyNow">
          <span :class="{ hidden: applying }">{{ t("chatDialog.plugins.applyNow") }}</span>
          <Spinner v-if="applying" class="over" :size="12" />
        </button>
      </template>
      <template v-else-if="applyBusy">
        <span class="foot-say">{{ t("chatDialog.plugins.applyBusy") }}</span>
        <button type="button" data-h="btn" data-primary class="control primary" @click="later">{{ t("chatDialog.done") }}</button>
      </template>
      <template v-else>
        <span v-if="applyError" class="foot-say error">{{ applyError }}</span>
        <button type="button" data-h="btn" data-primary class="control primary" :disabled="applying" :aria-busy="applying" @click="finish">
          <span :class="{ hidden: applying }">{{ t("chatDialog.done") }}</span>
          <Spinner v-if="applying" class="over" :size="12" />
        </button>
      </template>
    </template>
  </DialogFrame>
</template>

<style scoped src="./dialog.css"></style>

<style scoped>
.list {
  max-height: 380px;
}

.group {
  padding: 10px 10px 4px;
  font-size: 11.5px;
  color: var(--text-subtle);
}

.row.tall {
  align-items: flex-start;
  min-height: 0;
  padding: 7px 10px;
}

.row.tall .chevron,
.row.tall .badge {
  margin-top: 2px;
}

.dot {
  width: 7px;
  height: 7px;
  box-sizing: border-box;
  border-radius: 50%;
  background: var(--run);
}

.dot.off {
  border: 1.5px solid var(--idle-ring);
  background: none;
}

.dot.bad {
  border: 0;
  background: var(--warn);
}

.said {
  flex-shrink: 0;
  font-size: 11.5px;
  white-space: nowrap;
}

.said.bad {
  color: var(--warn-text);
}

.badge {
  flex-shrink: 0;
  padding: 1px 7px;
  border-radius: 9px;
  background: var(--bg-well);
  font-size: 11px;
  color: var(--text-subtle);
}

.faint {
  color: var(--text-faint);
}

.chevron {
  flex-shrink: 0;
  color: var(--text-faint);
  transition: transform 0.15s;
}

.chevron.open {
  transform: rotate(180deg);
}

.details {
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin: 2px 0 6px 34px;
  padding: 10px 12px;
  border-radius: 8px;
  background: var(--bg-well);
  box-shadow: inset 0 0 0 1px var(--line-soft);
}

.about,
.facts {
  margin: 0;
  font-size: 12px;
  line-height: 1.45;
}

.facts {
  color: var(--text-subtle);
}

.parts {
  display: flex;
}

.buttons {
  display: flex;
  flex-wrap: wrap;
  justify-content: flex-end;
  gap: 8px;
}

.buttons.left {
  justify-content: flex-start;
}

.ask {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.ask .say {
  margin: 0;
  font-size: 12px;
  line-height: 1.45;
}

.command {
  margin: 0;
  max-height: 140px;
  overflow: auto;
  padding: 8px 10px;
  border-radius: 6px;
  background: var(--bg-input);
  font-family: var(--font-mono);
  font-size: 11.5px;
  white-space: pre-wrap;
  word-break: break-all;
}

.where {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.where .cap {
  font-size: 12px;
  font-weight: 500;
}

.choice {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 3px 0;
}

.choice input {
  flex-shrink: 0;
  width: 15px;
  height: 15px;
  margin: 1px 0 0;
}

.choice .text {
  display: flex;
  flex-direction: column;
  gap: 1px;
}

.choice .name {
  font-size: 12.5px;
}

.choice .desc {
  font-size: 11.5px;
  color: var(--text-subtle);
}

.note.warn {
  color: var(--warn-text);
}

.form {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding-top: 4px;
  border-top: 1px solid var(--line-soft);
}

.field {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.field .label {
  font-size: 12px;
  font-weight: 500;
}

.field .req {
  margin-left: 6px;
  font-weight: 400;
  color: var(--text-subtle);
}

.field .hint {
  font-size: 11.5px;
  color: var(--text-subtle);
}

.input {
  height: 28px;
  padding: 0 9px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-control);
  background: var(--bg-input);
  color: var(--text);
  font: inherit;
  font-size: 12.5px;
}

.done {
  margin: 0;
  font-size: 12px;
  color: var(--text-subtle);
}

.more {
  align-self: center;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  margin: 6px 0 2px;
  padding: 4px 10px;
  border: 0;
  border-radius: 6px;
  background: none;
  color: var(--text-link);
  font: inherit;
  font-size: 12px;
}

.more:hover:not(:disabled) {
  background: var(--bg-row-hover);
}

.state.column {
  flex-direction: column;
  align-items: center;
  gap: 8px;
  font-size: 12px;
  color: var(--text-subtle);
}

.row-note {
  margin: 0 0 6px 34px;
}

.add {
  flex-shrink: 0;
  display: flex;
  gap: 8px;
}

.add .input {
  flex: 1 1 auto;
  min-width: 0;
}

.foot-say {
  flex: 1 1 auto;
  min-width: 0;
  font-size: 12px;
  line-height: 1.4;
  color: var(--text-muted);
}

.foot-say.error {
  color: var(--crash-text);
}

@media (prefers-reduced-motion: reduce) {
  .chevron {
    transition: none;
  }
}
</style>
