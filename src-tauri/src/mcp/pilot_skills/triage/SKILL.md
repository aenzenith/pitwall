---
name: triage
description: Hand a crashed server or a red CI run to the project's agent. Use when the user asks why something crashed or went red, or to have it fixed.
---

# Triage

1. Read what failed: `server_output` for a crashed server (its last 60 lines),
   `checkpoint_status` for a red run.
2. Say in two lines what you read and what you think went wrong.
3. Offer the fix as ONE `propose` card: a card on the project's board (`board_add`, its note the
   lines that matter), and a tab of the project's agent with a clear prompt (`tab_open`).
4. Never restart a server on your own to "see if it helps": that is the user's word.
