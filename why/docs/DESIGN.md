# Design

How the app looks and answers the hand. What each place does is in [PLACES.md](PLACES.md); what runs under it is in
[OS.md](OS.md). A rule that a machine can check is checked: `build/styles/design.test.ts` and `app/ui/*.test.ts` read
it off the sheets, and the screen tests in `test/app/` try it on the page.

## The idea

A dark desk with one file lying on it. The file has six tabs, one for each place, and its colour is the place's. What
one chooses among stands straight on the desk, at the file's left. What one reads and writes lies on papers in the
file. Nothing else is on the screen.

It should be familiar at once and like nothing else: the parts are ones everybody has used (a file, a tab, a list, a
slip of paper), and the exactness with which they are set is ours. Three things follow.

- **Everyday use comes first.** A look that makes the hundredth visit slower is wrong, however good the picture is.
- **Every place is the same file.** A place has its own colour and one thing of its own (Home's band and squared
  paper, Git's change and its stamp, a server's large name). It has no layout, control or motion of its own.
- **What does nothing goes.** No line between parts that space already parts, no label that says what one can see, no
  box around a box.

The references are printed matter: Crouwel's covers for the Stedelijk Museum, *Neue Grafik*, Vignelli's Unigrid. Each
sets one large thing against much plain text on a grid that is never shown.

## Measures

**The cell is 24 px**, the height of a line. Every edge, gap and baseline stands on cells. There are four spaces: 4
inside a mark, 12 between things, 24 round words, 48 between parts.

**The file** in a window of 1440 × 810 is 1008 × 660 at (288, 96), with corners of 10 and a shadow of 12 px right and
down. Its tabs are 96 × 32 at y 64, 4 apart. In a larger window the rest is shared out round the index and the file.

**Papers** have corners of 4 and a shadow of 8 px, 24 px from edge to words and 24 between two of them. A paper with *n*
lines is 24*n* + 36 tall. A file's first line and the paper beside it stand at one height.

**The index** is set flush right: its words end at x 264, one cell before the file, at every depth. A name over it has
its foot at y 96, the file's top. Names stand at the left on papers and in a talk, where reading begins at the left.

**What is beside the main column** is thirteen cells wide and gives way first. Notes and talk wrap at about 600 px.

Check alignment by drawing the edges through the whole window: two things that nearly share an edge are wrong.

## Type

Three sizes, each in one job: **17 px** for words, **33 px** for a heading (its capitals are one cell tall), **66 px**
for the one large thing (two cells). What says less is set quieter, never smaller. A name too long for 66 takes 33.

Words are the system's sans, 400 and 700. Headings are Inter Display at 900, set close: −.04em at 33, −.05em at 66,
−.012em where the word is all capitals, and words .07em apart. Code, paths and what a shell prints are monospace.

Figures that are compared or that change are tabular. A number stays with its unit, and a plural agrees. Parts of a
fact make a sentence or stand apart by space; they are not joined with "·". An arrow is not put after a link.

A name that identifies something wraps. Secondary text is cut at its end, a file's name in its middle, a number never.

## Colour

Every colour is in `app/styles/tokens.css`, and nowhere else.

| Colour | What it says |
|---|---|
| the desk, and the six stocks | where one is |
| paper | what is read, and every ordinary key |
| navy | what is one's own, and where one writes |
| black stamp | the one thing in hand, on paper and on a stock |
| cream stamp | the same, on the desk |
| green | moves the work on: one key in a view |
| red | new (a dot), failed, or cannot be put back |
| yellow on a word | what was searched for |

Home's yellow is Home's colour and no signal. A deed that can be undone is in ordinary ink, even "Delete". Meaning is
never said by colour alone: a dot has a word for a screen reader, an addition has its `+`.

Every large surface has a grain: its own colour, two or three steps of lightness apart. The desk has a dot on each
cell. Home's file is squared on the same cells. There is one light, from the upper left, and every shadow is hard.
Nothing is see-through, blurred or faded.

The pin on Home's slip of recent activity is the only picture. It is Twemoji's pushpin (CC BY 4.0), in black and
tilted.

## Pieces

