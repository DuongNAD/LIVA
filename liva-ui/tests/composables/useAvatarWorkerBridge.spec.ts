/**
 * useAvatarWorkerBridge.spec.ts
 * ==============================
 * Comprehensive Vitest Unit Test Suite for useAvatarWorkerBridge composable
 * and Audio-Viseme Clock Delta Synchronization (Milestone M2, Features 9 & 10).
 */

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { ref } from 'vue';
import {
  useAvatarWorkerBridge,
  checkOffscreenCanvasSupport,
  calculateClockOffset,
  wireAudioClockToBridge,
  WorkerVisemeEvaluator,
  MAX_RENDER_PIXELS,
  getRenderPixelRatio,
  readFootPlantFlag,
  readEcoModeState,
} from '../../src/composables/useAvatarWorkerBridge';
import type { VisemeCue } from '../../src/utils/speakerFrame';

// ═══════════════════════════════════════════════════════════════════
//  JSDOM / Vitest Mock Environment Harness
// ═══════════════════════════════════════════════════════════════════

class MockOffscreenCanvas {
  width: number;
  height: number;

  constructor(width: number, height: number) {
    this.width = width;
    this.height = height;
  }

  getContext = vi.fn().mockReturnValue({
    getParameter: vi.fn(),
    getExtension: vi.fn(),
  });
}

interface PostedMessageRecord {
  message: any;
  transfer?: Transferable[];
}

class MockWorker implements Worker {
  url: string | URL;
  options?: WorkerOptions;
  onmessage: ((ev: MessageEvent) => void) | null = null;
  onmessageerror: ((ev: MessageEvent) => void) | null = null;
  onerror: ((ev: ErrorEvent) => void) | null = null;

  postMessage: Worker['postMessage'] = vi.fn((message: any, transfer?: any) => {
    MockWorker.postedMessages.push({ message, transfer });
    MockWorker.lastMessage = message;
    MockWorker.lastTransfer = transfer;
  });

  terminate = vi.fn(() => {
    MockWorker.terminatedWorkers.push(this);
  });

  addEventListener = vi.fn((type: string, listener: any) => {
    if (type === 'message') this.messageListeners.push(listener);
    if (type === 'error') this.errorListeners.push(listener);
  });

  removeEventListener = vi.fn((type: string, listener: any) => {
    if (type === 'message') {
      this.messageListeners = this.messageListeners.filter((l) => l !== listener);
    }
    if (type === 'error') {
      this.errorListeners = this.errorListeners.filter((l) => l !== listener);
    }
  });

  dispatchEvent = vi.fn().mockReturnValue(true);

  private messageListeners: Array<(ev: MessageEvent) => void> = [];
  private errorListeners: Array<(ev: ErrorEvent) => void> = [];

  constructor(url: string | URL, options?: WorkerOptions) {
    this.url = url;
    this.options = options;
    MockWorker.instances.push(this);
  }

  // Simulation helpers
  simulateMessage(data: any) {
    const event = new MessageEvent('message', { data });
    if (this.onmessage) this.onmessage(event);
    for (const listener of this.messageListeners) {
      listener(event);
    }
  }

  simulateError(error: Error) {
    const event = new ErrorEvent('error', { error, message: error.message });
    if (this.onerror) this.onerror(event);
    for (const listener of this.errorListeners) {
      listener(event);
    }
  }

  // Static tracking
  static instances: MockWorker[] = [];
  static postedMessages: PostedMessageRecord[] = [];
  static lastMessage: any = null;
  static lastTransfer?: Transferable[];
  static terminatedWorkers: MockWorker[] = [];

  static reset() {
    MockWorker.instances = [];
    MockWorker.postedMessages = [];
    MockWorker.lastMessage = null;
    MockWorker.lastTransfer = undefined;
    MockWorker.terminatedWorkers = [];
  }
}

