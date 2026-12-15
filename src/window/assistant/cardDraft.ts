// What the user did on Delta's card before answering it: the acts ticked, the words corrected. Kept
// here rather than in the card (./ProposeCard), which goes while the talk is folded, files are
// dragged over it or the past conversations show in its place: the page's memory alone, until the
// card is answered or another takes its place.

import { ref, watch } from "vue";

import { assistantView } from "../../lib/assistant";
import type { AssistantGroup, Proposal } from "../../lib/types";

export type CardDraft = {
  card: number;
  ticked: boolean[];
  /** The rows whose words are open under them, and what the user wrote in each, by row and field. */
  editing: boolean[];
  words: Record<string, string>[];
  /** The kind of act set to "always yourself" from this card, told in its place. */
  always: AssistantGroup | null;
};

const kept = ref<CardDraft | null>(null);

watch(
  () => assistantView.value.proposal?.id,
  (id) => {
    if (kept.value && kept.value.card !== id) kept.value = null;
  },
);

/** The card's draft: the one kept, else every act ticked and Delta's own words. */
export function draftOf(proposal: Proposal): CardDraft {
  if (kept.value?.card !== proposal.id) {
    kept.value = {
      card: proposal.id,
      ticked: proposal.items.map(() => true),
      editing: proposal.items.map(() => false),
      words: proposal.items.map((item) => Object.fromEntries(item.edits.map((field) => [field.key, field.value]))),
      always: null,
    };
  }
  return kept.value!;
}
