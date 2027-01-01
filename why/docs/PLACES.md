# What each place does

The app has six places: Home, Forge, Git, Server, Inbox and Runtime. The Remote is a seventh page, reached from the name
on Home. How they look and answer the hand is in [DESIGN.md](DESIGN.md); what runs under them is in [OS.md](OS.md).

A place is one file. What one chooses among stands at its left, and what is chosen lies on its papers. Every place opens
where it was left, and has an address, so a link or Back leads to the thing itself. Signed out, everything on this
device works; what needs the Remote says so where it would stand, with the way in.

## Home

The day, and the way to everything of one's own.

- **Today** is a list. What is written on its last line is a task; Enter goes on to the next. A title is changed where
  it stands, and emptied it goes. Shift+Enter writes a note under it, Ctrl+Enter ticks it, Alt and an arrow moves it.
- "Buy:" or "Fix:" before a title says its kind. A task can wait until another day, out of sight. It can be linked to a
  line of a file, or become an issue of a repo.
- **The index** is one's name and the repos. Pressed, the name leads to the Remote, the sign-in and the language. A repo
  only on the Remote is brought here when it is opened.
- **Recent activity** holds what was lately in hand: files, issues, runs that ended, threads with something new. Each
  leads back.
- **From your agent** comes under it when an agent asks, offers or has finished.

A new repo takes its name on the index's last line and opens in Forge at its README.

## Forge

Files, and the repo's shell.

- **The index** is the repo's tree, with its name over it; pressed, the name leads to the other repos. A name with
  slashes makes the folders on its way. A file is carried to another folder by dragging, and files dropped from outside
  go beside the one in hand, never over one already there. With a Remote, `+` marks a new file and `±` a changed one,
  and "Put back" gives a file what the last commit has.
