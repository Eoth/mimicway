#!/usr/bin/env bash
# Installs the archives of a release with a package manager, from the files scripts/install-channels.mjs writes for it,
# and fails unless what it puts on the path is the binary of the archive:
#
#   scripts/check-channels.sh homebrew <directory of the archives> <version>   macOS, or Linux, with Homebrew
#   scripts/check-channels.sh scoop <directory of the archives> <version>      Windows, with Git's bash; installs Scoop
#
# The archives are served from this machine: nothing has to be published. It installs on this machine: for a CI runner.
set -euo pipefail

[ $# -eq 3 ] || { sed -n '5,6p' "$0" | cut -c3- >&2; exit 2; }
root=$(cd "$(dirname "$0")/.." && pwd)
channel=$1 archives=$(cd "$2" && pwd) version=$3
port=8123

work=$(mktemp -d)
server=""
trap '[ -z "$server" ] || kill "$server" 2> /dev/null || true; rm -rf "$work"' EXIT
python=$(command -v python3 || command -v python)
"$python" -m http.server --bind 127.0.0.1 --directory "$archives" "$port" > "$work/server.log" 2>&1 &
server=$!
if command -v sha256sum > /dev/null; then sum=(sha256sum --text); else sum=(shasum -a 256); fi
# Git's sha256sum puts a star before the name on Windows; the release writes none.
(cd "$archives" && "${sum[@]}" mimicway-*) | sed 's/ \*/  /' > "$work/SHA256SUMS"
node "$root/scripts/install-channels.mjs" "$version" "$work/SHA256SUMS" "$work/channels" "http://127.0.0.1:$port"

timeout=$((SECONDS + 20))
until curl -sf -o /dev/null "http://127.0.0.1:$port/"; do
  [ "$SECONDS" -lt "$timeout" ] || { cat "$work/server.log" >&2; exit 1; }
  sleep 0.2
done

case $channel in
  homebrew)
    export HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_INSTALL_CLEANUP=1
    brew tap-new --no-git mimicway/check
    cp "$work/channels/homebrew/Formula/mimicway.rb" "$(brew --repository mimicway/check)/Formula/"
    brew install mimicway/check/mimicway
    installed=$(brew --prefix)/bin/mimicway
    case $(uname -s)-$(uname -m) in
      Darwin-arm64) target=aarch64-apple-darwin ;;
      Darwin-x86_64) target=x86_64-apple-darwin ;;
      Linux-aarch64) target=aarch64-unknown-linux-musl ;;
      Linux-x86_64) target=x86_64-unknown-linux-musl ;;
      *) echo "no archive for this machine" >&2; exit 1 ;;
    esac
    tar xzf "$archives/mimicway-$version-$target.tar.gz" -C "$work"
    released=$work/mimicway-$version-$target/mimicway
    ;;
  scoop)
    # The installer of a known commit; it then fetches Scoop itself.
    curl -sSLo "$work/install.ps1" \
      https://raw.githubusercontent.com/ScoopInstaller/Install/e983215f03f87e63e341337fe106fb5fc9c35bd1/install.ps1
    echo "4d2e09ddc6deba5268dc8125f5234c16327cc3f39b104172e91fe3838ac9c639  $work/install.ps1" | sha256sum -c -
    pwsh -NoProfile -File "$(cygpath -w "$work/install.ps1")" -RunAsAdmin
    scoop=$(cygpath "$USERPROFILE")/scoop
    pwsh -NoProfile -File "$(cygpath -w "$scoop/shims/scoop.ps1")" install \
      "$(cygpath -w "$work/channels/scoop/bucket/mimicway.json")"
    installed=$scoop/apps/mimicway/current/mimicway.exe
    [ -e "$scoop/shims/mimicway.exe" ] || { echo "scoop put no mimicway on the path" >&2; exit 1; }
    # Not unzip: a Windows runner may have none.
    "$python" -m zipfile -e "$archives/mimicway-$version-x86_64-pc-windows-msvc.zip" "$work"
    released=$work/mimicway-$version-x86_64-pc-windows-msvc/mimicway.exe
    ;;
  *) echo "unknown package manager: $channel" >&2; exit 2 ;;
esac

# By their sums, with the command that already read the archives: cmp may be missing where unzip is.
[ "$("${sum[@]}" < "$installed")" = "$("${sum[@]}" < "$released")" ] ||
  { echo "$installed is not the binary of the archive" >&2; exit 1; }
"$installed" report | sed -n 1p
echo "Installed with $channel: the binary of the release."
