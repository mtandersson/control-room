# Release verification evidence (#13)

This records a specific local baseline; it is not a production deployment
or proof that all later changes, live providers or prices are ready.

## Exact integrated baseline

The independently reviewed baseline was main commit
`f8d467ee29e867ca6e4c85d0676e2944cda2d4ce`, tree
`0537af15df1bc66463d49cc4f48685f7e11b1522`. Its exact unmodified Dockerfile
built a local test image with OCI revision label and image ID
`sha256:c76585231767dfc4171a2be616cf2c503c23d6184b9dc797b7fd4b5de8ee2a37`
(98,740,358 bytes uncompressed image size). No image was pushed or deployed.
The build was capped at 2 CPU cores and 5 GiB per build container; that is
not the runtime resource limit.

- Actual context sentinel test and fresh empty named-volume double-mount
  smoke passed: UID/GID 10001, data directory mode 0700, private 0600 probe.
- Default network-disabled image: one non-root app process, no database, no
  collection, embedded UI, 53 approximate zones, 50 available synthetic price
  readings, 100 illustrative flow pairs, equal snapshot after SIGTERM/restart.
- Invented V1/V2 fixture database (441 invented observations, no provider
  measurements): rollback-journal read-only filesystem mount, V2 WAL directory
  with SQLite read-only connection, 3 authorized pilot series, no-store
  responses, 12 documented gaps in V2 versus unavailable V1 intervals, clean
  restart and forced read-only process termination. Main-file checksums
  unchanged. SQLite-aware restored V2 backup passed integrity and history reads.
- Unrelated version-labelled database and invalid scheduled configuration
  rejected without mutation or leaking the configured path. No actual
  scheduled provider request was initiated.
- 43 focused offline Rust tests passed for bounded windows, server Retry-After,
  timeout/retry without advancing cursors, cancellation, rights, revision
  knowledge time, V1/V2 migration, documented gaps and mock scheduler commit
  sharing actual Store with history. A separate SQLite engine crash probe
  verified uncommitted rollback and committed record survival.

The later `writer_crash` regression in [Storage](storage.md) covers a genuine
app Store writer transaction and online backup under the V3-capable source
baseline `de2054319c467bd11fce3f48a2ed8a224f28a52f`. It does not silently
extend the earlier image verification to V3 or later named-link adapters.

## Local runtime measurements

Three fresh containers from the same **f8d467e** image, default synthetic mode,
network disabled, local HTTP inside the container. Medians on one development
host with other workloads not controlled:

| Measure | Observed median |
| --- | ---: |
| Docker run to readiness (including container startup) | 270 ms |
| App process idle RSS | 4,836 KiB (~4.7 MiB) |
| App idle CPU over each 10.1 s sample | no measurable tick (10 ms resolution) |
| 100 sequential full synthetic snapshots, including shell probe overhead | 0.156 s (~641 requests/s) |
| App CPU time for those 100 snapshots (coarse clock ticks) | 0.02 s |
| App RSS after 100 snapshots | 5,136 KiB (~5.0 MiB) |
| Thread count | 17 |

Three fresh isolated, headless Chromium profiles (1440×1000, forced
SwiftShader software WebGL, only loopback HTTP):

| Measure | Observed median |
| --- | ---: |
| First contentful paint | 388 ms |
| Map, price chart and data ready (includes CDP polling) | 761 ms |
| One interval replay update | 173 ms |
| JS heap used after replay | 16.09 MiB |

Chrome process-group RSS sums were about 1 GiB across 11 processes, including
the software renderer and shared mappings counted more than once. That is
not proportional set size (PSS), application backend memory, or a hardware-GPU
benchmark. These observations are not latency/throughput guarantees, load
tests of provider ingestion, or a current live-market capacity estimate.

## Final combined V3 image verification

A second exact build covered the integrated named-link history backend and UI:
main commit `f02a9722b6c998823bce28c21056166363c539fb`, tree
`610b2ac0c07ff7fd666e6d523dd66e62cc770e51`. The unmodified Dockerfile
built local image
`sha256:f61722baaf6c576767096768aaf2ce39a28377a22a0edcd0ac5f01431d3bf727`
(99,160,430 bytes uncompressed image size), labelled with that exact revision.
Its release compile took 68 seconds at the same build resource cap.
The next main revision, `52bb05b60b2a99eea00c09ad327882f0f3ffcc1d`,
changed only rights documentation; runtime, frontend, Docker, dependency,
test and CI inputs were byte-identical. No image was pushed or deployed.

- Context sentinel and repeated private empty-volume mount checks passed.
  The network-disabled default remained one non-root app process (UID/GID
  10001), no database or provider requests, embedded UI, and the same
  53/50/100 synthetic demo after a graceful restart.
