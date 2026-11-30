// The Files window's syntax colours, as two TextMate themes (the form VS Code and Shiki read),
// one per theme of the app, in the muted tones of the night road: a colour tells a kind of word
// apart, never a state. Each colour is at least 4.5:1 on its ground (the code's screen).

type Rule = { scope: string[]; settings: { foreground?: string; fontStyle?: string } };
export type CodeTheme = { name: string; type: "dark" | "light"; colors: Record<string, string>; tokenColors: Rule[] };

type Palette = { text: string; variable?: string; comment: string; keyword: string; string: string; number: string; fn: string; type: string; property: string; punctuation: string; tag: string; attribute: string; namespace: string; invalid: string; inserted: string; deleted: string };

function theme(name: string, type: "dark" | "light", ground: string, p: Palette): CodeTheme {
  const rule = (scope: string[], foreground: string, fontStyle?: string): Rule => ({ scope, settings: fontStyle ? { foreground, fontStyle } : { foreground } });
  return {
    name,
    type,
    colors: { "editor.background": ground, "editor.foreground": p.text },
    tokenColors: [
      rule(["comment", "punctuation.definition.comment", "string.comment"], p.comment, "italic"),
      rule(["keyword", "storage", "storage.type", "storage.modifier", "keyword.control", "keyword.other.use", "keyword.other.namespace", "variable.language.this", "variable.language.self"], p.keyword),
      rule(["keyword.operator", "punctuation", "meta.brace", "punctuation.separator", "punctuation.terminator"], p.punctuation),
      rule(["string", "string.quoted", "string.template", "punctuation.definition.string", "markup.inline.raw"], p.string),
      rule(["constant.numeric", "constant.language", "constant.character", "constant.other", "support.constant", "string.regexp", "keyword.other.unit"], p.number),
      rule(["entity.name.function", "support.function", "meta.function-call entity.name.function", "variable.function", "keyword.other.special-method"], p.fn),
      rule(["entity.name.type", "entity.name.class", "support.class", "support.type", "entity.other.inherited-class", "storage.type.class", "entity.name.function.decorator", "meta.decorator"], p.type),
      rule(["variable", "variable.other", "meta.definition.variable"], p.variable ?? p.text),
      rule(["variable.other.property", "variable.other.object.property", "support.type.property-name", "meta.object-literal.key", "entity.name.tag.yaml", "support.variable.property", "variable.other.constant.property"], p.property),
      rule(["entity.name.tag", "punctuation.definition.tag", "support.class.component"], p.tag),
      rule(["entity.other.attribute-name", "entity.other.attribute-name.class.css", "entity.other.attribute-name.id.css"], p.attribute),
      rule(["entity.name.namespace", "support.other.namespace", "entity.name.type.namespace", "storage.modifier.import", "storage.modifier.package"], p.namespace),
      rule(["variable.other.env", "variable.other.dotenv", "variable.other.key"], p.property),
      rule(["markup.heading", "entity.name.section"], p.fn, "bold"),
      rule(["markup.bold"], p.text, "bold"),
      rule(["markup.italic"], p.text, "italic"),
      rule(["markup.underline.link", "string.other.link"], p.fn),
      rule(["markup.inserted", "meta.diff.header.to-file"], p.inserted),
      rule(["markup.deleted", "meta.diff.header.from-file"], p.deleted),
      rule(["invalid", "invalid.illegal"], p.invalid),
    ],
  };
}

export const darkCode = theme("pitwall-dark", "dark", "#080a0e", {
  text: "#b3b9c1",
  variable: "#d8dde4",
  comment: "#767c86",
  keyword: "#b4a7cf",
  string: "#a9c19f",
  number: "#d2bd93",
  fn: "#b9c7d8",
  type: "#d6ccb4",
  property: "#c3cad3",
  punctuation: "#7d8590",
  tag: "#9fb6c9",
  attribute: "#a9b8cc",
  namespace: "#c3cad3",
  invalid: "#f28b8b",
  inserted: "#9ad7b0",
  deleted: "#f28b8b",
});

export const lightCode = theme("pitwall-light", "light", "#fbfbfc", {
  text: "#3a4048",
  variable: "#1b1e24",
  comment: "#6b717b",
  keyword: "#6a4f9c",
  string: "#4f7a45",
  number: "#8a6a28",
  fn: "#2f5f8f",
  type: "#7a5a2a",
  property: "#3d434c",
  punctuation: "#666c76",
  tag: "#3b6688",
  attribute: "#4c6488",
  namespace: "#3d434c",
  invalid: "#b42a2a",
  inserted: "#15803d",
  deleted: "#b42a2a",
});
