# The image ClusterFuzzLite builds the fuzz targets in (fuzz/): OSS-Fuzz's Rust builder, with a nightly toolchain,
# cargo-fuzz and the sanitizers. Pinned by digest like every image of the repository; Dependabot proposes the updates.
FROM gcr.io/oss-fuzz-base/base-builder-rust@sha256:b8b9f2da8f7e1a987ab1360e952c0a15caf63e028aa5603a6c335acce298a406
COPY . $SRC/mimicway
WORKDIR $SRC/mimicway
COPY .clusterfuzzlite/build.sh $SRC/
