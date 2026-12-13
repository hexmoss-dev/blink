# Installing

## Build dependencies

Building Blink requires Rust 1.95 or newer, `just`, `gcc`, and development headers for `cairo`, `pangocairo`, `fontconfig`, `wayland-client`, and `xkbcommon`. On Fedora:

```bash
sudo dnf install rust cargo just gcc cairo-devel pango-devel fontconfig-devel wayland-devel libxkbcommon-devel
```

`just check` also uses `desktop-file-validate` and `appstreamcli`.

## Build

```bash
just build          # release
just build-debug
just check          # rustfmt, clippy, desktop file, and metainfo validation
just run notes.md   # debug build, uninstalled
```

English strings are compiled into the binary; additional Fluent translations load from `locale/<language>/blink.ftl` under `XDG_DATA_DIRS`. `just run` prepends the repository root to `XDG_DATA_DIRS` so translations resolve without installing.

## Install

```bash
sudo just install
just prefix=$HOME/.local build install
DESTDIR=/tmp/stage just install
```

`install` copies what `just build` produced; it never builds. The default prefix is `/usr/local`. It installs the binary in `bin`, and the desktop entry, metainfo, icons, and Fluent catalogs under `share`, then refreshes the desktop and icon caches. With `DESTDIR` set, cache updates are skipped so the package manager's triggers handle them.

## Removing

```bash
sudo just uninstall
```

User settings remain in `~/.config/blink/settings.toml`, and crash-recovery backups, if any, remain in `~/.local/state/blink`.
