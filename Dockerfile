# Serves the prebuilt single-file app (LoxMqttViewer.html, see build-standalone.ps1).
# No Rust toolchain needed here, so building on the NAS takes seconds.
FROM busybox:1.38.0-musl

RUN adduser -D -H -u 1000 web \
    && mkdir /www \
    && chown web /www

COPY --chown=web LoxMqttViewer.html /www/index.html
COPY docker/start.sh docker/healthcheck.sh /
RUN sed -i 's/\r$//' /start.sh /healthcheck.sh \
    && chmod 755 /start.sh /healthcheck.sh \
    && gzip -9 -k /www/index.html

USER web
EXPOSE 8000
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 CMD ["/bin/sh", "/healthcheck.sh"]
ENTRYPOINT ["/bin/sh", "/start.sh"]
