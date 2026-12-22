<div align="center">
  <img src=".github/readme/icon.png" width="112" height="112" alt="">
  <h1>Pitwall</h1>
  <p>
    <b>Pitwall runs your dev servers and tells you when Claude Code, Codex or Antigravity is waiting on you.</b>
  </p>
  <p>
    <a href="https://github.com/aenzenith/pitwall/releases/latest"><b>Download</b></a> ·
    <a href="https://pitwall.aenzenith.com">Website</a> ·
    <a href="https://pitwall.aenzenith.com/docs">User guide</a> ·
    <a href="https://marketplace.visualstudio.com/items?itemName=aenzenith.pitwall-vscode">VS Code extension</a>
  </p>
  <sub>Free and open source · macOS, Windows and Linux · seven languages</sub>
</div>

<br>

<picture>
  <source media="(prefers-color-scheme: light)" srcset=".github/readme/overview-light.png">
  <img src=".github/readme/overview.png" alt="The Pitwall window on the Overview, each project in a lane of the night road: pitlane-docs waits for permission to use Bash, sessions are at work in telemetry-api, paddock and garage-admin, and race-control's server has crashed">
</picture>

You give Claude a task in one project and Codex another in a second, then go and read something
else. Half an hour later one of them has been waiting on a permission for twenty minutes, and the
dev server you needed crashed while nobody looked.

Pitwall lives in the menu bar and keeps watch for you. It runs each project's dev server, follows
every Claude Code, Codex and Antigravity CLI session on the machine wherever it was started, and tells you the
moment one of them waits on you.

## Features

### The Overview

The window opens on the Overview. Every project you favourited or that is at work gets a lane on a
night road, and each of its sessions is a light on that lane, so you see at a glance which one is
at work and which one waits on you. The tower beside the road lists the projects in the order they
need you. A click on a waiting light opens its call, where you read what the agent last said and,
for a session in one of Pitwall's own tabs, answer its question or permission right there.

Over the road, the fuel gauges show what is left of Claude's and Codex's limits and whether your
pace lasts until the refill, and "On the road" lists what comes next, such as a refill or a lap's
next run. With the light theme the road turns to dusk.

### Every dev server, one click away

Start, stop and restart any project's dev server from the menu bar, or start a whole team of
projects together in the morning. When its port is taken, the server moves to the next free one.
A server that crashes comes back on its own, and Stop takes its whole process tree down with it.

Next to the server you can save the other commands a project needs, like a worker or the tests.
One marked "Ask before running" never starts by itself: it waits in the window for your yes,
whoever started the server.

<p align="center">
  <img src=".github/readme/popover.png" width="372" alt="The menu bar popover: the sessions waiting on you come first, then the projects with their servers, and Claude's and Codex's fuel sits at its foot">
</p>

### Know the moment it's your turn

Pitwall follows every Claude Code session through a hook it adds to Claude Code's settings,
whether the session runs in a terminal, in VS Code or in one of Pitwall's tabs. Codex is followed
beside it once Pitwall finds Codex on your machine; Pitwall's hook for Codex starts reporting after
you trust it in Codex's `/hooks`. Antigravity, Google's CLI, is followed the same way once Pitwall
finds it and you install Pitwall's hook for it in Settings › Agents; it opens in Pitwall's own
tabs, takes cards and laps there, and its questions and permissions are seen in those tabs. When
a session finishes, asks a question or needs your
permission, its light changes and a notification tells you. One click brings the session up where
it runs.

The pit board can tell your phone as well, over ntfy, Telegram or a webhook you give it. It is off
until you turn it on.

The **mini tower** keeps all of it on a second screen, as a list or as a strip. It stays above
other windows and never takes the keyboard.

<p align="center">
  <img src=".github/readme/tower.png" width="248" alt="The mini tower as a list: each project's state, and the fuel of Claude and Codex">
  <br><br>
  <img src=".github/readme/tower-strip.png" width="531" alt="The mini tower as a strip: each project's three-letter code with its light, and both agents' fuel">
</p>

If you use more than one Claude or Codex account, Pitwall keeps each in a folder of its own and
starts new sessions with the one you pick. The Fuel page shows the limits of the account in use.

When you quit with something still open, such as uncommitted changes or a session at work, the
**chequered flag** lists it first. You can turn it off in Settings › General.

### A terminal under every page

