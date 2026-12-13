FROM rust:1.100.1-alpine3.23 AS builder
RUN apk add --no-cache musl-dev
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY rules ./rules
RUN RUSTFLAGS="-C target-feature=+crt-static" cargo build --release --locked \
    && mkdir -p /out/work \
    && cp target/release/artclean /out/artclean \
    && chown 65532:65532 /out/work

FROM scratch
COPY --from=builder /out/artclean /artclean
COPY --from=builder --chown=65532:65532 /out/work /work
USER 65532:65532
WORKDIR /work
ENTRYPOINT ["/artclean"]
CMD ["--help"]
