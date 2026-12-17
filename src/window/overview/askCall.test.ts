// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";

import type { CanUseToolRequest, ChatAnswer, ChatPending } from "../../lib/chat/wire";
import { useChatAsk } from "./askCall";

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
