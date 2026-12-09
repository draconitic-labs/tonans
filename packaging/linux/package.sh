#!/usr/bin/env bash
# Build the desktop app's .deb and .rpm from a release binary.
#
#   packaging/linux/package.sh <tonans-desktop binary> <NOTICES.md> <output folder>
#
# Both packages hold the same files, laid out as scripts/install-desktop.sh lays them out
# under ~/.local, but system-wide: the binary, the menu entry, the icons, the licence and
# the third-party notices. dpkg-deb builds the .deb and rpmbuild the .rpm; nothing else
# is needed. The output folder must exist; the packages are written into it under the
# names the README gives, and nothing else in it is touched.
set -euo pipefail

# The application id. The menu entry's file name and icon name must match it, because
# under Wayland that is how the desktop connects a window to its launcher.
APP_ID="com.draconiticlabs.tonans"

if [ "$#" -ne 3 ]; then
  sed -n '2,10p' "${BASH_SOURCE[0]}" | sed -e 's/^# \{0,1\}//' >&2
  exit 2
fi
binary="$1" notices="$2" out="$3"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)"
for file in "$binary" "$notices"; do
  [ -f "$file" ] || { echo "package: $file is not a file" >&2; exit 1; }
done
[ -d "$out" ] || { echo "package: the output folder $out does not exist" >&2; exit 1; }
out="$(cd "$out" && pwd -P)"

version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -n 1)"
[ -n "$version" ] || { echo "package: no version in Cargo.toml" >&2; exit 1; }

scratch="$(mktemp -d)"
trap 'rm -rf -- "$scratch"' EXIT

# ---------------------------------------------------------------------------
# The files, staged once for both packages
# ---------------------------------------------------------------------------

stage="$scratch/stage"
icons="$root/crates/tonans-desktop/icons"
put() { install -D -m "$3" -- "$1" "$stage/$2"; }
put "$binary" usr/bin/tonans-desktop 755
put "$icons/32x32.png" "usr/share/icons/hicolor/32x32/apps/$APP_ID.png" 644
put "$icons/128x128.png" "usr/share/icons/hicolor/128x128/apps/$APP_ID.png" 644
put "$icons/128x128@2x.png" "usr/share/icons/hicolor/256x256/apps/$APP_ID.png" 644
put "$icons/icon.png" "usr/share/icons/hicolor/512x512/apps/$APP_ID.png" 644
put "$root/crates/tonans-app/ui/favicon.svg" "usr/share/icons/hicolor/scalable/apps/$APP_ID.svg" 644
put "$root/LICENSE" usr/share/doc/tonans/LICENSE 644
put "$notices" usr/share/doc/tonans/NOTICES.md 644
mkdir -p "$stage/usr/share/applications"
sed -e 's|^Exec="@EXEC@"$|Exec=/usr/bin/tonans-desktop|' \
  "$root/packaging/linux/$APP_ID.desktop" > "$stage/usr/share/applications/$APP_ID.desktop"
chmod 644 "$stage/usr/share/applications/$APP_ID.desktop"
grep -qx 'Exec=/usr/bin/tonans-desktop' "$stage/usr/share/applications/$APP_ID.desktop" \
  || { echo "package: the menu entry's Exec line was not filled in" >&2; exit 1; }

summary="Local-first microgrid scenario workbench"
description="Compares battery, tariff, renewable-generation, and outage-planning scenarios
on your own interval data. Planning estimates for human review, not certified designs."

# ---------------------------------------------------------------------------
# .deb
# ---------------------------------------------------------------------------

# The binary links only the C runtime. The window's web engine and toolkit are loaded
# when it opens, so no tool can find them in the binary: they are named here.
glibc="$(objdump -T "$binary" | grep -o 'GLIBC_[0-9][0-9.]*' | sed 's/GLIBC_//' | sort -uV | tail -n 1)"
[ -n "$glibc" ] || { echo "package: could not read the glibc version the binary needs" >&2; exit 1; }

deb="$scratch/deb"
cp -a "$stage" "$deb"
mkdir -p "$deb/DEBIAN"
{
  echo "Package: tonans"
  echo "Version: $version"
  echo "Architecture: amd64"
  echo "Maintainer: Draconitic Labs <support@draconitic.com>"
  echo "Installed-Size: $(du -sk --exclude=DEBIAN "$deb" | cut -f1)"
  echo "Depends: libc6 (>= $glibc), libgcc-s1, libwebkit2gtk-4.1-0, libgtk-3-0"
  echo "Section: science"
  echo "Priority: optional"
  echo "Homepage: https://github.com/draconitic-labs/tonans"
  echo "Description: $summary"
  sed -e 's/^/ /' <<<"$description"
} > "$deb/DEBIAN/control"
dpkg-deb --root-owner-group -Zxz --build "$deb" "$out/Tonans_${version}_amd64.deb"

# ---------------------------------------------------------------------------
# .rpm
# ---------------------------------------------------------------------------

# The same libraries by soname, which every RPM distribution's packages provide whatever
# they are called there. rpmbuild adds the C runtime's from the binary itself.
cat > "$scratch/tonans.spec" <<EOF
Name: tonans
Version: $version
Release: 1
Summary: $summary
License: Apache-2.0
URL: https://github.com/draconitic-labs/tonans
BuildArch: x86_64
Requires: libwebkit2gtk-4.1.so.0()(64bit)
Requires: libgtk-3.so.0()(64bit)

# The binary is already built and stripped of debug paths; leave it exactly as it is.
%global debug_package %{nil}
%global __os_install_post %{nil}
%global _build_id_links none

%description
$description

%install
cp -a "$stage/." "%{buildroot}/"

%files
/usr/bin/tonans-desktop
/usr/share/applications/$APP_ID.desktop
/usr/share/icons/hicolor/32x32/apps/$APP_ID.png
/usr/share/icons/hicolor/128x128/apps/$APP_ID.png
/usr/share/icons/hicolor/256x256/apps/$APP_ID.png
/usr/share/icons/hicolor/512x512/apps/$APP_ID.png
/usr/share/icons/hicolor/scalable/apps/$APP_ID.svg
%dir /usr/share/doc/tonans
/usr/share/doc/tonans/LICENSE
/usr/share/doc/tonans/NOTICES.md
EOF
rpmbuild -bb --quiet \
  --define "_topdir $scratch/rpm" \
  --define "_buildhost localhost" \
  --define "source_date_epoch_from_changelog 0" \
  --define "_rpmdir $out" \
  --define "_rpmfilename Tonans-%%{VERSION}-%%{RELEASE}.%%{ARCH}.rpm" \
  "$scratch/tonans.spec"

ls -l "$out/Tonans_${version}_amd64.deb" "$out/Tonans-${version}-1.x86_64.rpm"
