# The browser version of M*st with its server, for people who host a game.
# Build it from the top folder of the repository; see README.md beside this file:
#   docker build -f server/Dockerfile -t mist .
# The Rust and Emscripten versions are those of the licence texts in tools/licences.
# The digests keep the base images as tested. For a newer one, take the digest that
# `docker buildx imagetools inspect node:24-alpine` shows, in both places.
FROM --platform=$BUILDPLATFORM emscripten/emsdk:7.0.5@sha256:b65cf3fb6a6737d45401458342164e1e5a1f20b5917bc4dc6c445bae6a0f10c1 AS page
ENV RUSTUP_HOME=/opt/rust CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
  | sh -s -- -y --no-modify-path --profile minimal --default-toolchain 1.100.1 --target wasm32-unknown-emscripten
WORKDIR /src
COPY . .
ARG SOURCE_COMMIT
# All crates: webpage.py works offline and asks about the ones that only tests use too.
RUN cargo fetch --locked
RUN CFLAGS_wasm32_unknown_emscripten="-include /src/web/nojit.h" \
    cargo build --locked --release --target wasm32-unknown-emscripten -p mud-client --bin mist-client \
  && python3 tools/webpage.py target/wasm32-unknown-emscripten/release /site

FROM --platform=$BUILDPLATFORM node:24-alpine@sha256:deb5d6677935319519001805859a80efb24b45a7e9e291f574809f3b938eba6f AS modules
WORKDIR /mist
COPY server/package.json server/package-lock.json ./
RUN npm ci --omit=dev

FROM node:24-alpine@sha256:deb5d6677935319519001805859a80efb24b45a7e9e291f574809f3b938eba6f
LABEL org.opencontainers.image.source=https://github.com/rainearii/mist \
  org.opencontainers.image.licenses=GPL-3.0-or-later
ENV NODE_ENV=production MIST_HOST=0.0.0.0
WORKDIR /mist
COPY server/package.json server/server.js server/gateway.js server/desktop.js server/settings.js COPYING ./
COPY --from=modules /mist/node_modules ./node_modules
COPY --from=page /site ./site
USER node
EXPOSE 8080
HEALTHCHECK --start-period=5s CMD wget -q -O /dev/null "http://127.0.0.1:${MIST_PORT:-8080}/games.json"
CMD ["node", "server.js"]
