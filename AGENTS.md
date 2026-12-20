# AGENTS.md

Notes for anyone — human or otherwise — changing this repository.

## What this project is

GTK implementations of desktop prompt backends, starting with the Secrets Prompt backend

One process, one executable (`gtk-prompt-kit`), several *providers* (today: the Polkit
authentication agent) sharing one GTK4/Libadwaita window. Do not propose a separate
Polkit binary, a second daemon, a workspace, or a hand-written Polkit D-Bus protocol.

## Non-negotiable invariants

Each of these should be enforced by a hook or a test. An invariant nothing
checks is a comment, and it will be violated.

1. **`unsafe` lives only in the Polkit FFI bridge** (`providers/polkit/ffi.rs`,
   `listener.rs`) — enforced by `#![deny(unsafe_code)]` and `tests/unsafe_is_confined.rs`.
2. **Secrets never reach formatting.** Typed input is a `prompt::Secret`, whose `Debug`
   is redacted — enforced by `prompt::secret` and `request` tests.
3. **A request completes exactly once**, whatever races (user cancel, `GCancellable`,
   helper completion) — enforced by the `request` and `flow` tests.
4. **Success comes only from the Polkit session's `completed` signal.** Method detection
   (`pam_method.rs`) only changes presentation.
5. **One glib.** Do not add `polkit-agent-rs`/`polkit-rs` (glib 0.20); see ADR-001.
6. **Every UI screen has a `cargo run --example`** that opens the production window through
   `ui::preview`, never a separate mock.

## Layout

```text
src/
├── lib.rs      the library surface
├── main.rs     the gtk-prompt-kit binary
├── cli.rs      argument types only
├── error.rs    the crate's error type
├── app.rs      the single process hosting every provider
├── prompt/     provider-neutral model, state machine (`Flow`) and presenter traits
├── ui/         shared GTK4/Libadwaita window, and `preview` used by `examples/`
├── providers/
│   └── polkit/ registration, listener, session, requester provenance, PAM method detection
examples/       one standalone preview per UI screen
```

Dependencies point inward. Nothing in the library knows a command exists.

## Style

**Every non-obvious line carries a comment saying why.** Not what — the code
says what. Ideally naming the failure it prevents. A comment that restates the
code is worse than none.

**Errors are typed and actionable.** `thiserror` for the library, `miette` at
the binary edge. A diagnostic must carry the two things the user does not
already know: what specifically failed, and what to do about it. Diagnostic
codes are `gtk_prompt_kit::<module>::<kind>`, and a code is a public identifier
users grep for — renaming one is a breaking change.

**Test names are sentences.** `an_unchanged_input_produces_no_output`, not
`test_run_2`. The name should say what would be broken if it failed.

## Commits

Conventional Commits, enforced by Commitizen with Emotional on `commit-msg`. The type becomes a
changelog heading, so choose it as if someone will read it in release notes —
because they will.

## Releases

Driven by gh-ship. Never bump a version or push a tag by hand: `cliff.toml`
derives the version from the commit history, `prepare-release` applies it, and
`.github/ship.yml` is the contract between them. See CONTRIBUTING.md.

## Before you push

Follow [CONTRIBUTING.md's validation guidance](CONTRIBUTING.md#before-you-push)
to choose checks relevant to the change and report any skipped checks in your
handoff or PR description.

## This repository is generated from a template

The toolchain, hooks, CI and release workflows come from
[rust.tpl](https://github.com/noirbizarre/rust.tpl) and are updated with
`git tpl update`. Files carrying template-owned content end with
project-specific section markers: add below them. Global mise tools instead go
between the begin/end project-specific tools markers inside `[tools]`.

Changing template-owned content here fixes it in one repository. Changing it in
the template fixes it in all of them — prefer that.