- **A file** saves as it is written. It is there again with its caret, its place and its Undo after other files and
  other places. "Beside" shows it twice: two views of one text. Keys: Ctrl+S saves now, Tab or Ctrl+] and Ctrl+[ move
  lines in and out, Alt with an arrow moves lines or letters, Ctrl+` goes to the Prompt and back.
- **Nothing written is lost.** A save refused is said over the text and tried again. A file changed elsewhere meanwhile
  is asked about, with the two compared. One that can no longer be read is not written over, and what was being written
  can be kept as a copy. Past the size Forge saves as one types, a file is saved whole when asked. A rename waits for
  the text to be saved first.
- **The Prompt** is the line at the paper's foot. Written at, the shell starts and its screen takes the paper; Escape
  gives the file back, and the shell goes on. It is a terminal: completion with Tab or →, ↑ for the lines run before,
  Ctrl+C, Ctrl+Z and Ctrl+D, programs that draw the whole screen. A second one can stand beside it.
- **`agent` and what to do**, at the Prompt, asks the Agent. What it does and says comes on a paper beside the file, each
  step a line. On an issue's work it may write; otherwise it reads.

## Git

The work: issues, and what changes for them. Needs a Remote, except for writing issues.

- **The index** has `main` and every open issue. An issue is a title, with its kind before it ("Fix:"), and details that
  save as they are written.
- **The steps** of an issue stand under it in the index: Start, Commit, Submit, Merge. Those done are ticked, the next
  is stamped and pressed, and the rest are quiet. Start gives the issue its own copy of the files, and Forge then shows
  that copy until "Back to main".
- **The change** is read on the paper, file under file. Lines picked by their numbers are what the next comment is about.
  The comment keeps the version it was made on, and its link leads to those lines of it.
- **A version** is what is submitted each time. Approval and merge are for the version one has read: if another came
  meanwhile, it is read first. "Approve", "Comment" and "Reject" stand under the paper, beside its versions.
- **`main`** lists what is not committed on it, and the issues merged or closed. An issue is closed at once, with Undo.

## Server

A place for a few people: threads, things to do, and the repos shown there.

- **The index** has the threads, the members and the repos, under the server's name. Pressed, the name leads to the other
  servers and makes a new one.
- **A thread** is read from the top down, each run of posts by one person under their name. What is half written stays
  with its thread. A post can be copied, put among the things to do, or deleted with Undo. What is new in another
  thread is said at the right.
- **To do** is the server's own list, the same for everyone in it.
- **Who sees a thread** is its members, people with a link, or everyone signed in or not. A server or a thread deleted is
  held for 30 days.
- **Members** are asked in by username or code, and are in once they accept in their Inbox. The owner can hand the
  server on. Leaving says first what comes of it.
- **Guests** write in one thread, by a link and without an account. The Remote mails no one. A link lets one person in,
  once, within a week, and is shown only when it is made; the Remote keeps its digest. A guest's name always has "guest"
  beside it and is never a member's. A guest writes at most 20 posts an hour, and a thread's guests 100 together. Ending
  guests in a thread ends every link and guest at once; a guest removed takes what they wrote with them.

## Inbox

Messages with one person at a time, and what waits for an answer.

- A message is written to a username, an address or a six-digit code. The first one is a request: the other person
  accepts it or blocks the sender.
- **The index** has the conversations, a red dot on what is unread. Someone blocked goes at once, with Undo.
- Invitations to a server, reviews asked for and runs that failed stand here until they are answered.
- Usernames are the way others find one. They are chosen and changed from the name on Home.

## Runtime

What this device holds and runs.

### Storage

How much there is, and a row for each thing. What can go has a box to tick, and one key frees what is ticked. What
must stay says why. Running Prompts stand beside it, each with "Stop", its memory and its network.

- A repo's copy is freed only if the Remote has every byte of it. What is not sent yet is sent first.
- Just before it goes, each copy is moved aside under a name nothing lists. Then no process may hold it open, and it is
  read again whole and compared with the Remote. Anything short of that puts it back.
- When room is wanted, what can come back goes by itself, oldest first: leftovers, old roots, caches, derived folders,
  then copies untouched for a week. Never work not sent, and never what a Prompt holds. `WHY_RESERVE` sets how much is
  kept free.

### Environments

What a Prompt can run in, its version, and how to have it. In the desktop app this is also where SSH is turned on.

- SSH is off until turned on at the device, for that device only or for its local network. It never listens on a public
  address, a container's bridge or a global IPv6 address, and it closes a connection from outside the subnet before
  saying what it is.
- Only the keys in `.authorized_keys` get in. There is no password, forwarding or sftp. The Remote knows only that a
  device listens, its scope, and since when.
- `.packages` names what the root's package manager installs for a repo, and `.setup` runs after it.

### Dotfiles

Files every Prompt starts with in its home. They are saved as they are written and kept in step between devices. What
they hold runs, so one changed on another device runs here only after it is taken here. A Prompt already running keeps
what it started with, and can be restarted from here.

### Agent

The one key the Agent answers with. Its maker is read from its form, and the newest model it opens is used. It stays on
this device: in the desktop app in the system's keyring; in a browser sealed by one's passkey, or, without one, kept as
given, which is said. It is never in a dotfile and never sent to the Remote. The Prompts started here have it in their
environment.

## The Remote

Where one's repos are kept, and the account.

- **Repos**: each with its size and how it stands. A repo can be brought here, freed here, shown in a server, or taken off.
  Taking off asks for the repo's name and a passkey, and keeps it for 30 days; putting it on again brings it back.
- **Sign-in**: passkeys, the providers, the usernames and names on one's own domain. The last way in cannot be removed.
- **Devices**: where one is signed in, and when each was last used. A new one is let in by the code it shows, and one
  signed out finds out at its next word with the Remote.
- **Plan**: shown where the Remote sells one. It says what is used of what is kept, and each tier. Paying and changing
  are on Stripe's page; coming back says how it went. What is there stays whatever the plan: what is new waits on the
  device.

Signing out says what stays in this browser. On a shared computer, what the Remote has can be taken off as one leaves.

## Search

Ctrl+K or / from anywhere. It looks through files and their lines, repos, issues, things to do, threads, messages and the
parts of Runtime, at once, each under its place. Before a word is written, a second press on the line offers what was
lately in hand. A word written wrong is looked for as it was meant, and that is said. The six dots at the lower right
show one place alone.

## How it is checked

`npm run selftest` runs `test/app/*.spec.ts` in a browser against a Remote of its own; each place has its spec, named
after it. Those marked `@slow` start the real shell, and run with `SELFTEST_SLOW=1`.
