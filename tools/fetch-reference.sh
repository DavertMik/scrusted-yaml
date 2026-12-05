#!/bin/sh
# Fetches scripted-yaml 0.3.4 with PR #16 (commit 2443af4: presence, positive and a lenient number), the reference the conformance suite and the slug
# table are generated from, into .scripted-yaml/ (ignored by git), and installs its packages.
# Run from the repository root: sh tools/fetch-reference.sh
set -e
COMMIT=2443af4cf5fdc30cc3b37656b49d160c1c0aba78
if [ ! -d .scripted-yaml/.git ]; then
  git clone --quiet https://github.com/DavertMik/scripted-yaml .scripted-yaml
fi
git -C .scripted-yaml fetch --quiet origin "$COMMIT" 2>/dev/null || true
git -C .scripted-yaml checkout --quiet "$COMMIT"
(cd .scripted-yaml && bun install --silent)
echo "scripted-yaml $(git -C .scripted-yaml rev-parse --short HEAD) is in .scripted-yaml/"
