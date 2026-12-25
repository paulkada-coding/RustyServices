#!/usr/bin/env bash
# Installs the evaluation version of Windows 11 Enterprise in a virtual machine, on a computer of GitHub that is thrown away.
# The machine has no network. Usage: start.sh <empty folder with at least 30 GB> <folder made by build-kit.ps1>. See docs/vm-tests.md.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
[ "${GITHUB_ACTIONS:-}" = true ] || { echo 'Only for GitHub Actions: nothing was done.'; exit 1; }
kit=$(cd "$2" && pwd)
cd "$1"

# From https://www.microsoft.com/evalcenter/download-windows-11-enterprise: 64-bit, English (United States).
url='https://go.microsoft.com/fwlink/?LinkId=2382600&clcid=0x409&culture=en-us&country=us'
final=$(curl -sIL -o /dev/null -w '%{url_effective}' "$url")
[[ "$final" =~ ^https://[a-z0-9.-]+\.microsoft\.com/ ]] || { echo "Not from Microsoft: $final"; exit 1; }
echo "Downloading ${final##*/}"
curl -fsSL --retry 3 -o windows.iso "$final"
ls -l windows.iso

mkdir answers
cp -r "$kit" answers/kit
mkdir answers/kit/windows
cp "$here"/*.ps1 answers/kit/windows
(umask 077; echo "Aa1$(openssl rand -hex 12)" > password)
cp password answers/kit/password.txt
sed "s/@PASSWORD@/$(cat password)/" "$here/autounattend.xml" > answers/autounattend.xml
genisoimage -quiet -J -r -V ANSWERS -o answers.iso answers
qemu-img create -q -f qcow2 disk.qcow2 64G
cp /usr/share/OVMF/OVMF_VARS_4M.fd vars.fd

# The empty disk comes first: the CD is used only until Windows is on the disk.
# When Windows turns itself off the program stays, to turn it on again: see "rest" in remote.py.
qemu-system-x86_64 -name windows -daemonize -no-shutdown -pidfile qemu.pid \
  -machine q35,accel=kvm -cpu host,hv_relaxed,hv_vapic,hv_spinlocks=0x1fff,hv_time -smp 4 -m 8G \
  -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd -drive if=pflash,format=raw,file=vars.fd \
  -drive id=disk,if=none,format=qcow2,file=disk.qcow2,cache=unsafe,discard=unmap -device nvme,serial=disk,drive=disk,bootindex=0 \
  -drive id=windows,if=none,media=cdrom,readonly=on,file=windows.iso -device ide-cd,bus=ide.0,drive=windows,bootindex=1 \
  -drive id=answers,if=none,media=cdrom,readonly=on,file=answers.iso -device ide-cd,bus=ide.1,drive=answers \
  -device qemu-xhci -device usb-kbd -device usb-tablet -nic none -vga std -display none \
  -chardev socket,id=com1,path=com1.sock,server=on,wait=off,logfile=serial.log -serial chardev:com1 -qmp unix:qmp.sock,server=on,wait=off
echo 'Started'
