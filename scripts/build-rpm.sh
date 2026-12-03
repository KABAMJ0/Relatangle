#!/usr/bin/env bash
# Build a Fedora RPM of Relatangle.
#   sudo dnf install rpm-build rust cargo gcc gtk4-devel libadwaita-devel desktop-file-utils
#   ./scripts/build-rpm.sh
#   sudo dnf install ~/rpmbuild/RPMS/x86_64/relatangle-*.rpm
set -euo pipefail
cd "$(dirname "$0")/.."
VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
TOP="${RPMBUILD_TOPDIR:-$HOME/rpmbuild}"
mkdir -p "$TOP"/{SOURCES,SPECS,BUILD,RPMS,SRPMS}
git archive --format=tar.gz --prefix="relatangle-$VERSION/" -o "$TOP/SOURCES/relatangle-$VERSION.tar.gz" HEAD
cp packaging/relatangle.spec "$TOP/SPECS/"
rpmbuild --define "_topdir $TOP" -bb "$TOP/SPECS/relatangle.spec"
echo; echo "RPM(s) built:"; find "$TOP/RPMS" -name 'relatangle-*.rpm'
