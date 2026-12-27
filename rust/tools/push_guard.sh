#!/bin/bash
# Отправка ветки guard: только после чистой проверки на секреты.
set -euo pipefail
cd "$(dirname "$0")/../.."; git fetch -q origin
gitleaks detect --source . --log-opts="origin/guard..guard" --redact --no-banner
git push origin guard
