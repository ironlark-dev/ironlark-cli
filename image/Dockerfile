FROM scratch
ARG TARGETARCH
COPY --chown=65532:65532 rootfs/ /
COPY ${TARGETARCH}/ironlark-cli /usr/bin/ironlark-cli
ENV XDG_CONFIG_HOME=/config \
    XDG_CACHE_HOME=/cache
USER 65532:65532
WORKDIR /work
ENTRYPOINT ["/usr/bin/ironlark-cli"]