A terminal panel sits under every page, and each project keeps its own tabs in it. A tab holds a
shell, a Claude or Codex session or Pitwall's own Claude chat, and a menu at the end of the row
shows the output of the project's server and commands. You can lay the tabs out in panes and pin
the ones you keep. <kbd>⌃</kbd> <kbd>⇥</kbd> goes back to the tabs you last looked at, and
<kbd>⌘</kbd> <kbd>F</kbd> searches the one in front. The panel can also float, or move into a
window of its own.

<img src=".github/readme/terminal.png" alt="The terminal panel open over the Overview on telemetry-api, with tabs for a shell, Claude, Codex and Pitwall's own Claude chat; in the chat, Claude has edited a file, run the tests and answered">

The send window (<kbd>⇧</kbd> <kbd>⌘</kbd> <kbd>I</kbd>) writes one message to several tabs at
once. It skips every tab that can't take it right then, like an agent showing a dialog or a shell
that is running a program.

The chat is Pitwall's own view of a Claude Code session. A message waiting in its queue can still
be edited, and you can talk instead of typing: whisper.cpp writes your voice message down on your
machine, after a one-time download of its model, and the recording never leaves it. A computer
with an x86-64 processor that lacks AVX2 shows no microphone.

The project column on the panel's left shows each project's branch, its changes and the commits
coming in. To count those, Pitwall fetches each project's remote every five minutes; you can turn
that off in Settings › Projects. On Windows a new tab opens cmd, PowerShell or pwsh, and as
administrator when you pick it.

### Files and source control

A project's Files window shows its tree with Git's marks and opens files in a read-only viewer with
syntax colours. Markdown and SVG files have a preview. <kbd>⌘</kbd> <kbd>P</kbd> searches file
names and <kbd>⇧</kbd> <kbd>⌘</kbd> <kbd>F</kbd> searches inside the files. The Source control tab
walks the branch's history and shows what each commit changed. The window never writes a file:
"Open in editor" takes you to the line in your own editor.

### The board

Each project has a board with four columns: Up next, the agent's column, To review and Done. Give a
card to Claude or Codex with the model and mode you pick, and it comes back to To review when the
agent's turn ends. A card can also wait for your limits to refill and start itself then. A card
opens like a page, and its note is written in live Markdown.

<img src=".github/readme/board.png" alt="The Board with telemetry-api's cards in Up next, With agents, To review and Done; the card Claude is working on shows its session, its tokens, its radio calls and Claude's last message">

### Laps: jobs on a schedule

A lap runs a job while Pitwall is open: an agent's session, a script, or a script and then an
agent. It can run at a time of day, every so many minutes, once, when your limits refill or on a
cron line, in a project or in a folder you pick. Claude might read the night's commits every
morning while a script runs the tests every hour. A job can wait for a script's go-ahead or for
new commits before it starts, and a run it missed while the computer slept runs once when it wakes,
if the job's grace allows. When
an agent's run stops on a question or a permission, you answer it from the Overview.

<img src=".github/readme/laps.png" alt="The Laps page: scheduled jobs with the time left until each one's next run and its last runs; the selected job writes stand-up notes on weekdays at 08:30">

### Fuel

The Fuel page shows what is left of Claude's limits and Codex's, when each refills and whether
your pace lasts until then. Beside the gauges it breaks today's tokens and their API-equivalent
cost down by model, by project and by hour.

<img src=".github/readme/fuel.png" alt="The Fuel page: Claude's 5-hour session, week and Fable limits as gauges, and beside them today's tokens and API-equivalent cost by hour and by model">

### Today, Sessions and the Garage

Today lays the day out on a timeline: when each session worked and waited, and which servers and
commands ran. You can export any range of days to a CSV file. Sessions lists every Claude and Codex
session, and a session's details show what its agent last said. The Garage compares each project's
lock files with the installed packages and installs what's missing. It also shows the migrations
still waiting to run, for Laravel, Rails, Django, Prisma and others.

### Quick switcher

Press <kbd>⌥</kbd> <kbd>⇧</kbd> <kbd>P</kbd> anywhere (<kbd>Ctrl</kbd> <kbd>Alt</kbd>
<kbd>P</kbd> on Windows and Linux) and type. The projects where an agent waits on you come first:
<kbd>↵</kbd> brings that session up, and any other project opens the way Settings › Projects says.
Press <kbd>+</kbd> to write a card for a project's board without leaving what you were doing.

<p align="center">
  <img src=".github/readme/switcher.png" width="640" alt="The quick switcher: a search field and the projects below it, the ones waiting on you first">
</p>

### Claude, Codex and your shell can ask too

