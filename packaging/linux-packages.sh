#!/usr/bin/env bash
set -euo pipefail
arch=$(uname -m)
deb=$(dpkg --print-architecture)
[[ "$PLATFORM" == "linux-$arch" && "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
case "$arch" in
  x86_64)
    tool_hash=e8c1169c4af66c3184d7ee110713d4be04befe671fa358e2c1591ee840553b03
    runtime_hash=617aa77314d57c8b8e4fae9c3f0b35af7b30d5529cb69e98f64f92510ed98a46
    ;;
  aarch64)
    tool_hash=d6a061996de690434996c2a523eafedd0a23780aaf02d69ce364537e71607e94
    runtime_hash=9a72a744d221576c9347ec074243acc5c3c7568896b12714e0e82e9f0bf47900
    ;;
  *) exit 2 ;;
esac
stage="$PWD/package/Hutr Browser"
out="$PWD/dist"
work=$(mktemp -d "$RUNNER_TEMP/hutr-packages-XXXXXXXX")
mkdir -p "$out"
python scripts/package.py build "$PLATFORM" package dist "v$VERSION"
run="$out/Hutr-Full-$VERSION-$arch.run"
mv "$out/hutr-browser-$PLATFORM.run" "$run"
installed=$(XDG_DATA_HOME="$work/installed" "$run" --install-only)
test "$("$installed/hutr-browser" --engine-path)" = "$installed/chromium/chrome"
"$installed/chromium/chrome" --version
icon=$(find target/release/build -path '*/out/hutr-128.png' -print -quit)
icon256=$(find target/release/build -path '*/out/hutr-256.png' -print -quit)
test -s "$icon"
test -s "$icon256"
id=io.github.okeydw.Hutr
root="$work/root"
mkdir -p "$root/opt" "$root/usr/bin"
cp -a "$stage" "$root/opt/hutr-browser"
ln -s ../../opt/hutr-browser/hutr-browser "$root/usr/bin/hutr-browser"
install -Dm644 "$icon" "$root/usr/share/icons/hicolor/128x128/apps/$id.png"
install -Dm644 "$icon256" "$root/usr/share/icons/hicolor/256x256/apps/$id.png"
desktop="$root/usr/share/applications/$id.desktop"
mkdir -p "$(dirname "$desktop")"
cat > "$desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Hutr Full
Comment=Local browser profile manager
Exec=hutr-browser
Icon=$id
Terminal=false
Categories=Network;WebBrowser;
EOF
desktop-file-validate "$desktop"
mkdir "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<EOF
Package: hutr-browser
Version: $VERSION
Architecture: $deb
Maintainer: Hutr Browser contributors <noreply@users.noreply.github.com>
Section: web
Priority: optional
Depends: libc6 (>= 2.35), libstdc++6, libnss3, libnspr4, libatk-bridge2.0-0, libatk1.0-0, libcups2, libdrm2, libdbus-1-3, libxkbcommon0, libxcomposite1, libxdamage1, libxfixes3, libxrandr2, libgbm1, libasound2, libgtk-3-0, libgl1, ca-certificates
Description: Hutr Full with bundled Chromium and native profile manager
EOF
dpkg-deb --root-owner-group -Zgzip -z4 --build "$root" "$out/hutr-browser_$VERSION"_"$deb.deb"
dpkg-deb --info "$out/hutr-browser_$VERSION"_"$deb.deb"
mkdir -p "$work/rpm"
cat > "$work/hutr.spec" <<EOF
Name: hutr-browser
Version: $VERSION
Release: 1
Summary: Native browser profile manager with Chromium
License: MIT AND BSD-3-Clause
BuildArch: $arch
Requires: nss, gtk3, alsa-lib, mesa-libgbm, libxkbcommon, libglvnd-glx, ca-certificates
%global debug_package %{nil}
%global __os_install_post %{nil}
%description
Hutr Full with Chromium and local browser profiles.
%install
mkdir -p "%{buildroot}"
cp -a "$root/opt" "$root/usr" "%{buildroot}/"
%files
/opt/hutr-browser
/usr/bin/hutr-browser
/usr/share/applications/$id.desktop
/usr/share/icons/hicolor/128x128/apps/$id.png
/usr/share/icons/hicolor/256x256/apps/$id.png
EOF
rpmbuild -bb --define "_topdir $work/rpm" --define "_binary_payload w4.gzdio" "$work/hutr.spec"
rpm -K "$work/rpm/RPMS/$arch/"*.rpm
cp "$work/rpm/RPMS/$arch/"*.rpm "$out/"
cd "$work"
app=Hutr.AppDir
mkdir "$app"
cp -a "$root/usr" "$root/opt" "$app/"
cp "$desktop" "$app/"
cp "$root/usr/share/icons/hicolor/128x128/apps/$id.png" "$app/"
ln -s opt/hutr-browser/hutr-browser "$app/AppRun"
curl -fLsS --retry 3 "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$arch.AppImage" -o tool
curl -fLsS --retry 3 "https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-$arch" -o runtime
printf '%s  tool\n%s  runtime\n' "$tool_hash" "$runtime_hash" | sha256sum -c -
chmod +x tool
./tool --appimage-extract >/dev/null
image="$out/Hutr-Full-$VERSION-$arch.AppImage"
ARCH="$arch" VERSION="$VERSION" ./squashfs-root/AppRun --runtime-file "$work/runtime" "$app" "$image"
chmod +x "$image"
"$image" --appimage-extract-and-run --engine-path
if [[ "$arch" == x86_64 ]]; then
  mkdir -p flat/files/bin flat/files/lib
  cp -a "$root/usr/share" flat/files/
  cp -a "$root/opt/hutr-browser" flat/files/lib/
  ln -s ../lib/hutr-browser/hutr-browser flat/files/bin/hutr-browser
  cat > flat/metadata <<EOF
[Application]
name=$id
runtime=org.freedesktop.Platform/$arch/25.08
sdk=org.freedesktop.Sdk/$arch/25.08
command=hutr-browser

[Context]
shared=network;ipc;
sockets=wayland;fallback-x11;pulseaudio;
devices=dri;
filesystems=xdg-download;
EOF
  flatpak build-finish flat --command=hutr-browser
  flatpak build-export repo flat stable
  flatpak build-bundle repo "$out/hutr-browser-$VERSION-$arch.flatpak" "$id" stable
fi
