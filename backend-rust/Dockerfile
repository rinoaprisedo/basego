FROM rust:1-alpine AS builder
RUN apk add --no-cache musl-dev
WORKDIR /app
# Cache dependencies: build a dummy crate first.
COPY Cargo.toml Cargo.lock ./
RUN mkdir -p src/bin && echo "fn main() {}" > src/main.rs && echo "fn main() {}" > src/bin/ticket.rs && echo "" > src/lib.rs \
    && cargo build --release --locked || true
COPY . .
RUN touch src/lib.rs src/main.rs src/bin/ticket.rs && cargo build --release --locked --bin basego

FROM alpine:3.24
RUN apk add --no-cache ca-certificates \
    && addgroup -S app && adduser -S -G app -H -h /app app
WORKDIR /app
COPY --from=builder /app/target/release/basego ./basego
COPY --from=builder --chown=app:app /app/storage ./storage
# Never run the API as root: a bug in upload/file handling then can't write
# outside the storage dir.
USER app
EXPOSE 8800
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
    CMD wget -qO- "http://127.0.0.1:${APP_PORT:-8800}/api/v1/version" >/dev/null || exit 1
CMD ["./basego"]
