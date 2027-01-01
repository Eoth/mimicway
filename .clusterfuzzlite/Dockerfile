# The image ClusterFuzzLite builds the fuzz targets in (fuzz/): OSS-Fuzz's Rust builder, with a nightly toolchain,
# cargo-fuzz and the sanitizers. Pinned by digest like every image of the repository. It is built again every night, so
# the one Dependabot proposes is hours old, whatever its cooldown: take the latest of those a week old, which
# https://gcr.io/v2/oss-fuzz-base/base-builder-rust/tags/list dates (`timeUploadedMs`). This one: 25 December 2026.
FROM gcr.io/oss-fuzz-base/base-builder-rust@sha256:7fdc970718a07947e79c44590bd26503ed46eb7c691fbef0214f7a9278c1d089
COPY . $SRC/mimicway
WORKDIR $SRC/mimicway
COPY .clusterfuzzlite/build.sh $SRC/
