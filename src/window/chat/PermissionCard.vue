<script setup lang="ts">
import { computed, nextTick, ref } from "vue";

import { composing } from "../../lib/platform";
import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { alwaysOffer, changeFields, commandExtras, field, inputText, lineDiff, mcpArguments, mcpOf, patchChanges, placeKey } from "../../lib/chat/cards";
import { relativePath } from "../../lib/chat/composer";
import type { CanUseToolRequest, ChatAnswer, PermissionDestination } from "../../lib/chat/wire";
import { partOf } from "../../lib/agentParts";
import { t, type Key } from "../../lib/i18n";
import { agentKey } from "../../lib/format";
import { agentOf } from "../../lib/types";
import { api } from "../../lib/store";

/**
 * A tool's permission (B2; V143–V148): what Claude wants to run, write or fetch, and the answers
 * the CLI's own dialog has: Yes; Yes and don't ask again (only the CLI's own suggestions, to the
 * place picked); No, with words for Claude; Stop. 1/2/3 pick, Enter answers the one the keys rest
 * on, ←/→ move the place, Esc stops. `requires_user_interaction` takes the one-key yes away: the
 * keys only point, a click or the button's own key answers. The `compact` form is a row of buttons
 * for the Komutlar row.
 */
const props = defineProps<{ id: number; path: string; request: CanUseToolRequest; compact: boolean }>();
const emit = defineEmits<{ answer: [answer: ChatAnswer]; refocus: [] }>();

const input = computed<Record<string, unknown>>(() => (props.request.input && typeof props.request.input === "object" ? props.request.input : {}));
const tool = computed(() => props.request.tool_name);
const mcp = computed(() => mcpOf(props.request));
/** The compact form's "always" is this session's alone: a card that offers no session (a Codex
 * command, kept only in Codex's own rules) has none there. */
const offer = computed(() => {
  const made = alwaysOffer(props.request);
  return props.compact && made && !made.places.includes("session") ? null : made;
});
const strict = computed(() => !!props.request.requires_user_interaction);
/** Its digits only point: the CLI's own dialog starts such a request on its no. */
const points = computed(() => strict.value || !!props.request.default_to_no);
/** The card is the shim's (a Codex chat's): its answers are the shim's. */
const codex = computed(() => partOf(agentOf(props.request.agent)).shimChat);
/** Its "no" may carry words (Codex is told only that it was declined). */
const tells = computed(() => partOf(agentOf(props.request.agent)).tellsNo);
/** Its agent takes a change edited before it is allowed. */
const takesEdits = computed(() => partOf(agentOf(props.request.agent)).cardEdits);
/** A Codex chat's file changes (`ApplyPatch`), each file with its lines. */
const patches = computed(() => (tool.value === "ApplyPatch" ? patchChanges(input.value) : []));
const PATCH_KINDS: Record<"add" | "delete" | "update", Key> = { add: "chatInput.perm.patch.add", delete: "chatInput.perm.patch.delete", update: "chatInput.perm.patch.update" };

/* ---------- what it shows ---------- */

const file = computed(() => relativePath(field(input.value, "file_path") || field(input.value, "notebook_path"), props.path));

/** Edit and Write show their change whole, and can be changed before they are allowed ("edit
 * first", V148) where their agent takes a change edited. */
const fields = computed(() => changeFields(tool.value, takesEdits.value));
const editKey = computed(() => fields.value.editable);
const original = computed(() => (fields.value.shown ? field(input.value, fields.value.shown) : ""));
const editing = ref(false);
/** The words as the user left them: kept when the field closes (Esc, "show the diff"), sent with
 * the yes whenever they differ from Claude's. */
const edited = ref("");
const touched = ref(false);
const now = computed(() => (touched.value ? edited.value : original.value));

const diff = computed(() => {
  if (tool.value === "Edit") return lineDiff(field(input.value, "old_string"), now.value);
  if (tool.value === "Write") return lineDiff("", now.value);
  return [];
});

type Edit = { old: string; new: string };
const edits = computed<Edit[]>(() => {
  const list = input.value.edits;
  if (!Array.isArray(list)) return [];
  return list.flatMap((each) => (each && typeof each === "object" ? [{ old: String((each as Record<string, unknown>).old_string ?? ""), new: String((each as Record<string, unknown>).new_string ?? "") }] : []));
});

