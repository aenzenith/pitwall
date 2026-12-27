// What can be done with a chat from its row in the list, its head or the floating window's.
import type { ContextEntry, ContextSubEntry } from "../../components/ContextMenu.vue";
import { t, type Key } from "../i18n";
import { api, snapshot } from "../store";
import type { GChatRow, GChatSection } from "../types";
import { floatChat, openInGoogle, say, sheet, side, tried } from "./store";

export const TELLS = ["ALL", "MAIN_CONVERSATIONS", "FOR_YOU", "OFF"] as const;
/** How a chat may tell of itself: a direct message knows no threads or mentions. */
export function tellsFor(kind: GChatRow["kind"]): (typeof TELLS)[number][] {
  return kind === "space" ? [...TELLS] : ["ALL", "OFF"];
}

/** A section's name: the user's own, or Chat's own ones in the app's language. */
export function sectionTitle(section: GChatSection): string {
  return section.kind === "CUSTOM_SECTION" ? section.title : t(`gchat.section.${section.kind}` as Key);
}
/** The section a chat goes to when nothing says otherwise. */
export function defaultSection(row: Pick<GChatRow, "kind">): string {
  return row.kind === "space" ? "DEFAULT_SPACES" : row.kind === "app" ? "DEFAULT_APPS" : "DEFAULT_DIRECT_MESSAGES";
}

export function setTell(space: string, change: { setting?: string; muted?: boolean }): Promise<boolean> {
  return tried(() => api.gchatSpaceTell(space, change));
}
export function moveTo(space: string, section: string): Promise<boolean> {
  return tried(() => api.gchatSection("move", section, "", { space }));
}
export function newSection(space?: string): void {
  sheet.value = { kind: "name", title: t("gchat.section.new"), label: t("gchat.section.name"), value: "", yes: t("gchat.create"), run: (name) => api.gchatSection("new", "", name, space ? { space } : {}) };
}
export function sectionMenu(section: GChatSection, at: number, all: GChatSection[]): ContextEntry[] {
  const own = section.kind === "CUSTOM_SECTION";
  const place = (order: number): void => void tried(() => api.gchatSection("place", section.name, "", { order }));
  return [
    { kind: "item", key: "new", label: t("gchat.section.new"), icon: "plus", run: () => newSection() },
    { kind: "sep", key: "s0" },
    { kind: "item", key: "up", label: t("gchat.section.up"), enabled: at > 0, run: () => place(at) },
    { kind: "item", key: "down", label: t("gchat.section.down"), enabled: at < all.length - 1, run: () => place(at + 2) },
    ...(own
      ? ([
          { kind: "sep", key: "s1" },
          { kind: "item", key: "rename", label: t("gchat.section.rename"), icon: "pencil", run: () => (sheet.value = { kind: "name", title: t("gchat.section.rename"), label: t("gchat.section.name"), value: section.title, yes: t("common.save"), run: (name) => api.gchatSection("rename", section.name, name) }) },
          {
            kind: "item",
            key: "remove",
            label: t("gchat.section.remove"),
            icon: "trash",
            danger: true,
            run: () => (sheet.value = { kind: "confirm", title: t("gchat.section.removeTitle", { name: section.title }), text: t("gchat.section.removeText"), yes: t("gchat.section.removeYes"), danger: true, run: () => api.gchatSection("remove", section.name) }),
          },
        ] as ContextEntry[])
      : []),
  ];
}

export function askLeave(row: GChatRow): void {
  sheet.value = { kind: "confirm", title: t("gchat.leave.title", { chat: row.title }), text: t("gchat.leave.text"), yes: t("gchat.leave.yes"), danger: true, run: () => api.gchatLeave(row.space) };
}

export function rowMenu(row: GChatRow, more: { info?: () => void; float?: boolean } = {}): ContextEntry[] {
  const sections: ContextSubEntry[] = side.value.sections
    .filter((section) => section.kind === "CUSTOM_SECTION" || section.kind === defaultSection(row))
    .map((section) => ({ kind: "item", key: section.name, label: sectionTitle(section), checked: row.section ? row.section === section.name : section.kind === defaultSection(row), run: () => void moveTo(row.space, section.name) }));
  if (sections.length) sections.push({ kind: "sep", key: "sn" });
  sections.push({ kind: "item", key: "new", label: t("gchat.section.newWith"), run: () => newSection(row.space) });
  const tells: ContextSubEntry[] = tellsFor(row.kind).map((setting) => ({ kind: "item", key: setting, label: t(`gchat.tell.${setting}`), checked: row.setting === setting, run: () => void setTell(row.space, { setting }) }));
  tells.push({ kind: "sep", key: "sm" }, { kind: "item", key: "mute", label: t("gchat.tell.mute"), checked: row.muted, run: () => void setTell(row.space, { muted: !row.muted }) });
  const out: ContextEntry[] = [];
  if (more.float !== false) out.push({ kind: "item", key: "float", label: t("gchat.float.open"), icon: "panel-float", run: () => floatChat(row.space) });
  if (more.info) out.push({ kind: "item", key: "info", label: t("gchat.info.title"), icon: "info", run: more.info });
  out.push({ kind: "item", key: "read", label: t("gchat.markRead"), icon: "check", enabled: row.unread > 0, run: () => void tried(() => api.gchatRead(row.space)) });
  out.push({ kind: "sep", key: "s1" });
  out.push({ kind: "item", key: "tell", label: t("gchat.tell.title"), icon: row.muted ? "bell-off" : "bell", sub: tells, run: () => undefined });
  out.push({ kind: "item", key: "section", label: t("gchat.section.title"), icon: "list", sub: sections, run: () => undefined });
  out.push({ kind: "sep", key: "s2" });
  out.push({ kind: "item", key: "link", label: t("gchat.copyLink"), icon: "link", run: () => void tried(async () => api.copyText(await api.gchatPage(row.space))).then((went) => went && say(t("gchat.msg.linkCopied"))) });
  out.push({ kind: "item", key: "google", label: t("gchat.msg.open"), icon: "external", run: () => void openInGoogle(row.space) });
  if (row.kind === "space") out.push({ kind: "sep", key: "s3" }, { kind: "item", key: "leave", label: t("gchat.leave.menu"), icon: "arrow-right", danger: true, run: () => askLeave(row) });
  return out;
}

/** A project's name by its path, as the list says it. */
export function projectName(path: string): string {
  return snapshot.value?.projects.find((project) => project.path === path)?.name ?? path.split(/[\\/]/).pop() ?? path;
}
