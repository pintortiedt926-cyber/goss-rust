# Upstream Reference

`goss-rs` is an independent native Rust implementation compatible with Goss. It is **not** the official Goss distribution.

## Pinned Upstream Release

| Field | Value |
| --- | --- |
| Upstream repository | https://github.com/goss-org/goss |
| Release tag | `v0.4.10` |
| Annotated tag object SHA | `a8fbcf1c2a27488283dc95c9d3aea311c3b5ec6f` |
| Target commit SHA | `3ff92c1224f06c3ee08a17bd58f03948d798b392` |
| Release published | `2026-07-26T18:32:19Z` |
| Upstream Go version (`go.mod`) | `go 1.25.12` |
| License | Apache-2.0 |

### Verified Oracle Release Archives (`goss_0.4.10_SHA256SUMS`)

| Archive | Size (bytes) | SHA-256 |
| --- | ---: | --- |
| `goss_0.4.10_linux_x86_64.tar.gz` | 6,340,527 | `26e365428946294bcec0c61d867bb3c8349f39feb3d0e6f59084e98632785cc7` |
| `goss_0.4.10_windows_x86_64.zip` | 6,497,503 | `d4627639a75d52c26436add069553dbdae9fc4045dd832f26c70736f2f26f458` |

Extracted oracle binary sizes:

- Linux `x86_64` (`goss`): `16,007,352` bytes (~15.27 MiB)
- Windows `x86_64` (`goss.exe`): `16,494,592` bytes (~15.73 MiB)

## Build Toolchain

| Component | Version |
| --- | --- |
| Rust edition | `2024` |
| Minimum Supported Rust Version (MSRV) | `1.88.0` (required for patched `time >= 0.3.47`, `RUSTSEC-2026-0009`) |
| Pinned `rust-toolchain.toml` channel | `1.99.0` |
| Tested `rustc` / `cargo` (Windows & Linux x86_64) | `1.99.0` (`b940084d7 2026-09-28`) |
| `git` | `2.55.0` |

## Reproducing the Upstream Baseline

```sh
git clone --depth 1 --branch v0.4.10 https://github.com/goss-org/goss.git upstream-goss
cd upstream-goss
git rev-parse HEAD  # 3ff92c1224f06c3ee08a17bd58f03948d798b392
```

To obtain the verified Linux `x86_64` oracle binary for differential tests and benchmarks:

```sh
curl -fsSLO https://github.com/goss-org/goss/releases/download/v0.4.10/goss_0.4.10_SHA256SUMS
curl -fsSLO https://github.com/goss-org/goss/releases/download/v0.4.10/goss_0.4.10_linux_x86_64.tar.gz
grep goss_0.4.10_linux_x86_64.tar.gz goss_0.4.10_SHA256SUMS | sha256sum -c -
tar -xzf goss_0.4.10_linux_x86_64.tar.gz
./goss --version  # goss version 0.4.10
```

## Runtime Dependencies & External Utilities

The `goss` binary itself is a self-contained native Rust executable and requires no Go, Python, or original Goss binary at runtime.

For checks that query host-specific package or service managers, `goss` invokes the same standard OS utilities as upstream Goss with explicit argument arrays (never via a shell):

| Resource | External Utility | Notes |
| --- | --- | --- |
| `package` (Debian/Ubuntu) | `dpkg-query` | `-f '${Status} ${Version}\n' -W <name>` |
| `package` (RPM) | `rpm` | `-q --nosignature --nohdrchk --nodigest --qf ... <name>` |
| `package` (Alpine) | `apk` | `version <name>` |
| `package` (Arch) | `pacman` | `-Q --color never --noconfirm <name>` |
| `service` (systemd) | `systemctl` | `-q is-enabled` / `is-active` / `list-unit-files --type=service` |
| `service` (SysV/OpenRC/Upstart) | `service` | `<name> status` (enabled/runlevels read from `/etc/rc*.d`, `/etc/runlevels`, `/etc/init`) |
| `file` (UID/GID fallback) | `getent` | Used only when libc `getpwuid_r`/`getgrgid_r` returns no entry |
| `command` | `sh` (Unix) / `cmd` (Windows) | Runs user-configured trusted command strings (`sh -c` / `cmd /c`) |

`port`, `process`, `kernel-param`, `mount`, `interface`, `user`, `group`, `addr`, `dns`, `http`, `file`, `gossfile`, and `matching` are implemented directly in Rust using OS APIs, `/proc`, `/sys`, and native network/TLS codecs.

## Changes Notice (Apache-2.0 Section 4(b))

- Core engine, CLI, template engine, matcher engine, resource validators, system providers, output formatters, HTTP health server, and `add`/`autoadd` generator are clean-room native Rust implementations matching Goss `v0.4.10` behavior.
- Shell wrappers in `extras/dgoss`, `extras/dcgoss`, `extras/kgoss` are copied verbatim from upstream `v0.4.10` unless explicitly annotated.
- Upstream golden fixtures in `tests/fixtures/upstream/` are copied from `testdata/` of upstream `v0.4.10` under Apache-2.0.
- Intended safety hardening differences from upstream are documented in [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md#intended-security-and-safety-differences).
