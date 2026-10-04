#!/bin/sh
# One-time setup: Python environment inside the skill folder plus the rubberband stretcher.
set -e
DIR="$(cd "$(dirname "$0")/.." && pwd)"
if [ ! -x "$DIR/.venv/bin/python" ]; then
  python3 -m venv "$DIR/.venv"
  "$DIR/.venv/bin/pip" install -q numpy scipy soundfile librosa
fi
"$DIR/.venv/bin/python" -c "import librosa, soundfile, scipy; print('python env ok: librosa', librosa.__version__)"
command -v rubberband-r3 >/dev/null || { echo "rubberband missing - install with: brew install rubberband"; exit 1; }
echo "rubberband ok: $(rubberband-r3 --version 2>&1 | head -1)"
