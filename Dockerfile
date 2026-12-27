# Base images are pinned by digest (the tag is kept for readability); Dependabot proposes the updates.
FROM node:24-alpine@sha256:116b800c3754b440ee0aa3ed2f20f5bf3d99a554bfd9adeea09ea8017f6e85f5 AS frontend
WORKDIR /build/frontend
COPY frontend/package.json frontend/package-lock.json ./
# A package of the tree lives in the repository (package.json, `deepmerge`): npm ci installs it from there.
COPY frontend/vendor/ vendor/
RUN npm ci --ignore-scripts
COPY frontend/ ./
RUN npm run build

FROM rust:1.100-alpine@sha256:8d0e82abfdf9a38071e07cabc5afba4ddbe077631a80e4e742a760c38beadc33 AS backend
# cargo-auditable writes the list of the dependencies in the binary, for scanners and reviewers.
RUN apk add --no-cache musl-dev && cargo install --locked cargo-auditable@0.7.8
WORKDIR /build
# The dependencies first, built against a placeholder main in a layer of their own: every build whose Cargo.toml and
# Cargo.lock did not change reuses it. The placeholder's outputs are deleted, or Cargo could take the real sources, older
# than them, for already built.
COPY Cargo.toml Cargo.lock ./
# The probe of the scale test: Cargo.toml declares it as a target, and cargo refuses a manifest whose target is missing.
# Never built here (it needs the "scale-probe" feature).
COPY tests/scale.rs tests/
# The counting allocator is a crate of the workspace, a dependency like the others.
COPY alloc/ alloc/
RUN mkdir src && echo 'fn main() {}' > src/main.rs && cargo auditable build --release --locked \
    && rm -rf src target/release/mimicway target/release/deps/mimicway-* target/release/.fingerprint/mimicway-*
COPY build.rs ./
COPY src/ src/
# build.rs embeds the built UI in the binary.
COPY --from=frontend /build/frontend/dist frontend/dist
# The commit `mimicway report` names. Its bytes are in the binary: a rebuild gives the same one (SECURITY.md).
ARG MIMICWAY_COMMIT=
RUN MIMICWAY_COMMIT="$MIMICWAY_COMMIT" cargo auditable build --release --locked && mkdir /build/data

# The binary alone, for `docker build --target binary --output type=local,dest=<directory> .`: the release workflow
# builds its Linux binaries this way. Rust and Node.js come from the images above, pinned by digest, and every path is
# the same on every machine, so a rebuild of the same commit gives the same bytes (SECURITY.md says how to compare).
FROM scratch AS binary
COPY --from=backend /build/target/release/mimicway /mimicway

# Nothing but the binary and its data directory: the binary is linked statically (musl) and carries its own TLS roots
# (rustls with webpki-roots), so the image needs no operating system, no shell and no system package, which leaves a
# vulnerability scan nothing to flag that Mimicway does not use.
FROM scratch
COPY --from=backend --chown=1000:1000 /build/data /data
COPY --from=backend /build/target/release/mimicway /app/mimicway
WORKDIR /app
USER 1000:1000
# Every interface of the container: its network is the boundary. Publish the port on the host's loopback
# (-p 127.0.0.1:7342:7342) unless authentication is on.
ENV DATA_PATH=/data PORT=7342 BIND_ADDRESS=0.0.0.0
EXPOSE 7342
ENTRYPOINT ["/app/mimicway"]
