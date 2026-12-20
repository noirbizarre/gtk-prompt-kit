# ADR-002: Authentication methods with the existing Polkit

## Status

Proposed

Refs issue #14. This record documents an investigation and a design. It
changes no code. The issue stays open because its implementation steps follow
from this record.

Revised after review: option E (a second session while the first holds the
fingerprint reader) was investigated as a first-class candidate. Its results
are in [Option E investigation](#option-e-investigation).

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
  submits an empty password to reach the fingerprint attempt. The empty answer
  fails `pam_unix`, and `sufficient` lets the stack continue. `nullok` is not
  what makes this work (see [Terms](#terms-used-in-the-options)). The wiki says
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

## Terms used in the options

These three are different and are easily confused.

* **An empty answer.** The conversation returns an empty string to a prompt.
  The module reads it as a password of zero length.
* **`PAM_AUTHINFO_UNAVAIL`.** A return code of a module that means "the
  information I need is not available", for example `pam_fprintd` cannot claim
  the reader. The control flag in the stack decides what happens next. With
  `sufficient`, the stack continues to the next line.
* **`nullok`.** An argument of `pam_unix` that permits access to an account
  whose stored password is blank
  ([`pam_unix(8)`](https://man.archlinux.org/man/pam_unix.8)). It does not make
  an empty answer fall through to another module. It weakens accounts that
  have a blank password.

## Option E investigation

Option E: start one `PolkitAgentSession`, let its `polkit-1` conversation
reach `pam_fprintd`, which claims the reader, then start a second
`PolkitAgentSession` for the same Polkit request, whose `pam_fprintd` cannot
claim the reader and so lets the stack continue to the password prompt.

Both helpers still run the same `polkit-1` service. This is not GDM's
multi-stack design. It is a way to let one stack run twice, where the second
run skips the reader.

Evidence is marked as follows.

* **Verified:** observed in an experiment on the development machine.
* **Source:** read in the source code, not run.
* **Unverified:** assumed, or reported by others, and not checked here.

### How the experiment was run

* A small C program (`pam_start_confdir`, not part of the repository) drives a
  private PAM stack in `/tmp`, so no system PAM file was touched. It prints
  each prompt and message and answers with fixed text.
* The stack was `auth sufficient pam_fprintd.so timeout=12` followed by
  `auth required pam_unix.so try_first_pass nullok`.
* It used the real `pam_fprintd` (fprintd 1.94.5) and the real Goodix reader.
  No finger was placed on the reader. Passwords sent were made-up strings.
* It ran as the unprivileged user, not through `polkit-agent-helper-1`. This
  differs from production: the helper runs as root in a sandbox and talks to
  the agent over a socket.
* For `pam_faillock`, the stack used `dir=` in `/tmp` and `deny=3`. A cancel
  was emulated by returning `PAM_CONV_ERR` from the conversation, which is
  what the helper does on end of input
  ([issue 713](https://github.com/polkit-org/polkit/issues/713)).

### Verified

* **The baseline wait.** With the stack above, the password prompt appeared
  12.9 seconds after the start, after the message "Verification timed out".
* **The second instance skips the reader.** With the first instance waiting
  on the reader, a second instance started 2 seconds later was refused the
  reader (fprintd log: "Device was already claimed", then `pam_fprintd`:
  "failed to claim device"). Its first message was the password prompt, 0.03
  seconds after the start. `pam_unix` then ran with the answer it was given.
  So for `pam_fprintd` marked `sufficient`, the control flow continues to
  `pam_unix`, with the expected prompt.
* **Killing the first instance frees the reader.** After a `SIGTERM` to the
  first instance, a new instance received the fingerprint prompt within one
  second. This is the case of the setuid helper, which the library signals
  with `SIGTERM`.
* **An abandoned conversation is counted.** When a conversation fails at the
  password prompt (emulating a closed socket), `pam_faillock authfail` records
  one failure. Three such conversations left three valid records with
  `deny=3`.
* **The fourth attempt is refused.** After those three records, the next
  attempt was refused by `pam_faillock preauth`: the journal says the account
  is "temporarily locked out due to 3 consecutive failed login attempts".
* **An abandoned first instance also ends in a count.** A first instance whose
  conversation fails once its fingerprint timeout ends and the password prompt
  appears (8.9 seconds, then the prompt at 9.4 seconds) recorded one failure.
* **An empty answer reaches the fingerprint attempt without `nullok`.** With
  `pam_unix.so try_first_pass likeauth` as `sufficient` before `pam_fprintd`,
  an empty answer failed `pam_unix` and the stack continued to the fingerprint
  attempt, with and without `nullok`. The account has a password.

### Source

* **Any number of helpers can answer for one cookie.**
  `polkit_agent_session_new()` stores the identity and cookie. Neither
  `polkitagentsession.c`, the helper nor `polkitd` limits the number of
  sessions for a cookie.
* **A helper's success does not complete the request.** In
  `polkitbackendinteractiveauthority.c`, the authority method called by the
  helper only checks the caller is root, finds the polkitd session by user
  and cookie, checks that the identity is one the session allowed, and sets
  `is_authenticated`. It does not remove the session. A second helper that
  also succeeds sets the same flag again.
* **The agent's reply completes the request.** `authentication_agent_begin_cb`
  reads `is_authenticated` when the agent's reply to `BeginAuthentication`
  arrives without error, then frees the session. A reply with an error gives
  no authorization, whatever the flag. So an agent cannot grant itself an
  authorization without a helper's response.
* **Late responses are refused.** After the session is freed, a helper's
  response fails with "No session for cookie". The helper then writes
  `FAILURE` to its agent.
* **Each session reports completion once.** `PolkitAgentSession` guards the
  `completed` signal with `have_emitted_completed`. `polkit_agent_session_cancel()`
  emits `completed(FALSE)` at once, so the agent receives a failure for a
  session it cancelled.
* **The helper is stopped differently in the two modes.** With the socket,
  cancel closes the socket. With the setuid helper, it also sends `SIGTERM` to
  the child. The agent does not choose the mode: the library uses the socket
  when `/run/polkit/agent-helper.socket` exists, as on the development
  machine.
* **A helper blocked in `pam_fprintd` does not read its socket**, so closing
  the socket does not stop it before its timeout (`polkitagenthelper-pam.c`
  and issue 713).
* **Another module's behaviour is not known from this.** `pam_fprintd` returns
  `PAM_AUTHINFO_UNAVAIL` when the claim fails (`pam_fprintd.c`). Nothing was
  read for any other module.

### Unverified

* **The whole path through the real helper and agent.** No two-session
  experiment ran through `polkit-agent-helper-1`, `polkitd` and an agent. The
  harness in [Test real Polkit requests](../polkit-testing.md) needs a `sudo`
  password and an agent that starts two sessions, which does not exist.
* **A fingerprint matching in the first session while the second is open**,
  and the request completing from that match. It needs a finger on the reader.
* **The helper's sandbox.** `PrivateDevices=yes` may stop `pam_fprintd` from
  using the reader at all in the helper. The development machine's
  `polkit-1` uses `pam_fprintd` already, but whether it works through the
  helper here was not tested.
* **The socket-activated cancel of the second session** when it waits at the
  password prompt (that it counts as a failure) is emulated, not run through
  the helper.
* **U2F, FIDO2 and smart cards.** `pam_u2f` and `pam_pkcs11` were not read or
  run. Nothing here applies to them.

### Implications for security and lifecycle

* **No new way to obtain authorization.** Each helper still needs PAM success
  for the same identity. The agent decides nothing about success.
  Two sessions must use the same identity.
* **No additional password prompt.** Only the second session's password
  prompt is answered. The first session's later password prompt, if it ever
  appears, is not answered.
* **One conversation is always abandoned.** In every race, one of the two
  conversations does not finish. This is expected behaviour, not an edge case.
  The next subsection traces both winner paths.
* **Late and duplicate callbacks are normal.** The agent receives
  `completed(FALSE)` for each session it cancels, and a late `FAILURE` can
  arrive from a helper whose request has already ended. Each must be ignored
  by attempt identifier.

### Failure accounting on both winner paths

The `polkit-1` stack of the development machine is `pam_fprintd` as
`sufficient`, then `system-auth`. `system-auth` has `pam_faillock preauth`, an
`authfail` after `pam_unix`, and `authsucc` at the end. The tally below
assumes the socket-activated helper, which is the one in use here. It follows
from the verified counting above and from the source. It was not measured
through the real helper.

| Path | What ends the abandoned conversation | Failure recorded | Reset by a success |
|---|---|---|---|
| Fingerprint wins | The agent cancels the second session while it waits at the password prompt. The helper is reading, so it sees the closed socket, and the module returns `PAM_CONV_ERR`. | One, at once (verified by emulation) | None: `sufficient` returns before `authsucc` |
| Password wins | The agent cancels the first session. The helper is blocked in `pam_fprintd` and does not read its socket, so it runs until the fingerprint timeout (30 seconds without `timeout=`), then reaches the password prompt and sees the closed socket. | One, after the timeout (verified by emulation) | `authsucc` of the winning session runs first, so the record comes after the reset |
| User cancels the whole request | Both of the above | Two | None |

For comparison, the baseline records nothing when either method succeeds, and
one failure when the user cancels (the existing behaviour of issue 713).

What this means for common configurations:

* **With the defaults of `pam_faillock`** (the installed
  `/etc/security/faillock.conf` lists `deny = 3`, `fail_interval = 900` and
  `unlock_time = 600`, commented out), every race on the fingerprint path adds
  a failure that nothing resets. The third such race within 900 seconds locks
  the account for 600 seconds, and the fourth attempt is refused, as the
  experiment showed. The lock applies to every service that uses
  `pam_faillock`, which on this machine includes `sudo` and login through
  `system-auth`.
* **On the password path** the tally returns to one after each race, because
  `authsucc` clears the earlier records. It is one record higher than the
  baseline, so one mistyped password plus one race, then another race within
  the 30 second timeout, can reach three. This was not measured.
* **With the setuid helper** (the socket unit disabled, which the helper itself
  suggests when pidfd is not available), the library also sends `SIGTERM`, and
  the source indicates both abandoned helpers die without recording a failure.
  Not tested, and the agent cannot choose this mode.
* **Configurations that differ** (a different `deny`, no `pam_faillock`, an
  `authsucc` placed differently, `even_deny_root`) were not examined. On a
  stack without `pam_faillock` there is no lockout, and the cost does not
  apply.
* **A pending upstream fix** ([pull request 719](https://github.com/polkit-org/polkit/pull/719))
  would make the helper exit instead of failing when the socket closes before
  any prompt was answered. That covers the fingerprint-wins path. It does not
  cover the password-wins path, where the helper is blocked inside the module.

Safe failure accounting is therefore a prerequisite for calling option E
viable and for enabling it for users. No way to achieve it with unmodified
Polkit was found for the socket-activated helper.

### Result

Option E is a promising PAM-level mechanism for fingerprint and password with
unmodified Polkit and `pam_fprintd` marked `sufficient`. That the second
process reaches `pam_unix` is verified at the PAM level, and Polkit's cookie
handling allows it according to the source. A safe successful race through the
real helper is not established, and on its normal success paths it leaves a
failure in `pam_faillock` that can lock the account. It is not called viable.
It becomes viable only when the
[acceptance gates](#acceptance-gates) are met, and the first one is safe
failure accounting.

The result does not extend to other methods. A capability-specific backend is
the right shape: attempts run concurrently only for pairs that are known to
work, and everything else uses one session.

## Options evaluated

| Option | Works with unmodified Polkit | Needs administrator action | Evidence and main risks |
|---|---|---|---|
| A. One session, conversation-driven dialog (today) | Yes | No | Verified baseline. Waits for the first method to end |
| B. A, with the stack set password first and an empty answer accepted | Yes | Yes: edit the PAM stack | Verified at the PAM level. The dialog cannot tell the user it works |
| C. A, with a shorter `pam_fprintd` timeout | Yes | Yes: edit the PAM stack | Documented by the module. Shorter fingerprint window |
| D. A third-party module that asks for both | Yes | Yes: install a module | Not examined |
| E. A second session while the first holds the reader | Yes | No | Promising at the PAM level, source for cookies, not end to end. One counted failure per race, which can lock the account. Fingerprint and password only |
| F. Pre-typing the password during the fingerprint wait | Yes | No | The text is read by whichever prompt comes next. Rejected |

**Option F.** The queued text goes to whatever prompt appears next. A security
key PIN prompt could receive a password. Rejected.

## Decision

1. **Keep the single-session Polkit implementation unchanged as the baseline
   (option A).** It stays the default and the fallback for every method and
   every stack.
2. **Make option E the first candidate for concurrent methods, as an isolated
   backend for fingerprint and password that is off by default.** It is an
   experiment. It is not built in this change.
3. **Define the opt-in boundary.** The backend, and the "Use password" action
   that starts it, exist only when the user has turned on a separate,
   explicit experimental setting. The setting is off by default and is
   documented with the lockout implications of
   [Failure accounting on both winner paths](#failure-accounting-on-both-winner-paths).
   Showing or clicking an action is not an opt-in. With the setting off, the
   dialog is the baseline and no second session can start.
4. **With the setting on, start the second session only when the user chooses
   the action.** The action is shown while the first session is judged to be
   waiting on the fingerprint reader. The judgment comes from
   `pam_method.rs`, a guess from message text, and is only a presentation hint
   inside this mode. It never decides success and never starts a session by
   itself. Starting the session on the user's action, not at the start, avoids
   the extra session, and its counted failure, in every request where
   fingerprint succeeds alone.
5. **Document the settings an administrator can change (options B and C).**
   `docs/polkit.md` explains password first with an empty answer, and
   `pam_fprintd` `timeout=` and `max-tries=`, with the Arch Wiki caution about
   fingerprint-only stacks. It does not recommend `nullok`: the experiment
   showed it is not needed, and it permits blank passwords.
6. **Define the attempt model now and build it with the first second attempt.**
   [Attempt model](#attempt-model) applies to one attempt now and to several
   later.
7. **Do not offer or start methods from message text alone or from reading PAM
   files.** `pam_method.rs` keeps its role of choosing a label. Inside the
   experimental mode of decision 3, it also decides whether to show the
   action. It never starts anything on its own.
8. **Use the harness for what it can validate, and manual tests for the
   rest.** The harness is for the agent, session isolation, real `pkexec`
   requests and, once an experimental backend exists, two sessions for one
   cookie. A generic two-session test does not establish hardware or lockout
   properties. Those are covered by the gates below.

What users get from this ADR: nothing changes unless they turn on the
experimental setting. The documentation explains how to get password first.

### Acceptance gates

Every gate must be met, and recorded in a new ADR or in this one, before the
experimental backend is called safe, and before it can be enabled for users
without the separate setting.

1. **Two sessions for one cookie, through the socket-activated helper and
   `polkitd`.** Run with a real `pkexec` request in the harness. Test both
   winner orders, cancellation of the loser, late callbacks (`completed` after
   cancel, a late `FAILURE`), and that the request completes once. Harness
   with a test PAM stack.
2. **The `pam_faillock` tally measured through the real helper** for each
   path in the table above, in socket mode and in setuid mode, with the default
   `deny = 3`. The target is no failure recorded by a successful race. If that
   cannot be met, the backend stays an experiment with the risk documented.
   Harness with a test PAM stack for the counting; the real stack for the final
   check.
3. **The helper's sandbox permits the reader.** With `PrivateDevices=yes`, check
   that `pam_fprintd` claims and uses the reader through the helper, without
   changing the sandbox. Needs the machine's reader; manual.
4. **A real fingerprint success while the second session is open**, and a real
   cancellation of the fingerprint session when the password wins. Needs a
   person at a machine with a reader; manual.
5. **No change to the baseline.** The tests of the single-session flow pass
   unchanged, and nothing runs with the setting off.
6. **Scope.** No other module is added without its own evidence of device
   ownership and control flags.

## Attempt model

This specification covers the cancellation, race and secret rules that
issue #14 asks for. It applies to one attempt now and to several later.

* **Attempt.** One conversation with one authentication backend. It has an
  identifier, a method (`prompt::Method`), a state and at most one pending
  input prompt. It owns its secret input.
* **Backend.** For the Polkit provider, a backend is a `PolkitAgentSession`
  running the `polkit-1` stack. A backend says which methods it can offer. The
  baseline Polkit backend offers one attempt whose method is whatever the stack
  asks for. The option E backend, if built, adds a second attempt on the same
  cookie that the user starts with the "Use password" action. It is a separate
  backend, off by default, so the baseline is unchanged.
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
  would remove the failures that abandoned conversations record, which is the
  main cost of option E, and so make it safer to enable by default.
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

* **Several sessions on `polkit-1` presented in general as several
  independent methods.** They run one stack several times and compete for the
  same modules and devices. Option E is a narrower use that depends on one
  module's behaviour and is limited to fingerprint and password.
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
* The best route to concurrent fingerprint and password is option E. It works
  at the PAM level and has a lockout cost. It needs an experimental backend, a
  measurement through the real helper and a manual test with a reader before
  anything is enabled for users.
* The documentation takes on the work of explaining stack options that
  differ by distribution and module. It must say where it was not tested.
* The attempt model is specified, so a later backend (option E after
  measurement, or a Polkit feature) adds code without changing the window.
* The wait for fingerprint timeout remains the default experience on
  fingerprint-first stacks.

## Open questions

The end-to-end checks of option E are acceptance gates in
[Decision](#acceptance-gates), not open questions. What remains open:

* Can the failures that an abandoned conversation records be avoided without a
  change to Polkit? Not found. The agent does not choose between the socket and
  the setuid helper.
* Does `pam-fprint-grosshack` work with the Polkit helper? Not examined.
* How should the dialog behave when the second session's first message is not
  a password prompt, for example because the first session had not yet claimed
  the reader? Not decided.
* How does GDM resolve two stacks that succeed together? Not examined.
* Do U2F, FIDO2 and smart card modules support any concurrent arrangement?
  Not examined. Nothing in this record applies to them.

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
* [`pam_unix(8)`](https://man.archlinux.org/man/pam_unix.8)
* [`polkitbackendinteractiveauthority.c`](https://github.com/polkit-org/polkit/blob/d19a62d5f94add1beb325fe29e5fba4fb5e9f126/src/polkitbackend/polkitbackendinteractiveauthority.c)
* [Polkit issue 136: custom PAM service](https://github.com/polkit-org/polkit/issues/136)
* [Polkit issue 650: password waits for fprintd timeout](https://github.com/polkit-org/polkit/issues/650)
* [Polkit issue 713: cancel counted as failed login](https://github.com/polkit-org/polkit/issues/713)
  and [pull request 719](https://github.com/polkit-org/polkit/pull/719)
* [Polkit pull request 626: relax device access](https://github.com/polkit-org/polkit/pull/626)
* [GDM `gdm-session.c`, `gdm-session.xml` and `data/pam-arch/`](https://gitlab.gnome.org/GNOME/gdm/-/tree/678b082276f6a6921c1a83299ebfd8be72b9807e)
* [Polkit authentication agents](https://www.freedesktop.org/software/polkit/docs/latest/polkit-agents.html)
  and [`PolkitAgentSession`](https://www.freedesktop.org/software/polkit/docs/latest/PolkitAgentSession.html)
