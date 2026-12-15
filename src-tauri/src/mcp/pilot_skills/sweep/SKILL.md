---
name: sweep
description: Close the terminal tabs whose work is over, across every project or one. Use when the user asks to tidy up, close finished tabs or free memory.
---

# Sweep the tabs

1. Call `projects`, then `tab_list` for each project the user named (every project with tabs when
   they named none).
2. A tab may close when:
   - its shell is idle and runs no program, or
   - its agent's turn is over and its result was looked at.
   A tab whose turn ended and wasn't looked at yet goes on the list unticked: say so in its label.
3. Never put on the list a pinned tab, an administrator's, one that shows a dialog, one whose agent
   is at work, or a shell that runs a program.
4. Put every tab that may close into ONE `propose` card: its title says how many ("Close 4 tabs?"),
   each label says the project, the tab's name and why ("telemetry-api · pest · idle shell, 38 min").
5. When the answer comes, say in one line what closed and what stayed.
