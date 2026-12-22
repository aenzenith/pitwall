import { expect, it } from "vitest";
import { makePrices } from "./prices.mjs";

const cost = (input: number, output: number, cache_read: number, more = {}) => ({ cost: { input, output, cache_read, cache_write: input * 1.25, ...more } });
const tiers = (input: number, output: number, cache_read: number) => ({ tiers: [{ input: input * 2, output: output * 1.5, cache_read: cache_read * 2, tier: { type: "context", size: 272_000 } }] });
const list = (claude: object, codex: object = {}) => ({ anthropic: { models: claude }, openai: { models: { "gpt-1-sol": cost(2, 10, 0.1, tiers(2, 10, 0.1)), ...codex } } });

it("takes a new model and holds back what a person should look at", () => {
  const first = makePrices(list({ "claude-opus-9": cost(4, 20, 0.2) }), null);
  expect(first.prices.claude["claude-opus-9"]).toEqual({ input: 4, output: 20, read: 0.2 });
  expect(first.held).toEqual([]);

  // A published price that changes stays until it is accepted; a new model beside it is taken.
  const changed = list({ "claude-opus-9": cost(40, 200, 2), "claude-opus-10": cost(3, 15, 0.3) });
  const next = makePrices(changed, first.prices);
  expect(next.prices.claude["claude-opus-9"].input).toBe(4);
  expect(next.added).toEqual(["claude-opus-10"]);
  expect(next.held.map((each) => each.id)).toEqual(["claude-opus-9"]);
  expect(makePrices(changed, next.prices, ["claude-opus-9"]).prices.claude["claude-opus-9"].input).toBe(40);

  // Nothing new: the very file before, so nothing is published. A model gone from the list stays.
  expect(makePrices(list({ "claude-opus-10": cost(3, 15, 0.3) }), next.prices).prices).toBe(next.prices);
});

it("holds a model whose prices the app can't work out", () => {
  const odd = list(
    { "claude-a": cost(4, 20, 0.2, { cache_write: 4 }), "claude-b": cost(4, 20, 9), "claude-c": cost(4, 2000, 0.2), "claude-d": { ...cost(4, 20, 0.2), experimental: { modes: { fast: { cost: { input: 8, output: 90, cache_read: 0.4 } } } } } },
    { "gpt-2-sol": cost(2, 10, 0.1) },
  );
  const { prices, held } = makePrices(odd, null);
  expect(held.map((each) => each.id)).toEqual(["claude-a", "claude-b", "claude-c", "claude-d", "gpt-2-sol"]);
  expect(prices.claude).toEqual({});
  expect(() => makePrices({ anthropic: { models: {} } }, null)).toThrow();
});
