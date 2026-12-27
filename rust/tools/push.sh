#!/bin/bash
# отправка только после чистой проверки на секреты
set -euo pipefail
cd ~/projects/voice-assistant-orb; git fetch -q origin
gitleaks detect --source . --log-opts="origin/main..orb" --redact --no-banner
git push origin orb:main
