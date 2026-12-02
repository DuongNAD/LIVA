import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushPromises, mount } from '@vue/test-utils';
import { ref } from 'vue';
import { encodePcm16MonoWav, MAX_CLONE_WAV_BYTES } from '../../../../utils/wavEncode';

const invokeBackendMock = vi.fn();

vi.mock('../../../../platform', () => ({
  detectPlatform: () => ({
    platformName: 'tauri',
    invokeBackend: invokeBackendMock,
  }),
}));

const gatewayMock = {
  isConnected: ref(true),
  configData: ref({ voice: {} }),
  voiceProfiles: ref([]),
  voiceStatus: ref({}),
  vieneuVoices: ref([]),
  vieneuCurrent: ref<string | null>(null),
  vieneuEnabled: ref(false),
  vieneuNotice: ref(''),
  init: vi.fn(),
  sendMsg: vi.fn(),
};

vi.mock('../../../../composables/useGateway', () => ({
  useGateway: () => gatewayMock,
}));

import VoiceManagementView from '../../VoiceManagementView.vue';
import { useVieneuClone } from '../useVieneuClone';

function makeValidWavFile(name = 'sample.wav', sampleCount = 1600): File {
  const samples = new Float32Array(sampleCount);
  for (let i = 0; i < sampleCount; i++) {
    samples[i] = Math.sin((2 * Math.PI * 220 * i) / 16000) * 0.25;
  }
  const bytes = encodePcm16MonoWav(samples, 16000);
  const copy = new Uint8Array(bytes.byteLength);
  copy.set(bytes);
  return new File([copy], name, { type: 'audio/wav' });
}

function attachFileToInput(inputEl: HTMLInputElement, file: File) {
  Object.defineProperty(inputEl, 'files', {
    value: [file],
    configurable: true,
  });
}

const BASE_VOICES = [
  {
    name: 'Trúc Ly',
    description: 'Giọng nữ miền Nam tự nhiên',
    gender: 'female',
    region: 'south',
    style: 'neutral',
    is_default: true,
    source: 'preset' as const,
  },
  {
    name: 'GiongCu',
    description: 'Giọng cũ tự tạo',
    gender: '',
    region: '',
    style: 'tu_nhien',
    is_default: false,
    source: 'custom' as const,
  },
];

const READY_MODELS = {
  ready: true,
  core_ready: true,
  denoiser_ready: true,
  missing: [] as string[],
};

