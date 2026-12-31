#!/usr/bin/env bash
# Inside the container: starts Windows in a virtual machine, and works on it from the outside.
#
#   machine.sh install   installs Windows once, in /vm/base, without the app
#   machine.sh test      the tests of /source/windows (hand.py) with the programs of /kit, on a new copy of that Windows
#   machine.sh open      only installs the app in a new copy, to be used by hand
#
# The machine has no network. Its options are the same as in ../windows/start.sh, with less memory and with a screen for the browser.
set -euo pipefail
what=$1
run=/vm/$what
[ -c /dev/kvm ] || { echo 'There is no /dev/kvm: see vm.ps1'; exit 1; }
[ "$what" = install ] || [ -f /vm/base/ready ] || { echo 'Windows is not installed yet: vm.ps1 -Do Prepare'; exit 1; }
rm -rf "$run"; mkdir -p "$run/answers/kit/windows"; cd "$run"

if [ "$what" = install ]; then
  cp /local/base.ps1 answers/kit/windows/setup.ps1
  cp /local/next-kit.ps1 /source/windows/host.ps1 answers/kit/windows
  # Random, and only for a machine that nobody can reach.
  (umask 077; echo "Aa1$(openssl rand -hex 12)" > password)
  # Windows wants 4 GB, and the firmware takes a little of them.
  bypass='<RunSynchronousCommand wcm:action="add"><Order>4</Order><Path>reg add HKLM\\SYSTEM\\Setup\\LabConfig /v BypassRAMCheck /t REG_DWORD /d 1 /f</Path></RunSynchronousCommand>'
  sed -e "s/@PASSWORD@/$(cat password)/" -e "/BypassCPUCheck/a $bypass" /source/windows/autounattend.xml > answers/autounattend.xml
  qemu-img create -q -f qcow2 disk.qcow2 64G
  cp /usr/share/OVMF/OVMF_VARS_4M.fd vars.fd
  cd_windows=(-drive id=windows,if=none,media=cdrom,readonly=on,file=/vm/windows.iso,cache.direct=on -device ide-cd,bus=ide.0,drive=windows,bootindex=1)
else
  cp -r /kit/. answers/kit
  # The scripts are always those of the project, also when the programs were built elsewhere.
  cp /source/run.ps1 /source/window.ps1 /source/driver.ps1 /source/startup.ps1 /source/events.ps1 /source/task-events.ps1 /source/logs.ps1 answers/kit
  cp /source/windows/*.ps1 answers/kit/windows
  cp /vm/base/password password
  cp /vm/base/vars.fd vars.fd
  # Only what changes is written here: the base is never touched.
  qemu-img create -q -f qcow2 -F qcow2 -b /vm/base/disk.qcow2 disk.qcow2
  cd_windows=()
fi
cp password answers/kit/password.txt
genisoimage -quiet -J -r -V ANSWERS -o answers.iso answers

# The files are read without the cache of Linux, which would take memory from the PC.
qemu-system-x86_64 -name windows -daemonize -pidfile qemu.pid \
  -machine q35,accel=kvm -cpu host,hv_relaxed,hv_vapic,hv_spinlocks=0x1fff,hv_time -smp 4 -m "${MEMORY:-4G}" \
  -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd -drive if=pflash,format=raw,file=vars.fd \
  -drive id=disk,if=none,format=qcow2,file=disk.qcow2,cache.direct=on,cache.no-flush=on,discard=unmap \
  -device nvme,serial=disk,drive=disk,bootindex=0 "${cd_windows[@]}" \
  -drive id=answers,if=none,media=cdrom,readonly=on,file=answers.iso -device ide-cd,bus=ide.1,drive=answers \
  -device qemu-xhci -device usb-kbd -device usb-tablet -nic none -vga std -display none -vnc 127.0.0.1:0 \
  -chardev socket,id=com1,path=com1.sock,server=on,wait=off,logfile=serial.log -serial chardev:com1 -qmp unix:qmp.sock,server=on,wait=off
websockify --web /usr/share/novnc 6080 127.0.0.1:5900 > screen.log 2>&1 &

failed=0
if [ "$what" = test ]; then
  python3 /local/hand.py "$run" /pictures || failed=1
else
  python3 /local/begin.py "$run" /pictures "$what" || failed=1
fi
if [ "$what" = open ] || [ "${KEEP:-}" = 1 ]; then
  echo 'The machine stays on, until it is turned off or "vm.ps1 -Do Stop"'
  while kill -0 "$(cat qemu.pid)" 2>/dev/null; do sleep 2; done
fi
if [ "$what" = install ] && [ $failed = 0 ]; then
  rm -rf /vm/base; mkdir /vm/base
  mv disk.qcow2 vars.fd password /vm/base
  date -I > /vm/base/ready
  ls -lsh /vm/base
fi
cd /vm; rm -rf "$run"
exit $failed
