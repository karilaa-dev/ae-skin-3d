#!/usr/bin/env bash
set -euo pipefail
cd "$1"
export GH_REPO="$GITHUB_REPOSITORY"

downloads=(ae-skin-3d-windows-x86_64.exe ae-skin-3d-macos-aarch64.dmg ae-skin-3d-linux-x86_64)
if [[ "$GITHUB_REF" != refs/heads/main ]]; then
    sha256sum "${downloads[@]}" > SHA256SUMS.txt
    gh release create "$GITHUB_REF_NAME" --verify-tag --generate-notes "${downloads[@]}" SHA256SUMS.txt
    exit
fi

# A slower or retried run must not move the nightly back to an older commit.
repo="repos/$GITHUB_REPOSITORY"
tag_sha=$(gh api "$repo/git/matching-refs/tags/nightly" --jq '.[] | select(.ref == "refs/tags/nightly") | .object.sha')
if [[ -n "$tag_sha" && "$tag_sha" != "$GITHUB_SHA" ]]; then
    relation=$(gh api "$repo/compare/$tag_sha...$GITHUB_SHA" --jq .status)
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

# Stage a distinct set so that the previous links work throughout the upload.
prefix="nightly-${GITHUB_RUN_NUMBER}-${GITHUB_RUN_ATTEMPT}-"
assets=()
notes="$RUNNER_TEMP/nightly-notes.md"
base_url="$GITHUB_SERVER_URL/$GITHUB_REPOSITORY"
printf 'Built from [`%s`](%s/commit/%s).\n\n' "${GITHUB_SHA:0:12}" "$base_url" "$GITHUB_SHA" > "$notes"
for file in "${downloads[@]}"; do
    mv -- "$file" "$prefix$file"
    assets+=("$prefix$file")
done
sha256sum "${assets[@]}" > "${prefix}SHA256SUMS.txt"
assets+=("${prefix}SHA256SUMS.txt")
for file in "${assets[@]}"; do
    printf -- '- [%s](%s/releases/download/nightly/%s)\n' "${file#"$prefix"}" "$base_url" "$file" >> "$notes"
done

# Listing includes an unfinished draft, so a failed first upload can be retried.
release_id=$(gh api --paginate "$repo/releases" --jq '.[] | select(.tag_name == "nightly") | .id')
if [[ -z "$release_id" ]]; then
    gh release create nightly --draft --prerelease --latest=false --title Nightly --target "$GITHUB_SHA" --notes-file "$notes"
fi
gh release upload nightly "${assets[@]}" --clobber
gh release edit nightly --draft=false --prerelease --latest=false --target "$GITHUB_SHA" --title Nightly --notes-file "$notes"
if [[ -n "$tag_sha" && "$tag_sha" != "$GITHUB_SHA" ]]; then
    gh api --method PATCH "$repo/git/refs/tags/nightly" -f sha="$GITHUB_SHA" -F force=true --silent
fi

# Only retire superseded downloads after the complete new set is linked.
old_names=$(gh release view nightly --json assets --jq '.assets[].name')
while IFS= read -r name; do
    if [[ "$name" == nightly-* && "$name" != "$prefix"* ]]; then
        gh release delete-asset nightly "$name" --yes
    fi
done <<< "$old_names"
