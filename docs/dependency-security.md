# Dependency security review for 1.0

The dependency lockfiles are audited separately from the rights of the data
providers and the operating-system packages in the distributed container.
Review date: **1 January 2027**. The RustSec advisory database revision used for
the updated lockfile is `013a20c60ebd033bb2a202ec0b133343eb0e54df`. See
[#386](https://github.com/mtandersson/control-room/issues/386) for the release gate.

## Resolved in the application's locked dependency graph

| Advisory | Actual scope | Change |
| --- | --- | --- |
| [RUSTSEC-2026-0459](https://rustsec.org/advisories/RUSTSEC-2026-0459.html) (CVE-2026-119375) | SQLx links bundled SQLite. Opening a database and sibling WAL supplied by a less trusted writer is the relevant attack surface; ordinary dashboard network requests do not accept database files. | `libsqlite3-sys` 0.30.1 (SQLite 3.46.0) → 0.39.1 ([SQLite 3.54.1](https://sqlite.org/releaselog/3_54_1.html)). SQLx 0.9.1 already supports this dependency range; no SQLx code change or system SQLite substitution. The test queries the actual linked SQLite version and rejects versions before the fix in 3.54.0. |
| [RUSTSEC-2026-0385](https://rustsec.org/advisories/RUSTSEC-2026-0385.html) | The lock contains `ctutils` through the optional `mac` feature of `digest`; the selected features do not enable that dependency, including `cargo tree --target all --all-features -i ctutils`. This is not a demonstrated runtime secret leak. | 0.4.3 → 0.4.4, the first patched release. |
| [GHSA-ghv9-86vm-4v8m](https://github.com/advisories/GHSA-ghv9-86vm-4v8m), [GHSA-w3gc-668g-rf8f](https://github.com/advisories/GHSA-w3gc-668g-rf8f) | Windows command spawning through the development-only OpenAPI generator chain; not bundled into the dashboard runtime. | `cross-spawn` 7.0.6 → 7.1.1 |
| [GHSA-2xrw-5p2q-h55j](https://github.com/advisories/GHSA-2xrw-5p2q-h55j) | YAML parsing in the development-only schema/ref parser; this project generates from its trusted checked-in JSON contract, not uploaded YAML. | `js-yaml` 4.2.0 → 4.3.3 |
| [GHSA-rfgr-cjwv-66j6](https://github.com/advisories/GHSA-rfgr-cjwv-66j6) | Version-range parsing in the development-only generator chain. | `semver` 7.8.4 → 7.8.6 |

The bundled SQLite amalgamation SHA3-256 is
`e2b869d3003b33c942b7dd7063604fbc53553e1b66609570df39b9b7b558ee81`,
matching the upstream 3.54.1 release. Its source ID matches the upstream release
as well. The runtime test checks the actual SQL function, separately from this
source and lockfile review.

The npm overrides are scoped to the exact generator parents because they pin
older dependency versions. Remove the overrides after a reviewed generator
upgrade that uses patched transitive dependencies. The generated OpenAPI and
TypeScript contract remains checked for exact parity, not regenerated from a
new generator version. Both full and production-only npm audit reported zero
vulnerabilities for the updated lockfile; RustSec reported zero vulnerabilities
and two unmaintained-package notices. These results are snapshots, not a
permanent assurance or evidence of exploitability of unrelated dependencies.

## Build tools, database trust and maintenance

The pinned upstream `sqlx-cli` 0.9.1 release has its own lockfile with
`libsqlite3-sys` 0.37.0, unlike the updated application lockfile. The CLI is a
separate development tool, not in the distributed executable or final image.
The project invokes it only against a fresh private temporary database made
from repository migration SQL; it must not be used by the metadata check with
an existing or untrusted database/WAL. Keep the existing exact CLI version and
scratch-only metadata verification, and upgrade the CLI when its upstream
locked dependencies are patched. The application's own SQLite and SQLx macro
dependency are 0.39.1. Do not treat the application audit as a claim about all
separate development tools.

Keep database and backup directories private and accept only trusted snapshots;
never open a database plus WAL from an untrusted source. See [database](database.md)
and [container persistence](container-persistence.md) for storage practices.
Coordinate migration and recovery acceptance with #375 and #376 on the actual
final candidate, including the previous schema/retained rows, SQLite backup
and restore, and rollback.

[RUSTSEC-2026-0543](https://rustsec.org/advisories/RUSTSEC-2026-0543.html)
(`chrono`) and [RUSTSEC-2026-0555](https://rustsec.org/advisories/RUSTSEC-2026-0555.html)
(`chrono-tz`) are upstream maintenance notices, not concrete CVEs. No patched
version is listed. Keep them tracked for a deliberately reviewed transition to
a maintained time library with timezone/DST and historical-time contract tests;
a hurried replacement could itself compromise the analytics. Recheck advisory
data and time-zone maintenance before release and during dependency updates.

The application lockfile review does not cover Debian in the final runtime
image. Repeat the exact-version Debian Security Tracker and notice/source
review from #377 against the tested release image before accepting #380.
Unassigned or open tracker entries need assessment, not an assertion that
all are exploitable. Keep build-image and runtime-image scope separate.
