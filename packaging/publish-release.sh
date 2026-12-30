#!/usr/bin/env bash
set -euo pipefail
script_dir=$(cd "$(dirname "$0")" && pwd)
cd "$1"
export GH_REPO="$GITHUB_REPOSITORY"

suffix=${AE_SKIN_NIGHTLY_DATE:+-$AE_SKIN_NIGHTLY_DATE}
downloads=(
    "ae-skin-3d-windows-x86_64${suffix}.exe"
    "ae-skin-3d-macos-arm64${suffix}.dmg"
    "ae-skin-3d-linux-x86_64${suffix}.AppImage"
)
if [[ "$GITHUB_REF" != refs/heads/main ]]; then
    mv ae-skin-3d-appcast.xml appcast.xml
    mv ae-skin-3d-windows-appcast.xml windows-appcast.xml
    downloads+=(appcast.xml windows-appcast.xml)
    sha256sum "${downloads[@]}" > SHA256SUMS.txt
    flags=()
    if [[ "$AE_SKIN_BUILD_CHANNEL" == prerelease ]]; then
        flags+=(--prerelease --latest=false)
    fi
    printf '<!-- ae-skin-build-run: %s -->\n' "$AE_SKIN_BUILD_RUN" > "$RUNNER_TEMP/build-id.md"
    gh release create "$GITHUB_REF_NAME" --verify-tag --generate-notes --notes-file "$RUNNER_TEMP/build-id.md" \
        "${flags[@]}" "${downloads[@]}" SHA256SUMS.txt
    exit
fi

# A slower or retried run must not move the nightly back to an older commit.
repo="repos/$GITHUB_REPOSITORY"
tag_sha=$(gh api "$repo/git/matching-refs/tags/nightly" --jq '.[] | select(.ref == "refs/tags/nightly") | .object.sha')
comparison="$RUNNER_TEMP/nightly-comparison.json"
if [[ -n "$tag_sha" && "$tag_sha" != "$GITHUB_SHA" ]]; then
    # Keep the same comparison for the changelog, before the rolling tag moves.
    gh api "$repo/compare/$tag_sha...$GITHUB_SHA" > "$comparison"
    relation=$(jq -er .status "$comparison")
    if [[ "$relation" == behind ]]; then
        echo "A newer commit is already published."
        exit 0
    fi
    if [[ "$relation" == diverged ]]; then
        # After a force-push, publish only commits still on main.
        relation=$(gh api "$repo/compare/$GITHUB_SHA...main" --jq .status)
        [[ "$relation" == ahead || "$relation" == identical ]] || exit 0
    fi
fi

# Builds can finish out of order. Compare the same UTC stamp the editor uses,
# then fall back to the dated title for nightlies published before the stamp.
# Listing also finds a draft so a failed first publication can be retried.
if [[ ${AE_SKIN_BUILD_UTC:?build time is required} != "${AE_SKIN_NIGHTLY_DATE:?nightly date is required}T"??:??:??Z ]]; then
    echo "Nightly date must match the UTC build time." >&2
    exit 1
