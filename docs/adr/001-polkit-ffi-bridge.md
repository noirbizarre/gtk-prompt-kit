# ADR-001: Bind libpolkit-agent-1 with our own FFI bridge

## Status

Accepted

## Context

GTK Prompt Kit must register as a Polkit authentication agent through the
supported `libpolkit-agent-1` API: a `PolkitAgentListener` subclass plus
`PolkitAgentSession` for the PAM conversation (issue #12).

The user interface uses `libadwaita` 0.9, which re-exports `gtk4` 0.11 and
`glib` 0.22. The Rust bindings for Polkit that were found on crates.io on
2026-12-20 do not match that glib:

| Crate | Last published | Depends on |
|---|---|---|
| `polkit-agent`, `polkit` 0.19 | 2024-03 | glib 0.19 |
| `polkit-agent-rs`, `polkit-rs` 0.3.0 | 2025-05 | glib 0.20 |
| `zbus-polkit-agent`, `polkit-agentd`, `badged` | 2026 | Reimplement the Polkit D-Bus protocol or run as a separate daemon |

Using the first two would load two glib binding ecosystems in one process,
which has two consequences: GObject types of one are not accepted by the other,
and two sets of type registrations coexist. The last group is ruled out by
the issue: it forbids a hand-written Polkit D-Bus protocol and a second daemon.

## Decision

Declare the needed symbols ourselves against the glib that libadwaita
re-exports, in `src/providers/polkit/ffi.rs` and `listener.rs`.

* `build.rs` finds `polkit-agent-1` through `pkg-config` and stops with the
  Arch, Debian and Fedora package names when it is missing.
* These two files are the only ones allowed to use `unsafe`. The crate sets
  `#![deny(unsafe_code)]` and `tests/unsafe_is_confined.rs` fails if `unsafe`
  appears anywhere else.
* The `PolkitAgentListener` subclass uses glib's subclassing API. Only the
  class struct and its two virtual methods are declared by hand.
* Each native request is completed through one `GTask`. `Completion` consumes
  itself when it completes and completes as failed when dropped, so the
  callback runs exactly once.
* Everything above the bridge sees owned Rust values and traits, so the state
  machine is tested without a Polkit daemon.

## Consequences

* We maintain about 350 lines of FFI. A change to the layout of
  `PolkitAgentListenerClass` in Polkit would need an update here; the struct
  has been stable, with reserved padding, since Polkit 0.105.
* No second glib is loaded, and the bridge follows the glib version of the UI.
* If a maintained binding on glib 0.22 appears, the bridge can be replaced
  without touching the provider, because it is behind `Handler`,
  `SessionFactory` and `Session`.
