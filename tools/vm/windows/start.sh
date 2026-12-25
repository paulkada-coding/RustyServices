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
bash "$here/machine.sh" .
echo 'Started'
