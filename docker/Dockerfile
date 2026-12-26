# syntax=docker/dockerfile:1
# Both development and release build the embedded WebAssembly UI from source.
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
ARG TARGETARCH
ARG CACHE_SCOPE=drewh-local
# Preserve Blood's incremental store across COPY invalidations. Keep dependencies
# (.blood/pkgs) in the image so an empty BuildKit cache works offline.
RUN --mount=type=cache,id=${CACHE_SCOPE}-blood-wasm-${TARGETARCH},target=/src/.blood/store-main,sharing=locked \
    pkg/wasm/build.sh /tmp/web && pkg/assets/embed.sh /tmp/web

# The test image ends at `build`: the suites compile their own entry points.
FROM build AS dev
RUN --mount=type=cache,id=${CACHE_SCOPE}-blood-${TARGETARCH},target=/src/.blood/store-main,sharing=locked \
    BLOOD_JOBS=3 blood build cli.main --dev --opt 0 --lto off -o /usr/local/bin/torrential

FROM build AS optimized
RUN --mount=type=cache,id=${CACHE_SCOPE}-release-${TARGETARCH},target=/src/.blood/store-main,sharing=locked \
    BLOOD_JOBS=2 blood build cli.main --lto off -o /usr/local/bin/torrential

FROM ubuntu:24.04 AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*
COPY LICENSE vendor/btorrent/THIRD-PARTY-NOTICES /usr/share/doc/torrential/
ENV HOME=/data TORRENTIAL_HOME=/data TORRENTIAL_IMAGE=drewh-movies-dev
WORKDIR /data
USER 1000:1000
ENTRYPOINT ["torrential"]
CMD ["engine", "run", "--server"]

FROM runtime AS release
ARG VERSION
ARG REVISION
ARG SERVICE_UID=1000
ARG SERVICE_GID=1000
USER 0
RUN mkdir -p /data/state && chown "${SERVICE_UID}:${SERVICE_GID}" /data/state
COPY --from=optimized /usr/local/bin/torrential /usr/local/bin/
LABEL org.opencontainers.image.title="Drewh Movies" \
      org.opencontainers.image.source="https://github.com/drew-harris/dhmovies" \
      org.opencontainers.image.revision="${REVISION}" \
      org.opencontainers.image.version="${VERSION}"
ENV TORRENTIAL_IMAGE=drewh-movies
USER ${SERVICE_UID}:${SERVICE_GID}
CMD ["engine","run"]

FROM runtime AS development
COPY --from=dev /usr/local/bin/torrential /usr/local/bin/
