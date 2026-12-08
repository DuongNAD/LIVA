/**
 * k88VoiceSettingsUi.test.ts — Kiểm thử K88 PR 3 (Dashboard VoiceManagementView.vue)
 * ====================================================================================
 * Phủ đủ tiêu chí K70 §1.5, §2.5, §3.5, §4.5, §6:
 * 1. Hiển thị đủ 4 mục cài đặt thoại (Micro + devicechange, Độ nhạy Wake 2 tầng trung thực,
 *    Tốc độ TTS 0.75x-1.50x, Âm lượng TTS 0-100%) song ngữ vi-VN / en-US.
 * 2. Chọn micro lưu localStorage, gọi voice:set_settings({ inputDeviceId }) và áp vào luồng
 *    thu mẫu nhân bản giọng (startRecording) kèm fallback khi OverconstrainedError.
 * 3. Tầng 2 classifier ONNX hiển thị trung thực: disabled + giải thích khi wakeUsesModel=false;
 *    bật và gọi voice:set_settings({ wakeModelThreshold }) khi wakeUsesModel=true; khoá khi envLocked.
 * 4. Đổi tốc độ & âm lượng lưu bền qua voice:set_settings + localStorage, nút Nghe thử gửi
 *    voice:tts_speak kèm { text, flush: true, speed, volume }.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushPromises, mount } from '@vue/test-utils';
import { ref } from 'vue';

const userProfileRef = ref({ name: 'Tester', language: 'vi-VN' });
const voiceAudioSettingsRef = ref<Record<string, unknown> | null>(null);
const mockSendMsg = vi.fn();
const mockSendMsgAsync = vi.fn();

vi.mock('../../src/composables/useGateway', () => ({
  useGateway: () => ({
    init: vi.fn(),
    isConnected: ref(true),
    configData: ref({ voice: { provider: 'hybrid', language: 'vi-VN', sampleRate: 16000 } }),
    voiceStatus: ref({}),
    voiceProfiles: ref([]),
    vieneuVoices: ref([]),
    vieneuCurrent: ref<string | null>(null),
    vieneuEnabled: ref(false),
    vieneuNotice: ref(''),
    voiceAudioSettings: voiceAudioSettingsRef,
    userProfile: userProfileRef,
    sendMsg: mockSendMsg,
    sendMsgAsync: mockSendMsgAsync,
  }),
}));

vi.mock('../../src/components/dashboard/voice/useVieneuClone', () => ({
  useVieneuClone: () => ({
    voices: ref([]),
    current: ref<string | null>(null),
    enabled: ref(false),
    cloneModels: ref({ ready: true, core_ready: true, denoiser_ready: true, missing: [] }),
    hasLoadedList: ref(true),
    loadingList: ref(false),
    enrolling: ref(false),
    deletingName: ref<string | null>(null),
    switching: ref(false),
    error: ref<string | null>(null),
    notice: ref<string | null>(null),
    lastEnrolledVoice: ref(null),
    refreshVoices: vi.fn().mockResolvedValue(undefined),
    selectVoice: vi.fn().mockResolvedValue(undefined),
    setEnabled: vi.fn().mockResolvedValue(undefined),
    previewVoice: vi.fn().mockResolvedValue(undefined),
    enrollCustomVoice: vi.fn().mockResolvedValue(null),
    deleteCustomVoice: vi.fn().mockResolvedValue(false),
  }),
}));

import VoiceManagementView from '../../src/components/dashboard/VoiceManagementView.vue';
import {
  VOICE_INPUT_DEVICE_STORAGE_KEY,
  VOICE_TTS_SPEED_STORAGE_KEY,
  VOICE_TTS_VOLUME_STORAGE_KEY,
  WAKE_FLOOR_STORAGE_KEY,
} from '../../src/composables/useVoiceAudioSettings';

describe('K88 PR 3 — VoiceManagementView Audio Devices & Speech Settings', () => {
  const originalMediaDevices = navigator.mediaDevices;
  const mockEnumerateDevices = vi.fn();
  const mockGetUserMedia = vi.fn();
  const deviceChangeListeners = new Set<EventListener>();

  beforeEach(() => {
    localStorage.clear();
    userProfileRef.value = { name: 'Tester', language: 'vi-VN' };
    voiceAudioSettingsRef.value = null;
    mockSendMsg.mockReset();
    mockSendMsgAsync.mockReset();
    mockEnumerateDevices.mockReset();
    mockGetUserMedia.mockReset();
    deviceChangeListeners.clear();

    mockEnumerateDevices.mockResolvedValue([
      { kind: 'audioinput', deviceId: 'default', label: 'Default' },
      { kind: 'audioinput', deviceId: 'mic-usb-1', label: 'Blue Yeti USB' },
      { kind: 'audioinput', deviceId: 'mic-headset', label: 'AirPods Mic' },
      { kind: 'audiooutput', deviceId: 'spk-1', label: 'Speaker' },
    ]);

    const persisted = {
      speechRate: 1.0,
      volume: 1.0,
      inputDeviceId: '',
      wakeSpeechFloor: 0.015,
      wakeModelThreshold: 0.58,
      wakeMode: 'asr_prefix',
      wakeUsesModel: false,
      envLocked: { speechRate: false, volume: false, wakeModelThreshold: false },
      speechRateBackends: ['piper', 'kokoro', 'vieneu'],
    };

    mockSendMsgAsync.mockImplementation(async (cmd: string, payload?: Record<string, unknown>) => {
      if (cmd === 'voice:get_settings') {
        return { ...persisted };
      }
      if (cmd === 'voice:set_settings') {
        if (typeof payload?.speechRate === 'number') persisted.speechRate = payload.speechRate;
        if (typeof payload?.volume === 'number') persisted.volume = payload.volume;
        if (typeof payload?.inputDeviceId === 'string') persisted.inputDeviceId = payload.inputDeviceId;
        if (typeof payload?.wakeSpeechFloor === 'number') persisted.wakeSpeechFloor = payload.wakeSpeechFloor;
        if (typeof payload?.wakeModelThreshold === 'number') {
          persisted.wakeModelThreshold = payload.wakeModelThreshold;
        }
        return { success: true, ...persisted };
      }
      return { ok: true };
    });

    Object.defineProperty(navigator, 'mediaDevices', {
      value: {
        enumerateDevices: mockEnumerateDevices,
        getUserMedia: mockGetUserMedia,
        addEventListener: vi.fn((ev: string, fn: EventListener) => {
          if (ev === 'devicechange') deviceChangeListeners.add(fn);
        }),
        removeEventListener: vi.fn((ev: string, fn: EventListener) => {
          if (ev === 'devicechange') deviceChangeListeners.delete(fn);
        }),
      },
      writable: true,
      configurable: true,
    });
  });

  afterEach(() => {
    Object.defineProperty(navigator, 'mediaDevices', {
      value: originalMediaDevices,
      writable: true,
      configurable: true,
    });
    vi.unstubAllGlobals();
  });

  it('nạp danh sách micro, phản hồi devicechange, lưu lựa chọn và gỡ listener khi unmount', async () => {
    const wrapper = mount(VoiceManagementView);
    await flushPromises();

    const select = wrapper.get('[data-testid="mic-device-select"]');
    const options = select.findAll('option').map((o) => ({
      value: (o.element as HTMLOptionElement).value,
      label: o.text(),
    }));
    expect(options).toEqual([
      { value: '', label: 'Mặc định hệ thống' },
      { value: 'mic-usb-1', label: 'Blue Yeti USB' },
      { value: 'mic-headset', label: 'AirPods Mic' },
    ]);

    await select.setValue('mic-usb-1');
    await flushPromises();

    expect(localStorage.getItem(VOICE_INPUT_DEVICE_STORAGE_KEY)).toBe('mic-usb-1');
    expect(mockSendMsgAsync).toHaveBeenCalledWith('voice:set_settings', {
      inputDeviceId: 'mic-usb-1',
    });

    // Giả lập cắm thêm mic mới -> sự kiện devicechange tự làm mới danh sách
    mockEnumerateDevices.mockResolvedValueOnce([
      { kind: 'audioinput', deviceId: 'mic-usb-1', label: 'Blue Yeti USB' },
      { kind: 'audioinput', deviceId: 'mic-new', label: 'Rode NT-USB' },
    ]);
    for (const fn of deviceChangeListeners) {
      fn(new Event('devicechange'));
    }
    await flushPromises();
    expect(wrapper.get('[data-testid="mic-device-select"]').text()).toContain('Rode NT-USB');

    wrapper.unmount();
    expect(deviceChangeListeners.size).toBe(0);
  });

  it('hiển thị trung thực 2 tầng độ nhạy wake: vô hiệu hoá classifier khi wakeUsesModel=false và cho chỉnh khi wakeUsesModel=true', async () => {
    const wrapper = mount(VoiceManagementView);
    await flushPromises();

    // Tầng 1: preset Chống ồn (0.030) lưu localStorage & gọi voice:set_settings
    await wrapper.get('[data-testid="wake-preset-noisy"]').trigger('click');
    await flushPromises();
    expect(localStorage.getItem(WAKE_FLOOR_STORAGE_KEY)).toBe('0.03');
    expect(mockSendMsgAsync).toHaveBeenCalledWith('voice:set_settings', {
      wakeSpeechFloor: 0.03,
    });

    // Tầng 2: wakeUsesModel=false -> slider disabled + hiện giải thích trung thực
    const modelSlider = wrapper.get('[data-testid="wake-model-slider"]');
    expect((modelSlider.element as HTMLInputElement).disabled).toBe(true);
    expect(wrapper.find('[data-testid="wake-model-inactive-note"]').exists()).toBe(true);
    wrapper.unmount();

    // Khi lõi bật chế độ hybrid (wakeUsesModel=true) -> slider mở và gửi ngưỡng mới
    mockSendMsgAsync.mockImplementation(async (cmd: string, payload?: Record<string, unknown>) => ({
      speechRate: 1.0,
      volume: 1.0,
      inputDeviceId: '',
      wakeSpeechFloor: 0.015,
      wakeModelThreshold: payload?.wakeModelThreshold ?? 0.62,
      wakeMode: 'hybrid',
      wakeUsesModel: true,
      envLocked: { speechRate: false, volume: false, wakeModelThreshold: false },
      speechRateBackends: ['piper', 'kokoro', 'vieneu'],
    }));

    const w2 = mount(VoiceManagementView);
    await flushPromises();
    const s2 = w2.get('[data-testid="wake-model-slider"]');
    expect((s2.element as HTMLInputElement).disabled).toBe(false);
    expect(w2.find('[data-testid="wake-model-inactive-note"]').exists()).toBe(false);

    await s2.setValue('0.72');
    await flushPromises();
    expect(mockSendMsgAsync).toHaveBeenCalledWith('voice:set_settings', {
      wakeModelThreshold: 0.72,
    });
    w2.unmount();
  });

  it('đổi tốc độ & âm lượng TTS lưu bền, đồng bộ localStorage và nút Nghe thử gửi đúng { speed, volume }', async () => {
    const wrapper = mount(VoiceManagementView);
    await flushPromises();

    await wrapper.get('[data-testid="tts-speed-fast"]').trigger('click');
    await flushPromises();
    expect(localStorage.getItem(VOICE_TTS_SPEED_STORAGE_KEY)).toBe('1.2');
    expect(mockSendMsgAsync).toHaveBeenCalledWith('voice:set_settings', { speechRate: 1.2 });
    expect(wrapper.get('[data-testid="tts-speed-value"]').text()).toBe('1.20×');

    const volSlider = wrapper.get('[data-testid="tts-volume-slider"]');
    await volSlider.setValue('45');
    await flushPromises();
    expect(localStorage.getItem(VOICE_TTS_VOLUME_STORAGE_KEY)).toBe('0.45');
    expect(mockSendMsgAsync).toHaveBeenCalledWith('voice:set_settings', { volume: 0.45 });
    expect(wrapper.get('[data-testid="tts-volume-value"]').text()).toBe('45%');

    // Nút Nghe thử phải gửi đúng tốc độ 1.2 và âm lượng 0.45 hiện đang chọn
    await wrapper.get('[data-testid="voice-settings-preview-btn"]').trigger('click');
    expect(mockSendMsg).toHaveBeenCalledWith(
      'voice:tts_speak',
      expect.objectContaining({
        flush: true,
        speed: 1.2,
        volume: 0.45,
      })
    );
    wrapper.unmount();
  });

  it('khoá điều khiển trung thực khi envLocked=true và hiển thị song ngữ en-US', async () => {
    userProfileRef.value = { name: 'Tester', language: 'en-US' };
    mockSendMsgAsync.mockResolvedValue({
      speechRate: 1.3,
      volume: 0.5,
      inputDeviceId: '',
      wakeSpeechFloor: 0.015,
      wakeModelThreshold: 0.7,
      wakeMode: 'trained_model',
      wakeUsesModel: true,
      envLocked: { speechRate: true, volume: true, wakeModelThreshold: true },
      speechRateBackends: ['piper', 'kokoro', 'vieneu'],
    });

    const wrapper = mount(VoiceManagementView);
    await flushPromises();

    expect((wrapper.get('[data-testid="tts-speed-slider"]').element as HTMLInputElement).disabled).toBe(true);
    expect((wrapper.get('[data-testid="tts-volume-slider"]').element as HTMLInputElement).disabled).toBe(true);
    expect((wrapper.get('[data-testid="wake-model-slider"]').element as HTMLInputElement).disabled).toBe(true);
    expect(wrapper.get('[data-testid="tts-speed-env-locked"]').text()).toContain('LIVA_TTS_SPEED');
    expect(wrapper.get('[data-testid="tts-volume-env-locked"]').text()).toContain('LIVA_TTS_VOLUME');
    expect(wrapper.get('[data-testid="wake-model-env-locked"]').text()).toContain('LIVA_WAKE_THRESHOLD');
    expect(wrapper.get('[data-testid="voice-audio-settings-card"]').text()).toContain(
      'Audio Devices & Speech Settings'
    );
    wrapper.unmount();
  });

  it('luồng thu mẫu nhân bản giọng dùng micro đã chọn và tự fallback về mặc định khi OverconstrainedError', async () => {
    const track = { stop: vi.fn() };
    const fakeStream = { getTracks: () => [track] } as unknown as MediaStream;
    const fakeAudioCtx = {
      sampleRate: 16000,
      destination: {},
      createMediaStreamSource: vi.fn().mockReturnValue({ connect: vi.fn(), disconnect: vi.fn() }),
      createScriptProcessor: vi.fn().mockReturnValue({
        onaudioprocess: null,
        connect: vi.fn(),
        disconnect: vi.fn(),
      }),
      close: vi.fn().mockResolvedValue(undefined),
    };
    vi.stubGlobal(
      'AudioContext',
      class {
        constructor() {
          return fakeAudioCtx;
        }
      }
    );

    mockGetUserMedia
      .mockRejectedValueOnce(Object.assign(new Error('unplugged'), { name: 'OverconstrainedError' }))
      .mockResolvedValueOnce(fakeStream);

    const wrapper = mount(VoiceManagementView);
    await flushPromises();

    await wrapper.get('[data-testid="mic-device-select"]').setValue('mic-usb-1');
    await flushPromises();

    await wrapper.get('[data-testid="clone-record-btn"]').trigger('click');
    await flushPromises();

    expect(mockGetUserMedia).toHaveBeenCalledTimes(2);
    expect(mockGetUserMedia.mock.calls[0][0]).toEqual({
      audio: { deviceId: { exact: 'mic-usb-1' } },
    });
    expect(mockGetUserMedia.mock.calls[1][0]).toEqual({ audio: true });
    wrapper.unmount();
  });
});
