---
name: canvas
description: Show the user a design canvas or a comparison you wrote as an HTML page, ask for their decisions beside it, and take the answer back as a message. Use when a page you made needs the user's eye or choice, instead of opening it in a browser.
---

# Asking with a canvas

1. Write the page as one HTML file that stands on its own: styles and scripts inside it, pictures inside it or in the folder beside it. It opens in a closed frame: nothing of it can fetch data, open another page or keep anything, and libraries load only from unpkg.com and cdn.jsdelivr.net, fonts also from Google Fonts. Give the element that shows each choice an `id` (`<section id="L1">`).
2. Call `canvas_show` with the file's `path`, a short `title` and the `questions`:
   - `single` for one choice, `multi` for several, `yesno`, `number` (with `unit`, `min`, `max`) or `text`;
   - each question's `title` names what is decided in two to four words, and `question` asks it in a sentence below;
   - the user sees no `id`: each option's `label` says the choice in plain words, beginning with the code the page shows for it, if any (`L1 · Under the table`);
   - each option's `anchor` is the `id` of its element on the page, so that the page and the choices follow each other;
   - `recommended` is what you would pick; say on the page why.
   Ask only what you can't settle yourself, in the user's language, and keep each question to one decision.
3. End your turn. Don't wait and don't ask the same thing again in the chat: the page opens by itself beside what the user is doing, they decide when they like, and their decisions come as your next message, one line for each question by its `id`. A question they left open is named as undecided: go with what you recommended and say so, or ask again when it matters.
4. If the call said that this session runs outside Pitwall's tabs, the answer can't come by itself: read it with `canvas_answers` once the user says they answered.
5. After changing the page, call `canvas_show` again with the same `path`: the open page is read again and the user's picks stay.

If a tool you need isn't among your tools, the user keeps it off in Pitwall (Settings › Claude): open the page in the browser and ask in the chat.
