# ---- Etapa 1: compilar ------------------------------------------------------
FROM rust:1-slim-bookworm AS builder
WORKDIR /app

# Primero solo el manifiesto, para que las dependencias queden en caché
# y no se recompilen cada vez que cambia src/.
COPY Cargo.toml ./
RUN mkdir src && echo 'fn main() {}' > src/main.rs \
 && cargo build --release \
 && rm -rf src

# Ahora el código real.
COPY src ./src
RUN touch src/main.rs && cargo build --release

# ---- Etapa 2: imagen final, pequeña -----------------------------------------
FROM debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl \
 && rm -rf /var/lib/apt/lists/*
COPY --from=builder /app/target/release/artistas-api /usr/local/bin/artistas-api
EXPOSE 3000
ENV RUST_LOG=info,artistas_api=debug
CMD ["artistas-api"]
