<script setup lang="ts">
import { onMounted, ref } from "vue";

import { t } from "../../../lib/i18n";

/** Something of the task is deleted for everyone: asked under what goes, with the keyboard on the way
 * out. */
defineProps<{ text: string }>();
const emit = defineEmits<{ yes: []; no: [] }>();
const no = ref<HTMLButtonElement | null>(null);
onMounted(() => no.value?.focus({ preventScroll: false }));
</script>

<template>
  <div class="acts ask" role="alertdialog" :aria-label="text" @keydown.esc.stop.prevent="emit('no')">
    <span class="grow hint">{{ text }}</span>
    <button ref="no" type="button" data-h="btn" class="t" @click="emit('no')">{{ t("common.cancel") }}</button>
    <button type="button" data-h="btn" data-tone="bad" class="t bad" @click="emit('yes')">{{ t("common.delete") }}</button>
  </div>
</template>

<style scoped src="../reset.css"></style>
<style scoped src="./task.css"></style>
<style scoped>
.ask {
  margin-top: 4px;
}
</style>
