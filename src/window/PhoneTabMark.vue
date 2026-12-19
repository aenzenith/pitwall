<script setup lang="ts">
import { computed, ref } from "vue";
import ContextMenu from "../components/ContextMenu.vue";
import Icon from "../components/Icon.vue";
import { t } from "../lib/i18n";
import { api, snapshot } from "../lib/store";
defineOptions({ inheritAttrs: false });
const props = defineProps<{ tab: number }>();
const mark = computed(() => snapshot.value?.phoneTabs?.find(mark => mark.tab === props.tab));
const menu = ref<InstanceType<typeof ContextMenu> | null>(null);
const busy = ref(false);
const error = ref(false);
const tip = computed(() => error.value ? t("phoneDoor.error") : mark.value ? t(mark.value.writing ? "phoneDoor.writing" : "phoneDoor.watching", { name: mark.value.device }) : "");
async function cut(): Promise<void> {
  busy.value = true; error.value = false;
  try { await api.phoneCut(); } catch { error.value = true; }
  finally { busy.value = false; }
}
function show(event: MouseEvent): void {
  const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
  const at = event.detail === 0 ? { clientX: box.left, clientY: box.bottom } : event;
  menu.value?.show(at, [{ kind: "item", key: "phone-cut", label: t("phoneDoor.eject"), enabled: !busy.value, run: () => void cut() }]);
}
</script>
<template>
  <slot />
  <button v-if="mark" type="button" :class="['phone-mark', { writing: mark.writing }]" :title="tip" :aria-label="tip" :disabled="busy" @pointerdown.stop @mousedown.stop @mouseup.stop @dblclick.stop @keydown.stop @click.stop="show" @contextmenu.prevent.stop="show"><Icon name="phone" :size="12" /></button>
  <ContextMenu ref="menu" />
</template>
<style scoped>
/* An icon button the tab row draws as it draws its ×: no plate, faint until pointed at. The phone
   that writes is told apart by the warning colour, as the one state that asks for care. */
.phone-mark { flex: 0 0 16px; width: 16px; height: 16px; padding: 0; display: inline-flex; align-items: center; justify-content: center; vertical-align: middle; border: 0; border-radius: 4px; background: transparent; color: var(--text-faint); }
.phone-mark:hover { color: var(--text-strong); background: var(--bg-icon-hover); }
.phone-mark.writing { color: var(--warn-text); }
.phone-mark:disabled { opacity: 0.5; }
</style>