fi
published_nightly_is_newer() {
    local title_pattern='^Nightly ([0-9]+)\.([0-9]+) · ([0-9]{4}-[0-9]{2}-[0-9]{2})$'
    [[ $1 =~ $title_pattern ]] || return 1
    local run=${BASH_REMATCH[1]} attempt=${BASH_REMATCH[2]} day=${BASH_REMATCH[3]}
    if [[ $day != "$AE_SKIN_NIGHTLY_DATE" ]]; then
        [[ $day > $AE_SKIN_NIGHTLY_DATE ]]
        return
    fi
    local stamp_pattern='^<!-- ae-skin-build-utc: ([0-9-]+T[0-9:]+Z) -->$'
    if [[ $2 =~ $stamp_pattern && ${BASH_REMATCH[1]} != "$AE_SKIN_BUILD_UTC" ]]; then
        [[ ${BASH_REMATCH[1]} > $AE_SKIN_BUILD_UTC ]]
        return
    fi
    (( run > AE_SKIN_BUILD_RUN || (run == AE_SKIN_BUILD_RUN && attempt > GITHUB_RUN_ATTEMPT) ))
}
previous=$(gh api --paginate "$repo/releases" --jq '
    .[] | select(.tag_name == "nightly") | [.name, ((.body // "") | split("\n")[0])] | @tsv')
IFS=$'\t' read -r previous_title first_line <<< "$previous"
if published_nightly_is_newer "$previous_title" "$first_line"; then
    echo "A newer nightly build is already published."
    exit 0
fi

# Stage a distinct set so the previous links keep working throughout the upload.
build="-nightly-${AE_SKIN_BUILD_RUN}.${GITHUB_RUN_ATTEMPT}"
title="Nightly ${AE_SKIN_BUILD_RUN}.${GITHUB_RUN_ATTEMPT} · $AE_SKIN_NIGHTLY_DATE"
assets=()
notes="$RUNNER_TEMP/nightly-notes.md"
base_url="$GITHUB_SERVER_URL/$GITHUB_REPOSITORY"
if [[ -z "$tag_sha" ]]; then
    # The first nightly has no comparison base. The commits API is newest first.
    gh api "$repo/commits?sha=$GITHUB_SHA&per_page=8" --jq '{commits: reverse}' > "$comparison"
elif [[ "$tag_sha" == "$GITHUB_SHA" ]]; then
    printf '{"commits": []}\n' > "$comparison"
fi
printf '<!-- ae-skin-build-utc: %s -->\n\n' "$AE_SKIN_BUILD_UTC" > "$notes"
python3 "$script_dir/nightly_changelog.py" "$base_url" "$tag_sha" "$GITHUB_SHA" < "$comparison" >> "$notes"
printf '\nBuilt from [`%s`](%s/commit/%s).\n\n### Downloads\n\n' "${GITHUB_SHA:0:12}" "$base_url" "$GITHUB_SHA" >> "$notes"
for file in "${downloads[@]}"; do
    filename=${file/"$suffix"/"$build$suffix"}
    mv -- "$file" "$filename"
    assets+=("$filename")
done
feed="ae-skin-3d-appcast${build}${suffix}.xml"
mv ae-skin-3d-appcast.xml "$feed"
winfeed="ae-skin-3d-windows-appcast${build}${suffix}.xml"
mv ae-skin-3d-windows-appcast.xml "$winfeed"
checksum="ae-skin-3d-SHA256SUMS${build}${suffix}.txt"
sha256sum "${assets[@]}" "$feed" "$winfeed" > "$checksum"
assets+=("$checksum")
for file in "${assets[@]}"; do
    printf -- '- [%s](%s/releases/download/nightly/%s)\n' "$file" "$base_url" "$file" >> "$notes"
done

if [[ -z "$previous_title" ]]; then
    gh release create nightly --draft --prerelease --latest=false --title "$title" --target "$GITHUB_SHA" --notes-file "$notes"
fi
assets+=("$feed" "$winfeed")
gh release upload nightly "${assets[@]}" --clobber
gh release edit nightly --draft=false --prerelease --latest=false --target "$GITHUB_SHA" --title "$title" --notes-file "$notes"
if [[ -n "$tag_sha" && "$tag_sha" != "$GITHUB_SHA" ]]; then
    gh api --method PATCH "$repo/git/refs/tags/nightly" -f sha="$GITHUB_SHA" -F force=true --silent
fi

# Only retire our known platform files and checksums after the new set is linked.
old_names=$(gh release view nightly --json assets --jq '.assets[].name')
date_pattern='[0-9]{4}-[0-9]{2}-[0-9]{2}'
while IFS= read -r name; do
    [[ " ${assets[*]} " != *" $name "* ]] || continue
    # Older Linux nightlies shipped a standalone executable.
    for file in "${downloads[@]}" "ae-skin-3d-appcast${suffix}.xml" "ae-skin-3d-windows-appcast${suffix}.xml" "ae-skin-3d-macos-aarch64${suffix}.dmg" "ae-skin-3d-linux-x86_64${suffix}" "SHA256SUMS${suffix}.txt"; do
        stem=${file%"$suffix"*}
        ext=${file#*"$suffix"}
        ext=${ext/./\\.}
        legacy="^nightly-[0-9]+-[0-9]+-$stem(-$date_pattern)?$ext$"
        [[ $stem != SHA256SUMS ]] || stem=ae-skin-3d-SHA256SUMS
        current="^$stem-nightly-[0-9]+\.[0-9]+-$date_pattern$ext$"
        if [[ $name =~ $legacy || $name =~ $current ]]; then
            gh release delete-asset nightly "$name" --yes
            break
        fi
    done
done <<< "$old_names"
