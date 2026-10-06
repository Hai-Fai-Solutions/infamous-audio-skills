"""The helper and the main app must agree on the protocol number."""

import re
from pathlib import Path

from infamous_audio_separate.protocol import PROTOCOL

APP_DOMAIN = (
    Path(__file__).resolve().parents[2] / "src" / "infamous_audio" / "domain" / "separation.py"
)


def test_protocol_matches_main_app_constant() -> None:
    match = re.search(
        r"^SEPARATION_PROTOCOL(?:: int)? = (\d+)$", APP_DOMAIN.read_text(), re.MULTILINE
    )
    assert match is not None, "SEPARATION_PROTOCOL not found in the main app"
    assert PROTOCOL == int(match.group(1))
