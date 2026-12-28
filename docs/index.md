# gtk-prompt-kit

GTK4/Libadwaita prompts for Linux desktops

When a program such as `pkexec` needs authorization, you answer in a GTK4 and Libadwaita dialog.
`gtk-prompt-kit` is a single application designed to host several prompt providers.
Version 0.1 delivers one of them, the Polkit authentication agent.

## Features in 0.1

The Polkit authentication agent lets you:

- view the message from Polkit, the requesting application and the request details
- choose the account to authenticate as, when Polkit offers several
- enter a password, and try again after a failed attempt
- authenticate by fingerprint, when your PAM stack uses `pam_fprintd`

## Installation

On Arch Linux, install the runtime libraries, then the package:

```bash
sudo pacman -S polkit gtk4 libadwaita
paru -S gtk-prompt-kit-bin  # or your AUR helper of choice
```

Or download a binary for your platform from the
[latest release](https://github.com/noirbizarre/gtk-prompt-kit/releases/latest).
The binary needs Polkit, GTK 4.10 or later and Libadwaita 1.5 or later.

## Usage

Start the agent in your graphical session. In Hyprland, add this line to `hyprland.conf`:

```ini
exec-once = gtk-prompt-kit
```

Only one Polkit agent can serve a session, so stop any other agent first.
See [Polkit authentication agent](polkit.md) for details.

```bash
gtk-prompt-kit --help
```

## Planned providers

The following providers are future work. None of them is implemented, and they have no release date.

- SecretsD Secrets Prompt
- Secret Service
- systemd ask-password
- NetworkManager Secret Agent
- BlueZ agent
- GPG Pinentry
