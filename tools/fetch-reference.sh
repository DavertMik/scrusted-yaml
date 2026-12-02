#!/bin/sh
# Fetches scripted-yaml 0.3.0 (commit cf4084a), the reference the conformance suite and the slug
# table are generated from, into .scripted-yaml/ (ignored by git), and installs its packages.
# Run from the repository root: sh tools/fetch-reference.sh
set -e
COMMIT=cf4084abaa7da1c268416775a3c7c9c8025de364
if [ ! -d .scripted-yaml/.git ]; then
  git clone --quiet https://github.com/DavertMik/scripted-yaml .scripted-yaml
fi
git -C .scripted-yaml fetch --quiet origin "$COMMIT" 2>/dev/null || true
git -C .scripted-yaml checkout --quiet "$COMMIT"
(cd .scripted-yaml && bun install --silent)
echo "scripted-yaml $(git -C .scripted-yaml rev-parse --short HEAD) is in .scripted-yaml/"
