#!/usr/bin/env bash
# Pushes what scripts/install-channels.mjs wrote for one package manager to the repository that package manager reads:
#
#   TOKEN=… scripts/publish-channel.sh <directory written for it> <owner/repository> <version> [<branch>]
#
# The token needs to write the contents of that repository, and nothing else. Without a branch, the default one gets the
# commit. With one (winget: a fork of microsoft/winget-pkgs), that branch gets it, for a pull request that a maintainer
# opens. Files already there as they are written make no commit.
set -euo pipefail

[ $# -ge 3 ] || { sed -n '4p' "$0" | cut -c3- >&2; exit 2; }
files=$(cd "$1" && pwd) repository=$2 version=$3 branch=${4:-}
server=${GIT_SERVER:-https://github.com}

# In the environment of git rather than among its arguments or in the clone's configuration.
export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0="http.$server/.extraheader"
GIT_CONFIG_VALUE_0="AUTHORIZATION: basic $(printf 'x-access-token:%s' "$TOKEN" | base64 | tr -d '\n')"
export GIT_CONFIG_VALUE_0 GIT_TERMINAL_PROMPT=0

clone=$(mktemp -d)
trap 'rm -rf "$clone"' EXIT
# Without the files of the other packages: winget-pkgs has hundreds of thousands.
git clone --quiet --depth 1 --filter=blob:none --sparse "$server/$repository.git" "$clone"
cd "$clone"
[ -z "$branch" ] || git switch --quiet --create "$branch"
(cd "$files" && find . -type f -print0) | while IFS= read -r -d '' file; do
  mkdir -p "$(dirname "$file")"
  cp "$files/$file" "$file"
  git add --sparse "$file"
done
if git diff --cached --quiet; then
  echo "$repository already has Mimicway $version."
  exit 0
fi
git -c user.name='github-actions[bot]' -c user.email='41898282+github-actions[bot]@users.noreply.github.com' \
  commit --quiet --message "Mimicway $version"
if [ -z "$branch" ]; then
  git push --quiet origin HEAD
else
  # Run again for the same version, it replaces what it pushed itself.
  git push --quiet --force origin "HEAD:refs/heads/$branch"
  echo "Open the pull request: https://github.com/microsoft/winget-pkgs/compare/master...${repository%%/*}:$branch"
fi
echo "$repository has Mimicway $version."
