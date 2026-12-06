# Benchmarks & Binary Size

Comparison of release builds of `goss-rs` (`0.4.10`, Rust `1.99.0`, `opt-level = "s"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`) against the pinned official upstream **Goss `v0.4.10`** Go binary (`3ff92c1224f06c3ee08a17bd58f03948d798b392`, built with Go `1.25.12`).

## Environment & Methodology

- **OS / Kernel**: Linux `6.6.87.2` `x86_64` (Ubuntu 24.04 on WSL2, local `ext4` `/tmp` filesystem)
- **Resources**: 24 logical CPUs, 31 GiB RAM (all binaries executed back-to-back on the same host and identical synthetic fixtures)
- **CLI wall time**: measured via `time.perf_counter()` around `Popen` + `os.wait4` with stdout/stderr redirected to `/dev/null`, after warmup iterations (`2–5` warmups, `15–30` measured runs per scenario).
- **CLI Peak RSS**: measured separately via a minimal compiled C `fork` + `execv` + `wait4` harness (`ru_maxrss`, 7 runs per scenario, reporting median and max) to avoid the parent Python interpreter's ~21 MiB `fork()` RSS floor.
- **HTTP `serve`**: localhost `127.0.0.1` sequential `GET /healthz` (`-f json`) after readiness probe + 10 warmup requests; peak RSS read from `/proc/<pid>/status` (`VmHWM`).
- **Microbenchmarks**: Criterion (`cargo bench --locked --bench engine_bench -- --quick`).

---

## 1. Binary & Release Archive Sizes

Engineering target: **~10 MiB** stripped Linux release binary (without removing TLS, templates, matchers, formatters, or `serve`).

| Target | `goss-rs` Binary (bytes) | `goss-rs` (MiB) | Upstream Go `v0.4.10` (bytes / MiB) | Ratio vs Go | Archive Size (bytes / MiB) | Linking |
| --- | ---: | ---: | --- | ---: | ---: | --- |
| `x86_64-unknown-linux-gnu` | `5,403,888` | **5.15** | `16,007,352` / 15.27 | **0.34× (2.96× smaller)** | `2,478,881` / 2.36 (`.tar.gz`) | Dynamic (`libc`, `libm`, `libgcc_s`) |
| `x86_64-unknown-linux-musl` | `5,534,864` | **5.28** | `16,007,352` / 15.27 | **0.35× (2.89× smaller)** | `2,569,094` / 2.45 (`.tar.gz`) | Static-PIE (`statically linked`) |
| `aarch64-unknown-linux-musl` | `4,592,208` | **4.38** | — (not downloaded) | — | `2,370,881` / 2.26 (`.tar.gz`) | Static (`not a dynamic executable`) |
| `x86_64-pc-windows-gnu` | `4,733,952` | **4.51** | `16,494,592` / 15.73 | **0.29× (3.48× smaller)** | `2,352,780` / 2.24 (`.zip`) | Native PE executable |

*(All four binaries exceed the ~10 MiB target by roughly 2× while retaining full `rustls` + `ring` TLS, native root store + `webpki-roots`, Go `text/template` + Sprig v3, all 16 resources, all 9 formatters, `axum` `serve`, and RFC 1035 DNS.)*

Upstream compressed archive sizes for reference: `goss_0.4.10_linux_x86_64.tar.gz` = `6,340,527` bytes (6.05 MiB); `goss_0.4.10_windows_x86_64.zip` = `6,497,503` bytes (6.20 MiB).

- **Multi-stage `scratch` OCI image** (built in GitHub Actions `Container Image Smoke` with CA certificates, `/etc/passwd`, `/etc/group`, `USER 65532:65532`, and static `musl` binary): **`6,095,432` bytes (`5.81 MiB`)**.

---

## 2. End-to-End CLI Latency (Linux `x86_64`, milliseconds)

### Scenarios

