---
name: team
description: Hand a side job to another Claude or Codex session in a tab of this project's Pitwall terminal panel, wait for it and read its answer. Use when a part of the work can run beside yours, or the user asks for a second agent or another account.
---

# Handing a job to another tab

1. Call `team_status` (or `tab_list`) to see who already works in this project, so that two sessions don't change the same files.
2. Open the tab with `tab_open`: `kind` (`claude`, `codex`, `antigravity`, `chat`, `codex-chat` or `antigravity-chat`), a `prompt` that holds the whole job, and a `mode`. The radio answers no dialog, so a tab that writes files needs `acceptEdits` (a chat's `auto`, Codex's `normal`, a Codex chat's `auto`, Antigravity's `normal`), else it stops at its first permission and waits for the user; a tab that only looks takes `plan` (Codex's `readOnly`). With `fuel_status` you can pick an `account` that has room left.
3. Call `tab_wait` with the tab's id. Each call waits 45 seconds at most: call it again while the tab is still at work, and do your own part meanwhile.
4. Once it is done, read its answer with `tab_result`. A tab that stopped at a dialog waits for the user: tell them which tab it is.
5. Close the tabs you opened with `tab_close` once you no longer need them. Leave the user's own tabs open.

If a tool you need isn't among your tools, the user keeps it off in Pitwall (Settings › Claude): tell them which one.
