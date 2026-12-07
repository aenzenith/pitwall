<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { HOST_NAMES, bitbucketConnecting, hostSettings, hostsView, loadHostsView } from "../../lib/checkpoint";
import { t } from "../../lib/i18n";
import { api, snapshot } from "../../lib/store";
import type { Host, HostProblem } from "../../lib/types";
import HostMark from "./HostMark.vue";

/**
 * Settings › Integrations › Bitbucket or GitHub (Kontrol noktası), the picked integration's part. Its
 * head, then how Pitwall reads the host: Bitbucket with an Atlassian API token typed here, which
 * never comes back (the core shows its head only); GitHub with the gh CLI's own sign-in, whose token
 * Pitwall never keeps. Then the listed projects whose remote is on the host, a switch each; what
 * shows where; and what is told. Everything goes to the core by the hosts' own commands.
 */
const props = defineProps<{ host: Host }>();

/** Where an Atlassian API token is made, and where the gh CLI is found. */
const ATLASSIAN_TOKENS = "https://id.atlassian.com/manage-profile/security/api-tokens";
const GH_SITE = "https://cli.github.com";

const own = computed(() => hostSettings(props.host));
const on = computed(() => !!own.value?.on);
const bitbucket = computed(() => hostsView.value?.bitbucket ?? null);
const github = computed(() => hostsView.value?.github ?? null);

const email = ref("");
const token = ref("");
const error = ref("");
/** "Change token": the form again, over the token kept. */
const changing = ref(false);

/**
 * `empty`: Bitbucket has no token (or one being changed), GitHub no gh signed in; `checking`:
 * Bitbucket is asked; `off`: turned off by the user; `bad`: Bitbucket turned the token down;
 * `ok`.
 */
const state = computed(() => {
  if (props.host === "bitbucket") {
    if (bitbucketConnecting.value) return "checking";
    if (!bitbucket.value?.connected || changing.value) return "empty";
    if (!on.value) return "off";
    return bitbucket.value.refused ? "bad" : "ok";
  }
  if (!github.value?.found || !github.value.login) return "empty";
  return on.value ? "ok" : "off";
});

const headLine = computed(() => {
  if (props.host === "bitbucket") {
    const view = bitbucket.value;
    if (!view?.connected || state.value === "empty" || state.value === "checking") return t("hosts.state.none");
    const who = [view.name, view.email].filter(Boolean).join(" · ");
    return state.value === "off" ? [t("hosts.state.off"), who].filter(Boolean).join(" · ") : who;
  }
  const gh = github.value;
  if (!gh) return "";
  if (!gh.found) return t("hosts.gh.missing");
  if (!gh.login) return t("hosts.gh.signedOut");
  const who = t("hosts.gh.as", { login: gh.login });
  return state.value === "off" ? `${t("hosts.state.off")} · ${who}` : who;
});

/** gh's line: its version, whether its token may read private repositories, and that Pitwall keeps
 * none of it. */
const ghLine = computed(() => {
  const gh = github.value;
  if (!gh?.found) return "";
  return [gh.version ? `gh ${gh.version}` : "gh", gh.repo ? t("hosts.gh.repo") : t("hosts.gh.noRepo"), t("hosts.gh.kept")].join("  ·  ");
});

/** The listed projects on the host, by name: each one's switch. */
const projects = computed(() => (hostsView.value?.projects ?? []).filter((project) => project.host === props.host).sort((a, b) => a.name.localeCompare(b.name)));
const off = computed(() => new Set(own.value?.off ?? []));

const showRest = computed(() => state.value === "ok" || state.value === "bad" || state.value === "off");

onMounted(() => void loadHostsView());
// The token turned down or taken back elsewhere: the view follows.
watch(
  () => snapshot.value?.hosts?.[props.host],
  () => void loadHostsView(),
);

async function connect(): Promise<void> {
  if (!email.value.trim() || !token.value.trim() || bitbucketConnecting.value) return;
  error.value = "";
  bitbucketConnecting.value = true;
  try {
    hostsView.value = await api.bitbucketConnect(email.value, token.value);
    token.value = "";
    changing.value = false;
  } catch (reason) {
    error.value = problemText(reason);
  } finally {
    bitbucketConnecting.value = false;
  }
}

/** A failure's words: the core's fixed reason, by its id. */
function problemText(reason: unknown): string {
  const id = String(reason);
  const known: HostProblem[] = ["token", "scope", "notFound", "limited", "server", "network", "timeout", "answer"];
  const problem = known.find((each) => each === id);
  return t(`checkpoint.problem.${problem ?? "answer"}`);
}

async function disconnect(): Promise<void> {
  error.value = "";
  try {
    hostsView.value = await api.bitbucketDisconnect();
  } catch (reason) {
    error.value = String(reason);
  }
}

