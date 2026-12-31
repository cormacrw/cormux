#!/usr/bin/env bash
# Sets the app version in the four files that carry it:
#   scripts/bump-version.sh            bumps the patch number (0.1.33 -> 0.1.34)
#   scripts/bump-version.sh 0.2.0      sets an exact version
# The Nightly workflow runs it with no argument; run it by hand for a minor or
# major bump, and the workflow's next run releases that version as is.
set -euo pipefail
cd "$(dirname "$0")/.."

current=$(node -p "require('./src-tauri/tauri.conf.json').version")
next=${1:-}
if [ -z "$next" ]; then
  IFS=. read -r major minor patch <<<"$current"
  next="$major.$minor.$((patch + 1))"
fi
if ! [[ $next =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "Expected a version like 1.2.3, got '$next'." >&2
  exit 1
fi

export CURRENT="$current" NEXT="$next"
# Each substitution dies if it finds nothing, so a file that drifted out of
# sync fails the bump instead of being skipped.
perl -0777 -pi -e 's/^(\s*"version":\s*")\Q$ENV{CURRENT}\E"/${1}$ENV{NEXT}"/m or die "No version $ENV{CURRENT} in $ARGV\n"' \
  package.json src-tauri/tauri.conf.json
perl -0777 -pi -e 's/^version = "\Q$ENV{CURRENT}\E"$/version = "$ENV{NEXT}"/m or die "No version $ENV{CURRENT} in $ARGV\n"' \
  src-tauri/Cargo.toml
perl -0777 -pi -e 's/(\[\[package\]\]\nname = "cormux"\nversion = ")\Q$ENV{CURRENT}\E"/${1}$ENV{NEXT}"/ or die "No cormux $ENV{CURRENT} in $ARGV\n"' \
  src-tauri/Cargo.lock

echo "$current -> $next"
