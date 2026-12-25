# Image for the dsd2pcm-rs lab gates: everything .github/scripts/release-test.sh and the
# GitHub workflows need on Linux x86-64, in one place. Used by job-level `container: image:` on the lab-gate,
# lab-perf and lab-container labels. Build on the runner host:
#   podman build -t localhost/lab/ci-dsd2pcm:1 -f .forgejo/dsd2pcm-gate.Containerfile .forgejo
FROM quay.io/fedora/fedora:44
RUN dnf -y install --setopt=install_weak_deps=False \
      rustup clang compiler-rt gcc gcc-c++ make pkgconf-pkg-config openssl-devel \
      valgrind binutils diffutils git nodejs python3 python3-pip python3-numpy python3-scipy pipx \
      libatomic.x86_64 glibc-devel.i686 libgcc.i686 libatomic.i686 file gawk curl findutils tar gzip xz which ca-certificates \
      procps-ng jq util-linux-core flac \
 && dnf clean all && rm -rf /var/cache/dnf
COPY systemd-run /usr/local/bin/systemd-run
RUN chmod 755 /usr/local/bin/systemd-run
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN rustup-init -y --no-modify-path --profile minimal --default-toolchain none \
 && rustup toolchain install 1.100.0 --profile minimal -c clippy,rustfmt \
 && rustup target add --toolchain 1.100.0 i686-unknown-linux-gnu x86_64-pc-windows-msvc aarch64-apple-darwin \
 && rustup toolchain install 1.83 --profile minimal \
 && rustup toolchain install 1.85.0 --profile minimal \
 && rustup toolchain install nightly-2026-11-01 --profile minimal -c miri,rust-src,llvm-tools-preview \
 && rustup default 1.100.0 \
 && cargo install --locked cargo-fuzz --version 0.13.2 \
 && cargo install --locked cbindgen --version 0.29.4 \
 && cargo install --locked cargo-mutants --version 27.1.0 \
 && rm -rf /opt/cargo/registry /opt/cargo/git
RUN n=lychee-x86_64-unknown-linux-gnu; curl -sSfL -o /tmp/l.tgz https://github.com/lycheeverse/lychee/releases/download/lychee-v0.24.2/$n.tar.gz \
 && echo "1f4e0ef7f6554a6ed33dd7ac144fb2e1bbed98598e7af973042fc5cd43951c9a  /tmp/l.tgz" | sha256sum -c - \
 && mkdir /tmp/lx && tar -C /tmp/lx -xzf /tmp/l.tgz && find /tmp/lx -name lychee -type f -exec install -m755 {} /usr/local/bin/lychee \; \
 && rm -rf /tmp/l.tgz /tmp/lx && lychee --version
RUN d=cargo-deny-0.20.2-x86_64-unknown-linux-musl; curl -sSfL -o /tmp/d.tgz https://github.com/EmbarkStudios/cargo-deny/releases/download/0.20.2/$d.tar.gz \
 && echo "9f12ed4c49936e09b48bf862b595cde2fe64fcbd9d74dfacac6131ca824c8d5f  /tmp/d.tgz" | sha256sum -c - \
 && tar -C /tmp -xzf /tmp/d.tgz && install -m755 /tmp/$d/cargo-deny /usr/local/bin/cargo-deny; rm -rf /tmp/d.tgz /tmp/cargo-deny*
RUN chgrp -R 0 /opt/rustup /opt/cargo && chmod -R g+rwX /opt/rustup /opt/cargo \
 && useradd -u 1001 -g 0 -m -d /home/default default
USER 1001
WORKDIR /home/default
