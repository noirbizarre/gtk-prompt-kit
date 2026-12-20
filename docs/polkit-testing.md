# Test real Polkit requests

The standalone examples (`cargo run --example polkit-authentication`) show the
screens with sample data. The harness described here goes through Polkit: it
runs a development build of `gtk-prompt-kit` as an authentication agent, then
triggers a real `pkexec` request and lets you answer the real dialog. It does
not stop, unregister or replace the agent of your desktop session, and it needs
no virtual machine.

## Run it

```bash
mise run test:polkit:check      # reports missing prerequisites and how to fix them
mise run test:polkit            # all scenarios
mise run test:polkit:session    # only the isolation check
mise run test:polkit:password   # only the pkexec and password dialog
mise run test:polkit:clean      # only after an interrupted run
```

Run these from a terminal inside your Wayland desktop session. Each run asks
for your `sudo` password once, to open the test session. A nested compositor
window opens on your desktop and hosts the dialog. In the `password` scenario,
type your own password into that dialog, or cancel it to view the failure path.
Your password is typed into the dialog only: the harness never reads or logs it.

Prerequisites: a nested-capable Wayland compositor, `polkit` (`pkexec`),
`sudo` and `runuser` (from util-linux). `mise run test:polkit:check` verifies
them.

## Choose the compositor

Nothing requires Hyprland. The harness uses the first of `Hyprland`, `sway`,
`labwc`, `weston` and `cage` found on `PATH`. Each starts with an empty
configuration, so none of your autostart entries run, and on the Wayland
backend, so none takes over a GPU or seat. Override the choice:

```bash
GPK_COMPOSITOR=sway mise run test:polkit:session
GPK_COMPOSITOR_CMD='niri' mise run test:polkit:session
```

`GPK_COMPOSITOR_CMD` runs any command instead. It starts with `WAYLAND_DISPLAY`
set to your desktop's socket and must create a new Wayland socket in
`$XDG_RUNTIME_DIR`. The harness detects readiness from that new socket. Use an
empty or dedicated configuration in the command, not your own.

## What the harness does

1. `scripts/polkit-harness run` records the primary session identifier and the
   Polkit agents running in it.
2. It runs `runuser -u <you>` through `sudo`, with `XDG_SESSION_TYPE`,
   `XDG_SESSION_CLASS` and `XDG_SESSION_DESKTOP` set. `runuser` opens a PAM
   session with its stock `runuser` service, which includes `system-login` and
   so `pam_systemd`. That module registers a new logind session. `runuser` then
   runs the test as your user inside that session, and closes the session when
   it ends.
3. In the new session the harness refuses to continue when its session
   identifier equals the primary one. It prints the session properties
   (type, class, seat, leader, state).
4. It starts the nested compositor with a minimal configuration, waits for the new
   Wayland socket, then starts `target/debug/gtk-prompt-kit` against it.
5. It checks that the agent process belongs to the test session's systemd scope.
6. The `password` scenario runs `pkexec /usr/bin/id` and expects `uid=0`.
7. On every exit path the agent is stopped first, then the compositor, then
   `runuser` closes the PAM session. The harness reports whether logind released
   the session, and whether the other Polkit agents of your session are the same
   processes as before.

## The privileged step

The only privileged operation is the `sudo` that starts `runuser`. The harness
installs nothing and changes no PAM, Polkit or systemd configuration: it uses
the `runuser` PAM service that util-linux ships. The test commands run as your
own user; root is needed only because logind accepts session creation from root.

## Why a nested compositor is not enough

Polkit registers an agent for a login session, not for a compositor. The
`gtk-prompt-kit` agent asks Polkit for the session of its own process
(`polkit_unix_session_new_for_process_sync`). A nested compositor started from
your desktop belongs to the same logind session as the desktop, so a second
agent started there reports `gtk_prompt_kit::polkit::agent_conflict` when your
session already has one.

A new logind session can only be created by privileged code: `pam_systemd`
calls the `CreateSession` method of `org.freedesktop.login1.Manager`, and
logind accepts that call from root only. The harness therefore goes through PAM
and `sudo` instead of calling logind from an unprivileged process. `runuser`
holds root only while it opens the session and drops to your user before it
runs the test command.

## Session properties

The harness sets these as environment variables of the `runuser` process. `pam_systemd` reads them when it opens the session:

| Property | Value | Reason |
|---|---|---|
| Type | `wayland` | The session hosts a Wayland client. |
| Class | `user` | A regular interactive session. |
| Desktop | `gtk-prompt-kit-test` | Marks the session in `loginctl` output. |
| Seat | none | The nested window does not own a seat. |

Whether logind and Polkit accept a seatless `wayland` session is checked at run
time: the harness prints the properties logind reports, and the `session`
scenario fails when the agent cannot register.

## `RegisterAuthenticationAgentWithOptions` and the `fallback` option

Polkit documents the `fallback` option of this method as: when it is true, the
agent "will only be used as a fallback, e.g. if another agent (without the
fallback option set TRUE) is available, it will be used instead".

For the harness this means a fallback registration in the primary session would
never receive requests while your desktop agent is registered. It does not
create isolation, so the harness does not use it. It would help only the
opposite case: a production agent that should yield to another one.

## Source of this information

- [systemd-logind D-Bus API](https://www.freedesktop.org/software/systemd/man/latest/org.freedesktop.login1.html)
- [pam_systemd](https://www.freedesktop.org/software/systemd/man/latest/pam_systemd.html)
- [Polkit Authority interface](https://www.freedesktop.org/software/polkit/docs/latest/eggdbus-interface-org.freedesktop.PolicyKit1.Authority.html)
- [runuser](https://man.archlinux.org/man/runuser.1)

## Verification status

The shell script passes `mise run lint:shell`.

Run on 2026-12-20 with Hyprland as the nested compositor:

- The `session` scenario passed. logind accepted a session with no seat and
  these properties: `Type=wayland`, `Class=user`, `Seat=` (none),
  `Remote=no`, `Active=yes`, `State=active`. `runuser` and its stock PAM
  service were enough: the `XDG_SESSION_*` variables reached `pam_systemd`.
- The `password` scenario passed: `pkexec /usr/bin/id` ran as root after the
  tester authenticated. Typing a password, cancelling and a wrong password
  have not been tried.
- After each run logind released the test session and the primary session's
  agents were the same processes.
- The dialog needed a window rule on the tester's desktop to float the nested
  window (class `aquamarine`). Hyprland's scale is set to 1 in the nested
  configuration so the dialog fits.
- The compositors other than Hyprland have not been run.
