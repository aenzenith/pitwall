<script setup lang="ts">
// A person's face (their Google picture, else their initials on a colour of their own) or a space's
// mark (its emoji, else its initials on a card of the kit's). `dot`: the user's own status.
import { computed } from "vue";

import Icon from "../../components/Icon.vue";
import { hueOf, initials, people, photoOf, side } from "../../lib/gchat/store";
import type { GChatRow } from "../../lib/types";

const props = withDefaults(defineProps<{ user?: string | null; row?: Pick<GChatRow, "kind" | "title" | "emoji" | "user" | "space"> | null; size?: number; dot?: boolean }>(), { user: null, row: null, size: 30, dot: false });

const TONE = { active: "run", away: "warn", dnd: "bad", idle: "off" } as const;
const who = computed(() => props.user || (props.row?.kind === "direct" || props.row?.kind === "app" ? (props.row.user ?? null) : null));
const name = computed(() => (who.value ? people[who.value]?.name || (props.row?.title ?? "") : (props.row?.title ?? "")));
const photo = computed(() => (who.value ? photoOf(who.value) : null));
const box = computed(() => ({ width: `${props.size}px`, height: `${props.size}px` }));
</script>

<template>
  <span v-if="who" class="ava" :style="{ ...box, fontSize: `${Math.round(size * 0.37)}px`, '--h': hueOf(who) }" aria-hidden="true">
    <img v-if="photo" :src="photo" alt="" draggable="false" />
    <Icon v-else-if="people[who]?.app && !name" name="server" :size="Math.round(size * 0.5)" />
    <template v-else>{{ initials(name) }}</template>
    <i v-if="dot && side.status && who === side.me?.user" class="st" data-h="dot" :data-tone="TONE[side.status.state]"></i>
  </span>
  <span v-else class="ava sp" data-h="card" :data-cut="size > 26 ? 5 : 3" :style="{ ...box, fontSize: `${row?.emoji ? Math.round(size * 0.52) : Math.max(9, Math.round(size * 0.36))}px` }" aria-hidden="true">
    <template v-if="row?.emoji">{{ row.emoji }}</template>
    <Icon v-else-if="row?.kind === 'group'" name="users" :size="Math.round(size * 0.52)" />
    <template v-else>{{ initials(name) }}</template>
  </span>
</template>

<style scoped>
.ava {
  position: relative;
  flex-shrink: 0;
  display: inline-grid;
  place-items: center;
  border-radius: 50%;
  font-weight: 600;
  letter-spacing: 0.02em;
  color: hsl(var(--h) 55% 82%);
  background: hsl(var(--h) 28% 24%);
}
:global([data-theme="light"] .ava:not(.sp)) {
  color: hsl(var(--h) 45% 30%);
  background: hsl(var(--h) 45% 86%);
}
.ava img {
  width: 100%;
  height: 100%;
  border-radius: 50%;
  object-fit: cover;
}
.ava.sp {
  border-radius: 0;
  background: transparent;
  color: var(--text-soft);
  font-family: var(--font-mono);
  letter-spacing: 0;
}
.st {
  position: absolute;
  right: -2px;
  bottom: -2px;
  width: 8px;
  height: 8px;
}
</style>
