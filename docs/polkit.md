# Polkit authentication agent

`gtk-prompt-kit` registers as the Polkit authentication agent of your login
session. When a program such as `pkexec` asks for authorization, you see a
native GTK4 and Libadwaita dialog.

## Install the runtime libraries

On Arch Linux: `polkit`, `gtk4` and `libadwaita`. To build from source, the
`polkit` package also provides the development files that `build.rs` looks for
through `pkg-config`.

## Start it in Hyprland

Add this line to `hyprland.conf`:

```ini
exec-once = gtk-prompt-kit
```

The package does not install an XDG autostart entry. An entry would start a
second agent in GNOME sessions, where GNOME Shell already has one.

Only one agent can serve a session. If another agent is registered (for
example `polkit-gnome` or `hyprpolkitagent`), `gtk-prompt-kit` prints
`gtk_prompt_kit::polkit::agent_conflict`, does not replace the other agent and
exits with a failure. Stop the other agent first.

When you stop `gtk-prompt-kit` with `SIGINT` or `SIGTERM`, it answers any open
request as cancelled and unregisters the agent.

## What the dialog shows

* The message from Polkit and the heading "Authentication Required".
* **Requested by**: the application, when a desktop entry matches the process.
  Otherwise "Unknown application" with a generic icon.
* **Authenticating as**: the account, with its avatar when one exists. This is
  separate from the requesting application. If Polkit offers several accounts,
  you choose one before authentication starts.
* **Details**: the action identifier, the Polkit details and what could be read
  about the process (program, parent chain, working directory, terminal). This
  is information from the requesting program and from `/proc`. It is not proof
  of who is asking. Command-line arguments and environment variables are never
  read.
* The password field when PAM asks for input, masked or visible as PAM says.
  After a failed attempt the field shakes, shows "Sorry, that didn't work" and
  a new attempt starts.

## Fingerprint

Fingerprint authentication is carried out by `pam_fprintd` through Polkit's
helper. `gtk-prompt-kit` neither talks to `fprintd` nor implements PAM.

* The dialog shows "Waiting for fingerprint…" with a slow pulse when a PAM
  message mentions a fingerprint. Polkit does not report the method, so this
  comes from matching the message text (`pam_method.rs`). The match is a guess:
  it only changes the label and animation, and authentication never depends on
  it. Other wording gives the generic "Authenticating…" state.
* The password field appears when PAM asks for a password. PAM does not ask
  while the reader is waiting, so a password cannot be typed in advance. It
  appears after the fingerprint attempt fails, times out or the reader is
  missing, as set in the PAM stack.

Polkit's helper runs one PAM service, `polkit-1`, one module after another, so
the dialog cannot list fingerprint, password and security key at the start.
What the existing Polkit allows, what an administrator can change in the PAM
stack, and the design for later are in
[ADR-002](adr/002-authentication-methods-with-existing-polkit.md).

### Shorten the wait for the fingerprint attempt

`gtk-prompt-kit` does not change PAM configuration. If your stack asks for a
fingerprint first, you can change `/etc/pam.d/polkit-1` yourself. These
options come from the
[`pam_fprintd(8)`](https://man.archlinux.org/man/pam_fprintd.8.en) manual page
and the [Arch Wiki](https://wiki.archlinux.org/title/Fprint). The empty-password order was
checked against a private PAM stack with `pam_fprintd`, not through
`gtk-prompt-kit`.

* Add `timeout=` or `max-tries=` to the `pam_fprintd.so` line to shorten how
  long the fingerprint attempt blocks the password prompt.
* Put `pam_unix.so try_first_pass likeauth` as `sufficient` before
  `pam_fprintd.so`. The password prompt then appears first, and an empty
  password moves on to the fingerprint attempt. The dialog sends an empty
  answer to PAM without checking it. Do not add `nullok` for this: it is not
  needed, and it allows accounts with a blank password.
* Do not make fingerprint the only factor for Polkit. The Arch Wiki warns that
  a background process can then request authorization without prompting you
  (CVE-2024-37408).

### Arch Linux: the helper's sandbox

Arch may run `polkit-agent-helper-1` from the socket-activated
`polkit-agent-helper@.service`. Its sandbox can block access to the
fingerprint reader. `gtk-prompt-kit` does not change that service and no
override is installed. Whether the sandbox blocks your reader is **not yet
verified** (see the checklist below). If it does, create a drop-in for that
one service that allows only the access the PAM module needs, and review it
yourself.

## Preview the screens without a Polkit request

Each screen has an example that opens the production window with sample data:

```bash
cargo run --example polkit-authentication [-- <scenario>]
cargo run --example polkit-fingerprint [-- <scenario>]
cargo run --example secret-prompt
```

| Example | Scenarios |
|---|---|
| `polkit-authentication` | `password` (default), `visible-input`, `multiple-accounts`, `unknown-requester`, `wrong-password` |
| `polkit-fingerprint` | `fingerprint-waiting` (default), `fingerprint-fallback`, `fingerprint-unavailable` |
| `secret-prompt` | one scenario |

Type `wrong` as the password to see the failure feedback; any other text
succeeds. A new screen is complete when it follows GTK4 and Libadwaita
conventions, implements its states, reuses production widgets and has an
example that runs with `cargo run --example`.

To test real Polkit requests without disturbing your desktop's agent, see
[Test real Polkit requests](polkit-testing.md).

## Manual verification on Arch Linux and Hyprland

Automated tests cover the state machine with a fake native session. The steps
below need a real session. Status of each step as of 2026-12-28:

| # | Step | Status |
|---|---|---|
| 1 | Start `gtk-prompt-kit` from a Hyprland session. | Done |
| 2 | Run `pkexec /usr/bin/id`. | Done |
| 3 | Check the dialog, requester icon and name, identity selection, password flow, cancel and retry. | Done |
| 4 | Remove or hide requester metadata and check the neutral fallback and that authentication still works. | Done |
| 5 | Start a second request while the first is open and check that the first is unchanged. | Done |
| 6 | With `fprintd` enrolled: check the waiting animation, the password fallback and the unplugged-reader case. Check whether the helper sandbox blocks the reader. | Done, except the check of the helper sandbox. |
| 7 | Start while another agent runs. | Done from a shell: reports `agent_conflict` and exits with status 1. |
| 8 | Stop with `SIGTERM` and check that `pkcheck` no longer finds an agent. | Done |
| 9 | Check light and dark themes and keyboard-only use (Tab, Enter, Escape). | Done |
