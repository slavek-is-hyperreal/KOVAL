# Contributing to Koval

**Target Audience:** Developer who knows Rust, wants to contribute.

Welcome! We are excited that you want to contribute to Koval. This brief guide outlines the process, formatting rules, and guidelines for submitting pull requests.

---

## 1. What Contributions are Welcome?

We welcome a wide range of contributions, including:
- **Bug Fixes**: Rectifying issues in the orchestrator server, sqlite integrations, or dynamic Vulkan linkages.
- **Probe Collectors**: Expanding the target diagnostics agent to capture new hardware or kernel characteristics.
- **Forge Rules**: Designing new optimization conditions inside `forge.rs` to support more complex target matching.
- **Documentation**: Improving guides, schemas, or adding deployment blueprints.

To discuss new feature concepts or significant architecture changes before writing code, please open an Issue on our repository.

---

## 2. Prerequisites

To contribute effectively, your local development system must have:
- **Rust Toolchain**: a current stable release (the server's guest image pins 1.101.0; the workspace declares no minimum version and the test container uses `rust:latest`).
- **Docker & Docker Compose**: Used to compile and run tests in an isolated environment with the cross-compilation toolchains.
- **Git**: Used for tracking code updates and branch management.

---

## 3. Running the Test Suite

Every pull request must pass our continuous integration suite ([docs/ci.md](docs/ci.md); it runs `cargo` directly, not in a container). Before committing, you can verify all packages in our isolated testing container:

```bash
docker compose -f docker-compose.test.yml up --build --abort-on-container-exit
```

The compose file passes the host's GPU render nodes (`/dev/dri/...`) into the container (they must exist on the host); adjust the `devices:` entries for your machine, or run `cargo test --workspace` directly. Tests that need a Firecracker host or network access (`KOVAL_TEST_FC=1`, `KOVAL_TEST_NETWORK=1`) are skipped by default. See [docs/development.md](docs/development.md).

---

## 4. Branch Conventions & PRs

- **Branch Naming**: Keep branch names structured and descriptive:
  - Features: `feature/add-temperature-collector`
  - Bug Fixes: `bugfix/fix-direct-io-buffer`
  - Documentation: `docs/update-api-examples`
- **PR Description**: Include a clear description of the problem solved, list the modified files, and confirm that the Docker test suite succeeded.

---

## 5. Coding Standards & Style

To maintain code health across all Koval packages, ensure your changes follow these rules:

- **Formatting**: Format the code you change as `rustfmt` does. Do not run `cargo fmt` over the whole workspace in a feature change: the tree is not rustfmt-clean yet ([docs/ci.md](docs/ci.md#known-state)).
- **Clippy Checks**: Run `cargo clippy --workspace --all-targets -- -D warnings`, as the CI does, to catch optimization or safety issues. Your code must compile with zero compiler warnings.
- **Texts for people** go through `tr!`, `text!` or `word!`, with a Polish translation in the same change: [docs/translations.md](docs/translations.md). Run `scripts/lang.py update`.
- **Failsafe Operations**: **Strictly no calls to `.unwrap()` or `.expect()`** inside non-test libraries or server runtime code. All functions must propagate errors gracefully via standard `Result<T, E>` types to ensure the probe and orchestrator server never panic or crash under unexpected environments.
