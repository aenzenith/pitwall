<div align="center">
  <img src=".github/readme/icon.png" width="112" height="112" alt="">
  <h1>Pitwall</h1>
  <p>
    <b>The pit wall for your dev machine.</b><br>
    Your dev servers and your Claude Code and Codex sessions, one glance away in the menu bar.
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
  <source media="(prefers-color-scheme: light)" srcset=".github/readme/projects-light.png">
  <img src=".github/readme/projects.png" alt="The Pitwall window: projects in their teams, each with its branch, dev server and Claude state, and the selected project's details, terminal and output">
</picture>

You hand work to Claude in five projects, switch to something else, and forget to come back.
Meanwhile every project wants its own `npm run dev`, ports collide, and a crashed server goes
unnoticed.

Pitwall runs every project's dev server and tells you the moment Claude Code or Codex is waiting on
you. In any project, with or without an editor open.

## Features

### Every server, one click away

Start, stop and restart any project from the menu bar, or start them all in the morning. A busy
port moves to the next free one, a crashed server comes back on its own, and stopping takes the
whole process tree with it. A build, a worker or the tests can be saved as commands beside it; one
marked "Ask before running" waits for your yes.

<p align="center">
  <img src=".github/readme/popover.png" width="320" alt="The menu bar popover: the projects Claude is waiting on you in, then the favourite and running ones with their port, uptime and branch, and what is left of Claude's limits">
</p>

### Know the moment it's your turn

Pitwall follows every Claude Code session, from the terminal or VS Code, and lights an orange dot
when one finishes, asks a question or needs your permission. One click brings that session up
where it was started: its editor tab, its terminal or its card on the board. Codex's sessions are
followed beside them as soon as Pitwall finds Codex on your machine.

The **mini tower** keeps all of it on a second screen. It stays above every other window and never
takes the keyboard.

<p align="center">
  <img src=".github/readme/tower.png" width="248" alt="The mini tower as a list: each project's server and Claude state">
  <br><br>
  <img src=".github/readme/tower-strip.png" width="468" alt="The mini tower as a strip of three-letter codes">
</p>

### Quick switcher

Press <kbd>⌃</kbd> <kbd>⌥</kbd> <kbd>P</kbd> anywhere (<kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>P</kbd>
on Windows and Linux) and type. The projects Claude is waiting in come first: <kbd>↵</kbd> brings
that session up, or opens any other project according to your settings; by default, it focuses
its terminal in Pitwall.

<p align="center">
  <img src=".github/readme/switcher.png" width="640" alt="The quick switcher: a search field and the projects below it, the ones Claude is waiting in first">
</p>

### The whole race in one window

A board per project, whose cards you hand to Claude or Codex and get back to review. The Overview
puts your favourites and the projects at work on a night road, one lane each: a click on the light
of a session that waits on you brings up its question or permission, and the icons under a lane
start a session, open a terminal or the project's files, or add a card. The day's timeline, every
session, what is left of Claude's and Codex's limits and each project's dependencies are a click
away.

<img src=".github/readme/board.png" alt="The Board page: a project's cards in Up next, With Claude, To review and Done, and the selected card's session">
<img src=".github/readme/overview.png" alt="The Overview: projects as lanes on a night road, pitlane-docs waiting on a Bash permission with its lane picked and its icons under it, a crashed server and sessions at work on the other lanes">

### Laps: jobs on a schedule

Have Claude, Codex or a script do something every morning, every few hours or when your fuel
refills: review the night's commits, sum up the open issues, run the tests. A job runs in its
project (or any folder you pick) while Pitwall is open, catches up once on what it missed while
the Mac slept, and can wait for a script's go-ahead or for new commits first. The calendar shows
what ran, what failed and what comes next.

### Claude, Codex and your shell can ask too

- **Team radio.** Claude Code and Codex ask Pitwall about the dev server over MCP instead of
  starting one of their own, and can restart it or add a card to the board. Each tool has its own
  switch.
- **Command line.** `pitwall start`, `stop`, `logs -f` and `run` act on the project of the folder
  you are in. *macOS.*

### Lives in VS Code too

The [Pitwall extension](https://marketplace.visualstudio.com/items?itemName=aenzenith.pitwall-vscode)
shows every open window, its dev server and its Claude session in one panel, in VS Code, Cursor and
VS Code Insiders, with or without the app. When both run they share one view: start a server in the
editor, stop it from the menu bar. Source: [aenzenith/pitwall-vscode](https://github.com/aenzenith/pitwall-vscode).

<p align="center">
  <img src=".github/readme/vscode.png" width="700" alt="VS Code with the Pitwall view in its side bar: this window's project, favourites and other windows with their servers and Claude state">
</p>

### Private by design

No account and no analytics. Claude Code's and Codex's logs are read on your machine, never your
prompts, and a permission wait shows only the tool's name. Codex's limits come from its own logs,
so nothing is asked of OpenAI. Pitwall asks GitHub for its own updates and sends nothing of yours
along.

<br>

> Every page, setting and shortcut is in the [user guide](https://pitwall.aenzenith.com/docs).
> For the full tour, see [pitwall.aenzenith.com](https://pitwall.aenzenith.com).

## Install

Download the latest build from [Releases](https://github.com/aenzenith/pitwall/releases/latest).

- **macOS 13+** (Apple Silicon): `brew install --cask aenzenith/tap/pitwall`, or drag Pitwall from the
  `.dmg` to Applications. It is signed and notarized: the first time, macOS asks whether to open
  an app downloaded from the internet; click Open.
- **Windows 10/11** (`-setup.exe` or `.msi`): the build isn't signed yet, so SmartScreen stops it
  once: More info › Run anyway. Needs WebView2, which Windows 11 and an up-to-date Windows 10
  already have.
- **Linux** (`.AppImage` or `.deb`): `chmod +x Pitwall_*.AppImage` and run it, or
  `sudo apt install ./Pitwall_*.deb`. Needs webkit2gtk-4.1 and a tray through AppIndicator (on
  GNOME, its extension); the tray icon opens a menu rather than the popover.

## Development

Needs Node 22 and stable Rust, plus per platform:

- **macOS**: Xcode Command Line Tools (`xcode-select --install`).
- **Windows**: Microsoft C++ Build Tools (Desktop development with C++) and WebView2.
- **Linux**: the packages in [`tools/linux-check/packages.txt`](tools/linux-check/packages.txt):
  `sudo apt install $(sed 's/#.*//' tools/linux-check/packages.txt)`.

```sh
npm ci
npm run tauri dev
npx vitest run && cargo test --manifest-path src-tauri/Cargo.toml
```

No Linux machine? `tools/linux-check/run.sh` runs the same checks as CI in Docker.

## Licence

[MIT](LICENSE)
