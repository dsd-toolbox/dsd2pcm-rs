FROM gcr.io/oss-fuzz-base/base-builder-rust:latest@sha256:b8b9f2da8f7e1a987ab1360e952c0a15caf63e028aa5603a6c335acce298a406
COPY . $SRC/dsd2pcm
WORKDIR $SRC/dsd2pcm
COPY .clusterfuzzlite/build.sh $SRC/build.sh
