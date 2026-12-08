/**
 * k88VoiceAudioSettings.test.ts — Kiểm thử K88 PR 2 (UI Runtime cài đặt thoại)
 * ==============================================================================
 * Phủ đủ 4 yêu cầu của kế hoạch K70 §1.5, §2.5, §4.5, §6:
 * 1. Liệt kê & lọc thiết bị micro (`audioinput`), fallback nhãn rỗng, không kéo `@tauri-apps`/`useGateway` (K17).
 * 2. Chọn mic trong `useVoicePipeline`: truyền `deviceId: { exact }`, fallback OS default khi `OverconstrainedError` /
 *    `NotFoundError`, đổi mic nóng khi đang chạy ở desktop, và GIỮ BẤT BIẾN D22 (không mở mic khi `voiceRoute === 'cup'`).
 * 3. Chuẩn hoá & kẹp `liva_wake_speech_floor`, `liva_voice_tts_volume`, `liva_voice_tts_speed` khi `localStorage` bẩn.
 * 4. Đồng bộ liên cửa sổ Dashboard ↔ Widget qua `StorageEvent`.
 */
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const mockGetUserMedia = vi.fn();
const mockEnumerateDevices = vi.fn();
const mockWorkers: MockWorker[] = [];

class MockAudioWorkletNode {
  port = {
    onmessage: null as ((event: MessageEvent<Float32Array>) => void) | null,
  };
  connect = vi.fn();
  disconnect = vi.fn();
}

const mockAudioContext = {
  audioWorklet: {
    addModule: vi.fn().mockResolvedValue(undefined),
  },
  createMediaStreamSource: vi.fn().mockReturnValue({
    connect: vi.fn(),
    disconnect: vi.fn(),
  }),
  createAnalyser: vi.fn().mockReturnValue({
    fftSize: 0,
    frequencyBinCount: 128,
    connect: vi.fn(),
    disconnect: vi.fn(),
    getByteFrequencyData: vi.fn(),
  }),
  destination: {},
  close: vi.fn().mockResolvedValue(undefined),
  sampleRate: 16000,
};

class MockWorker {
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onerror: ((event: unknown) => void) | null = null;
  postMessage = vi.fn((message: { type?: string }) => {
    if (message.type === 'init') {
      setTimeout(() => {
        this.onmessage?.({ data: { type: 'ready', success: true } });
      }, 0);
    }
  });
  terminate = vi.fn();
  constructor() {
    mockWorkers.push(this);
    setTimeout(() => {
      this.onmessage?.({ data: { type: 'loaded' } });
    }, 0);
  }
}

vi.mock('vue', async (importOriginal) => {
  const actual = await importOriginal<typeof import('vue')>();
  return {
    ...actual,
    onUnmounted: vi.fn(),
  };
});

import {
  attachVoiceAudioSettingsSync,
  clampTtsSpeed,
  clampTtsVolume,
  clampWakeSpeechFloor,
  DEFAULT_TTS_SPEED,
  DEFAULT_TTS_VOLUME,
  DEFAULT_WAKE_SPEECH_FLOOR,
  listAudioInputDevices,
  MAX_TTS_SPEED,
  MAX_TTS_VOLUME,
  MAX_WAKE_SPEECH_FLOOR,
  MIN_TTS_SPEED,
  MIN_TTS_VOLUME,
  MIN_WAKE_SPEECH_FLOOR,
  normalizeInputDeviceId,
  readStoredInputDeviceId,
  readStoredTtsSpeed,
  readStoredTtsVolume,
  readStoredWakeSpeechFloor,
  VOICE_INPUT_DEVICE_STORAGE_KEY,
  VOICE_TTS_SPEED_STORAGE_KEY,
  VOICE_TTS_VOLUME_STORAGE_KEY,
  WAKE_FLOOR_STORAGE_KEY,
  writeStoredInputDeviceId,
  writeStoredTtsSpeed,
  writeStoredTtsVolume,
  writeStoredWakeSpeechFloor,
} from '../../src/composables/useVoiceAudioSettings';
import { useVoicePipeline } from '../../src/composables/useVoicePipeline';

