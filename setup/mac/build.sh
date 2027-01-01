#!/bin/sh
# Builds one app for both kinds of Mac and puts it in target/mac/ as a disk
# image. Needs a Mac with Rust and Apple's command line tools:
#
#   sh setup/mac/build.sh
set -eu
cd "$(dirname "$0")/../.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
out=target/mac
app=$out/disk/Stowaway.app
rm -rf "$out"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$out/icon.iconset"

export MACOSX_DEPLOYMENT_TARGET=11.0
for kind in aarch64 x86_64; do
    rustup target add "$kind-apple-darwin"
    cargo build --release --locked --target "$kind-apple-darwin"
done
lipo -create target/*-apple-darwin/release/stowaway -output "$app/Contents/MacOS/Stowaway"
sed "s/VERSION/$version/" setup/mac/Info.plist > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
cp LICENSE.txt setup/library-licences.txt "$app/Contents/Resources/"

# Every size that macOS shows somewhere.
for size in 16 32 128 256 512; do
    sips -z $size $size assets/stowaway-mac.png --out "$out/icon.iconset/icon_${size}x$size.png" > /dev/null
    sips -z $((size * 2)) $((size * 2)) assets/stowaway-mac.png --out "$out/icon.iconset/icon_${size}x$size@2x.png" > /dev/null
done
iconutil -c icns "$out/icon.iconset" -o "$app/Contents/Resources/Stowaway.icns"

# Signed by nobody in particular, which is the least that Apple silicon needs.
codesign --force --sign - "$app"
codesign --verify --strict "$app"

ln -s /Applications "$out/disk/Applications"
hdiutil create -quiet -volname Stowaway -srcfolder "$out/disk" -fs HFS+ -format ULMO "$out/Stowaway-$version.dmg"
rm -rf "$out/icon.iconset"
echo "$out/Stowaway-$version.dmg"
