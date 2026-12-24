# syntax=docker/dockerfile:1
# The release Dockerfile packages prebuilt archives. Development builds the
# current workspace, including its WebAssembly UI, on native Linux.
FROM ubuntu:24.04 AS build
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates clang-20 curl git lld-20 llvm-20 python3 \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY workspace.blood package.lock ./
ENV PATH="/root/.blood/bin:/usr/lib/llvm-20/bin:${PATH}" BLOOD_CC=clang-20 BLOOD_CPU=generic
RUN version=$(awk -F'"' '/toolchain:/ {print $2}' workspace.blood) \
    && curl -fsSL "https://raw.githubusercontent.com/anomalyco/blood/v${version}/tools/install/install.sh" -o /tmp/install.sh \
    && sh /tmp/install.sh --version "$version"
COPY vendor/btorrent/ vendor/btorrent/
COPY --parents pkg/*/package.blood ./
RUN blood pkg fetch
COPY pkg/ pkg/
RUN pkg/wasm/build.sh /tmp/web && pkg/assets/embed.sh /tmp/web
RUN blood build cli.main -o /usr/local/bin/torrential

FROM ubuntu:24.04
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /usr/local/bin/torrential /usr/local/bin/
COPY LICENSE vendor/btorrent/THIRD-PARTY-NOTICES /usr/share/doc/torrential/
ENV HOME=/data TORRENTIAL_HOME=/data TORRENTIAL_IMAGE=drewh-movies-dev
WORKDIR /data
USER 1000:1000
ENTRYPOINT ["torrential"]
CMD ["engine", "run", "--server"]
