<script setup lang="ts">
import { going } from "../../lib/nightShift";
import NightLive from "./NightLive.vue";
import NightPlan from "./NightPlan.vue";

/** The night shift in the board's place: the plan of the next one, or the one set or under way.
 * What came of the last one is a dialog of its own (window/NightSummary). */
</script>

<template>
  <NightLive v-if="going" :shift="going" />
  <NightPlan v-else />
</template>
