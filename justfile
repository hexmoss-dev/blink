# Blink build and install tasks.
#
# `build` needs cargo; `install` only copies what is already in target/release,
# so the two can run as different users sharing this directory.
#
#   just build
#   sudo just install              (prefix /usr/local)
#   just prefix=$HOME/.local build install
#   just set-default               (once, per user)

set shell := ["bash", "-euo", "pipefail", "-c"]

app_id := "io.github.meridian_de.blink"
crate := "blink"
prefix := env("PREFIX", "/usr/local")
destdir := env("DESTDIR", "")
bindir := destdir + prefix + "/bin"
datadir := destdir + prefix + "/share"
release := "target/release"
mime_types := `sed -n 's/^MimeType=//p' data/io.github.meridian_de.blink.desktop | tr ';' ' '`
# English is built in; each other language is read from the data folders.
translations := `(ls locale/*/blink.ftl | grep -v /en-US/ || true) | paste -sd' ' -`

default:
    @just --list

# Release build.
build:
    cargo build --release --locked

# Debug build.
build-debug:
    cargo build --locked

# Run the debug build uninstalled with translations from locale/: just run [PATH]
run *args: build-debug
    XDG_DATA_DIRS="$PWD:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}" target/debug/{{crate}} {{args}}

# Formatting, clippy, desktop entry, and metainfo validation.
check:
    cargo fmt --check
    cargo clippy --all-targets --locked -- -D warnings
    desktop-file-validate data/{{app_id}}.desktop
    appstreamcli validate --no-net --pedantic data/{{app_id}}.metainfo.xml

# Unit and integration tests.
test:
    cargo test --locked

# Advisories, licenses, and sources of dependencies.
deny:
    cargo deny check

# Install the release build. Does not build: run `just build` first.
install:
    @test -x {{release}}/{{crate}} || { echo "error: {{release}}/{{crate}} missing; run 'just build' first" >&2; exit 1; }
    install -Dm755 {{release}}/{{crate}} "{{bindir}}/{{crate}}"
    install -Dm644 data/{{app_id}}.desktop "{{datadir}}/applications/{{app_id}}.desktop"
    install -Dm644 data/{{app_id}}.metainfo.xml "{{datadir}}/metainfo/{{app_id}}.metainfo.xml"
    install -Dm644 data/icons/hicolor/scalable/apps/{{app_id}}.svg "{{datadir}}/icons/hicolor/scalable/apps/{{app_id}}.svg"
    install -Dm644 data/icons/hicolor/symbolic/apps/{{app_id}}-symbolic.svg "{{datadir}}/icons/hicolor/symbolic/apps/{{app_id}}-symbolic.svg"
    for file in {{translations}}; do install -Dm644 "$file" "{{datadir}}/$file"; done
    # A staged install (DESTDIR) leaves cache updates to the package manager's triggers.
    [ -n "{{destdir}}" ] || update-desktop-database -q "{{datadir}}/applications" || true
    [ -n "{{destdir}}" ] || gtk4-update-icon-cache -qtf "{{datadir}}/icons/hicolor" || gtk-update-icon-cache -qtf "{{datadir}}/icons/hicolor" || true
    @echo "installed to {{prefix}}"

# Remove what install put in place, with the same prefix.
uninstall:
    rm -f "{{bindir}}/{{crate}}"
    rm -f "{{datadir}}/applications/{{app_id}}.desktop" "{{datadir}}/applications/io.github.sachesi.blink.desktop" "{{datadir}}/metainfo/{{app_id}}.metainfo.xml" "{{datadir}}/metainfo/io.github.sachesi.blink.metainfo.xml"
    rm -f "{{datadir}}/icons/hicolor/scalable/apps/{{app_id}}.svg" "{{datadir}}/icons/hicolor/symbolic/apps/{{app_id}}-symbolic.svg"
    for file in {{translations}}; do rm -f "{{datadir}}/$file"; done
    update-desktop-database -q "{{datadir}}/applications" || true
    gtk4-update-icon-cache -qtf "{{datadir}}/icons/hicolor" || gtk-update-icon-cache -qtf "{{datadir}}/icons/hicolor" || true

# Make Blink the default Markdown editor for the current user.
set-default:
    xdg-mime default {{app_id}}.desktop {{mime_types}}
    @echo "text/markdown -> $(xdg-mime query default text/markdown)"

# Remove build artifacts.
clean:
    cargo clean
