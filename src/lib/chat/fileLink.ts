import { fileUrlPath } from "../fileUrl";

/** The file a link of an answer names, at its line (`main.rs:10`, `src/app.ts#L12`, an Antigravity
 * answer's `file:///work/src/app.ts#L3-L7`); null for another scheme's address, which opens
 * nothing. Where the path leads is the core's to judge (`core/reference.rs`). */
export function fileLink(href: string): { file: string; line: number } | null {
  let file = fileUrlPath(href) ?? href;
  // `package.json:12`, `main.rs:10` and `C:/…` are files.
  if (/^[a-z][a-z0-9+.-]+:\/\//i.test(file) || /^(javascript|vbscript|data|blob|about|file|tel|sms|urn|news|magnet):/i.test(file) || file.startsWith("#")) return null;
  let line = 1;
  const anchor = /#L(\d+)/.exec(file);
  if (anchor) line = Number(anchor[1]);
  file = file.replace(/[#?].*$/, "");
  const suffix = /:(\d+)(?::\d+)?$/.exec(file);
  if (suffix) {
    line = Number(suffix[1]);
    file = file.slice(0, suffix.index);
  }
  try {
    file = decodeURIComponent(file);
  } catch {
    // As written.
  }
  return file ? { file, line } : null;
}
