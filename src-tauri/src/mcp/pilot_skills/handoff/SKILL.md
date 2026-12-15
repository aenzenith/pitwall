---
name: handoff
description: Give a piece of work to the right agent and account. Use when the user asks to have something done in a project, or asks which account should take it.
---

# Hand off

1. Call `fuel_status`: pick the agent and the account with the most room left, or the one that
   refills soonest when all run low.
2. Call `tab_list` for the project: a session of the same work that is idle there may take it
   (`tab_send`) instead of a new tab.
3. Open the tab with `tab_open`: the agent, the account by its name, and a prompt that says what to
   do, where, and how the user will know it is done.
4. Say which tab you opened, with which account, and why that one.