/** Of a tool the card has no view for: the one field that says most, shown above its input. */
const headline = computed(() => {
  for (const key of ["file_path", "path", "notebook_path", "url", "pattern", "query", "command", "skill", "description"]) {
    const value = field(input.value, key);
    if (value) return key.endsWith("path") ? relativePath(value, props.path) : value;
  }
  return "";
});
// Open, and long, where the agent puts all it asks about in the input alone (several files at once,
// a file taken away): no yes is given to something not shown.
const showInput = ref(!takesEdits.value);
const inputJson = computed(() => (showInput.value ? inputText(input.value, takesEdits.value ? undefined : 400_000) : ""));

/** What a command's yes allows beside it, as it was asked. */
const extras = computed(() => {
  const rest = commandExtras(props.request);
  return rest ? inputText(rest, 400_000) : "";
});

const bashNote = computed(() => (tool.value === "Bash" ? field(input.value, "description") : ""));
/** The request's own description, unless it only says again what the card shows (a Write's
 * description is its file's name). */
const description = computed(() => {
  const text = (props.request.description ?? "").trim();
  const name = file.value.slice(file.value.lastIndexOf("/") + 1);
  return text && text !== bashNote.value && text !== props.request.title && text !== file.value && text !== name ? text : "";
});

const MODE_KEYS: Record<string, Key> = {
  acceptEdits: "chatInput.mode.acceptEdits",
  plan: "chatInput.mode.plan",
  auto: "chatInput.mode.auto",
  default: "chatInput.mode.default",
  dontAsk: "chatInput.mode.dontAsk",
};

/** A Codex chat's "always" that ends with the chat: its button says so, since it answers at once. */
const sessionOnly = computed(() => codex.value && offer.value?.places.length === 1 && offer.value.places[0] === "session");

const alwaysLabel = computed(() => {
  const mode = offer.value?.mode;
  if (mode === "acceptEdits") return t("chatInput.perm.alwaysEdits");
  if (mode) return t("chatInput.perm.alwaysMode", { mode: t(MODE_KEYS[mode] ?? "chatInput.mode.default") });
  return props.compact || sessionOnly.value ? t("chatInput.perm.alwaysSession") : t("chatInput.perm.always");
});

/* ---------- answering ---------- */

type Choice = "yes" | "always" | "no";
const choices = computed<Choice[]>(() => (offer.value ? ["yes", "always", "no"] : ["yes", "no"]));
const active = ref<Choice>(props.request.default_to_no ? "no" : "yes");
const place = ref<PermissionDestination>(offer.value?.initial ?? "localSettings");
const telling = ref(false);
const message = ref("");
const tellField = ref<HTMLInputElement | null>(null);
const sent = ref<Choice | "stop" | null>(null);

function editedInput(): Record<string, unknown> | undefined {
  if (!editKey.value || !touched.value || edited.value === original.value) return undefined;
  return { [editKey.value]: edited.value };
}

function send(answer: ChatAnswer, which: Choice | "stop"): void {
  if (sent.value) return;
  sent.value = which;
  emit("answer", answer);
}

function choose(choice: Choice): void {
  active.value = choice;
  if (choice === "yes") return send({ kind: "allow", input: editedInput() }, "yes");
  if (choice === "always" && offer.value) {
    const destination = props.compact ? "session" : place.value;
    return send({ kind: "allow", input: editedInput(), always: { suggestions: offer.value.suggestions, destination } }, "always");
  }
  if (props.compact || !tells.value) return send({ kind: "deny", message: "", interrupt: false }, "no");
  telling.value = true;
  void nextTick(() => tellField.value?.focus());
}

function sendNo(): void {
  send({ kind: "deny", message: message.value.trim(), interrupt: false }, "no");
}

function stop(): void {
  send({ kind: "deny", message: "", interrupt: true }, "stop");
}

function startEdit(): void {
  if (!touched.value) {
    edited.value = original.value;
    touched.value = true;
  }
  editing.value = !editing.value;
}

function movePlace(delta: number): void {
  const places = offer.value?.places ?? [];
  if (places.length < 2) return;
  const at = places.indexOf(place.value);
  place.value = places[(at + delta + places.length) % places.length];
}

