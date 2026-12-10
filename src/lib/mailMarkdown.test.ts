// @vitest-environment jsdom
// The reply editor writes the Markdown that goes out (its plain part as written, its HTML part made
// from it by the core): a word lost, a mark that isn't there, or words read as a list or a link
// would be sent, and a mail sent is not taken back.
import MarkdownIt from "markdown-it";
import { describe, expect, it } from "vitest";

import { editorHtml, pastedHtml, toMarkdown } from "./mailMarkdown";

function page(html: string): HTMLElement {
  const box = document.createElement("div");
  box.innerHTML = html;
  return box;
}

const reader = new MarkdownIt({ html: false, breaks: true });

/** What a reader of the HTML part sees of it, as words. */
function words(markdown: string): string {
  return page(reader.render(markdown)).textContent?.replace(/\s+/g, " ").trim() ?? "";
}

describe("the reply editor's Markdown", () => {
  it("draws a mail and writes it back as it was", () => {
    const mails = [
      "Hi Tomás,\n\nThe fix ships in **today's 18:00 patch**.\nWhat I tried:\n\n- *Publish* works for editors\n- Admins weren't touched\n\nDetails are in the [release notes](https://apex.example/notes).",
      "One ~~two~~ three, `code` and **bold *and italic* inside**.",
      "1. first\n2. second\n   - nested\n   - more\n3. third",
      "> quoted line\n> second line\n\nafter",
      "```\nlet x = 1;\n  indented\n```",
      "Mail [me](mailto:alex@example.com).",
    ];
    for (const mail of mails) expect(toMarkdown(page(editorHtml(mail)))).toBe(mail);
  });

  it("keeps words that look like Markdown as words", () => {
    const lines = ["* not a list", "1. not a list either", "# not a heading", "> not a quote", "- dash", "---", "a_b_c and snake_case and _leading", "2*3*4 is 24", "[x](https://example.com) stays text", "&amp; is not an ampersand", "back\\slash and `tick` and ~tilde~"];
    for (const line of lines) {
      const markdown = toMarkdown(page(`<div>${line.replace(/&/g, "&amp;").replace(/</g, "&lt;")}</div>`));
      const html = reader.render(markdown);
      expect(words(markdown)).toBe(line);
      expect(html).not.toMatch(/<(ul|ol|h\d|blockquote|hr|a|em|strong|code|s)\b/);
    }
  });

  it("reads WebKit's lines and lists", () => {
    expect(toMarkdown(page("first<div>second</div><div><br></div><div>third</div>"))).toBe("first\nsecond\n\nthird");
    expect(toMarkdown(page("<div>a<br>b<br></div><div><br></div><div><br></div><div>c</div>"))).toBe("a\nb\n\nc");
    expect(toMarkdown(page("<ul><li>a</li><ul><li>b</li></ul><li>c</li></ul>"))).toBe("- a\n  - b\n- c");
    expect(toMarkdown(page("<div>text</div><ul><li>a</li></ul><div><br></div><ul><li>b</li></ul>"))).toBe("text\n\n- a\n\n* b");
    expect(toMarkdown(page('<div><b>bold</b> <span style="font-weight: 700">heavy</span> <i>it</i> <strike>gone</strike></div>'))).toBe("**bold** **heavy** *it* ~~gone~~");
    expect(toMarkdown(page("<div><b>bold </b>next</div>"))).toBe("**bold** next");
    const runs = toMarkdown(page("<div><b>one</b><b>two</b> <strong>a</strong><b><i>b</i></b> <i>x</i><em>y</em></div>"));
    expect(runs).toBe("**onetwo** **a*b*** *xy*");
    expect(reader.renderInline(runs)).toBe("<strong>onetwo</strong> <strong>a<em>b</em></strong> <em>xy</em>");
  });

  it("drops from a paste what doesn't go out", () => {
    const docs = '<b style="font-weight:normal" id="docs-internal-guid-1"><p><span style="color:#ff0000;font-size:20px">red</span> <span style="font-weight:700">strong</span> <u>under</u></p><ul><li>one</li></ul></b>';
    const pasted = pastedHtml(docs);
    expect(pasted.inline).toBe(false);
    expect(toMarkdown(page(pasted.html))).toBe("red **strong** under\n\n- one");
    const link = pastedHtml('<a href="javascript:alert(1)">click</a> and <a href="https://example.com">here</a>');
    expect(link.inline).toBe(true);
    expect(link.html).not.toContain("javascript");
    expect(toMarkdown(page(link.html))).toBe("click and [here](https://example.com)");
  });
});
