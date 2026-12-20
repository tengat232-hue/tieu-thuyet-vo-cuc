# syntax=docker/dockerfile:1

# ---------- builder: compile the Rust workspace ----------
FROM rust:1.89-bookworm AS builder
WORKDIR /build

# Layer caching: manifests first, then the real source.
COPY Cargo.toml ./
COPY crates ./crates
COPY migrations ./migrations

RUN cargo build --release --bin ttvc-api

# ---------- runtime: minimal image, no toolchain ----------
FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY --from=builder /build/target/release/ttvc-api /app/ttvc-api

# Non-root user (defense in depth).
RUN useradd --create-home --shell /usr/sbin/nologin ttvc \
    && chown ttvc:ttvc /app/ttvc-api
USER ttvc

# Migrations run automatically at startup (embedded via sqlx::migrate!).
# All configuration comes from environment variables (see .env.example).
ENV API_HOST=0.0.0.0
EXPOSE 8080

ENTRYPOINT ["/app/ttvc-api"]
