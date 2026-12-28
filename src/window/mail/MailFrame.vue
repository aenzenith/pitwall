<script setup lang="ts">
// A mail's own words: its HTML cleaned (lib/mailHtml) in a frame that runs no script, on a sheet of
// paper, its remote pictures kept out until the read pane's picture button (or the setting that
// loads them) has the core fetch them, handed in as `swap`; a mail of plain text as it was written,
// its addresses opening in the browser on a click. Both stay selectable, as text is. Nothing of it
// is kept once the mail is let go. What is blocked goes up to the read pane, whose actions row asks
// about it, so nothing over the paper comes and goes.
import { computed, onBeforeUnmount, watch } from "vue";

import { t } from "../../lib/i18n";
import { MAIL_SANDBOX, cleanMail, mailLinks, mailSrcdoc, textRuns } from "../../lib/mailHtml";
import { api } from "../../lib/store";

const props = defineProps<{ html?: string; text?: string; swap: Record<string, string> }>();
const emit = defineEmits<{ blocked: [addresses: string[]] }>();

const view = computed(() => {
  if (!props.html) return null;
  const cleaned = cleanMail(props.html, props.swap);
  return { srcdoc: mailSrcdoc(cleaned.html), blocked: cleaned.blocked, links: mailLinks(cleaned.html) };
});

watch(
  () => view.value?.blocked ?? [],
  (blocked) => emit("blocked", blocked),
  { immediate: true },
);

// The core opens only a link the mail on screen holds.
watch(
  () => view.value?.links ?? [],
  (links) => void api.mailLinks(links),
  { immediate: true },
);
onBeforeUnmount(() => void api.mailLinks([]));

const runs = computed(() => (props.html || !props.text ? [] : textRuns(props.text)));
</script>

<template>
  <div class="mframe">
    <!-- The paper, white as the mail's own page, in the kit's pane: the pane's edge stands round it
         a hair off, and the paper's corners are cut as the pane's are. -->
    <div v-if="view" class="paperw" data-h="pane" data-cut="8 8 8 8">
      <iframe class="paper" :srcdoc="view.srcdoc" :sandbox="MAIL_SANDBOX" referrerpolicy="no-referrer" :title="t('mail.read.body')"></iframe>
    </div>
    <!-- A mail of plain text stands in the kit's pane, where the paper would. -->
    <pre
      v-else-if="runs.length"
      class="plain"
      data-h="pane"
      data-cut="8 8 8 8"
    ><template v-for="(run, at) in runs" :key="at"><span v-if="run.url" class="lnk" role="link" tabindex="0" @click="api.openUrl(run.url)" @keydown.enter="api.openUrl(run.url)">{{ run.text }}</span><template v-else>{{ run.text }}</template></template></pre>
    <p v-else class="none">{{ t("mail.read.noText") }}</p>
  </div>
</template>

<style scoped src="./reset.css"></style>
<style scoped>
/* Never under a readable height: in a short window the mail scrolls with its attachments under it. */
.mframe {
  flex: 1;
  min-height: 220px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}
/* The mail's own page: a sheet of paper, as mail is written for one; it scrolls within. */
.paperw {
  flex: 1;
  min-height: 0;
  display: flex;
  padding: 3px;
}
/* The pane's cut (8 px) taken in by the 3 px between them: 8 − 3 × (2 − √2) ≈ 6 px. */
.paper {
  flex: 1;
  min-width: 0;
  border: 0;
  background: #ffffff;
  clip-path: polygon(6px 0, calc(100% - 6px) 0, 100% 6px, 100% calc(100% - 6px), calc(100% - 6px) 100%, 6px 100%, 0 calc(100% - 6px), 0 6px);
}
/* WebKitGTK draws nothing of a clipped frame whose page scrolls: there the paper stands inside the
   cut corners instead, square. */
:root[data-platform="linux"] .paper {
  margin: 2px;
  clip-path: none;
}
.plain {
  flex: 1;
  min-height: 0;
  margin: 0;
  padding: 16px 20px;
  overflow: auto;
  font-family: var(--font);
  font-size: 13.5px;
  line-height: 1.62;
  color: var(--text);
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  -webkit-user-select: text;
  user-select: text;
}
.lnk {
  color: var(--text-link);
  text-decoration: underline;
  text-decoration-color: rgba(190, 205, 235, 0.35);
  text-underline-offset: 3px;
  cursor: pointer;
}
.none {
  margin: 0;
  font-size: 12.5px;
  color: var(--text-faint);
}
</style>
