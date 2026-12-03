Name:           relatangle
Version:        1.0.1
Release:        1%{?dist}
Summary:        Native GNOME editor for all UML diagram types
License:        MIT
URL:            https://github.com/KABAMJ0/Relatangle
Source0:        %{name}-%{version}.tar.gz

BuildRequires:  cargo
BuildRequires:  rust
BuildRequires:  gcc
BuildRequires:  pkgconfig(gtk4) >= 4.12
BuildRequires:  pkgconfig(libadwaita-1) >= 1.5
BuildRequires:  desktop-file-utils
Requires:       gtk4 >= 4.12
Requires:       libadwaita >= 1.5
Requires:       hicolor-icon-theme

%global app_id io.github.kabamj0.Relatangle
%global debug_package %{nil}

%description
Relatangle is a native GTK4/libadwaita application for drawing UML 2.5 diagrams:
class, object, package, component, composite structure, deployment, profile,
use case, activity, state machine, sequence, communication, interaction overview
and timing diagrams. It validates diagrams against UML rules and exports PNG,
SVG and PlantUML.

%prep
%autosetup -n %{name}-%{version}

%build
cargo build --release --locked

%install
install -Dm755 target/release/relatangle %{buildroot}%{_bindir}/relatangle
install -Dm644 data/%{app_id}.desktop %{buildroot}%{_datadir}/applications/%{app_id}.desktop
install -Dm644 data/icons/%{app_id}.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/%{app_id}.svg
install -Dm644 data/%{app_id}.metainfo.xml %{buildroot}%{_datadir}/metainfo/%{app_id}.metainfo.xml
install -Dm644 data/relatangle-mime.xml %{buildroot}%{_datadir}/mime/packages/relatangle.xml

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/%{app_id}.desktop
cargo test --release --locked

%files
%{_bindir}/relatangle
%{_datadir}/applications/%{app_id}.desktop
%{_datadir}/icons/hicolor/scalable/apps/%{app_id}.svg
%{_datadir}/metainfo/%{app_id}.metainfo.xml
%{_datadir}/mime/packages/relatangle.xml

%changelog
* Thu Dec 03 2026 Relatangle contributors - 1.0.1-1
- Fix crash (RefCell already borrowed) when panning the canvas
- Properties editor is now a floating card above the canvas
- Configurable layout (Layout… in the main menu)

* Thu Dec 03 2026 Relatangle contributors - 1.0.0-1
- First release
