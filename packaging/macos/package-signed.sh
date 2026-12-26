#!/bin/bash
# Run in the checkout on the signing Mac. Only the public identity is in Git.
set -euo pipefail
kc="$HOME/Library/Application Support/Grif-release/Grif.keychain-db"
[[ -f "$kc" && -x ./release-tool ]] || { echo "Missing release keychain or release-tool" >&2; exit 1; }
original=()
while IFS= read -r path; do
    original+=("$path")
done < <(security list-keychains -d user | sed -E 's/^[[:space:]]*"//;s/"$//')
(( ${#original[@]} > 0 )) || { echo "Could not read the keychain search list" >&2; exit 1; }
restore() {
    security lock-keychain "$kc" || true
    security list-keychains -d user -s "${original[@]}"
}
trap restore EXIT
# Keep the unlock credential out of command arguments and the build environment.
if [[ -t 0 ]]; then
    security unlock-keychain "$kc"
else
    IFS= read -r password
    password=${password%$'\r'}
    [[ "$password" =~ ^[a-fA-F0-9]{64}$ ]] || exit 1
    printf 'unlock-keychain -p %s "%s"\n' "$password" "$kc" | security -i >/dev/null 2>&1
    unset password
fi
security list-keychains -d user -s "${original[@]}" "$kc"
./release-tool package
