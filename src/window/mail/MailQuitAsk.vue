<script setup lang="ts">
// Before a quit or an update's restart, Posta's mail is put on its servers without a word (lib/mail
// `settle`): the composers' words as drafts, the outbox's waiting mails into Drafts. What couldn't be
// is asked about here: going on all the same lets the waiting ones go unsent; Cancel keeps Pitwall
// as it is. Mounted once by WindowApp, as the files' question is.
import { computed } from "vue";

import { t } from "../../lib/i18n";
import { quitAsk } from "../../lib/mail";
import MailAsk, { type AskButton } from "./MailAsk.vue";

const text = computed(() => {
  const ask = quitAsk.value;
  if (!ask) return "";
  // Each reason once, after what is lost.
  return [t(ask.reason === "quit" ? "mail.quit.text" : "mail.quit.textUpdate"), ...new Set(ask.problems)].join(" ");
});

const buttons = computed<AskButton[]>(() => [
  { id: "cancel", label: t("common.cancel") },
  { id: "go", label: t(quitAsk.value?.reason === "update" ? "mail.quit.goUpdate" : "mail.quit.go"), tone: "danger" },
]);

function answer(id: string): void {
  quitAsk.value?.done(id === "go");
}
</script>

<template>
  <MailAsk v-if="quitAsk" :title="t('mail.quit.title', { count: quitAsk.count })" :text="text" :buttons="buttons" safe="cancel" @answer="answer" />
</template>
