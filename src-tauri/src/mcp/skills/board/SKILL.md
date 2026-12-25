---
name: board
description: Work a card of this project's Pitwall board from start to review. Use when the user asks you to work on the board, on the next card, or on a card they name by its title.
---

# Working a card of the board

Pitwall keeps this project's board. Its radio tools reach this project's cards alone.

1. Call `board_list` to see the cards by column. Take the card the user named, else the top card of "Up next" that waits for nothing. Call `board_list` again with that card's id to read its whole note before you start.
2. Call `board_take` with the card's id as you start, so that the card goes to your column and the user sees who works on it. If `board_take` isn't among your tools, the user keeps it off in Pitwall (Settings › Claude): tell them so, and work on the card without taking it.
   When the card is bound to a ClickUp task and `clickup_read` is among your tools, read the task too. Write to it (`clickup_comment`, `clickup_subtask`, `clickup_check`) only when the user asks for it: everyone who sees the task sees that.
3. Call `team_status` before large or shared changes, and keep clear of the files another session is working on.
4. Do the card's work.
5. When it is done, or when you are stuck, call `board_note` with what you did, what is left and what the user should check. The card goes to "To review", where the user looks at it. Without a taken card, write the same with `board_edit` on that card instead.

Never move a card that is in review to "Done" yourself: close it only when the user explicitly asks you to. Work you find on the way that isn't this card's goes on the board as a new card (`board_add`), not into this one.
