# Dự phòng: deploy bằng Docker (Render: Runtime = Docker, Dockerfile Path = ./Dockerfile)
# Cách khuyên dùng vẫn là runtime Rust native (render.yaml).

FROM rust:1-slim-bookworm AS builder
WORKDIR /app

# gcc + libc6-dev để build rusqlite (bundled SQLite)
RUN apt-get update \
    && apt-get install -y --no-install-recommends gcc libc6-dev \
    && rm -rf /var/lib/apt/lists/*

ENV CARGO_BUILD_JOBS=2
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY --from=builder /app/target/release/baccarat-api /usr/local/bin/baccarat-api

ENV PORT=8080
ENV DB_PATH=/app/data/baccarat.db
EXPOSE 8080

CMD ["baccarat-api"]
