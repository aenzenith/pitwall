---
name: server
description: Check, read and restart this project's dev server through Pitwall instead of running the dev script yourself. Use when the server seems down, when you need its errors, or to see what a change did to it.
---

# The dev server, through Pitwall

Pitwall runs this project's dev server, the one server everything else uses. Don't start a second one with the dev script, and don't probe ports.

1. Call `server_status` first: whether it runs, has stopped, crashed or is busy, its address and port, the error Pitwall shows, and the project's saved commands.
2. Read what it printed with `server_output`. Once you change something, call it with `since_read: true`: you get only the lines that came since you last read that output, which is what your change did.
3. Start, stop or restart it with `server_restart` (`action`: `start`, `stop` or `restart`); it answers with the server's state once that is done. Read `server_output` with `since_read: true` again after it.
4. A saved command (tests, a worker, a build) runs with `run_command` by the name `server_status` gives it, and stops with `stop_command`. A command the user marked "ask first" is refused: ask the user to run it in Pitwall.

If a tool you need isn't among your tools, the user keeps it off in Pitwall (Settings › Claude): tell them which one.
