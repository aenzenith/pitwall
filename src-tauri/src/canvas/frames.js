// Runs in every frame of the window the canvases stand in before anything of the frame's own
// (canvas.rs), a frame a canvas makes itself too, where what inject.js takes out of the canvas is back.
(() => {
  // WebRTC goes past `connect-src`.
  for (const name of ["RTCPeerConnection", "webkitRTCPeerConnection"]) {
    try {
      delete window[name];
      if (window[name] !== undefined) Object.defineProperty(window, name, { value: undefined, configurable: false, writable: false });
    } catch {}
  }
  // The window's own page has an origin.
  if (self.origin !== "null") return;
  // Nor is a mail's body, a frame of Pitwall's page too, a canvas; a frame inside one is.
  if (parent === top && location.protocol !== "pitwall-canvas:" && location.hostname !== "pitwall-canvas.localhost") return;

  // The browser's menu offers a reload, which would let go of what is picked and not sent. A
  // selection and a text field keep theirs, to copy and paste.
  addEventListener(
    "contextmenu",
    (event) => {
      const field = event.target instanceof Element && event.target.closest("input,textarea,[contenteditable]");
      if (!field && !String(getSelection())) event.preventDefault();
    },
    true,
  );

  // A `preconnect` or `dns-prefetch` link goes past every policy the moment it is in the document (a
  // name looked up, a connection opened, nothing sent on it), so its `rel` is spoilt before it gets
  // there; the canvas's own file is served without them (`without_hints`). A page set on it can still
  // find a way to write one: this makes it rare, not impossible.
  const spoil = (text) => String(text).replace(/preconnect/gi, "xreconnect").replace(/dns-prefetch/gi, "xns-prefetch");
  const clean = (html) => (html === null || html === undefined ? html : String(html).replace(/<link\b[^>]*>/gi, spoil));
  const setter = (proto, name, fix) => {
    const held = proto && Object.getOwnPropertyDescriptor(proto, name);
    if (!held?.set) return;
    Object.defineProperty(proto, name, {
      ...held,
      set(value) {
        held.set.call(this, fix(value));
      },
    });
  };
  const method = (proto, name, fix) => {
    const held = proto?.[name];
    if (typeof held !== "function") return;
    proto[name] = function (...given) {
      return held.apply(this, fix(given, this));
    };
  };
  setter(HTMLLinkElement.prototype, "rel", spoil);
  const rels = new WeakSet();
  const listed = Object.getOwnPropertyDescriptor(HTMLLinkElement.prototype, "relList");
  if (listed?.get)
    Object.defineProperty(HTMLLinkElement.prototype, "relList", {
      ...listed,
      get() {
        const list = listed.get.call(this);
        rels.add(list);
        return list;
      },
    });
  for (const name of ["add", "replace", "toggle"]) method(DOMTokenList.prototype, name, (given, on) => (rels.has(on) ? given.map((each) => (typeof each === "string" ? spoil(each) : each)) : given));
  setter(HTMLIFrameElement.prototype, "srcdoc", clean);
  setter(Element.prototype, "innerHTML", clean);
  setter(Element.prototype, "outerHTML", clean);
  setter(ShadowRoot.prototype, "innerHTML", clean);
  method(Element.prototype, "insertAdjacentHTML", ([where, html, ...rest]) => [where, clean(html), ...rest]);
  method(Element.prototype, "setHTMLUnsafe", ([html, ...rest]) => [clean(html), ...rest]);
  method(Range.prototype, "createContextualFragment", ([html, ...rest]) => [clean(html), ...rest]);
  method(Document.prototype, "write", (given) => given.map(clean));
  method(Document.prototype, "writeln", (given) => given.map(clean));
  method(Element.prototype, "setAttribute", ([name, value, ...rest], on) => {
    const what = String(name).toLowerCase();
    if (what === "rel" && on instanceof HTMLLinkElement) return [name, spoil(value), ...rest];
    if (what === "srcdoc") return [name, clean(value), ...rest];
    return [name, value, ...rest];
  });
})();