- Invented V1/V2, restored V2 and WAL-directory read-only history tests
  passed again, preserving main database hashes and distinguishing unavailable
  from documented missing intervals. The V3 check added **only invented
  observations** to a copy of the fixture, using the actual schema migration.
  V3 integrity and foreign-key checks passed.
- Separate network-disabled, read-only V3 mounts returned exactly 3 Nordic
  series, 8 NESO named-link product series, or 11 combined series with the
  respective explicit flags. All history responses were `no-store`;
  disabled/ungranted products returned 404. Distinct archive/daily readings,
  true zero, explicit reported-missing null, absent daily observations and
  documented gaps were kept separate. The independent synthetic snapshot
  was identical across all modes. File checksums were unchanged through
  SIGTERM, combined-mode SIGKILL and read-only restart.
- Invalid CLI source IDs, too-old new scheduler start, mismatching database
  paths and scheduled named-link read flags were rejected without creating
  a database. Unrelated database rejection remained generic and unmodified.
  The outage/retry/scheduler tests used mocks, not a live schedule.
- The actual Store-backed online-backup/abrupt-writer-recovery regression
  (merged commit `c6348ff`, PR #80) passed independent review and CI:
  observed a writer lock before and after the online snapshot, terminated
  the test writer, verified integrity and atomic row/checkpoint recovery,
  then resumed both original and restored stores. This is process-crash
  coverage, not power-loss or storage-device failure certification.

The tested commands for the reproducible build and basic local smoke are:

~~~sh
revision=$(git rev-parse HEAD)
docker build --label "org.opencontainers.image.revision=$revision" \
  -t control-room:verification .
bash scripts/docker-context-smoke.sh "$revision"
bash scripts/container-smoke.sh control-room:verification
~~~

Use a clean checkout and disposable fixtures only. These three commands cover
the image, build-context and basic demo/volume probes, not the extended
manual V1–V3 history and performance probes described above. The latter used
no actual user data, and the browser probes used a disposable internal Docker
network with a fixed localhost forwarder. The repository's automated
history/browser and crash tests provide repeatable invented-only coverage.

Three fresh default network-disabled containers and three fresh headless
Chromium profiles (1440×1000, SwiftShader, only loopback browser HTTP, zero
uncaught browser errors) produced:

| Measure | Observed median |
| --- | ---: |
| Docker run to readiness | 273 ms |
| App idle RSS | 4,836 KiB (~4.7 MiB) |
| App idle CPU over each 10.1 s sample | no measurable tick (10 ms resolution) |
| 100 full sequential snapshots including probe overhead | 0.156 s (~642 requests/s) |
| App CPU time for those snapshots | 0.01 s |
| App RSS after batch | 5,256 KiB (~5.1 MiB) |
| Map, price chart and data ready | 751 ms |
| First contentful paint | 388 ms |
| One interval replay update | 178 ms |
| JS heap after replay | 16.57 MiB |

Browser group RSS remained about 1 GiB across 11 processes, with shared
memory counted multiple times, not backend memory or PSS. Timing includes
probe/polling and the local forwarder; host conditions were uncontrolled,
so this is a smoke sample rather than a speed-up or scalability claim.

Compared with the first verified image, both lockfiles and package manifests
were byte-identical. All 91 installed Debian package/version/architecture
entries and the readable copyright-file SHA-256 for each installed package
were unchanged. The earlier lock-based package inventory therefore still
applies; no dependency delta was found. This is not a legal certification,
a byte-level attestation of everything distributed, or an own-project
licence choice.

The validated scope is the synthetic demo and explicitly configured,
rights-gated retained history; source availability, live ingestion, market
prices, forecasts, aggregation permissions, wider coverage, production
deployment and operator backup/recovery remain separate. The project code
licence and distribution/notice obligations below remain unresolved release
gates tracked separately in [#85](https://github.com/mtandersson/control-room/issues/85).

> Since this audit the project code was released under the [MIT licence](../LICENSE)
> and the image build now bundles third-party notices. The statements below about
> a missing code licence describe the audited revision.

## Locked dependency and licence inventory

The **f8d467e** lock resolution and actual image were audited offline through
existing tooling. This is a package inventory, not byte-level shipped-code
attestation, a legal review or a choice among disjunctive licences.

| Inventory | Count and coverage |
| --- | --- |
| Cargo.lock registry crates | 223; all declare licence metadata |
| Linux x86_64 normal graph | 160 registry crates |
| Additional Linux normal/build graph crates | 7 |
| Other target/dev lock entries | 56 |
| npm lock entries (all targets/build resolution) | 122; all declare licences; 91 dev-only |
| Installed Debian runtime packages | 91; all have copyright notices in image; 78 structured Licence tags, 13 free-form notices |

Cargo and npm declare primarily permissive licence expressions. The only Cargo
lock declaration containing LGPL is `r-efi` with MIT/Apache/LGPL alternatives;
it was outside the Linux normal/build graphs. Six older Cargo declarations use
legacy slash conventions: preserve those declarations verbatim and review the
underlying texts instead of reinterpreting them as SPDX. Debian includes GPL-
family software; its package notices are separate from application dependencies.
Counts do not establish redistribution compliance. npm's generated SBOM is
CycloneDX 1.5; a manually assembled Cargo CycloneDX lock graph passed structural
cross-reference checks but was not externally schema certified.

The project has no selected code licence yet. Public visibility is not an
open-source licence grant. Preserve and verify licence text and attribution
obligations for distributed Rust/JS, Debian runtime packages, Electricity Spot
geometry (CC BY 4.0), Natural Earth and optional OSM or PMTiles context under
their separate conditions. Inventory does not replace third-party notice
bundling, source-offer obligations, actual distribution review or data rights.

### Reproduce a sanitized public inventory

From the exact clean source checkout and identified local image, collect
offline metadata privately (the raw Cargo JSON and tree can contain local
paths, so **do not publish them**):

~~~sh
umask 077
audit=$(mktemp -d)
cargo metadata --format-version 1 --locked --offline >"$audit/cargo-raw.json"
cargo tree --locked --offline --target x86_64-unknown-linux-gnu \
  --edges normal --prefix none --format '{p}' >"$audit/linux-normal-raw.txt"
cargo tree --locked --offline --target x86_64-unknown-linux-gnu \
  --edges normal,build --prefix none --format '{p}' >"$audit/linux-build-raw.txt"
(cd frontend && npm sbom --offline --package-lock-only \
  --sbom-format=cyclonedx --sbom-type=application) >"$audit/npm-raw.cdx.json"
~~~

Derive public Cargo component records by joining registry packages from
metadata to Cargo.lock on exact name/version/source. Retain only public name,
version, registry identity, lock SHA-256 checksum, declared licence expression
(or unstructured legacy licence label), and graph phase; do not copy manifest,
target or workspace paths. Derive dependency edges by mapping metadata
resolve-node IDs to name/version component references instead of exposing local
package IDs. A Cargo PURL can be constructed from registry crate name/version,
using a distinct application root. The following minimal deterministic
inventory emits only public fields (the two graph files stay private):

~~~sh
python3 - "$audit" <<'PY'
import json, pathlib, re, sys, tomllib
a = pathlib.Path(sys.argv[1])
m = json.loads((a / "cargo-raw.json").read_text())
l = tomllib.loads(pathlib.Path("Cargo.lock").read_text())
lock = {(p["name"], p["version"], p["source"]): p for p in l["package"] if "source" in p}
def graph(name):
    return set(re.findall(r"^(\S+) v(\S+)",
                          (a / name).read_text(), re.M))
normal = graph("linux-normal-raw.txt")
build = graph("linux-build-raw.txt")
rows = []
for p in m["packages"]:
    source = p.get("source")
    if not source:
        continue
    # This baseline uses crates.io only; fail closed if a future checkout
    # introduces a private registry/source requiring separate review.
    assert source == "registry+https://github.com/rust-lang/crates.io-index"
    name, version = p["name"], p["version"]
    entry = lock[(name, version, source)]
    key = (name, version)
    rows.append(dict(name=name, version=version, source=source,
                     checksum_sha256=entry["checksum"],
                     declared_license=p.get("license"),
                     phase="linux-normal" if key in normal else
                           "linux-build" if key in build else "locked-other"))
assert len(rows) == len(lock)
rows.sort(key=lambda r: (r["name"], r["version"]))
out = json.dumps(rows, indent=2, sort_keys=True) + "\n"
assert not re.search(r"/(?:home|tmp|workspace|Users)/|file://|path\+file:", out)
(a / "cargo-public-inventory.json").write_text(out)
PY
~~~

For npm, retain public registry package identity, versions, integrity hashes,
license and build/dev scope from the lock or generated SBOM. Strip any
local-path metadata; run-specific serial number/time can be omitted from a
deterministic comparison. Validate component references resolve, counts match
the lock and no file URLs, private registries or credentials are present
before sharing. Lock components include dev and other platforms; they are
not a list of exactly the bytes embedded in a bundled runtime.

For the Debian image use a temporary network-disabled container (the local
tag must refer to the exact image being audited):

~~~sh
IMAGE=control-room:local
docker run --rm --network none --entrypoint /bin/sh "$IMAGE" -ec \
  'dpkg-query -W -f="\${binary:Package}\t\${Version}\t\${Architecture}\t\${Status}\n" |
    grep "install ok installed$"'
~~~

For each package, read its copyright file under `/usr/share/doc` and record
any `License:` summary lines. Mark free-form or missing notices explicitly;
the tag summary is not a normalized SPDX expression or a substitute for
reading the full copyright file. Delete raw metadata after review. Do not copy
data directories, credentials, operator records, raw provider responses,
machine-specific cache paths or local deployment config into an inventory.