1. **`cold_start_version`** (`n=30`, warmup 5): `goss --version`
2. **`validate_small_50`** (`n=25`, warmup 3): 10 files (`exists`, `filetype`, `contents` regex) + 20 `matching` (`gjson` + `semver-constraint` + `contain-elements`), `-f silent`
3. **`validate_large_1200`** (`n=20`, warmup 3): 200 files (`exists`, `filetype`, `size`, `contents` positive/negative) + 400 `matching` (`and` of `have-prefix`, `contain-substring`, `match-regexp`), `-f silent`
4. **`validate_large_1200_json`** (`n=20`, warmup 3): same 1,200 assertions formatted with `-f json -o sort`
5. **`validate_process_200`** (`n=25`, warmup 3): 200 `process` assertions (`running: true/false`), `-f silent`
6. **`validate_dpkg_10_ext_util`** (`n=15`, warmup 2): 10 `package` assertions invoking external `dpkg-query` (separates OS utility spawn latency from engine overhead)
7. **`render_template_500`** (`n=25`, warmup 3): `range` over 500 items with Sprig `upper`/`lower`/`replace` + `printf` rendered to YAML

### Wall-Clock Summary Table (ms)

| Scenario | Binary | min | **p50** | **p95** | max | mean | stdev | p50 vs Go |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `cold_start_version` | Go `v0.4.10` | 2.680 | **3.111** | 3.381 | 3.851 | 3.110 | 0.214 | 1.00× |
| `cold_start_version` | `goss-rs` GNU | 0.613 | **0.695** | 0.791 | 0.878 | 0.709 | 0.052 | **4.48× faster** |
| `cold_start_version` | `goss-rs` musl | 0.441 | **0.520** | 0.653 | 0.726 | 0.536 | 0.061 | **5.98× faster** |
| `validate_small_50` | Go `v0.4.10` | 3.625 | **3.872** | 4.303 | 4.341 | 3.907 | 0.199 | 1.00× |
| `validate_small_50` | `goss-rs` GNU | 1.985 | **2.146** | 2.485 | 3.313 | 2.209 | 0.265 | **1.80× faster** |
| `validate_small_50` | `goss-rs` musl | 4.783 | **5.659** | 6.285 | 6.806 | 5.687 | 0.420 | 0.68× (see §5) |
| `validate_large_1200` | Go `v0.4.10` | 12.516 | **13.749** | 14.447 | 14.592 | 13.672 | 0.461 | 1.00× |
| `validate_large_1200` | `goss-rs` GNU | 9.767 | **10.425** | 11.745 | 11.894 | 10.673 | 0.680 | **1.32× faster** |
| `validate_large_1200` | `goss-rs` musl | 53.029 | **55.310** | 56.735 | 57.233 | 55.129 | 1.208 | 0.25× (see §5) |
| `validate_large_1200_json` | Go `v0.4.10` | 35.111 | **36.235** | 38.853 | 39.833 | 36.709 | 1.285 | 1.00× |
| `validate_large_1200_json` | `goss-rs` GNU | 14.756 | **16.221** | 18.932 | 19.136 | 16.306 | 1.276 | **2.23× faster** |
| `validate_large_1200_json` | `goss-rs` musl | 71.763 | **74.990** | 77.842 | 79.696 | 75.266 | 1.825 | 0.48× (see §5) |
| `validate_process_200` | Go `v0.4.10` | 4.086 | **4.331** | 4.698 | 4.935 | 4.360 | 0.197 | 1.00× |
| `validate_process_200` | `goss-rs` GNU | 2.323 | **2.820** | 3.565 | 4.472 | 2.886 | 0.449 | **1.54× faster** |
| `validate_process_200` | `goss-rs` musl | 7.249 | **8.281** | 9.223 | 9.423 | 8.377 | 0.541 | 0.52× (see §5) |
| `validate_dpkg_10_ext_util` | Go `v0.4.10` | 10.852 | **13.486** | 47.523 | 57.205 | 22.972 | 15.393 | 1.00× |
| `validate_dpkg_10_ext_util` | `goss-rs` GNU | 11.374 | **11.741** | 12.065 | 12.135 | 11.757 | 0.236 | **1.15× faster** |
| `validate_dpkg_10_ext_util` | `goss-rs` musl | 10.089 | **10.558** | 11.010 | 11.167 | 10.632 | 0.276 | **1.28× faster** |
| `render_template_500` | Go `v0.4.10` | 12.321 | **13.293** | 14.002 | 14.811 | 13.311 | 0.563 | 1.00× |
| `render_template_500` | `goss-rs` GNU | 3.906 | **4.232** | 4.486 | 4.546 | 4.204 | 0.169 | **3.14× faster** |
| `render_template_500` | `goss-rs` musl | 7.181 | **7.430** | 7.882 | 9.555 | 7.533 | 0.456 | **1.79× faster** |

