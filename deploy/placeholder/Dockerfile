# Temporary page for the test site until the real web image exists (M0-19).
# It proves the whole pipeline: merge -> build -> pull on the server -> health check -> verify.
FROM nginxinc/nginx-unprivileged:1.27-alpine
ARG REVISION=dev
ARG BUILT_AT=unknown
LABEL org.opencontainers.image.source="https://github.com/tengat232-hue/tieu-thuyet-vo-cuc" \
      org.opencontainers.image.revision="${REVISION}" \
      org.opencontainers.image.description="Tieu Thuyet Vo Cuc - placeholder web"
USER root
COPY index.html robots.txt /usr/share/nginx/html/
RUN printf '%s\n' "${REVISION}" > /usr/share/nginx/html/version.txt \
 && sed -i "s/__REVISION__/${REVISION}/; s/__BUILT_AT__/${BUILT_AT}/" /usr/share/nginx/html/index.html \
 && chmod 644 /usr/share/nginx/html/*
USER 101
EXPOSE 8080
HEALTHCHECK --interval=10s --timeout=3s --start-period=5s --retries=3 \
  CMD wget -q -O /dev/null http://127.0.0.1:8080/version.txt || exit 1