function createMockStream() {
  const track = { stop: vi.fn() };
  return {
    track,
    stream: { getTracks: () => [track] } as unknown as MediaStream,
  };
}

describe('K88 PR 2 — useVoiceAudioSettings & useVoicePipeline runtime', () => {
  const originalMediaDevices = navigator.mediaDevices;

  beforeEach(() => {
    localStorage.clear();
    mockGetUserMedia.mockReset();
    mockEnumerateDevices.mockReset();
    mockWorkers.length = 0;

    Object.defineProperty(navigator, 'mediaDevices', {
      value: {
        getUserMedia: mockGetUserMedia,
        enumerateDevices: mockEnumerateDevices,
      },
      writable: true,
      configurable: true,
    });
    vi.stubGlobal(
      'AudioContext',
      class {
        constructor() {
          return mockAudioContext;
        }
      }
    );
    vi.stubGlobal('AudioWorkletNode', MockAudioWorkletNode);
    vi.stubGlobal('Worker', MockWorker);
  });

  afterEach(() => {
    Object.defineProperty(navigator, 'mediaDevices', {
      value: originalMediaDevices,
      writable: true,
      configurable: true,
    });
    vi.unstubAllGlobals();
  });

  it('K17 guard: useVoiceAudioSettings giữ 0 import @tauri-apps và useGateway', () => {
    const src = readFileSync(
      resolve(__dirname, '../../src/composables/useVoiceAudioSettings.ts'),
      'utf8'
    );
    const codeOnly = src.replace(/\/\*[\s\S]*?\*\//g, '').replace(/\/\/.*$/gm, '');
    expect(codeOnly).not.toMatch(/@tauri-apps/);
    expect(codeOnly).not.toMatch(/useGateway/);
  });

  it('chuẩn hoá & kẹp an toàn các giá trị bẩn trong localStorage', () => {
    expect(normalizeInputDeviceId('default')).toBe('');
    expect(normalizeInputDeviceId('   ')).toBe('');
    expect(normalizeInputDeviceId('usb-mic-1')).toBe('usb-mic-1');
    expect(normalizeInputDeviceId('x'.repeat(400)).length).toBe(256);

    expect(clampWakeSpeechFloor('abc')).toBe(DEFAULT_WAKE_SPEECH_FLOOR);
    expect(clampWakeSpeechFloor(-1)).toBe(MIN_WAKE_SPEECH_FLOOR);
    expect(clampWakeSpeechFloor(99)).toBe(MAX_WAKE_SPEECH_FLOOR);
    expect(clampWakeSpeechFloor('0.030')).toBeCloseTo(0.03, 6);

    expect(clampTtsVolume(Number.NaN)).toBe(DEFAULT_TTS_VOLUME);
    expect(clampTtsVolume(-0.2)).toBe(MIN_TTS_VOLUME);
    expect(clampTtsVolume(2.5)).toBe(MAX_TTS_VOLUME);
    expect(clampTtsVolume('0.45')).toBeCloseTo(0.45, 6);

    expect(clampTtsSpeed('bad')).toBe(DEFAULT_TTS_SPEED);
    expect(clampTtsSpeed(0.1)).toBe(MIN_TTS_SPEED);
    expect(clampTtsSpeed(4.0)).toBe(MAX_TTS_SPEED);
    expect(clampTtsSpeed(1.25)).toBeCloseTo(1.25, 6);

    localStorage.setItem(WAKE_FLOOR_STORAGE_KEY, 'not-a-number');
    expect(readStoredWakeSpeechFloor()).toBe(DEFAULT_WAKE_SPEECH_FLOOR);

    writeStoredInputDeviceId('mic-42');
    writeStoredTtsVolume(0.35);
    writeStoredTtsSpeed(1.2);
    writeStoredWakeSpeechFloor(0.025);
    expect(readStoredInputDeviceId()).toBe('mic-42');
    expect(readStoredTtsVolume()).toBeCloseTo(0.35, 6);
    expect(readStoredTtsSpeed()).toBeCloseTo(1.2, 6);
    expect(readStoredWakeSpeechFloor()).toBeCloseTo(0.025, 6);
  });

  it('listAudioInputDevices lọc đúng audioinput, bỏ audiooutput/videoinput và fallback nhãn rỗng', async () => {
    mockEnumerateDevices.mockResolvedValue([
      { kind: 'audioinput', deviceId: 'default', label: 'Default Mic' },
      { kind: 'audioinput', deviceId: 'usb-mic-1', label: 'HyperX SoloCast' },
      { kind: 'audioinput', deviceId: 'usb-mic-2', label: '' },
      { kind: 'audiooutput', deviceId: 'spk-1', label: 'Speaker' },
      { kind: 'videoinput', deviceId: 'cam-1', label: 'Webcam' },
      { kind: 'audioinput', deviceId: 'usb-mic-1', label: 'Duplicate' },
    ]);

    const devices = await listAudioInputDevices('Mặc định hệ thống', 'Micro');
    expect(devices).toEqual([
      { deviceId: '', label: 'Mặc định hệ thống', isDefault: true },
      { deviceId: 'usb-mic-1', label: 'HyperX SoloCast', isDefault: false },
      { deviceId: 'usb-mic-2', label: 'Micro 2', isDefault: false },
    ]);
  });

  it('attachVoiceAudioSettingsSync đồng bộ Dashboard ↔ Widget qua StorageEvent và tháo sạch khi detach', () => {
    const onInputDeviceChange = vi.fn();
    const onTtsVolumeChange = vi.fn();
    const onTtsSpeedChange = vi.fn();
    const onWakeSpeechFloorChange = vi.fn();

    const detach = attachVoiceAudioSettingsSync({
      onInputDeviceChange,
      onTtsVolumeChange,
      onTtsSpeedChange,
      onWakeSpeechFloorChange,
    });

    window.dispatchEvent(
      new StorageEvent('storage', { key: VOICE_INPUT_DEVICE_STORAGE_KEY, newValue: 'usb-mic-9' })
    );
    window.dispatchEvent(
      new StorageEvent('storage', { key: VOICE_TTS_VOLUME_STORAGE_KEY, newValue: '0.35' })
    );
    window.dispatchEvent(
      new StorageEvent('storage', { key: VOICE_TTS_SPEED_STORAGE_KEY, newValue: '1.25' })
    );
    window.dispatchEvent(
      new StorageEvent('storage', { key: WAKE_FLOOR_STORAGE_KEY, newValue: '0.032' })
    );

    expect(onInputDeviceChange).toHaveBeenCalledWith('usb-mic-9');
    expect(onTtsVolumeChange).toHaveBeenCalledWith(0.35);
    expect(onTtsSpeedChange).toHaveBeenCalledWith(1.25);
    expect(onWakeSpeechFloorChange).toHaveBeenCalledWith(0.032);

    detach();
    window.dispatchEvent(
      new StorageEvent('storage', { key: VOICE_TTS_VOLUME_STORAGE_KEY, newValue: '0.9' })
    );
    expect(onTtsVolumeChange).toHaveBeenCalledTimes(1);
  });

  it('useVoicePipeline truyền deviceId exact khi đã chọn mic và fallback mặc định OS khi rút dây (OverconstrainedError)', async () => {
    const pipeline = useVoicePipeline();
    await pipeline.setInputDevice('usb-mic-1');

    const okStream = createMockStream();
    mockGetUserMedia.mockResolvedValueOnce(okStream.stream);

    await pipeline.startPipeline();
    expect(pipeline.state.value).toBe('PASSIVE');
    expect(mockGetUserMedia).toHaveBeenCalledWith({
      audio: expect.objectContaining({
        deviceId: { exact: 'usb-mic-1' },
      }),
    });
    await pipeline.stopPipeline();

    // Kịch bản rút dây mic: lần 1 ném OverconstrainedError -> tự rơi về mặc định OS (không deviceId)
    mockGetUserMedia.mockReset();
    const fallbackStream = createMockStream();
    mockGetUserMedia
      .mockRejectedValueOnce(Object.assign(new Error('device gone'), { name: 'OverconstrainedError' }))
      .mockResolvedValueOnce(fallbackStream.stream);
    mockEnumerateDevices.mockResolvedValueOnce([
      { kind: 'audioinput', deviceId: 'builtin-mic', label: 'Built-in' },
    ]);

    await pipeline.setInputDevice('usb-mic-unplugged');
    await pipeline.startPipeline();

    expect(mockGetUserMedia).toHaveBeenCalledTimes(2);
    expect((mockGetUserMedia.mock.calls[0][0] as { audio: MediaTrackConstraints }).audio.deviceId).toEqual({
      exact: 'usb-mic-unplugged',
    });
    expect(
      (mockGetUserMedia.mock.calls[1][0] as { audio: MediaTrackConstraints }).audio.deviceId
    ).toBeUndefined();
    expect(pipeline.state.value).toBe('PASSIVE');
    expect(pipeline.inputDeviceFallbackNotice.value).not.toBe('');
    expect(pipeline.selectedInputDeviceId.value).toBe('');

    await pipeline.stopPipeline();
  });

  it('bất biến D22: khi voiceRoute === cup, đổi micro tuyệt đối KHÔNG mở getUserMedia trên desktop', async () => {
    const pipeline = useVoicePipeline();
    await pipeline.setVoiceRoute('cup', 'cup-1');
    mockGetUserMedia.mockReset();

    await pipeline.setInputDevice('usb-mic-desk');
    expect(pipeline.selectedInputDeviceId.value).toBe('usb-mic-desk');
    expect(mockGetUserMedia).not.toHaveBeenCalled();

    // Khi tuyến quay lại desktop và đang chạy, đổi mic sẽ khởi động lại stream sang mic mới.
    await pipeline.setVoiceRoute('desktop');
    const s1 = createMockStream();
    const s2 = createMockStream();
    mockGetUserMedia.mockResolvedValueOnce(s1.stream).mockResolvedValueOnce(s2.stream);

    await pipeline.startPipeline();
    expect(pipeline.state.value).toBe('PASSIVE');

    await pipeline.setInputDevice('usb-mic-new');
    expect(s1.track.stop).toHaveBeenCalled();
    expect(mockGetUserMedia).toHaveBeenCalledTimes(2);
    expect((mockGetUserMedia.mock.calls[1][0] as { audio: MediaTrackConstraints }).audio.deviceId).toEqual({
      exact: 'usb-mic-new',
    });

    await pipeline.stopPipeline();
  });

  it('setWakeWordThreshold kẹp giá trị [0.004, 0.08], lưu localStorage và gửi setThreshold cho worker', async () => {
    const pipeline = useVoicePipeline();
    const s = createMockStream();
    mockGetUserMedia.mockResolvedValueOnce(s.stream);
    await pipeline.startPipeline();

    const worker = mockWorkers[mockWorkers.length - 1];
    worker.postMessage.mockClear();

    pipeline.setWakeWordThreshold(0.99);
    expect(pipeline.wakeWordThreshold.value).toBe(MAX_WAKE_SPEECH_FLOOR);
    expect(localStorage.getItem(WAKE_FLOOR_STORAGE_KEY)).toBe(String(MAX_WAKE_SPEECH_FLOOR));
    expect(worker.postMessage).toHaveBeenCalledWith(
      {
        type: 'setThreshold',
        data: { threshold: MAX_WAKE_SPEECH_FLOOR },
      },
      []
    );

    pipeline.setWakeWordThreshold(0.0001);
    expect(pipeline.wakeWordThreshold.value).toBe(MIN_WAKE_SPEECH_FLOOR);
    expect(worker.postMessage).toHaveBeenCalledWith(
      {
        type: 'setThreshold',
        data: { threshold: MIN_WAKE_SPEECH_FLOOR },
      },
      []
    );

    await pipeline.stopPipeline();
  });
});