- **Team radio.** Claude Code and Codex reach Pitwall as an MCP server. They ask it about the dev
  server and its output instead of starting a server of their own, and they can restart it or add
  cards to the board. Tools that do more, like running a saved command, planning laps or opening
  and messaging terminal tabs, stay off until you switch them on. A call reaches only the project
  it comes from.
- **Command line.** `pitwall status`, `start`, `logs -f`, `run <name>` and `card` act on the
  project of the folder you are in, or on the one you name. It works on macOS only so far.
- **`pitwall://` links.** Once you turn them on in Settings › General, a link such as
  `pitwall://restart?project=paddock` starts, stops, restarts or shows a project from Raycast,
  Shortcuts or a script. Links work on macOS only so far.

### Lives in VS Code too

The [Pitwall extension](https://marketplace.visualstudio.com/items?itemName=aenzenith.pitwall-vscode)
shows every open window, its dev server and its Claude session in one panel, in VS Code, Cursor and
VS Code Insiders, with or without the app. When both run they share one view: start a server in the
editor, stop it from the menu bar. Source: [aenzenith/pitwall-vscode](https://github.com/aenzenith/pitwall-vscode).

<p align="center">
  <img src=".github/readme/vscode.png" width="700" alt="VS Code with the Pitwall view in its side bar: this window's project, favourites and other windows with their servers and Claude state">
</p>

<br>

> Every page, setting and shortcut is in the [user guide](https://pitwall.aenzenith.com/docs).

## Privacy

Pitwall has no account and no analytics, and it reads everything on your own machine.

- It reads Claude Code's and Codex's logs locally, for times, states, session names and token
  counts. It never reads your prompts. What an agent last said is read only when you open it, and
  never stored.
- A permission wait shows the tool's name only, never the command or its input.
- Of Antigravity it reads what Pitwall's own hook writes and the last lines of its conversation
  logs, for their states only. It never reads Antigravity's sign-in and asks Google nothing.
- Claude's limits come from Anthropic's usage endpoint, asked with Claude Code's own sign-in, which
  Pitwall never stores. Codex's limits come from Codex's own logs, so nothing is asked of OpenAI.
- The pit board sends something off the machine only once you turn it on: the project's name, what
  happened and, for a permission, the tool's name. It never sends a path, a command, a card or any
  text you or an agent wrote.
- Pitwall asks GitHub for its own updates, checks their signature and sends nothing of yours along.
  A voice model is downloaded once, when you ask for it.
- Unless you turn it off, Pitwall runs `git fetch` for your projects every five minutes. It moves
  only the remote-tracking branches and never asks you for a password.

The user guide's [privacy page](https://pitwall.aenzenith.com/docs/privacy) lists what is read,
kept and sent.

## Install

Download the latest release from
[Releases](https://github.com/aenzenith/pitwall/releases/latest).

- **macOS 13 or later, Apple Silicon:** `brew install --cask aenzenith/tap/pitwall`, or drag
  Pitwall from the `.dmg` to Applications. It is signed and notarized, so macOS only asks once
  whether to open an app downloaded from the internet; click Open. There is no Intel build.
- **Windows 10 or 11** (`-setup.exe` or `.msi`): the build isn't signed yet, so SmartScreen stops
  it the first time: click More info, then Run anyway. It needs WebView2, which Windows 11 and an
  up-to-date Windows 10 already have.
- **Linux** (`.AppImage` or `.deb`): run `chmod +x Pitwall_*.AppImage` and start it, or
  `sudo apt install ./Pitwall_*.deb`. It needs webkit2gtk-4.1 and a tray through AppIndicator (on
  GNOME, its extension). The tray icon opens a menu rather than the popover.

## Development

You need Node 22 and stable Rust, plus:

- **macOS:** the Xcode Command Line Tools (`xcode-select --install`).
- **Windows:** the Microsoft C++ Build Tools (Desktop development with C++) and WebView2.
- **Linux:** the packages in [`tools/linux-check/packages.txt`](tools/linux-check/packages.txt),
  installed with `sudo apt install $(sed 's/#.*//' tools/linux-check/packages.txt)`.

```sh
npm ci
npm run tauri dev                                    # run the app
npx vue-tsc --noEmit                                 # type check
npx vitest run                                       # UI tests
cargo test --manifest-path src-tauri/Cargo.toml      # core tests
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
```

CI runs the same checks on macOS, Windows and Linux, and fails on any clippy warning. Without a
Linux machine, `tools/linux-check/run.sh` runs CI's Linux checks in Docker.

## Licence

[MIT](LICENSE)