> **Engine overhead vs. external utilities**: On `validate_dpkg_10_ext_util`, both `goss-rs` GNU (~11.7 ms) and musl (~10.6 ms) are dominated by `dpkg-query` subprocess execution rather than engine code, and exhibit tightly bounded tail latency (`stdev` 0.24–0.28 ms vs. 15.39 ms / p95 47.5 ms for Go `v0.4.10`).

### Exact CLI Peak RSS (`ru_maxrss` via C `fork`/`execv`/`wait4`, KiB, `n=7`)

| Scenario | Go `v0.4.10` median (max) | `goss-rs` GNU median (max) | `goss-rs` musl median (max) | GNU vs Go | musl vs Go |
| --- | ---: | ---: | ---: | ---: | ---: |
| `cold_start_version` | 12,288 (12,480) | **4,416** (4,416) | **2,496** (2,496) | 2.78× lower | **4.92× lower** |
| `validate_small_50` | 14,016 (14,016) | **6,144** (6,336) | **4,032** (4,224) | 2.28× lower | **3.48× lower** |
| `validate_large_1200` | 21,120 (21,888) | **11,756** (11,952) | **8,472** (8,472) | 1.80× lower | **2.49× lower** |
| `validate_large_1200_json` | 29,144 (30,336) | **15,024** (15,792) | **12,476** (12,864) | 1.94× lower | **2.34× lower** |
| `validate_process_200` | 14,592 (14,976) | **6,144** (6,336) | **3,840** (3,840) | 2.38× lower | **3.80× lower** |
| `validate_dpkg_10_ext_util` | 15,552 (15,936) | **5,952** (6,144) | **5,952** (5,952) | 2.61× lower | **2.61× lower** |
| `render_template_500` | 21,696 (22,272) | **7,284** (7,284) | **5,364** (5,364) | 2.98× lower | **4.04× lower** |

---

## 3. HTTP Health Endpoint (`goss serve`)

Tested against `validate_small_50` spec (`-f json`, sequential loopback client, 10 warmup requests).

| Mode | Binary | Requests | p50 (ms) | p95 (ms) | mean (ms) | stdev (ms) | Throughput (req/s) | Peak RSS `VmHWM` (KiB) |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Cached (`-c 10s`) | Go `v0.4.10` | 300 | 0.944 | 1.369 | 1.032 | 0.196 | 968.4 | 20,008 (~19.5 MiB) |
| Cached (`-c 10s`) | `goss-rs` GNU | 300 | **0.408** | **0.511** | **0.425** | 0.049 | **2,349.7** (2.43×) | **7,296** (~7.1 MiB) |
| Cached (`-c 10s`) | `goss-rs` musl | 300 | 1.234 | 1.452 | 1.256 | 0.098 | 795.6 (0.82×) | **4,608** (~4.5 MiB) |
| Uncached (`-c 1ms`, 2ms gap) | Go `v0.4.10` | 50 | 1.699 | 1.909 | 1.647 | 0.210 | 265.9 | 20,024 (~19.6 MiB) |
| Uncached (`-c 1ms`, 2ms gap) | `goss-rs` GNU | 50 | **1.482** | 2.004 | **1.551** | 0.384 | **272.8** (1.03×) | **8,832** (~8.6 MiB) |
| Uncached (`-c 1ms`, 2ms gap) | `goss-rs` musl | 50 | 4.990 | 5.923 | 5.091 | 0.461 | 138.6 (0.52×) | **5,880** (~5.7 MiB) |

