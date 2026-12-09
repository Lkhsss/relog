# syntax=docker/dockerfile:1

# ---------------- 前端构建（pnpm） ----------------
FROM node:24-bookworm-slim AS frontend

ARG PNPM_VERSION=12
ENV CI=true

RUN npm install -g "pnpm@${PNPM_VERSION}"

WORKDIR /build/template

# 先只安装依赖，锁文件不变时可复用缓存
COPY template/package.json template/pnpm-lock.yaml ./
RUN --mount=type=cache,id=pnpm-store,target=/pnpm/store \
    pnpm install --frozen-lockfile --store-dir /pnpm/store

COPY template/ ./
RUN pnpm build

# ---------------- Rust 构建 ----------------
FROM rust:1.100-bookworm AS builder

WORKDIR /build

COPY Cargo.toml Cargo.lock ./
# 先用占位源码编译依赖（DuckDB 从源码编译，很慢），让依赖层独立缓存
RUN mkdir -p src template/dist \
 && printf 'fn main() {}\n' > src/main.rs \
 && printf 'fn main() {}\n' > build.rs \
 && cargo build --release --locked \
 && rm -rf src build.rs template

COPY build.rs ./
COPY src ./src
# 前端产物会被 build.rs 通过 memory-serve 嵌入二进制
COPY --from=frontend /build/template/dist ./template/dist

RUN cargo build --release --locked \
 && install -Dm755 target/release/relog /out/relog \
 && rm -rf target

# ---------------- 运行镜像 ----------------
FROM debian:bookworm-slim AS runtime

# DuckDB 以 C++ 静态库形式编译进来，运行时需要 libstdc++
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates libstdc++6 \
 && rm -rf /var/lib/apt/lists/*

RUN useradd --system --uid 10001 --user-group --home-dir /app \
        --shell /usr/sbin/nologin relog \
 && mkdir -p /app/data \
 && chown -R relog:relog /app

COPY --from=builder /out/relog /usr/local/bin/relog

WORKDIR /app
USER relog

EXPOSE 8080

ENTRYPOINT ["relog"]
