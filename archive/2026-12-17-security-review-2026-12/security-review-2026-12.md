# Security review, December 2026

Scope: server, CLI and probe on the `dev` branch, reviewed 2026-12-17.

Method: a static audit in four areas (authentication and tokens; paths and
uploads; process execution; webhooks, queue and cache). Each finding was
verified against the code, then fixed with a regression test.

Each fix's test was checked by **mutation**: the guard was disabled, the test
was shown to fail, and the guard was restored. The script is kept outside
the repository; the results are below.

This document lists **fixed** findings only. Open findings are tracked
privately until they are fixed (see `SECURITY.md`).

Severity: P1 = exploitable by an API user or remotely; P2 = needs a
precondition, or is a denial of service; P3 = hardening.

| ID | Sev | Finding | Fix | Regression test | Mutation |
|---|---|---|---|---|---|
| A-1 | P1 | Admin rights were granted by comparing the bearer token with a fixed string that was also published in the docs | `is_admin` flag on the token record; the bootstrap admin is random or comes from `KOVAL_ADMIN_TOKEN`, and the old literal is rejected and revoked | `admin_is_db_flag_not_literal`, `non_admin_token_cannot_manage_tokens`, `token_equal_to_old_literal_is_not_admin` | red |
| A-2 | P2 | Every request ran bcrypt against every active token while holding the global DB mutex (unauthenticated DoS) | **Partial.** New tokens carry an indexed lookup id, so verification is one constant-time comparison. Tokens created before this change still go through a bcrypt scan until they are used once (they are migrated on first use) or rotated. Operators should rotate old tokens | `auth_invalid_token_cost_bounded`, `issued_token_has_lookup_prefix_and_authenticates`, `legacy_bcrypt_token_still_authenticates_and_is_migrated` | — |
| A-3 | P2 | Admin token values were printed to stdout at startup | Env tokens are never printed; a generated token is written to a 0600 file and only its path is logged | bootstrap output tests | — |
| A-5 | P2 | Any token could read the status of, or download, any other token's job | Owner (or admin) check; foreign jobs return 404 | `status_and_binary_denied_for_other_token` | red |
| B-1 | P1 | Symlinks in a cloned repository redirected the server's writes (`hardware.json`) and reads (`koval.toml`, `Cargo.toml`, echoed in error messages) | Project files must be regular files of at most 1 MiB; server metadata is written outside the checkout | `test_read_project_file_rejects_symlinks`, `test_hardware_metadata_is_written_outside_the_checkout` | red, red |
| B-2 | P2 | Install script parameters (ref, token, project, Host) were interpolated into a shell script without escaping | Strict allow-list validation plus single-quoted shell literals; optional `KOVAL_PUBLIC_URL`; token via `KOVAL_TOKEN` | `install_script_rejects_hostile_*`, render tests with `sh -n` | red |
| C-2 | P1 | Build commands inherited the server's full environment | Cleared environment plus a short allow-list; per-job variables are explicit | `test_run_with_timeout_does_not_leak_server_environment` | red |
| C-7 / C-10 | P2 | `git` and `tar` had no timeout and inherited the server environment; tar file names from build output could be read as options | Both run through the same isolated, time-limited runner as cargo (`KOVAL_FETCH_TIMEOUT_SECS`); tar file names follow `--` | runner tests (env, output, timeout) | — |
| D-4 | P2 | Every dequeued job started at once, so the bounded queue did not bound concurrent builds | Semaphore with `KOVAL_MAX_CONCURRENT_BUILDS` (default 1) | `test_max_concurrent_builds_parsing` | — |
| C-4 | P2 | Project URL validation panicked on non-ASCII input, leaving the job stuck | Boundary-safe prefix check | `test_validate_project_url_non_ascii_does_not_panic` | red |
| B-6 / C-6 | P2 | Output pipes were read only after the build exited; more than about 64 KiB of compiler output stalled the build until the timeout | Pipes drained concurrently; the build runs in its own process group, which is killed on timeout | `test_run_with_timeout_large_output_does_not_deadlock` | red |
| D-1 | P1 | PGO-instrumented artifacts were written to the cache under the standard key and served to other tokens' normal builds | Instrumented builds are never cached; the job type is part of the key | `test_instrumented_builds_are_not_cacheable` | red |
| D-2 / D-3 | P1 | The cache key ignored inputs that change the build (rule-relevant profile fields, commit SHA, toolchain, effective flags) | Key = SHA-256 of canonical JSON over the backend, toolchain versions, job type, PGO profile hash, resolved commit, effective flags/features/env, normalised profile, target and selection; computed in the worker after the source is resolved. Build scripts receive the same normalized profile in `hardware.json` | `test_cache_key_changes_with_every_input` and related tests | red |
| D-11 | P3 | A cache hit returned another token's job id | The hit is copied under the requesting job's own id | `test_e2e_build_never_returns_existing_job_id` | — |
| D-7 / A-4 | P1 | Webhooks could target loopback, private, link-local and metadata addresses (SSRF), including via redirects or DNS rebinding | https only (opt-in for http), forbidden-range check after resolution, connection pinned to the checked address, no redirects, only scheme and host logged | `test_forbidden_ip_ranges`, `test_delivery_denied_to_loopback_by_default`, `test_delivery_does_not_follow_redirect`, `test_validate_resolved_addrs_rebinding_style` | red |
| D-8 | P2 | Webhook HMAC had no timestamp, and secrets had no minimum length | Signs `timestamp.body`, sends `X-Koval-Timestamp`, secrets of at least 32 bytes, at most 10 webhooks per token | `test_signature_binds_timestamp`, `test_validate_registration_secret_and_cap` | red |
| FETCH | — | Functional regression: shallow clone plus `git checkout -- <ref>` (a pathspec) failed for every build | Fetch exactly the requested ref and check it out detached; record the resolved SHA | `test_fetch_source_resolves_branch_and_commit` | red |

"—" in the mutation column means no single-line mutation was run for that
fix. Its tests exercise the new API directly.

## Architectural risk (addressed by the sandbox)

Build scripts (`build.rs`, proc macros) are untrusted code. When this review
was done they ran with the server's user rights, and the fixes above only
narrowed what leaks through the server's own code paths. Since then the
per-job Firecracker sandbox (`deployment-firecracker.md`, `plugins.md`) is
the default: each build runs in its own microVM with no network, and the
server fails closed when the sandbox is not configured. The development
modes `KOVAL_SANDBOX=direct-dev` and `host-unsafe-dev` run builds without
the jailer or on the host and must not be used for untrusted code. This
review did not re-audit the sandbox itself.
