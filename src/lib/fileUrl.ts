/** The path a `file:` address names on this computer, still encoded and with what follows it
 * (`#L12`): `file:///work/a.ts#L12` is `/work/a.ts#L12`, `file:///C:/work/a.ts` is `C:/work/a.ts`.
 * Null for any other address, and for one that names another computer's file. */
export function fileUrlPath(address: string): string | null {
  const path = /^file:\/\/(?:localhost)?(\/(?!\/).*)$/is.exec(address)?.[1];
  if (path === undefined) return null;
  return /^\/[a-z]:/i.test(path) ? path.slice(1) : path;
}
