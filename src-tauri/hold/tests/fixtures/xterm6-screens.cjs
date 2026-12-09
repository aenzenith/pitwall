// What xterm.js 6 (the window's terminal) makes of short streams the holder's model must follow it
// on: per case its screen's lines, its cursor and what it answered. Run by hand when a case is
// added; the model's test reads the JSON it writes beside it.
//
// usage: PLAYWRIGHT=<playwright-core folder> XTERM=<@xterm/xterm folder> node xterm6-screens.cjs
// Playwright's own headless Chromium is used, never an installed browser.
const pw = require(process.env.PLAYWRIGHT || "playwright-core");
const fs = require("fs");
const path = require("path");

const XTERM = path.join(process.env.XTERM || path.join(__dirname, "../../../../node_modules/@xterm/xterm"), "lib/xterm.js");

const cases = {
  // Tab stops and the scrolling region are each buffer's own.
  "alt tabs": "\x1b[3g\x1b[5G\x1bH\x1b[?1049h\r\tA",
  "alt tabs 47": "\x1b[3g\x1b[5G\x1bH\x1b[?47h\r\tA",
  "normal tabs back": "\x1b[3g\x1b[5G\x1bH\x1b[?1049h\x1b[?1049l\r\tB",
  "alt region cpr": "\x1b[2;4r\x1b[?1049h\x1b[?6h\x1b[6n",
  "alt region scroll": "\x1b[2;4r\x1b[?1049h\x1b[6;1H1\r\n2\r\n3",
  "normal region back": "\x1b[2;4r\x1b[?1049h\x1b[?1049l\x1b[4;1H1\n2\n3",
  // The character set a restored cursor puts back, and what a shift does after it.
  "saved charset": "\x1b(0\x1b7\x1b(B\x1b8q",
  "shift after restore": "\x1b(0\x1b7\x1b(B\x1b8\x0e\x0fq",
  "restore in g1": "\x1b)0\x1b7\x1b)B\x0e\x1b8q\x0fq",
  "ls2": "\x1b*0\x1bnq\x0fq",
  "1049 charset": "\x1b(0\x1b[?1049h\x1b(B\x1b[?1049lq",
  "47 charset": "\x1b(0\x1b7\x1b(B\x1b8\x1b[?47hq",
  // DECSCA, as DECRQSS reads it.
  "decsca": "\x1b[1\"q\x1bP$q\"q\x1b\\\x1b[0m\x1bP$q\"q\x1b\\",
  "decsca colour 0": "\x1b[1\"q\x1b[38;5;0m\x1bP$q\"q\x1b\\",
  "decsca colon colour": "\x1b[1\"q\x1b[38:2::1:2:3;2;0m\x1bP$q\"q\x1b\\",
  "decsca saved": "\x1b[1\"q\x1b7\x1b[0\"q\x1b8\x1bP$q\"q\x1b\\",
  // The cursor one past the last column.
  "cpr pending wrap": "01234567890123456789\x1b[6n",
};

(async () => {
  const browser = await pw.chromium.launch();
  const page = await browser.newPage();
  await page.setContent("<div id=t></div>");
  await page.addScriptTag({ path: XTERM });
  const out = {};
  for (const [name, input] of Object.entries(cases)) {
    out[name] = await page.evaluate(async ({ input }) => {
      const term = new Terminal({ cols: 20, rows: 6, allowProposedApi: true });
      const replies = [];
      term.onData((d) => replies.push(d));
      await new Promise((done) => term.write(input, done));
      const buf = term.buffer.active;
      const lines = [];
      for (let y = 0; y < term.rows; y++) lines.push(buf.getLine(buf.viewportY + y)?.translateToString(true) ?? "");
      const result = { input, lines, x: buf.cursorX, y: buf.cursorY, replies: replies.join("") };
      term.dispose();
      return result;
    }, { input });
  }
  fs.writeFileSync(path.join(__dirname, "xterm6-screens.json"), JSON.stringify(out, null, 1) + "\n");
  await browser.close();
  console.log("ok", Object.keys(out).length);
})();
