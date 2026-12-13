%global app_id io.github.meridian_de.blink

Name:           blink
# The release workflow sets Version to the tag it builds.
Version:        0.8.1
Release:        1%{?dist}
Summary:        Edit Markdown with a live preview

# Own crate: GPL-3.0-or-later; bundled KaTeX math fonts: OFL-1.1.
# Statically linked dependency breakdown is installed in LICENSE.dependencies.
License:        GPL-3.0-or-later AND OFL-1.1
URL:            https://github.com/meridian-de/blink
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
BuildRequires:  pkgconfig(fontconfig)
BuildRequires:  pkgconfig(pangocairo)
BuildRequires:  pkgconfig(wayland-client)
BuildRequires:  pkgconfig(xkbcommon)

# Blink runs in a Meridian session; ash loads libvulkan.so.1 dynamically at run time.
Requires:       meridian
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
# Limit concurrent thin-LTO debuginfo=2 rustc links to fit builder memory.
# Export RPM_BUILD_NCPUS explicitly because RPM 6 expands %%{_smp_mflags} to it.
%constrain_build -m 8192
export RPM_BUILD_NCPUS="%{_smp_build_ncpus}"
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
  install -Dpm 0644 "$catalog" "%{buildroot}%{_datadir}/locale/${lang}/blink.ftl"
  echo "%%lang(${lang}) %{_datadir}/locale/${lang}/blink.ftl" >> %{name}.lang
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
* Sun Dec 13 2026 sachesi <xsachesi@pm.me> - 0.8.1-1
- Build Blink on meridian-toolkit 0.3.0 with Fluent catalogs under io.github.meridian_de.blink
