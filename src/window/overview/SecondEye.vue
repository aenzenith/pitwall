<script setup lang="ts">
/**
 * "İkinci göz" under what a card in review's agent last said: who reads what the card changed, how
 * much of it, and what to look at. While it reads (or waits its turn) that alone, with Stop; once it
 * answered, a line of what came of it and the way to it (EyeFindings).
 */
import { computed } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Icon from "../../components/Icon.vue";
import { agentKey } from "../../lib/format";
import { t } from "../../lib/i18n";
import { composing } from "../../lib/platform";
import { openFindings, type EyeScope } from "../../lib/secondEye";
import EyeGoing from "./EyeGoing.vue";
import type { Eye } from "./eye";

const props = defineProps<{ eye: Eye }>();
const emit = defineEmits<{ show: [] }>();

const SCOPES: EyeScope[] = ["card", "uncommitted"];
const found = computed(() => {
  const record = props.eye.answered;
  if (!record) return "";
  if (record.outcome?.kind === "text") return t(agentKey("secondEye.line.text", record.reader));
  const count = openFindings(record).length;
  return count ? t(agentKey("secondEye.line.found", record.reader), { count }) : t(agentKey("secondEye.line.none", record.reader));
});

function onEnter(event: KeyboardEvent): void {
  if (composing(event)) return;
  event.preventDefault();
  void props.eye.read();
}
</script>

<template>
  <section class="eye" :aria-label="t('secondEye.title')">
    <i class="rule" data-h="rule" aria-hidden="true"></i>
    <div class="row">
      <Icon name="eye" :size="13" /><b>{{ t("secondEye.title") }}</b>
      <span class="sp"></span>
      <div v-if="!eye.going && eye.readers.length > 1" data-h="seg" class="seg" role="radiogroup" :aria-label="t('secondEye.reader')">
        <button v-for="agent in eye.readers" :key="agent" type="button" role="radio" :class="{ on: eye.reader === agent }" :aria-checked="eye.reader === agent" @click="eye.draft.reader = agent">
          <AgentMark :agent="agent" :size="11" />{{ t(agentKey("secondEye.reads", agent)) }}
        </button>
      </div>
      <span v-else-if="!eye.going && eye.reader" class="one"><AgentMark :agent="eye.reader" :size="11" />{{ t(agentKey("secondEye.reads", eye.reader)) }}</span>
    </div>

    <div v-if="eye.answered && !eye.going" class="row line">
      <span>{{ found }}</span>
      <button type="button" class="eb" data-h="btn" @click="emit('show')">{{ t("secondEye.show") }}</button>
    </div>

    <EyeGoing v-if="eye.going" :eye="eye" />
    <template v-else>
      <div class="row">
        <span class="name">{{ t("secondEye.scope") }}</span>
        <div v-if="eye.base" data-h="seg" class="seg" role="radiogroup" :aria-label="t('secondEye.scope')">
          <button v-for="scope in SCOPES" :key="scope" type="button" role="radio" :class="{ on: eye.scope === scope }" :aria-checked="eye.scope === scope" @click="eye.draft.scope = scope">
            {{ t(scope === "card" ? "secondEye.scope.card" : "secondEye.scope.uncommitted") }}
          </button>
        </div>
        <span v-else class="only">{{ t("secondEye.scope.uncommitted") }}</span>
        <span class="sp"></span>
        <span v-if="eye.left" class="fuel">{{ eye.left }}</span>
      </div>
      <p v-if="eye.known && !eye.base" class="note">{{ t("secondEye.noBase") }}</p>
      <label class="field" data-h="field"><input v-model="eye.draft.focus" type="text" maxlength="500" autocomplete="off" spellcheck="false" :placeholder="t('secondEye.focus')" :aria-label="t('secondEye.focus')" @keydown.enter="onEnter" /></label>
      <p v-if="eye.lowWeek && eye.reader" class="note warn"><Icon name="fuel" :size="12" />{{ t(agentKey("secondEye.lowWeek", eye.reader), { left: eye.lowWeek }) }}</p>
      <p v-if="!eye.told && eye.reader" class="note"><Icon name="info" :size="12" />{{ t(agentKey("secondEye.told", eye.reader)) }}</p>
      <p v-if="eye.record?.failed" class="note bad" role="status"><Icon name="info" :size="12" />{{ eye.failed }}</p>
      <p v-else-if="eye.view?.skipped" class="note"><Icon name="info" :size="12" />{{ t(eye.view.skipped === "fuel" ? "secondEye.skipped.fuel" : "secondEye.skipped.same") }}</p>
      <p v-if="eye.error" class="note bad" role="alert">{{ eye.error }}</p>
    </template>
  </section>
</template>

<style scoped src="./eye.css"></style>

<style scoped>
.eye {
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin-top: 14px;
}

.rule {
  height: 1px;
  margin-bottom: 2px;
  background: var(--fl-head-line);
}

:root.h-gl .rule {
  background: transparent;
}

.row {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.row b {
  font-weight: 600;
  color: var(--fl-ink);
}

.sp {
  flex: 1 1 auto;
}

.name,
.fuel {
  color: var(--fl-label);
  white-space: nowrap;
}

.fuel {
  font-size: 12px;
}

.only,
.one {
  color: var(--fl-files);
}

.one {
  display: inline-flex;
  align-items: center;
  gap: 5px;
}

.line {
  justify-content: space-between;
  color: var(--fl-ink);
}

.note {
  margin: 0;
  display: flex;
  align-items: flex-start;
  gap: 6px;
  font-size: 12px;
  line-height: 1.5;
  color: var(--fl-label);
}

.note :deep(svg) {
  flex-shrink: 0;
  margin-top: 3px;
}

.note.warn {
  color: var(--warn-text, var(--warn));
}

.note.bad {
  color: var(--crash-text);
}
</style>
