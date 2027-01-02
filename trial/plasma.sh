#!/bin/bash
# plasma.sh headless <run with the art> | real <run with the packages> "<trials>" | renew <old version> <new version> [<run with the packages>] | public: KDE Plasma's own trials with this checkout, on the temporary branch.
# Their scripts and what they mean: ../../2026-12-29-denetim. Prints the runs. Run it from the checkout.
set -euo pipefail
B=$(cd "$(dirname "$0")/../../2026-12-29-denetim/betikler" && pwd); cd "$(git rev-parse --show-toplevel)"; d=$(mktemp -d)
export GIT_INDEX_FILE=$(mktemp -u); git read-tree HEAD; git add -u; git add crates
put() { git update-index --add --cacheinfo "100644,$(git hash-object -w "$1"),$2"; }
for f in "$B"/*; do case $f in *.yml|*.ipynb|*/tests|*/ones|*pointer_probe.rs) ;; *) [ -f "$f" ] && put "$f" ".github/linux-probe/$(basename "$f")";; esac; done
put "$B/pointer_probe.rs" crates/platform-linux/examples/pointer_probe.rs
case $1 in
  # What builds has to be the packages' own system now; the sessions stay where they are.
  headless) sed -e "s/run-id: [0-9]*/run-id: $2/; s/container: debian:13/container: debian:12/; s/prefix-key: debian-13/prefix-key: debian-12/" "$B/linux-probe.yml" > $d/y; put $d/y .github/workflows/linux-probe.yml;;
  # renew <old version> <new version> [<run with the packages>]: over the published old one; without a run, the published new one, the AppImage over the public feed too.
  renew) deb='{ how: deb, system: "debian:13" }, { how: deb, system: "ubuntu:26.04", machine: arm }'; image='{ how: image, system: "debian:13" }, { how: image, system: "fedora:latest" }, { how: image, system: "fedora:latest", machine: arm }, { how: image, system: "archlinux:latest" }'
    sed "s/OLD_VERSION/$2/; s/NEW_VERSION/$3/; s/PACKAGES_RUN/${4:-}/; s/\[ROWS\]/[$deb$([ -n "${4:-}" ] || echo ", $image")]/" "$B/renew.yml" > $d/y; put $d/y .github/workflows/linux-probe.yml;;
  # public: the published files, each as on its first day.
  public) put "$B/public-files.yml" .github/workflows/linux-probe.yml;;
  real) sed "s/FROM: \"[0-9]*\"/FROM: \"$2\"/" "$B/loop.yml" > $d/y; put $d/y .github/workflows/loop.yml; tr ' ' '\n' <<< "$3" > $d/t; put $d/t .github/linux-probe/tests;;
esac
c=$(git commit-tree "$(git write-tree)" -p HEAD -m "Try Plasma"); rm -f "$GIT_INDEX_FILE"
git push -q --force origin "$c:refs/heads/ci/linux-probe" 2>&1 | grep -v ^remote || true
for _ in $(seq 20); do sleep 4; r=$(gh run list --commit "$c" --limit 3 --json databaseId,workflowName --jq '.[] | "\(.databaseId) \(.workflowName)"'); [ -z "$r" ] || { echo "$r"; exit; }; done
