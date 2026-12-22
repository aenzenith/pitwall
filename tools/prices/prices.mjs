// Makes the app's prices file (src-tauri/src/prices.rs) from models.dev's list and the file
// published before it. A new model is taken as it is listed; whatever looks wrong is held back for
// a person, the price published before it staying: a published price that changed, one out of
// bounds, and one the app has no words for (its cache writes cost 1.25× input; a longer prompt
// multiplies everything on Claude, input ×2 and output ×1.5 past 272K on Codex).

const near = (a, b) => Math.abs(a - b) <= 1e-6 * Math.max(1, Math.abs(a), Math.abs(b));
const isPrice = (value) => typeof value === "number" && Number.isFinite(value) && value > 0 && value <= 500;

/** The times by which every price of `cost` is `base`'s, or null when they differ. */
function timesOf(base, cost) {
  const times = cost.input / base.input;
  return near(cost.output, base.output * times) && near(cost.cache_read ?? NaN, base.cache_read * times) ? Number(times.toFixed(6)) : null;
}

/** One model as the file has it, or why it is held. */
function entryOf(agent, model) {
  const cost = model.cost;
  if (![cost.input, cost.output, cost.cache_read].every(isPrice) || cost.cache_read > cost.input || cost.output < cost.input) return { why: "a price out of bounds" };
  if (cost.cache_write !== undefined && !near(cost.cache_write, cost.input * 1.25)) return { why: "cache writes aren't 1.25× input" };
  const entry = { input: cost.input, output: cost.output, read: cost.cache_read };
  const tiers = cost.tiers ?? [];
  if (agent === "codex") {
    const [tier] = tiers;
    const usual = tiers.length === 1 && tier.tier?.type === "context" && tier.tier.size === 272_000 && near(tier.input, cost.input * 2) && near(tier.output, cost.output * 1.5) && near(tier.cache_read, cost.cache_read * 2);
    return usual ? { entry } : { why: "its long-context prices aren't ×2 and ×1.5 past 272K" };
  }
  if (tiers.length) {
    const times = tiers.length === 1 && tiers[0].tier?.type === "context" ? timesOf(cost, tiers[0]) : null;
    if (times === null || times < 1 || times > 100) return { why: "its long-context prices don't share one multiplier" };
    entry.long = { from: tiers[0].tier.size, times };
  }
  const fast = model.experimental?.modes?.fast?.cost;
  if (fast) {
    const times = timesOf(cost, fast);
    if (times === null || times < 1 || times > 100) return { why: "its fast mode's prices don't share one multiplier" };
    entry.fast = times;
  }
  return { entry };
}

const same = (a, b) => ["input", "output", "read", "fast"].every((key) => a[key] === b[key]) && a.long?.from === b.long?.from && a.long?.times === b.long?.times;
/** Whether `b` only tells more than `a` did: fast mode's price, which comes to the list later. */
const adds = (a, b) => a.fast === undefined && same(a, { ...b, fast: undefined });

/** The models of an agent in the list: the ones with a price for cached tokens; of OpenAI's, Codex's
 * alone and none from before `since`, whose prices came another way and are in the app's own table. */
const AGENTS = {
  claude: { provider: "anthropic", takes: (id) => /^claude-[a-z0-9.-]+$/.test(id), since: "" },
  codex: { provider: "openai", takes: (id) => /^gpt-\d+(\.\d+)?(-[a-z]+)?$/.test(id) && !id.endsWith("-healthcare"), since: "2026-06" },
};

/** `accept`: ids whose held change a person looked at, or `all`. */
export function makePrices(list, before, accept = [], today = new Date().toISOString().slice(0, 10)) {
  const next = { schema: 1, updated: today, claude: { ...before?.claude }, codex: { ...before?.codex } };
  const held = [];
  const added = [];
  for (const [agent, { provider, takes, since }] of Object.entries(AGENTS)) {
    const models = Object.entries(list?.[provider]?.models ?? {}).filter(([id, model]) => takes(id) && model?.cost?.cache_read !== undefined && (model.release_date ?? "9") >= since);
    // A list with nothing of an agent's is a broken one.
    if (!models.length) throw new Error(`models.dev lists no ${provider} model with a price`);
    for (const [id, model] of models) {
      const { entry, why } = entryOf(agent, model);
      const old = next[agent][id];
      if (!entry) held.push({ id, why });
      else if (!old || adds(old, entry) || accept.includes(id) || accept.includes("all")) {
        if (!old || !same(old, entry)) added.push(id);
        next[agent][id] = entry;
      } else if (!same(old, entry)) held.push({ id, why: `its price changed from ${JSON.stringify(old)} to ${JSON.stringify(entry)}` });
    }
    next[agent] = Object.fromEntries(Object.entries(next[agent]).sort(([a], [b]) => (a < b ? -1 : 1)));
  }
  return { prices: added.length ? next : before, added, held };
}