---

## 4. Criterion Microbenchmarks (`cargo bench --locked --bench engine_bench -- --quick`)

Measured on Linux `x86_64` GNU (`release` profile optimizations):

| Benchmark | Lower bound | Estimate | Upper bound |
| --- | ---: | ---: | ---: |
| `matcher/gjson_nested` | 3.4286 µs | **3.4315 µs** | 3.4323 µs |
| `matcher/have_patterns_200_lines` | 98.870 µs | **99.493 µs** | 99.648 µs |
| `template/render_100_resources` | 26.804 µs | **26.814 µs** | 26.853 µs |
| `config/parse_200_yaml` | 395.09 µs | **396.62 µs** | 397.00 µs |

---

## 5. Analysis of Deviations & Regressions

1. **`goss-rs` GNU outperforms Go `v0.4.10` in every measured scenario**:
   - **1.15× to 4.48× faster** CLI p50 wall time, **2.43× higher** cached HTTP `serve` throughput, **1.80× to 2.98× lower** Peak RSS, and **2.96× smaller** binary (`5.15 MiB` vs `15.27 MiB`).
2. **Explained regression in static `goss-rs` musl on multi-threaded allocation-heavy workloads**:
   - With default `--max-concurrent 50` on a 24-core machine, `goss` spawns `min(24 * 5, 50) = 50` concurrent worker threads.
   - `musl`'s default `mallocng` allocator serializes concurrent heap allocations through coarse-grained locks, whereas `glibc`'s `ptmalloc2` provides per-thread arenas and Go uses per-P thread-local `mcache`.
   - Controlled scaling verification on `validate_large_1200` (`goss-rs` musl, 10 runs each):

   | `--max-concurrent` | `1` | `2` | `4` | `8` | `50` (default) |
   | --- | ---: | ---: | ---: | ---: | ---: |
   | `goss-rs` musl p50 (ms) | **19.39** | 30.84 | 40.64 | 48.37 | 53.49 |

   - Single-threaded or subprocess-bound workloads on `musl` remain faster than Go: `cold_start_version` (**5.98× faster**), `render_template_500` (**1.79× faster**), `validate_dpkg_10_ext_util` (**1.28× faster**), while consuming **2.34× to 4.92× less memory** than Go.
   - **Operational guidance**: Use the `x86_64-unknown-linux-gnu` binary on standard glibc hosts for maximum parallel throughput. Use `x86_64-unknown-linux-musl` in `scratch`/Alpine containers where static linking and lowest memory footprint (`2.4–12.2 MiB`) matter most; pass a lower `--max-concurrent` (e.g. `1`–`4`) on large pure-regex specs if needed. A future optional feature flag enabling `mimalloc` or `tikv-jemallocator` for musl targets would eliminate the `mallocng` contention at a modest binary-size increase (~150–300 KiB).

## 6. Reproducing Benchmarks

```sh
# Criterion microbenchmarks
cargo bench --locked --bench engine_bench

# Release profile tuned for compact self-contained binaries (see Cargo.toml)
cargo build --locked --release --bin goss
```

For end-to-end comparisons against upstream Goss `v0.4.10`, place the verified Go binary (see [UPSTREAM.md](../UPSTREAM.md)) and the stripped Rust binary on the same local filesystem and measure identical specs with stdout discarded.
