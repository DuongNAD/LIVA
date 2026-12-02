"""
Unit & integration tests cho sửa lỗi N5 trong liva-voice:
- VRAMManager.release() (@staticmethod đọc _debug ở cấp lớp, không ném AttributeError)
- GPULockContext.__aexit__() luôn nhả VRAMManager.gpu_lock (kể cả khi có lỗi)
- VRAMManager.is_cuda_available / VRAMManager.cuda_available() trả về bool thật
- GET /health trả HTTP 200 với JSON hợp lệ cho cả nhánh CPU và CUDA
- POST /clone chạy trọn tới status="completed" (và "failed" khi bước 1 lỗi) mà không rò khoá GPU

Chạy được không cần tải model hay cài gói bổ sung:
    python -m unittest discover -s liva-voice/tests -t liva-voice -v
"""

import asyncio
import importlib
import sys
import tempfile
import types
import unittest
from dataclasses import dataclass
from pathlib import Path
from unittest import mock

_LIVA_VOICE_ROOT = Path(__file__).resolve().parent.parent


def _install_missing_optional_stubs():
    """Chèn stub tối thiểu vào sys.modules cho các gói ML nặng chưa cài, rồi hoàn tác sau test."""
    saved = {}
    injected = []

    def _inject(name: str, mod: types.ModuleType) -> None:
        if name not in sys.modules:
            saved[name] = None
            sys.modules[name] = mod
            injected.append(name)

    # Chỉ stub nếu máy kiểm không cài torch
    if importlib.util.find_spec("torch") is None:
        torch_mod = types.ModuleType("torch")
        cuda_mod = types.SimpleNamespace(
            is_available=lambda: False,
            empty_cache=lambda: None,
            synchronize=lambda: None,
            memory_allocated=lambda: 0,
            get_device_properties=lambda _idx: types.SimpleNamespace(total_memory=0),
        )
        torch_mod.cuda = cuda_mod
        torch_mod.Tensor = object
        _inject("torch", torch_mod)

    # Stub torchaudio nếu chưa cài (AudioProcessor import ở cấp module)
    if importlib.util.find_spec("torchaudio") is None:
        ta_mod = types.ModuleType("torchaudio")
        ta_mod.info = lambda _p: types.SimpleNamespace(
            num_frames=32000, sample_rate=16000, num_channels=1
        )
        ta_mod.load = lambda _p: (None, 16000)
        ta_mod.save = lambda *_a, **_kw: None
        _inject("torchaudio", ta_mod)

    # Stub num2words để VietnameseNormalizer.__init__ không bao giờ gọi pip install lúc chạy test
    if importlib.util.find_spec("num2words") is None:
        n2w_mod = types.ModuleType("num2words")
        n2w_mod.num2words = lambda n, lang="vi": str(n)
        _inject("num2words", n2w_mod)

    def _cleanup() -> None:
        for name in injected:
            sys.modules.pop(name, None)

    return _cleanup


def _load_liva_voice_modules():
    """Nạp vram_manager, voice_pipeline và liva_api bằng sys.path trỏ vào liva-voice/."""
    root_str = str(_LIVA_VOICE_ROOT)
    added_path = False
    if root_str not in sys.path:
        sys.path.insert(0, root_str)
        added_path = True

    cleanup_stubs = _install_missing_optional_stubs()

    # Tạm ngăn tải liva_api tạo ./workspace trong thư mục hiện tại bằng cách đổi cwd sang tmpdir
    tmp_dir = tempfile.TemporaryDirectory()
    prev_cwd = Path.cwd()
    try:
        import os

        os.chdir(tmp_dir.name)
        vram_mod = importlib.import_module("src.vram_manager")
        pipeline_mod = importlib.import_module("src.voice_pipeline")
        api_mod = None
        if importlib.util.find_spec("fastapi") is not None:
            api_mod = importlib.import_module("liva_api")
    finally:
        import os

        os.chdir(prev_cwd)

    def _teardown():
        tmp_dir.cleanup()
        cleanup_stubs()
        if added_path and root_str in sys.path:
            sys.path.remove(root_str)

    return vram_mod, pipeline_mod, api_mod, _teardown


