# Ricebox Prompt

- [Shell selection](shell/launch.rs) answers one question: which interactive
  argv should a caller use **when no command was requested**? It needs only
  the root's Bash availability, whether the root supplies its own shell
  setup, and whether the terminal edits input. It opens no files or sessions.
  [The table test](shell/launch.test.rs) covers all eight combinations.
- [Guest supervisor](guest/README.md) is PID 1 for the **explicit Linux
  system console**. It reports readiness and the child's wait status on a
  control channel separate from terminal output. It is not how every Forge
  Prompt launches.

[WHY](../../why/prompt/README.md) chooses the host and repository. Ricebox
does not choose WHY's desktop, browser or build profile.
