%global app_id org.hexmoss.Blink
# Line-table debuginfo preserves -debuginfo/-debugsource packages with half the link memory.
%global rustflags_debuginfo 1

Name:           blink
# The release workflow and Copr set Version to the tag they build.
Version:        0.12.2
Release:        1%{?dist}
Summary:        Edit Markdown with a live preview

# Own crate: GPL-3.0-or-later; bundled KaTeX math fonts: OFL-1.1.
# Statically linked dependency breakdown is installed in LICENSE.dependencies.
License:        (0BSD OR Apache-2.0 OR MIT) AND Apache-2.0 AND (Apache-2.0 OR Apache-2.0 WITH LLVM-exception OR MIT) AND (Apache-2.0 OR BSD-2-Clause OR MIT) AND (Apache-2.0 OR BSD-3-Clause) AND (Apache-2.0 OR GPL-2.0-only) AND (Apache-2.0 OR MIT) AND (Apache-2.0 OR MIT OR Zlib) AND BSD-2-Clause AND BSD-3-Clause AND GPL-3.0-or-later AND ISC AND MIT AND (MIT OR Unlicense) AND OFL-1.1 AND Unicode-3.0 AND Zlib
URL:            https://github.com/hexmoss-dev/blink
Source0:        %{url}/archive/refs/tags/v%{version}.tar.gz#/%{name}-%{version}.tar.gz
# Offline vendored crate sources produced for each tagged release.
Source1:        %{url}/releases/download/v%{version}/%{name}-%{version}-vendor.tar.xz

# Matches the architectures supported by the meridian runtime packages.
ExclusiveArch:  x86_64 aarch64 riscv64

BuildRequires:  appstream
BuildRequires:  cargo-rpm-macros >= 24
BuildRequires:  desktop-file-utils
BuildRequires:  gcc
BuildRequires:  rust >= 1.95
BuildRequires:  pkgconfig(cairo)
BuildRequires:  pkgconfig(cairo-gobject)
BuildRequires:  pkgconfig(fontconfig)
BuildRequires:  pkgconfig(pangocairo)
BuildRequires:  pkgconfig(wayland-client)
BuildRequires:  pkgconfig(xkbcommon)

# Blink runs in a Meridian session; ash loads libvulkan.so.1 dynamically at run time.
Requires:       meridian
Requires:       meridian-picture-loader%{?_isa}
Requires:       vulkan-loader%{?_isa}
Requires:       hicolor-icon-theme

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
%cargo_prep -v vendor
# Upstream crates occasionally ship executable source files whose #![...]
# attributes trip brp-mangle-shebangs when copied into debugsource.
find vendor -type f \( -name '*.rs' -o -name '*.c' -o -name '*.h' \) -perm /111 -exec chmod -x {} +

%build
%{cargo_build}

%cargo_license_summary
%{cargo_license} > LICENSE.dependencies
%cargo_vendor_manifest
chmod 0644 LICENSE.dependencies cargo-vendor.txt

%install
install -Dpm 0755 target/rpm/blink %{buildroot}%{_bindir}/blink

install -Dpm 0644 data/%{app_id}.desktop \
  %{buildroot}%{_datadir}/applications/%{app_id}.desktop
install -Dpm 0644 data/%{app_id}.metainfo.xml \
  %{buildroot}%{_metainfodir}/%{app_id}.metainfo.xml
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
# Clear inherited setgid or default ACL bits on staged directories.
find %{buildroot} -type d -exec chmod 00755 {} +

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/%{app_id}.desktop
appstreamcli validate --no-net --pedantic %{buildroot}%{_metainfodir}/%{app_id}.metainfo.xml
test -x %{buildroot}%{_bindir}/blink

%files -f %{name}.lang
%license LICENSE
%license LICENSE.dependencies
%license cargo-vendor.txt
%doc README.md docs
%{_bindir}/blink
%{_datadir}/applications/%{app_id}.desktop
%{_metainfodir}/%{app_id}.metainfo.xml
%{_datadir}/icons/hicolor/scalable/apps/%{app_id}.svg
%{_datadir}/icons/hicolor/symbolic/apps/%{app_id}-symbolic.svg