**A line of the index** is one cell tall. The one shown is bold and bright. New things have a red dot at the line's
end. The last line, after an empty one, makes another: "New issue…". Strokes at the index's foot are what is open.

**A key** is paper with a line round it and a shadow of 2 px. A view has one green key. A key names its deed: "Merge",
not "OK". The other is always "Cancel".

**Words that lead somewhere** are underlined; a thing's own name at the head of its paper leads to it without the line.

**A slip** is what can be done with a thing. One pattern serves everywhere: "…" after the name, a right press, a
finger held, Shift+F10. It is nine cells wide, its first line level with the thing's. "Delete" is last, after an empty
line.

**A stamp** on finished work says how it ended: "Merged", "Closed", "Rejected".

**A line to write on** is a rule on paper, and only the navy on navy. What to write is said in the line until the first
letter. The caret is the page's own and blinks.

## Operations

These are the same in every place.

1. **Make.** Press the index's last line. The name is written where it will stand, at the size it will
   have. Enter makes it; Escape makes nothing and goes back to where one was.
2. **Rename.** The name is written in place. One already taken is said on the line that has it, in red, and what was
   typed stays.
3. **Delete.** It goes at once. "Deleted **Undo**" stands where it was, and Ctrl+Z does the same. What cannot come back
   is asked first, in the same slip: what will be lost, the deed in red, and "Cancel", which has the keyboard. For a
   repo on the Remote its name is written out, and a passkey confirms it.
4. **Write and send.** A letter typed on nothing goes where the place is written in. In what may have several lines
   Enter is a new line and Ctrl+Enter sends; in one line Enter does it. What is unsent is kept as a draft, across
   places and reloads.
5. **Fail.** One form: "Not sent. **Try again**" in red beside the thing, and why in quiet words. Everything typed
   stays, and what was pressed has the keyboard again. Trying again never does the thing twice.
6. **Wait.** What is pressed answers at once. Words such as "Sending…" come only after 300 ms.
7. **Go back.** Opening a thing is a step. Back goes to the thing before, and the address leads to it
   (`#/git/garden/12`, `#/forge/garden/notes/a.md`).
8. **Find.** Ctrl+K, / or the lens clears the desk. The line to write on and what is found lie on it with no file, and
   the places are six dots at the lower right. Escape puts everything back as it was.

A line that cannot be pressed says why. A question about a deed takes its answer as soon as it is given; only the second
half of a double press, at the same spot, is not an answer.

## The hand

- **Pressed** is shown as the press begins and acts as it ends: a key sinks 2 px onto its shadow, a mark 1 px. Let go
  elsewhere, nothing happens. Pressing a tab, a line or a key never moves anything around it.
- **Pointed at** is a mouse's alone, and lighter than pressed. Nothing waits behind it: no tooltip, no deed that
  appears only then.
- **The keyboard** reaches everything and is always to be seen. A line of the index has a rule of 2 px under its word.
  Arrows move inside a list and Tab leaves it. What is closed is not in the way of Tab.
- **Escape** puts away one thing at a time, and the keyboard goes back to where it was.
- **A finger** has lines of two cells, and holds a thing for its slip. No field is under 16 px.
- **What one is writing** is never redrawn, moved or covered by what arrives meanwhile.

## Motion and sound

What the hand does is answered in the next frame, and a place is drawn whole. There is no transition between places, no
fade and no scale. What one drags follows the hand, and the caret slides to its next place in 90 ms. With less motion
asked for, the caret jumps and does not blink.

A press and a typed letter have a key's recorded sound, as they happen. A sound marks a moment, never a state. It is
silent out of sight and never delays what it accompanies.

## Smaller windows

The desk gives way first, then the index, then what is beside the main column. Under 760 px the file fills the window,
its tabs are marks, and the index folds into the file's first line: pressed, it opens over the paper. Nothing is left
out of a narrow window, and a page never scrolls sideways.

## How it is checked

Look at pixels, not at a small picture of the whole: zoom to each edge, at 320, 390, 768, 1180, 1440 and 1920 px, in
English and Japanese, with nothing in it, with one thing, and with the longest real names. Then put it next to the
last version and say what got worse.
