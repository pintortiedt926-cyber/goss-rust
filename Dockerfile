# Multi-stage static Linux musl build for goss-rs
ARG RUST_VERSION=1.88-alpine

FROM rust:${RUST_VERSION} AS builder
ARG TARGETARCH
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY benches ./benches
ENV RUSTFLAGS="--remap-path-prefix=/src=/build --remap-path-prefix=/usr/local/cargo=/cargo"
RUN case "${TARGETARCH:-amd64}" in \
      amd64) TARGET=x86_64-unknown-linux-musl ;; \
      arm64) TARGET=aarch64-unknown-linux-musl ;; \
      *) echo "Unsupported TARGETARCH: ${TARGETARCH}" >&2; exit 1 ;; \
    esac && \
    rustup target add "${TARGET}" && \
    cargo build --locked --release --target "${TARGET}" --bin goss && \
    cp "target/${TARGET}/release/goss" /out-goss

FROM alpine:3.21 AS runtime-base
RUN apk add --no-cache ca-certificates && \
    adduser -D -H -u 65532 -g nonroot nonroot

FROM scratch
COPY --from=runtime-base /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --from=runtime-base /etc/passwd /etc/passwd
COPY --from=runtime-base /etc/group /etc/group
COPY --from=builder /out-goss /goss/goss
USER 65532:65532
ENTRYPOINT ["/goss/goss"]
