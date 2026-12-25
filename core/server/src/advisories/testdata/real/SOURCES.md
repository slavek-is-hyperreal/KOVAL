# Real OSV entries, trimmed

Taken from the OSV exports (`osv-vulnerabilities.storage.googleapis.com`) on 2026-12-25. Removed: `details`,
`references`, `published`, `related`, all but the last three `versions`, and in the GIT entry the ranges of other
repositories. The test data are these facts only, kept to test the shapes a real copy has.

| Entry | Source | Licence |
|---|---|---|
| RUSTSEC-2024-0003 | RustSec advisory-db | CC0-1.0 (stated in the entry) |
| GHSA-f67q-wr6w-23jq | GitHub Advisory Database | CC-BY-4.0 (credit: GitHub Advisory Database) |
| DEBIAN-CVE-2025-48384, DSA-5417-1 | Debian Security Tracker, converted for OSV | not stated in the entry; see the OSV list of data sources |
| CVE-2025-48384 | CVE List (cvelistV5), converted for OSV | not stated in the entry; CVE terms of use |

`../lettre/`: the eleven RustSec entries of lettre from 17 November and 9 December 2026 (CC0-1.0), without `details` and
`references`.
