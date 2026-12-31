# Cryptographic inventory

This is step 1 of the NSA's post-quantum guidance (2026-12-02): an inventory
of cryptographic dependencies. Keep this file up to date whenever
cryptography is added or changed. Last checked against the code on 2026-12-19 (outgoing TLS: 2026-12-31); the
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
| Outbound TLS of our own programs: server (webhooks, identity provider, `[[fetch]]`, advisories, mail), `koval`, panel; one place, `formats/tls` | rustls 0.23 with aws-lc-rs. Offered: SecP384r1MLKEM1024, X25519MLKEM768, P-384, in this order (mail: X25519MLKEM768 first); key shares over HTTPS only for the two hybrids. X25519 alone and P-256 are not offered, so a server that knows nothing else is refused, with two exceptions that put them last: `[[fetch]]` and the digests `koval` works out for it (public files; the first are compared with a digest, the second give the digest, so there the connection alone vouches; github.com knew nothing else on 2026-12-31), and mail with `KOVAL_SMTP_OLD_CURVES=1`. TLS 1.2 has no hybrids: P-384, and no server with a P-256 certificate. Certificates and the signatures of servers: RSA from 2048 bits, ECDSA P-256/P-384/P-521, Ed25519, ML-DSA | Low with a hybrid (rests on ML-KEM); **high** for recorded traffic with a server that knows only P-384, TLS 1.2 or an old curve. Certificates: a forged one works only during the connection, so nothing recorded is lost, but the public authorities still sign with RSA-2048 and P-256 | Drop P-384 alone and TLS 1.2 when the servers we need have hybrids; take fewer signature kinds when the public authorities issue ML-DSA |
| Inbound TLS to the server | none in Koval; plain HTTP behind a reverse proxy, whose settings are in [install.md](install.md#key-exchanges-in-the-web-server) | depends on the proxy | Keep the settings there up to date |
| Source fetch (`git` over https), dependencies of a build (`cargo`), `curl` in `install.sh` | not ours: the TLS library of the system or of the tool decides; commit ids are SHA-1 | TLS: high; SHA-1: collision-prone | Allow-listed sources, verify signed commits/tags when required, record the resolved commit; SHA-256 object format repos where possible |
| Plugin and toolchain images | checksum from the same origin (e.g. Firecracker release SHA256) | supply chain | Verify upstream signatures where they exist (minisign for Zig, PGP for kernel.org); pin digests in configuration |
| Kernel sources (linux-kernel plugin) | not yet | — | kernel.org tarball + PGP signature check, pinned version |

Regulatory context:

- NIST, [Cryptographic Algorithm Transitions](https://csrc.nist.gov/projects/crypto-transitions)
  (2026-12-30; its dates replace those of SP 800-131A and IR 8547):
  - now: elliptic curves below 384 bits, P-256 and Ed25519 among them, are
    deprecated, and NIST recommends leaving them now;
  - after 2027-12-31: they are disallowed, except to verify signatures and
    recompute keys for what is already protected;
  - after 2028-12-31: RSA and the curves from 384 bits up are deprecated;
  - after 2032-12-31: public-key algorithms that a quantum computer breaks are
    planned to be generally disallowed.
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