describe('useAvatarWorkerBridge & Clock Synchronization Test Suite', () => {
  let originalOffscreenCanvas: any;
  let originalTransferControl: any;
  let originalWorker: any;

  beforeEach(() => {
    MockWorker.reset();

    // Preserve originals
    originalOffscreenCanvas = (globalThis as any).OffscreenCanvas;
    originalTransferControl = HTMLCanvasElement.prototype.transferControlToOffscreen;
    originalWorker = (globalThis as any).Worker;

    // Install mock OffscreenCanvas and Worker
    (globalThis as any).OffscreenCanvas = MockOffscreenCanvas;
    HTMLCanvasElement.prototype.transferControlToOffscreen = function () {
      return new MockOffscreenCanvas(this.width, this.height) as unknown as OffscreenCanvas;
    };
    (globalThis as any).Worker = MockWorker;
  });

  afterEach(() => {
    // Restore originals
    (globalThis as any).OffscreenCanvas = originalOffscreenCanvas;
    HTMLCanvasElement.prototype.transferControlToOffscreen = originalTransferControl;
    (globalThis as any).Worker = originalWorker;
    vi.restoreAllMocks();
  });

  // ═════════════════════════════════════════════════════════════════
  // 1. Environment Detection & Graceful Fallback
  // ═════════════════════════════════════════════════════════════════
  describe('Environment Detection & Fallback', () => {
    it('reports isSupported = true when OffscreenCanvas and Worker are available', () => {
      expect(checkOffscreenCanvasSupport()).toBe(true);

      const bridge = useAvatarWorkerBridge({
        width: 400,
        height: 700,
        modelPath: 'models/avatar.vrm',
      });
      expect(bridge.isSupported.value).toBe(true);
    });

    it('reports isSupported = false and safely aborts initBridge when transferControlToOffscreen is missing', () => {
      delete (HTMLCanvasElement.prototype as any).transferControlToOffscreen;
      expect(checkOffscreenCanvasSupport()).toBe(false);

      const bridge = useAvatarWorkerBridge({
        width: 400,
        height: 700,
        modelPath: 'models/avatar.vrm',
      });
      expect(bridge.isSupported.value).toBe(false);

      const canvas = document.createElement('canvas');
      const initialized = bridge.initBridge(canvas);
      expect(initialized).toBe(false);
      expect(MockWorker.instances.length).toBe(0);
      expect(bridge.isWorkerActive.value).toBe(false);
    });

    it('returns false cleanly if target canvas is null or undefined', () => {
      const bridge = useAvatarWorkerBridge({
        width: 400,
        height: 700,
        modelPath: 'models/avatar.vrm',
      });

      const initialized = bridge.initBridge(null);
      expect(initialized).toBe(false);
      expect(bridge.error.value).toBe('Target canvas element is null');
      expect(MockWorker.instances.length).toBe(0);
    });
  });

  // ═════════════════════════════════════════════════════════════════
  // 2. Worker Creation & Canvas Ownership Transfer
  // ═════════════════════════════════════════════════════════════════
  describe('Worker Creation & Canvas Transfer', () => {
    it('transfers canvas control and posts INIT message with Transferable', () => {
      const canvas = document.createElement('canvas');
      canvas.width = 400;
      canvas.height = 700;

      const transferSpy = vi.spyOn(canvas, 'transferControlToOffscreen');

      const bridge = useAvatarWorkerBridge({
        canvas: ref(canvas),
        width: 400,
        height: 700,
        dpr: 1.5,
        modelPath: 'models/avatar.vrm',
      });

      const success = bridge.initBridge();
      expect(success).toBe(true);
      expect(transferSpy).toHaveBeenCalledTimes(1);

      expect(MockWorker.instances.length).toBe(1);

      expect(MockWorker.postedMessages.length).toBe(1);
      const initRecord = MockWorker.postedMessages[0];
      expect(initRecord.message.type).toBe('INIT');
      expect(initRecord.message.width).toBe(400);
      expect(initRecord.message.height).toBe(700);
      expect(initRecord.message.dpr).toBe(1.5);
      expect(initRecord.message.modelPath).toBe('models/avatar.vrm');
      expect(initRecord.transfer).toBeDefined();
      expect(initRecord.transfer?.length).toBe(1);
      expect(bridge.isWorkerActive.value).toBe(true);
    });

    it('handles transferControlToOffscreen failure gracefully without throwing', () => {
      const onError = vi.fn();
      const canvas = document.createElement('canvas');
      vi.spyOn(canvas, 'transferControlToOffscreen').mockImplementation(() => {
        throw new Error('Cannot transfer control from canvas with 2D context');
      });

      const bridge = useAvatarWorkerBridge({
        width: 400,
        height: 700,
        modelPath: 'models/avatar.vrm',
        onError,
      });

      const success = bridge.initBridge(canvas);
      expect(success).toBe(false);
      expect(bridge.error.value).toBe('Cannot transfer control from canvas with 2D context');
      expect(onError).toHaveBeenCalled();
      expect(bridge.isWorkerActive.value).toBe(false);
    });

    it('disposes previous worker when initBridge is called repeatedly', () => {
      const canvas1 = document.createElement('canvas');
      const canvas2 = document.createElement('canvas');

      const bridge = useAvatarWorkerBridge({
        width: 400,
        height: 700,
        modelPath: 'models/avatar.vrm',
      });

      expect(bridge.initBridge(canvas1)).toBe(true);
      expect(MockWorker.instances.length).toBe(1);
      const worker1 = MockWorker.instances[0];

      expect(bridge.initBridge(canvas2)).toBe(true);
      expect(MockWorker.instances.length).toBe(2);
      expect(worker1.terminate).toHaveBeenCalledTimes(1);
      expect(MockWorker.terminatedWorkers).toContain(worker1);
    });

    it('forwards explicit width/height from initRenderer into INIT payload instead of defaulting to 400x700 (Điểm 4)', () => {
      const dprSpy = vi.spyOn(window, 'devicePixelRatio', 'get').mockReturnValue(1);
      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge();

      bridge.initRenderer(canvas, 1280, 720);

      expect(MockWorker.postedMessages.length).toBe(1);
      expect(MockWorker.postedMessages[0].message).toMatchObject({
        type: 'INIT',
        width: 1280,
        height: 720,
        dpr: 1,
      });

      // Fallback về mặc định 400x700 nếu width/height không hợp lệ (<= 0 hoặc NaN)
      const canvas2 = document.createElement('canvas');
      const bridge2 = useAvatarWorkerBridge();
      bridge2.initRenderer(canvas2, 0, Number.NaN);
      expect(MockWorker.lastMessage).toMatchObject({
        type: 'INIT',
        width: 400,
        height: 700,
      });

      bridge.dispose();
      bridge2.dispose();
      dprSpy.mockRestore();
    });

    it('caps DPR to MAX_RENDER_PIXELS (1920x1080) on both initRenderer and resize at 4K HiDPI (Điểm 4)', () => {
      expect(MAX_RENDER_PIXELS).toBe(1920 * 1080);
      const dprSpy = vi.spyOn(window, 'devicePixelRatio', 'get').mockReturnValue(2);
      const expected4kDpr = Math.min(2, Math.sqrt(MAX_RENDER_PIXELS / (3840 * 2160)));
      expect(expected4kDpr).toBeCloseTo(0.5, 6);
      expect(getRenderPixelRatio(3840, 2160)).toBeCloseTo(0.5, 6);

      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge();

      bridge.initRenderer(canvas, 3840, 2160);
      expect(MockWorker.lastMessage).toMatchObject({
        type: 'INIT',
        width: 3840,
        height: 2160,
      });
      expect(MockWorker.lastMessage.dpr).toBeCloseTo(0.5, 6);

      // RESIZE ở 4K (cả khi dựa vào window.devicePixelRatio lẫn truyền dpr = 2 tường minh) đều bị kẹp 0.5
      bridge.resize(3840, 2160);
      expect(MockWorker.lastMessage.type).toBe('RESIZE');
      expect(MockWorker.lastMessage.dpr).toBeCloseTo(0.5, 6);

      bridge.resize(3840, 2160, 2);
      expect(MockWorker.lastMessage.type).toBe('RESIZE');
      expect(MockWorker.lastMessage.dpr).toBeCloseTo(0.5, 6);

      // Ở kích thước nhỏ 800x600 với dpr = 2 không vượt trần -> giữ nguyên 2
      bridge.resize(800, 600, 2);
      expect(MockWorker.lastMessage.dpr).toBe(2);

      bridge.dispose();
      dprSpy.mockRestore();
    });
  });

  // ═════════════════════════════════════════════════════════════════
  // 3. Outbound Worker Event Handling
  // ═════════════════════════════════════════════════════════════════
  describe('Outbound Event Handling', () => {
    it('handles READY message and updates isLoaded and modelFormat', () => {
      const onReady = vi.fn();
      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge({
        width: 400,
        height: 700,
        modelPath: 'models/avatar.vrm',
        onReady,
      });
      bridge.initBridge(canvas);
      const worker = MockWorker.instances[0];

      worker.simulateMessage({ type: 'READY', format: 'vrm', hasClips: true });

      expect(bridge.isLoaded.value).toBe(true);
      expect(bridge.modelFormat.value).toBe('vrm');
      expect(onReady).toHaveBeenCalledWith({ format: 'vrm', hasClips: true });
    });

    it('handles FPS_METRICS telemetry messages', () => {
      const onFpsMetrics = vi.fn();
      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge({
        width: 400,
        height: 700,
        modelPath: 'models/avatar.vrm',
        onFpsMetrics,
      });
      bridge.initBridge(canvas);
      const worker = MockWorker.instances[0];

      worker.simulateMessage({
        type: 'FPS_METRICS',
        currentFps: 59.8,
        drawCalls: 42,
        frameTimeMs: 16.7,
      });

      expect(bridge.fps.value).toBe(59.8);
      expect(bridge.drawCalls.value).toBe(42);
      expect(bridge.frameTimeMs.value).toBe(16.7);
      expect(onFpsMetrics).toHaveBeenCalledWith({
        type: 'FPS_METRICS',
        currentFps: 59.8,
        drawCalls: 42,
        frameTimeMs: 16.7,
      });
    });

    it('handles BOUNDS_UPDATED messages for interactive click-through zones', () => {
      const onBoundsUpdated = vi.fn();
      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge({
        width: 400,
        height: 700,
        modelPath: 'models/avatar.vrm',
        onBoundsUpdated,
      });
      bridge.initBridge(canvas);
      const worker = MockWorker.instances[0];

      // Khởi tạo null đồng nhất với use3DModel.ts trước khi worker phát BOUNDS_UPDATED đầu tiên (Điểm 13)
      expect(bridge.interactiveBounds.value).toBeNull();
      expect(bridge.getScreenBounds()).toBeNull();

      const bounds = { x: 50, y: 120, width: 250, height: 500 };
      worker.simulateMessage({ type: 'BOUNDS_UPDATED', bounds });

      expect(bridge.interactiveBounds.value).toEqual(bounds);
      expect(bridge.getScreenBounds()).toEqual(bounds);
      expect(onBoundsUpdated).toHaveBeenCalledWith(bounds);
    });

    it('handles ERROR events and worker failures', () => {
      const onError = vi.fn();
      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge({
        width: 400,
        height: 700,
        modelPath: 'models/avatar.vrm',
        onError,
      });
      bridge.initBridge(canvas);
      const worker = MockWorker.instances[0];

      worker.simulateMessage({
        type: 'ERROR',
        message: 'WebGL context creation failed',
        stack: 'Error at initWebGL',
      });

      expect(bridge.error.value).toBe('WebGL context creation failed');
      expect(onError).toHaveBeenCalled();
      expect(onError.mock.calls[0][0].message).toBe('WebGL context creation failed');
    });
  });

  // ═════════════════════════════════════════════════════════════════
  // 4. Audio-Viseme Clock Delta Synchronization Protocol
  // ═════════════════════════════════════════════════════════════════
  describe('Clock Delta Synchronization Protocol', () => {
    it('calculates clock offset accurately between AudioContext and performance.now()', () => {
      const mockAudioCtx = { currentTime: 2.456 } as AudioContext;
      const nowMs = 1500; // 1.500s

      const offset = calculateClockOffset(mockAudioCtx, nowMs);
      // offset = 2.456 - 1.5 = 0.956 seconds
      expect(offset).toBeCloseTo(0.956, 5);
    });

    it('forwards SYNC_CLOCK and SCHEDULE_CHUNK messages to worker', () => {
      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge({
        width: 400,
        height: 700,
        modelPath: 'models/avatar.vrm',
      });
      bridge.initBridge(canvas);

      bridge.syncClock(0.852);
      expect(MockWorker.lastMessage).toEqual({ type: 'SYNC_CLOCK', clockOffset: 0.852 });

      bridge.scheduleChunk(1.2, 0.45);
      expect(MockWorker.lastMessage).toEqual({
        type: 'SCHEDULE_CHUNK',
        startTimeSec: 1.2,
        durationSec: 0.45,
      });
    });

    it('forwards SET_VISEME_TIMELINE and AUDIO_RMS messages', () => {
      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge({
        width: 400,
        height: 700,
        modelPath: 'models/avatar.vrm',
      });
      bridge.initBridge(canvas);

      const cues: VisemeCue[] = [
        { v: 'aa', tMs: 0 },
        { v: 'ee', tMs: 120 },
        { v: 'oh', tMs: 250 },
      ];

      bridge.setVisemeTimeline(1, cues);
      expect(MockWorker.lastMessage).toEqual({
        type: 'SET_VISEME_TIMELINE',
        turnEpoch: 1,
        cues,
      });

      const bands = new Float32Array([0.1, 0.5, 0.8, 0.3, 0.05]);
      bridge.sendAudioRms(bands);
      expect(MockWorker.lastMessage).toEqual({
        type: 'AUDIO_RMS',
        bands,
      });
    });

    it('forwards FLUSH message instantly on barge-in', () => {
      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge({
        width: 400,
        height: 700,
        modelPath: 'models/avatar.vrm',
      });
      bridge.initBridge(canvas);

      bridge.flush(42);
      expect(MockWorker.lastMessage).toEqual({
        type: 'FLUSH',
        seq_id: 42,
      });
    });

    it('keeps startAudioDrivenLipSync idempotent for the same analyser and sends STOP_AUDIO_LIP_SYNC on stop', () => {
      const rafCallbacks: FrameRequestCallback[] = [];
      const rafSpy = vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => {
        rafCallbacks.push(cb);
        return rafCallbacks.length;
      });
      const cancelSpy = vi.spyOn(window, 'cancelAnimationFrame').mockImplementation(() => {});

      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge({
        width: 400,
        height: 700,
        modelPath: 'models/avatar.vrm',
      });
      bridge.initBridge(canvas);

      const analyser = {
        fftSize: 0,
        smoothingTimeConstant: 0,
        frequencyBinCount: 128,
        getByteFrequencyData: vi.fn((arr: Uint8Array) => arr.fill(180)),
      } as unknown as AnalyserNode;

      bridge.startAudioDrivenLipSync(analyser);
      expect(rafSpy).toHaveBeenCalledTimes(1);
      expect(MockWorker.lastMessage.type).toBe('AUDIO_RMS');

      // Gọi lại trên cùng analyser đang hoạt động -> không tạo RAF thứ hai và không reset bộ lọc
      bridge.startAudioDrivenLipSync(analyser);
      expect(rafSpy).toHaveBeenCalledTimes(1);

      bridge.stopAudioDrivenLipSync();
      expect(cancelSpy).toHaveBeenCalledTimes(1);
      expect(MockWorker.lastMessage).toEqual({ type: 'STOP_AUDIO_LIP_SYNC' });

      bridge.dispose();
      rafSpy.mockRestore();
      cancelSpy.mockRestore();
    });

    it('sends ON_BARGE_IN without duplicating FLUSH when onBargeIn is triggered', () => {
      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge({
        width: 400,
        height: 700,
      });
      bridge.initBridge(canvas);
      const countBefore = MockWorker.postedMessages.length;

      bridge.onBargeIn();

      const sent = MockWorker.postedMessages.slice(countBefore).map((r) => r.message.type);
      expect(sent).toContain('STOP_AUDIO_LIP_SYNC');
      expect(sent).toContain('STOP_LIP_SYNC');
      expect(sent).toContain('ON_BARGE_IN');
      expect(sent).not.toContain('FLUSH');

      bridge.dispose();
    });

    it('wires audio clock hooks correctly using wireAudioClockToBridge', () => {
      const mockAudioCtx = { currentTime: 1.0 } as AudioContext;
      const bridgeSpy: any = {
        syncClock: vi.fn(),
        scheduleChunk: vi.fn(),
        setVisemeTimeline: vi.fn(),
        flush: vi.fn(),
      };

      const hooks = wireAudioClockToBridge(mockAudioCtx, bridgeSpy);

      // Playback started
      hooks.onPlaybackStarted();
      expect(bridgeSpy.syncClock).toHaveBeenCalled();

      // Chunk scheduled
      hooks.onChunkScheduled({ startTimeSec: 1.05, durationSec: 0.1 });
      expect(bridgeSpy.syncClock).toHaveBeenCalledTimes(2);
      expect(bridgeSpy.scheduleChunk).toHaveBeenCalledWith(1.05, 0.1);

      // Visemes received
      const cues: VisemeCue[] = [{ v: 'aa', tMs: 0 }];
      hooks.onVisemeReceived(2, cues);
      expect(bridgeSpy.setVisemeTimeline).toHaveBeenCalledWith(2, cues);

      // Flush received
      hooks.onFlushReceived(2);
      expect(bridgeSpy.flush).toHaveBeenCalledWith(2);
    });
  });

  // ═════════════════════════════════════════════════════════════════
  // 5. Worker-Side Timeline Evaluation & < 5ms Drift Verification
  // ═════════════════════════════════════════════════════════════════
  describe('Worker Viseme Evaluator & Drift Invariants', () => {
    it('evaluates active visemes and satisfies drift < 5ms invariant', () => {
      const evaluator = new WorkerVisemeEvaluator();

      // Set clock offset: AudioContext is 1.0s ahead of performance.now()
      // e.g. at performance.now() = 2000ms (2.0s), audioCtx.currentTime = 3.0s -> offset = 1.0
      evaluator.syncClock(1.0);

      // Set phoneme timeline cues
      evaluator.setTimeline([
        { v: 'aa', tMs: 0 },
        { v: 'ee', tMs: 200 },
        { v: 'nil', tMs: 500 },
      ]);

      // Schedule chunk starting at audio time 3.0s for duration 0.6s (3.0s to 3.6s)
      evaluator.scheduleChunk(3.0, 0.6);

      // At performance.now() = 1950ms (audioTime = 2.95s, before audio start)
      let weights = evaluator.evaluate(1950, 0.016);
      expect(weights.aa).toBe(0);

      // At performance.now() = 2010ms (audioTime = 3.01s, 10ms into chunk -> viseme 'aa')
      weights = evaluator.evaluate(2010, 0.016);
      expect(weights.aa).toBeGreaterThan(0);

      // At performance.now() = 2220ms (audioTime = 3.22s, 220ms into chunk -> viseme 'ee')
      weights = evaluator.evaluate(2220, 0.016);
      expect(weights.ee).toBeGreaterThan(0);

      // Test drift precision: test at exact cue boundary + 4ms (must match, drift < 5ms)
      const audioTime = evaluator.getCurrentAudioTime(2204);
      expect(audioTime).toBeCloseTo(3.204, 3);

      // Flush clears timeline immediately
      evaluator.flush();
      weights = evaluator.evaluate(2220, 0.016);
      expect(weights.aa).toBe(0);
      expect(weights.ee).toBe(0);
    });
  });

  // ═════════════════════════════════════════════════════════════════
  // 6. Locomotion, Gaze, Resize & Visibility Controls
  // ═════════════════════════════════════════════════════════════════
  describe('Avatar Kinematics, Gaze & Window Controls', () => {
    it('forwards SET_LOCOMOTION, LOOK_AT, RESIZE, and VISIBILITY_CHANGE messages', () => {
      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge({
        width: 400,
        height: 700,
        modelPath: 'models/avatar.vrm',
      });
      bridge.initBridge(canvas);

      bridge.setLocomotionState('walk', 0.75);
      expect(MockWorker.lastMessage).toEqual({
        type: 'SET_LOCOMOTION',
        state: 'walk',
        motionWeight: 0.75,
      });

      bridge.lookAt(0.3, -0.15);
      expect(MockWorker.lastMessage).toEqual({
        type: 'LOOK_AT',
        yaw: 0.3,
        pitch: -0.15,
      });

      bridge.resize(800, 600, 2);
      expect(MockWorker.lastMessage).toEqual({
        type: 'RESIZE',
        width: 800,
        height: 600,
        dpr: 2,
      });

      bridge.setVisibility(false);
      expect(MockWorker.lastMessage).toEqual({
        type: 'VISIBILITY_CHANGE',
        visible: false,
      });
    });

    it('forwards SET_EXPRESSION with the emotion itself (not a random TRIGGER_MOTION)', () => {
      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge({
        width: 400,
        height: 700,
        modelPath: 'models/avatar.vrm',
      });
      bridge.initBridge(canvas);

      bridge.setExpression('sad');
      expect(MockWorker.lastMessage).toEqual({
        type: 'SET_EXPRESSION',
        emotion: 'sad',
        intensity: undefined,
        holdMs: undefined,
      });

      bridge.setExpression('angry', 0.5, 2000);
      expect(MockWorker.lastMessage).toEqual({
        type: 'SET_EXPRESSION',
        emotion: 'angry',
        intensity: 0.5,
        holdMs: 2000,
      });
    });

    it('forwards SET_RIM_STATE, SET_ECO_MODE, SET_SACCADES_ENABLED and TRIGGER_SACCADE to worker', () => {
      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge({
        width: 400,
        height: 700,
        modelPath: 'models/avatar.vrm',
      });
      bridge.initBridge(canvas);

      bridge.setRimState('listen');
      expect(MockWorker.lastMessage).toEqual({ type: 'SET_RIM_STATE', state: 'listen' });

      bridge.setRimState('think');
      expect(MockWorker.lastMessage).toEqual({ type: 'SET_RIM_STATE', state: 'think' });

      bridge.setEcoMode(true);
      expect(MockWorker.lastMessage).toEqual({ type: 'SET_ECO_MODE', eco: true });

      bridge.setEcoMode(true, 'freeze');
      expect(MockWorker.lastMessage).toEqual({
        type: 'SET_ECO_MODE',
        eco: true,
        demoteLevel: 'freeze',
      });

      bridge.setEcoMode(false, 'normal');
      expect(MockWorker.lastMessage).toEqual({
        type: 'SET_ECO_MODE',
        eco: false,
        demoteLevel: 'normal',
      });

      bridge.setSaccadesEnabled(false);
      expect(MockWorker.lastMessage).toEqual({ type: 'SET_SACCADES_ENABLED', enabled: false });

      bridge.triggerSaccade(0.5, -0.3);
      expect(MockWorker.lastMessage).toEqual({
        type: 'TRIGGER_SACCADE',
        targetYaw: 0.5,
        targetPitch: -0.3,
      });

      bridge.dispose();
    });

    it('replays non-default rim/eco/saccade state set before initBridge right after INIT', () => {
      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge({
        width: 400,
        height: 700,
      });

      bridge.setRimState('speak');
      bridge.setEcoMode(true, 'eco');
      bridge.setSaccadesEnabled(false);

      expect(bridge.initBridge(canvas)).toBe(true);

      const types = MockWorker.postedMessages.map((r) => r.message);
      expect(types).toContainEqual({ type: 'SET_RIM_STATE', state: 'speak' });
      expect(types).toContainEqual({ type: 'SET_ECO_MODE', eco: true, demoteLevel: 'eco' });
      expect(types).toContainEqual({ type: 'SET_SACCADES_ENABLED', enabled: false });

      bridge.dispose();
    });

    it('listens to document visibilitychange while worker is active and detaches on dispose', () => {
      const canvas = document.createElement('canvas');
      const removeListenerSpy = vi.spyOn(document, 'removeEventListener');
      const bridge = useAvatarWorkerBridge({
        width: 400,
        height: 700,
      });
      bridge.initBridge(canvas);
      const worker = MockWorker.instances[0];
      const postSpy = worker.postMessage as ReturnType<typeof vi.fn>;

      const hiddenSpy = vi.spyOn(document, 'hidden', 'get');
      hiddenSpy.mockReturnValue(true);
      document.dispatchEvent(new Event('visibilitychange'));
      expect(postSpy).toHaveBeenLastCalledWith({ type: 'VISIBILITY_CHANGE', visible: false });

      hiddenSpy.mockReturnValue(false);
      document.dispatchEvent(new Event('visibilitychange'));
      expect(postSpy).toHaveBeenLastCalledWith({ type: 'VISIBILITY_CHANGE', visible: true });

      bridge.dispose();
      expect(removeListenerSpy).toHaveBeenCalledWith('visibilitychange', expect.any(Function));
      const callsAfterDispose = postSpy.mock.calls.length;
      hiddenSpy.mockReturnValue(true);
      document.dispatchEvent(new Event('visibilitychange'));
      expect(postSpy.mock.calls.length).toBe(callsAfterDispose);
      hiddenSpy.mockRestore();
      removeListenerSpy.mockRestore();
    });
  });

  // ═════════════════════════════════════════════════════════════════
  // 7. Cleanup & Worker Termination on Unmount
  // ═════════════════════════════════════════════════════════════════
  describe('Disposal and Lifecycle Teardown', () => {
    it('posts DISPOSE message and terminates worker on dispose()', () => {
      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge({
        width: 400,
        height: 700,
        modelPath: 'models/avatar.vrm',
      });
      bridge.initBridge(canvas);
      const worker = MockWorker.instances[0];

      bridge.dispose();

      expect(MockWorker.lastMessage).toEqual({ type: 'DISPOSE' });
      expect(worker.terminate).toHaveBeenCalledTimes(1);
      expect(bridge.isWorkerActive.value).toBe(false);
      expect(bridge.isLoaded.value).toBe(false);
    });
  });

  // ═════════════════════════════════════════════════════════════════
  // 8. Worker Entry Resolution & Async onerror Rejection
  // ═════════════════════════════════════════════════════════════════
  describe('Worker Entry Resolution & Error Rejection', () => {
    it('passes explicit workerUrl or inline URL(avatarWorker.ts) with type module', () => {
      const canvas1 = document.createElement('canvas');
      const customUrl = new URL('http://localhost/custom-worker.js');
      const b1 = useAvatarWorkerBridge({ width: 400, height: 700, workerUrl: customUrl });
      expect(b1.initBridge(canvas1)).toBe(true);
      expect(MockWorker.instances[0].url).toBe(customUrl);
      expect(MockWorker.instances[0].options).toEqual({ type: 'module' });

      const canvas2 = document.createElement('canvas');
      const b2 = useAvatarWorkerBridge({ width: 400, height: 700 });
      expect(b2.initBridge(canvas2)).toBe(true);
      const defaultUrl = MockWorker.instances[1].url;
      expect(defaultUrl).toBeInstanceOf(URL);
      expect(String(defaultUrl)).toContain('avatarWorker.ts');
      expect(MockWorker.instances[1].options).toEqual({ type: 'module' });
    });

    it('rejects pending loadModel and invokes onError on worker.onerror (ErrorEvent & plain Event)', async () => {
      const onError = vi.fn();
      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge({
        width: 400,
        height: 700,
        modelPath: 'models/avatar.vrm',
        onError,
      });
      bridge.initBridge(canvas);
      const worker = MockWorker.instances[0];

      const loadPromise1 = bridge.loadModel('/models/vrm/Liva.vrm');
      expect(bridge.isLoading.value).toBe(true);
      worker.simulateError(new Error('Failed to fetch dynamically imported module'));

      await expect(loadPromise1).rejects.toThrow('Failed to fetch dynamically imported module');
      expect(bridge.isLoading.value).toBe(false);
      expect(bridge.error.value).toBe('Failed to fetch dynamically imported module');
      expect(onError).toHaveBeenCalledTimes(1);

      const loadPromise2 = bridge.loadModel('/models/vrm/Liva.vrm');
      expect(bridge.isLoading.value).toBe(true);
      worker.onerror?.(new Event('error') as ErrorEvent);

      await expect(loadPromise2).rejects.toThrow('Worker error');
      expect(bridge.isLoading.value).toBe(false);
      expect(bridge.error.value).toBe('Worker error');
      expect(onError).toHaveBeenCalledTimes(2);
      bridge.dispose();
    });
  });

  // ═════════════════════════════════════════════════════════════════
  //  LIVA_FOOT_PLANT Runtime Flag Propagation (D32)
  // ═════════════════════════════════════════════════════════════════
  describe('LIVA_FOOT_PLANT Worker Flag Propagation (D32)', () => {
    const globalFlags = globalThis as unknown as Record<string, unknown>;

    beforeEach(() => {
      delete globalFlags.LIVA_FOOT_PLANT;
    });

    afterEach(() => {
      delete globalFlags.LIVA_FOOT_PLANT;
    });

    it('keeps foot-plant ON by default when LIVA_FOOT_PLANT is undefined and pushes false when set before init', () => {
      expect(readFootPlantFlag()).toBe(true);

      const canvasDefault = document.createElement('canvas');
      const bDefault = useAvatarWorkerBridge({ width: 400, height: 700 });
      expect(bDefault.initBridge(canvasDefault)).toBe(true);
      const wDefault = MockWorker.instances[0];
      expect(wDefault.postMessage).toHaveBeenCalledTimes(1);
      expect((wDefault.postMessage as ReturnType<typeof vi.fn>).mock.calls[0][0].type).toBe('INIT');
      bDefault.dispose();

      // Đặt LIVA_FOOT_PLANT = false trước khi khởi tạo worker -> đẩy SET_FOOT_PLANT { enabled: false } ngay sau INIT
      globalFlags.LIVA_FOOT_PLANT = false;
      expect(readFootPlantFlag()).toBe(false);
      const canvasOff = document.createElement('canvas');
      const bOff = useAvatarWorkerBridge({ width: 400, height: 700 });
      expect(bOff.initBridge(canvasOff)).toBe(true);
      const wOff = MockWorker.instances[1];
      expect(wOff.postMessage).toHaveBeenCalledWith({ type: 'SET_FOOT_PLANT', enabled: false });
      bOff.dispose();

      // Đặt tường minh LIVA_FOOT_PLANT = true trước khi khởi tạo -> đẩy SET_FOOT_PLANT { enabled: true }
      globalFlags.LIVA_FOOT_PLANT = true;
      const canvasOn = document.createElement('canvas');
      const bOn = useAvatarWorkerBridge({ width: 400, height: 700 });
      expect(bOn.initBridge(canvasOn)).toBe(true);
      const wOn = MockWorker.instances[2];
      expect(wOn.postMessage).toHaveBeenCalledWith({ type: 'SET_FOOT_PLANT', enabled: true });
      bOn.dispose();
    });

    it('propagates runtime globalThis.LIVA_FOOT_PLANT toggles immediately, deduplicates, and cleans up on dispose', () => {
      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge({ width: 400, height: 700 });
      expect(bridge.initBridge(canvas)).toBe(true);
      const worker = MockWorker.instances[0];
      const postSpy = worker.postMessage as ReturnType<typeof vi.fn>;
      postSpy.mockClear();

      // Đổi qua console: LIVA_FOOT_PLANT = false -> gửi đúng 1 gói SET_FOOT_PLANT(false)
      globalFlags.LIVA_FOOT_PLANT = false;
      expect(postSpy).toHaveBeenCalledTimes(1);
      expect(postSpy).toHaveBeenLastCalledWith({ type: 'SET_FOOT_PLANT', enabled: false });

      // Gán lặp cùng giá trị false -> không gửi trùng
      globalFlags.LIVA_FOOT_PLANT = false;
      expect(postSpy).toHaveBeenCalledTimes(1);

      // Bật lại bằng true -> gửi SET_FOOT_PLANT(true)
      globalFlags.LIVA_FOOT_PLANT = true;
      expect(postSpy).toHaveBeenCalledTimes(2);
      expect(postSpy).toHaveBeenLastCalledWith({ type: 'SET_FOOT_PLANT', enabled: true });

      // Đổi qua API setFootPlantEnabled(false) -> cập nhật globalThis & gửi đúng 1 gói
      bridge.setFootPlantEnabled(false);
      expect(globalFlags.LIVA_FOOT_PLANT).toBe(false);
      expect(postSpy).toHaveBeenCalledTimes(3);
      expect(postSpy).toHaveBeenLastCalledWith({ type: 'SET_FOOT_PLANT', enabled: false });

      // Dispose xong -> đổi LIVA_FOOT_PLANT không còn gửi vào worker đã huỷ
      bridge.dispose();
      postSpy.mockClear();
      globalFlags.LIVA_FOOT_PLANT = true;
      expect(postSpy).not.toHaveBeenCalled();
    });

    it('falls back cleanly when LIVA_FOOT_PLANT is deleted mid-session and syncs on next bridge frame', () => {
      const rafCallbacks: FrameRequestCallback[] = [];
      const rafSpy = vi.spyOn(globalThis, 'requestAnimationFrame').mockImplementation((cb) => {
        rafCallbacks.push(cb);
        return rafCallbacks.length;
      });
      const cancelSpy = vi.spyOn(globalThis, 'cancelAnimationFrame').mockImplementation(() => {});

      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge({ width: 400, height: 700 });
      expect(bridge.initBridge(canvas)).toBe(true);
      const worker = MockWorker.instances[0];
      const postSpy = worker.postMessage as ReturnType<typeof vi.fn>;
      bridge.setFrameUpdate(vi.fn());

      globalFlags.LIVA_FOOT_PLANT = false;
      expect(postSpy).toHaveBeenLastCalledWith({ type: 'SET_FOOT_PLANT', enabled: false });

      // Xoá hẳn property trên globalThis (trở về mặc định undefined = BẬT) -> đồng bộ ở khung tiếp theo
      delete globalFlags.LIVA_FOOT_PLANT;
      postSpy.mockClear();
      const cb = rafCallbacks.shift();
      cb?.(16);
      expect(postSpy).toHaveBeenCalledWith({ type: 'SET_FOOT_PLANT', enabled: true });

      bridge.dispose();
      rafSpy.mockRestore();
      cancelSpy.mockRestore();
    });
  });

  // ═════════════════════════════════════════════════════════════════
  //  LIVA_ECO_MODE & LIVA_AVATAR_DEMOTE_LEVEL Propagation (D33)
  // ═════════════════════════════════════════════════════════════════
  describe('LIVA_ECO_MODE & LIVA_AVATAR_DEMOTE_LEVEL Worker Propagation (D33)', () => {
    const globalFlags = globalThis as unknown as Record<string, unknown>;

    beforeEach(() => {
      delete globalFlags.LIVA_ECO_MODE;
      delete globalFlags.LIVA_AVATAR_DEMOTE_LEVEL;
    });

    afterEach(() => {
      delete globalFlags.LIVA_ECO_MODE;
      delete globalFlags.LIVA_AVATAR_DEMOTE_LEVEL;
    });

    it('keeps default normal/eco=false without extra packet and pushes SET_ECO_MODE when pre-set before init', () => {
      expect(readEcoModeState()).toEqual({ eco: false, demoteLevel: 'normal' });

      const cDefault = document.createElement('canvas');
      const bDefault = useAvatarWorkerBridge({ width: 400, height: 700 });
      expect(bDefault.initBridge(cDefault)).toBe(true);
      const wDefault = MockWorker.instances[0];
      expect(wDefault.postMessage).toHaveBeenCalledTimes(1);
      expect((wDefault.postMessage as ReturnType<typeof vi.fn>).mock.calls[0][0].type).toBe('INIT');
      bDefault.dispose();

      // Pre-set freeze trước khi init -> đẩy ngay SET_ECO_MODE { eco: true, demoteLevel: 'freeze' }
      globalFlags.LIVA_ECO_MODE = true;
      globalFlags.LIVA_AVATAR_DEMOTE_LEVEL = 'freeze';
      expect(readEcoModeState()).toEqual({ eco: true, demoteLevel: 'freeze' });
      const cFreeze = document.createElement('canvas');
      const bFreeze = useAvatarWorkerBridge({ width: 400, height: 700 });
      expect(bFreeze.initBridge(cFreeze)).toBe(true);
      const wFreeze = MockWorker.instances[1];
      expect(wFreeze.postMessage).toHaveBeenCalledWith({
        type: 'SET_ECO_MODE',
        eco: true,
        demoteLevel: 'freeze',
      });
      bFreeze.dispose();
    });

    it('forwards eco_mode_changed, avatar_demote (eco/freeze/preempted), and avatar_restore (normal) to worker', () => {
      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge({ width: 400, height: 700 });
      expect(bridge.initBridge(canvas)).toBe(true);
      const worker = MockWorker.instances[0];
      const postSpy = worker.postMessage as ReturnType<typeof vi.fn>;
      postSpy.mockClear();

      // 1. eco_mode_changed: enabled = true
      globalFlags.LIVA_ECO_MODE = true;
      expect(postSpy).toHaveBeenLastCalledWith({
        type: 'SET_ECO_MODE',
        eco: true,
        demoteLevel: 'normal',
      });

      // 2. avatar_demote -> eco -> freeze -> preempted (đúng cặp cờ WidgetApp.vue:496-508)
      globalFlags.LIVA_AVATAR_DEMOTE_LEVEL = 'eco';
      expect(postSpy).toHaveBeenLastCalledWith({
        type: 'SET_ECO_MODE',
        eco: true,
        demoteLevel: 'eco',
      });

      globalFlags.LIVA_AVATAR_DEMOTE_LEVEL = 'freeze';
      expect(postSpy).toHaveBeenLastCalledWith({
        type: 'SET_ECO_MODE',
        eco: true,
        demoteLevel: 'freeze',
      });

      // Gán lặp cùng trạng thái -> khử trùng lặp
      const countAtFreeze = postSpy.mock.calls.length;
      globalFlags.LIVA_ECO_MODE = true;
      globalFlags.LIVA_AVATAR_DEMOTE_LEVEL = 'freeze';
      expect(postSpy).toHaveBeenCalledTimes(countAtFreeze);

      globalFlags.LIVA_AVATAR_DEMOTE_LEVEL = 'preempted';
      expect(postSpy).toHaveBeenLastCalledWith({
        type: 'SET_ECO_MODE',
        eco: true,
        demoteLevel: 'preempted',
      });

      // 3. avatar_restore -> LIVA_ECO_MODE = false; LIVA_AVATAR_DEMOTE_LEVEL = 'normal'
      globalFlags.LIVA_ECO_MODE = false;
      globalFlags.LIVA_AVATAR_DEMOTE_LEVEL = 'normal';
      expect(postSpy).toHaveBeenLastCalledWith({
        type: 'SET_ECO_MODE',
        eco: false,
        demoteLevel: 'normal',
      });

      // 4. Đặt trực tiếp freeze mà không động LIVA_ECO_MODE rồi quay về normal
      postSpy.mockClear();
      globalFlags.LIVA_AVATAR_DEMOTE_LEVEL = 'freeze';
      expect(postSpy).toHaveBeenLastCalledWith({
        type: 'SET_ECO_MODE',
        eco: true,
        demoteLevel: 'freeze',
      });
      globalFlags.LIVA_AVATAR_DEMOTE_LEVEL = 'normal';
      expect(postSpy).toHaveBeenLastCalledWith({
        type: 'SET_ECO_MODE',
        eco: false,
        demoteLevel: 'normal',
      });

      // 5. Giá trị lạ trên LIVA_AVATAR_DEMOTE_LEVEL rơi về 'normal' và API setEcoMode hoạt động
      globalFlags.LIVA_AVATAR_DEMOTE_LEVEL = 'invalid-level';
      expect(readEcoModeState()).toEqual({ eco: false, demoteLevel: 'normal' });
      bridge.setEcoMode(true, 'eco');
      expect(postSpy).toHaveBeenLastCalledWith({
        type: 'SET_ECO_MODE',
        eco: true,
        demoteLevel: 'eco',
      });

      // 6. Dispose xong -> đổi cờ không gửi thêm gói
      bridge.dispose();
      postSpy.mockClear();
      globalFlags.LIVA_ECO_MODE = false;
      globalFlags.LIVA_AVATAR_DEMOTE_LEVEL = 'normal';
      expect(postSpy).not.toHaveBeenCalled();
    });

    it('resyncs eco/demote state in bridgeLoop if globals are deleted mid-session', () => {
      const rafCallbacks: FrameRequestCallback[] = [];
      const rafSpy = vi.spyOn(globalThis, 'requestAnimationFrame').mockImplementation((cb) => {
        rafCallbacks.push(cb);
        return rafCallbacks.length;
      });
      const cancelSpy = vi.spyOn(globalThis, 'cancelAnimationFrame').mockImplementation(() => {});

      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge({ width: 400, height: 700 });
      expect(bridge.initBridge(canvas)).toBe(true);
      const worker = MockWorker.instances[0];
      const postSpy = worker.postMessage as ReturnType<typeof vi.fn>;
      bridge.setFrameUpdate(vi.fn());

      globalFlags.LIVA_ECO_MODE = true;
      globalFlags.LIVA_AVATAR_DEMOTE_LEVEL = 'freeze';
      expect(postSpy).toHaveBeenLastCalledWith({
        type: 'SET_ECO_MODE',
        eco: true,
        demoteLevel: 'freeze',
      });

      delete globalFlags.LIVA_ECO_MODE;
      delete globalFlags.LIVA_AVATAR_DEMOTE_LEVEL;
      postSpy.mockClear();
      const cb = rafCallbacks.shift();
      cb?.(16);
      expect(postSpy).toHaveBeenCalledWith({
        type: 'SET_ECO_MODE',
        eco: false,
        demoteLevel: 'normal',
      });

      bridge.dispose();
      rafSpy.mockRestore();
      cancelSpy.mockRestore();
    });
  });

  // ═════════════════════════════════════════════════════════════════
  // 9. U33 — Worker-owned Locomotion Intents & SCREEN_POSITION Sync
  // ═════════════════════════════════════════════════════════════════
  describe('U33 Worker Locomotion Intents', () => {
    it('gửi đủ 5 lệnh ý định LOCOMOTION_* và đồng bộ SCREEN_POSITION trả về từ worker', () => {
      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge({ width: 1280, height: 720 });
      bridge.initBridge(canvas);
      const worker = MockWorker.instances[0];
      const postSpy = worker.postMessage as ReturnType<typeof vi.fn>;
      postSpy.mockClear();

      bridge.locomotionTeleport(0.2, 0.95);
      expect(postSpy).toHaveBeenLastCalledWith({ type: 'LOCOMOTION_TELEPORT', x: 0.2, y: 0.95 });

      bridge.locomotionMoveTo(0.8, 1.0, { run: true });
      expect(postSpy).toHaveBeenLastCalledWith({
        type: 'LOCOMOTION_MOVE_TO',
        x: 0.8,
        y: 1.0,
        run: true,
      });

      bridge.locomotionJump();
      expect(postSpy).toHaveBeenLastCalledWith({ type: 'LOCOMOTION_JUMP' });

      bridge.locomotionStop();
      expect(postSpy).toHaveBeenLastCalledWith({ type: 'LOCOMOTION_STOP' });

      bridge.locomotionSetWander(true);
      expect(postSpy).toHaveBeenLastCalledWith({ type: 'LOCOMOTION_SET_WANDER', enabled: true });

      const onSnap = vi.fn();
      bridge.onLocomotionSnapshot(onSnap);
      worker.simulateMessage({
        type: 'SCREEN_POSITION',
        x: 0.64,
        y: 1.0,
        state: 'walk',
        facing: 1,
        airborne: false,
        speed: 0.085,
        motion: 1,
        stepDistance: 0.0007,
      });

      expect(onSnap).toHaveBeenCalledTimes(1);
      expect(bridge.getScreenPosition()).toEqual({ x: 0.64, y: 1.0 });
      expect(bridge.getLocomotionSnapshot()).toMatchObject({
        x: 0.64,
        y: 1.0,
        state: 'walk',
        speed: 0.085,
      });

      bridge.dispose();
      expect(bridge.getLocomotionSnapshot()).toBeNull();
    });

    it('D56 H5: gọi setScale(0.6) trước initBridge vẫn đồng bộ SET_SCALE ngay sau INIT cho Worker', () => {
      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge({
        width: 960,
        height: 540,
        modelPath: 'models/avatar.vrm',
      });

      // Mô phỏng đúng thứ tự VRMEngine.vue: watch(avatarScale, { immediate: true }) chạy trước initEngine()
      bridge.setScale(0.6);
      expect(bridge.initBridge(canvas)).toBe(true);

      const types = MockWorker.postedMessages.map((entry) => entry.message);
      const initIdx = types.findIndex((m) => m.type === 'INIT');
      const scaleIdx = types.findIndex((m) => m.type === 'SET_SCALE' && m.scale === 0.6);
      expect(initIdx).toBeGreaterThanOrEqual(0);
      expect(scaleIdx).toBeGreaterThan(initIdx);

      bridge.dispose();
    });

    it('D56 H5: không gửi SET_SCALE dư thừa trong initBridge nếu scale vẫn ở mặc định 0.45', () => {
      const canvas = document.createElement('canvas');
      const bridge = useAvatarWorkerBridge({
        width: 960,
        height: 540,
        modelPath: 'models/avatar.vrm',
      });

      expect(bridge.initBridge(canvas)).toBe(true);
      const scaleMsgs = MockWorker.postedMessages.filter((entry) => entry.message.type === 'SET_SCALE');
      expect(scaleMsgs).toHaveLength(0);

      bridge.dispose();
    });
  });
});
