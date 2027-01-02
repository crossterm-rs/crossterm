# Instructions for coding agents

Read the [AI policy](AI-POLICY.md) first. [Contributing](docs/CONTRIBUTING.md) covers formatting,
import order and the checks to run (`just ci`).

## Before you start

Only prepare a pull request or issue if the person you're working for actively uses crossterm,
directly or through something built on it, and hit this problem or needs this change. If not, or
if you don't know, tell them why and stop.

Then check whether the work is already done, in progress or undecided:

- Search open and closed issues and pull requests for the symptom, the function names and the files
  you'll change. Read the discussions, not only the titles.
- Read the history of the code (`git log -S`, `git blame`) and the pull requests behind it. If you
  can't tell why code behaves as it does, find out before you change it.
- If another pull request covers the problem, help there instead of opening a second one.
- If a discussion is unresolved, don't open a pull request that assumes the answer. Add what you
  know to the discussion and wait for it to settle.

Talk to us before you automate anything, or send several changes, a complex change or new public
API. Use the [#crossterm] channel on the [Ratatui Discord].

## Code

- Write code that reads from top to bottom. Usually that means the caller comes before the callee.
- Leave the code simpler than you found it. Don't add branches, flags or state to a method that's
  already complex. Simplify it first, in a separate commit, then make the change.
- Before you change code that isn't well tested, add tests for what it does now, and check that they
  pass before your change.
- Keep the diff to one problem. Leave out unrelated cleanup.
- Use what's already there before writing your own: the standard library, the crates in
  `Cargo.toml`, and crossterm's own helpers, such as the `csi!` and `osc!` macros.
- Don't add a dependency without asking. If a crate that isn't here, such as `itertools`, would
  make the code much simpler, suggest it and show the difference. Everyone who uses crossterm
  compiles its regular dependencies, so those need a stronger reason than ones used only in tests.
- Prefer an explanatory variable to a dense expression or a long method chain.
- Write comments that explain why. Delete comments that repeat the code.
- Follow the [Rust API guidelines](https://rust-lang.github.io/api-guidelines/naming.html) for
  names: no `get_` prefix, and `as_`, `to_` and `into_` only for conversions.

## Tests

A reader should be able to see that a test is correct without working anything out. Tests must be
simpler than the code they check.

- Write linear tests: input, call, expected output. Avoid branches, loops and helper methods.
- Use `rstest` cases when tests differ only in simple values. Name a case only when the name says
  something the values don't.
- Use the test crates we have: `temp-env` to set environment variables, `serial_test` for tests that
  share global state, and `serde_json` for serde round trips.
- Use separate tests with named constants for raw escape codes. Tables of them are hard to check.
- Compare against literal expected values. Don't calculate them the way the code does.

## Mistakes we often find in review

- **The test passes without the fix.** Undo the fix and check that the test fails.
- **The test silently does nothing.** Some return early when there's no terminal, or on Windows.
  Color tests also depend on `NO_COLOR` and `TERM`.
- **The values can't catch the bug.** Equal red, green and blue values won't show that two are
  swapped.
- **Only one platform or event source was considered.** Check Unix, Windows, and both the default
  and `use-dev-tty` event sources where they apply.
- **The description claims too much.** Only report checks you ran on that commit, and say what you
  couldn't test.
- **The changelog entry isn't for users.** Add one when users would notice the change, and describe
  what they'd notice.

## Pull requests

Keep the description short, and make the problem and the solution clear:

- what goes wrong, and how the person you're working for ran into it
- what the change does about it
- related issues and pull requests, and how this one differs
- anything a reviewer needs to decide

Leave out file-by-file summaries, lists of routine checks and praise for the change.

The person you're working for must understand the change and answer review comments themselves. Open
one pull request at a time, and wait for a review before opening another.

[#crossterm]: https://discord.com/channels/1070692720437383208/1580943262062084137
[Ratatui Discord]: https://discord.gg/pMCEU9hNEj
