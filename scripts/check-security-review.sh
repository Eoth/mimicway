#!/usr/bin/env bash
# Runs the commands of the security reviewer's page (docs/en/security-review.md) as they are written, and fails when one
# of them does, or when what it says is not so:
#
#   scripts/check-security-review.sh binary <binary>   what a binary of this commit says of itself
#   scripts/check-security-review.sh download          the published release, fetched, then verified without network;
#                                                      the last one, while the page names one still in preparation
#
# `binary` wants a binary built with cargo-auditable, as the Dockerfile and the release workflow build it, for Linux.
# `download` wants cosign. Its second half runs with no network but the loopback when this user may use sudo without a
# password (the CI's runners), and otherwise with every HTTP call sent to a proxy that does not exist; in both cases
# with an empty home directory, so that nothing the first half kept there can help. The French page has the same
# commands (scripts/security-review.test.mjs).
set -euo pipefail
export LC_ALL=C

root=$(cd "$(dirname "$0")/.." && pwd)
page=$root/docs/en/security-review.md
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/here" "$work/home" "$work/empty-home"

# The commands between the markers of part $1.
commands() {
  local found
  found=$(awk -v start="<!-- $1:start -->" -v end="<!-- $1:end -->" '
    $0 == start { inside = 1; next }
    $0 == end { inside = 0 }
    inside && $0 == "```bash" { fenced = 1; next }
    $0 == "```" { fenced = 0 }
    inside && fenced { print }' "$page")
  if [ -z "$found" ]; then echo "no command between the $1 markers of $page" >&2; return 1; fi
  printf 'set -euo pipefail\n%s\n' "$found"
}

case "${1:-}" in
  binary)
    cp "$2" "$work/here/mimicway"
    commands binary > "$work/binary.sh"
    (cd "$work/here" && env -i PATH="$PATH" HOME="$work/home" bash "$work/binary.sh") > "$work/said"
    cat "$work/said"
    grep -q '^Outbound flows, no other one:$' "$work/said" || { echo "no report" >&2; exit 1; }
    # The list of the binary against the crates cargo compiles into the default build (those that only run while it
    # compiles left out): none is missing. cargo-auditable also lists crates that cargo resolves and does not compile.
    (cd "$root" && cargo tree --locked --edges normal,no-proc-macro --target x86_64-unknown-linux-musl --prefix none --format '{p}') |
      sed -E 's/^(\S+) v(\S+).*/\1 \2/' | sort -u > "$work/expected"
    sed -nE 's/^(\S+ [0-9]\S*) runtime$/\1/p' "$work/said" | sort -u > "$work/embedded"
    missing=$(comm -23 "$work/expected" "$work/embedded")
    if [ ! -s "$work/expected" ] || [ -n "$missing" ]; then
      printf 'compiled, but not in the list of the binary:\n%s\n' "$missing" >&2
      exit 1
    fi
    echo "$(wc -l < "$work/embedded") crates listed in the binary, the $(wc -l < "$work/expected") compiled ones among them."
    ;;
  download)
    commands connected > "$work/connected.sh"
    commands isolated > "$work/isolated.sh"
    # A release being prepared is named by the page before it exists: its commands are then run on the one before.
    releases=https://github.com/Eoth/mimicway/releases
    version=$(sed -nE "s|^base=$releases/download/v([0-9.]+)\$|\1|p" "$work/connected.sh")
    prepared=$(sed -nE '0,/^version = "(.*)"$/s//\1/p' "$root/Cargo.toml")
    if [ "$version" = "$prepared" ] &&
      [ "$(curl -sS --head --output /dev/null --write-out '%{http_code}' "$releases/download/v$version/SHA256SUMS")" = 404 ]; then
      latest=$(curl -sS --fail --head --output /dev/null --write-out '%{redirect_url}' "$releases/latest")
      last=${latest##*/v}
      [[ $last =~ ^[0-9]+(\.[0-9]+){2}$ ]] || { echo "no published release at $releases/latest: $latest" >&2; exit 1; }
      echo "$version is not published yet: the commands are run on $last."
      sed -i "s/${version//./\\.}/$last/g" "$work/connected.sh" "$work/isolated.sh"
    fi
    (cd "$work/here" && env -i PATH="$PATH" HOME="$work/home" bash "$work/connected.sh")
    isolated=(env -i PATH="$PATH" HOME="$work/empty-home")
    if sudo -n true 2> /dev/null; then
      isolated=(sudo -n unshare --net sudo -n -u "$(id -un)" "${isolated[@]}")
      if "${isolated[@]}" curl --silent --max-time 5 --output /dev/null https://github.com; then
        echo "the network is not cut" >&2
        exit 1
      fi
    else
      isolated+=(HTTPS_PROXY=http://127.0.0.1:1 HTTP_PROXY=http://127.0.0.1:1)
    fi
    cd "$work/here"
    "${isolated[@]}" bash "$work/isolated.sh"
    test -x mimicway || { echo "no program in the archive" >&2; exit 1; }
    # An archive altered by one byte must be refused, or the commands verify nothing.
    printf x >> mimicway-*.tar.gz
    if "${isolated[@]}" bash "$work/isolated.sh" > /dev/null 2>&1; then
      echo "an altered archive passes" >&2
      exit 1
    fi
    ;;
  *)
    echo "usage: $0 binary <binary> | download" >&2
    exit 2
    ;;
esac
