<script setup lang="ts">
// Over the conversation's end while the view doesn't follow it: the kit's primary plate (the user's
// word, 11 Dec: "daha belirgin ve kit standartlarına uygun"). It is a root of its own, as the
// terminal's find bar is, lifted into the top layer (lib/hud/lift): the kit masks the conversation's
// words under it, so nothing that scrolls under it shows through and its plate shows whole, which a
// ground of its own in the page covered. It stands whole as the panel's surfaces do (data-hwhole),
// stays in its place in the DOM, and its CSS places it over the foot it stands in (lib/hud/follow).
import { onBeforeUnmount, ref, watch } from "vue";
import Icon from "../../components/Icon.vue";
import { follow } from "../../lib/hud/follow";
import { lift, liftAttr } from "../../lib/hud/lift";
import { t } from "../../lib/i18n";

const emit = defineEmits<{ go: [] }>();

const button = ref<HTMLElement | null>(null);
let unfollow = (): void => {};
watch(
  button,
  (el) => {
    unfollow();
    unfollow = () => {};
    if (!el) return;
    lift(el);
    unfollow = follow(el, () => el.parentElement);
  },
  { flush: "post" },
);
onBeforeUnmount(() => unfollow());
</script>

<template>
  <button
    ref="button"
    type="button"
    class="to-end"
    :popover="liftAttr"
    data-hroot="window"
    data-hwhole
    data-z="45"
    data-h="btn"
    data-primary
    :title="t('chat.toEnd')"
    :aria-label="t('chat.toEnd')"
    @click="emit('go')"
  >
    <Icon name="chevron-down" :size="16" />
  </button>
</template>

<style scoped>
/* Centred over the composer, clear of the rows' metas and chevrons along the right. Where the kit
   doesn't draw, a ground of its own keeps the conversation from showing through. */
.to-end {
  position: absolute;
  top: -44px;
  left: calc(50% - 16px);
  z-index: 4;
  width: 32px;
  height: 32px;
  padding: 0;
  border: 0;
  overflow: visible;
  background: var(--bg-dialog);
  -webkit-backdrop-filter: var(--glass-blur-strong);
  backdrop-filter: var(--glass-blur-strong);
}

/* In the top layer: over the middle of the foot's top edge, as far above it as before. */
.to-end[popover] {
  margin: 0;
}

.to-end:popover-open {
  inset: auto;
  top: calc(var(--fy) - 44px);
  left: calc(var(--fx) + var(--fw) / 2 - 16px);
}

/* While the kit draws, its plate is the button's ground. */
:root.h-gl .to-end {
  border-radius: 0;
  background: transparent;
  -webkit-backdrop-filter: none;
  backdrop-filter: none;
}
</style>
