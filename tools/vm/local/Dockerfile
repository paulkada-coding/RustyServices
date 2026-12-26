# What is needed to start a virtual machine with Windows inside a container, and to look at its screen from a browser.
# Windows is not here: it is in the volume "rsvc-vm" of this PC, and must not be published. See docs/vm-tests.md.
FROM debian:trixie-slim
RUN apt-get update -qq \
 && apt-get install -y -qq --no-install-recommends \
      ca-certificates curl genisoimage novnc openssl ovmf python3 qemu-system-x86 qemu-utils websockify \
 && rm -rf /var/lib/apt/lists/*
COPY *.sh *.py *.ps1 /local/
CMD ["bash"]
