#!/bin/bash
# Builds Environment Manager for all Macs and wraps it in a .dmg, in release/.
#
#   npm run release              signed with Developer ID and notarized by Apple, for everyone
#   npm run release -- --local   not notarized. People have to allow it in System Settings
#
# docs/RELEASE.md says what to set up first. No password or token goes through this script: the
# certificate and the notarization login both stay in the Keychain.
set -euo pipefail
cd "$(dirname "$0")/.."

PROFILE=env-manager
NAME="Environment Manager"
VERSION=$(node -p 'require("./package.json").version')
APP="src-tauri/target/universal-apple-darwin/release/bundle/macos/$NAME.app"
DMG="release/Environment-Manager-$VERSION.dmg"

fail() {
  echo "error: $*" >&2
  exit 1
}

case "${1:-}" in
  --local) IDENTITY="-" ;;
  "")
    IDENTITY=$(security find-identity -v -p codesigning | sed -n 's/.*"\(Developer ID Application: .*\)"/\1/p' | head -1)
    [ -n "$IDENTITY" ] || fail "no Developer ID Application certificate in the Keychain. See docs/RELEASE.md"
    xcrun notarytool history --keychain-profile "$PROFILE" >/dev/null ||
      fail "notarytool can't sign in with the profile \"$PROFILE\". See docs/RELEASE.md"
    ;;
  *) fail "unknown option $1" ;;
esac

is_public() { [ "$IDENTITY" != "-" ]; }

# Waits for Apple's verdict, and shows what was wrong if there is anything.
notarize() {
  local answer id
  answer=$(xcrun notarytool submit "$1" --keychain-profile "$PROFILE" --wait | tee /dev/stderr)
  grep -q "status: Accepted" <<<"$answer" && return
  id=$(sed -n 's/^ *id: //p' <<<"$answer" | head -1)
  xcrun notarytool log "$id" --keychain-profile "$PROFILE" >&2
  fail "Apple didn't accept $1"
}

npm test
(cd src-tauri && cargo test --quiet)
# Rust writes the paths of its sources into the app. Those would name the home folder of this Mac.
RUSTFLAGS="--remap-path-prefix=$HOME=/build" npx tauri build --bundles app --target universal-apple-darwin \
  --config "$(node -p 'JSON.stringify({ bundle: { macOS: { signingIdentity: process.argv[1] } } })' "$IDENTITY")"

codesign --verify --deep --strict "$APP"
[ "$(lipo -archs "$APP/Contents/MacOS/env-manager" | xargs -n1 | sort | xargs)" = "arm64 x86_64" ] ||
  fail "the app isn't built for all Macs"
if grep -q "ENV_MANAGER_TEST" "$APP/Contents/MacOS/env-manager"; then fail "this build has test switches"; fi
if grep -q "$HOME/" "$APP/Contents/MacOS/env-manager"; then fail "this build has paths of this Mac in it"; fi

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

# The app gets its own ticket, so it also opens on a Mac that is offline.
if is_public; then
  ditto -c -k --keepParent "$APP" "$WORK/app.zip"
  notarize "$WORK/app.zip"
  xcrun stapler staple "$APP"
fi

mkdir -p "$WORK/dmg" release
ditto "$APP" "$WORK/dmg/$NAME.app"
ln -s /Applications "$WORK/dmg/Applications"
cp scripts/dmg-layout "$WORK/dmg/.DS_Store"
hdiutil create -quiet -ov -fs HFS+ -format UDZO -volname "$NAME" -srcfolder "$WORK/dmg" "$DMG"

if is_public; then
  codesign --sign "$IDENTITY" --timestamp "$DMG"
  notarize "$DMG"
  xcrun stapler staple "$DMG"
  spctl --assess --type open --context context:primary-signature --verbose "$DMG"
else
  echo "Not notarized: other Macs refuse to open this one until it is allowed in System Settings."
fi
shasum -a 256 "$DMG"
