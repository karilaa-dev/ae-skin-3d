"""Render a compact section shared by the rolling release and the updater."""

import json
import re
import sys


def subject(message):
    title = re.split(r"[\r\n]", message, maxsplit=1)[0].strip() or "Untitled commit"
    if len(title) > 120:
        title = title[:119].rstrip() + "…"
    # Commit text must not inject links, images or HTML into the update dialog.
    return re.sub(r"([\\`*_~\[\]<>&])", r"\\\1", title)


def changelog(comparison, repo, previous, head):
    # GitHub's unpaginated comparison ends with the newest commits, even
    # when the full history exceeds the API's 250-commit response limit.
    commits = comparison["commits"][-8:]
    heading = "Changes since the previous nightly" if previous else "Recent commits"
    lines = ["<!-- ae-skin-nightly-changelog -->", f"### {heading}", ""]
    if previous == head:
        lines.append("Rebuilt from the same commit as the previous nightly.")
    for commit in reversed(commits):
        sha = commit["sha"]
        title = subject(commit["commit"]["message"])
        lines.append(f"- [`{sha[:7]}`]({repo}/commit/{sha}) {title}")
    total = comparison.get("total_commits", len(commits))
    if previous and total > len(commits):
        lines.extend(["", f"[View all {total} commits]({repo}/compare/{previous}...{head})"])
    lines.append("<!-- /ae-skin-nightly-changelog -->")
    return "\n".join(lines)


if __name__ == "__main__":
    print(changelog(json.load(sys.stdin), *sys.argv[1:]))
