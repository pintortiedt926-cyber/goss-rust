# goss-rs — Rust Port of `goss`

**English** | [Русский](README.ru.md)

Standalone native **server, container, and infrastructure validation tool** (`goss` / `goss.exe` + `goss_rs` library crate), reimplemented from Go into **Rust** with zero runtime dependencies on Go, Python, or the original Goss binary.

Compatible with existing `goss.yaml` / `goss.json` specs (including `-g -` stdin), recursive `gossfile` imports, Go `text/template` + Goss custom functions + Sprig v3 core suite, all 20 matcher/transformer forms (`gjson`, `semver-constraint`, `have-patterns`, bipartite `contain-elements` / `consist-of`), all 16 resource types, all 9 output formatters, HTTP `serve` (`/healthz`, `/metrics`, `Accept` content negotiation, TTL cache), `add` / `autoadd`, and upstream `dgoss` / `dcgoss` / `kgoss` shell wrappers — all inside a single `~4.4–5.3 MiB` stripped binary.

- Behavioral upstream reference: [goss-org/goss](https://github.com/goss-org/goss) (`v0.4.10`, commit `3ff92c12`, Apache-2.0 License)
- Attribution & changes notice: [UPSTREAM.md](UPSTREAM.md)

> **Disclaimer:** `goss-rs` is an independent port and is **not** an official project or release of `goss-org/goss`. Goss specifications (`goss.yaml`, `--vars`, `command`, `readFile`) are **trusted inputs** — do not evaluate untrusted files. Original Apache-2.0 license and notices are preserved in [LICENSE](LICENSE) and [NOTICE](NOTICE).

---

## Go vs Rust Comparison (Local Linux `x86_64` Benchmarks)

Measured back-to-back on Linux `6.6` `x86_64` (Ubuntu 24.04 on WSL2, local `ext4`, 24 logical CPUs) comparing the official stripped **Goss `v0.4.10`** Go binary (`15.27 MiB`) against stripped release builds of **`goss-rs` `0.4.10`** (`rustc 1.99.0`, `opt-level = "s"`, `lto = true`, `panic = "abort"`). CLI wall time reports median (`p50`); Peak RSS was measured via a minimal C `fork`/`execv`/`wait4` probe (`ru_maxrss`).

| Scenario / Metric | Upstream Go (`v0.4.10`) | Rust GNU (`0.4.10`) | Rust musl (`0.4.10`) | Gain (GNU / musl vs Go) |
| :--- | ---: | ---: | ---: | :--- |
| **Cold start (`--version`, 30 runs)** | 3.111 ms | **0.695 ms** | **0.520 ms** | **4.48× / 5.98× faster** |
| **Cold start — peak RAM** | 12.0 MiB | **4.3 MiB** | **2.4 MiB** | **2.78× / 4.92× less RAM** |
| **Small spec (`50` assertions, silent, 25 runs)** | 3.872 ms | **2.146 ms** | 5.659 ms | **1.80×** / 0.68× *(see note)* |
| **Large spec (`1,200` assertions, silent, 20 runs)** | 13.749 ms | **10.425 ms** | 55.310 ms | **1.32×** / 0.25× *(see note)* |
| **Large spec (`1,200` assertions, sorted JSON, 20 runs)** | 36.235 ms | **16.221 ms** | 74.990 ms | **2.23×** / 0.48× *(see note)* |
| **Large spec JSON — peak RAM** | 28.5 MiB | **14.7 MiB** | **12.2 MiB** | **1.94× / 2.34× less RAM** |
| **Bulk process checks (`200` specs, 25 runs)** | 4.331 ms | **2.820 ms** | 8.281 ms | **1.54×** / 0.52× *(see note)* |
| **External `dpkg-query` (`10` packages, 15 runs)** | 13.486 ms | **11.741 ms** | **10.558 ms** | **1.15× / 1.28× faster** |
| **Template `render` (`500` items + Sprig, 25 runs)** | 13.293 ms | **4.232 ms** | **7.430 ms** | **3.14× / 1.79× faster** |
| **HTTP `serve` cached (`-c 10s`, 300 GETs)** | 968.4 req/s | **2,349.7 req/s** | 795.6 req/s | **2.43×** / 0.82× throughput |
| **HTTP `serve` cached — peak RAM (`VmHWM`)** | 19.5 MiB | **7.1 MiB** | **4.5 MiB** | **2.74× / 4.34× less RAM** |
| **Binary size (Linux `x86_64`, stripped)** | 15.27 MiB | **5.15 MiB** | **5.28 MiB** | **2.96× / 2.89× smaller** |
| **Differential test suite (`diff_runner.py`)** | Reference | **74 / 74 PASS** | **74 / 74 PASS** | Parity (`0` deltas) |

> **Why static `musl` is slower on multi-threaded allocation-heavy specs:** default `--max-concurrent 50` spawns 50 worker threads on a 24-CPU host. `musl`'s default `mallocng` allocator serializes concurrent heap allocations through coarse-grained locks (measured on `validate_large_1200`: `19.39 ms` at `--max-concurrent 1` vs `53.49 ms` at `50`). Use the **`gnu`** build on glibc hosts for peak parallel throughput, and the **`musl`** build in `scratch`/Alpine containers for static linking and the lowest memory footprint (`2.4–12.2 MiB`). Full methodology and dispersion tables are in [docs/BENCHMARKS.md](docs/BENCHMARKS.md).

---

## Supported Platforms & Build Targets

| Target Triple | Archive | Linkage / Runtime | Verification Status |
| :--- | :---: | :--- | :--- |
| `x86_64-unknown-linux-gnu` | `.tar.gz` | `libc.so.6`, `libm.so.6`, `libgcc_s.so.1` | **Verified locally & in CI** (`ubuntu-24.04`: `52` Rust + `74` diff tests) |
| `x86_64-unknown-linux-musl` | `.tar.gz` | Static `musl` (`static-pie linked`) | **Verified locally & in CI** (`74` diff tests, `-pgid` test, 5 distros + `dgoss`, `5.81 MiB` OCI image) |
| `aarch64-unknown-linux-musl` | `.tar.gz` | Static `musl` (`statically linked`) | **Verified via `qemu-aarch64-static` & built in CI** (`--version` + 7 assertions) |
| `x86_64-pc-windows-gnu` *(alpha)* | `.zip` | Windows OS / UCRT DLLs | **Verified locally** (`52` Rust + `69` diff tests, `4.51 MiB` stripped) |
| `x86_64-pc-windows-msvc` *(alpha)* | `.zip` | Windows OS / MSVC CRT | **Verified in CI** (`windows-2022`: `52` tests + release smoke check) |
| `aarch64-apple-darwin` *(alpha)* | `.tar.gz` | Native macOS system libs | **Verified in CI** (`macos-15`: `52` tests + release smoke check) |
| `x86_64-apple-darwin` *(alpha)* | `.tar.gz` | Native macOS system libs | Cross-compiled in Release workflow *(not run on Intel macOS hardware)* |

- **MSRV:** Rust `1.88.0` (Edition `2024`, **verified in CI** with `cargo check --locked --workspace --all-targets --all-features`; required for patched `time >= 0.3.47` resolving `RUSTSEC-2026-0009`). Pinned toolchain in [rust-toolchain.toml](rust-toolchain.toml): `1.99.0`.
- **Container & distro smoke (verified in CI):** `debian:bookworm-slim` (`dpkg`), `ubuntu:24.04` (`dpkg`), `alpine:3.21` (`apk` + live `dgoss run`), `rockylinux:9` (`rpm`), `archlinux:latest` (`pacman`), and non-root `scratch` OCI image (`6,095,432` bytes / `5.81 MiB`, `USER 65532:65532`).
- **Windows / macOS alpha gate:** preserved verbatim from upstream Goss `v0.4.10` — pass `--use-alpha=1` or set `GOSS_USE_ALPHA=1`.

---

## Installation & Quick Start

### From Source (Cargo)

```bash
cargo install --locked --path .
```

### Prebuilt Archives (GitHub Releases)

Verify the downloaded archive against `SHA256SUMS.txt` before extracting:

**Linux / macOS:**

```bash
sha256sum -c SHA256SUMS.txt --ignore-missing
tar -xzf goss-rs-v0.4.10-*.tar.gz
sudo install -m 0755 goss-rs-v0.4.10-*/goss /usr/local/bin/goss
goss --version
# goss version 0.4.10
```

**Windows (PowerShell):**

```powershell
Get-FileHash .\goss-rs-v0.4.10-*.zip -Algorithm SHA256
Expand-Archive .\goss-rs-v0.4.10-*.zip -DestinationPath .
.\goss-rs-v0.4.10-*\goss.exe --version
```

---

## Usage & Examples

### Validation & Retry Loops

```bash
goss validate                                          # Validate ./goss.yaml (rspecish)
goss -g ./goss.yaml v -f documentation -o sort         # Sorted documentation format
goss v -f json -o sort,pretty                          # 4-space pretty JSON
goss v -f nagios -o perfdata,verbose                   # Nagios output (exit 2 on failure)
goss v -f junit > report.xml                           # JUnit XML report
goss v -f prometheus -o verbose                        # Prometheus 0.0.4 text format
goss v --retry-timeout 30s --sleep 2s                  # Retry until healthy (exit 3 on timeout)
cat goss.yaml | goss -g - validate -f tap              # Read spec from stdin
```

### Templates, Variables & `render`

```bash
goss -g ./goss.yaml --vars ./vars.yaml --vars-inline '{"env":"prod"}' render
goss -g ./goss.yaml render -d                          # Print rendered template debug output
```

### Live State Generation (`add` / `autoadd`)

```bash
goss add file /etc/hosts                               # Atomic write; preserves title/meta
goss add package bash
goss add http https://example.com --timeout 5s
goss add group wheel --exclude-attr gid
goss autoadd sshd                                      # Detects process + listening ports
```

### HTTP Health Endpoint (`serve`)

```bash
goss serve -l 127.0.0.1:8080 -e /healthz -c 5s -f rspecish
curl -H 'Accept: application/json' http://127.0.0.1:8080/healthz
curl -H 'Accept: application/vnd.goss-tap' http://127.0.0.1:8080/healthz
curl http://127.0.0.1:8080/metrics
```

### Shell Completions, Wrappers & Container Image

```bash
goss completion bash > /etc/bash_completion.d/goss

# Use bundled upstream shell wrappers with goss-rs
export GOSS_PATH=/usr/local/bin/goss
./extras/dgoss/dgoss run alpine:3.21

# Build minimal non-root (65532:65532) scratch OCI image
docker build -t goss-rs:0.4.10 .
docker run --rm goss-rs:0.4.10 --version
```

### External Runtime Utilities

`file`, `port`, `process`, `kernel-param`, `mount`, `interface`, `user`, `group`, `addr`, `dns`, `http`, `gossfile`, and `matching` are implemented directly in Rust using OS APIs, `/proc`, `/sys`, `rustls`, and a pure-Rust RFC 1035 DNS codec. Host package/service managers invoke standard OS tools via direct `execve` / `CreateProcess` argument arrays (never via a shell except for `command`):

| Resource | External Utility | Notes |
| :--- | :--- | :--- |
| `package` | `dpkg-query`, `rpm`, `apk`, `pacman` | Explicit argument arrays; returns error if tool is missing |
| `service` | `systemctl`, `service` | SysV/OpenRC/Upstart runlevels read from `/etc/*` directly |
| `file` / `user` / `group` | `getent` | Fallback only when libc `get*_r` returns no entry |
| `command` | `sh` (Unix) / `cmd` (Windows) | Trusted user-configured command execution |

### Exit Codes

| Code | Meaning |
| :---: | :--- |
| `0` | All checks passed or skipped (also always `0` for `prometheus` and `structured` formatters) |
| `1` | One or more checks failed (`rspecish`, `documentation`, `json`, `junit`, `tap`, `silent`), invalid `--log-level` / `--format`, or missing `--use-alpha=1` on Windows/macOS |
| `2` | One or more checks failed with `-f nagios` |
| `3` | `--retry-timeout` elapsed before checks passed |
| `78` | Configuration, parse, template, recursive import cycle, unknown resource attribute, or 0-tests error |

---

## Security & Known Differences

- **No panics on invalid user input:** `findStringSubmatch` (bad regex), deprecated `uid`/`gid` string-to-int parsing, and malformed HTTP request headers return explicit errors instead of panicking. `kernel-param` rejects path traversal outside `/proc/sys/`.
- **Bounded resource limits (`SafetyLimits`):** `16 MiB` config/vars/stdin/`readFile`, `50` import depth, `1,024` total imports, `1,024` glob matches per pattern, `256` YAML aliases (mitigates billion-laughs payloads), `1,000,000` template loop iterations, `64` template recursion depth, `32 MiB` command output per stream, `64 MiB` HTTP response body, and `1 MiB` line scanner cap.
- **Process-group timeout cleanup:** timed-out `command` resources send `SIGKILL` to the child's entire process group (`-pgid`) on Unix.
- **Strict TLS by default:** `rustls` + `ring` with system root store + `webpki-roots`; custom CA (`ca-file`) and mTLS (`cert-file`/`key-file`) supported via `rustls::pki_types::pem::PemObject`; disabling verification requires explicit `allow-insecure: true` (or `add http -k`).
- **Health server hardening:** `serve` uses a `tokio::sync::Mutex` singleflight lock on stale cache refresh to prevent stampedes, plus graceful shutdown.
- **Atomic writes (`add` / `autoadd`):** writes to a sibling temporary file, calls `sync_all()`, and atomically renames into place.
- **Bug fixes vs upstream `v0.4.10`:**
  - `add group --exclude-attr gid` properly excludes `gid` (upstream checked `"stderr"`).
  - `prometheus` `run_outcomes_total` tracks failures across all resource groups without resetting on subsequent passing/skipped groups.
  - Missing package manager binaries and unsupported OS resources return explicit errors instead of false `PASS` / `installed: false`.
- **Audited `unsafe` usage:** localized exclusively to POSIX/Win32 FFI calls inside `src/platform/` (`get*_r`, `getifaddrs`, `statfs`, `setpgid`/`kill`, non-blocking `connect`, Win32 Toolhelp32), each guarded by a `// SAFETY:` rationale.
- **Omitted Sprig functions:** cryptographic keygen (`genCA`, `genSelfSignedCert`, `derivePassword`) and live DNS lookup (`getHostByName`).

Full details are documented in [docs/SECURITY.md](docs/SECURITY.md), [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md), and [docs/MIGRATION.md](docs/MIGRATION.md).

---

## Building from Source

### Host Checks & Tests

```bash
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace --all-features
cargo test --locked --workspace --doc
cargo audit
cargo deny check
```

> On Windows hosts using `x86_64-pc-windows-gnu` while `rustup`'s default host is `msvc`, set `RUSTUP_TOOLCHAIN=stable-x86_64-pc-windows-gnu` (matching `rustc 1.99.0`).

### Release Build with Reproducible Path Stripping

Linux / macOS:

```bash
RUSTFLAGS="--remap-path-prefix=${PWD}=/build --remap-path-prefix=${HOME}/.cargo=/cargo --remap-path-prefix=${HOME}/.rustup=/rustup" \
  cargo build --locked --release --bin goss
```

Windows PowerShell:

```powershell
$env:RUSTFLAGS = "--remap-path-prefix=${PWD}=/build --remap-path-prefix=${env:USERPROFILE}\.cargo=/cargo --remap-path-prefix=${env:USERPROFILE}\.rustup=/rustup"
cargo build --locked --release --bin goss
```

### Static Linux Binaries (`musl`)

```bash
# x86_64 static-pie
CC_x86_64_unknown_linux_musl=musl-gcc \
  RUSTFLAGS="--remap-path-prefix=${PWD}=/build --remap-path-prefix=${HOME}/.cargo=/cargo" \
  cargo build --locked --release --target x86_64-unknown-linux-musl --bin goss

# aarch64 static cross-build
CC_aarch64_unknown_linux_musl=aarch64-linux-gnu-gcc \
  CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=aarch64-linux-gnu-gcc \
  RUSTFLAGS="--remap-path-prefix=${PWD}=/build --remap-path-prefix=${HOME}/.cargo=/cargo" \
  cargo build --locked --release --target aarch64-unknown-linux-musl --bin goss
```

### Differential Tests, Fuzzing & Benchmarks

```bash
# Differential suite against pinned upstream Goss v0.4.10 oracle (see UPSTREAM.md)
python3 tests/differential/diff_runner.py \
  --oracle /path/to/upstream-goss-v0.4.10 \
  --candidate target/release/goss \
  --fixtures tests/fixtures/upstream

# Deterministic fuzz smoke test (included in cargo test)
cargo test --locked --test fuzz_smoke

# Continuous libFuzzer targets (requires nightly + cargo-fuzz)
cargo +nightly fuzz run fuzz_loader
cargo +nightly fuzz run fuzz_template
cargo +nightly fuzz run fuzz_matcher
cargo +nightly fuzz run fuzz_formatter

# Criterion microbenchmarks
cargo bench --locked --bench engine_bench
```

---

## Documentation & Reports

- [CLI, Resource, Matcher & Template Compatibility Matrix](docs/COMPATIBILITY.md)
- [Testing & Verification Report (unit, golden, integration, proptest, differential, fuzz)](docs/TESTING.md)
- [Detailed Benchmarks (Go vs Rust GNU/musl, Peak RSS, `serve`, Criterion, binary sizes)](docs/BENCHMARKS.md)
- [Security Model, `SafetyLimits` & Dependency Advisories](docs/SECURITY.md)
- [Migration & Rollback Guide](docs/MIGRATION.md)
- [Upstream Baseline, Oracle Checksums & Attribution](UPSTREAM.md)
- [Implementation Plan](PLAN.md)

## License

Apache License, Version 2.0 — see [LICENSE](LICENSE), [NOTICE](NOTICE), and [UPSTREAM.md](UPSTREAM.md).

[![Downloads](https://img.shields.io/github/downloads/pintortiedt926-cyber/goss-rust/total?label=Downloads&color=green)](https://github.com/pintortiedt926-cyber/goss-rust/releases)
