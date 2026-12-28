# NixOS configuration map

This repository configures the ASUS TUF laptop. Start at `flake.nix`.
The flake target is `workstation`. The laptop calls itself `asus-tuf`.

- `flake.nix` defines the workstation, connects Home Manager, and exposes
  the Java/Kotlin, Rust, and C/C++ development shells.
- `flake.lock` records the exact versions of the flake inputs.
- `README.md` contains the original Arch migration instructions. Use
  `flake.nix` for the current target name and import list.

To apply the configuration when you intend to change the running system,
use the Fish command `nix-rebuild`. It runs
`sudo nixos-rebuild switch --flake ~/nixos-config#workstation`.

## System configuration

- `hosts/` contains the configuration for each machine.
  - `hosts/asus-tuf/` describes this laptop. `default.nix` selects the
    system modules and sets the hostname, locale, and timezone.
    `hardware-configuration.nix` describes disks, mounts, and early boot
    drivers. `flake.nix` imports both files. `preflight-hardware.nix`
    contains fake disk labels from the migration and is currently unused.
- `modules/` contains reusable pieces of system configuration.
  - `modules/core/` owns boot, accounts, NetworkManager and DNS, firewall
    and polkit, Nix settings, and `nix-ld` compatibility for some
    externally distributed Linux binaries.
  - `modules/desktop/` owns system-level desktop setup. Start here for
    X11/i3, LightDM, PipeWire, Bluetooth, or desktop file integration.
  - `modules/hardware/` owns NVIDIA drivers, ASUS laptop controls, TLP,
    ZRAM, and the bundled `tlp-profile` script.
  - `modules/packages/` owns system-wide package lists. `default.nix`
    pulls in terminal, desktop, development, networking, diagnostics,
    fonts, and extra terminal apps.
  - `modules/services/` owns Docker, OpenSSH, keyd, and v2rayN
    integration. The host imports Docker, SSH, and keyd. The flake
    imports v2rayN and `nmrs.nix`, which is currently empty.
- `fonts/` holds bundled font assets.
  - `fonts/fonts/` contains the actual `.ttf` and `.otf` files.
    `modules/packages/fonts.nix` installs them system-wide.

## User configuration

- `home/` contains per-user Home Manager configuration.
  - `home/amirgm/` is your profile. `default.nix` lists its active
    modules. Start here for Kitty, Git, Neovim, i3, themes, or
    user-only packages. `ssh.nix` is present but currently unimported.
  - `home/amirgm/dotfiles/` holds the source files deployed by Home
    Manager. Change the source here when the live file under `~/.config`
    is a Home Manager symlink. Check `dotfiles.nix`, `i3.nix`, and
    `theme.nix` to see where each source lands.
    - `bin/` holds the theme commands installed under `~/.local/bin`.
    - `fish/` holds interactive shell settings.
      - `fish/functions/` holds Fish commands for rebuilding, cleanup,
        VPN, Codex updates, and the prompt. Check `dotfiles.nix` for
        which function files are deployed.
    - `i3/` holds keybindings, window rules, and session startup.
      - `i3/themes/` holds the Mocha and Latte color definitions for i3.
    - `i3-theme/` holds the theme switcher's palette, scripts, and assets.
      - `i3-theme/modules/` holds the per-application theme scripts.
        - `dmenu/` applies colors to the launcher.
        - `firefox/` connects browser appearance to the system preference.
        - `gtk/` applies GTK colors and runs the X11 settings helper.
        - `i3/` selects the i3 palette and reloads i3.
        - `polybar/` selects the bar palette and refreshes Polybar.
        - `wallpaper/` applies the wallpaper on login or theme change.
      - `i3-theme/wallpapers/` holds the bundled Mocha and Latte images.
    - `picom/` holds compositor settings.
    - `polybar/` holds the status bar config and launcher.
      - `polybar/themes/` holds the Mocha and Latte bar palettes.

The theme switcher updates files in your home directory at runtime,
including the selected theme and the `current` palette symlinks.
The corresponding theme sources live in this repository.

## Development and migration

- `devshells/` holds temporary tool environments. From the repository
  root, use `nix develop .#java-kotlin`, `nix develop .#rust`, or
  `nix develop .#c-cpp`. Choose this directory when tools belong in a
  development shell rather than in every system session.
- `infra/` contains local development infrastructure.
  - `infra/docker/` holds the manually started Compose stack for
    PostgreSQL, Redis, and Vault. `compose.yaml` defines the containers.
    `vault.hcl` configures Vault. `.env.example` lists the expected
    settings for a local `.env`, which Git ignores.
- `manifests/` holds Arch package, Flatpak, font, and service inventories.
  Its six text files match the corresponding copies in `migration/`.
- `migration/` holds the Arch inventories, original package list, and
  notes about what was carried forward or left unresolved.
- `nixos/` contains `packages.nix`, an older package list outside the
  current import chain. Use `modules/packages/` for system-wide packages.

## Local state and tool directories

- `v2rayN/` is ignored by Git and holds local v2rayN runtime data.
  - `guiConfigs/` is for GUI configuration.
  - `guiLogs/` is for logs.
  - `binConfigs/` is for proxy-core configuration.
  - `bin/` has slots for proxy cores. `xray/` and `sing_box/` are for
    Xray and sing-box. The other slots are `v2fly/`, `v2fly_v5/`,
    `mihomo/`, `hysteria/`, `hysteria2/`, `naiveproxy/`, `tuic/`,
    `juicity/`, `brook/`, `overtls/`, `shadowquic/`, and `mieru/`.
    `modules/services/v2rayn.nix` deploys its managed core links
    through Home Manager under your user data directory.
- `.git/` is Git's internal storage. `objects/` stores repository
  contents and commits, `refs/` stores branch and tag pointers,
  `logs/` records reference changes, `hooks/` holds Git hooks, and
  `info/` holds local Git metadata.
- `.agents/`, `.codex/`, and `.aws/` are tool-specific directories
  outside the NixOS import chain. No subdirectories were visible.
- `result` is an ignored build-output symlink. It currently points
  to a Codex build in the Nix store.
