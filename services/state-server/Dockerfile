# Build it from the root of the repository: docs/state-service.md.
FROM rust:1.99.0-trixie AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p qordia-state-server

FROM debian:trixie-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates libssl3t64 \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/qordia-state-server /usr/local/bin/
USER nobody
ENV QORDIA_LISTEN=0.0.0.0:8787
EXPOSE 8787
CMD ["qordia-state-server"]
