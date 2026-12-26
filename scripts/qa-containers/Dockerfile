# Throwaway display servers for the live Linux QA scenarios (see README.md).
#
# One stage per display stack. Debian 13 stages carry the versions long-term distributions ship;
# the arch-* stages carry the newest upstream releases, because compositor IPC changes break
# integrations silently. Every compositor runs with virtual outputs and software rendering.
# python3 is there for the Wayland side of scripts/rescue/perdeon-rescue.sh.
ARG DEBIAN_IMAGE=debian:trixie
ARG ARCH_IMAGE=archlinux:latest
ARG QA_UID=1000

FROM ${DEBIAN_IMAGE} AS debian-base
ARG QA_UID
ENV DEBIAN_FRONTEND=noninteractive LANG=C.UTF-8
RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates dbus dbus-bin file fonts-dejavu-core imagemagick jq libglib2.0-bin procps \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --create-home --uid "$QA_UID" qa

FROM debian-base AS xorg
RUN apt-get update && apt-get install -y --no-install-recommends \
        openbox x11-utils x11-xserver-utils xdotool xfconf xfwm4 xserver-xorg-core \
        xserver-xorg-video-dummy xterm \
    && rm -rf /var/lib/apt/lists/*

FROM debian-base AS cinnamon
RUN apt-get update && apt-get install -y --no-install-recommends \
        cinnamon-settings-daemon libgl1-mesa-dri muffin x11-utils x11-xserver-utils xdotool xserver-xorg-core \
        xserver-xorg-video-dummy xterm \
    && rm -rf /var/lib/apt/lists/*

FROM debian-base AS wlroots
RUN apt-get update && apt-get install -y --no-install-recommends \
        foot grim labwc python3 sway wayland-utils weston wlr-randr \
    && rm -rf /var/lib/apt/lists/*

FROM debian-base AS kwin
RUN apt-get update && apt-get install -y --no-install-recommends \
        foot grim kscreen kwin-wayland libgl1-mesa-dri libkscreen-bin python3 qt6-wayland \
        sway wayland-utils \
    && rm -rf /var/lib/apt/lists/*
RUN --mount=type=bind,source=drop-capabilities.sh,target=/tmp/drop.sh sh /tmp/drop.sh kwin_wayland

FROM debian-base AS gnome
RUN apt-get update && apt-get install -y --no-install-recommends \
        foot gnome-shell libgl1-mesa-dri python3-dbusmock python3-gi \
        wayland-utils \
    && rm -rf /var/lib/apt/lists/*
RUN --mount=type=bind,source=drop-capabilities.sh,target=/tmp/drop.sh sh /tmp/drop.sh gnome-shell

FROM ${ARCH_IMAGE} AS arch-base
ARG QA_UID
ENV LANG=C.UTF-8
RUN pacman -Syu --noconfirm --needed \
        dbus file glib2 imagemagick jq procps-ng ttf-dejavu wayland-utils \
    && pacman -Scc --noconfirm \
    && useradd --create-home --uid "$QA_UID" qa

FROM arch-base AS arch-wlroots
RUN pacman -Sy --noconfirm --needed foot grim labwc python sway weston wlr-randr \
    && pacman -Scc --noconfirm
RUN --mount=type=bind,source=drop-capabilities.sh,target=/tmp/drop.sh sh /tmp/drop.sh labwc sway

FROM arch-base AS arch-kwin
RUN pacman -Sy --noconfirm --needed foot grim kscreen kwin libkscreen python sway \
    && pacman -Scc --noconfirm
RUN --mount=type=bind,source=drop-capabilities.sh,target=/tmp/drop.sh sh /tmp/drop.sh kwin_wayland sway

FROM arch-base AS arch-gnome
RUN pacman -Sy --noconfirm --needed foot gnome-shell python-dbusmock python-gobject \
    && pacman -Scc --noconfirm
RUN --mount=type=bind,source=drop-capabilities.sh,target=/tmp/drop.sh sh /tmp/drop.sh gnome-shell
