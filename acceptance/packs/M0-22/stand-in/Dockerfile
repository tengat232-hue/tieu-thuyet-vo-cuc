# Small stand-ins for the vocuc-api and vocuc-web images (M0-22, CI only): same commands, users and ports,
# a real database client, no product code.
FROM postgres:18@sha256:5bf055c7e002b432aea71501b03b09c53097f68e4456a87529efb48637fae579 AS base
ARG REVISION
ARG MIGRATIONS=1
ARG BROKEN=
ENV REVISION=$REVISION MIGRATIONS=$MIGRATIONS BROKEN=$BROKEN
LABEL org.opencontainers.image.revision=$REVISION
COPY --chmod=755 vocuc serve.pl /usr/local/bin/

FROM base AS api
USER 65532
ENTRYPOINT ["vocuc"]
CMD ["serve"]

FROM base AS web
RUN useradd -u 1000 node && install -d -o node /app/.next/cache && ln -s vocuc /usr/local/bin/node
WORKDIR /app
USER node
ENTRYPOINT []
CMD ["node", "server.js"]
