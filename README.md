# Blink

Blink is the Markdown editor of the Meridian desktop, written in Rust on `meridian-toolkit`. It shows a document as source, as rendered text, or both side by side: existing files open in Preview mode by default, while new untitled documents start in Split mode. Unsaved work stays safe: a file saves as you type, unsaved changes back up for recovery after a crash, and a change another program made to the file is never overwritten without asking.

![Blink showing Markdown source beside a live rendered preview with alerts and task lists](data/screenshots/split-view.png)

The preview renders tables, interactive task lists whose boxes toggle the source, footnotes, callout alerts, emoji shortcodes, collapsible details, typeset KaTeX math, syntax-highlighted code blocks, and images from the document's own folder. Find works in both the source and the rendered preview, and replace works in the source. Documents open in tabs that can move into separate windows, or each in its own window when preferred. Opening a folder lists its Markdown files recursively in a collapsible sidebar with filename search. Focus mode fills the screen with just the document, and documents export to standalone HTML or PDF.

## Packages

Fedora 44, 45, and Rawhide, from the Copr project
[sachesi/meridian](https://copr.fedorainfracloud.org/coprs/sachesi/meridian/):

```bash
sudo dnf copr enable sachesi/meridian
sudo dnf install blink
```

openSUSE Tumbleweed and Slowroll, from the OBS project
[home:sachesi:meridian](https://build.opensuse.org/project/show/home:sachesi:meridian)
(replace `openSUSE_Tumbleweed` with `openSUSE_Slowroll` for Slowroll, or
`openSUSE_Factory_ARM` on aarch64):

```bash
sudo zypper addrepo https://download.opensuse.org/repositories/home:/sachesi:/meridian/openSUSE_Tumbleweed/home:sachesi:meridian.repo
sudo zypper refresh
sudo zypper install blink
```

Arch Linux, from the AUR package
[meridian-blink](https://aur.archlinux.org/packages/meridian-blink):

```bash
git clone https://aur.archlinux.org/meridian-blink.git
cd meridian-blink
makepkg -si
```

Vendored source archives and checksums are attached to each
[release](https://github.com/hexmoss-dev/blink/releases).

## Building and installing

```bash
just build
sudo just install        # or: just prefix=$HOME/.local build install
```

Building requires Rust 1.95 or newer, `just`, `gcc`, and development packages for `cairo`, `pangocairo`, `fontconfig`, `wayland-client`, and `xkbcommon`. Details, prefixes, and removal are in [docs/installing.md](docs/installing.md).

## Documentation

- [Installing](docs/installing.md)
- [Using Blink](docs/usage.md), with keyboard shortcuts and settings
- [Contributing](CONTRIBUTING.md) and [reporting a vulnerability](SECURITY.md)

The interface is available in English, Russian, and Ukrainian.

GPL-3.0-or-later.
