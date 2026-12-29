# What Flyleaf is built in for Linux. An older system on purpose: a program
# built here also runs on newer ones, but not the other way round.
FROM rust:1-bookworm
RUN apt-get update \
    && apt-get install --yes --no-install-recommends \
        pkg-config libasound2-dev libwayland-dev libxkbcommon-dev \
    && rm -rf /var/lib/apt/lists/*
