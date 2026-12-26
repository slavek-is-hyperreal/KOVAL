# Cryptographic inventory

This is step 1 of the NSA's post-quantum guidance (2026-12-02): an inventory
of cryptographic dependencies. Keep this file up to date whenever
cryptography is added or changed. Last checked against the code on 2026-12-19; the
"Plan" column describes planned work, not current behaviour. The decisions that
this inventory serves are in `roadmap.md` ("Decisions in force").

| Use | Today | Quantum / AI risk | Plan |
|---|---|---|---|
| Artifact checksums (`/build/:id/status`, `install.sh`) | SHA-256; the signed provenance statement carries SHA-384 and SHA-512 (`provenance.md`) | Low (hash; Grover halves the margin) | Add SHA-384/SHA-512 to the status API and keep SHA-256 for compatibility |
| Build provenance signatures | ML-DSA-87 **and** SLH-DSA-SHA2-256s on every statement and log checkpoint, both required; DSSE envelope, context `koval-dsse-v1`; crates `fips204` 0.5.2 / `fips205` 0.5.0 (pure Rust, not audited); keys by `server admin provenance-keys`, key ids `koval:<alg>:sha384:<hex>` | Low (two PQ schemes on different mathematics and hash families); residual risk: unaudited implementations | LMS on an HSM for CNSA 2.0 strict; a FIPS 140-3 validated module (`provenance.md`) |
| Provenance transparency log | RFC 6962 tree hashing with SHA-512 (`rfc6962-sha512`), leaf `sha512:<statement digest>`, checkpoints signed as above | Low (hash-only tree) | Consistency proofs, witnesses |
| Prebuilt probe binaries (`core/server/src/assets/probe_*`, served at `GET /probe/static/{arch}`) | unsigned, committed to git; `install.sh` runs them without a signature check | supply chain | Build in CI, publish SHA-384 + PQ attestation, verify in `install.sh` |
| Break-glass tokens at rest | SHA-256 of a 128-bit random secret (`sha256$` prefix; token form `koval_<16 hex id>_<32 hex secret>`), compared in constant time; they expire within 24 h | Low | Move to SHA-384 with an algorithm prefix (format is already tagged) |
| Login tokens (Keycloak JWT) verified by the server (`core/server/src/oidc.rs`) | One algorithm for the provider: ES384 (ECDSA P-384, SHA-384), or RS256 (RSA of 2048 to 8192 bits) where the role file says so (`roles.md`); `core/server/src/jwt.rs` over ring; `none` and `HS*` never accepted; ES256, EdDSA and Ed25519 are refused by configuration (`KOVAL_OIDC_ALGS`, default `ES384`) | P-384 is interim: a 256-bit curve is treated as broken (`roadmap.md`), P-384 is not yet post-quantum | Keep P-384 with fast rotation until an OIDC provider can sign with a post-quantum algorithm; then add it to the allow-list |
| Keycloak token-signing keys (`deploy/keycloak/rotate-keys.sh`) | Generated ECDSA P-384 keys, realm default `ES384`; rotated when older than 6 hours (default `ROTATE_EVERY=21600`), old keys stay passive for 1 hour (`GRACE=3600`) | Same as above | Same as above |
| Second factor: the key of a computer (`formats/provenance/src/proof.rs`, `clients/client/src/key.rs`) | ML-DSA-87, signed for person, act and server address; in a file under AES-256-GCM with a key from Argon2id (64 MiB, 3 rounds, 32 bytes of salt) | Low | The gate and the approval of acts take it next |
| Second factor: one-time codes of the administrator at rest (`core/server/src/factors.rs`) | HMAC-SHA-384 under a random key of 256 bits that lies outside the database; compared in constant time; 40 random bits, 10 minutes | Low | Keep |
| Token lookup keys and OIDC subject ids | `h` + the first 16 hex characters of SHA-256 of the token (a non-secret database index); `oidc$` + SHA-256 of the subject | None (identifiers, not secrets) | Keep |
| Build cache key and lockfile digest (`core/server/src/cache.rs`, `fetch.rs`) | SHA-256 | Low (identifiers for caching, not a security boundary today) | Move to SHA-384 together with the artifact digests |
| Webhook signatures | HMAC-SHA256 over `timestamp.body`, headers `X-Koval-Timestamp` and `X-Koval-Signature` (`sha256=<hex>`) | Low (symmetric) | Add `X-Koval-Signature-Alg`, default HMAC-SHA-384 (CNSA 2.0) |
| Outbound TLS (webhooks, CLI to server, mail to administrators) | rustls (reqwest 0.12, `rustls-tls`), classical key exchange | **High** for recorded traffic (harvest now, decrypt later) | rustls with the aws-lc-rs provider and hybrid X25519MLKEM768; ML-KEM-1024 when available (CNSA 2.0) |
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
