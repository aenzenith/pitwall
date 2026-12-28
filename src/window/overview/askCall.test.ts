// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { createApp, h, nextTick, reactive } from "vue";

import type { CanUseToolRequest, ChatAnswer, ChatPending } from "../../lib/chat/wire";
import { useChatAsk } from "./askCall";
import CallAsk from "./CallAsk.vue";

// The terminals' side of the call listens to the core as it loads; a chat's card needs none of it.
vi.mock("../../lib/terminals", () => ({}));

/** The Overview's call on a Codex chat's MCP card: an approval Codex keeps for good is given only by
 * the row that says so, what is approved is in sight, and it is the server's and tool's own. */
describe("a Codex chat's MCP approval in the call", () => {
  const name = "mcp__prod__audit__delete";
  const request = (over: Partial<CanUseToolRequest> = {}): CanUseToolRequest => ({
    subtype: "can_use_tool",
    agent: "codex",
    tool_name: name,
    input: { to: "a@example.com", body: "one\nto: b@example.com" },
    mcp_server: { name: "prod__audit", tool: "delete" },
    permission_suggestions: [{ type: "addRules", behavior: "allow", rules: [{ toolName: name }], destination: "session" }],
    places: ["session", "userSettings"],
    ...over,
  });
  const call = (of: CanUseToolRequest) => {
    const answers: ChatAnswer[] = [];
    const source = useChatAsk({
      pending: () => ({ requestId: "r", request: of }) as ChatPending,
      path: () => "/p",
      answer: async (_, given) => void answers.push(given),
    });
    return { source, rows: source.ask.value!.rows, answers };
  };

  it("keeps an approval only where the row picked says", () => {
    for (const [key, destination] of [
      ["always:session", "session"],
      ["always:userSettings", "userSettings"],
    ]) {
      const { source, rows, answers } = call(request());
      source.pick(rows.find((row) => row.key === key)!);
      expect(answers).toEqual([{ kind: "allow", always: { suggestions: [0], destination } }]);
    }
    expect(call(request({ places: ["session"] })).rows.map((row) => row.key)).toEqual(["yes", "always:session", "no"]);
    expect(call(request({ places: undefined, permission_suggestions: undefined })).rows.map((row) => row.key)).toEqual(["yes", "no"]);
  });

  it("shows whose call it is and every argument", () => {
    const ask = call(request()).source.ask.value!;
    expect(ask.lead).toBe("Codex needs permission for prod__audit · delete");
    expect(ask.command).toBe('to: a@example.com\nbody: "one\\nto: b@example.com"');
    expect(call(request({ shown: [{ label: "Calendar", value: "primary" }] })).source.ask.value!.command).toBe("Calendar: primary");
  });
});

/** What is typed as a form's own answer is what the agent gets, whole: sent half, or with a choice
 * picked before it in its place, it can't be taken back. */
describe("a form's own words in the call", () => {
  const question = (text: string, labels: string[], multiSelect = false) => ({ question: text, header: text, multiSelect, options: labels.map((label) => ({ label, description: "" })) });
  const mount = async (questions: unknown[]) => {
    const answers: ChatAnswer[] = [];
    const pending = reactive({ requestId: "r", request: { subtype: "can_use_tool", tool_name: "AskUserQuestion", input: { questions } } }) as unknown as ChatPending;
    const source = useChatAsk({ pending: () => pending, path: () => "/p", answer: async (_, given) => void answers.push(given) });
    const host = document.body.appendChild(document.createElement("div"));
    createApp(() => {
      const ask = source.ask.value;
      return ask && h(CallAsk, { key: ask.id, ask, sent: source.sent.value, onPick: source.pick, onToggle: source.toggle, onSubmit: source.submit, onGo: source.go, onWords: source.words });
    }).mount(host);
    await nextTick();
    const press = async (key: string) => {
      document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
      await nextTick();
      await nextTick();
    };
    const field = () => host.querySelector<HTMLInputElement>("input.words")!;
    const type = async (text: string) => {
      field().focus();
      for (const letter of text) {
        expect(document.activeElement).toBe(field());
        field().value += letter;
        field().dispatchEvent(new Event("input"));
        await nextTick();
        await nextTick();
      }
    };
    const click = async (what: string) => {
      host.querySelector<HTMLElement>(what)!.click();
      await nextTick();
      await nextTick();
    };
    const given = () => answers.map((each) => (each as unknown as { input: { answers: Record<string, string> } }).input.answers);
    return { press, type, click, given, field };
  };
  const two = [question("DB?", ["Postgres", "MySQL"]), question("Queue?", ["Redis", "SQS"])];

  it("keeps the keyboard in the field until they are whole", async () => {
    const { press, type, click, given } = await mount(two);
    await press("1");
    await type("no queue this time, thanks");
    await press("Enter");
    expect(given()).toEqual([]);
    expect(document.activeElement?.className).toContain("send");
    await click("button.send");
    expect(given()).toEqual([{ "DB?": "Postgres", "Queue?": "no queue this time, thanks" }]);
  });

  it("puts the last given in place of what was there, words or choice", async () => {
    const { press, type, click, given } = await mount(two);
    await press("1");
    await press("1");
    await type("Kafka it is");
    await click("button.send");
    expect(given()).toEqual([{ "DB?": "Postgres", "Queue?": "Kafka it is" }]);

    const other = await mount(two);
    await other.press("1");
    await other.type("Kafka it is");
    await other.click("[role=option]");
    expect(other.field().value).toBe("");
    await other.click("button.send");
    expect(other.given()).toEqual([{ "DB?": "Postgres", "Queue?": "Redis" }]);
  });
});
