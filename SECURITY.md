# Security policy

## Reporting a vulnerability

Please report vulnerabilities privately through GitHub's **"Report a
vulnerability"** button (Security → Advisories) in this repository. Do not
open a public issue.

In scope:

- the server, CLI and probe code;
- the build sandbox and isolation between jobs and tokens;
- supply-chain integrity: build provenance, signatures and prebuilt probe
  binaries;
- **cryptographic issues**: use of non-FIPS-approved or quantum-vulnerable
  algorithms where an approved one is required, missing encryption, weak
  randomness, misuse of signatures or hashes, and missing algorithm agility.

We aim to acknowledge a report within 7 days and to agree on a disclosure
date with the reporter. Fixes are released before details are published.

## Supported versions

Only the latest release and the `main` branch receive security fixes.
