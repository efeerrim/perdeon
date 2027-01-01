# "--with prebuilt" packs the finished program from SOURCES/perdeon instead of compiling it. The
# release uses this with the GLIBC 2.31 build, so one package runs on Fedora, RHEL 9 and openSUSE.
%bcond_with prebuilt

# rpm writes a pre-release with "~", the tag and the tarball with "-".
%global tag 0.4.0-beta.1

Name:           perdeon
Version:        0.4.0~beta.1
Release:        1%{!?with_prebuilt:%{?dist}}
Summary:        Show a poster on your second screen

License:        GPL-3.0-or-later
URL:            https://github.com/efeerrim/perdeon
Source0:        %{url}/releases/download/v%{tag}/%{name}-%{tag}-source.tar.gz
%if %{with prebuilt}
Source1:        perdeon
%global debug_package %{nil}
%global __strip /usr/bin/true
%else
BuildRequires:  cargo >= 1.89
BuildRequires:  rust >= 1.89
%endif
BuildRequires:  systemd-rpm-macros

# Loaded at run time by the settings window only, so rpm cannot detect them from the binary.
Recommends:     libglvnd-egl
Recommends:     libglvnd-glx
Recommends:     libwayland-client
Recommends:     libwayland-egl
Recommends:     libX11-xcb
Recommends:     libXcursor
Recommends:     libXi
Recommends:     libxkbcommon-x11
Suggests:       curl
Requires:       /usr/bin/ffmpeg
Requires:       /usr/bin/ffprobe
Requires:       /usr/bin/ffplay

%description
Perdeon shows a poster on the screen that faces other people and shares your
own screen only when you want it to, by hand or while a chosen program is open.
It comes with a window, a command line and a local MCP server.

%prep
%autosetup -n %{name}-%{tag}

%build
%if %{with prebuilt}
install -Dm755 %{SOURCE1} target/release/perdeon
%else
cargo build --release --locked --bin perdeon
%endif

%install
install -Dm755 target/release/perdeon %{buildroot}%{_bindir}/perdeon
install -Dm644 contrib/io.github.efeerrim.perdeon.metainfo.xml %{buildroot}%{_metainfodir}/io.github.efeerrim.perdeon.metainfo.xml
install -Dm644 contrib/ekran-modu-simgesi.png %{buildroot}%{_datadir}/icons/hicolor/128x128/apps/perdeon.png
install -Dm644 contrib/config.example.toml %{buildroot}%{_docdir}/%{name}/config.example.toml
sed 's|@PERDEON_BIN@|%{_bindir}/perdeon|g' contrib/perdeon.service > perdeon.service.out
install -Dm644 perdeon.service.out %{buildroot}%{_userunitdir}/perdeon.service
sed 's|@PERDEON_BIN@|%{_bindir}/perdeon|g' contrib/perdeon.desktop > perdeon.desktop.out
install -Dm644 perdeon.desktop.out %{buildroot}%{_datadir}/applications/perdeon.desktop

# Removing the package ends the running service. Settings and posters stay in the home folders.
%preun
%systemd_user_preun perdeon.service

%files
%license LICENSE THIRD_PARTY_LICENSES.md
%{_bindir}/perdeon
%{_userunitdir}/perdeon.service
%{_datadir}/applications/perdeon.desktop
%{_metainfodir}/io.github.efeerrim.perdeon.metainfo.xml
%{_datadir}/icons/hicolor/128x128/apps/perdeon.png
%{_docdir}/%{name}/config.example.toml

%changelog
* Fri Jan 01 2027 Perdeon Contributors <noreply@github.com> - 0.4.0~beta.1-1
- Presets, local video posters and optional update notifications.

* Sat Dec 26 2026 Perdeon Contributors <noreply@github.com> - 0.3.0~beta.2-1
- Perdeon is now under GPL-3.0-or-later. No change in what it does.

* Sat Dec 26 2026 Perdeon Contributors <noreply@github.com> - 0.3.0~beta.1-1
- Universal cross-platform core, native Wayland/Windows/macOS backends, CLI JSON & local MCP server.
