# goss-rs — порт `goss` на Rust

[English](README.md) | **Русский**

Автономный нативный инструмент **валидации серверов, контейнеров и инфраструктуры** (`goss` / `goss.exe` + библиотека `goss_rs`), реализованный с нуля на **Rust** без runtime-зависимостей от Go, Python и оригинального бинарника Goss.

Совместим с существующими спецификациями `goss.yaml` / `goss.json` (включая `-g -` stdin), рекурсивным импортом `gossfile`, шаблонизатором Go `text/template` + функциями Goss + базовым набором Sprig v3, всеми 20 формами matchers/transformers (`gjson`, `semver-constraint`, `have-patterns`, двудольным сопоставлением `contain-elements` / `consist-of`), всеми 16 типами ресурсов, всеми 9 форматтерами вывода, HTTP-режимом `serve` (`/healthz`, `/metrics`, согласование `Accept`, TTL-кеш), командами `add` / `autoadd` и оригинальными shell-обёртками `dgoss` / `dcgoss` / `kgoss` — в одном компактном бинарнике размером `~4.4–5.3 MiB`.

- Базовый Go-оригинал (поведенческий эталон): [goss-org/goss](https://github.com/goss-org/goss) (`v0.4.10`, коммит `3ff92c12`, лицензия Apache-2.0)
- Атрибуция и уведомление об изменениях: [UPSTREAM.md](UPSTREAM.md)

> **Дисклеймер:** `goss-rs` — независимый порт, **не** являющийся официальным проектом или релизом `goss-org/goss`. Файлы спецификаций (`goss.yaml`, `--vars`, `command`, `readFile`) являются **доверенным вводом** — не запускайте проверки на недоверенных файлах. Оригинальная лицензия Apache-2.0 и уведомления сохранены в [LICENSE](LICENSE) и [NOTICE](NOTICE).

---

## Сравнение Go и Rust (локальные замеры на Linux `x86_64`)

Замеры выполнены последовательно на одной машине Linux `6.6` `x86_64` (Ubuntu 24.04 в WSL2, локальный `ext4`, 24 логических CPU): официальный stripped-бинарник **Goss `v0.4.10`** (`15.27 MiB`) против release-сборок **`goss-rs` `0.4.10`** (`rustc 1.99.0`, `opt-level = "s"`, `lto = true`, `panic = "abort"`). Для CLI указана медиана (`p50`); пиковый RSS измерен через минимальный C-хелпер `fork`/`execv`/`wait4` (`ru_maxrss`).

| Сценарий / показатель | Оригинал Go (`v0.4.10`) | Rust GNU (`0.4.10`) | Rust musl (`0.4.10`) | Выигрыш (GNU / musl к Go) |
| :--- | ---: | ---: | ---: | :--- |
| **Холодный старт (`--version`, 30 запусков)** | 3.111 мс | **0.695 мс** | **0.520 мс** | **в 4.48× / 5.98× быстрее** |
| **Холодный старт — пик RAM** | 12.0 MiB | **4.3 MiB** | **2.4 MiB** | **в 2.78× / 4.92× меньше RAM** |
| **Малая спека (`50` проверок, silent, 25 запусков)** | 3.872 мс | **2.146 мс** | 5.659 мс | **1.80×** / 0.68× *(см. прим.)* |
| **Крупная спека (`1 200` проверок, silent, 20 запусков)** | 13.749 мс | **10.425 мс** | 55.310 мс | **1.32×** / 0.25× *(см. прим.)* |
| **Крупная спека (`1 200` проверок, sorted JSON, 20 запусков)** | 36.235 мс | **16.221 мс** | 74.990 мс | **2.23×** / 0.48× *(см. прим.)* |
| **Крупная спека JSON — пик RAM** | 28.5 MiB | **14.7 MiB** | **12.2 MiB** | **в 1.94× / 2.34× меньше RAM** |
| **Массовые `process` (`200` проверок, 25 запусков)** | 4.331 мс | **2.820 мс** | 8.281 мс | **1.54×** / 0.52× *(см. прим.)* |
| **Внешний `dpkg-query` (`10` пакетов, 15 запусков)** | 13.486 мс | **11.741 мс** | **10.558 мс** | **в 1.15× / 1.28× быстрее** |
| **Рендер шаблона (`500` элементов + Sprig, 25 запусков)** | 13.293 мс | **4.232 мс** | **7.430 мс** | **в 3.14× / 1.79× быстрее** |
| **HTTP `serve` с кешем (`-c 10s`, 300 GET)** | 968.4 req/s | **2 349.7 req/s** | 795.6 req/s | **2.43×** / 0.82× throughput |
| **HTTP `serve` с кешем — пик RAM (`VmHWM`)** | 19.5 MiB | **7.1 MiB** | **4.5 MiB** | **в 2.74× / 4.34× меньше RAM** |
| **Размер бинарника (Linux `x86_64`, stripped)** | 15.27 MiB | **5.15 MiB** | **5.28 MiB** | **в 2.96× / 2.89× меньше** |
| **Дифференциальные тесты (`diff_runner.py`)** | Эталон | **74 / 74 PASS** | **74 / 74 PASS** | Паритет (`0` расхождений) |

> **Почему статический `musl` медленнее на многопоточных allocation-heavy спеках:** значение по умолчанию `--max-concurrent 50` создаёт 50 рабочих потоков на 24-ядерной машине. Стандартный аллокатор `musl` (`mallocng`) сериализует параллельные выделения памяти глобальной блокировкой (замер на `validate_large_1200`: `19.39 мс` при `--max-concurrent 1` против `53.49 мс` при `50`). Для максимальной многопоточной скорости на glibc-хостах используйте сборку **`gnu`**, а для `scratch`/Alpine-контейнеров и минимального потребления памяти (`2.4–12.2 MiB`) — статическую сборку **`musl`**. Полная методика и разброс: [docs/BENCHMARKS.md](docs/BENCHMARKS.md).

---

## Поддерживаемые платформы и цели сборки

| Цель (Target Triple) | Архив | Связывание / Runtime | Статус проверки |
| :--- | :---: | :--- | :--- |
| `x86_64-unknown-linux-gnu` | `.tar.gz` | `libc.so.6`, `libm.so.6`, `libgcc_s.so.1` | **Проверено локально и в CI** (`ubuntu-24.04`: `52` Rust + `74` diff-теста) |
| `x86_64-unknown-linux-musl` | `.tar.gz` | Статический `musl` (`static-pie linked`) | **Проверено локально и в CI** (`74` diff-теста, `-pgid`, 5 дистрибутивов + `dgoss`, `5.81 MiB` OCI-образ) |
| `aarch64-unknown-linux-musl` | `.tar.gz` | Статический `musl` (`statically linked`) | **Проверено через `qemu-aarch64-static` и собрано в CI** (`--version` + 7 проверок) |
| `x86_64-pc-windows-gnu` *(alpha)* | `.zip` | Windows OS / UCRT DLL | **Проверено локально** (`52` Rust + `69` diff-тестов, `4.51 MiB` stripped) |
| `x86_64-pc-windows-msvc` *(alpha)* | `.zip` | Windows OS / MSVC CRT | **Проверено в CI** (`windows-2022`: `52` теста + release smoke) |
| `aarch64-apple-darwin` *(alpha)* | `.tar.gz` | Системные библиотеки macOS | **Проверено в CI** (`macos-15`: `52` теста + release smoke) |
| `x86_64-apple-darwin` *(alpha)* | `.tar.gz` | Системные библиотеки macOS | Кросс-компилируется в Release workflow *(без запуска на Intel macOS)* |

- **MSRV:** Rust `1.88.0` (Edition `2024`, **проверено в CI** через `cargo check --locked --workspace --all-targets --all-features`; требуется для `time >= 0.3.47`, закрывающей `RUSTSEC-2026-0009`). Закреплённый toolchain в [rust-toolchain.toml](rust-toolchain.toml): `1.99.0`.
- **Контейнеры и дистрибутивы (проверено в CI):** `debian:bookworm-slim` (`dpkg`), `ubuntu:24.04` (`dpkg`), `alpine:3.21` (`apk` + живой `dgoss run`), `rockylinux:9` (`rpm`), `archlinux:latest` (`pacman`), а также non-root `scratch` OCI-образ (`6 095 432` Б / `5.81 MiB`, `USER 65532:65532`).
- **Alpha-флаг на Windows / macOS:** сохранён по контракту upstream Goss `v0.4.10` — передавайте `--use-alpha=1` или `GOSS_USE_ALPHA=1`.

---

## Установка и быстрый старт

### Из исходников (Cargo)

```bash
cargo install --locked --path .
```

### Готовые архивы (GitHub Releases)

Перед распаковкой проверьте контрольную сумму по `SHA256SUMS.txt`:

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

## Примеры использования

### Валидация и повторы (`validate`)

```bash
goss validate                                          # Проверка ./goss.yaml (rspecish)
goss -g ./goss.yaml v -f documentation -o sort         # Отсортированный вывод documentation
goss v -f json -o sort,pretty                          # Форматированный JSON (4 пробела)
goss v -f nagios -o perfdata,verbose                   # Nagios (код возврата 2 при ошибке)
goss v -f junit > report.xml                           # Отчёт JUnit XML
goss v -f prometheus -o verbose                        # Метрики Prometheus 0.0.4
goss v --retry-timeout 30s --sleep 2s                  # Повторы до успеха (код 3 по таймауту)
cat goss.yaml | goss -g - validate -f tap              # Чтение спецификации из stdin
```

### Шаблоны, переменные и `render`

```bash
goss -g ./goss.yaml --vars ./vars.yaml --vars-inline '{"env":"prod"}' render
goss -g ./goss.yaml render -d                          # Отладочный вывод после text/template
```

### Генерация из состояния хоста (`add` / `autoadd`)

```bash
goss add file /etc/hosts                               # Атомарная запись; сохраняет title/meta
goss add package bash
goss add http https://example.com --timeout 5s
goss add group wheel --exclude-attr gid
goss autoadd sshd                                      # Процесс + его слушающие порты
```

### HTTP health endpoint (`serve`)

```bash
goss serve -l 127.0.0.1:8080 -e /healthz -c 5s -f rspecish
curl -H 'Accept: application/json' http://127.0.0.1:8080/healthz
curl -H 'Accept: application/vnd.goss-tap' http://127.0.0.1:8080/healthz
curl http://127.0.0.1:8080/metrics
```

### Автодополнение, контейнерные обёртки и OCI-образ

```bash
goss completion bash > /etc/bash_completion.d/goss

# Использование оригинальных shell-обёрток с goss-rs
export GOSS_PATH=/usr/local/bin/goss
./extras/dgoss/dgoss run alpine:3.21

# Сборка минимального non-root (65532:65532) scratch OCI-образа
docker build -t goss-rs:0.4.10 .
docker run --rm goss-rs:0.4.10 --version
```

### Внешние системные утилиты

Ресурсы `file`, `port`, `process`, `kernel-param`, `mount`, `interface`, `user`, `group`, `addr`, `dns`, `http`, `gossfile` и `matching` реализованы напрямую на Rust (OS API, `/proc`, `/sys`, `rustls`, RFC 1035 DNS). Для пакетных и сервисных менеджеров вызываются штатные утилиты ОС с явным массивом аргументов (без shell, кроме ресурса `command`):

| Ресурс | Внешняя утилита | Примечание |
| :--- | :--- | :--- |
| `package` | `dpkg-query`, `rpm`, `apk`, `pacman` | Прямой запуск с массивом аргументов; ошибка при отсутствии утилиты |
| `service` | `systemctl`, `service` | Runlevels для SysV/OpenRC/Upstart читаются напрямую из `/etc/*` |
| `file` / `user` / `group` | `getent` | Только fallback, если libc `get*_r` не вернул запись |
| `command` | `sh` (Unix) / `cmd` (Windows) | Доверенные команды из спецификации пользователя |

### Коды возврата

| Код | Значение |
| :---: | :--- |
| `0` | Все проверки пройдены или пропущены (а также всегда `0` для форматтеров `prometheus` и `structured`) |
| `1` | Есть проваленные проверки (`rspecish`, `documentation`, `json`, `junit`, `tap`, `silent`), неверный `--log-level` / `--format` или отсутствует `--use-alpha=1` на Windows/macOS |
| `2` | Есть проваленные проверки в режиме `-f nagios` |
| `3` | Истёк `--retry-timeout` |
| `78` | Ошибка загрузки/разбора конфигурации, шаблона, цикл импортов, неизвестный атрибут ресурса или 0 тестов |

---

## Безопасность и известные отличия

- **Без паник на некорректном вводе:** `findStringSubmatch` (неверный regex), устаревший парсинг строковых `uid`/`gid` и некорректные HTTP-заголовки возвращают ошибки вместо паники. `kernel-param` блокирует обход каталогов за пределы `/proc/sys/`.
- **Жёсткие лимиты (`SafetyLimits`):** `16 MiB` на конфиг/vars/stdin/`readFile`, глубина импорта `50`, `1 024` импортируемых файлов, `1 024` совпадений glob, `256` YAML-алиасов (защита от «billion laughs»), `1 000 000` итераций цикла и глубина `64` в шаблонах, `32 MiB` stdout/stderr команды, `64 MiB` тела HTTP-ответа, `1 MiB` на строку в `have-patterns`.
- **Очистка дочерних процессов по таймауту:** при превышении `timeout` в `command` на Unix отправляется `SIGKILL` всей группе процессов (`-pgid`).
- **Строгий TLS по умолчанию:** `rustls` + `ring` с системным хранилищем корней + `webpki-roots`; `ca-file` и mTLS (`cert-file`/`key-file`) через `rustls::pki_types::pem::PemObject`; отключение проверки возможно только явно (`allow-insecure: true` или `add http -k`).
- **Защита `serve` от cache stampede:** обновление истёкшего кеша координируется через `tokio::sync::Mutex` (singleflight); поддержан graceful shutdown.
- **Атомарная запись (`add` / `autoadd`):** запись во временный файл рядом с целевым, `sync_all()` и атомарное переименование.
- **Исправления относительно upstream `v0.4.10`:**
  - `add group --exclude-attr gid` корректно исключает `gid` (в оригинале была опечатка `"stderr"`).
  - `prometheus` `run_outcomes_total` не сбрасывает провал предыдущей группы ресурсов при последующей успешной/пропущенной группе.
  - Отсутствующий пакетный менеджер и неподдерживаемые ресурсы ОС возвращают явную ошибку вместо ложного `PASS` / `installed: false`.
- **Контролируемый `unsafe`:** используется только в FFI-обёртках POSIX/Win32 внутри `src/platform/`, каждый блок снабжён комментарием `// SAFETY:`.
- **Не включённые функции Sprig:** генерация криптографических ключей (`genCA`, `genSelfSignedCert`, `derivePassword`) и сетевой `getHostByName`.

Подробности: [docs/SECURITY.md](docs/SECURITY.md), [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md) и [docs/MIGRATION.md](docs/MIGRATION.md).

---

## Сборка из исходников

```bash
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace --all-features
cargo test --locked --workspace --doc
cargo audit
cargo deny check
```

Release-сборка с исключением локальных путей (Unix):

```bash
RUSTFLAGS="--remap-path-prefix=${PWD}=/build --remap-path-prefix=${HOME}/.cargo=/cargo --remap-path-prefix=${HOME}/.rustup=/rustup" \
  cargo build --locked --release --bin goss
```

Дифференциальные тесты, fuzzing и бенчмарки:

```bash
python3 tests/differential/diff_runner.py \
  --oracle /path/to/upstream-goss-v0.4.10 \
  --candidate target/release/goss \
  --fixtures tests/fixtures/upstream

cargo test --locked --test fuzz_smoke
cargo bench --locked --bench engine_bench
```

---

## Документация и отчёты (на английском)

- [Матрица совместимости CLI, ресурсов, matcher и шаблонов](docs/COMPATIBILITY.md)
- [Отчёт о тестировании (unit, golden, integration, proptest, differential, fuzz)](docs/TESTING.md)
- [Подробные бенчмарки (Go vs Rust GNU/musl, Peak RSS, `serve`, Criterion, размеры)](docs/BENCHMARKS.md)
- [Модель безопасности, `SafetyLimits` и аудит зависимостей](docs/SECURITY.md)
- [Руководство по миграции и откату на Go-версию](docs/MIGRATION.md)
- [Эталонная версия upstream, контрольные суммы и атрибуция](UPSTREAM.md)
- [План реализации](PLAN.md)

## Лицензия

Apache License, Version 2.0 — см. [LICENSE](LICENSE), [NOTICE](NOTICE) и [UPSTREAM.md](UPSTREAM.md).

[![Downloads](https://img.shields.io/github/downloads/pintortiedt926-cyber/goss-rust/total?label=Downloads&color=green)](https://github.com/pintortiedt926-cyber/goss-rust/releases)