function change(): void {
  error.value = "";
  email.value = bitbucket.value?.email ?? "";
  token.value = "";
  changing.value = true;
}

function cancelChange(): void {
  error.value = "";
  token.value = "";
  changing.value = false;
}

function option(name: string, event: Event): void {
  void api.hostsOption(props.host, name, (event.target as HTMLInputElement).checked);
}

function project(path: string, event: Event): void {
  void api.hostsProject(props.host, path, (event.target as HTMLInputElement).checked);
}
</script>

<template>
  <div :class="['agent-head', { faded: state === 'off' || state === 'empty' }]">
    <span class="head-mark"><HostMark :host="host" :size="26" /></span>
    <span class="head-text">
      <span class="agent-name" lang="en">{{ HOST_NAMES[host] }}</span>
      <span class="agent-line">{{ headLine }}</span>
    </span>
  </div>

  <!-- Bitbucket with no token yet: the Atlassian e-mail and token, and where the token is made. -->
  <template v-if="host === 'bitbucket' && (state === 'empty' || state === 'checking')">
    <div class="hook stack">
      <span class="hook-title">{{ t("hosts.bb.token") }}</span>
      <small>{{ t("hosts.bb.tokenHint") }}</small>
      <form class="token" @submit.prevent="connect">
        <input v-model="email" data-h="field" class="mono" type="email" spellcheck="false" autocomplete="off" :placeholder="t('hosts.bb.email')" :aria-label="t('hosts.bb.email')" :readonly="state === 'checking'" />
        <input v-model="token" data-h="field" class="mono" type="password" spellcheck="false" autocomplete="off" placeholder="ATATT…" :aria-label="t('hosts.bb.token')" :readonly="state === 'checking'" />
        <button type="submit" data-h="btn" class="control" :disabled="state === 'checking' || !email.trim() || !token.trim()">
          <span :class="{ hidden: state === 'checking' }">{{ t("clickup.connect") }}</span>
          <Spinner v-if="state === 'checking'" :size="12" class="spin" />
        </button>
        <button v-if="changing" type="button" data-h="btn" class="control" :disabled="state === 'checking'" @click="cancelChange">{{ t("common.cancel") }}</button>
        <button v-else type="button" data-h="btn" class="control" @click="api.openUrl(ATLASSIAN_TOKENS)"><Icon name="arrow-up-right" :size="12" />{{ t("hosts.bb.makeToken") }}</button>
      </form>
      <small class="scopes">read:user:bitbucket · read:repository:bitbucket · read:pullrequest:bitbucket · read:pipeline:bitbucket</small>
    </div>
  </template>

  <!-- GitHub with no gh, or none signed in: where it comes from. -->
  <template v-else-if="host === 'github' && state === 'empty'">
    <div class="hook stack">
      <span class="hook-title">{{ t("hosts.gh.title") }}</span>
      <small>{{ github?.found ? t("hosts.gh.loginHint") : t("hosts.gh.installHint") }}</small>
      <div class="buttons">
        <button v-if="!github?.found" type="button" data-h="btn" class="control" @click="api.openUrl(GH_SITE)"><Icon name="arrow-up-right" :size="12" />{{ t("hosts.gh.site") }}</button>
        <button type="button" data-h="btn" class="control" @click="loadHostsView">{{ t("hosts.gh.check") }}</button>
      </div>
    </div>
  </template>

  <!-- Off by the user's word: nothing is asked of the host. -->
  <template v-else-if="state === 'off'">
    <div class="hook stack">
      <span class="hook-title">{{ t("hosts.offTitle") }}</span>
      <small>{{ t(`hosts.offBody.${host}`) }}</small>
    </div>
  </template>

  <template v-else-if="host === 'bitbucket'">
    <div class="hook">
      <div class="hook-text">
        <span class="hook-title">{{ t("hosts.bb.token") }}</span>
        <small class="tok">{{ bitbucket?.token }}</small>
      </div>
      <div class="buttons">
        <button type="button" data-h="btn" class="control" @click="change">{{ t("clickup.changeToken") }}</button>
        <button type="button" data-h="btn" class="control" @click="disconnect">{{ t("clickup.disconnect") }}</button>
      </div>
    </div>
    <p v-if="state === 'bad'" class="error" role="alert">{{ t("hosts.bb.refused") }}</p>
  </template>

  <template v-else>
    <div class="hook">
      <div class="hook-text">
        <span class="hook-title">{{ t("hosts.gh.title") }}</span>
        <small class="tok">{{ ghLine }}</small>
      </div>
    </div>
    <p v-if="!github?.repo" class="note">{{ t("hosts.gh.repoHint") }}</p>
  </template>
  <p v-if="error" class="error" role="alert">{{ error }}</p>

  <template v-if="showRest">
    <div class="section-label part-label">{{ t("common.projects") }}</div>
    <small class="lead">{{ t(`hosts.projectsHint.${host}`) }}</small>
    <p v-if="!projects.length" class="none">{{ t(`hosts.noProjects.${host}`) }}</p>
    <div v-else class="rows" role="group" :aria-label="t('common.projects')">
      <label v-for="each in projects" :key="each.path" data-h="row" class="row">
        <span class="name">
          {{ each.name }}
          <small class="hint mono">{{ each.repo }}</small>
        </span>
        <input type="checkbox" role="switch" data-h="switch" :checked="!off.has(each.path)" @change="project(each.path, $event)" />
      </label>
    </div>

    <div class="section-label part-label">{{ t("hosts.show") }}</div>
    <div class="rows" role="group">
      <label data-h="row" class="row">
        <span class="name">
          {{ t("hosts.overview") }}
          <small class="hint">{{ t("hosts.overviewHint") }}</small>
        </span>
        <input type="checkbox" role="switch" data-h="switch" :checked="own?.overview !== false" @change="option('overview', $event)" />
      </label>
      <label data-h="row" class="row">
        <span class="name">
          {{ t("hosts.reviews") }}
          <small class="hint">{{ t("hosts.reviewsHint") }}</small>
        </span>
        <input type="checkbox" role="switch" data-h="switch" :checked="own?.reviews !== false" @change="option('reviews', $event)" />
      </label>
    </div>

    <div class="section-label part-label">{{ t("hosts.notify") }}</div>
    <div class="rows" role="group">
      <label data-h="row" class="row check">
        <input type="checkbox" data-h="check" :checked="!!own?.notify.failed" @change="option('notify.failed', $event)" />
        <span class="name">{{ t(`hosts.notifyFailed.${host}`) }}</span>
      </label>
      <label data-h="row" class="row check">
        <input type="checkbox" data-h="check" :checked="!!own?.notify.green" @change="option('notify.green', $event)" />
        <span class="name">{{ t("hosts.notifyGreen") }}</span>
      </label>
      <label data-h="row" class="row check">
        <input type="checkbox" data-h="check" :checked="!!own?.notify.review" @change="option('notify.review', $event)" />
        <span class="name">{{ t("hosts.notifyReview") }}</span>
      </label>
      <label data-h="row" class="row check">
        <input type="checkbox" data-h="check" :checked="!!own?.notify.done" @change="option('notify.done', $event)" />
        <span class="name">{{ t("hosts.notifyDone") }}</span>
      </label>
    </div>
    <small class="privacy">{{ t(`hosts.privacy.${host}`) }}</small>
  </template>
