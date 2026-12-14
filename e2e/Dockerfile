FROM ubuntu:26.10 AS pointer-build

RUN apt-get update && apt-get install -y --no-install-recommends \
    gcc libc6-dev libwayland-dev
WORKDIR /build
COPY virtual-pointer.c .
RUN apt-get download librust-wayland-protocols-wlr-dev \
    && dpkg-deb -x ./*.deb protocols \
    && xml=$(find protocols -name wlr-virtual-pointer-unstable-v1.xml) \
    && wayland-scanner client-header "$xml" virtual-pointer.h \
    && wayland-scanner private-code "$xml" virtual-pointer-protocol.c \
    && cc -Wall -Werror -o virtual-pointer virtual-pointer.c virtual-pointer-protocol.c -lwayland-client

FROM ubuntu:26.10

RUN apt-get update && apt-get install -y --no-install-recommends \
    dbus-daemon fonts-dejavu-core fonts-wqy-microhei grim libasound2t64 libfontconfig1 \
    libvulkan1 mesa-vulkan-drivers sway wtype wlrctl iproute2 xdg-desktop-portal xdg-desktop-portal-gtk tesseract-ocr \
    && rm -rf /var/lib/apt/lists/* \
    && mkdir -p /etc/xdg/xdg-desktop-portal \
    && printf '[preferred]\ndefault=gtk\n' > /etc/xdg/xdg-desktop-portal/portals.conf \
    && install -d -m 700 -o 1000 -g 1000 /tmp/tape-home /tmp/tape-runtime

COPY --from=pointer-build /build/virtual-pointer /usr/local/bin/virtual-pointer
COPY sway.conf /etc/tape-e2e/sway.conf
COPY session.sh /usr/local/bin/tape-session

USER 1000:1000
ENV HOME=/tmp/tape-home \
    XDG_RUNTIME_DIR=/tmp/tape-runtime \
    WAYLAND_DISPLAY=wayland-1 \
    SWAYSOCK=/tmp/tape-runtime/sway.sock \
    WLR_BACKENDS=headless \
    WLR_HEADLESS_OUTPUTS=1 \
    WLR_RENDERER=pixman \
    VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json

ENTRYPOINT ["dbus-run-session", "--", "/usr/local/bin/tape-session"]
CMD ["--offline"]
