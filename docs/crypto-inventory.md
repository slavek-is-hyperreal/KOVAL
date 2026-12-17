# Cryptographic inventory

This is step 1 of the NSA's post-quantum guidance (2026-12-02): an inventory
of cryptographic dependencies. Keep this file up to date whenever
cryptography is added or changed.

| Use | Today | Quantum / AI risk | Plan |
|---|---|---|---|
| Artifact checksums (`/build/:id/status`, `install.sh`) | SHA-256 | Low (hash; Grover halves the margin) | Add SHA-384/SHA-512 (CNSA 2.0) and keep SHA-256 for compatibility |
| Build provenance signatures | none | none signed today; unsigned artifacts can be swapped | ML-DSA-87 + SLH-DSA-SHA2-256s composite, LMS on an HSM for CNSA 2.0 strict (`provenance.md`) |
| Prebuilt probe binaries (`server/src/assets/probe_*`) | unsigned, committed to git | supply chain | Build in CI, publish SHA-384 + PQ attestation, verify in `install.sh` |
| API tokens at rest | SHA-256 of a 128-bit random secret (`sha256$`), legacy bcrypt | Low | Move to SHA-384 with an algorithm prefix (format is already tagged) |
| Webhook signatures | HMAC-SHA256 over `timestamp.body` | Low (symmetric) | Add `X-Koval-Signature-Alg`, default HMAC-SHA-384 (CNSA 2.0) |
| Outbound TLS (webhooks, CLI to server) | rustls (reqwest 0.12), classical key exchange | **High** for recorded traffic (harvest now, decrypt later) | rustls with the aws-lc-rs provider and hybrid X25519MLKEM768; ML-KEM-1024 when available (CNSA 2.0) |
| Inbound TLS to the server | none in Koval; plain HTTP behind a reverse proxy | depends on the proxy | Document a PQ-capable terminator (hybrid ML-KEM) as a deployment requirement |
| Source fetch (`git` over https) | system git + its TLS library; commit ids are SHA-1 | TLS: high; SHA-1: collision-prone | Allow-listed sources, verify signed commits/tags when required, record the resolved commit; SHA-256 object format repos where possible |
| Plugin and toolchain images | checksum from the same origin (e.g. Firecracker release SHA256) | supply chain | Verify upstream signatures where they exist (minisign for Zig, PGP for kernel.org); pin digests in configuration |
| Kernel sources (linux-kernel plugin) | not yet | — | kernel.org tarball + PGP signature check, pinned version |

Regulatory context:

- NSA (2026-12-02): an immediate transition for NSS; prioritise CNSA 2.0;
  inventory; quantum-resistant firmware and software signatures;
  cryptographic agility.
- EO 14412: PQC key establishment by 2030-12-31 and PQC digital signatures
  by 2031-12-31 for federal HVAs and high-impact systems; FIPS compliance,
  including PQC, for covered contractors by 2030-12-31 (proposed FAR rule);
  CBOM guidance from CISA; vulnerability disclosure programmes that include
  cryptographic issues (see `SECURITY.md`).

Cryptographic agility rules:

- Every stored hash, signature and HMAC carries an algorithm identifier.
- Verifiers take a policy (the required algorithms), not hard-coded
  algorithms.
- Keys have ids and support overlap periods for rotation.
