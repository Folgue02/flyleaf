# What makes the Windows installer: NSIS, which runs on Linux as well.
FROM debian:trixie-slim
RUN apt-get update \
    && apt-get install --yes --no-install-recommends nsis \
    && rm -rf /var/lib/apt/lists/*