function openAddress(): void {
  const url = field(input.value, "url");
  if (/^https?:\/\//i.test(url)) void api.openUrl(url);
}

/** The card's keys (the frame passes them on); true when one was used. */
function key(event: KeyboardEvent): boolean {
  if (sent.value || composing(event)) return false;
  const target = event.target;
  const writing = target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement;
  if (writing) {
    if (event.key === "Escape") {
      if (target === tellField.value) telling.value = false;
      else editing.value = false;
      emit("refocus");
      return true;
    }
    if (event.key === "Enter" && target === tellField.value && !event.shiftKey) {
      sendNo();
      return true;
    }
    return false;
  }
  if (event.metaKey || event.ctrlKey || event.altKey) return false;
  const digit = Number(event.key);
  // A key still held from before this card answers nothing.
  if (event.repeat && (digit || (event.key === "Enter" && !(target instanceof HTMLButtonElement)))) return true;
  if (Number.isInteger(digit) && digit >= 1 && digit <= choices.value.length) {
    const choice = choices.value[digit - 1];
    if (points.value) active.value = choice;
    else choose(choice);
    return true;
  }
  switch (event.key) {
    case "ArrowUp":
    case "ArrowDown": {
      const at = choices.value.indexOf(active.value);
      active.value = choices.value[(at + (event.key === "ArrowDown" ? 1 : -1) + choices.value.length) % choices.value.length];
      return true;
    }
    case "ArrowLeft":
    case "ArrowRight":
      if (active.value !== "always") return false;
      movePlace(event.key === "ArrowRight" ? 1 : -1);
      return true;
    case "Enter":
      // A focused button answers by its own key; the card's Enter is the one-key yes.
      if (target instanceof HTMLButtonElement) return false;
      if (!strict.value) choose(active.value);
      return true;
    case "Escape":
      if (telling.value) {
        telling.value = false;
        return true;
      }
      stop();
      return true;
  }
  return false;
}

/** The answer wasn't taken: the card can be answered again. */
function again(): void {
  sent.value = null;
}

defineExpose({ key, again });
</script>

<template>
  <div v-if="compact" class="cc-actions compact" role="group" :aria-label="t('chatInput.card.permission', { tool: request.display_name || tool })">
    <button class="cc-btn sm primary" type="button" data-h="btn" data-primary :data-tone="codex ? undefined : 'claude'" :disabled="!!sent" @click="choose('yes')"><Spinner v-if="sent === 'yes'" :size="11" />{{ t("chatInput.perm.yes") }}</button>
    <button v-if="offer" class="cc-btn sm" type="button" data-h="btn" data-ghostbtn :disabled="!!sent" :title="[...offer.rules, ...offer.directories].join('\n') || undefined" @click="choose('always')"><Spinner v-if="sent === 'always'" :size="11" />{{ alwaysLabel }}</button>
    <button class="cc-btn sm" type="button" data-h="btn" data-ghostbtn :disabled="!!sent" @click="choose('no')"><Spinner v-if="sent === 'no'" :size="11" />{{ t("chatInput.perm.denyNow") }}</button>
  </div>

  <template v-else>
    <p v-if="request.title" class="cc-lead selectable">{{ request.title }}</p>

    <template v-if="tool === 'Bash'">
      <pre class="cc-code selectable">{{ field(input, "command") }}</pre>
      <p v-if="bashNote" class="cc-note selectable">{{ bashNote }}</p>
      <pre v-if="extras" class="cc-code small selectable">{{ extras }}</pre>
    </template>

    <template v-else-if="tool === 'Edit' || tool === 'Write'">
      <div class="cc-file">
        <Icon name="file" :size="13" />
        <span class="cc-path" :title="file">{{ file }}</span>
        <span v-if="input.replace_all === true" class="cc-tag">{{ t("chatInput.perm.replaceAll") }}</span>
        <button v-if="takesEdits" class="cc-link" type="button" data-h="btn" data-quiet :disabled="!!sent" @click="startEdit">{{ editing ? t("chatInput.perm.showDiff") : t("chatInput.perm.editFirst") }}</button>
      </div>
      <textarea v-if="editing" v-model="edited" data-h="field" class="cc-textarea mono" spellcheck="false" :aria-label="t('chatInput.perm.editFirst')"></textarea>
      <div v-if="!editing || tool === 'Edit'" class="cc-diff selectable">
        <div v-for="(row, i) in diff" :key="i" :class="['row', row.kind]">
          <span class="mk">{{ row.kind === "add" ? "+" : row.kind === "del" ? "−" : "" }}</span><span>{{ row.text || " " }}</span>
        </div>
      </div>
    </template>

    <template v-else-if="tool === 'MultiEdit'">
      <div class="cc-file">
        <Icon name="file" :size="13" />
        <span class="cc-path" :title="file">{{ file }}</span>
        <span class="cc-tag">{{ t("chatInput.perm.edits", { count: edits.length }) }}</span>
      </div>
      <div class="cc-diff selectable">
        <template v-for="(each, n) in edits" :key="n">
          <div v-if="n > 0" class="row ctx"><span class="mk">⋯</span><span> </span></div>
          <div v-for="(row, i) in lineDiff(each.old, each.new)" :key="`${n}-${i}`" :class="['row', row.kind]">
            <span class="mk">{{ row.kind === "add" ? "+" : row.kind === "del" ? "−" : "" }}</span><span>{{ row.text || " " }}</span>
          </div>
        </template>
      </div>
    </template>

    <template v-else-if="tool === 'NotebookEdit'">
      <div class="cc-file">
        <Icon name="file" :size="13" />
        <span class="cc-path" :title="file">{{ file }}</span>
        <span v-if="field(input, 'cell_id')" class="cc-tag">{{ field(input, "cell_id") }}</span>
        <span v-if="field(input, 'edit_mode')" class="cc-tag">{{ field(input, "edit_mode") }}</span>
      </div>
      <pre v-if="field(input, 'new_source')" class="cc-code small selectable">{{ field(input, "new_source") }}</pre>
    </template>

    <template v-else-if="tool === 'WebFetch'">
      <button class="cc-file cc-url" type="button" data-h="row" :title="t('chatInput.perm.openAddress')" @click="openAddress">
        <Icon name="external" :size="13" />
        <span class="cc-path">{{ field(input, "url") }}</span>
      </button>
      <p v-if="field(input, 'prompt')" class="cc-note selectable">{{ field(input, "prompt") }}</p>
    </template>

    <!-- A Codex chat's file changes: each file, how it changes, and its lines. -->
    <template v-else-if="tool === 'ApplyPatch'">
      <template v-for="(change, n) in patches" :key="n">
        <div class="cc-file">
          <Icon name="file" :size="13" />
          <span class="cc-path" :title="change.path">{{ relativePath(change.path, path) }}</span>
          <span class="cc-tag">{{ t(PATCH_KINDS[change.kind]) }}</span>
          <span v-if="change.moved" class="cc-tag" :title="change.moved">→ {{ relativePath(change.moved, path) }}</span>
        </div>
        <div v-if="change.rows.length" class="cc-diff selectable">
          <div v-for="(row, i) in change.rows" :key="i" :class="['row', row.kind]">
            <span class="mk">{{ row.kind === "add" ? "+" : row.kind === "del" ? "−" : "" }}</span><span>{{ row.text || " " }}</span>
          </div>
        </div>
      </template>
    </template>

    <template v-else-if="tool === 'WebSearch'">
      <pre class="cc-code selectable">{{ field(input, "query") }}</pre>
    </template>

    <template v-else>
      <div v-if="mcp" class="cc-tags">
        <span class="cc-label">{{ t("chatInput.perm.server") }}</span>
        <span class="cc-tag">{{ mcp.server }}</span>
        <span class="cc-label">{{ t("chatInput.perm.tool") }}</span>
        <span class="cc-tag">{{ mcp.tool }}</span>
      </div>
      <div v-else-if="headline" class="cc-file">
        <Icon name="tools" :size="13" />
        <span class="cc-path" :title="headline">{{ headline }}</span>
      </div>
      <!-- A connector's arguments as Codex words them; the raw ones stay folded under them. -->
      <pre v-if="mcp && request.shown" class="cc-code small selectable">{{ mcpArguments(request) }}</pre>
      <div>
        <button class="cc-link" type="button" data-h="btn" data-quiet :aria-expanded="showInput" @click="showInput = !showInput">
          <Icon name="chevron" :size="12" :class="['cc-tw', { open: showInput }]" />{{ t("chatInput.perm.input") }}
        </button>
      </div>
      <pre v-if="showInput" class="cc-code small selectable">{{ inputJson }}</pre>
    </template>

    <p v-if="description" class="cc-note selectable">{{ description }}</p>
    <p v-if="request.decision_reason" class="cc-note selectable">{{ t("chatInput.perm.reason", { reason: request.decision_reason }) }}</p>
    <p v-if="request.blocked_path" class="cc-note selectable">{{ t("chatInput.perm.blocked", { path: request.blocked_path }) }}</p>

    <div class="cc-actions" role="group">
      <button :class="['cc-btn', 'primary', { on: active === 'yes' }]" type="button" data-h="btn" data-primary :data-tone="codex ? undefined : 'claude'" :disabled="!!sent" @click="choose('yes')">
        <Spinner v-if="sent === 'yes'" :size="11" /><span v-else class="cc-k">1</span>{{ editing && edited !== original ? t("chatInput.perm.yesEdited") : t("chatInput.perm.yes") }}
      </button>
      <button v-if="offer" :class="['cc-btn', { on: active === 'always' }]" type="button" data-h="btn" data-ghostbtn :disabled="!!sent" @click="choose('always')">
        <Spinner v-if="sent === 'always'" :size="11" /><span v-else class="cc-k">2</span>{{ alwaysLabel }}
      </button>
      <button :class="['cc-btn', { on: active === 'no' }]" type="button" data-h="btn" data-ghostbtn :disabled="!!sent" @click="choose('no')">
        <Spinner v-if="sent === 'no'" :size="11" /><span v-else class="cc-k">{{ choices.length }}</span>{{ t(tells ? "chatInput.perm.deny" : "chatInput.perm.denyNow") }}
      </button>
      <span class="cc-gap"></span>
      <button class="cc-btn quiet" type="button" data-h="btn" data-quiet :disabled="!!sent" :title="t(agentKey('chatInput.perm.stopTitle', agentOf(request.agent)))" @click="stop">
        <Spinner v-if="sent === 'stop'" :size="11" /><span v-else class="cc-k">esc</span>{{ t("chatInput.perm.stop") }}
      </button>
    </div>

    <div v-if="offer && (active === 'always' || offer.places.length > 1 || (codex && !sessionOnly))" class="cc-always">
      <div v-if="offer.rules.length || offer.directories.length" class="cc-tags">
        <span class="cc-label">{{ t("chatInput.perm.allows") }}</span>
        <span v-for="rule in offer.rules" :key="rule" class="cc-tag" :title="rule">{{ rule }}</span>
        <span v-for="dir in offer.directories" :key="dir" class="cc-tag" :title="dir">{{ relativePath(dir, path) }}</span>
      </div>
      <div v-if="offer.places.length > 1" class="cc-tags">
        <span class="cc-label">{{ t("chatInput.perm.place") }}</span>
        <div class="cc-seg" data-h="seg" role="radiogroup" :aria-label="t('chatInput.perm.place')">
          <button v-for="each in offer.places" :key="each" type="button" role="radio" :aria-checked="place === each" :class="{ on: place === each }" :disabled="!!sent" @click="place = each">{{ t(placeKey(request, each)) }}</button>
        </div>
      </div>
      <p v-else-if="offer.places[0] === 'session'" class="cc-note">{{ t("chatInput.perm.sessionOnly") }}</p>
      <div v-else class="cc-tags">
        <span class="cc-label">{{ t("chatInput.perm.place") }}</span>
        <span class="cc-tag">{{ t(placeKey(request, offer.places[0])) }}</span>
      </div>
    </div>

    <div v-if="telling" class="cc-tell">
      <input ref="tellField" v-model="message" data-h="field" class="cc-input" type="text" :placeholder="t(agentKey('chatInput.perm.tell', agentOf(request.agent)))" :aria-label="t(agentKey('chatInput.perm.tell', agentOf(request.agent)))" :disabled="!!sent" />
      <button class="cc-btn" type="button" data-h="btn" data-ghostbtn :disabled="!!sent" @click="sendNo"><Spinner v-if="sent === 'no'" :size="11" />{{ t("chatInput.perm.denySend") }}</button>
    </div>
  </template>
</template>

<style scoped>
.compact {
  flex-wrap: nowrap;
}

.cc-url {
  width: 100%;
  height: 26px;
  padding: 0 8px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-control);
  background: var(--bg-input);
  color: var(--text-nav);
  text-align: left;
}

.cc-url:hover {
  border-color: var(--line-lit);
}

.cc-always {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.cc-tw {
  margin-right: 4px;
  transition: transform 0.12s;
}

.cc-tw.open {
  transform: rotate(90deg);
}

.cc-link {
  display: inline-flex;
  align-items: center;
}

/* ---- the HUD kit (lib/hud: `h-gl` on the root): the address is the kit's row, no box of its own. */
:root.h-gl .cc-url[data-h] {
  border-color: transparent;
  border-radius: 0;
  background: transparent;
}
</style>
