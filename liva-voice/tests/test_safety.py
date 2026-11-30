"""
Test cho liva-voice/src/safety.py.

Chạy được bằng thư viện chuẩn, KHÔNG cần cài fastapi/torch:

    python3 -m unittest discover -s liva-voice/tests -t liva-voice

safety.py được nạp thẳng theo đường dẫn file để tránh chạy ``src/__init__.py``
(vốn import torch ở cấp mô-đun).
"""

import ast
import importlib.util
import os
import tempfile
import unittest
from pathlib import Path
from urllib.parse import unquote

_HERE = Path(__file__).resolve().parent
_SAFETY_PATH = _HERE.parent / "src" / "safety.py"
_AUDIO_PROCESSOR_PATH = _HERE.parent / "src" / "audio_processor.py"
_spec = importlib.util.spec_from_file_location("liva_voice_safety", _SAFETY_PATH)
safety = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(safety)

validate_voice_name = safety.validate_voice_name
safe_child = safety.safe_child
validate_audio_url = safety.validate_audio_url
resolve_reference_audio = safety.resolve_reference_audio


class ValidateVoiceNameTests(unittest.TestCase):
    def test_valid_names(self):
        for name in ("my_voice", "voice-1", "A", "0", "a" * 64):
            self.assertEqual(validate_voice_name(name), name)

    def test_rejects_dot_and_dotdot(self):
        for name in (".", ".."):
            with self.assertRaises(ValueError):
                validate_voice_name(name)

    def test_rejects_percent_encoded_dotdot_after_decode(self):
        with self.assertRaises(ValueError):
            validate_voice_name(unquote("%2E%2E"))

    def test_rejects_slashes(self):
        for name in ("a/b", "a\\b"):
            with self.assertRaises(ValueError):
                validate_voice_name(name)

    def test_rejects_empty(self):
        with self.assertRaises(ValueError):
            validate_voice_name("")

    def test_rejects_too_long(self):
        with self.assertRaises(ValueError):
            validate_voice_name("a" * 65)

    def test_rejects_control_and_space(self):
        for name in ("a b", "a\x00b", "a\nb"):
            with self.assertRaises(ValueError):
                validate_voice_name(name)

    def test_rejects_non_string(self):
        for name in (None, 123, b"voice"):
            with self.assertRaises(ValueError):
                validate_voice_name(name)


class SafeChildTests(unittest.TestCase):
    def test_valid_child_within_base(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            child = safe_child(base, "models/voice1")
            self.assertEqual(child, (base / "models" / "voice1").resolve())
            self.assertIn(base.resolve(), child.parents)

    def test_empty_name_returns_base(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            self.assertEqual(safe_child(base, ""), base.resolve())

    def test_rejects_absolute_name(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            with self.assertRaises(ValueError):
                safe_child(base, "/etc")

    def test_rejects_nested_dotdot_escape(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            with self.assertRaises(ValueError):
                safe_child(base, "sub/../../escape")

    def test_rejects_symlink_escape(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp) / "base"
            outside = Path(tmp) / "outside"
            base.mkdir()
            outside.mkdir()
            link = base / "link"
            try:
                os.symlink(outside, link)
            except (OSError, NotImplementedError):
                self.skipTest("symlink not supported on this platform")
            with self.assertRaises(ValueError):
                safe_child(base, "link/secret")


class ValidateAudioUrlTests(unittest.TestCase):
    def test_accepts_http_and_https(self):
        self.assertEqual(
            validate_audio_url("https://example.com/a.mp3"),
            "https://example.com/a.mp3",
        )
        self.assertEqual(
            validate_audio_url("http://example.com/a.mp3"),
            "http://example.com/a.mp3",
        )

    def test_rejects_leading_dash(self):
        for url in ("-o x", "-https://x", "-http://x"):
            with self.assertRaises(ValueError):
                validate_audio_url(url)

    def test_rejects_file_scheme(self):
        with self.assertRaises(ValueError):
            validate_audio_url("file:///etc/passwd")

    def test_rejects_missing_host(self):
        for url in (
            "https://",
            "http://",
            "",
            "ftp://example.com/a.mp3",
            "http://:80",
            "https://@/",
        ):
            with self.assertRaises(ValueError):
                validate_audio_url(url)

    def test_rejects_non_string(self):
        for url in (None, 123):
            with self.assertRaises(ValueError):
                validate_audio_url(url)


class ResolveReferenceAudioTests(unittest.TestCase):
    def test_accepts_file_inside_root(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "workspace"
            root.mkdir()
            target = root / "ref.wav"
            target.write_bytes(b"data")
            resolved = resolve_reference_audio(str(target), root)
            self.assertEqual(resolved, target.resolve())

    def test_accepts_relative_path_under_root(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "workspace"
            (root / "chunks").mkdir(parents=True)
            target = root / "chunks" / "x.wav"
            target.write_bytes(b"data")
            resolved = resolve_reference_audio("chunks/x.wav", root)
            self.assertEqual(resolved, target.resolve())

    def test_rejects_file_outside_root(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "workspace"
            root.mkdir()
            outside = Path(tmp) / "secret.wav"
            outside.write_bytes(b"data")
            with self.assertRaises(ValueError):
                resolve_reference_audio(str(outside), root)

    def test_rejects_relative_dotdot_escape(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "workspace"
            root.mkdir()
            (Path(tmp) / "secret.wav").write_bytes(b"data")
            with self.assertRaises(ValueError):
                resolve_reference_audio("../secret.wav", root)

    def test_rejects_symlink_escape_inside_root(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "workspace"
            root.mkdir()
            outside = Path(tmp) / "secret.wav"
            outside.write_bytes(b"data")
            link = root / "link.wav"
            try:
                os.symlink(outside, link)
            except (OSError, NotImplementedError):
                self.skipTest("symlink not supported on this platform")
            with self.assertRaises(ValueError):
                resolve_reference_audio("link.wav", root)

    def test_rejects_root_itself(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "workspace"
            root.mkdir()
            with self.assertRaises(ValueError):
                resolve_reference_audio(str(root), root)

    def test_rejects_missing_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "workspace"
            root.mkdir()
            with self.assertRaises(ValueError):
                resolve_reference_audio("missing.wav", root)


class YtDlpCommandTests(unittest.TestCase):
    """Kiểm tra lệnh yt-dlp đặt ``--`` ngay trước URL (đọc AST, không cần torch)."""

    def test_double_dash_precedes_url(self):
        source = _AUDIO_PROCESSOR_PATH.read_text(encoding="utf-8")
        tree = ast.parse(source)
        found = False
        for node in ast.walk(tree):
            if not isinstance(node, ast.List):
                continue
            elts = node.elts
            for i, elt in enumerate(elts[:-1]):
                if isinstance(elt, ast.Constant) and elt.value == "--":
                    nxt = elts[i + 1]
                    if isinstance(nxt, ast.Name) and nxt.id == "url":
                        found = True
        self.assertTrue(
            found,
            "yt-dlp command must place '--' immediately before the url argument",
        )


if __name__ == "__main__":
    unittest.main()