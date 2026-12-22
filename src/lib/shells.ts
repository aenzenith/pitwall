import { t, type Key } from "./i18n";
import type { Shell, ShellChoice, TerminalShells } from "./types";

/** Each of Windows' shells (core/shells.rs) by its name as Windows gives it; macOS' and Linux'
 * go by their programs' own names. */
const SHELL_LABELS: Partial<Record<Shell, Key>> = {
  cmd: "terminal.shell.cmd",
  powershell: "terminal.shell.powershell",
  pwsh: "terminal.shell.pwsh",
};

/** What a menu that offers no shell holds. */
export const NO_SHELLS: TerminalShells = { shells: [], elevate: null, own: null };

export function shellLabel(shell: Shell): string {
  const key = SHELL_LABELS[shell];
  return key ? t(key) : shell;
}

/** A shell a menu offers; `usual`: the one a new tab opens with none picked. `choice` is none for
 * the user's own shell, which the core knows by itself. */
export type ShellRow = { key: string; label: string; shell: Shell | null; choice: ShellChoice | null; usual: boolean };

/** The shells a menu offers, the usual one marked: on Windows the installed ones, Command Prompt
 * the usual; elsewhere the user's own, then the others. Empty where there is nothing to pick. */
export function shellRows({ shells, own }: TerminalShells): ShellRow[] {
  if (!shells.length) return [];
  const rows = shells.map((shell) => ({ key: shell, label: shellLabel(shell), shell, choice: { shell, elevated: false }, usual: own === null && shell === "cmd" }));
  return own === null ? rows : [{ key: "own", label: own, shell: null, choice: null, usual: true }, ...rows];
}

/** The same shells as an administrator's: Windows alone. */
export function adminRows({ shells, elevate }: TerminalShells): ShellRow[] {
  return elevate === null ? [] : shells.map((shell) => ({ key: `admin-${shell}`, label: shellLabel(shell), shell, choice: { shell, elevated: true }, usual: false }));
}

/** The mark a shell tab and its pane's head carry: PowerShell's own, else a prompt's. */
export function shellIcon(shell: Shell | null | undefined): "powershell" | "terminal" {
  return shell === "powershell" || shell === "pwsh" ? "powershell" : "terminal";
}
