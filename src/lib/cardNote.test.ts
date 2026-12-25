import { describe, expect, it } from "vitest";

import { noteSaves } from "./cardNote";

describe("a card's note saved while an agent writes on it", () => {
  it("keeps what the agent added, once", () => {
    const saves = noteSaves("A");
    expect(saves.next("A", "A")).toBe("A");
    expect(saves.next("A B", "A\n\nagent")).toBe("A B\n\nagent");
  });

  it("saved again after its task was turned down, takes no word twice and drops none", () => {
    const saves = noteSaves("A");
    expect(saves.next("A B", "A\n\none")).toBe("A B\n\none");
    saves.saved();
    // The board's event is not here yet, then it is, then the agent wrote once more.
    expect(saves.next("A B", "A\n\none")).toBe("A B\n\none");
    expect(saves.next("A B", "A B\n\none")).toBe("A B\n\none");
    expect(saves.next("A C", "A B\n\none\n\ntwo")).toBe("A C\n\none\n\ntwo");

    const empty = noteSaves("");
    expect(empty.next("foo", "")).toBe("foo");
    empty.saved();
    expect(empty.next("foo", "foo")).toBe("foo");
  });
});
