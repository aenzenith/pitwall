---
name: brief
description: Tell the user where things stand in five lines at most. Use when they ask what is going on, what needs them, or for a summary of the day.
---

# Brief

1. Call `attention`, then `projects`; `checkpoint_status` and `fuel_status` when they matter, and
   `git_log` of each project the user asks about when they want to know what was done or committed.
2. Answer in five lines at most, in this order:
   1. what waits on the user: a permission (the tool by its name) or a question, by project;
   2. what crashed or went red: a server, a CI run;
   3. turns that ended and weren't looked at, cards in review;
   4. fuel, only when an account runs low or refills soon;
   5. what is still at work.
3. End each line with the one act you would take, and offer to do it.
