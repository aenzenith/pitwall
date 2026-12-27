import { t, type Key } from "./i18n";

/**
 * What Delta is doing, in words, for the bar's "looking" line while one of its tools runs: "Reading
 * the Git history · race-control" in place of `git_log`. Every tool Delta's line lists (the radio's,
 * src-tauri/src/mcp.rs `TOOLS`, but `board_note` and `board_take`, which aren't Delta's; its own,
 * `PILOT_TOOLS`) and the reading tools its Claude runs with (`Read`, `Grep`, `Glob`). A tool not
 * named here keeps its name, as the line showed it before.
 */
const WORDS = {
  // The radio's.
  server_status: "assistant.tool.server_status",
  server_output: "assistant.tool.server_output",
  server_restart: "assistant.tool.server_restart",
  run_command: "assistant.tool.run_command",
  stop_command: "assistant.tool.stop_command",
  board_add: "assistant.tool.board_add",
  board_list: "assistant.tool.board_list",
  board_edit: "assistant.tool.board_edit",
  board_move: "assistant.tool.board_move",
  board_delete: "assistant.tool.board_delete",
  lap_list: "assistant.tool.lap_list",
  lap_add: "assistant.tool.lap_add",
  lap_edit: "assistant.tool.lap_edit",
  lap_pause: "assistant.tool.lap_pause",
  lap_delete: "assistant.tool.lap_delete",
  team_status: "assistant.tool.team_status",
  fuel_status: "assistant.tool.fuel_status",
  tab_list: "assistant.tool.tab_list",
  tab_open: "assistant.tool.tab_open",
  tab_close: "assistant.tool.tab_close",
  tab_send: "assistant.tool.tab_send",
  tab_wake: "assistant.tool.tab_wake",
  tab_result: "assistant.tool.tab_result",
  tab_wait: "assistant.tool.tab_wait",
  tab_rename: "assistant.tool.tab_rename",
  tab_pin: "assistant.tool.tab_pin",
  tab_keep_awake: "assistant.tool.tab_keep_awake",
  // Delta's own.
  projects: "assistant.tool.projects",
  show_waiting: "assistant.tool.show_waiting",
  attention: "assistant.tool.attention",
  checkpoint_status: "assistant.tool.checkpoint_status",
  checkpoint_give: "assistant.tool.checkpoint_give",
  git_log: "assistant.tool.git_log",
  propose: "assistant.tool.propose",
  app_show: "assistant.tool.app_show",
  quiet: "assistant.tool.quiet",
  day_summary: "assistant.tool.day_summary",
  remember: "assistant.tool.remember",
  clickup_tasks: "assistant.tool.clickup_tasks",
  clickup_task: "assistant.tool.clickup_task",
  clickup_card: "assistant.tool.clickup_card",
  clickup_create: "assistant.tool.clickup_create",
  clickup_read: "assistant.tool.clickup_read",
  clickup_comment: "assistant.tool.clickup_comment",
  clickup_subtask: "assistant.tool.clickup_subtask",
  clickup_check: "assistant.tool.clickup_check",
  clickup_set: "assistant.tool.clickup_set",
  calendar_events: "assistant.tool.calendar_events",
  mail_list: "assistant.tool.mail_list",
  mail_read: "assistant.tool.mail_read",
  mail_card: "assistant.tool.mail_card",
  gchat_spaces: "assistant.tool.gchat_spaces",
  gchat_read: "assistant.tool.gchat_read",
  gchat_search: "assistant.tool.gchat_search",
  gchat_send: "assistant.tool.gchat_send",
  gchat_react: "assistant.tool.gchat_react",
  // Its Claude's reading tools.
  Read: "assistant.tool.read",
  Grep: "assistant.tool.grep",
  Glob: "assistant.tool.glob",
} as const satisfies Record<string, Key>;

/** What a tool of Delta's does, in the app's words; null for one not known here. `name`: the
 * tool's name without its server's prefix (`mcp__pitwall__`). */
export function toolWords(name: string): string | null {
  return Object.prototype.hasOwnProperty.call(WORDS, name) ? t(WORDS[name as keyof typeof WORDS]) : null;
}
