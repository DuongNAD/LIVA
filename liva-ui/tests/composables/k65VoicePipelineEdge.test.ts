/**
 * k65VoicePipelineEdge.test.ts — K65 TEST-UI-VOICE-PIPELINE-EDGE
 * ==============================================================
 * Kiểm thử nhánh lỗi, điều kiện biên, vòng đời unmount, AudioWorklet,
 * AudioContext interaction guard, Web Speech fallback và hàng đợi Tauri IPC
 * cho `src/composables/useVoicePipeline.ts` mà không sửa mã nguồn.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { defineComponent, h, nextTick } from 'vue';
import { mount } from '@vue/test-utils';

const mockInvoke = vi.fn();

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...args: unknown[]) => mockInvoke(...args),
}));

interface MockTrack {
  stop: ReturnType<typeof vi.fn>;
}

interface MockGainNode {
  gain: { value: number };
  connect: ReturnType<typeof vi.fn>;
  disconnect: ReturnType<typeof vi.fn>;
}

interface MockAudioCtx {
  state: 'running' | 'suspended' | 'closed';
  sampleRate: number;
  destination: Record<string, unknown> | null;
  audioWorklet: {
    addModule: ReturnType<typeof vi.fn>;
  };
  createMediaStreamSource: ReturnType<typeof vi.fn>;
  createAnalyser: ReturnType<typeof vi.fn>;
  createGain?: ReturnType<typeof vi.fn>;
  resume: ReturnType<typeof vi.fn>;
  close: ReturnType<typeof vi.fn>;
}

interface MockWorkletNodeInstance {
  context: unknown;
  name: string;
  options?: AudioWorkletNodeOptions;
  port: {
    onmessage: ((event: MessageEvent<Float32Array>) => void) | null;
  };
  connect: ReturnType<typeof vi.fn>;
  disconnect: ReturnType<typeof vi.fn>;
}

interface MockWorkerInstance {
  url: unknown;
  onmessage: ((event: { data: Record<string, unknown> }) => void) | null;
  onerror: ((error: unknown) => void) | null;
  postMessage: ReturnType<typeof vi.fn>;
  terminate: ReturnType<typeof vi.fn>;
}

interface MockSpeechRecognition {
  lang: string;
  continuous: boolean;
  interimResults: boolean;
  start: ReturnType<typeof vi.fn>;
  stop: ReturnType<typeof vi.fn>;
  onresult: ((event: unknown) => void) | null;
  onerror: ((event: unknown) => void) | null;
  onend: (() => void) | null;
}

const mockGetUserMedia = vi.fn();
const mockWorkers: MockWorkerInstance[] = [];
const mockWorkletNodes: MockWorkletNodeInstance[] = [];
const rafCallbacks: FrameRequestCallback[] = [];
let mockWorkerAutoHandshake = true;
let mockWorkerReadySuccess = true;
let mockWorkerThrowOnConstruct = false;
let mockWorkletOnConstruct: (() => void) | null = null;
let mockGainNode: MockGainNode;
let mockSourceNode: { connect: ReturnType<typeof vi.fn>; disconnect: ReturnType<typeof vi.fn> };
let mockAnalyserNode: {
  fftSize: number;
  frequencyBinCount: number;
  connect: ReturnType<typeof vi.fn>;
  disconnect: ReturnType<typeof vi.fn>;
  getByteFrequencyData: ReturnType<typeof vi.fn>;
};
let mockAudioCtx: MockAudioCtx;

class FakeAudioWorkletNode implements MockWorkletNodeInstance {
  port = {
    onmessage: null as ((event: MessageEvent<Float32Array>) => void) | null,
  };
  connect = vi.fn();
  disconnect = vi.fn();

  constructor(
    public context: unknown,
    public name: string,
    public options?: AudioWorkletNodeOptions
  ) {
    mockWorkletOnConstruct?.();
    mockWorkletNodes.push(this);
  }
}

class FakeWorker implements MockWorkerInstance {
  onmessage: ((event: { data: Record<string, unknown> }) => void) | null = null;
  onerror: ((error: unknown) => void) | null = null;
  terminate = vi.fn();
  postMessage = vi.fn((message: { type?: string }) => {
    if (mockWorkerAutoHandshake && message?.type === 'init') {
      setTimeout(() => {
        this.onmessage?.({ data: { type: 'ready', success: mockWorkerReadySuccess } });
      }, 0);
    }
  });

  constructor(public url: unknown) {
    if (mockWorkerThrowOnConstruct) {
      throw new Error('Worker constructor boom');
    }
    mockWorkers.push(this);
    if (mockWorkerAutoHandshake) {
      setTimeout(() => {
        this.onmessage?.({ data: { type: 'loaded' } });
      }, 0);
    }
  }
}

function createFreshAudioCtx(overrides: Partial<MockAudioCtx> = {}): MockAudioCtx {
  mockGainNode = {
    gain: { value: 1 },
    connect: vi.fn(),
    disconnect: vi.fn(),
  };
  mockSourceNode = {
    connect: vi.fn(),
    disconnect: vi.fn(),
  };
  mockAnalyserNode = {
    fftSize: 0,
    frequencyBinCount: 4,
    connect: vi.fn(),
    disconnect: vi.fn(),
    getByteFrequencyData: vi.fn((buf: Uint8Array) => {
      buf.fill(128);
    }),
  };
  return {
    state: 'running',
    sampleRate: 16000,
    destination: {},
    audioWorklet: {
      addModule: vi.fn().mockResolvedValue(undefined),
    },
    createMediaStreamSource: vi.fn().mockReturnValue(mockSourceNode),
    createAnalyser: vi.fn().mockReturnValue(mockAnalyserNode),
    createGain: vi.fn().mockReturnValue(mockGainNode),
    resume: vi.fn().mockResolvedValue(undefined),
    close: vi.fn().mockResolvedValue(undefined),
    ...overrides,
  };
}

function makeStream(stopFn: ReturnType<typeof vi.fn> = vi.fn()): {
  getTracks: ReturnType<typeof vi.fn>;
  stopFn: ReturnType<typeof vi.fn>;
} {
  const track: MockTrack = { stop: stopFn };
  return {
    getTracks: vi.fn().mockReturnValue([track]),
    stopFn,
  };
}

function installBrowserGlobals() {
  mockAudioCtx = createFreshAudioCtx();

  Object.defineProperty(globalThis, 'navigator', {
    value: {
      mediaDevices: {
        getUserMedia: mockGetUserMedia,
      },
      permissions: undefined,
    },
    writable: true,
    configurable: true,
  });

  const AudioCtxCtor = class {
    constructor() {
      return mockAudioCtx;
    }
  };

  Object.defineProperty(globalThis, 'AudioContext', {
    value: AudioCtxCtor,
    writable: true,
    configurable: true,
  });

  Object.defineProperty(globalThis, 'AudioWorkletNode', {
    value: FakeAudioWorkletNode,
    writable: true,
    configurable: true,
  });

  Object.defineProperty(globalThis, 'Worker', {
    value: FakeWorker,
    writable: true,
    configurable: true,
  });

  Object.defineProperty(globalThis, 'requestAnimationFrame', {
    value: vi.fn((cb: FrameRequestCallback) => {
      rafCallbacks.push(cb);
      return rafCallbacks.length;
    }),
    writable: true,
    configurable: true,
  });

  Object.defineProperty(globalThis, 'cancelAnimationFrame', {
    value: vi.fn(),
    writable: true,
    configurable: true,
  });
}

async function importFreshVoicePipeline() {
  vi.resetModules();
  return import('../../src/composables/useVoicePipeline');
}

describe('K65 — useVoicePipeline edge & error branches', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers();
    mockWorkers.length = 0;
    mockWorkletNodes.length = 0;
    rafCallbacks.length = 0;
    mockWorkerAutoHandshake = true;
    mockWorkerReadySuccess = true;
    mockWorkerThrowOnConstruct = false;
    mockWorkletOnConstruct = null;
    localStorage.clear();
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
    delete (globalThis as unknown as Record<string, unknown>).SpeechRecognition;
    delete (globalThis as unknown as Record<string, unknown>).webkitSpeechRecognition;
    installBrowserGlobals();
  });

  afterEach(() => {
    vi.useRealTimers();
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
    delete (globalThis as unknown as Record<string, unknown>).SpeechRecognition;
    delete (globalThis as unknown as Record<string, unknown>).webkitSpeechRecognition;
  });

  describe('1. Khởi tạo module, localStorage và pre-warm worker', () => {
    it('đọc sàn RMS đã lưu trong localStorage khi nạp module và gửi vào init worker', async () => {
      localStorage.setItem('liva_wake_speech_floor', '0.042');
      const { useVoicePipeline } = await importFreshVoicePipeline();
      const pipeline = useVoicePipeline();

      expect(pipeline.wakeWordThreshold.value).toBeCloseTo(0.042);

      // Cho pre-warm handshake hoàn tất
      await vi.advanceTimersByTimeAsync(10);
      expect(mockWorkers.length).toBe(1);
      expect(mockWorkers[0].postMessage).toHaveBeenCalledWith({
        type: 'init',
        data: {
          config: {
            speechFloor: 0.042,
            onsetFrames: 4,
            hangoverFrames: 16,
            prerollFrames: 16,
          },
        },
      });

      await pipeline.stopPipeline();
    });

    it('bắt lỗi pre-warm khi Worker constructor ném lỗi mà không làm vỡ module', async () => {
      mockWorkerThrowOnConstruct = true;
      const { useVoicePipeline } = await importFreshVoicePipeline();
      const pipeline = useVoicePipeline();
      expect(pipeline.state.value).toBe('OFF');
      expect(mockWorkers).toHaveLength(0);
    });

    it('cảnh báo và bỏ qua candidate từ worker khi chưa có composable nào đăng ký wakeProbeSender', async () => {
      mockWorkerAutoHandshake = false;
      const { useVoicePipeline } = await importFreshVoicePipeline();
      expect(mockWorkers).toHaveLength(1);

      // Phát candidate TRƯỚC khi gọi useVoicePipeline() -> wakeProbeSender === null
      const buf = new Float32Array(64).fill(0.1).buffer;
      mockWorkers[0].onmessage?.({ data: { type: 'candidate', audio: buf } });

      // Kiểm tra các thông điệp phụ của worker: __log (có level hợp lệ & fallback) và thresholdChanged
      mockWorkers[0].onmessage?.({
        data: { type: '__log', level: 'warn', args: ['worker warning'] },
      });
      mockWorkers[0].onmessage?.({
        data: { type: '__log', level: 'invalidLevel', args: ['fallback info'] },
      });
      mockWorkers[0].onmessage?.({
        data: { type: 'thresholdChanged', threshold: 0.075 },
      });
      mockWorkers[0].onmessage?.({
        data: { type: 'thresholdChanged' },
      });

      const pipeline = useVoicePipeline();
      expect(pipeline.wakeWordThreshold.value).toBeCloseTo(0.075);

      await pipeline.stopPipeline();
    });
  });

  describe('2. Phân loại toàn bộ lỗi getUserMedia, quyền mic và thiếu API', () => {
    const errorCases: Array<{
      name: string;
      expectedKind: 'permission' | 'no-device' | 'busy';
    }> = [
      { name: 'PermissionDeniedError', expectedKind: 'permission' },
      { name: 'SecurityError', expectedKind: 'permission' },
      { name: 'NotFoundError', expectedKind: 'no-device' },
      { name: 'DevicesNotFoundError', expectedKind: 'no-device' },
      { name: 'OverconstrainedError', expectedKind: 'no-device' },
      { name: 'ConstraintNotSatisfiedError', expectedKind: 'no-device' },
      { name: 'NotReadableError', expectedKind: 'busy' },
      { name: 'TrackStartError', expectedKind: 'busy' },
      { name: 'AbortError', expectedKind: 'busy' },
    ];

    it.each(errorCases)(
      'phân loại $name -> $expectedKind mà không reject startPipeline',
      async ({ name, expectedKind }) => {
        const { useVoicePipeline } = await importFreshVoicePipeline();
        const pipeline = useVoicePipeline();

        const domErr = new Error('raw browser text');
        domErr.name = name;
        mockGetUserMedia.mockRejectedValueOnce(domErr);

        const p = pipeline.startPipeline();
        await vi.advanceTimersByTimeAsync(10);
        await expect(p).resolves.toBeUndefined();

        expect(pipeline.state.value).toBe('OFF');
        expect(pipeline.isReady.value).toBe(false);
        expect(pipeline.pipelineErrorKind.value).toBe(expectedKind);
        expect(pipeline.pipelineError.value).not.toBe('');
        expect(pipeline.pipelineError.value).not.toContain('raw browser text');

        await pipeline.stopPipeline();
      }
    );

    it('reject và gán kind=failure khi getUserMedia ném giá trị nguyên thuỷ không phải Error', async () => {
      const { useVoicePipeline } = await importFreshVoicePipeline();
      const pipeline = useVoicePipeline();
      mockGetUserMedia.mockRejectedValueOnce('string-mic-fault');

      const p = pipeline.startPipeline();
      const expectReject = expect(p).rejects.toBe('string-mic-fault');
      await vi.advanceTimersByTimeAsync(10);
      await expectReject;

      expect(pipeline.pipelineErrorKind.value).toBe('failure');
      expect(pipeline.pipelineError.value).toBe('string-mic-fault');
      expect(pipeline.state.value).toBe('OFF');
      await pipeline.stopPipeline();
    });

    it('trả về kind=unsupported khi trình duyệt thiếu navigator.mediaDevices.getUserMedia', async () => {
      const { useVoicePipeline } = await importFreshVoicePipeline();
      Object.defineProperty(globalThis, 'navigator', {
        value: {},
        writable: true,
        configurable: true,
      });

      const pipeline = useVoicePipeline();
      await expect(pipeline.startPipeline()).resolves.toBeUndefined();

      expect(pipeline.pipelineErrorKind.value).toBe('unsupported');
      expect(pipeline.pipelineError.value).toContain('getUserMedia');
      expect(pipeline.state.value).toBe('OFF');
      await pipeline.stopPipeline();
    });

    it('vẫn thử getUserMedia nếu navigator.permissions.query ném lỗi, và huỷ sạch nếu stopPipeline lúc đang chờ permissions', async () => {
      const { useVoicePipeline } = await importFreshVoicePipeline();

      // 1. permissions.query throws -> coi như chưa biết, gọi getUserMedia bình thường
      (globalThis.navigator as unknown as { permissions: { query: ReturnType<typeof vi.fn> } }).permissions = {
        query: vi.fn().mockRejectedValueOnce(new Error('Permissions unsupported')),
      };
      const s = makeStream();
      mockGetUserMedia.mockResolvedValueOnce(s);

      const pipeline = useVoicePipeline();
      const p1 = pipeline.startPipeline();
      await vi.advanceTimersByTimeAsync(10);
      await p1;
      expect(pipeline.state.value).toBe('PASSIVE');
      await pipeline.stopPipeline();

      // 2. Race: stopPipeline trong lúc permissions.query đang pending rồi trả 'denied'
      let resolvePerm!: (val: { state: string }) => void;
      (globalThis.navigator as unknown as { permissions: { query: ReturnType<typeof vi.fn> } }).permissions = {
        query: vi.fn().mockImplementationOnce(
          () =>
            new Promise((resolve) => {
              resolvePerm = resolve;
            })
        ),
      };
      const p2 = pipeline.startPipeline();
      await pipeline.stopPipeline();
      resolvePerm({ state: 'denied' });
      await p2;

      // Không được ghi đè pipelineErrorKind thành 'permission' sau khi đã stop
      expect(pipeline.pipelineErrorKind.value).toBe('none');
      expect(pipeline.state.value).toBe('OFF');
    });
  });

  describe('3. Lỗi ONNX worker, AudioWorklet, huỷ giữa chừng và AudioContext guard', () => {
    it('xử lý worker trả ready:false và worker.onerror (terminate + failure state)', async () => {
      mockWorkerAutoHandshake = false;
      const { useVoicePipeline } = await importFreshVoicePipeline();
      const pipeline = useVoicePipeline();
      await pipeline.stopPipeline();
      mockWorkers.length = 0;

      // Ca 1: worker báo ready: false (flushing microtasks vì startPipelineOnce gọi await isMicPermissionDenied() trước initWorker)
      const p1 = pipeline.startPipeline();
      await vi.advanceTimersByTimeAsync(0);
      expect(mockWorkers).toHaveLength(1);
      const w1 = mockWorkers[0];
      w1.onmessage?.({ data: { type: 'ready', success: false } });
      // Gọi lặp sau khi settled phải là no-op
      w1.onerror?.(new Error('late error ignored'));
      await p1;

      expect(w1.terminate).toHaveBeenCalledOnce();
      expect(pipeline.pipelineErrorKind.value).toBe('failure');
      expect(pipeline.pipelineError.value).toBe('Failed to initialize ONNX worker');
      expect(pipeline.state.value).toBe('OFF');

      // Ca 2: worker.onerror trước khi ready
      const p2 = pipeline.startPipeline();
      await vi.advanceTimersByTimeAsync(0);
      expect(mockWorkers).toHaveLength(2);
      const w2 = mockWorkers[1];
      w2.onerror?.(new Error('worker crashed'));
      await p2;

      expect(w2.terminate).toHaveBeenCalledOnce();
      expect(pipeline.pipelineErrorKind.value).toBe('failure');
      expect(pipeline.state.value).toBe('OFF');

      // Ca 3: stopPipeline trong lúc initWorker đang chờ -> generation mismatch thoát êm
      const p3 = pipeline.startPipeline();
      await vi.advanceTimersByTimeAsync(0);
      expect(mockWorkers).toHaveLength(3);
      await pipeline.stopPipeline();
      await p3;
      expect(pipeline.state.value).toBe('OFF');
    });

    it('dọn sạch stream, source, analyser và AudioContext khi AudioWorkletNode constructor ném lỗi', async () => {
      const { useVoicePipeline } = await importFreshVoicePipeline();
      const pipeline = useVoicePipeline();
      const stream = makeStream();
      mockGetUserMedia.mockResolvedValueOnce(stream);

      mockWorkletOnConstruct = () => {
        throw 'worklet-ctor-string-error';
      };

      const p = pipeline.startPipeline();
      const expectReject = expect(p).rejects.toBe('worklet-ctor-string-error');
      await vi.advanceTimersByTimeAsync(10);
      await expectReject;

      expect(stream.stopFn).toHaveBeenCalledOnce();
      expect(mockSourceNode.disconnect).toHaveBeenCalledOnce();
      expect(mockAnalyserNode.disconnect).toHaveBeenCalledOnce();
      expect(mockAudioCtx.close).toHaveBeenCalledOnce();
      expect(pipeline.pipelineErrorKind.value).toBe('failure');
      expect(pipeline.pipelineError.value).toBe('worklet-ctor-string-error');
      await pipeline.stopPipeline();
    });

    it('dọn tài nguyên ngay nếu stopPipeline xảy ra trong lúc chờ addModule hoặc lúc tạo AudioWorkletNode', async () => {
      const { useVoicePipeline } = await importFreshVoicePipeline();
      const pipeline = useVoicePipeline();

      // Ca A: stopPipeline trong lúc await audioWorklet.addModule
      let resolveAddModule!: () => void;
      mockAudioCtx.audioWorklet.addModule.mockImplementationOnce(
        () =>
          new Promise<void>((resolve) => {
            resolveAddModule = resolve;
          })
      );
      const streamA = makeStream();
      mockGetUserMedia.mockResolvedValueOnce(streamA);

      const pA = pipeline.startPipeline();
      await vi.advanceTimersByTimeAsync(10);
      await pipeline.stopPipeline();
      resolveAddModule();
      await pA;

      expect(streamA.stopFn).toHaveBeenCalled();
      expect(pipeline.state.value).toBe('OFF');

      // Ca B: cốc chiếm tuyến ngay khi AudioWorkletNode được dựng
      const streamB = makeStream();
      mockGetUserMedia.mockResolvedValueOnce(streamB);
      mockWorkletOnConstruct = () => {
        pipeline.voiceRoute.value = 'cup';
      };

      const pB = pipeline.startPipeline();
      await vi.advanceTimersByTimeAsync(10);
      await pB;

      expect(streamB.stopFn).toHaveBeenCalled();
      expect(pipeline.state.value).toBe('OFF');
      pipeline.voiceRoute.value = 'desktop';
      mockWorkletOnConstruct = null;

      // Ca C: tuyến đổi sang cup ngay trước lúc gắn state = PASSIVE (sau addEventListener)
      const streamC = makeStream();
      mockGetUserMedia.mockResolvedValueOnce(streamC);
      const addEvtSpy = vi.spyOn(document, 'addEventListener').mockImplementationOnce(() => {
        pipeline.voiceRoute.value = 'cup';
      });
      const pC = pipeline.startPipeline();
      await vi.advanceTimersByTimeAsync(10);
      await pC;
      addEvtSpy.mockRestore();

      expect(streamC.stopFn).toHaveBeenCalled();
      expect(pipeline.state.value).toBe('OFF');
      pipeline.voiceRoute.value = 'desktop';
      await pipeline.stopPipeline();
    });

    it('nối silentGain=0, tự resume AudioContext suspended qua click/keydown (cả thành công, lỗi và khi đã running)', async () => {
      const { useVoicePipeline } = await importFreshVoicePipeline();
      const pipeline = useVoicePipeline();

      mockAudioCtx.state = 'suspended';
      mockAudioCtx.resume
        .mockRejectedValueOnce(new Error('autoplay blocked #1')) // lần resume tức thì của p
        .mockRejectedValueOnce(new Error('autoplay blocked #2')) // lần resume tức thì của p2
        .mockRejectedValueOnce(new Error('resume failed on keydown')) // lần nhấn keydown
        .mockResolvedValueOnce(undefined); // lần click

      const stream = makeStream();
      mockGetUserMedia.mockResolvedValueOnce(stream);

      const p = pipeline.startPipeline();
      await vi.advanceTimersByTimeAsync(10);
      await p;

      // Đã đi nhánh silentGain = 0
      expect(mockAudioCtx.createGain).toHaveBeenCalledOnce();
      expect(mockGainNode.gain.value).toBe(0);
      expect(mockWorkletNodes[0].connect).toHaveBeenCalledWith(mockGainNode);
      expect(mockGainNode.connect).toHaveBeenCalledWith(mockAudioCtx.destination);
      expect(pipeline.state.value).toBe('PASSIVE');

      // Gọi startPipeline lại khi đã PASSIVE -> no-op
      await pipeline.startPipeline();
      expect(mockGetUserMedia).toHaveBeenCalledOnce();

      // Khởi động lại khi cleanupInteractionGuard vẫn tồn tại -> dọn guard cũ
      pipeline.state.value = 'OFF';
      const stream2 = makeStream();
      mockGetUserMedia.mockResolvedValueOnce(stream2);
      const p2 = pipeline.startPipeline();
      await vi.advanceTimersByTimeAsync(10);
      await p2;

      // keydown lúc suspended nhưng resume reject -> không tháo listener
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
      await vi.advanceTimersByTimeAsync(10);

      // click lúc suspended và resume resolve -> dọn listener
      document.dispatchEvent(new MouseEvent('click'));
      await vi.advanceTimersByTimeAsync(10);
      expect(mockAudioCtx.resume).toHaveBeenCalledTimes(4);

      // Trường hợp state đang running khi click -> gọi cleanup() trực tiếp
      mockAudioCtx.state = 'running';
      pipeline.state.value = 'OFF';
      const stream3 = makeStream();
      mockGetUserMedia.mockResolvedValueOnce(stream3);
      const p3 = pipeline.startPipeline();
      await vi.advanceTimersByTimeAsync(10);
      await p3;

      document.dispatchEvent(new MouseEvent('click'));
      await pipeline.stopPipeline();
    });

    it('monitorVolume cập nhật --rms-level, và dừng RAF khi state chuyển sang OFF', async () => {
      const { useVoicePipeline } = await importFreshVoicePipeline();
      const pipeline = useVoicePipeline();
      const panel = document.createElement('div');
      pipeline.diagnosticsPanelRef.value = panel;

      const stream = makeStream();
      mockGetUserMedia.mockResolvedValueOnce(stream);

      const p = pipeline.startPipeline();
      await vi.advanceTimersByTimeAsync(10);
      await p;

      expect(pipeline.volumeLevel.value).toBeCloseTo(128 / 255);
      expect(panel.style.getPropertyValue('--rms-level')).toContain('%');
      expect(rafCallbacks.length).toBeGreaterThan(0);

      // Đặt state = OFF rồi chạy callback RAF kế tiếp -> tự huỷ RAF
      const nextRaf = rafCallbacks.at(-1)!;
      pipeline.state.value = 'OFF';
      nextRaf(16);
      expect(globalThis.cancelAnimationFrame).toHaveBeenCalled();

      await pipeline.stopPipeline();
      expect(panel.style.getPropertyValue('--rms-level')).toBe('0%');
      expect(panel.style.getPropertyValue('--confidence-level')).toBe('0%');
    });
  });

  describe('4. Vòng đời lượt thoại, timeout 15s, interrupt, ngưỡng và dọn AudioContext khi unmount', () => {
    it('chuyển trạng thái PASSIVE -> ACTIVE -> PROCESSING -> PASSIVE, keepAlive và timeout 15s', async () => {
      const { useVoicePipeline } = await importFreshVoicePipeline();
      const pipeline = useVoicePipeline();
      const stream = makeStream();
      mockGetUserMedia.mockResolvedValueOnce(stream);

      // Các hàm chuyển trạng thái ở OFF phải là no-op
      pipeline.setProcessing();
      pipeline.setPassive();
      pipeline.keepAlive();
      expect(pipeline.state.value).toBe('OFF');

      const p = pipeline.startPipeline({ readyState: 3, send: vi.fn() });
      await vi.advanceTimersByTimeAsync(10);
      await p;

      // PASSIVE -> ACTIVE qua toggleVoice
      pipeline.toggleVoice();
      expect(pipeline.state.value).toBe('ACTIVE');

      // ACTIVE -> PROCESSING qua setProcessing
      pipeline.setProcessing();
      expect(pipeline.state.value).toBe('PROCESSING');

      // Giữ sống bằng keepAlive sau 10s
      await vi.advanceTimersByTimeAsync(10_000);
      pipeline.keepAlive();
      await vi.advanceTimersByTimeAsync(10_000);
      expect(pipeline.state.value).toBe('PROCESSING');

      // Khung mic im lặng (rms < 0.02) ở PROCESSING không reset timeout; thêm 6s -> quá 15s -> PASSIVE
      const silentFrame = new Float32Array(256).fill(0.0001);
      mockWorkletNodes[0].port.onmessage?.({ data: silentFrame } as MessageEvent<Float32Array>);
      await vi.advanceTimersByTimeAsync(6_000);
      expect(pipeline.state.value).toBe('PASSIVE');

      // Huỷ giữa lượt nói bằng setPassive() từ ACTIVE và từ PROCESSING
      pipeline.toggleVoice();
      expect(pipeline.state.value).toBe('ACTIVE');
      pipeline.setPassive();
      expect(pipeline.state.value).toBe('PASSIVE');

      pipeline.toggleVoice();
      pipeline.setProcessing();
      pipeline.setPassive();
      expect(pipeline.state.value).toBe('PASSIVE');

      // Timeout callback khi state đã chuyển về OFF trước hạn -> không đổi sang PASSIVE
      pipeline.toggleVoice();
      expect(pipeline.state.value).toBe('ACTIVE');
      pipeline.state.value = 'OFF';
      await vi.advanceTimersByTimeAsync(16_000);
      expect(pipeline.state.value).toBe('OFF');

      // setWakeWordThreshold lưu localStorage & gửi sang worker
      pipeline.setWakeWordThreshold(0.028);
      expect(pipeline.wakeWordThreshold.value).toBe(0.028);
      expect(localStorage.getItem('liva_wake_speech_floor')).toBe('0.028');
      expect(mockWorkers.at(-1)?.postMessage).toHaveBeenCalledWith(
        { type: 'setThreshold', data: { threshold: 0.028 } },
        []
      );

      await pipeline.stopPipeline();
    });

    it('interrupt() gọi Tauri voice_interrupt và chịu lỗi êm khi invoke reject', async () => {
      const { useVoicePipeline } = await importFreshVoicePipeline();
      const pipeline = useVoicePipeline();

      mockInvoke.mockResolvedValueOnce(undefined);
      await expect(pipeline.interrupt()).resolves.toBeUndefined();
      expect(mockInvoke).toHaveBeenCalledWith('voice_interrupt');

      mockInvoke.mockRejectedValueOnce(new Error('ipc offline'));
      await expect(pipeline.interrupt()).resolves.toBeUndefined();
    });

    it('tự động gọi stopPipeline và đóng AudioContext khi component unmount (cả khi close() reject)', async () => {
      const { useVoicePipeline } = await importFreshVoicePipeline();
      const stream1 = makeStream();
      mockGetUserMedia.mockResolvedValueOnce(stream1);

      let captured!: ReturnType<typeof useVoicePipeline>;
      const Host = defineComponent({
        setup() {
          captured = useVoicePipeline();
          return () => h('div');
        },
      });

      const wrapper = mount(Host);
      const startP = captured.startPipeline();
      await vi.advanceTimersByTimeAsync(10);
      await startP;

      expect(captured.state.value).toBe('PASSIVE');

      wrapper.unmount();
      await vi.advanceTimersByTimeAsync(10);

      expect(captured.state.value).toBe('OFF');
      expect(stream1.stopFn).toHaveBeenCalledOnce();
      expect(mockAudioCtx.close).toHaveBeenCalledOnce();

      // Ca 2: AudioContext.close() reject khi unmount -> catch log lỗi mà không unhandledRejection
      const stream2 = makeStream();
      mockGetUserMedia.mockResolvedValueOnce(stream2);
      mockAudioCtx.close.mockRejectedValueOnce(new Error('close failed on unmount'));

      const wrapper2 = mount(Host);
      const startP2 = captured.startPipeline();
      await vi.advanceTimersByTimeAsync(10);
      await startP2;

      wrapper2.unmount();
      await vi.advanceTimersByTimeAsync(10);
      expect(captured.state.value).toBe('OFF');
    });

    it('bypassSoftwareMute: true bỏ qua muteWakeWordFor và vẫn nạp khung mic cho worker', async () => {
      const { useVoicePipeline } = await importFreshVoicePipeline();
      const pipeline = useVoicePipeline({ bypassSoftwareMute: true });
      const stream = makeStream();
      mockGetUserMedia.mockResolvedValueOnce(stream);

      const startP = pipeline.startPipeline();
      await vi.advanceTimersByTimeAsync(10);
      await startP;

      const worker = mockWorkers.at(-1)!;
      worker.postMessage.mockClear();

      pipeline.muteWakeWord();
      pipeline.muteWakeWordFor(2000);
      pipeline.unmuteWakeWord();
      expect(worker.postMessage).not.toHaveBeenCalled();

      const frame = new Float32Array(256).fill(0.15);
      mockWorkletNodes[0].port.onmessage?.({ data: frame } as MessageEvent<Float32Array>);
      expect(worker.postMessage).toHaveBeenCalledWith(
        expect.objectContaining({ type: 'audio' }),
        expect.any(Array)
      );

      await pipeline.stopPipeline();
    });
  });

  describe('5. Tauri wake_probe / mic_chunk, WebSocket onCoreMessage và diagnosticsPanelRef', () => {
    it('gửi OP_WAKE_PROBE qua WebSocket ngoài Tauri và xử lý đủ nhánh onCoreMessage', async () => {
      const { useVoicePipeline } = await importFreshVoicePipeline();
      const pipeline = useVoicePipeline();
      const panel = document.createElement('div');
      pipeline.diagnosticsPanelRef.value = panel;

      const listeners = new Map<string, (ev: MessageEvent) => void>();
      const mockWs = {
        readyState: 1,
        send: vi.fn(),
        addEventListener: vi.fn((type: string, cb: (ev: MessageEvent) => void) => {
          listeners.set(type, cb);
        }),
        removeEventListener: vi.fn(),
      };
      mockGetUserMedia.mockResolvedValueOnce(makeStream());

      const detected = vi.fn();
      pipeline.onWakeWordDetected(detected);

      const startP = pipeline.startPipeline(mockWs);
      await vi.advanceTimersByTimeAsync(10);
      await startP;

      // Worker phát candidate ngoài Tauri -> gửi binary OP_WAKE_PROBE qua wsRef.send
      const worker = mockWorkers.at(-1)!;
      const sample = new Float32Array(64).fill(0.1);
      worker.onmessage?.({ data: { type: 'candidate', audio: sample.buffer } });
      expect(mockWs.send).toHaveBeenCalledOnce();

      const onMsg = listeners.get('message')!;
      // Dữ liệu nhị phân & JSON hỏng phải bị bỏ qua êm
      onMsg({ data: new ArrayBuffer(4) } as MessageEvent);
      onMsg({ data: '{invalid json' } as MessageEvent);
      onMsg({ data: JSON.stringify({ event: 'unrelated_event' }) } as MessageEvent);

      // wake_word_triggered với diagnosticsPanelRef & score hợp lệ
      onMsg({
        data: JSON.stringify({
          event: 'wake_word_triggered',
          payload: { score: 0.85, transcript: '  Hey Liva  ' },
        }),
      } as MessageEvent);
      expect(detected).toHaveBeenCalledOnce();
      expect(pipeline.state.value).toBe('ACTIVE');
      expect(panel.style.getPropertyValue('--confidence-level')).toBe('85.0%');

      // wake_word_triggered lần nữa khi đã ACTIVE (không gọi lại detected) + thiếu score/transcript
      onMsg({
        data: JSON.stringify({
          event: 'wake_word_triggered',
          payload: {},
        }),
      } as MessageEvent);
      expect(detected).toHaveBeenCalledOnce();
      expect(pipeline.wakeProbeFeedback.value).toEqual({
        outcome: 'accepted',
        score: null,
        transcript: '',
      });

      // wake_probe_rejected với diagnosticsPanelRef + thiếu score/transcript
      onMsg({
        data: JSON.stringify({
          event: 'wake_probe_rejected',
          payload: { score: Number.NaN },
        }),
      } as MessageEvent);
      expect(pipeline.wakeProbeFeedback.value).toEqual({
        outcome: 'rejected',
        score: null,
        transcript: '',
      });
      expect(panel.style.getPropertyValue('--confidence-level')).toBe('0.0%');

      await pipeline.stopPipeline();
    });

    it('trong Tauri xử lý voice_wake_probe matched=true, matched=false, null, reject và mic_chunk reject', async () => {
      vi.useRealTimers();
      installBrowserGlobals();
      (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
      const { useVoicePipeline } = await importFreshVoicePipeline();
      const pipeline = useVoicePipeline();
      const panel = document.createElement('div');
      pipeline.diagnosticsPanelRef.value = panel;

      const detected = vi.fn();
      pipeline.onWakeWordDetected(detected);
      mockGetUserMedia.mockResolvedValueOnce(makeStream());

      await pipeline.startPipeline();
      const worker = mockWorkers.at(-1)!;
      const sample = new Float32Array(64).fill(0.2);

      // 1. matched = true
      mockInvoke.mockResolvedValueOnce({ matched: true, score: 0.91, transcript: ' Lyra ' });
      worker.onmessage?.({ data: { type: 'candidate', audio: sample.buffer } });
      await vi.waitFor(() => expect(detected).toHaveBeenCalledOnce());
      expect(pipeline.wakeProbeFeedback.value).toEqual({
        outcome: 'accepted',
        score: 0.91,
        transcript: 'Lyra',
      });
      expect(panel.style.getPropertyValue('--confidence-level')).toBe('91.0%');

      // 2. matched = true nhưng score không hữu hạn và transcript rỗng
      mockInvoke.mockResolvedValueOnce({ matched: true, score: Number.POSITIVE_INFINITY, transcript: '' });
      worker.onmessage?.({ data: { type: 'candidate', audio: sample.buffer } });
      await vi.waitFor(() => expect(mockInvoke).toHaveBeenCalledTimes(2));
      await vi.waitFor(() => expect(pipeline.wakeProbeFeedback.value.score).toBeNull());

      // 3. matched = false với diagnosticsPanelRef
      mockInvoke.mockResolvedValueOnce({ matched: false, score: 0.22, transcript: 'nhiễu' });
      worker.onmessage?.({ data: { type: 'candidate', audio: sample.buffer } });
      await vi.waitFor(() => expect(pipeline.wakeProbeFeedback.value.outcome).toBe('rejected'));
      expect(panel.style.getPropertyValue('--confidence-level')).toBe('22.0%');

      // 4. matched = false nhưng score NaN & transcript rỗng
      mockInvoke.mockResolvedValueOnce({ matched: false, score: Number.NaN, transcript: '' });
      worker.onmessage?.({ data: { type: 'candidate', audio: sample.buffer } });
      await vi.waitFor(() => expect(pipeline.wakeProbeFeedback.value.score).toBeNull());

      // 5. resp = null -> bỏ qua an toàn
      mockInvoke.mockResolvedValueOnce(null);
      worker.onmessage?.({ data: { type: 'candidate', audio: sample.buffer } });
      await vi.waitFor(() => expect(mockInvoke).toHaveBeenCalledTimes(5));

      // 6. voice_wake_probe reject -> không ném unhandledRejection
      mockInvoke.mockRejectedValueOnce(new Error('probe ipc fail'));
      worker.onmessage?.({ data: { type: 'candidate', audio: sample.buffer } });
      await vi.waitFor(() => expect(mockInvoke).toHaveBeenCalledTimes(6));

      // 7. voice_mic_chunk reject trong ACTIVE -> không ném unhandledRejection
      mockInvoke.mockRejectedValueOnce(new Error('mic chunk ipc fail'));
      pipeline.state.value = 'ACTIVE';
      mockWorkletNodes[0].port.onmessage?.({ data: sample } as MessageEvent<Float32Array>);
      await vi.waitFor(() => expect(mockInvoke).toHaveBeenCalledTimes(7));
      await pipeline.stopPipeline();
    });
  });

  describe('6. Web Speech API fallback — đầy đủ nhánh lỗi & chuyển tuyến cup', () => {
    it('xử lý khi trình duyệt không hỗ trợ SpeechRecognition và các lời gọi trùng lặp', async () => {
      const { useVoicePipeline } = await importFreshVoicePipeline();
      const pipeline = useVoicePipeline();

      // deactivate lúc chưa bật -> no-op
      pipeline.deactivateWebSpeechFallback();
      expect(pipeline.webSpeechFallbackActive.value).toBe(false);

      // activate lúc thiếu SpeechRecognitionAPI
      pipeline.activateWebSpeechFallback();
      expect(pipeline.webSpeechFallbackActive.value).toBe(true);

      // activate lần 2 -> early return
      pipeline.activateWebSpeechFallback();
      expect(pipeline.webSpeechFallbackActive.value).toBe(true);

      // deactivate lúc recognition === null
      pipeline.deactivateWebSpeechFallback();
      expect(pipeline.webSpeechFallbackActive.value).toBe(false);
    });

    it('xử lý đầy đủ onresult biên, lỗi start/stop, watch(state) và setVoiceRoute("cup") tắt fallback', async () => {
      let ctorThrows = false;
      let instance!: MockSpeechRecognition;
      (globalThis as unknown as Record<string, unknown>).webkitSpeechRecognition = class {
        constructor() {
          if (ctorThrows) throw new Error('SpeechRecognition ctor failed');
          instance = {
            lang: '',
            continuous: false,
            interimResults: false,
            start: vi.fn(),
            stop: vi.fn(),
            onresult: null,
            onerror: null,
            onend: null,
          };
          return instance;
        }
      };

      const { useVoicePipeline } = await importFreshVoicePipeline();

      // Ca 1: constructor ném lỗi -> bắt êm trong initSpeechRecognition
      ctorThrows = true;
      const brokenPipeline = useVoicePipeline();
      brokenPipeline.activateWebSpeechFallback();
      expect(brokenPipeline.webSpeechFallbackActive.value).toBe(true);
      brokenPipeline.deactivateWebSpeechFallback();
      ctorThrows = false;

      // Ca 2: hoạt động đầy đủ với mockWs + chuyển trạng thái watcher + lỗi start/stop
      const pipeline = useVoicePipeline();
      const mockWs = { readyState: 1, send: vi.fn() };
      mockGetUserMedia.mockResolvedValueOnce(makeStream());

      const p = pipeline.startPipeline(mockWs);
      await vi.advanceTimersByTimeAsync(10);
      await p;

      pipeline.activateWebSpeechFallback();
      expect(instance).toBeDefined();

      // onresult khi PASSIVE -> bỏ qua
      instance.onresult?.({
        resultIndex: 0,
        results: { 0: Object.assign([{ transcript: 'ignored in passive' }], { isFinal: true }) },
      });
      expect(mockWs.send).not.toHaveBeenCalled();

      // Chuyển ACTIVE -> watcher gọi start() (thử cả ca start() ném lỗi)
      instance.start.mockImplementationOnce(() => {
        throw new Error('already started');
      });
      pipeline.state.value = 'ACTIVE';
      await nextTick();
      expect(instance.start).toHaveBeenCalledOnce();

      // onresult không isFinal & transcript rỗng -> không gửi
      instance.onresult?.({
        resultIndex: 0,
        results: { 0: Object.assign([{ transcript: 'interim' }], { isFinal: false }) },
      });
      instance.onresult?.({
        resultIndex: 0,
        results: { 0: Object.assign([{ transcript: '   ' }], { isFinal: true }) },
      });
      expect(mockWs.send).not.toHaveBeenCalled();

      // onresult hợp lệ khi ws đóng -> không gửi
      mockWs.readyState = 3;
      instance.onresult?.({
        resultIndex: 0,
        results: { 0: Object.assign([{ transcript: 'xin chào' }], { isFinal: true }) },
      });
      expect(mockWs.send).not.toHaveBeenCalled();

      // onend khi start() ném lỗi -> bắt êm
      instance.start.mockImplementationOnce(() => {
        throw new Error('restart failed');
      });
      instance.onend?.();

      // Chuyển về PASSIVE -> watcher gọi stop() (thử cả ca stop() ném lỗi)
      instance.stop.mockImplementationOnce(() => {
        throw new Error('stop error in watch');
      });
      pipeline.state.value = 'PASSIVE';
      await nextTick();
      expect(instance.stop).toHaveBeenCalledOnce();

      // onend khi PASSIVE -> không restart
      const startsBefore = instance.start.mock.calls.length;
      instance.onend?.();
      expect(instance.start.mock.calls.length).toBe(startsBefore);

      // setVoiceRoute('cup') không truyền deviceId khi webSpeechFallbackActive=true -> tắt fallback + stop() ném lỗi vẫn dọn sạch
      instance.stop.mockImplementationOnce(() => {
        throw new Error('stop error on cup');
      });
      await pipeline.setVoiceRoute('cup');
      expect(pipeline.webSpeechFallbackActive.value).toBe(false);
      expect(pipeline.cupRouteDeviceId.value).toBeNull();
      expect(pipeline.voiceRoute.value).toBe('cup');

      // Quay về desktop khi không có lastSocketRef -> vẫn tự khởi động lại mic
      mockGetUserMedia.mockResolvedValueOnce(makeStream());
      const resumeP = pipeline.setVoiceRoute('desktop');
      await vi.advanceTimersByTimeAsync(10);
      await resumeP;
      expect(pipeline.state.value).toBe('PASSIVE');

      await pipeline.stopPipeline();
    });
  });
});
