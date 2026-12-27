#!/bin/sh
# Fails if a commit credits Claude, from the first commit up to the one given:
#
#   .github/credit.sh [commit]
#
# GitHub lists whoever is behind these addresses as a contributor. A commit may
# still talk about Claude, because the app does.
set -eu

if [ "$(git rev-parse --is-shallow-repository)" = true ]; then
    echo "This needs the whole history: git fetch --unshallow" >&2
    exit 1
fi

claude='(@anthropic\.com|[+<]claude(\[bot\])?@users\.noreply\.github\.com)>'
found() { git log --extended-regexp --regexp-ignore-case --format='%h %s' "$@" "$commit" --; }

commit=$(git rev-parse --verify "${1:-HEAD}^{commit}")
by=$(found --author="$claude")
from=$(found --committer="$claude")
with=$(found --grep="^co-authored-by:.*$claude" --grep='^claude-session:')
commits=$(printf '%s\n' "$by" "$from" "$with" | sed '/^$/d' | sort -u)
[ -n "$commits" ] || exit 0

cat >&2 <<EOF
These commits credit Claude, which is never a contributor here (see AGENTS.md):

$commits

Set user.name and user.email to the person you work for, and take the lines
Co-Authored-By and Claude-Session out of the messages.
EOF
exit 1
