// Runs in a canvas's frame before anything of the canvas's own (canvas.rs). It takes the ways to the
// app out of the page, stands in for the storage a frame with no origin lacks, marks the picked
// boards and draws the page's thin scroll bar. It speaks to the window's page alone, and says only
// that a board was clicked, a link or the page pressed, a key meant for the window pressed, or how far
// it scrolled.
(() => {
  const own = document.currentScript;
  for (const name of ["__TAURI_INTERNALS__", "__TAURI__", "__TAURI_EVENT_PLUGIN_INTERNALS__", "__TAURI_INVOKE_KEY__", "ipc", "webkit", "RTCPeerConnection", "webkitRTCPeerConnection"]) {
    try {
      delete window[name];
      if (window[name] !== undefined) Object.defineProperty(window, name, { value: undefined, configurable: false, writable: false });
    } catch {}
  }
  try {
    if (window.chrome && window.chrome.webview) Object.defineProperty(window.chrome, "webview", { value: undefined, configurable: false, writable: false });
  } catch {}

  const storage = () => {
    const kept = new Map();
    return {
      getItem: (key) => (kept.has(String(key)) ? kept.get(String(key)) : null),
      setItem: (key, value) => void kept.set(String(key), String(value)),
      removeItem: (key) => void kept.delete(String(key)),
      clear: () => kept.clear(),
      key: (at) => [...kept.keys()][at] ?? null,
      get length() {
        return kept.size;
      },
    };
  };
  for (const name of ["localStorage", "sessionStorage"]) {
    try {
      Object.defineProperty(window, name, { value: storage(), configurable: true });
    } catch {}
  }

  const up = parent;
  const say = (message) => up.postMessage({ canvas: 1, ...message }, "*");
  const mac = /Mac/.test(navigator.platform);
  const page = document.documentElement;

  /* ---------- the boards the questions name ---------- */

  let anchors = [];
  let hot = null;
  const boxes = new Map();
  const find = (id) => document.getElementById(id);
  const layer = () => {
    let held = document.getElementById("__pitwall");
    if (!held) {
      held = document.createElement("div");
      held.id = "__pitwall";
      held.style.cssText = "all:initial;position:absolute;left:0;top:0;width:0;height:0;z-index:2147483000;pointer-events:none";
      page.append(held);
    }
    return held;
  };
  // The glow stays inside the mark's own box: WebKit repaints an element's box alone as it goes, and
  // what a filter drew past it stayed on the page once a board was let go.
  const GLOW = 12;
  const corner = (x, y) => {
    const mark = document.createElement("i");
    mark.style.cssText = `position:absolute;${x}:${-GLOW}px;${y}:${-GLOW}px;padding:${GLOW}px;filter:drop-shadow(0 0 1px rgba(10,16,28,.8)) drop-shadow(0 0 3px rgba(150,190,255,.8))`;
    const lines = document.createElement("i");
    lines.style.cssText = `display:block;width:16px;height:16px;border:0 solid #fff;border-${x}-width:2px;border-${y}-width:2px`;
    mark.append(lines);
    return mark;
  };
  const frame = (key, board, opacity) => {
    let box = boxes.get(key);
    if (!box) {
      box = document.createElement("div");
      box.append(corner("left", "top"), corner("right", "top"), corner("left", "bottom"), corner("right", "bottom"));
      box.style.cssText = "position:absolute;transition:opacity .15s";
      layer().append(box);
      boxes.set(key, box);
    }
    const at = board.getBoundingClientRect();
    Object.assign(box.style, { left: `${at.left + scrollX - 9}px`, top: `${at.top + scrollY - 9}px`, width: `${at.width + 18}px`, height: `${at.height + 18}px`, opacity });
  };
  const draw = () => {
    const keep = new Set();
    for (const anchor of anchors) {
      const board = find(anchor.id);
      if (!board) continue;
      if (anchor.pick) board.style.cursor = "pointer";
      const key = `${anchor.q}/${anchor.o}`;
      if (anchor.on || key === hot) {
        keep.add(key);
        frame(key, board, anchor.on ? 1 : 0.4);
      }
    }
    for (const [key, box] of boxes) {
      if (keep.has(key)) continue;
      box.remove();
      boxes.delete(key);
    }
  };
  // The innermost board under the pointer: one drawn inside another is its own.
  const under = (target) => {
    let best = null;
    for (const anchor of anchors) {
      const board = anchor.pick && find(anchor.id);
      if (board && board.contains(target) && (!best || best.board.contains(board))) best = { ...anchor, board };
    }
    return best;
  };

  addEventListener("message", (event) => {
    const said = event.data;
    if (event.source !== up || !said) return;
    if (said.t === "anchors" && Array.isArray(said.list)) {
      anchors = said.list;
      draw();
    } else if (said.t === "go") find(said.id)?.scrollIntoView({ behavior: said.still ? "instant" : "smooth", block: "center" });
    else if (said.t === "scroll") scrollTo({ top: said.y, behavior: "instant" });
  });
  addEventListener("mousemove", (event) => {
    const board = under(event.target);
    const key = board ? `${board.q}/${board.o}` : null;
    if (key === hot) return;
    hot = key;
    draw();
  });
  addEventListener("click", (event) => {
    const target = event.target instanceof Element ? event.target : null;
    const link = target?.closest("a[href]");
    if (link) {
      const href = link.getAttribute("href") ?? "";
      event.preventDefault();
      if (href.startsWith("#")) {
        if (href.length > 1) find(decodeURIComponent(href.slice(1)))?.scrollIntoView({ behavior: "smooth" });
      } else say({ t: "link", url: String(link.href) });
      return;
    }
    // The canvas's own controls stay its own.
    if (!target || target.closest("button,input,select,textarea,label,summary")) return;
    const board = under(target);
    if (board && !String(getSelection())) say({ t: "pick", q: board.q, o: board.o });
  });
  // WebView2 answers a browser's keys from a frame too (main.ts takes them from the page round it):
  // a reload would let go of what is picked and not sent.
  const windows = /Win/.test(navigator.platform);
  const browserKey = (event) =>
    ["F5", "F7", "BrowserBack", "BrowserForward"].includes(event.key) ||
    (event.altKey && !event.ctrlKey && (event.key === "ArrowLeft" || event.key === "ArrowRight")) ||
    (event.ctrlKey && !event.altKey && ["KeyR", "KeyP", "KeyF", "KeyG", "KeyS", "KeyU", "KeyJ", "KeyH", "KeyO"].includes(event.code));
  addEventListener("keydown", (event) => {
    if (windows && browserKey(event)) event.preventDefault();
    const command = mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
    let key = null;
    if (event.key === "Escape") key = "escape";
    else if (command && event.key === "Enter") key = "send";
    else if (command && event.shiftKey && event.code === "KeyL") key = "toggle";
    else if (command && !event.altKey && event.code === "KeyW") key = "close";
    else if (command && !event.altKey && !event.shiftKey && event.code === "KeyR") key = "reload";
    if (!key) return;
    if (key !== "escape") event.preventDefault();
    if (!event.repeat) say({ t: "key", key });
  });
  // The user is at it: a window that opened by itself lets the page have the keyboard from here on.
  addEventListener("pointerdown", (event) => event.isTrusted && say({ t: "press" }), { capture: true, passive: true });
  addEventListener("scroll", () => say({ t: "scroll", y: scrollY }), { passive: true });

  /* ---------- its scroll bar: a dark canvas's own is painted white ---------- */

  const hidden = document.createElement("style");
  // WebKitGTK keeps the bar's room, white, under `scrollbar-width: none`.
  const width = /Linux/.test(navigator.platform) ? "auto" : "none";
  hidden.textContent = `html::-webkit-scrollbar{width:0!important;height:0!important;display:none!important}html{scrollbar-width:${width}!important}`;
  (document.head || page).append(hidden);

  // A picture that names its size and is then made wider or narrower alone keeps its shape: its
  // `height` held it at the old one and it was drawn stretched. Any height the canvas's own styles
  // give wins, in a layer of theirs too: this one is named before them all.
  const shape = document.createElement("style");
  shape.textContent = `@layer __pitwall{:where(img[width][height]:not([style*="object-fit"])){height:auto}}`;
  (document.head || page).append(shape);
  const bar = () => {
    const root = document.scrollingElement || page;
    const thumb = document.createElement("div");
    thumb.style.cssText = "position:fixed;right:3px;width:6px;border-radius:3px;background:rgba(135,142,155,.55);pointer-events:auto;cursor:default";
    layer().append(thumb);
    const put = () => {
      const room = innerHeight - 24;
      const all = root.scrollHeight;
      const size = Math.max(36, (room * innerHeight) / all);
      thumb.style.display = all > innerHeight + 1 ? "" : "none";
      thumb.style.height = `${size}px`;
      thumb.style.top = `${12 + (room - size) * (scrollY / Math.max(1, all - innerHeight))}px`;
    };
    thumb.addEventListener("pointerdown", (event) => {
      event.preventDefault();
      thumb.setPointerCapture(event.pointerId);
      const from = event.clientY;
      const at = scrollY;
      const step = (root.scrollHeight - innerHeight) / Math.max(1, innerHeight - 24 - thumb.offsetHeight);
      thumb.onpointermove = (move) => scrollTo({ top: at + (move.clientY - from) * step, behavior: "instant" });
      thumb.onpointerup = thumb.onpointercancel = () => (thumb.onpointermove = null);
    });
    addEventListener("scroll", put, { passive: true });
    addEventListener("resize", put);
    new ResizeObserver(put).observe(page);
    put();
  };
  addEventListener("DOMContentLoaded", () => {
    bar();
    say({ t: "ready" });
    new ResizeObserver(draw).observe(page);
  });
  addEventListener("load", draw);
  own?.remove();
})();