%changelog
* Fri Jan 01 2027 sachesi <xsachesi@pm.me> - 0.12.2-1
- Build against meridian-toolkit, meridian-desktop, meridian-loop, and meridian-i18n 0.12.1
- Add openSUSE OBS and Arch AUR packaging

* Wed Dec 30 2026 sachesi <xsachesi@pm.me> - 0.12.1-1
- Build against meridian-toolkit, meridian-desktop, meridian-loop, and meridian-i18n 0.11.2

* Wed Dec 30 2026 sachesi <xsachesi@pm.me> - 0.12.0-1
- Publish File, Edit, View, and Window menus through the global menu bar with Preferences in the application menu
- Build against meridian-toolkit, meridian-desktop, meridian-loop, and meridian-i18n 0.11.0

* Tue Dec 29 2026 sachesi <xsachesi@pm.me> - 0.11.4-1
- Clear folder search on Escape, step backward on Shift+Enter in Find, and report unreadable folders
- Ignore stale disk polls after save, remove backups after clean saves, and write HTML exports atomically
- Bound syntax highlighting, search highlights, and folder scans for large documents, and probe standard loader directories
- Build against meridian-toolkit, meridian-desktop, meridian-loop, and meridian-i18n 0.10.0

* Sat Dec 26 2026 sachesi <xsachesi@pm.me> - 0.11.3-1
- Pause file fingerprint polling while windows are suspended and check on resume
- Reject non-regular and oversized files during document open, HTML image export, and backup reads
- Create backup lock files with mode 0600 directly
- Build against meridian-toolkit, meridian-desktop, meridian-loop, and meridian-i18n 0.9.0

* Thu Dec 24 2026 sachesi <xsachesi@pm.me> - 0.11.2-1
- Build against meridian-toolkit, meridian-desktop, meridian-loop, and meridian-i18n 0.8.3

* Thu Dec 24 2026 sachesi <xsachesi@pm.me> - 0.11.1-1
- Scroll source editor and Markdown preview beneath the floating toolbar
- Pin the folder filter at the top of the sidebar and preserve sidebar width while filtering
- Build against meridian-toolkit, meridian-desktop, meridian-loop, and meridian-i18n 0.8.2

* Thu Dec 24 2026 sachesi <xsachesi@pm.me> - 0.11.0-1
- Switch application ID to org.hexmoss.Blink and show the localized Markdown Editor name
- Build against meridian-toolkit, meridian-desktop, meridian-loop, and meridian-i18n 0.8.1

* Tue Dec 22 2026 sachesi <xsachesi@pm.me> - 0.10.0-1
- Release 0.10.0 against meridian-toolkit 0.7.0 crates
- Adopt hairline split panes, flat inline find controls, and sculpted satin application icon

* Fri Dec 18 2026 sachesi <xsachesi@pm.me> - 0.9.4-1
- Release 0.9.4 against meridian-toolkit 0.6.1 crates
- Use active toggle styling on search and Find buttons and aspect-fit scaling for preview images

* Thu Dec 17 2026 sachesi <xsachesi@pm.me> - 0.9.3-1
- Release 0.9.3 against meridian-toolkit 0.6.0 crates

* Thu Dec 17 2026 sachesi <xsachesi@pm.me> - 0.9.2-1
- Release 0.9.2 with local SVG, AVIF, HEIC, and JPEG XL image support in preview and exports

* Thu Dec 17 2026 sachesi <xsachesi@pm.me> - 0.9.1-1
- Release 0.9.1 with single-pane Source and Preview views clamped to content width

* Thu Dec 17 2026 sachesi <xsachesi@pm.me> - 0.9.0-1
- Release 0.9.0 against Meridian 0.5.0 crates with English, Russian, and Ukrainian catalogs

* Sun Dec 13 2026 sachesi <xsachesi@pm.me> - 0.8.1-1
- Build Blink on meridian-toolkit with Fluent catalogs under io.github.meridian_de.blink
