---
name: lap
description: Set up a Pitwall lap, a job this project runs on a schedule while Pitwall is open (an agent given a prompt, a script, or a script whose output goes to an agent). Use when the user wants something done every day, every so often, once later or at the next usage refill.
---

# Adding a lap

1. Call `lap_list` to see this project's jobs, so that the same job isn't added twice. Name one by its id to read its prompt, script and last result.
2. Settle the job with the user when their words leave it open: what runs (`kind`: `agent`, `script` or `script_agent`), what the agent is told or which script runs, and when.
3. Call `lap_add`. Its `when` is one of these, on this computer's clock:
   - `{"kind":"daily","at":"09:00","days":[1,2,3,4,5]}`, days 1 (Monday) to 7, none for every day;
   - `{"kind":"every","minutes":30,"from":"09:00","to":"18:00"}`;
   - `{"kind":"once","at":"2026-11-20 14:00"}`;
   - `{"kind":"refill"}`, when the agent's usage limit refills;
   - `{"kind":"cron","expr":"0 9 * * 1"}`.

   An agent's runs are at least 15 minutes apart. `where: "background"` runs the agent read-only and asks nothing; a tab (the default) lets it ask the user for permissions.
4. A command line you write as its script (`script: {"text": …}`) keeps the job paused until the user has read it on Pitwall's Laps page: tell them so. A saved command (`script: {"command": …}`) runs on its schedule at once; one marked "ask first" is refused.

Change a job you added with `lap_edit`, pause or resume one with `lap_pause`, and delete one you added with `lap_delete`. The user's own jobs are only paused or resumed. If a tool you need isn't among your tools, the user keeps it off in Pitwall (Settings › Claude): tell them which one.
