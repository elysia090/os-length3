# Why command line

Start with the [operations guide](../docs/operations.md#command-line-client)
for local work and the optional device and Remote commands. The command is
`why`; it calls the Why core, not the Ricebox launcher. A selected guest root
matters to Prompt, not to the CLI's grammar or ordinary local repository
commands.

| File | Responsibility |
| --- | --- |
| [words/catalog.rs](src/words/catalog.rs) | Accepted names, aliases and forms, in rail order. Each form names its handler, where it may run, sync policy, and any menu actions. |
| [words/spec.rs](src/words/spec.rs) | Types for the catalog: arguments, forms, execution policy and menu metadata. |
| [words/args.rs](src/words/args.rs), [words/target.rs](src/words/target.rs) | Parse a call and resolve its repo, file or issue. |
| [words/syntax.rs](src/words/syntax.rs), [words/help.rs](src/words/help.rs), [words/completion.rs](src/words/completion.rs) | Render the same forms for errors, menu fields, help, JSON and shell completion. |
| [cmd/](src/cmd/), [say/](src/say/) | Apply policy, dispatch to the Why core, and render either an interactive menu or a plain result. |

Add a form in the catalog once. Help and completion pick it up there; hidden
protocol forms are not public help entries. Keep flags, aliases and the JSON
shape compatible, including off-terminal behavior and error exit codes.

```sh
cargo test --locked -p why --test plain --test menu
```

The plain tests compare English and Japanese output and exit codes. The menu
tests exercise the real executable on a PTY. Both use disposable local state.
