"""
Safety helpers cho liva-voice.

Module thuần (chỉ dùng thư viện chuẩn, KHÔNG import fastapi/torch) gom các
phép kiểm tra dùng chung cho API và đường ống:

- validate_voice_name: tên giọng chỉ gồm chữ, số, ``_``, ``-`` (1-64 ký tự).
- safe_child: ghép đường dẫn con và bảo đảm không thoát khỏi thư mục gốc.
- validate_audio_url: chỉ nhận URL http/https có host, không bắt đầu bằng ``-``.
- resolve_reference_audio: chỉ chấp nhận file nằm trong thư mục cho phép.
"""

import re
from pathlib import Path
from urllib.parse import urlparse

# Chỉ chữ ASCII, số, gạch dưới và gạch ngang; độ dài 1-64.
_VOICE_NAME_RE = re.compile(r"^[A-Za-z0-9_-]{1,64}$")

_ALLOWED_URL_SCHEMES = ("http", "https")


def validate_voice_name(name) -> str:
    """Kiểm tra tên giọng, trả về chính nó nếu hợp lệ.

    Chỉ nhận chữ, số, ``_``, ``-``; độ dài 1-64. Từ chối ``.``/``..``, dấu
    ``/`` và ``\\``, ký tự điều khiển. Sai thì ném ``ValueError``.
    """
    if not isinstance(name, str):
        raise ValueError("voice name must be a string")

    if name in (".", ".."):
        raise ValueError("voice name must not be '.' or '..'")

    if "/" in name or "\\" in name:
        raise ValueError("voice name must not contain '/' or '\\'")

    if any(ord(ch) < 32 or ord(ch) == 127 for ch in name):
        raise ValueError("voice name must not contain control characters")

    if not _VOICE_NAME_RE.match(name):
        raise ValueError(
            "voice name must be 1-64 characters of letters, digits, '_' or '-'"
        )

    return name


def safe_child(base: Path, name: str) -> Path:
    """Trả về ``base / name`` đã ``resolve()``.

    Ném ``ValueError`` nếu kết quả không nằm trong ``base.resolve()`` (ví dụ do
    ``..`` lồng nhau hoặc symlink trỏ ra ngoài).
    """
    base_path = Path(base).resolve()
    candidate = (base_path / name).resolve()

    if candidate != base_path and base_path not in candidate.parents:
        raise ValueError(f"path escapes base directory: {name!r}")

    return candidate


def validate_audio_url(url) -> str:
    """Kiểm tra URL audio, trả về chính nó nếu hợp lệ.

    Chỉ nhận ``http://`` hoặc ``https://`` có host; từ chối chuỗi bắt đầu bằng
    ``-`` (để tránh bị hiểu là tuỳ chọn dòng lệnh). Sai thì ném ``ValueError``.
    """
    if not isinstance(url, str):
        raise ValueError("audio url must be a string")

    if url.startswith("-"):
        raise ValueError("audio url must not start with '-'")

    parsed = urlparse(url)

    if parsed.scheme not in _ALLOWED_URL_SCHEMES:
        raise ValueError("audio url must use http:// or https://")

    if not parsed.hostname:
        raise ValueError("audio url must include a host")

    return url


def resolve_reference_audio(path, allowed_root: Path) -> Path:
    """Trả về đường dẫn tuyệt đối của file tham chiếu trong ``allowed_root``.

    Chỉ chấp nhận file nằm trong ``allowed_root`` (ví dụ ``workspace/``). Đường
    dẫn tương đối được ghép với ``allowed_root`` trước khi ``resolve()`` (không
    theo cwd của tiến trình). Ném ``ValueError`` nếu nằm ngoài, không phải file
    hoặc không tồn tại.
    """
    root = Path(allowed_root).resolve()
    raw = Path(path)

    if not raw.is_absolute():
        raw = root / raw

    candidate = raw.resolve()

    if candidate != root and root not in candidate.parents:
        raise ValueError("reference audio must be inside the allowed root")

    if not candidate.is_file():
        raise ValueError("reference audio must be an existing file")

    return candidate