import { computed, ref, watch, type Ref } from "vue";

/**
 * ↑ and ↓ in Delta's field (the user's pick, 14 Dec): this conversation's questions again, the
 * latest first, as a shell's history, from an empty field; ↓ past the latest empties it again. The
 * questions are the conversation's own (its chat's, lib/chat/store), and nothing of it is written
 * anywhere: the page's memory alone, gone with the conversation.
 */
export function useRecall(asked: () => string[], typed: Ref<string>) {
  /** The question shown, counted from the latest (0); null while none is. */
  const at = ref<number | null>(null);
  /** What was in the field before the first ↑. */
  let draft = "";

  // Another conversation, or one that moved on: the place counted in it is no longer one.
  watch(
    () => asked().length,
    () => (at.value = null),
  );

  /** ↑ or ↓ with no other key: a question put in the field; whether the key was taken. */
  function key(event: KeyboardEvent): boolean {
    if ((event.key !== "ArrowUp" && event.key !== "ArrowDown") || event.shiftKey || event.metaKey || event.ctrlKey || event.altKey) return false;
    const list = asked();
    if (!list.length) return false;
    if (event.key === "ArrowUp") {
      if (at.value === null) {
        // Words being written are never put aside for an earlier question: ↑ starts from an
        // empty field, as a chat's does.
        if (typed.value.trim()) return false;
        draft = typed.value;
        at.value = 0;
      } else if (at.value < list.length - 1) at.value += 1;
      else return true;
    } else {
      if (at.value === null) return false;
      if (at.value === 0) {
        at.value = null;
        typed.value = draft;
        return true;
      }
      at.value -= 1;
    }
    typed.value = list[list.length - 1 - at.value];
    return true;
  }

  /** Typed by hand, sent, or let go: no question is shown any longer. */
  function leave(): void {
    at.value = null;
  }

  /** "↑ earlier · 2 / 6" while a question is shown. */
  const place = computed(() => (at.value === null ? null : { at: at.value + 1, count: asked().length }));

  return { key, leave, place };
}
