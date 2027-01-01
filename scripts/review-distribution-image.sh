#!/usr/bin/env bash
# Inventory a TESTED public image only; no network or private volume is mounted.
# Optional Debian tracker JSON is acquired separately from the official source.
# This is a review aid, not a licence/source offer or a zero-CVE certificate.
set -euo pipefail
image=${1:?tested public image required}
out=${2:?new output directory required}
tracker=${3:-}
mkdir -p "$out"
if [[ -n $(ls -A "$out") ]]; then
  echo 'Use an empty output directory' >&2; exit 1
fi
docker image inspect "$image" --format '{{.Id}} {{ index .Config.Labels "org.opencontainers.image.revision" }}' > "$out/image-id-and-revision.txt"
# Inspect names, never log environment values. This concerns the application's
# known key settings, not a general secret scanner (build context is separate).
if docker image inspect "$image" --format '{{range .Config.Env}}{{println .}}{{end}}' |
  awk -F= '$1 ~ /^(ENTSOE|FINGRID|REBASE_GRID|EPIAS_USERNAME|EPIAS_PASSWORD)$/ { found=1 } END { exit !found }'; then
  echo 'Provider credential environment name present in the image' >&2; exit 1
fi
# Run only image-supplied metadata utilities with no network or host volumes.
run=(docker run --rm --network none --read-only --cap-drop ALL --security-opt no-new-privileges)
"${run[@]}" --entrypoint /bin/sh "$image" -ec '
  test "$(id -u)" = 10001
  test -z "$(ls -A /data)"
  test -r /usr/share/doc/control-room/LICENSE
  test -r /usr/share/doc/control-room/third-party-licenses.txt
  for section in vite svelte esm-env echarts assets axum "Rust standard library"; do
      grep -q "^===== $section[ :]" /usr/share/doc/control-room/third-party-licenses.txt
  done
  for binary in $(dpkg-query -W -f="\${binary:Package}\n"); do
      name=${binary%%:*}
      if [ ! -r "/usr/share/doc/$name/copyright" ]; then
          echo "Missing Debian copyright notice for $binary" >&2; exit 1
      fi
  done
  dpkg-query -W -f="\${binary:Package}\t\${Version}\t\${source:Package}\t\${source:Version}\n"
' > "$out/debian-packages.tsv"
"${run[@]}" --entrypoint /bin/sh "$image" -ec 'sha256sum /usr/share/doc/control-room/third-party-licenses.txt; cat /etc/os-release' > "$out/notices-and-os.txt"
# Source versions differ from binary versions (e.g. binNMU +bN). A distributor
# needs the exact matching SOURCE, not the latest source of its binary name.
cut -f3,4 "$out/debian-packages.tsv" | LC_ALL=C sort -u > "$out/debian-source-versions.tsv"
test -s "$out/debian-source-versions.tsv"
printf 'Verified non-root image metadata, empty data directory and notices for %s Debian binaries / %s source versions.\n' "$(wc -l < "$out/debian-packages.tsv")" "$(wc -l < "$out/debian-source-versions.tsv")"
if [[ -z "$tracker" ]]; then
  echo 'No tracker snapshot supplied; security review not run.'
  exit 0
fi
sha256sum "$tracker" > "$out/debian-security-tracker.sha256"
# Debian's tracker keys are source names and release suite; resolved issues
# with a later fixed version still need comparison against the installed one.
# Use Debian's actual version comparator inside the exact image (handles epoch,
# tildes and revision ordering). Don't take CVSS or exploitability as proven.
python3 - "$out/debian-source-versions.tsv" "$tracker" > "$out/debian-security-candidates.tsv" <<'PY'
import json, sys
packages = [tuple(row.rstrip('\n').split('\t')) for row in open(sys.argv[1])]
tracker = json.load(open(sys.argv[2]))
for source, version in packages:
    for issue, value in tracker.get(source, {}).items():
        entry = value.get('releases', {}).get('bookworm', {})
        status = entry.get('status', '')
        fixed = entry.get('fixed_version') or '-'
        urgency = entry.get('urgency') or 'unknown'
        if status not in ('resolved', 'open', 'undetermined') or fixed == '0':
            continue
        fields = (source, version, issue, status, fixed, urgency)
        if not all(isinstance(field, str) and field and not any(c in field for c in '\t\n\r|') for field in fields):
            raise ValueError('Malformed tracker field')
        print('|'.join(fields))
PY
"${run[@]}" -i --entrypoint /bin/sh "$image" -ec '
  while IFS="|" read -r source installed issue status fixed urgency; do
      if [ "$status" = resolved ]; then
          # A resolved tracker entry without a usable fixed version is not
          # evidence that this installed source is vulnerable or safe.
          if [ "$fixed" = "-" ]; then
              status=needs-triage
          elif dpkg --compare-versions "$installed" lt "$fixed"; then
              status=update-available
          else
              continue
          fi
      fi
      printf "%s\t%s\t%s\t%s\t%s\t%s\n" "$source" "$installed" "$issue" "$status" "$fixed" "$urgency"
  done
' < "$out/debian-security-candidates.tsv" > "$out/debian-security-review.tsv"
# Entries are source-level candidates only; runtime applicability and Debian's
# no-DSA/limited-support decisions need human triage before a release assertion.
awk -F '\t' '{ c[$4 "/" $6]++ } END { for (k in c) print k, c[k] }' "$out/debian-security-review.tsv" | LC_ALL=C sort
printf '%s remaining source-version tracker entries for triage.\n' "$(wc -l < "$out/debian-security-review.tsv")"
