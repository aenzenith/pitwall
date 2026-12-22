// node tools/prices/run.mjs <models.dev's api.json> <the published prices.json, may be missing> <folder to write into>
// Writes prices.json only when something changed, and held.md only when something waits for a person.
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { makePrices } from "./prices.mjs";

const [listFile, beforeFile, out] = process.argv.slice(2);
const read = (file) => JSON.parse(readFileSync(file, "utf8"));
const accept = (process.env.ACCEPT ?? "").split(",").map((id) => id.trim()).filter(Boolean);
const { prices, added, held } = makePrices(read(listFile), existsSync(beforeFile) ? read(beforeFile) : null, accept);

if (added.length) writeFileSync(join(out, "prices.json"), JSON.stringify(prices, null, 1) + "\n");
if (held.length) {
  const rows = held.map(({ id, why }) => `- \`${id}\`: ${why}`).join("\n");
  writeFileSync(join(out, "held.md"), `These models wait for a look; the app keeps the price it had for each, or none.\n\n${rows}\n\nA changed price that is right is taken by running the **Prices** workflow by hand with its id in \`accept\` (or \`all\`). Any other needs a change in \`tools/prices/prices.mjs\` or the app.\n`);
}
console.log(`changed: ${added.join(", ") || "none"}\nheld: ${held.map((each) => `${each.id} (${each.why})`).join(", ") || "none"}`);