</template>

<style scoped src="./settings.css"></style>
<style scoped>
/* As ClickUp's head: the mark, the name, a line of how it stands. */
.agent-head {
  display: flex;
  align-items: center;
  gap: 14px;
  padding-bottom: 8px;
}

.head-mark {
  width: 30px;
  flex-shrink: 0;
  display: inline-flex;
  justify-content: center;
  color: var(--text-soft);
}

.faded .head-mark,
.faded .agent-name {
  opacity: 0.6;
}

.head-text {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.agent-name {
  font-size: 17px;
  font-weight: 600;
  color: var(--strong);
}

.agent-line {
  font-family: var(--mono, var(--font-mono));
  font-size: 11.5px;
  color: var(--faint);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.hook.stack {
  flex-direction: column;
  align-items: stretch;
  gap: 4px;
  padding: 12px 0 6px;
}

.hook.stack > .hook-title {
  margin-bottom: 2px;
  font-size: 13px;
  color: var(--ink);
}

.hook.stack > small {
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--muted);
}

.hook.stack > .buttons {
  margin-top: 10px;
}

.control {
  position: relative;
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.control .hidden {
  visibility: hidden;
}

.spin {
  position: absolute;
  inset: 0;
  margin: auto;
}

.token {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  margin-top: 8px;
}

.token input {
  flex: 1 1 180px;
  min-width: 0;
}

.hook.stack > .scopes {
  margin-top: 6px;
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--faint);
}

.mono,
.tok {
  font-family: var(--font-mono);
}

.part-label {
  margin: 18px 0 2px;
}

.name .hint {
  display: block;
  margin-top: 2px;
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--muted);
}

.lead {
  display: block;
  margin-bottom: 6px;
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--muted);
}

.row.check {
  gap: 10px;
  min-height: 34px;
  padding: 4px 0;
}

.none,
.note {
  margin: 6px 0 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--muted);
}

.privacy {
  display: block;
  margin-top: 16px;
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--faint);
}

.error {
  margin: 8px 0 0;
  font-size: 12px;
}
</style>
