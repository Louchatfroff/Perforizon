FROM scratch AS bedrock

FROM rust:1-trixie AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p horizon-game --no-default-features --bin horizon-client \
    && cargo build --release --locked -p horizon-server --bin horizon-server \
    && mkdir /out && cp target/release/horizon-client /out/horizon-engine && cp target/release/horizon-server /out/
COPY --from=bedrock / /bp
RUN if [ -f /bp/Cargo.toml ]; then cd /bp && cargo build --release --locked \
    && cp target/release/perforizon-xbox-broadcast /out/; fi

FROM debian:trixie-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl iproute2 openjdk-21-jre-headless \
    && rm -rf /var/lib/apt/lists/* \
    && curl -fsSL https://bin.equinox.io/c/bNyj1mQVY4c/ngrok-v3-stable-linux-amd64.tgz | tar -xz -C /usr/local/bin ngrok \
    && useradd --create-home --home-dir /home/container --shell /bin/sh container
COPY --from=build /out/ /opt/perforizon/
COPY packaging/server/perforizon/start.sh packaging/server/perforizon/entrypoint.sh /opt/perforizon/
RUN chmod +x /opt/perforizon/start.sh /opt/perforizon/entrypoint.sh
ENV PATH=/opt/perforizon:$PATH \
    HORIZON_NO_AUDIO=1 \
    USER=container \
    HOME=/home/container
USER container
WORKDIR /home/container
EXPOSE 25565
STOPSIGNAL SIGTERM
CMD ["/bin/sh", "/opt/perforizon/entrypoint.sh"]
