FROM rust:1-bookworm AS builder
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p hutr-daemon --bin hutr-daemon

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends chromium ca-certificates fonts-liberation && rm -rf /var/lib/apt/lists/*
RUN useradd -m -u 10001 -d /home/hutr hutr && mkdir -p /data && chown -R hutr:hutr /data
COPY --from=builder /src/target/release/hutr-daemon /usr/local/bin/hutr-daemon
USER hutr
VOLUME ["/data"]
ENV HUTR_BIND=0.0.0.0 \
    HUTR_PORT=47777 \
    HUTR_HEADLESS=1 \
    HUTR_DATA_DIR=/data \
    HUTR_CHROMIUM=/usr/bin/chromium
EXPOSE 47777
ENTRYPOINT ["/usr/local/bin/hutr-daemon", "--serve-only"]
