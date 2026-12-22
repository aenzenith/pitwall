// A global shortcut's keys recorded in Settings: the next keys pressed, shown live as they are held,
// Escape giving it up. One recording at a time in the page (lib/shortcutRecording), and none of
// Pitwall's own shortcuts fires meanwhile.
import { onBeforeUnmount, onMounted, ref, type Ref } from "vue";

import { shortcutLabel } from "./format";
import { t } from "./i18n";
import { shortcutModifiers } from "./platform";
import { recordingEnded, recordingStarts } from "./shortcutRecording";
import { api } from "./store";

function modifiers(event: KeyboardEvent): string[] {
  const mods: string[] = [];
  if (event.ctrlKey) mods.push("Ctrl");
  if (event.altKey) mods.push("Alt");
  if (event.shiftKey) mods.push("Shift");
  if (event.metaKey) mods.push("Super");
  return mods;
}

/** `root`: an element of the section, inside the dialog Escape would close. `take` gives the core
 * the keys; the core registers every shortcut again, whether it took them or not. */
export function useKeyRecorder(root: Ref<HTMLElement | null>, take: (keys: string) => Promise<unknown>) {
  const recording = ref(false);
  /** What the keyboard is sending right now. */
  const held = ref("");
  const error = ref("");
  /** When Escape last ended a recording: the dialog's own answer to that same key is not wanted. */
  let escapedAt = -Infinity;

  function stop(): void {
    recordingEnded(stop);
    recording.value = false;
    held.value = "";
    window.removeEventListener("keydown", onKey, true);
    window.removeEventListener("keyup", onKeyUp, true);
  }

  function cancel(): void {
    stop();
    void api.resumeShortcut();
  }

  function start(): void {
    recordingStarts(stop);
    error.value = "";
    held.value = "";
    recording.value = true;
    void api.suspendShortcut();
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("keyup", onKeyUp, true);
  }

  function onKeyUp(event: KeyboardEvent): void {
    held.value = shortcutLabel(modifiers(event).join("+"));
  }

  async function onKey(event: KeyboardEvent): Promise<void> {
    event.preventDefault();
    event.stopPropagation();
    const mods = modifiers(event);
    if (event.key === "Escape" && !mods.length) {
      escapedAt = performance.now();
      return cancel();
    }
    // Only modifiers so far: show them and wait for the key.
    if (/^(Shift|Control|Alt|Meta|OS)(Left|Right)?$/.test(event.code)) {
      held.value = shortcutLabel(mods.join("+"));
      return;
    }
    const combo = [...mods, event.code].join("+");
    held.value = shortcutLabel(combo);
    if (!mods.some((mod) => mod !== "Shift")) {
      error.value = t("settings.shortcutNeedsModifier", shortcutModifiers());
      return;
    }
    stop();
    try {
      await take(combo);
      error.value = "";
    } catch (reason) {
      error.value = String(reason);
    }
  }

  /** Escape while recording cancels the recording, not the dialog the section stands in. */
  function onDialogCancel(event: Event): void {
    if (recording.value || performance.now() - escapedAt < 200) event.preventDefault();
  }

  let dialog: HTMLDialogElement | null = null;
  onMounted(() => {
    dialog = root.value?.closest("dialog") ?? null;
    dialog?.addEventListener("cancel", onDialogCancel, true);
  });
  onBeforeUnmount(() => {
    dialog?.removeEventListener("cancel", onDialogCancel, true);
    if (recording.value) cancel();
  });

  return { recording, held, error, toggle: () => (recording.value ? cancel() : start()) };
}
