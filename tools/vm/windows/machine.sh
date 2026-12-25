#!/usr/bin/env bash
# Starts the virtual machine with an empty disk, so that Windows is installed. Used by start.sh, and by remote.py to begin again.
# Usage: machine.sh <the folder prepared by start.sh>
set -euo pipefail
[ "${GITHUB_ACTIONS:-}" = true ] || { echo 'Only for GitHub Actions: nothing was done.'; exit 1; }
cd "$1"
rm -f disk.qcow2 vars.fd qmp.sock com1.sock qemu.pid

qemu-img create -q -f qcow2 disk.qcow2 64G
cp /usr/share/OVMF/OVMF_VARS_4M.fd vars.fd

# The empty disk comes first: the CD is used only until Windows is on the disk.
qemu-system-x86_64 -name windows -daemonize -pidfile qemu.pid \
  -machine q35,accel=kvm -cpu host,hv_relaxed,hv_vapic,hv_spinlocks=0x1fff,hv_time -smp 4 -m 8G \
  -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd -drive if=pflash,format=raw,file=vars.fd \
  -drive id=disk,if=none,format=qcow2,file=disk.qcow2,cache=unsafe,discard=unmap -device nvme,serial=disk,drive=disk,bootindex=0 \
  -drive id=windows,if=none,media=cdrom,readonly=on,file=windows.iso -device ide-cd,bus=ide.0,drive=windows,bootindex=1 \
  -drive id=answers,if=none,media=cdrom,readonly=on,file=answers.iso -device ide-cd,bus=ide.1,drive=answers \
  -device qemu-xhci -device usb-kbd -device usb-tablet -nic none -vga std -display none \
  -chardev socket,id=com1,path=com1.sock,server=on,wait=off,logfile=serial.log -serial chardev:com1 -qmp unix:qmp.sock,server=on,wait=off
