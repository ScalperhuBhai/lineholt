FROM rust:1.99.1-bookworm AS builder
WORKDIR /source
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --locked --release --bin lineholt-terminal

FROM debian:bookworm-slim
WORKDIR /app
RUN mkdir -p data && chown 10001:10001 data
COPY --from=builder /source/target/release/lineholt-terminal /usr/local/bin/lineholt
COPY --chmod=755 docker/healthcheck /usr/local/bin/lineholt-health
COPY web ./web
ENV LINEHOLT_BIND=container \
    LINEHOLT_PORT=8080 \
    LINEHOLT_ORIGIN=http://localhost:8080 \
    LINEHOLT_WEB_DIR=/app/web \
    LINEHOLT_DB=/app/data/lineholt.sqlite3
USER 10001:10001
EXPOSE 8080
HEALTHCHECK --interval=10s --timeout=3s --start-period=3s --retries=5 CMD ["/usr/local/bin/lineholt-health"]
ENTRYPOINT ["/usr/local/bin/lineholt"]
