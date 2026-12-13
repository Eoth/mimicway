# The image ClusterFuzzLite builds the fuzz targets in (fuzz/): OSS-Fuzz's Rust builder, with a nightly toolchain,
# cargo-fuzz and the sanitizers. Pinned by digest like every image of the repository; Dependabot proposes the updates.
FROM gcr.io/oss-fuzz-base/base-builder-rust@sha256:354cda6dc7148d929573b70399280ca2ae7768ddd1cf9b6bca4872e5e361ec2d
COPY . $SRC/mimicway
WORKDIR $SRC/mimicway
COPY .clusterfuzzlite/build.sh $SRC/
