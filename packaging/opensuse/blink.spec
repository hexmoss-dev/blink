%global app_id org.hexmoss.Blink

Name:           blink
Version:        0.12.2
Release:        0
Summary:        Edit Markdown with a live preview

# Own crate: GPL-3.0-or-later; bundled KaTeX math fonts: OFL-1.1; statically linked crate licenses included.
License:        (0BSD OR Apache-2.0 OR MIT) AND Apache-2.0 AND (Apache-2.0 OR Apache-2.0 WITH LLVM-exception OR MIT) AND (Apache-2.0 OR BSD-2-Clause OR MIT) AND (Apache-2.0 OR BSD-3-Clause) AND (Apache-2.0 OR GPL-2.0-only) AND (Apache-2.0 OR MIT) AND (Apache-2.0 OR MIT OR Zlib) AND BSD-2-Clause AND BSD-3-Clause AND GPL-3.0-or-later AND ISC AND MIT AND (MIT OR Unlicense) AND OFL-1.1 AND Unicode-3.0 AND Zlib
URL:            https://github.com/hexmoss-dev/blink
Source0:        %{url}/archive/refs/tags/v%{version}.tar.gz#/%{name}-%{version}.tar.gz
# Offline vendored crate sources produced for each tagged release.
Source1:        %{url}/releases/download/v%{version}/%{name}-%{version}-vendor.tar.xz

# Matches the architectures supported by the meridian runtime packages.
ExclusiveArch:  x86_64 aarch64 riscv64

BuildRequires:  AppStream
BuildRequires:  cargo
BuildRequires:  desktop-file-utils
BuildRequires:  gcc
BuildRequires:  hicolor-icon-theme
BuildRequires:  memory-constraints
BuildRequires:  rust >= 1.95
BuildRequires:  pkgconfig(cairo)
BuildRequires:  pkgconfig(cairo-gobject)
BuildRequires:  pkgconfig(fontconfig)
BuildRequires:  pkgconfig(pangocairo)
BuildRequires:  pkgconfig(wayland-client)
BuildRequires:  pkgconfig(xkbcommon)

# Blink runs in a Meridian session; ash loads libvulkan.so.1 dynamically at run time.
Requires:       meridian
Requires:       meridian-picture-loader
Requires:       libvulkan.so.1()(64bit)
Requires:       hicolor-icon-theme >= 0.17

%description
Blink is the Markdown editor of the Meridian desktop, written in Rust. It shows
a document as source, as rendered text, or both side by side, in tabs, with
find and replace, a collapsible folder sidebar, focus mode, and exports to
standalone HTML and PDF.

The live preview renders tables, interactive task lists, footnotes, callout
alerts, emoji shortcodes, collapsible details, typeset KaTeX math, local images
from the document's folder, and syntax-highlighted code blocks. Unsaved work is
autosaved safely, backed up for crash recovery, and never written over changes
made on disk by another program.

%prep
%autosetup -n %{name}-%{version} -b 1
# Upstream crates occasionally ship executable source files whose #![...]
# attributes trip brp-mangle-shebangs when copied into debugsource.
find vendor -type f \( -name '*.rs' -o -name '*.c' -o -name '*.h' \) -perm /111 -exec chmod -x {} +
cp -p vendor/ratex-katex-fonts-*/fonts/OFL.txt KaTeX-OFL.txt

%build
# Limit concurrent thin-LTO debuginfo=1 rustc links by available worker memory.
%limit_build -m 6144
export CARGO_BUILD_JOBS="%{_smp_build_ncpus}"
export CARGO_HOME="$PWD/.cargo-home"
export LIBEXECDIR="%{_libexecdir}"
# Undo -flto=auto from optflags so C archives built by cc-rs link cleanly with rustc.
export CFLAGS="%{optflags} -fno-lto"
export CXXFLAGS="%{optflags} -fno-lto"
# Line-table debuginfo preserves -debuginfo/-debugsource packages with half the link memory.
export RUSTFLAGS="-C debuginfo=1 -C strip=none -C link-arg=-Wl,-z,relro,-z,now"
%if 0%{?_cargo_target_dir:1}
export CARGO_TARGET_DIR="%{_cargo_target_dir}"
%endif
cargo build --release --offline --locked

%install
%if 0%{?_cargo_target_dir:1}
target="%{_cargo_target_dir}/release"
%else
target="target/release"
%endif
install -Dpm 0755 "$target/blink" %{buildroot}%{_bindir}/blink

install -Dpm 0644 data/%{app_id}.desktop \
  %{buildroot}%{_datadir}/applications/%{app_id}.desktop
install -Dpm 0644 data/%{app_id}.metainfo.xml \
  %{buildroot}%{_datadir}/metainfo/%{app_id}.metainfo.xml
install -Dpm 0644 data/icons/hicolor/scalable/apps/%{app_id}.svg \
  %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/%{app_id}.svg
install -Dpm 0644 data/icons/hicolor/symbolic/apps/%{app_id}-symbolic.svg \
  %{buildroot}%{_datadir}/icons/hicolor/symbolic/apps/%{app_id}-symbolic.svg

# English strings are compiled in; tag runtime Fluent catalogs with %%lang.
: > %{name}.lang
for catalog in locale/*/blink.ftl; do
  lang=$(basename "$(dirname "$catalog")")
  [ "$lang" = "en-US" ] && continue
  rpm_lang="${lang//-/_}"
  install -Dpm 0644 "$catalog" "%{buildroot}%{_datadir}/locale/${lang}/blink.ftl"
  echo "%%lang(${rpm_lang}) %{_datadir}/locale/${lang}/blink.ftl" >> %{name}.lang
done
sort -u -o %{name}.lang %{name}.lang

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/%{app_id}.desktop
appstreamcli validate --no-net %{buildroot}%{_datadir}/metainfo/%{app_id}.metainfo.xml
test -x %{buildroot}%{_bindir}/blink

%files -f %{name}.lang
%license LICENSE
%license KaTeX-OFL.txt
%doc README.md docs
%{_bindir}/blink
%{_datadir}/applications/%{app_id}.desktop
%{_datadir}/metainfo/%{app_id}.metainfo.xml
%{_datadir}/icons/hicolor/scalable/apps/%{app_id}.svg
%{_datadir}/icons/hicolor/symbolic/apps/%{app_id}-symbolic.svg

%changelog
* Fri Jan 01 2027 sachesi <xsachesi@pm.me> - 0.12.2-0
- Build against meridian-toolkit, meridian-desktop, meridian-loop, and meridian-i18n 0.12.1
- Add openSUSE OBS and Arch AUR packaging

* Thu Dec 31 2026 sachesi <xsachesi@pm.me> - 0.12.1-0
- Package blink 0.12.1 for openSUSE OBS
