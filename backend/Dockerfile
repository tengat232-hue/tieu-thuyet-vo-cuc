# syntax=docker/dockerfile:1
FROM rust:1.99-slim-bookworm@sha256:f2c004e3d2d8b547e8cf7ffbc29205385f4e71d23e53e4e383065db5e9f822cd AS chef
RUN cargo install cargo-chef --locked --version 0.1.79
WORKDIR /app

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --locked --recipe-path recipe.json
COPY . .
ENV SQLX_OFFLINE=true
RUN cargo build --release --locked --bin vocuc && mkdir -p /media-empty

FROM gcr.io/distroless/cc-debian13:nonroot@sha256:147226966a55b5d45e282d5c504872f2b0abcc2ef2a3a7eba44f8e175f872bdd
COPY --from=builder /app/target/release/vocuc /usr/local/bin/vocuc
# Media folder owned by the nonroot user (65532); a fresh named volume
# mounted here inherits this ownership, so cover upload can write.
COPY --from=builder --chown=65532:65532 /media-empty /var/lib/vocuc/media
USER nonroot
ENTRYPOINT ["vocuc"]
