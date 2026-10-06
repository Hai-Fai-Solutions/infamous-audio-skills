"""PyInstaller entry point for infamous-audio-separate."""

import sys

from infamous_audio_separate.cli import main

if __name__ == "__main__":
    sys.exit(main())
