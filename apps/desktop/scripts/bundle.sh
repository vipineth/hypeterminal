#!/usr/bin/env bash
# Build target/bundle/HypeTerminal.app (universal arm64 + x86_64 release) and optionally a .dmg.
#   bundle.sh          the .app
#   bundle.sh --dmg    the .app and target/bundle/HypeTerminal-<version>.dmg
# Signing: HT_SIGN_IDENTITY="Developer ID Application: ..." signs with hardened runtime and a
# timestamp; unset signs ad hoc (runs on this Mac only). Notarizing: HT_NOTARY_PROFILE names a
# `xcrun notarytool store-credentials` keychain profile; it needs HT_SIGN_IDENTITY too.
# Bundle fields live in [package.metadata.bundle] of crates/ht-desktop/Cargo.toml.
set -euo pipefail
cd "$(dirname "$0")/.."

dmg=0
for arg in "$@"; do
	case "$arg" in
	--dmg) dmg=1 ;;
	*) echo "unknown flag: $arg" >&2; exit 2 ;;
	esac
done

identity=${HT_SIGN_IDENTITY:-}
notary=${HT_NOTARY_PROFILE:-}
if [[ -n "$notary" && -z "$identity" ]]; then
	echo "HT_NOTARY_PROFILE needs HT_SIGN_IDENTITY: Apple does not notarize ad-hoc signatures" >&2
	exit 2
fi

manifest=crates/ht-desktop/Cargo.toml
meta() { sed -n '/^\[package\.metadata\.bundle\]/,/^\[/p' "$manifest" | sed -n "s/^$1 = \"\(.*\)\"$/\1/p"; }
name=$(meta name)
identifier=$(meta identifier)
category=$(meta category)
min_macos=$(meta minimum-system-version)
icon_svg="crates/ht-desktop/$(meta icon)"
version=$(cargo pkgid -p ht-desktop | sed 's/.*[#@]//')
exe=hypeterminal
targets=(aarch64-apple-darwin x86_64-apple-darwin)

step() { printf '\n== %s\n' "$*"; }

step "build $name $version for ${targets[*]} (macOS $min_macos+)"
export MACOSX_DEPLOYMENT_TARGET=$min_macos
target_args=()
for t in "${targets[@]}"; do target_args+=(--target "$t"); done
cargo build --release --quiet -p ht-desktop --bin "$exe" "${target_args[@]}"

out=target/bundle
app="$out/$name.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
slices=()
for t in "${targets[@]}"; do slices+=("target/$t/release/$exe"); done
lipo -create "${slices[@]}" -output "$app/Contents/MacOS/$exe"

step icon
# The web icon is a translucent tile drawn over the page. Give it the PWA background so the Dock
# shows it as a browser tab does. The backing rect is the tile in icon.svg grown by half its stroke.
bg=$(plutil -extract background_color raw -o - ../terminal/public/manifest.json)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
sed "s|<rect |<rect x=\"1.5\" y=\"1.5\" width=\"21\" height=\"21\" rx=\"4.5\" fill=\"$bg\"/><rect |" "$icon_svg" >"$work/icon.svg"
grep -q "fill=\"$bg\"" "$work/icon.svg" || { echo "icon backing not applied: $icon_svg has no <rect>" >&2; exit 1; }
sips -s format png -z 1024 1024 "$work/icon.svg" --out "$work/1024.png" >/dev/null
iconset="$work/$name.iconset"
mkdir "$iconset"
for size in 16 32 128 256 512; do
	sips -z "$size" "$size" "$work/1024.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
	double=$((size * 2))
	sips -z "$double" "$double" "$work/1024.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/$name.icns"

step Info.plist
cat >"$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key><string>en</string>
	<key>CFBundleDisplayName</key><string>$name</string>
	<key>CFBundleExecutable</key><string>$exe</string>
	<key>CFBundleIconFile</key><string>$name</string>
	<key>CFBundleIdentifier</key><string>$identifier</string>
	<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
	<key>CFBundleName</key><string>$name</string>
	<key>CFBundlePackageType</key><string>APPL</string>
	<key>CFBundleShortVersionString</key><string>$version</string>
	<key>CFBundleVersion</key><string>$version</string>
	<key>LSApplicationCategoryType</key><string>$category</string>
	<key>LSMinimumSystemVersion</key><string>$min_macos</string>
	<key>NSHighResolutionCapable</key><true/>
	<key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
PLIST
plutil -lint -s "$app/Contents/Info.plist"

sign() {
	if [[ -n "$identity" ]]; then
		codesign --force --sign "$identity" --options runtime --timestamp "$@"
	else
		codesign --force --sign - "$@"
	fi
}

notarize() {
	xcrun notarytool submit "$1" --keychain-profile "$notary" --wait
	xcrun stapler staple "$2"
}

step "sign (${identity:-ad hoc})"
sign "$app"
codesign --verify --deep --strict "$app"

if [[ -n "$notary" ]]; then
	step "notarize $app"
	ditto -c -k --keepParent "$app" "$work/$name.zip"
	notarize "$work/$name.zip" "$app"
fi

if ((dmg)); then
	step dmg
	image="$out/$name-$version.dmg"
	mkdir "$work/dmg"
	cp -R "$app" "$work/dmg/"
	ln -s /Applications "$work/dmg/Applications"
	rm -f "$image"
	hdiutil create -quiet -volname "$name" -srcfolder "$work/dmg" -format UDZO -ov "$image"
	if [[ -n "$identity" ]]; then
		sign "$image"
	fi
	if [[ -n "$notary" ]]; then
		step "notarize $image"
		notarize "$image" "$image"
	fi
	echo "$image"
fi

echo "$app"
