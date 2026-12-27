# Terminal: what programs write, kept and drawn

A program at a terminal writes letters, control letters and escape sequences
(VT100 and xterm's additions). Here they are read once and kept, in one of two
shapes, for whoever draws them.

| File | What it is |
| --- | --- |
| [`parser.ts`](parser.ts) | Letters, control letters and escape sequences told apart, however the output was cut into pieces |
| [`style.ts`](style.ts) | Colours and weight: what a sequence sets, the sequence that sets it again, and its CSS |
| [`screen.ts`](screen.ts) | `Screen`, a grid with a cursor, an alternate screen and scrolling regions, for whole-screen programs |
| [`line.ts`](line.ts) | `LineState`, one line at a time, for a view that lays its own lines out |
| [`view.ts`](view.ts) | `ScreenView`, a `Screen` as elements of a page: only rows that changed are drawn again |
| [`raw-tty.ts`](raw-tty.ts) | An input field and a `ScreenView` joined to a guest's terminal, byte for byte |

Only the last two touch a page. None opens a connection, starts a guest, or
acts on what a program asks of its host: titles, the clipboard and every other
operating-system command are read past.

## What the work follows

- Reading is one pass. A run of letters is handed on as one piece, and whole
  lines with nothing else in them as one piece together, whether they end as a
  file's do or as a terminal's (a carriage return first).
- A `Screen` remembers which rows changed, so a drawing costs those rows. A
  scroll changes every row it moves.
- `guestScreen` bounds everything a guest could make grow: the grid, a
  half-sent sequence, the marks joined to one letter, and the styles kept. It
  keeps nothing that scrolls away.
- A line grows to `LineState.LONGEST` letters and goes on in the next, as on a
  terminal that wide, so a program that never ends its line costs no more to
  follow than one that does.

```sh
node --test "ricebox/everyday/terminal/*.test.ts"
```

[`test/`](test/README.md) runs a real shell in the machine at this terminal,
from the installed package.