class VramManagerFixTests(unittest.IsolatedAsyncioTestCase):
    """Kiểm tra trực tiếp sửa lỗi VRAMManager._debug, is_cuda_available và GPULockContext."""

    @classmethod
    def setUpClass(cls):
        cls.vram_mod, cls.pipeline_mod, cls.api_mod, cls._cleanup = (
            _load_liva_voice_modules()
        )

    @classmethod
    def tearDownClass(cls):
        cls._cleanup()

    def setUp(self):
        # Đảm bảo mỗi test bắt đầu với lock rảnh trên vòng sự kiện sạch
        self.vram_mod.VRAMManager.gpu_lock = asyncio.Lock()

    def test_release_staticmethod_reads_class_debug_without_attribute_error(self):
        VRAMManager = self.vram_mod.VRAMManager
        self.assertTrue(hasattr(VRAMManager, "_debug"))
        with mock.patch.object(
            self.vram_mod.torch.cuda, "is_available", return_value=False
        ), mock.patch.object(self.vram_mod.gc, "collect") as gc_spy:
            VRAMManager.release()
            gc_spy.assert_called_once()

    def test_release_clears_cuda_cache_when_available(self):
        VRAMManager = self.vram_mod.VRAMManager
        fake_props = types.SimpleNamespace(total_memory=4096 * 1024**2)
        with mock.patch.object(
            self.vram_mod.torch.cuda, "is_available", return_value=True
        ), mock.patch.object(
            self.vram_mod.torch.cuda, "empty_cache", create=True
        ) as empty_spy, mock.patch.object(
            self.vram_mod.torch.cuda, "synchronize", create=True
        ) as sync_spy, mock.patch.object(
            self.vram_mod.torch.cuda, "memory_allocated", return_value=1024 * 1024**2
        ), mock.patch.object(
            self.vram_mod.torch.cuda,
            "get_device_properties",
            return_value=fake_props,
        ):
            VRAMManager.release()
            empty_spy.assert_called_once()
            sync_spy.assert_called_once()

    def test_is_cuda_available_returns_real_bool_on_class_and_instance(self):
        VRAMManager = self.vram_mod.VRAMManager
        with mock.patch.object(
            self.vram_mod.torch.cuda, "is_available", return_value=False
        ):
            class_val = VRAMManager.is_cuda_available
            inst_val = VRAMManager().is_cuda_available
            self.assertIs(type(class_val), bool)
            self.assertIs(type(inst_val), bool)
            self.assertFalse(class_val)
            self.assertFalse(inst_val)
            self.assertFalse(VRAMManager.cuda_available())

        with mock.patch.object(
            self.vram_mod.torch.cuda, "is_available", return_value=True
        ), mock.patch.object(
            self.vram_mod.torch.cuda,
            "get_device_properties",
            return_value=types.SimpleNamespace(total_memory=4096 * 1024**2),
        ):
            class_val = VRAMManager.is_cuda_available
            inst_val = VRAMManager().is_cuda_available
            self.assertIs(type(class_val), bool)
            self.assertIs(type(inst_val), bool)
            self.assertTrue(class_val)
            self.assertTrue(inst_val)
            self.assertTrue(VRAMManager.cuda_available())

    async def test_gpu_lock_context_releases_lock_on_normal_error_and_release_failure(
        self,
    ):
        VRAMManager = self.vram_mod.VRAMManager
        GPULockContext = self.vram_mod.GPULockContext

        # 1. Thoát bình thường -> lock phải nhả
        with mock.patch.object(
            self.vram_mod.torch.cuda, "is_available", return_value=False
        ):
            async with GPULockContext(VRAMManager()):
                self.assertTrue(VRAMManager.gpu_lock.locked())
            self.assertFalse(VRAMManager.gpu_lock.locked())

            # 2. Ngoại lệ trong thân -> lock phải nhả
            with self.assertRaises(RuntimeError):
                async with GPULockContext(VRAMManager()):
                    self.assertTrue(VRAMManager.gpu_lock.locked())
                    raise RuntimeError("boom")
            self.assertFalse(VRAMManager.gpu_lock.locked())

            # 3. Kể cả khi VRAMManager.release() ném lỗi -> finally vẫn nhả lock
            with mock.patch.object(
                VRAMManager, "release", side_effect=RuntimeError("release fail")
            ):
                with self.assertRaises(RuntimeError):
                    async with GPULockContext(VRAMManager()):
                        self.assertTrue(VRAMManager.gpu_lock.locked())
            self.assertFalse(VRAMManager.gpu_lock.locked())


