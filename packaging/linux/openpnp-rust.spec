%global debug_package %{nil}
Name:           openpnp-rust
Version:        %{openpnp_version}
Release:        1%{?dist}
Summary:        OpenPnP pick-and-place software
License:        GPL-3.0-or-later AND OFL-1.1
URL:            https://openpnp.org/
Requires:       /usr/bin/ffmpeg
Requires:       libEGL.so.1()(64bit)
Requires:       libGL.so.1()(64bit)
Requires:       libX11.so.6()(64bit)
Requires:       libXcursor.so.1()(64bit)
Requires:       libXi.so.6()(64bit)
Requires:       libXrandr.so.2()(64bit)
Requires:       libxkbcommon.so.0()(64bit)
Requires:       libxkbcommon-x11.so.0()(64bit)
Requires:       libwayland-client.so.0()(64bit)
Requires:       libwayland-egl.so.1()(64bit)
Recommends:     xdg-desktop-portal-gtk

%description
Includes the native OpenPnP desktop application and command-line tools.

%install
mkdir -p "%{buildroot}"
cp -a "%{openpnp_payload}/." "%{buildroot}/"

%files
%{_bindir}/openpnp
%{_bindir}/openpnp-desktop
%{_datadir}/applications/org.openpnp.OpenPnP.desktop
%{_datadir}/icons/hicolor/256x256/apps/org.openpnp.OpenPnP.png
%license %{_datadir}/licenses/openpnp-rust
