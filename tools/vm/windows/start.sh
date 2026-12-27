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
# Sometimes it stops half-way: then it goes on from there.
for attempt in 1 2 3 4 5; do
  curl -fsSL -C - -o windows.iso "$final" && break
  [ "$attempt" -lt 5 ] || { echo 'The download does not end'; exit 1; }
  echo "Stopped at $(stat -c %s windows.iso 2>/dev/null || echo 0) bytes"; sleep 10
done
ls -l windows.iso
# Meanwhile. If an installation fails every time, it says whether the file is the same as in the other runs.
sha256sum windows.iso > windows.iso.sha256 &

mkdir answers
cp -r "$kit" answers/kit
mkdir answers/kit/windows
cp "$here"/*.ps1 answers/kit/windows
(umask 077; echo "Aa1$(openssl rand -hex 12)" > password)
cp password answers/kit/password.txt
sed "s/@PASSWORD@/$(cat password)/" "$here/autounattend.xml" > answers/autounattend.xml
genisoimage -quiet -J -r -V ANSWERS -o answers.iso answers
bash "$here/machine.sh" .
echo 'Started'