@dataclass
class _FakeAudioInfo:
    duration_sec: float = 3.0


class _FakeSegment:
    def __init__(self, text: str):
        self.text = text


class _FakeSegmentInfo:
    no_speech_prob: float = 0.05


class ApiHealthAndCloneTests(unittest.TestCase):
    """Kiểm tra HTTP thật qua FastAPI TestClient cho GET /health và POST /clone."""

    @classmethod
    def setUpClass(cls):
        cls.vram_mod, cls.pipeline_mod, cls.api_mod, cls._cleanup = (
            _load_liva_voice_modules()
        )
        if cls.api_mod is None or importlib.util.find_spec("httpx") is None:
            raise unittest.SkipTest("fastapi hoặc httpx chưa cài trên máy kiểm")
        from fastapi.testclient import TestClient

        cls.TestClient = TestClient

    @classmethod
    def tearDownClass(cls):
        cls._cleanup()

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self._orig_pipeline = self.api_mod.pipeline
        self.api_mod.tasks.clear()
        self.vram_mod.VRAMManager.gpu_lock = asyncio.Lock()
        self.api_mod.pipeline = self.pipeline_mod.VoicePipeline(
            workspace=self._tmp.name
        )

    def tearDown(self):
        self.api_mod.pipeline = self._orig_pipeline
        self.api_mod.tasks.clear()
        self._tmp.cleanup()

    def test_health_returns_200_json_on_cpu_and_cuda(self):
        with self.TestClient(self.api_mod.app) as client:
            # Nhánh CPU (không CUDA): không trả vram_*, gpu_available phải là bool False
            with mock.patch.object(
                self.vram_mod.torch.cuda, "is_available", return_value=False
            ):
                resp = client.get("/health")
            self.assertEqual(resp.status_code, 200)
            body = resp.json()
            self.assertEqual(body, {"service": "healthy", "gpu_available": False})
            self.assertIs(type(body["gpu_available"]), bool)

            # Nhánh CUDA: trả gpu_available=True kèm thông số VRAM hợp lệ
            fake_props = types.SimpleNamespace(total_memory=8192 * 1024**2)
            with mock.patch.object(
                self.vram_mod.torch.cuda, "is_available", return_value=True
            ), mock.patch.object(
                self.vram_mod.torch.cuda,
                "get_device_properties",
                return_value=fake_props,
            ), mock.patch.object(
                self.vram_mod.torch.cuda,
                "memory_allocated",
                return_value=2048 * 1024**2,
            ):
                resp_gpu = client.get("/health")
            self.assertEqual(resp_gpu.status_code, 200)
            body_gpu = resp_gpu.json()
            self.assertTrue(body_gpu["gpu_available"])
            self.assertAlmostEqual(body_gpu["vram_total_mb"], 8192.0, places=2)
            self.assertAlmostEqual(body_gpu["vram_free_mb"], 6144.0, places=2)

    def test_clone_runs_to_completion_and_releases_gpu_lock(self):
        workspace = Path(self._tmp.name)
        chunks_dir = workspace / "chunks"
        chunks_dir.mkdir(parents=True, exist_ok=True)
        chunk_wav = chunks_dir / "chunk_0000.wav"
        chunk_wav.write_bytes(b"RIFF0000WAVEfmt ")

        observed_whisper_devices = []

        class _FakeWhisperModel:
            def __init__(self, _model_size, device="cpu", compute_type="int8"):
                observed_whisper_devices.append((device, compute_type))

            def transcribe(self, *_args, **_kwargs):
                # 6 từ trong 3.0 s = 2.0 từ/giây -> qua HallucinationFilter (1.0..5.0)
                return (
                    [_FakeSegment("xin chào đây là giọng mẫu")],
                    _FakeSegmentInfo(),
                )

        fake_fw_mod = types.ModuleType("faster_whisper")
        fake_fw_mod.WhisperModel = _FakeWhisperModel

        async def _fake_process_url(_url: str):
            return [chunk_wav]

        async def _fake_train(config):
            config.output_dir.mkdir(parents=True, exist_ok=True)
            return config.output_dir

        with mock.patch.dict(sys.modules, {"faster_whisper": fake_fw_mod}), mock.patch.object(
            self.vram_mod.torch.cuda, "is_available", return_value=False
        ), mock.patch.object(
            self.api_mod.pipeline.audio_processor,
            "process_url",
            side_effect=_fake_process_url,
        ), mock.patch.object(
            self.api_mod.pipeline.audio_processor,
            "get_audio_info",
            return_value=_FakeAudioInfo(duration_sec=3.0),
        ), mock.patch.object(
            self.api_mod.pipeline.gpt_sovits,
            "train",
            side_effect=_fake_train,
        ):
            with self.TestClient(self.api_mod.app) as client:
                # Lượt 1: POST /clone phải chạy hết 6 bước tới status="completed"
                r1 = client.post(
                    "/clone",
                    json={
                        "audio_url": "https://example.com/sample.wav",
                        "voice_name": "lyra_test_1",
                        "do_speaker_verify": False,
                    },
                )
                self.assertEqual(r1.status_code, 200)
                task_id_1 = r1.json()["task_id"]

                st1 = client.get(f"/status/{task_id_1}").json()
                self.assertEqual(st1["status"], "completed", msg=f"Lượt 1 lỗi: {st1}")
                self.assertIsNone(st1["error"])
                self.assertEqual(st1["result"]["stats"]["dataset_size"], 1)

                res1 = client.get(f"/result/{task_id_1}")
                self.assertEqual(res1.status_code, 200)
                self.assertIn("lyra_test_1", res1.json()["model_path"])

                # Không có CUDA -> Whisper phải chạy device="cpu" (không còn bị property truthy đánh lừa)
                self.assertEqual(observed_whisper_devices, [("cpu", "int8")])

                # Khoá GPU BẮT BUỘC đã được nhả sau lượt 1
                self.assertFalse(self.vram_mod.VRAMManager.gpu_lock.locked())

                # Lượt 2 nối tiếp ngay sau lượt 1: chứng minh không treo deadlock trên gpu_lock
                r2 = client.post(
                    "/clone",
                    json={
                        "audio_url": "https://example.com/sample.wav",
                        "voice_name": "lyra_test_2",
                        "do_speaker_verify": False,
                    },
                )
                self.assertEqual(r2.status_code, 200)
                task_id_2 = r2.json()["task_id"]
                st2 = client.get(f"/status/{task_id_2}").json()
                self.assertEqual(st2["status"], "completed", msg=f"Lượt 2 lỗi: {st2}")
                self.assertFalse(self.vram_mod.VRAMManager.gpu_lock.locked())

    def test_clone_error_preserves_original_error_and_releases_gpu_lock(self):
        async def _boom(_url: str):
            raise RuntimeError("yt-dlp failed cleanly")

        with mock.patch.object(
            self.vram_mod.torch.cuda, "is_available", return_value=False
        ), mock.patch.object(
            self.api_mod.pipeline.audio_processor,
            "process_url",
            side_effect=_boom,
        ):
            with self.TestClient(self.api_mod.app) as client:
                resp = client.post(
                    "/clone",
                    json={
                        "audio_url": "https://example.com/broken.wav",
                        "voice_name": "lyra_err_1",
                        "do_speaker_verify": False,
                    },
                )
                self.assertEqual(resp.status_code, 200)
                task_id = resp.json()["task_id"]

                st = client.get(f"/status/{task_id}").json()
                self.assertEqual(st["status"], "failed")
                # Lỗi gốc phải được giữ nguyên, không bị AttributeError(_debug) che mất
                self.assertIn("yt-dlp failed cleanly", st["error"])
                self.assertNotIn("_debug", st["error"])
                # Khoá GPU vẫn phải được nhả sạch
                self.assertFalse(self.vram_mod.VRAMManager.gpu_lock.locked())


if __name__ == "__main__":
    unittest.main()
