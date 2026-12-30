#!/bin/bash
# Prepare a disposable keychain for package.py on the macOS Actions runner.
set -euo pipefail
umask 077
: "${APPLE_CERTIFICATE:?}" "${APPLE_CERTIFICATE_PASSWORD:?}" "${APPLE_API_KEY:?}" "${APPLE_API_KEY_ID:?}" "${APPLE_API_ISSUER:?}"

scratch=$(mktemp -d "$RUNNER_TEMP/ae-skin-signing.XXXXXXXX")
keychain="$scratch/signing.keychain-db"
cleanup() {
    security delete-keychain "$keychain" >/dev/null 2>&1 || true
    rm -rf "$scratch"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

password=$(openssl rand -hex 32)
security create-keychain -p "$password" "$keychain"
security set-keychain-settings -lut 21600 "$keychain"
security unlock-keychain -p "$password" "$keychain"

printf '%s' "$APPLE_CERTIFICATE" | base64 -D > "$scratch/cert.p12"
security import "$scratch/cert.p12" -k "$keychain" -P "$APPLE_CERTIFICATE_PASSWORD" -T /usr/bin/codesign

# Supply Apple's G2 intermediate when the certificate export omitted it.
g2_sha256=F16CD3C54C7F83CEA4BF1A3E6A0819C8AAA8E4A1528FD144715F350643D2DF3A
if ! security find-certificate -a -Z "$keychain" | grep -Fi "$g2_sha256" >/dev/null; then
    curl --fail --silent --show-error --retry 3 --output "$scratch/g2.cer" \
        https://www.apple.com/certificateauthority/DeveloperIDG2CA.cer
    (cd "$scratch" && echo "$g2_sha256  g2.cer" | shasum -a 256 -c -)
    security import "$scratch/g2.cer" -k "$keychain"
fi
# codesign uses the user search list to complete the certificate chain.
# GitHub provides a fresh macOS VM for each signing job.
search_list=()
while IFS= read -r item; do
    search_list+=("$item")
done < <(security list-keychains -d user | sed -E 's/^ *"//; s/"$//')
security list-keychains -d user -s "$keychain" "${search_list[@]}"
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$keychain"

# The certificate's common name is assigned by Apple. Use the identity from
# this export even when its spelling differs from the organization name.
identities=$(security find-identity -v -p codesigning "$keychain")
identity=$(awk '/"Developer ID Application: / {print $2}' <<< "$identities")
if ! [[ "$identity" =~ ^[[:xdigit:]]{40}$ ]] || ! grep -F "(2N5KR68546)" <<< "$identities" >/dev/null; then
    echo "Expected one valid Developer ID Application signing identity for team 2N5KR68546 in the imported keychain." >&2
    printf '%s\n' "$identities" >&2
    exit 1
fi

printf '%s\n' "$APPLE_API_KEY" > "$scratch/AuthKey.p8"
xcrun notarytool store-credentials ae-skin-3d --keychain "$keychain" \
    --key "$scratch/AuthKey.p8" --key-id "$APPLE_API_KEY_ID" --issuer "$APPLE_API_ISSUER"
rm "$scratch/cert.p12" "$scratch/AuthKey.p8"
unset APPLE_CERTIFICATE APPLE_CERTIFICATE_PASSWORD APPLE_API_KEY APPLE_API_KEY_ID APPLE_API_ISSUER password

# Ship a bundle that every user can read from /Applications.
umask 022
python3 packaging/package.py "$@" --signing-keychain "$keychain" --signing-identity "$identity"
