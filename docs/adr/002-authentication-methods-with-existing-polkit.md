# ADR-002: Authentication methods with the existing Polkit

## Status

Proposed

Refs issue #14. This record documents an investigation and a design. It
changes no code. The issue stays open because its implementation steps follow
from this record.

## Context

A user who has a fingerprint reader, a password and a security key wants to
choose a method when the Polkit dialog opens. Today the dialog shows what PAM
asks for, in the order the `polkit-1` PAM stack asks for it. With
`pam_fprintd` ahead of the password modules, the user waits for the
fingerprint attempt to end before the password prompt appears.

### Constraints

This project cannot require or depend on a change to Polkit, its public API or
its privileged helper. The design must work with:

* `PolkitAgentSession` and the official `polkit-agent-helper-1`.
* The `polkit-1` PAM service and supported PAM configuration.
* Existing PAM modules.

It must also keep the security rules of issue #14: no PAM code or privileged
helper in this project, no hand-written Polkit D-Bus protocol, no weakening of
the helper's systemd sandbox, and no change to global PAM configuration made
by this project.

Changes that GNOME, GDM, Polkit or distributions may make later are optional
opportunities. They are described in
[Optional future improvements](#optional-future-improvements) and nothing in
the decision depends on them.

### What was read

Sources were read on 2026-12-20:

* Polkit at commit `d19a62d` (2026-12-15), `src/polkitagent/` and `data/`.
* fprintd at commit `fb6b954` (2026-12-04), `pam/pam_fprintd.c` and
  `src/device.c`.
* GDM at commit `678b082` (2026-12-18), `daemon/` and `data/pam-arch/`.
* The Polkit issues and pull requests listed under [Sources](#sources).
* The development machine: Polkit 128, fprintd 1.94.5, Linux-PAM 1.7.3,
  `/etc/pam.d/polkit-1` with `pam_fprintd` marked `sufficient` ahead of
  `system-auth`, and `/run/polkit/agent-helper.socket` present.

Nothing was run against a real fingerprint reader or security key. Statements
about device behaviour come from the cited source code and issues. They are not
test results, and each one is marked where it matters.

## Findings

### 1. What current upstream Polkit allows

* **The agent controls the conversation, not the stack.**
  `polkit_agent_session_new()` takes an identity and a cookie. The helper
  receives the user name and the cookie, and starts PAM with the fixed name
  `polkit-1` (`pam_start ("polkit-1", …)` in `polkitagenthelper-pam.c`). The
  agent cannot choose another service.
* **Several sessions can exist at once.** Each
  `polkit_agent_session_initiate()` connects to
  `/run/polkit/agent-helper.socket`, which starts one instance of
  `polkit-agent-helper@.service` for each connection, or runs the setuid
  helper when the socket is missing. These are separate processes.
* **Several sessions are not several methods.** Every one of them runs the
  same `polkit-1` stack from the first module on. Issue #14 asks that this
  difference stays explicit.
* **The agent sees prompts and messages only.** It receives the `request`,
  `show-info` and `show-error` signals, with prompt text and whether input is
  echoed. No structured field names the module or the method.
* **Success is reported by the helper.** After PAM succeeds, the helper tells
  the Polkit authority itself and then writes `SUCCESS` to the agent. The agent
  only displays this result, which matches invariant 4 in `AGENTS.md`.
* **The agent can end a session.** `polkit_agent_session_cancel()` closes the
  connection to the helper, and sends a signal when the helper is a child
  process.
* **The dialog accepts an empty answer.** `UserAction::Submit` is sent without
  checking the text (`src/ui/window.rs`), so a password prompt can be answered
  with nothing. This is read from the code, not tested against a stack.

### 2. What PAM configuration alone allows

These are choices of the administrator. This project does not apply them.

* **Fingerprint after an empty password.** The Arch Wiki
  ([fprint](https://wiki.archlinux.org/title/Fprint)) describes putting
  `pam_unix.so try_first_pass likeauth nullok` as `sufficient` ahead of
  `pam_fprintd.so`. The user then sees the password prompt at once, and
  submits an empty password to reach the fingerprint attempt. The wiki says
  some graphical agents do not accept an empty password and names GNOME's
  agent as one of them.
* **A shorter wait.** `pam_fprintd` accepts `timeout=` (default 30 seconds,
  minimum 1) and `max-tries=` (default 3), so an administrator can shorten how
  long the fingerprint attempt blocks the password prompt
  ([`pam_fprintd(8)`](https://man.archlinux.org/man/pam_fprintd.8.en)).
* **A module that asks for both together.** The Arch Wiki names
  `pam-fprint-grosshack` (AUR, not part of fprintd) for graphical programs
  that need a fingerprint and a password prompt at the same time. How it works
  and whether it behaves well with the Polkit helper were not examined.
* **Not possible by configuration:** two services running side by side, because
  the service name is fixed. Issue 136 in Polkit asked for a custom service
  and was answered by editing the `polkit-1` file, which changes every
  Polkit request on the system.
* **Caution from the same wiki page:** making fingerprint the only factor for
  Polkit, `sudo` or `su` lets a background process request authorization
  without the user being prompted (CVE-2024-37408). Any documentation this
  project writes must not recommend fingerprint-only stacks.

### 3. What is impossible without changing Polkit or its helper

* Choosing a PAM service or profile for one session.
* Running two different stacks at the same time under one request.
* Learning from Polkit which methods the stack contains. The prompts arrive
  one at a time, as the stack reaches them.
* Stopping a helper that is blocked inside a PAM module. While `pam_fprintd`
  waits for the sensor, the helper does not read its socket, so it notices that
  the agent hung up only when the fingerprint attempt times out. During that
  time the reader stays claimed. `pam_u2f` cannot be interrupted from the
  conversation either
  ([Polkit issue 713](https://github.com/polkit-org/polkit/issues/713)).
* Making a cancellation free of side effects. With the socket-activated helper,
  a cancel at a password prompt can be counted as a failed login by
  `pam_faillock`: with `deny = 3`, three cancels can lock the account. The
  fix is an open pull request
  ([719](https://github.com/polkit-org/polkit/pull/719)) that covers only the
  case where the helper is reading, not the case where it is blocked inside a
  module.

### 4. User interface compromises

* **No list of methods at the start.** The dialog can show only what the
  stack asks for, when it asks. It cannot offer "fingerprint, password or
  security key" before PAM reaches those modules.
* **The stack decides the order.** With the default order the user waits for
  the fingerprint attempt unless the administrator changes the stack.
* **Method labels are guesses.** `pam_method.rs` matches words in messages.
  This can change a label and an animation. It cannot be a reason to offer or
  start anything.
* **Reading `/etc/pam.d/polkit-1` to list methods is not reliable.** The file
  includes other files, modules take arguments and some are conditional. A list
  built from it would be a hint that can be wrong, and reading it from an
  unprivileged agent duplicates PAM's own logic.
* **Asking `fprintd` whether a reader exists is excluded.** Issue #14 lists
  direct `fprintd` handling in the interface as a non-goal. It would also say
  only that hardware exists, not that the stack uses it.

## Reference: GNOME and GDM

GDM offers several methods because it is the privileged process itself:

* Each method is its own PAM service installed by the distribution:
  `gdm-password`, `gdm-fingerprint` and `gdm-smartcard`
  (`data/pam-arch/`). The fingerprint file runs `pam_fprintd.so`. The smart
  card file runs `pam_pkcs11.so … wait_for_card`.
* Each service runs in its own worker process, started by
  `gdm_session_worker_job_start()` for each conversation in `gdm-session.c`.
* Every call of the greeter's D-Bus interface carries a `service_name`, so the
  interface follows several conversations at once. An optional `ChoiceList`
  interface offers choices, and the interface can send `Cancel`.

The lesson that applies here is the one from `pam_fprintd(8)`: serial PAM
needs one stack and one process for each method. A Polkit agent cannot start
those, because the helper owns that step and uses one fixed service. How GDM
resolves two stacks that succeed together was not read and is not known.

## Options evaluated

| Option | Works with unmodified Polkit | Needs administrator action | Main risks |
|---|---|---|---|
| A. One session, conversation-driven dialog (today) | Yes | No | Waits for the first method to end |
| B. A, plus an empty password accepted, with the stack set password first | Yes | Yes: edit the PAM stack | Hint to the user depends on a stack we cannot read reliably |
| C. A, plus a shorter `pam_fprintd` timeout | Yes | Yes: edit the PAM stack | Shorter fingerprint window |
| D. A third-party module that asks for both | Yes | Yes: install a module | Not examined; trust and maintenance of an AUR module |
| E. A second session started while the first holds the reader | Unverified | No | Described below |
| F. Pre-typing the password during the fingerprint wait | Yes | No | The answer is read by whichever prompt comes next |

**Option E.** The reasoning is that `pam_fprintd` returns
`PAM_AUTHINFO_UNAVAIL` when it cannot claim the reader (`pam_fprintd.c`), and
fprintd refuses a claim from a second D-Bus connection (`device.c`). With the
fingerprint module marked `sufficient`, a second session would then skip the
fingerprint attempt and reach the password prompt at once. It has these
costs:

* It relies on one module's behaviour. Other modules, such as `pam_u2f`, were
  not examined.
* Cancelling the session that holds the reader can leave the reader claimed
  until its timeout, and cancelling the second session at the password prompt
  can be counted by `pam_faillock` (issue 713).
* Whether a late success from the cancelled session is rejected by Polkit was
  not tested.

**Option F.** The queued text goes to whatever prompt appears next. A security
key PIN prompt could receive a password. Rejected.

## Decision

1. **Keep one `PolkitAgentSession` for each request as the architecture of
   the first implementation (option A).** This is what works with every
   supported Polkit. Nothing in the provider changes.
2. **Document the supported improvements that an administrator can make
   (options B and C).** Add to `docs/polkit.md` an explanation of password
   first with an empty submission, and of `pam_fprintd` `timeout=` and
   `max-tries=`, with the Arch Wiki caution about fingerprint-only stacks.
   Option D may be mentioned as existing, with no recommendation, until it has
   been examined.
3. **Define the attempt model now and build it only when a second attempt can
   exist.** Section [Attempt model](#attempt-model) specifies it. The first
   implementation keeps the existing `Flow`, which is the case of one attempt.
   Adding an orchestrator before any backend can supply a second attempt would
   be code nothing uses.
4. **Treat option E as an experiment, not a decision.** It is the only option
   that could give an immediate second method with unmodified Polkit and no
   administrator change, but its behaviour has not been measured and it can
   lock accounts. It may become an opt-in setting only after it has been tested
   with the harness in [Test real Polkit requests](../polkit-testing.md) on a
   real reader, and only with the faillock effect resolved.
5. **Do not offer or start methods from message text or from reading PAM
   files.** `pam_method.rs` keeps its role of changing a label and animation
   inside one attempt.

What users get from the first implementation: the same dialog as today, an
accepted empty password, and documentation that explains how to make the
method they use most appear first.

## Attempt model

This specification covers the cancellation, race and secret rules that
issue #14 asks for. It applies to one attempt now and to several later.

* **Attempt.** One conversation with one authentication backend. It has an
  identifier, a method (`prompt::Method`), a state and at most one pending
  input prompt. It owns its secret input.
* **Backend.** For the Polkit provider, a backend is a `PolkitAgentSession`
  running the `polkit-1` stack. A backend says which methods it can offer. The
  Polkit backend of this ADR offers one attempt whose method is whatever the
  stack asks for.
* **Identity.** The account is chosen once before any attempt starts, as
  today. Changing it ends every attempt and starts again.
* **Completion exactly once.** The first attempt whose session reports
  success completes the request. The orchestrator then cancels every other
  attempt and ignores everything they report, including a success. This keeps
  invariant 3 in `AGENTS.md`.
* **Failure.** A failed attempt shows its error and stays available for a new
  try when the backend allows it. The request fails only when the user cancels
  or when every attempt has ended without success and none can restart.
* **Cancellation.** User cancel, `GCancellable` and a newer request that
  replaces this one cancel every attempt and complete the request as
  cancelled, once. The interface never shows a cancel as a failed attempt. Its
  effect on `pam_faillock` is outside this project (see finding 3).
* **Late callbacks.** Every callback carries its attempt identifier. A callback
  for an attempt that ended or was cancelled is dropped without effect.
* **Timeouts.** The PAM module sets them. The orchestrator adds none. An attempt
  that times out shows as failed with that reason while the others continue.
* **Secret lifecycle.** A secret is a `prompt::Secret` stored in the attempt
  that asked for it. It is sent once to that attempt's session and cleared
  when sent, when the attempt ends and when the request completes. No other
  attempt can read it, and it is never formatted.
* **Only a trusted result succeeds.** UI state, cancellation and message text
  never complete a request. Only the `completed` signal of a session that
  reports success does.
* **Tests when a second attempt exists:** the second attempt succeeding first,
  two attempts succeeding together, a late callback after cancellation, a
  failure followed by a success, the secret cleared on every exit, and cancel
  while one attempt is blocked.

## Optional future improvements

None of these is required. Each one would be a new backend or an addition to
the Polkit backend, behind the attempt model, so that the window and `Flow`
do not change.

* **Agent-selected profiles in Polkit.** If Polkit lets an agent request a
  profile that an administrator has listed (for example `polkit-1-fingerprint`
  and `polkit-1-password`), the backend would offer one attempt for each
  profile, and the available methods could be shown at the start. The agent
  would never name a PAM service itself, because that would let an
  unprivileged process pick the weakest stack. This does not exist in Polkit
  today and no upstream proposal for it was found.
* **A race inside the helper.** An open prototype
  ([commit `4d7f635`](https://github.com/lukef/polkit/commit/4d7f635b86b39bb1f81948592e458c15b65ccbb7),
  discussed in [issue 650](https://github.com/polkit-org/polkit/issues/650))
  runs a second service, `polkit-1-concurrent`, beside `polkit-1` and accepts
  whichever succeeds first, with no change to the agent protocol. It would
  remove the wait without a selection, so the dialog would need no change.
  Whether upstream accepts it is not known.
* **Helper exits when the agent hangs up** (issue 713, pull request 719). It
  would make cancellation clean, which is the condition for ever enabling
  option E.
* **Device access for hardware methods** in the helper's systemd sandbox.
  `PrivateDevices=yes` hides devices from modules. Pull request 626 proposed
  relaxing it and was closed; maintainers there pointed to drop-ins shipped by
  each module's package. This project does not relax the sandbox.
* **Detecting a newer Polkit.** How to test that a feature exists without
  guessing from version numbers is not known and is decided when a feature
  ships.

## Security rules

A change that breaks one of these is rejected.

* No PAM code in the GTK process.
* No custom privileged helper in this project.
* No hand-written Polkit D-Bus protocol, and no direct call of the authority's
  response methods.
* No weakening of the helper's systemd sandbox from this project.
* No change to global PAM configuration made by this project. Documentation
  may describe changes the administrator makes.
* The agent never selects an arbitrary PAM service.

## Rejected alternatives

* **Several sessions on `polkit-1` presented as several methods.** They run one
  stack several times and compete for the same modules and devices.
* **A project-owned privileged helper, or PAM in the interface.** Breaks the
  security rules and duplicates the Polkit helper.
* **Talking to `fprintd` or a security key from the interface.** A non-goal of
  issue #14. Success would not come from Polkit's helper.
* **Listing methods from message text or from `/etc/pam.d`.** Not reliable.
* **Waiting for Polkit changes before improving the dialog.** The dialog can
  improve now for administrators who adjust their stack.

## Consequences

* A choice of method at the start is not delivered by this record. With
  unmodified Polkit, the dialog follows the stack. Users who want password
  first can have it through PAM configuration, and the dialog accepts it.
* The documentation takes on the work of explaining stack options that
  differ by distribution and module. It must say where it was not tested.
* The attempt model is specified, so a later backend (option E after
  measurement, or a Polkit feature) adds code without changing the window.
* The wait for fingerprint timeout remains the default experience on
  fingerprint-first stacks.

## Open questions

* Does option E work in practice? What happens to the reader, to
  `pam_faillock` and to a late success from the cancelled session? Not
  tested. It needs a real reader and a stack with `pam_faillock`.
* Does `pam-fprint-grosshack` work with the Polkit helper and its sandbox? Not
  examined.
* Should the dialog tell the user that an empty password is accepted, given
  that the dialog cannot know whether the stack allows it? Not decided.
* How does GDM resolve two stacks that succeed together? Not examined.

## Sources

* [Issue #14](https://github.com/noirbizarre/gtk-prompt-kit/issues/14)
* [`polkitagenthelper-pam.c`](https://github.com/polkit-org/polkit/blob/d19a62d5f94add1beb325fe29e5fba4fb5e9f126/src/polkitagent/polkitagenthelper-pam.c)
  and
  [`polkitagentsession.c`](https://github.com/polkit-org/polkit/blob/d19a62d5f94add1beb325fe29e5fba4fb5e9f126/src/polkitagent/polkitagentsession.c)
* [`polkit-agent-helper@.service.in`](https://github.com/polkit-org/polkit/blob/d19a62d5f94add1beb325fe29e5fba4fb5e9f126/data/polkit-agent-helper@.service.in)
* [fprintd `pam/pam_fprintd.c`](https://gitlab.freedesktop.org/libfprint/fprintd/-/blob/fb6b95453791ae9a322f10e0e5da0850675f7099/pam/pam_fprintd.c)
  and
  [`src/device.c`](https://gitlab.freedesktop.org/libfprint/fprintd/-/blob/fb6b95453791ae9a322f10e0e5da0850675f7099/src/device.c)
* [`pam_fprintd(8)`](https://man.archlinux.org/man/pam_fprintd.8.en)
* [Arch Wiki: fprint](https://wiki.archlinux.org/title/Fprint)
* [Polkit issue 136: custom PAM service](https://github.com/polkit-org/polkit/issues/136)
* [Polkit issue 650: password waits for fprintd timeout](https://github.com/polkit-org/polkit/issues/650)
* [Polkit issue 713: cancel counted as failed login](https://github.com/polkit-org/polkit/issues/713)
  and [pull request 719](https://github.com/polkit-org/polkit/pull/719)
* [Polkit pull request 626: relax device access](https://github.com/polkit-org/polkit/pull/626)
* [GDM `gdm-session.c`, `gdm-session.xml` and `data/pam-arch/`](https://gitlab.gnome.org/GNOME/gdm/-/tree/678b082276f6a6921c1a83299ebfd8be72b9807e)
* [Polkit authentication agents](https://www.freedesktop.org/software/polkit/docs/latest/polkit-agents.html)
  and [`PolkitAgentSession`](https://www.freedesktop.org/software/polkit/docs/latest/PolkitAgentSession.html)
