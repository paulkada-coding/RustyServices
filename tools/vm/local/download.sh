#!/usr/bin/env bash
# Inside the container: downloads the evaluation version of Windows 11 Enterprise from Microsoft. It goes on from where it stopped.
set -euo pipefail
cd /vm
[ ! -f windows.iso ] || { echo 'Windows is already here'; exit 0; }
# The same as in ../windows/start.sh: 64-bit, English (United States).
url='https://go.microsoft.com/fwlink/?LinkId=2382600&clcid=0x409&culture=en-us&country=us'
final=$(curl -sIL -o /dev/null -w '%{url_effective}' "$url")
[[ "$final" =~ ^https://[a-z0-9.-]+\.microsoft\.com/ ]] || { echo "Not from Microsoft: $final"; exit 1; }
# Another version must not be added at the end of a part of this one.
[ "$(cat windows.url 2>/dev/null)" = "$final" ] || { rm -f windows.part; echo "$final" > windows.url; }
echo "Downloading ${final##*/}"
curl -fsSL --retry 5 -C - -o windows.part "$final"
mv windows.part windows.iso
ls -l windows.iso
