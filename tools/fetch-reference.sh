#!/bin/sh
# Fetches scripted-yaml 0.3.0 (commit a28edfd), the reference the conformance suite and the slug
# table are generated from, into .scripted-yaml/ (ignored by git), and installs its packages.
# Run from the repository root: sh tools/fetch-reference.sh
set -e
COMMIT=a28edfdb7bb6a03ee50c25f46b2d56db92aabd9f
if [ ! -d .scripted-yaml/.git ]; then
  git clone --quiet https://github.com/DavertMik/scripted-yaml .scripted-yaml
fi
git -C .scripted-yaml fetch --quiet origin "$COMMIT" 2>/dev/null || true
git -C .scripted-yaml checkout --quiet "$COMMIT"
(cd .scripted-yaml && bun install --silent)
echo "scripted-yaml $(git -C .scripted-yaml rev-parse --short HEAD) is in .scripted-yaml/"