describe('D25 U17B-CLONE-UI (VoiceManagementView + useVieneuClone)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    invokeBackendMock.mockImplementation(async (cmd: string, args?: { command?: string; payload?: Record<string, unknown> }) => {
      if (cmd !== 'native_ipc_call') return null;
      if (args?.command === 'voice:list_vieneu_voices') {
        return {
          enabled: true,
          current: 'Trúc Ly',
          voices: BASE_VOICES,
          clone_models: READY_MODELS,
        };
      }
      return { success: true };
    });
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('khoá nút clone và tuyệt đối không gửi IPC voice:enroll_vieneu_voice khi chưa tích đồng ý (QD-U17B)', async () => {
    const wrapper = mount(VoiceManagementView);
    await flushPromises();

    // Chọn tệp WAV hợp lệ và nhập tên, nhưng CHƯA tích ô đồng ý
    const fileInput = wrapper.get('[data-testid="clone-file-input"]');
    attachFileToInput(fileInput.element as HTMLInputElement, makeValidWavFile());
    await fileInput.trigger('change');
    await flushPromises();

    await wrapper.get('[data-testid="clone-name-input"]').setValue('GiongCuaToi');

    const submitBtn = wrapper.get('[data-testid="clone-submit-btn"]');
    expect((submitBtn.element as HTMLButtonElement).disabled).toBe(true);
    await submitBtn.trigger('click');
    await flushPromises();

    const enrollCalls = invokeBackendMock.mock.calls.filter(
      (c) => c[0] === 'native_ipc_call' && c[1]?.command === 'voice:enroll_vieneu_voice',
    );
    expect(enrollCalls).toHaveLength(0);

    // Chặn kép ngay cả khi gọi thẳng composable với consentConfirmed: false
    const composable = useVieneuClone();
    const validBytes = encodePcm16MonoWav(new Float32Array(256), 16000);
    const res = await composable.enrollVoice({
      name: 'GiongCuaToi',
      wavBytes: validBytes,
      consentConfirmed: false,
      denoise: true,
    });
    expect(res).toBeNull();
    expect(composable.error.value).toContain('đồng ý');
    const enrollCallsAfter = invokeBackendMock.mock.calls.filter(
      (c) => c[0] === 'native_ipc_call' && c[1]?.command === 'voice:enroll_vieneu_voice',
    );
    expect(enrollCallsAfter).toHaveLength(0);
  });

  it('gửi đúng payload voice:enroll_vieneu_voice (denoise mặc định bật, cho phép tắt) và hiện nút nghe thử sau khi lưu', async () => {
    const newVoice = {
      name: 'GiongCuaToi',
      description: 'Thu phòng kín',
      gender: '',
      region: '',
      style: 'tu_nhien',
      is_default: false,
      source: 'custom' as const,
    };

    invokeBackendMock.mockImplementation(async (_cmd: string, args?: { command?: string; payload?: Record<string, unknown> }) => {
      switch (args?.command) {
        case 'voice:list_vieneu_voices':
          return {
            enabled: true,
            current: 'Trúc Ly',
            voices: BASE_VOICES,
            clone_models: READY_MODELS,
          };
        case 'voice:enroll_vieneu_voice':
          return {
            success: true,
            voice: newVoice,
            voices: [...BASE_VOICES, newVoice],
            enabled: true,
            current: 'Trúc Ly',
            clone_models: READY_MODELS,
          };
        case 'voice:set_vieneu_voice':
          return {
            enabled: true,
            current: String(args.payload?.voice ?? 'GiongCuaToi'),
            voices: [...BASE_VOICES, newVoice],
            clone_models: READY_MODELS,
          };
        case 'voice:tts_speak':
          return { success: true };
        default:
          return { success: true };
      }
    });

    const wrapper = mount(VoiceManagementView);
    await flushPromises();

    // Kiểm tra denoiser.onnx bật mặc định (QD-U17B)
    const denoiseBox = wrapper.get('[data-testid="clone-denoise-checkbox"]');
    expect((denoiseBox.element as HTMLInputElement).checked).toBe(true);
    expect(wrapper.find('[data-testid="clone-models-ready"]').exists()).toBe(true);

    // Không có bất kỳ nút xuất giọng/embedding nào
    expect(wrapper.text()).not.toContain('Xuất giọng');
    expect(wrapper.text()).not.toContain('Export voice');

    // Bước 1: chọn tệp WAV
    const fileInput = wrapper.get('[data-testid="clone-file-input"]');
    attachFileToInput(fileInput.element as HTMLInputElement, makeValidWavFile('toi.wav'));
    await fileInput.trigger('change');
    await flushPromises();
    expect(wrapper.get('[data-testid="clone-sample-info"]').text()).toContain('toi.wav');

    // Bước 2: đặt tên & ghi chú
    await wrapper.get('[data-testid="clone-name-input"]').setValue('GiongCuaToi');
    await wrapper.get('[data-testid="clone-desc-input"]').setValue('Thu phòng kín');

    // Bước 3: tích xác nhận đồng ý
    await wrapper.get('[data-testid="clone-consent-checkbox"]').setValue(true);
    const submitBtn = wrapper.get('[data-testid="clone-submit-btn"]');
    expect((submitBtn.element as HTMLButtonElement).disabled).toBe(false);

    await submitBtn.trigger('click');
    await flushPromises();

    const enrollCall = invokeBackendMock.mock.calls.find(
      (c) => c[0] === 'native_ipc_call' && c[1]?.command === 'voice:enroll_vieneu_voice',
    );
    expect(enrollCall).toBeDefined();
    expect(enrollCall![1].payload).toMatchObject({
      name: 'GiongCuaToi',
      description: 'Thu phòng kín',
      consent_confirmed: true,
      denoise: true,
    });
    expect(typeof enrollCall![1].payload.wav_base64).toBe('string');
    expect((enrollCall![1].payload.wav_base64 as string).length).toBeGreaterThan(40);

    // Hiện thông báo thành công & thẻ giọng mới có badge Tuỳ chỉnh
    expect(wrapper.get('[data-testid="clone-success"]').text()).toContain('GiongCuaToi');
    expect(wrapper.get('[data-testid="vieneu-voice-GiongCuaToi"]').text()).toContain('Tuỳ chỉnh');

    // Bấm "Nghe thử ngay" -> chọn giọng + gọi voice:tts_speak
    await wrapper.get('[data-testid="clone-preview-new-btn"]').trigger('click');
    await flushPromises();
    expect(
      invokeBackendMock.mock.calls.some(
        (c) => c[1]?.command === 'voice:set_vieneu_voice' && c[1]?.payload?.voice === 'GiongCuaToi',
      ),
    ).toBe(true);
    expect(
      invokeBackendMock.mock.calls.some((c) => c[1]?.command === 'voice:tts_speak'),
    ).toBe(true);

    // Kiểm tra tắt denoiser.onnx -> gửi denoise: false
    await denoiseBox.setValue(false);
    attachFileToInput(fileInput.element as HTMLInputElement, makeValidWavFile('toi2.wav'));
    await fileInput.trigger('change');
    await flushPromises();
    await wrapper.get('[data-testid="clone-name-input"]').setValue('GiongKhongLoc');
    await wrapper.get('[data-testid="clone-submit-btn"]').trigger('click');
    await flushPromises();

    const enrollCalls = invokeBackendMock.mock.calls.filter(
      (c) => c[1]?.command === 'voice:enroll_vieneu_voice',
    );
    expect(enrollCalls).toHaveLength(2);
    expect(enrollCalls[1][1].payload).toMatchObject({
      name: 'GiongKhongLoc',
      consent_confirmed: true,
      denoise: false,
    });
  });

  it('hiện rõ lỗi từ lõi khi voice:enroll_vieneu_voice bị từ chối hoặc thất bại', async () => {
    invokeBackendMock.mockImplementation(async (_cmd: string, args?: { command?: string }) => {
      if (args?.command === 'voice:list_vieneu_voices') {
        return { enabled: true, current: 'Trúc Ly', voices: BASE_VOICES, clone_models: READY_MODELS };
      }
      if (args?.command === 'voice:enroll_vieneu_voice') {
        throw new Error('Mẫu giọng quá ngắn (0.8s < tối thiểu 1.5s)');
      }
      return { success: true };
    });

    const wrapper = mount(VoiceManagementView);
    await flushPromises();

    const fileInput = wrapper.get('[data-testid="clone-file-input"]');
    attachFileToInput(fileInput.element as HTMLInputElement, makeValidWavFile());
    await fileInput.trigger('change');
    await flushPromises();

    await wrapper.get('[data-testid="clone-name-input"]').setValue('GiongNgan');
    await wrapper.get('[data-testid="clone-consent-checkbox"]').setValue(true);
    await wrapper.get('[data-testid="clone-submit-btn"]').trigger('click');
    await flushPromises();

    const errBanner = wrapper.get('[data-testid="clone-error"]');
    expect(errBanner.text()).toContain('Mẫu giọng quá ngắn (0.8s < tối thiểu 1.5s)');
  });

  it('chặn tệp không phải WAV hoặc vượt quá 10 MB ngay ở UI và không gọi IPC', async () => {
    const wrapper = mount(VoiceManagementView);
    await flushPromises();

    // 1. Tệp sai định dạng (không có RIFF/WAVE)
    const fileInput = wrapper.get('[data-testid="clone-file-input"]');
    const badFile = new File([new Uint8Array(128)], 'not-a-wav.wav', { type: 'audio/wav' });
    attachFileToInput(fileInput.element as HTMLInputElement, badFile);
    await fileInput.trigger('change');
    await flushPromises();
    expect(wrapper.get('[data-testid="clone-error"]').text()).toContain('RIFF/WAVE');

    // 2. Tệp vượt 10 MB
    const oversized = new Uint8Array(MAX_CLONE_WAV_BYTES + 16);
    oversized.set(encodePcm16MonoWav(new Float32Array(8), 16000).subarray(0, 44), 0);
    const bigFile = new File([oversized], 'huge.wav', { type: 'audio/wav' });
    attachFileToInput(fileInput.element as HTMLInputElement, bigFile);
    await fileInput.trigger('change');
    await flushPromises();
    expect(wrapper.get('[data-testid="clone-error"]').text()).toContain('10 MB');

    expect(
      invokeBackendMock.mock.calls.some((c) => c[1]?.command === 'voice:enroll_vieneu_voice'),
    ).toBe(false);
  });

  it('chỉ cho xoá giọng custom qua xác nhận 2 bước, không hiện nút xoá ở giọng preset', async () => {
    invokeBackendMock.mockImplementation(async (_cmd: string, args?: { command?: string }) => {
      if (args?.command === 'voice:list_vieneu_voices') {
        return { enabled: true, current: 'GiongCu', voices: BASE_VOICES, clone_models: READY_MODELS };
      }
      if (args?.command === 'voice:delete_vieneu_voice') {
        return {
          success: true,
          deleted: 'GiongCu',
          voices: [BASE_VOICES[0]],
          enabled: true,
          current: 'Trúc Ly',
          clone_models: READY_MODELS,
        };
      }
      return { success: true };
    });

    const wrapper = mount(VoiceManagementView);
    await flushPromises();

    // Preset không bao giờ có nút xoá
    expect(wrapper.find('[data-testid="delete-voice-Trúc Ly"]').exists()).toBe(false);
    // Custom có nút xoá (và không dùng class .btn-danger của legacy N9 test)
    const delBtn = wrapper.get('[data-testid="delete-voice-GiongCu"]');
    expect(delBtn.classes()).not.toContain('btn-danger');

    // Bước 1: mở xác nhận
    await delBtn.trigger('click');
    const confirmBtn = wrapper.get('[data-testid="confirm-delete-voice-GiongCu"]');
    await confirmBtn.trigger('click');
    await flushPromises();

    expect(
      invokeBackendMock.mock.calls.some(
        (c) => c[1]?.command === 'voice:delete_vieneu_voice' && c[1]?.payload?.name === 'GiongCu',
      ),
    ).toBe(true);
    expect(wrapper.find('[data-testid="vieneu-voice-GiongCu"]').exists()).toBe(false);
    expect(wrapper.get('[data-testid="vieneu-notice"]').text()).toContain('GiongCu');
  });

  it('hiển thị danh sách tệp thiếu khi chưa tải nhóm tts-voice-clone và khoá nút nhân bản', async () => {
    invokeBackendMock.mockImplementation(async (_cmd: string, args?: { command?: string }) => {
      if (args?.command === 'voice:list_vieneu_voices') {
        return {
          enabled: false,
          current: null,
          voices: [BASE_VOICES[0]],
          clone_models: {
            ready: false,
            core_ready: false,
            denoiser_ready: false,
            missing: ['moss_audio_tokenizer_encode.onnx', 'speaker_encoder.onnx', 'denoiser.onnx'],
          },
        };
      }
      return { success: true };
    });

    const wrapper = mount(VoiceManagementView);
    await flushPromises();

    const missingBanner = wrapper.get('[data-testid="clone-models-missing"]');
    expect(missingBanner.text()).toContain('moss_audio_tokenizer_encode.onnx');
    expect(missingBanner.text()).toContain('tts-voice-clone');

    // Ngay cả khi tích consent + nhập tên + chọn file, nút clone vẫn bị khoá vì thiếu core models
    const fileInput = wrapper.get('[data-testid="clone-file-input"]');
    attachFileToInput(fileInput.element as HTMLInputElement, makeValidWavFile());
    await fileInput.trigger('change');
    await flushPromises();
    await wrapper.get('[data-testid="clone-name-input"]').setValue('TestVoice');
    await wrapper.get('[data-testid="clone-consent-checkbox"]').setValue(true);

    expect((wrapper.get('[data-testid="clone-submit-btn"]').element as HTMLButtonElement).disabled).toBe(
      true,
    );
  });

  it('thu âm trực tiếp từ micro mã hoá ra WAV hợp lệ và nhả sạch MediaStreamTrack khi dừng', async () => {
    const trackStop = vi.fn();
    const ctxClose = vi.fn().mockResolvedValue(undefined);
    const processorDisconnect = vi.fn();
    const sourceDisconnect = vi.fn();
    let capturedHandler: ((ev: AudioProcessingEvent) => void) | null = null;

    const fakeStream = {
      getTracks: () => [{ stop: trackStop }],
    } as unknown as MediaStream;

    Object.defineProperty(navigator, 'mediaDevices', {
      value: { getUserMedia: vi.fn().mockResolvedValue(fakeStream) },
      configurable: true,
    });

    class FakeAudioContext {
      sampleRate = 16000;
      destination = {};
      createMediaStreamSource() {
        return { connect: vi.fn(), disconnect: sourceDisconnect };
      }
      createScriptProcessor() {
        return {
          connect: vi.fn(),
          disconnect: processorDisconnect,
          set onaudioprocess(fn: ((ev: AudioProcessingEvent) => void) | null) {
            capturedHandler = fn;
          },
        };
      }
      close = ctxClose;
    }

    vi.stubGlobal('AudioContext', FakeAudioContext);

    const wrapper = mount(VoiceManagementView);
    await flushPromises();

    await wrapper.get('[data-testid="clone-record-btn"]').trigger('click');
    await flushPromises();
    expect(wrapper.find('[data-testid="clone-stop-record-btn"]').exists()).toBe(true);

    // Đẩy 1 khung PCM 4096 mẫu (0.256s)
    expect(capturedHandler).not.toBeNull();
    capturedHandler!({
      inputBuffer: {
        getChannelData: () => new Float32Array(4096).fill(0.15),
      },
    } as unknown as AudioProcessingEvent);

    await wrapper.get('[data-testid="clone-stop-record-btn"]').trigger('click');
    await flushPromises();

    expect(trackStop).toHaveBeenCalledTimes(1);
    expect(ctxClose).toHaveBeenCalledTimes(1);
    expect(processorDisconnect).toHaveBeenCalledTimes(1);
    expect(sourceDisconnect).toHaveBeenCalledTimes(1);
    expect(wrapper.get('[data-testid="clone-sample-info"]').text()).toContain('Bản thu micro');

    wrapper.unmount();
    vi.unstubAllGlobals();
  });

  it('bao phủ nhánh lỗi của useVieneuClone (từ chối xoá preset, lỗi IPC set/delete/refresh, thiếu denoiser)', async () => {
    invokeBackendMock.mockImplementation(async (_cmd: string, args?: { command?: string }) => {
      switch (args?.command) {
        case 'voice:list_vieneu_voices':
          return {
            enabled: false,
            current: null,
            voices: BASE_VOICES,
            clone_models: {
              ready: false,
              core_ready: true,
              denoiser_ready: false,
              missing: ['denoiser.onnx'],
            },
          };
        case 'voice:set_vieneu_voice':
          return { error: 'Không thể bật VieNeu' };
        case 'voice:delete_vieneu_voice':
          throw 'Lỗi xoá từ lõi';
        case 'voice:tts_speak':
          throw { message: 'Loa đang bận' };
        default:
          return { success: true };
      }
    });

    const wrapper = mount(VoiceManagementView);
    await flushPromises();
    expect(wrapper.find('[data-testid="clone-models-partial"]').exists()).toBe(true);

    const c = useVieneuClone();
    await c.refreshVoices();

    // Không cho xoá giọng preset ở composable (0 lệnh IPC)
    const delPreset = await c.deleteCustomVoice('Trúc Ly');
    expect(delPreset).toBe(false);
    expect(c.error.value).toContain('mặc định');

    // Lỗi trả về { error } khi đổi trạng thái bật/tắt
    expect(await c.setEnabled(true)).toBe(false);
    expect(c.error.value).toBe('Không thể bật VieNeu');

    // Lỗi chuỗi khi xoá custom
    expect(await c.deleteCustomVoice('GiongCu')).toBe(false);
    expect(c.error.value).toBe('Lỗi xoá từ lõi');

    // Lỗi object { message } khi previewVoice
    expect(await c.previewVoice('Thử')).toBe(false);
    expect(c.error.value).toBe('Loa đang bận');

    // Lỗi khi tên giọng hoặc WAV rỗng trong enrollVoice
    expect(
      await c.enrollVoice({ name: '  ', wavBytes: null, consentConfirmed: true, denoise: true }),
    ).toBeNull();
    expect(c.error.value).toContain('trống');

    expect(
      await c.enrollVoice({ name: 'HopLe', wavBytes: null, consentConfirmed: true, denoise: true }),
    ).toBeNull();
    expect(c.error.value).toContain('Chưa có mẫu');

    // Lỗi khi refreshVoices reject không xác định
    invokeBackendMock.mockRejectedValueOnce({});
    expect(await c.refreshVoices()).toBe(false);
    expect(c.error.value).toContain('không xác định');
  });
});
