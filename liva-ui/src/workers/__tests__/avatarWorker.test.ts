import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import type { AvatarWorkerInbound, AvatarWorkerOutbound } from '../avatarWorker';
import { DANGLE_EXPRESSION_WEIGHTS } from '../../utils/avatarDangle';

interface MockExpressionManager {
  values: Record<string, number>;
  setValue: ReturnType<typeof vi.fn>;
  getValue: ReturnType<typeof vi.fn>;
  getExpression?: ReturnType<typeof vi.fn>;
}

interface MockBoneNode {
  rotation: { x: number; y: number; z: number };
  getWorldPosition?: (target: { set: (x: number, y: number, z: number) => void }) => void;
}

interface MockVrmInstance {
  scene: {
    name: string;
    traverse: (cb: (obj: unknown) => void) => void;
    parent: { remove: (obj: unknown) => void } | null;
    updateMatrixWorld: () => void;
  };
  humanoid: {
    getNormalizedBoneNode: (name: string) => MockBoneNode | null;
  };
  expressionManager: MockExpressionManager;
  lookAt: {
    target: unknown;
    applier: {
      applyYawPitch: ReturnType<typeof vi.fn>;
    };
  };
  update: ReturnType<typeof vi.fn>;
}

interface MockWorkerScope {
  postMessage: ReturnType<typeof vi.fn>;
  close: ReturnType<typeof vi.fn>;
  onmessage: ((e: MessageEvent<AvatarWorkerInbound>) => Promise<void>) | null;
}

const mockPostMessage = vi.fn<(msg: AvatarWorkerOutbound) => void>();
const mockClose = vi.fn<() => void>();
const mockRendererDispose = vi.fn<() => void>();
const mockRendererForceContextLoss = vi.fn<() => void>();
const mockRendererRender = vi.fn<() => void>();
const mockRendererSetClearColor = vi.fn<() => void>();
const mockRendererSetPixelRatio = vi.fn<() => void>();
const mockRendererSetSize = vi.fn<() => void>();
let mockRendererShouldThrow = false;
let lastWebGLRendererParams: Record<string, unknown> | undefined;

let mockDeltaQueue: number[] = [0.016];
let mockLoadBehavior: 'ok' | 'no-vrm' | 'error' = 'ok';
const mockLoadMixamoAnimationSet = vi.fn();

const mockAnimApi = {
  update: vi.fn(),
  registerClip: vi.fn(),
  setState: vi.fn(),
  getState: vi.fn<() => string>(() => 'idle'),
  setMotionWeight: vi.fn(),
  updateLocomotionStep: vi.fn(),
  setStrideScale: vi.fn(),
  getMotionWeight: vi.fn<() => number>(() => 0),
  getStridePhase: vi.fn<() => number>(() => 0.5),
  setThinking: vi.fn(),
  getThinkingWeight: vi.fn<() => number>(() => 0),
  isUpperBodyDrivenByClip: vi.fn<() => boolean>(() => false),
  playGesture: vi.fn(),
  setInspecting: vi.fn(),
  reset: vi.fn(),
};

let latestVrm: MockVrmInstance | null = null;
let mockFootWorldY: number | null = null;
let mockSupportedExpressions: string[] | null = null;

function createMockVrm(): MockVrmInstance {
  const values: Record<string, number> = {};
  const supportedSet = mockSupportedExpressions ? new Set(mockSupportedExpressions) : null;
  const bones: Record<string, MockBoneNode> = {
    spine: { rotation: { x: 0, y: 0, z: 0 } },
    chest: { rotation: { x: 0, y: 0, z: 0 } },
    upperChest: { rotation: { x: 0, y: 0, z: 0 } },
    leftShoulder: { rotation: { x: 0, y: 0, z: 0 } },
    rightShoulder: { rotation: { x: 0, y: 0, z: 0 } },
    neck: { rotation: { x: 0, y: 0, z: 0 } },
    head: { rotation: { x: 0, y: 0, z: 0 } },
  };
  if (mockFootWorldY !== null) {
    const footY = mockFootWorldY;
    bones.leftFoot = {
      rotation: { x: 0, y: 0, z: 0 },
      getWorldPosition: (out) => out.set(-0.12, footY, 0),
    };
    bones.rightFoot = {
      rotation: { x: 0, y: 0, z: 0 },
      getWorldPosition: (out) => out.set(0.12, footY, 0),
    };
  }
  const meshChild = {
    geometry: { dispose: vi.fn() },
    material: {
      dispose: vi.fn(),
      map: { isTexture: true, dispose: vi.fn() },
    },
    skeleton: { dispose: vi.fn() },
  };
  return {
    scene: {
      name: 'mock-vrm-scene',
      parent: null,
      updateMatrixWorld: vi.fn(),
      traverse: (cb: (obj: unknown) => void) => {
        cb(meshChild);
      },
    },
    humanoid: {
      getNormalizedBoneNode: (name: string) => bones[name] ?? null,
    },
    expressionManager: {
      values,
      setValue: vi.fn((name: string, val: number) => {
        values[name] = val;
      }),
      getValue: vi.fn((name: string) => values[name] ?? 0),
      ...(supportedSet
        ? { getExpression: vi.fn((name: string) => (supportedSet.has(name) ? { name } : null)) }
        : {}),
    },
    lookAt: {
      target: { name: 'old-target' },
      applier: {
        applyYawPitch: vi.fn(),
      },
    },
    update: vi.fn(),
  };
}

vi.mock('three', async () => {
  const actual = await vi.importActual<typeof import('three')>('three');

  class MockWebGLRenderer {
    info = { render: { calls: 7 } };
    setClearColor = mockRendererSetClearColor;
    setPixelRatio = mockRendererSetPixelRatio;
    setSize = mockRendererSetSize;
    render = mockRendererRender;
    dispose = mockRendererDispose;
    forceContextLoss = mockRendererForceContextLoss;

    constructor(params?: Record<string, unknown>) {
      if (mockRendererShouldThrow) {
        throw new Error('WebGL unavailable');
      }
      lastWebGLRendererParams = params;
    }
  }

  class MockClock {
    getDelta() {
      if (mockDeltaQueue.length > 1) {
        return mockDeltaQueue.shift() ?? 0.016;
      }
      return mockDeltaQueue[0] ?? 0.016;
    }
  }

  class MockBox3 {
    min = { x: -0.5, y: 0, z: -0.3 };
    max = { x: 0.5, y: 1.6, z: 0.3 };
    setFromObject() {
      return this;
    }
  }

  return {
    ...actual,
    WebGLRenderer: MockWebGLRenderer,
    Clock: MockClock,
    Box3: MockBox3,
  };
});

vi.mock('three/examples/jsm/loaders/GLTFLoader.js', () => {
  class MockGLTFLoader {
    register = vi.fn((cb: (parser: unknown) => unknown) => {
      cb({});
    });
    load(
      _url: string,
      onLoad: (gltf: { scene: unknown; userData: Record<string, unknown> }) => void,
      onProgress?: (ev: { loaded: number; total: number }) => void,
      onError?: (err: unknown) => void
    ) {
      onProgress?.({ loaded: 50, total: 100 });
      if (mockLoadBehavior === 'error') {
        onError?.(new Error('Network load error'));
        return;
      }
      if (mockLoadBehavior === 'no-vrm') {
        onLoad({ scene: {}, userData: {} });
        return;
      }
      const vrmInstance = createMockVrm();
      latestVrm = vrmInstance;
      onLoad({
        scene: vrmInstance.scene,
        userData: { vrm: vrmInstance },
      });
    }
  }
  return { GLTFLoader: MockGLTFLoader };
});

vi.mock('@pixiv/three-vrm', () => ({
  VRMLoaderPlugin: class MockVRMLoaderPlugin {},
  VRMUtils: {
    removeUnnecessaryVertices: vi.fn(),
    combineSkeletons: vi.fn(),
    rotateVRM0: vi.fn(),
  },
}));

vi.mock('../../composables/useAvatarAnimation', async () => {
  const actual = await vi.importActual<typeof import('../../composables/useAvatarAnimation')>(
    '../../composables/useAvatarAnimation'
  );
  return {
    ...actual,
    useAvatarAnimation: () => mockAnimApi,
  };
});

vi.mock('../../composables/mixamoClipLoader', () => ({
  loadMixamoAnimationSet: (...args: unknown[]) => mockLoadMixamoAnimationSet(...args),
}));

async function dispatchWorkerMessage(msg: AvatarWorkerInbound): Promise<void> {
  const scope = globalThis.self as unknown as MockWorkerScope;
  if (!scope.onmessage) {
    throw new Error('workerScope.onmessage chưa được đăng ký');
  }
  await scope.onmessage({ data: msg } as MessageEvent<AvatarWorkerInbound>);
}

describe('avatarWorker.ts', () => {
  let rafQueue: Array<(t: number) => void> = [];
  let nowMs = 1000;
  let workerMod: typeof import('../avatarWorker');

  beforeEach(async () => {
    vi.resetModules();
    vi.clearAllMocks();
    rafQueue = [];
    nowMs = 1000;
    mockDeltaQueue = [0.016];
    mockLoadBehavior = 'ok';
    mockRendererShouldThrow = false;
    lastWebGLRendererParams = undefined;
    latestVrm = null;
    mockSupportedExpressions = null;
    mockAnimApi.update.mockReset();
    mockAnimApi.getState.mockReturnValue('idle');
    mockAnimApi.getMotionWeight.mockReturnValue(0);
    mockAnimApi.getThinkingWeight.mockReturnValue(0);
    mockAnimApi.isUpperBodyDrivenByClip.mockReturnValue(false);

    vi.spyOn(Math, 'random').mockReturnValue(0.1);
    vi.spyOn(performance, 'now').mockImplementation(() => nowMs);

    vi.stubGlobal('requestAnimationFrame', (cb: (t: number) => void) => {
      rafQueue.push(cb);
      return rafQueue.length;
    });
    vi.stubGlobal('cancelAnimationFrame', vi.fn());

    class MockOffscreenCanvas {
      width: number;
      height: number;
      constructor(w: number, h: number) {
        this.width = w;
        this.height = h;
      }
      getContext() {
        return {
          createRadialGradient: () => ({ addColorStop: vi.fn() }),
          fillStyle: '',
          fillRect: vi.fn(),
        };
      }
    }
    vi.stubGlobal('OffscreenCanvas', MockOffscreenCanvas);

    const scope = globalThis.self as unknown as MockWorkerScope;
    scope.postMessage = mockPostMessage;
    scope.close = mockClose;
    scope.onmessage = null;

    workerMod = await import('../avatarWorker');
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it('tính toán hàm thuần OpenSimplex, phép chiếu và deepDispose chính xác', () => {
    const permA = workerMod.buildPerm(42);
    const permB = workerMod.buildPerm(42);
    const permC = workerMod.buildPerm(99);
    expect(permA).toHaveLength(256);
    expect(Array.from(permA)).toEqual(Array.from(permB));
    expect(Array.from(permA)).not.toEqual(Array.from(permC));

    expect(Number.isFinite(workerMod.extrapolate(1, 2, 0.25, -0.4))).toBe(true);

    const n1 = workerMod.simplex2D(0.15, 0.25);
    const n2 = workerMod.simplex2D(0.85, 0.75);
    expect(Number.isFinite(n1)).toBe(true);
    expect(Number.isFinite(n2)).toBe(true);
    expect(workerMod.simplex2D(0.15, 0.25)).toBe(n1);

    const viewBeforeInit = workerMod.getViewSize();
    expect(viewBeforeInit.height).toBe(0);

    workerMod.applyScreenPosition();
    expect(workerMod.computeScreenBounds()).toBeNull();

    const texDispose = vi.fn();
    const geomDispose = vi.fn();
    const matDispose = vi.fn();
    const skelDispose = vi.fn();
    const fakeRoot = {
      traverse: (cb: (obj: unknown) => void) => {
        cb({
          geometry: { dispose: geomDispose },
          material: [{ dispose: matDispose, map: { isTexture: true, dispose: texDispose } }],
          skeleton: { dispose: skelDispose },
        });
      },
    };
    workerMod.deepDispose(fakeRoot as unknown as import('three').Object3D);
    expect(geomDispose).toHaveBeenCalledOnce();
    expect(matDispose).toHaveBeenCalledOnce();
    expect(texDispose).toHaveBeenCalledOnce();
    expect(skelDispose).toHaveBeenCalledOnce();
  });

  it('xử lý INIT (không model, có model, lỗi WebGL), LOAD_MODEL và LOAD_ANIMATIONS', async () => {
    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 800,
      height: 600,
      dpr: 2,
    });
    const viewAfterInit = workerMod.getViewSize();
    expect(viewAfterInit.height).toBeGreaterThan(0);
    expect(viewAfterInit.width).toBeCloseTo(viewAfterInit.height * (800 / 600), 5);
    expect(mockPostMessage).toHaveBeenCalledWith({
      type: 'READY',
      format: 'vrm',
      hasClips: false,
    });
    expect(rafQueue.length).toBeGreaterThan(0);

    // LOAD_ANIMATIONS khi chưa có VRM
    await dispatchWorkerMessage({ type: 'LOAD_ANIMATIONS', paths: { idle: '/idle.fbx' } });
    expect(mockPostMessage).toHaveBeenCalledWith({
      type: 'ANIMATIONS_LOADED',
      loaded: [],
      failures: { idle: 'VRM model not loaded yet' },
    });

    // LOAD_MODEL thành công rồi nạp lại để phủ nhánh deepDispose VRM cũ
    await dispatchWorkerMessage({ type: 'LOAD_MODEL', modelPath: '/models/lyra.vrm' });
    expect(mockPostMessage).toHaveBeenCalledWith({ type: 'LOAD_PROGRESS', progress: 50 });
    expect(mockPostMessage).toHaveBeenCalledWith({
      type: 'MODEL_LOADED',
      format: 'vrm',
      hasClips: false,
    });
    const bounds = workerMod.computeScreenBounds();
    expect(bounds).not.toBeNull();
    expect(bounds?.width).toBeGreaterThan(0);

    await dispatchWorkerMessage({ type: 'LOAD_MODEL', modelPath: '/models/lyra2.vrm' });

    // LOAD_ANIMATIONS thành công và lỗi
    mockLoadMixamoAnimationSet.mockResolvedValueOnce({
      clips: { idle: { name: 'idle' }, walk: { name: 'walk' } },
      failures: {},
    });
    await dispatchWorkerMessage({
      type: 'LOAD_ANIMATIONS',
      paths: { idle: '/idle.fbx', walk: '/walk.fbx' },
    });
    expect(mockAnimApi.registerClip).toHaveBeenCalledTimes(2);
    expect(mockPostMessage).toHaveBeenCalledWith({
      type: 'ANIMATIONS_LOADED',
      loaded: ['idle', 'walk'],
      failures: {},
    });

    mockLoadMixamoAnimationSet.mockRejectedValueOnce(new Error('bad fbx'));
    await dispatchWorkerMessage({ type: 'LOAD_ANIMATIONS', paths: { idle: '/bad.fbx' } });
    expect(mockPostMessage).toHaveBeenCalledWith({
      type: 'ANIMATIONS_LOADED',
      loaded: [],
      failures: { idle: 'bad fbx' },
    });

    // LOAD_MODEL lỗi thiếu vrm & lỗi mạng
    mockLoadBehavior = 'no-vrm';
    await dispatchWorkerMessage({ type: 'LOAD_MODEL', modelPath: '/missing.vrm' });
    expect(mockPostMessage).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'ERROR', message: expect.stringContaining('GLTF missing VRM') })
    );

    mockLoadBehavior = 'error';
    await dispatchWorkerMessage({ type: 'LOAD_MODEL', modelPath: '/err.vrm' });
    expect(mockPostMessage).toHaveBeenCalledWith(
      expect.objectContaining({
        type: 'ERROR',
        message: expect.stringContaining('Failed to load VRM'),
      })
    );

    // INIT lỗi khi tạo renderer
    mockRendererShouldThrow = true;
    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 400,
      height: 400,
      dpr: 1,
    });
    expect(mockPostMessage).toHaveBeenCalledWith(
      expect.objectContaining({
        type: 'ERROR',
        message: 'Worker INIT failed: WebGL unavailable',
      })
    );
  });

  it('xử lý mọi thông điệp điều khiển, biểu cảm, timeline âm thanh và DISPOSE', async () => {
    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 400,
      height: 700,
      dpr: 1,
      modelPath: '/models/lyra.vrm',
    });
    expect(latestVrm).not.toBeNull();

    await dispatchWorkerMessage({ type: 'RESIZE', width: 0, height: 100, dpr: 1 });
    await dispatchWorkerMessage({ type: 'RESIZE', width: 640, height: 480, dpr: 2 });
    expect(mockRendererSetSize).toHaveBeenCalledWith(640, 480, false);

    await dispatchWorkerMessage({ type: 'VISIBILITY_CHANGE', visible: false });
    await dispatchWorkerMessage({ type: 'VISIBILITY_CHANGE', visible: true });
    await dispatchWorkerMessage({ type: 'SET_ECO_MODE', eco: true, demoteLevel: 'eco' });
    await dispatchWorkerMessage({ type: 'SET_ECO_MODE', eco: false, demoteLevel: 'normal' });

    await dispatchWorkerMessage({ type: 'SET_LOCOMOTION', state: 'walk', motionWeight: 0.7 });
    expect(mockAnimApi.setState).toHaveBeenCalledWith('walk');
    expect(mockAnimApi.setMotionWeight).toHaveBeenCalledWith(0.7);

    await dispatchWorkerMessage({ type: 'SET_SCREEN_POS', nx: 0.3, ny: 0.8 });
    await dispatchWorkerMessage({ type: 'SET_SCREEN_POSITION', nx: 2, ny: -1 });
    await dispatchWorkerMessage({ type: 'SET_SCALE', scale: 1.2 });
    await dispatchWorkerMessage({ type: 'SET_FACING', direction: 1, turned: true });
    await dispatchWorkerMessage({ type: 'SET_FACING', direction: -1, turned: false });
    await dispatchWorkerMessage({ type: 'LOOK_AT', yaw: 12, pitch: -5 });
    await dispatchWorkerMessage({ type: 'LOOK_AT_SCREEN_POINT', nx: 0.9, ny: 0.2 });
    await dispatchWorkerMessage({
      type: 'LOOK_AT_SCREEN_POINT',
      nx: 0.2,
      ny: 0.9,
      windowOffset: { x: 0.1, y: 0.1 },
    });

    await dispatchWorkerMessage({ type: 'SET_DANGLE', active: true, velocityX: 120 });
    expect(latestVrm?.expressionManager.values.surprised).toBe(DANGLE_EXPRESSION_WEIGHTS.surprised);
    mockAnimApi.getState.mockReturnValue('dangle');
    await dispatchWorkerMessage({ type: 'SET_DANGLE', active: false });
    expect(latestVrm?.expressionManager.values.surprised).toBe(0);

    await dispatchWorkerMessage({ type: 'SET_THINKING', active: true });
    expect(mockAnimApi.setThinking).toHaveBeenCalledWith(true);
    await dispatchWorkerMessage({ type: 'PLAY_GESTURE', name: 'wave' });
    expect(mockAnimApi.playGesture).toHaveBeenCalledWith('wave');
    await dispatchWorkerMessage({ type: 'SET_INSPECTING', active: true });
    expect(mockAnimApi.setInspecting).toHaveBeenCalledWith(true);
    await dispatchWorkerMessage({ type: 'SET_EXPRESSION', emotion: 'happy', intensity: 0.6 });
    // EmotionLayer: không đặt ngay khi nhận tin — lên dần theo từng frame render.
    expect(latestVrm?.expressionManager.values.happy ?? 0).toBe(0);
    mockDeltaQueue = [0.1];
    for (let step = 1; step <= 8; step++) {
      const cb = rafQueue.shift();
      if (!cb) break;
      nowMs += 120;
      cb(nowMs);
    }
    expect(latestVrm?.expressionManager.values.happy).toBeCloseTo(0.6, 3);

    await dispatchWorkerMessage({
      type: 'SET_FACE_TRACKING_ACTIVE',
      active: true,
    });
    await dispatchWorkerMessage({
      type: 'UPDATE_EXPRESSIONS',
      expressions: {
        happy: 0.8,
        sad: 0,
        surprised: 0.6,
        angry: 0.5,
        blink: 0.9,
        blinkLeft: 0.9,
        blinkRight: 0.9,
        browUpLeft: 0,
        browUpRight: 0,
        mouthOpen: 0.7,
      },
    });
    expect(latestVrm?.expressionManager.values.blink).toBe(0.9);
    await dispatchWorkerMessage({
      type: 'UPDATE_EXPRESSIONS',
      expressions: {
        happy: 0.05,
        sad: 0,
        surprised: 0.05,
        angry: 0.05,
        blink: 0,
        blinkLeft: 0,
        blinkRight: 0,
        browUpLeft: 0,
        browUpRight: 0,
        mouthOpen: 0.01,
      },
    });
    await dispatchWorkerMessage({ type: 'SET_FACE_TRACKING_ACTIVE', active: false });

    await dispatchWorkerMessage({ type: 'START_AUTO_BLINK' });
    await dispatchWorkerMessage({ type: 'START_LIP_SYNC' });
    await dispatchWorkerMessage({ type: 'STOP_LIP_SYNC' });
    await dispatchWorkerMessage({ type: 'ON_BARGE_IN' });
    expect(latestVrm?.expressionManager.values.surprised).toBe(0.45);
    await dispatchWorkerMessage({ type: 'TRIGGER_MOTION' });

    await dispatchWorkerMessage({ type: 'SYNC_CLOCK', clockOffset: 0 });
    await dispatchWorkerMessage({ type: 'SCHEDULE_CHUNK', startTimeSec: 1.0, durationSec: 0.4 });
    await dispatchWorkerMessage({
      type: 'SET_VISEME_TIMELINE',
      turnEpoch: 1,
      cues: [
        { v: 'aa', tMs: 0 },
        { v: 'nil', tMs: 200 },
      ],
    });
    await dispatchWorkerMessage({ type: 'AUDIO_RMS', bands: new Float32Array([0.4, 0.2, 0.1, 0, 0]) });
    await dispatchWorkerMessage({ type: 'FLUSH', seq_id: 1 });

    await dispatchWorkerMessage({ type: 'STOP_RENDER_LOOP' });
    await dispatchWorkerMessage({ type: 'START_RENDER_LOOP' });
    await dispatchWorkerMessage({ type: 'DISPOSE' });
    expect(mockRendererDispose).toHaveBeenCalledOnce();
    expect(mockRendererForceContextLoss).toHaveBeenCalledOnce();
    expect(mockClose).toHaveBeenCalledOnce();
  });

  it('cảm xúc lên dần, giữ rồi tự tắt; TRIGGER_MOTION lặp lại không cộng dồn', async () => {
    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 400,
      height: 700,
      dpr: 1,
      modelPath: '/models/lyra.vrm',
    });
    const values = latestVrm!.expressionManager.values;
    mockDeltaQueue = [0.1];
    const runFrames = (frames: number) => {
      for (let i = 0; i < frames; i++) {
        const cb = rafQueue.shift();
        if (!cb) break;
        nowMs += 120;
        cb(nowMs);
      }
    };

    // Thẻ cảm xúc của LLM: đúng tên được yêu cầu, giữ ~4 s rồi về 0.
    await dispatchWorkerMessage({ type: 'SET_EXPRESSION', emotion: 'sad' });
    runFrames(10);
    expect(values.sad).toBeGreaterThan(0.6);
    expect(values.happy ?? 0).toBe(0);
    runFrames(60);
    expect(values.sad).toBe(0);

    // Trước đây mỗi TRIGGER_MOTION gọi setValue một lần rồi bỏ đó → kẹt mãi.
    for (let i = 0; i < 5; i++) {
      await dispatchWorkerMessage({ type: 'TRIGGER_MOTION' });
      runFrames(2);
    }
    expect(values.happy).toBeGreaterThan(0);
    runFrames(30);
    expect(values.happy ?? 0).toBe(0);
    expect(values.surprised ?? 0).toBe(0);
    expect(values.relaxed ?? 0).toBe(0);

    await dispatchWorkerMessage({ type: 'DISPOSE' });
  });

  it('chạy renderLoop qua các chu kỳ chớp mắt, lip-sync, micro-expression, bounds và FPS telemetry', async () => {
    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 400,
      height: 700,
      dpr: 1,
      modelPath: '/models/lyra.vrm',
    });

    // Kích hoạt trạng thái đang đi bộ để tránh throttle eco idle
    mockAnimApi.getState.mockReturnValue('walk');
    mockAnimApi.getMotionWeight.mockReturnValue(0.8);
    mockAnimApi.getThinkingWeight.mockReturnValue(0.5);
    await dispatchWorkerMessage({ type: 'SET_LOCOMOTION', state: 'walk', motionWeight: 0.8 });
    await dispatchWorkerMessage({ type: 'SET_FACING', direction: 1, turned: true });
    await dispatchWorkerMessage({ type: 'START_LIP_SYNC' });

    // Đẩy nhiều bước thời gian để đi qua blink (kể cả double-blink), micro-expression, bounds (100ms), FPS (1000ms)
    mockDeltaQueue = Array(60).fill(0.1);
    for (let step = 1; step <= 50; step++) {
      const cb = rafQueue.shift();
      if (!cb) break;
      nowMs = 1000 + step * 120;
      cb(nowMs);
    }

    expect(mockRendererRender).toHaveBeenCalled();
    expect(latestVrm?.update).toHaveBeenCalled();
    expect(mockPostMessage).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'BOUNDS_UPDATED' })
    );
    expect(mockPostMessage).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'FPS_METRICS' })
    );

    // Kiểm tra nhánh freeze dừng sớm
    const renderCountBeforeFreeze = mockRendererRender.mock.calls.length;
    await dispatchWorkerMessage({ type: 'SET_ECO_MODE', eco: true, demoteLevel: 'freeze' });
    const freezeCb = rafQueue.shift();
    if (freezeCb) {
      nowMs += 200;
      freezeCb(nowMs);
    }
    expect(mockRendererRender.mock.calls.length).toBe(renderCountBeforeFreeze);

    await dispatchWorkerMessage({ type: 'DISPOSE' });
  });

  it('SET_RIM_STATE chuyển mượt rimListen/rimThink/rimSpeak [0,1] và không gọi setValue khi VRM thiếu rim*', async () => {
    // 1. Model có đủ biểu cảm rim*
    mockSupportedExpressions = ['rimListen', 'rimThink', 'rimSpeak'];
    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 400,
      height: 700,
      dpr: 1,
    });
    // Gửi SET_RIM_STATE trước khi LOAD_MODEL hoàn tất để chắc không bị reset mất trạng thái
    await dispatchWorkerMessage({ type: 'SET_RIM_STATE', state: 'listen' });
    await dispatchWorkerMessage({ type: 'LOAD_MODEL', modelPath: '/models/lyra-rim.vrm' });

    const runStep = (dtSec: number, stepMs = 16) => {
      mockDeltaQueue = [dtSec];
      const cb = rafQueue.shift();
      if (!cb) throw new Error('Thiếu frame RAF');
      nowMs += stepMs;
      cb(nowMs);
    };

    // Trong lúc rim đang chuyển (isTransitioning === true), isAvatarIdle phải là false nên frame 16 ms không bị throttle 33 ms
    const rendersBefore = mockRendererRender.mock.calls.length;
    runStep(0.1, 16);
    expect(mockRendererRender.mock.calls.length).toBe(rendersBefore + 1);
    expect(latestVrm?.expressionManager.values.rimListen).toBeCloseTo(0.5, 5);
    expect(latestVrm?.expressionManager.values.rimThink ?? 0).toBe(0);
    expect(latestVrm?.expressionManager.values.rimSpeak ?? 0).toBe(0);

    runStep(0.1, 16);
    expect(latestVrm?.expressionManager.values.rimListen).toBe(1);

    // Chuyển listen -> think -> speak -> idle
    await dispatchWorkerMessage({ type: 'SET_RIM_STATE', state: 'think' });
    runStep(0.1, 16);
    runStep(0.1, 16);
    expect(latestVrm?.expressionManager.values.rimListen).toBe(0);
    expect(latestVrm?.expressionManager.values.rimThink).toBe(1);
    expect(latestVrm?.expressionManager.values.rimSpeak ?? 0).toBe(0);

    await dispatchWorkerMessage({ type: 'SET_RIM_STATE', state: 'speak' });
    runStep(0.1, 16);
    runStep(0.1, 16);
    expect(latestVrm?.expressionManager.values.rimThink).toBe(0);
    expect(latestVrm?.expressionManager.values.rimSpeak).toBe(1);

    await dispatchWorkerMessage({ type: 'SET_RIM_STATE', state: 'idle' });
    runStep(0.1, 16);
    runStep(0.1, 16);
    expect(latestVrm?.expressionManager.values.rimListen).toBe(0);
    expect(latestVrm?.expressionManager.values.rimThink).toBe(0);
    expect(latestVrm?.expressionManager.values.rimSpeak).toBe(0);

    // Mọi trọng số rim* đã ghi đều nằm trong [0, 1]
    const rimCalls = latestVrm!.expressionManager.setValue.mock.calls.filter(
      (call) => typeof call[0] === 'string' && call[0].startsWith('rim')
    );
    expect(rimCalls.length).toBeGreaterThan(0);
    for (const call of rimCalls) {
      const weight = call[1] as number;
      expect(weight).toBeGreaterThanOrEqual(0);
      expect(weight).toBeLessThanOrEqual(1);
    }

    // 2. Đổi sang model mặc định không có rim* — không gọi setValue('rim*') và không ném lỗi
    mockSupportedExpressions = ['happy', 'blink'];
    await dispatchWorkerMessage({ type: 'LOAD_MODEL', modelPath: '/models/default.vrm' });
    await dispatchWorkerMessage({ type: 'SET_RIM_STATE', state: 'speak' });
    runStep(0.1, 50);
    runStep(0.1, 50);
    const noRimCalls = latestVrm!.expressionManager.setValue.mock.calls.filter(
      (call) => typeof call[0] === 'string' && call[0].startsWith('rim')
    );
    expect(noRimCalls).toEqual([]);

    await dispatchWorkerMessage({ type: 'DISPOSE' });
  });

  it('STOP_AUDIO_LIP_SYNC đưa isAudioActive về false để micro-expression và idle throttle chạy lại (Điểm 8)', async () => {
    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 400,
      height: 700,
      dpr: 1,
      modelPath: '/models/lyra.vrm',
    });

    const runStep = (dtSec: number, stepMs = 50) => {
      mockDeltaQueue = [dtSec];
      const cb = rafQueue.shift();
      if (!cb) throw new Error('Thiếu frame RAF');
      nowMs += stepMs;
      cb(nowMs);
    };

    // Khi đang có AUDIO_RMS: isAudioActive = true, không bị throttle 33 ms và micro-expression bị chặn
    await dispatchWorkerMessage({
      type: 'AUDIO_RMS',
      bands: new Float32Array([0.6, 0.4, 0.3, 0.2, 0.1]),
    });
    const rendersDuringAudio = mockRendererRender.mock.calls.length;
    runStep(0.05, 16);
    expect(mockRendererRender.mock.calls.length).toBe(rendersDuringAudio + 1);
    expect(latestVrm?.expressionManager.values.aa).toBeCloseTo(0.6, 5);
    expect(latestVrm?.expressionManager.values.happy ?? 0).toBe(0);

    // Gửi STOP_AUDIO_LIP_SYNC -> 5 band về 0, isAudioActive về false
    await dispatchWorkerMessage({ type: 'STOP_AUDIO_LIP_SYNC' });
    expect(latestVrm?.expressionManager.values.aa).toBe(0);
    expect(latestVrm?.expressionManager.values.oh).toBe(0);
    expect(latestVrm?.expressionManager.values.ee).toBe(0);
    expect(latestVrm?.expressionManager.values.ih).toBe(0);
    expect(latestVrm?.expressionManager.values.ou).toBe(0);

    // Kiểm chứng idle throttle 33 ms hoạt động lại (frame cách 16 ms bị bỏ qua)
    runStep(0.05, 50);
    const rendersIdle = mockRendererRender.mock.calls.length;
    runStep(0.016, 16);
    expect(mockRendererRender.mock.calls.length).toBe(rendersIdle);

    // Đẩy đủ thời gian (> nextMicroExprAt = 5 + 0.1*8 = 5.8s) -> updateMicroExpressions phải chạy lại
    for (let i = 0; i < 70; i++) {
      runStep(0.1, 50);
    }
    expect(latestVrm?.expressionManager.values.happy ?? 0).toBeGreaterThan(0);

    await dispatchWorkerMessage({ type: 'DISPOSE' });
  });

  it('AUDIO_RMS không nhân đôi BAND_SENSITIVITY và kết hợp VC-8 phonemeViseme khớp use3DModel (Điểm 9)', async () => {
    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 400,
      height: 700,
      dpr: 1,
      modelPath: '/models/lyra.vrm',
    });

    const runStep = (dtSec = 0.016, stepMs = 50) => {
      mockDeltaQueue = [dtSec];
      const cb = rafQueue.shift();
      if (!cb) throw new Error('Thiếu frame RAF');
      nowMs += stepMs;
      cb(nowMs);
    };

    // 1. RMS thuần (không có viseme): giữ nguyên giá trị đã scale từ bridge, không nhân BAND_SENSITIVITY lần hai
    await dispatchWorkerMessage({
      type: 'AUDIO_RMS',
      bands: new Float32Array([0.6, 0.4, 0.3, 0.2, 0.1]),
    });
    runStep();
    expect(latestVrm?.expressionManager.values.aa).toBeCloseTo(0.6, 5);
    expect(latestVrm?.expressionManager.values.oh).toBeCloseTo(0.4, 5);
    expect(latestVrm?.expressionManager.values.ee).toBeCloseTo(0.3, 5);
    expect(latestVrm?.expressionManager.values.ih).toBeCloseTo(0.2, 5);
    expect(latestVrm?.expressionManager.values.ou).toBeCloseTo(0.1, 5);

    // 2. VC-8 + RMS: khớp công thức use3DModel.ts (khớp: *1.35 + 0.25, khác: *0.55, nil: *0.12)
    const timeOrigin = performance.timeOrigin || 0;
    const baseAudioSec = (timeOrigin + nowMs) / 1000;
    await dispatchWorkerMessage({ type: 'SYNC_CLOCK', clockOffset: 0 });
    await dispatchWorkerMessage({
      type: 'SET_VISEME_TIMELINE',
      turnEpoch: 1,
      cues: [
        { v: 'aa', tMs: 0 },
        { v: 'nil', tMs: 200 },
      ],
    });
    await dispatchWorkerMessage({
      type: 'SCHEDULE_CHUNK',
      startTimeSec: baseAudioSec,
      durationSec: 0.6,
    });
    await dispatchWorkerMessage({
      type: 'AUDIO_RMS',
      bands: new Float32Array([0.4, 0.4, 0.4, 0.4, 0.4]),
    });

    // t = +50 ms -> cue 'aa'
    runStep(0.016, 50);
    expect(latestVrm?.expressionManager.values.aa).toBeCloseTo(0.4 * 1.35 + 0.25, 5);
    expect(latestVrm?.expressionManager.values.oh).toBeCloseTo(0.4 * 0.55, 5);
    expect(latestVrm?.expressionManager.values.ee).toBeCloseTo(0.4 * 0.55, 5);

    // t = +250 ms -> cue 'nil', ngay cả khi RMS cao 0.8 miệng vẫn bị ép * 0.12 = 0.096
    await dispatchWorkerMessage({
      type: 'AUDIO_RMS',
      bands: new Float32Array([0.8, 0.8, 0.8, 0.8, 0.8]),
    });
    runStep(0.016, 200);
    expect(latestVrm?.expressionManager.values.aa).toBeCloseTo(0.8 * 0.12, 5);
    expect(latestVrm?.expressionManager.values.oh).toBeCloseTo(0.8 * 0.12, 5);

    // 3. Không có RMS nhưng có phonemeViseme -> fallback cố định 0.85
    await dispatchWorkerMessage({ type: 'STOP_AUDIO_LIP_SYNC' });
    await dispatchWorkerMessage({
      type: 'SET_VISEME_TIMELINE',
      turnEpoch: 2,
      cues: [{ v: 'oh', tMs: 0 }],
    });
    const nextAudioSec = (timeOrigin + nowMs) / 1000;
    await dispatchWorkerMessage({
      type: 'SCHEDULE_CHUNK',
      startTimeSec: nextAudioSec,
      durationSec: 0.5,
    });
    runStep(0.016, 50);
    expect(latestVrm?.expressionManager.values.oh).toBeCloseTo(0.85, 5);
    expect(latestVrm?.expressionManager.values.aa).toBe(0);

    await dispatchWorkerMessage({ type: 'DISPOSE' });
  });

  it('START_LIP_SYNC / STOP_LIP_SYNC chạy đủ 4 kênh aa/ih/ou/ee và FLUSH không kích surprised barge-in (Điểm 10 & 11)', async () => {
    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 400,
      height: 700,
      dpr: 1,
      modelPath: '/models/lyra.vrm',
    });

    const runStep = (dtSec: number, stepMs = 50) => {
      mockDeltaQueue = [dtSec];
      const cb = rafQueue.shift();
      if (!cb) throw new Error('Thiếu frame RAF');
      nowMs += stepMs;
      cb(nowMs);
    };

    // Điểm 10: lip-sync thủ tục 4 kênh (chạy > 2 chu kỳ vowelPhase để jaw > 0 ở cả 4 pha)
    await dispatchWorkerMessage({ type: 'START_LIP_SYNC' });
    let maxAa = 0;
    let maxIh = 0;
    let maxOu = 0;
    let maxEe = 0;
    for (let i = 0; i < 48; i++) {
      runStep(0.05, 50);
      const vals = latestVrm!.expressionManager.values;
      maxAa = Math.max(maxAa, vals.aa ?? 0);
      maxIh = Math.max(maxIh, vals.ih ?? 0);
      maxOu = Math.max(maxOu, vals.ou ?? 0);
      maxEe = Math.max(maxEe, vals.ee ?? 0);
    }
    expect(maxAa).toBeGreaterThan(0);
    expect(maxIh).toBeGreaterThan(0);
    expect(maxOu).toBeGreaterThan(0);
    expect(maxEe).toBeGreaterThan(0);

    await dispatchWorkerMessage({ type: 'STOP_LIP_SYNC' });
    expect(latestVrm?.expressionManager.values.aa).toBe(0);
    expect(latestVrm?.expressionManager.values.ih).toBe(0);
    expect(latestVrm?.expressionManager.values.ou).toBe(0);
    expect(latestVrm?.expressionManager.values.ee).toBe(0);

    // Điểm 11: FLUSH chỉ xoá khẩu hình/timeline, KHÔNG đặt surprised = 0.45
    await dispatchWorkerMessage({
      type: 'AUDIO_RMS',
      bands: new Float32Array([0.7, 0.5, 0.3, 0.2, 0.1]),
    });
    runStep(0.016, 50);
    expect(latestVrm?.expressionManager.values.aa).toBeCloseTo(0.7, 5);
    await dispatchWorkerMessage({ type: 'FLUSH', seq_id: 9 });
    expect(latestVrm?.expressionManager.values.aa).toBe(0);
    expect(latestVrm?.expressionManager.values.oh).toBe(0);
    expect(latestVrm?.expressionManager.values.surprised ?? 0).toBe(0);

    // Ngược lại, ON_BARGE_IN CÓ kích surprised = 0.45 rồi hạ dần về 0
    await dispatchWorkerMessage({ type: 'ON_BARGE_IN' });
    expect(latestVrm?.expressionManager.values.surprised).toBe(0.45);
    for (let i = 0; i < 6; i++) {
      runStep(0.1, 100);
    }
    expect(latestVrm?.expressionManager.values.surprised).toBe(0);

    await dispatchWorkerMessage({ type: 'DISPOSE' });
  });

  it('SET_SACCADES_ENABLED và TRIGGER_SACCADE điều khiển saccade trong worker đúng như use3DModel', async () => {
    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 400,
      height: 700,
      dpr: 1,
      modelPath: '/models/lyra.vrm',
    });

    const runStep = (dtSec: number, stepMs = 50) => {
      mockDeltaQueue = [dtSec];
      const cb = rafQueue.shift();
      if (!cb) throw new Error('Thiếu frame RAF');
      nowMs += stepMs;
      cb(nowMs);
    };

    // Kích nhảy saccade có đích rõ ràng (vượt biên ±0.85° để kiểm clamp)
    await dispatchWorkerMessage({ type: 'TRIGGER_SACCADE', targetYaw: 5, targetPitch: -5 });
    runStep(0.05, 50);
    const afterTrigger = latestVrm!.lookAt.applier.applyYawPitch.mock.calls.at(-1) as [
      number,
      number,
    ];
    expect(afterTrigger[0]).toBeCloseTo(0.85, 4);
    expect(afterTrigger[1]).toBeCloseTo(-0.85, 4);

    // Kích nhảy ngẫu nhiên (không truyền đích)
    await dispatchWorkerMessage({ type: 'TRIGGER_SACCADE' });
    runStep(0.05, 50);

    // Tắt saccades -> offset phải lập tức về 0
    await dispatchWorkerMessage({ type: 'SET_SACCADES_ENABLED', enabled: false });
    runStep(0.05, 50);
    const afterDisable = latestVrm!.lookAt.applier.applyYawPitch.mock.calls.at(-1) as [
      number,
      number,
    ];
    expect(afterDisable[0]).toBeCloseTo(0, 6);
    expect(afterDisable[1]).toBeCloseTo(0, 6);

    // Bật lại saccades rồi kiểm tra SET_ECO_MODE preempted dừng render và normal khôi phục
    await dispatchWorkerMessage({ type: 'SET_SACCADES_ENABLED', enabled: true });
    const beforePreempt = mockRendererRender.mock.calls.length;
    await dispatchWorkerMessage({ type: 'SET_ECO_MODE', eco: true, demoteLevel: 'preempted' });
    runStep(0.05, 50);
    expect(mockRendererRender.mock.calls.length).toBe(beforePreempt);

    await dispatchWorkerMessage({ type: 'SET_ECO_MODE', eco: false, demoteLevel: 'normal' });
    runStep(0.05, 50);
    expect(mockRendererRender.mock.calls.length).toBe(beforePreempt + 1);

    await dispatchWorkerMessage({ type: 'DISPOSE' });
  });

  it('không cộng OpenSimplex head sway hay nghiêng đầu thinking khi faceTrackingActive = true (Điểm 12)', async () => {
    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 400,
      height: 700,
      dpr: 1,
      modelPath: '/models/lyra.vrm',
    });

    mockAnimApi.getState.mockReturnValue('idle');
    mockAnimApi.getMotionWeight.mockReturnValue(0);
    mockAnimApi.getThinkingWeight.mockReturnValue(0.6);

    await dispatchWorkerMessage({ type: 'SET_FACE_TRACKING_ACTIVE', active: true });
    mockDeltaQueue = [0.25, 0.25, 0.25];
    for (let i = 0; i < 3; i++) {
      const cb = rafQueue.shift();
      if (!cb) break;
      nowMs += 40;
      cb(nowMs);
    }

    const head = latestVrm!.humanoid.getNormalizedBoneNode('head')!;
    const spine = latestVrm!.humanoid.getNormalizedBoneNode('spine')!;
    expect(spine.rotation.x).not.toBe(0);
    expect(head.rotation.x).toBe(0);
    expect(head.rotation.y).toBe(0);
    expect(head.rotation.z).toBe(0);

    // Khi tắt face tracking, sway + nghiêng đầu thinking hoạt động trở lại
    await dispatchWorkerMessage({ type: 'SET_FACE_TRACKING_ACTIVE', active: false });
    mockDeltaQueue = [0.25];
    const cbAfter = rafQueue.shift();
    if (cbAfter) {
      nowMs += 40;
      cbAfter(nowMs);
    }
    expect(head.rotation.z).toBeCloseTo(0.06, 5);
    expect(head.rotation.x).not.toBe(0);

    await dispatchWorkerMessage({ type: 'DISPOSE' });
  });

  it('hồ sơ có trần FPS riêng (pi của cốc) không bị nhịp tiết kiệm 33 ms lúc đứng yên; desktop vẫn bị', async () => {
    const { PI_AVATAR_RENDER_PROFILE } = await import('../../cup/cupRenderProfile');
    const stepFrame = (dtMs: number) => {
      const cb = rafQueue.shift();
      if (cb) {
        nowMs += dtMs;
        cb(nowMs);
      }
    };
    const makeIdle = () => {
      mockAnimApi.getState.mockReturnValue('idle');
      mockAnimApi.getMotionWeight.mockReturnValue(0);
      mockAnimApi.getThinkingWeight.mockReturnValue(0);
      mockAnimApi.isUpperBodyDrivenByClip.mockReturnValue(false);
      mockDeltaQueue = [0.02];
    };

    // Cốc (pi, maxFps 60): màn 50 Hz làm tươi mỗi 20 ms, đứng yên vẫn vẽ mọi nhịp
    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 1080,
      height: 2400,
      dpr: 0.75,
      modelPath: '/models/lyra.vrm',
      renderProfile: PI_AVATAR_RENDER_PROFILE,
    });
    makeIdle();
    stepFrame(50);
    const piBase = mockRendererRender.mock.calls.length;
    for (let i = 0; i < 5; i++) stepFrame(20);
    expect(mockRendererRender.mock.calls.length).toBe(piBase + 5);
    await dispatchWorkerMessage({ type: 'DISPOSE' });

    // Desktop (maxFps null): đứng yên vẫn bóp về ~30 FPS, nhịp 20 ms bị bỏ cách một
    rafQueue = [];
    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 400,
      height: 700,
      dpr: 1,
      modelPath: '/models/lyra.vrm',
    });
    makeIdle();
    stepFrame(50);
    const desktopBase = mockRendererRender.mock.calls.length;
    stepFrame(20);
    expect(mockRendererRender.mock.calls.length).toBe(desktopBase);
    stepFrame(20);
    expect(mockRendererRender.mock.calls.length).toBe(desktopBase + 1);
    await dispatchWorkerMessage({ type: 'DISPOSE' });
  });

  it('giữ 60fps (isAvatarIdle = false) khi faceTrackingActive = true hoặc thinkingWeight > 0.01 (Điểm 12)', async () => {
    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 400,
      height: 700,
      dpr: 1,
      modelPath: '/models/lyra.vrm',
    });

    mockAnimApi.update.mockReset();
    mockAnimApi.getState.mockReturnValue('idle');
    mockAnimApi.getMotionWeight.mockReturnValue(0);
    mockAnimApi.getThinkingWeight.mockReturnValue(0);
    mockAnimApi.isUpperBodyDrivenByClip.mockReturnValue(false);
    mockDeltaQueue = [0.016];

    const stepFrame = (dtMs: number) => {
      const cb = rafQueue.shift();
      if (cb) {
        nowMs += dtMs;
        cb(nowMs);
      }
    };

    // Đưa lastFrameTime về mốc sạch sau INIT rồi kiểm idle bị bóp ở 16ms (< 33ms)
    stepFrame(50);
    const rendersAtIdleBase = mockRendererRender.mock.calls.length;
    stepFrame(16);
    expect(mockRendererRender.mock.calls.length).toBe(rendersAtIdleBase);

    // Bật face tracking -> không bị bóp ở 16ms
    await dispatchWorkerMessage({ type: 'SET_FACE_TRACKING_ACTIVE', active: true });
    stepFrame(16);
    expect(mockRendererRender.mock.calls.length).toBe(rendersAtIdleBase + 1);

    // Tắt face tracking, bật thinkingWeight > 0.01 -> vẫn chạy 60fps ở 16ms
    await dispatchWorkerMessage({ type: 'SET_FACE_TRACKING_ACTIVE', active: false });
    mockAnimApi.getThinkingWeight.mockReturnValue(0.4);
    stepFrame(16);
    expect(mockRendererRender.mock.calls.length).toBe(rendersAtIdleBase + 2);

    // Hạ thinkingWeight về 0 -> quay lại bóp 30fps khi idle
    mockAnimApi.getThinkingWeight.mockReturnValue(0);
    stepFrame(16);
    expect(mockRendererRender.mock.calls.length).toBe(rendersAtIdleBase + 2);

    await dispatchWorkerMessage({ type: 'DISPOSE' });
  });

  it('nhận SET_FOOT_PLANT và gán globalThis.LIVA_FOOT_PLANT để footPlantEnabled() đọc đúng (D32)', async () => {
    const { footPlantEnabled } = await import('../../composables/useAvatarAnimation');
    const globalFlags = globalThis as unknown as Record<string, unknown>;
    delete globalFlags.LIVA_FOOT_PLANT;

    try {
      // Mặc định khi undefined vẫn là BẬT
      expect(footPlantEnabled()).toBe(true);

      // Đặt false qua thông điệp worker -> globalThis.LIVA_FOOT_PLANT = false & footPlantEnabled() = false
      await dispatchWorkerMessage({ type: 'SET_FOOT_PLANT', enabled: false });
      expect(globalFlags.LIVA_FOOT_PLANT).toBe(false);
      expect(footPlantEnabled()).toBe(false);

      // Bật lại true -> globalThis.LIVA_FOOT_PLANT = true & footPlantEnabled() = true
      await dispatchWorkerMessage({ type: 'SET_FOOT_PLANT', enabled: true });
      expect(globalFlags.LIVA_FOOT_PLANT).toBe(true);
      expect(footPlantEnabled()).toBe(true);
    } finally {
      delete globalFlags.LIVA_FOOT_PLANT;
    }
  });

  it('nhận SET_ECO_MODE (eco/freeze/preempted/normal) và giảm/dừng/khôi phục nhịp vẽ thật sự trong renderLoop (D33)', async () => {
    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 400,
      height: 700,
      dpr: 1,
      modelPath: '/models/lyra.vrm',
    });

    // Giữ nhân vật đang đi lại (không phải idle) để tách biệt rõ nhịp ECO/freeze với idle 30fps
    mockAnimApi.getState.mockReturnValue('walk');
    mockAnimApi.getMotionWeight.mockReturnValue(1);
    mockDeltaQueue = [0.016];

    const stepFrame = (dtMs: number) => {
      const cb = rafQueue.shift();
      if (cb) {
        nowMs += dtMs;
        cb(nowMs);
      }
    };

    // Mặc định normal: vẽ đủ 60fps ở bước 16ms
    stepFrame(50);
    const baseRenders = mockRendererRender.mock.calls.length;
    stepFrame(16);
    expect(mockRendererRender.mock.calls.length).toBe(baseRenders + 1);

    // ECO: bỏ qua khung 16ms (<33ms), chỉ vẽ khi tích luỹ >= 33ms (~30fps)
    await dispatchWorkerMessage({ type: 'SET_ECO_MODE', eco: true, demoteLevel: 'eco' });
    stepFrame(16);
    expect(mockRendererRender.mock.calls.length).toBe(baseRenders + 1);
    stepFrame(20);
    expect(mockRendererRender.mock.calls.length).toBe(baseRenders + 2);

    // FREEZE và PREEMPTED: dừng vẽ hoàn toàn (0fps kể cả sau 100ms)
    await dispatchWorkerMessage({ type: 'SET_ECO_MODE', eco: true, demoteLevel: 'freeze' });
    stepFrame(100);
    expect(mockRendererRender.mock.calls.length).toBe(baseRenders + 2);

    await dispatchWorkerMessage({ type: 'SET_ECO_MODE', eco: true, demoteLevel: 'preempted' });
    stepFrame(100);
    expect(mockRendererRender.mock.calls.length).toBe(baseRenders + 2);

    // Khôi phục normal (eco=false): vẽ lại 60fps ngay ở bước 16ms
    await dispatchWorkerMessage({ type: 'SET_ECO_MODE', eco: false, demoteLevel: 'normal' });
    stepFrame(50);
    const afterRestore = mockRendererRender.mock.calls.length;
    expect(afterRestore).toBe(baseRenders + 3);
    stepFrame(16);
    expect(mockRendererRender.mock.calls.length).toBe(afterRestore + 1);

    await dispatchWorkerMessage({ type: 'DISPOSE' });
  });

  it('U32: resetUpperBodyRestPose chạy trước animation.update, giữ góc clip thân trên và tắt nhịp thở thủ tục trên spine', async () => {
    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 400,
      height: 700,
      dpr: 1,
      modelPath: '/models/lyra.vrm',
    });
    expect(latestVrm).not.toBeNull();

    const stepFrame = (dtSec: number, stepMs = 50) => {
      mockDeltaQueue = [dtSec];
      const cb = rafQueue.shift();
      if (!cb) throw new Error('Thiếu frame RAF');
      nowMs += stepMs;
      cb(nowMs);
    };

    // Bôi bẩn mọi xương thân trên trước khung hình để chắc chắn Step 1 xoá sạch trước Step 2
    const dirtyBones = [
      'spine',
      'chest',
      'upperChest',
      'leftShoulder',
      'rightShoulder',
      'neck',
      'head',
    ] as const;
    for (const name of dirtyBones) {
      const node = latestVrm!.humanoid.getNormalizedBoneNode(name)!;
      node.rotation.x = 1.1;
      node.rotation.y = -0.9;
      node.rotation.z = 0.7;
    }

    let sawCleanResetBeforeClip = false;
    mockAnimApi.isUpperBodyDrivenByClip.mockReturnValue(true);
    mockAnimApi.getThinkingWeight.mockReturnValue(1);
    mockAnimApi.update.mockImplementation((vrmObj: MockVrmInstance) => {
      sawCleanResetBeforeClip = dirtyBones.every((name) => {
        const rot = vrmObj.humanoid.getNormalizedBoneNode(name)!.rotation;
        return rot.x === 0 && rot.y === 0 && rot.z === 0;
      });
      const setRot = (name: string, x: number, y: number, z: number) => {
        const rot = vrmObj.humanoid.getNormalizedBoneNode(name)!.rotation;
        rot.x = x;
        rot.y = y;
        rot.z = z;
      };
      setRot('spine', 0.14, -0.09, 0.03);
      setRot('chest', 0.11, 0.05, -0.02);
      setRot('upperChest', 0.07, -0.04, 0.01);
      setRot('leftShoulder', 0.02, 0.08, -0.15);
      setRot('rightShoulder', 0.02, -0.08, 0.15);
    });

    // dt = 0.1s (ngưỡng kẹp delta) đưa idleTime = 0.1s -> sin(0.1 * π/2) * 0.008 ≈ +0.001251 rad nếu còn thở thủ tục
    stepFrame(0.1, 100);
    expect(sawCleanResetBeforeClip).toBe(true);

    const spine = latestVrm!.humanoid.getNormalizedBoneNode('spine')!;
    const chest = latestVrm!.humanoid.getNormalizedBoneNode('chest')!;
    const upperChest = latestVrm!.humanoid.getNormalizedBoneNode('upperChest')!;
    const leftShoulder = latestVrm!.humanoid.getNormalizedBoneNode('leftShoulder')!;
    const rightShoulder = latestVrm!.humanoid.getNormalizedBoneNode('rightShoulder')!;
    const head = latestVrm!.humanoid.getNormalizedBoneNode('head')!;

    // Góc clip được bảo toàn trọn vẹn và KHÔNG bị cộng chồng nhịp thở +0.001251 trên spine
    expect(spine.rotation.x).toBeCloseTo(0.14, 6);
    expect(spine.rotation.y).toBeCloseTo(-0.09, 6);
    expect(spine.rotation.z).toBeCloseTo(0.03, 6);
    expect(chest.rotation.x).toBeCloseTo(0.11, 6);
    expect(upperChest.rotation.x).toBeCloseTo(0.07, 6);
    expect(leftShoulder.rotation.z).toBeCloseTo(-0.15, 6);
    expect(rightShoulder.rotation.z).toBeCloseTo(0.15, 6);

    // Đầu vẫn nhận nghiêng thinkingWeight (+0.10 rad quanh Z) và OpenSimplex sway
    expect(head.rotation.z).toBeCloseTo(0.1, 6);
    expect(head.rotation.x).toBeGreaterThan(0.03);

    // Chuyển về chế độ thủ tục (không có clip lái thân trên): các xương clip-only về đúng (0,0,0),
    // còn spine chạy lại nhịp thở sine thủ tục.
    mockAnimApi.isUpperBodyDrivenByClip.mockReturnValue(false);
    mockAnimApi.getThinkingWeight.mockReturnValue(0);
    mockAnimApi.update.mockImplementation(() => {});
    // Thêm 0.016s để idleTime = 0.116s -> sin(0.116 * π/2) * 0.008 ≈ +0.001450
    stepFrame(0.016, 50);

    expect(chest.rotation).toEqual({ x: 0, y: 0, z: 0 });
    expect(upperChest.rotation).toEqual({ x: 0, y: 0, z: 0 });
    expect(leftShoulder.rotation).toEqual({ x: 0, y: 0, z: 0 });
    expect(rightShoulder.rotation).toEqual({ x: 0, y: 0, z: 0 });
    expect(spine.rotation.x).toBeCloseTo(Math.sin(0.116 * Math.PI * 0.5) * 0.008, 6);
    expect(spine.rotation.y).toBe(0);
    expect(spine.rotation.z).toBe(0);

    await dispatchWorkerMessage({ type: 'DISPOSE' });
  });

  it('U32: khi walk/run có clip, clip thắng trên spine và head vẫn cân bằng; fallback thủ tục và dangle vẫn lái spine', async () => {
    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 400,
      height: 700,
      dpr: 1,
      modelPath: '/models/lyra.vrm',
    });
    // Tắt micro-sway đầu để đo chính xác head leveling
    await dispatchWorkerMessage({ type: 'SET_FACE_TRACKING_ACTIVE', active: true });

    const stepFrame = (dtSec: number, stepMs = 50) => {
      mockDeltaQueue = [dtSec];
      const cb = rafQueue.shift();
      if (!cb) throw new Error('Thiếu frame RAF');
      nowMs += stepMs;
      cb(nowMs);
    };

    mockAnimApi.getState.mockReturnValue('walk');
    mockAnimApi.getMotionWeight.mockReturnValue(1);
    mockAnimApi.getStridePhase.mockReturnValue(Math.PI / 2);

    // 1. Có clip lái thân trên: không cộng chồng +0.06 lean / -0.08 yaw / +0.001251 thở vào spine
    mockAnimApi.isUpperBodyDrivenByClip.mockReturnValue(true);
    mockAnimApi.update.mockImplementation((vrmObj: MockVrmInstance) => {
      const spineRot = vrmObj.humanoid.getNormalizedBoneNode('spine')!.rotation;
      spineRot.x = 0.12;
      spineRot.y = 0.05;
      spineRot.z = 0;
    });
    stepFrame(0.1, 100);

    const spine = latestVrm!.humanoid.getNormalizedBoneNode('spine')!;
    const head = latestVrm!.humanoid.getNormalizedBoneNode('head')!;
    expect(spine.rotation.x).toBeCloseTo(0.12, 6);
    expect(spine.rotation.y).toBeCloseTo(0.05, 6);
    // Head vẫn tự cân bằng ngang tầm mắt theo độ nghiêng thật của spine từ clip
    expect(head.rotation.x).toBeCloseTo(-0.12 * 0.6, 6);
    expect(head.rotation.y).toBeCloseTo(Math.sin(Math.PI / 4) * 0.03, 6);

    // 2. Fallback thủ tục khi walk không có clip: cộng đủ lean (+0.06), yaw (-0.08) và thở sine
    mockAnimApi.isUpperBodyDrivenByClip.mockReturnValue(false);
    mockAnimApi.update.mockImplementation(() => {});
    stepFrame(0.016, 50);
    expect(spine.rotation.y).toBeCloseTo(-0.08, 6);
    expect(spine.rotation.x).toBeCloseTo(0.06 + Math.sin(0.116 * Math.PI * 0.5) * 0.008, 6);
    expect(head.rotation.x).toBeCloseTo(-0.06 * 0.6, 6);

    // 3. Trạng thái bị xách gáy (dangle): luôn áp góc uốn lưng +0.16 và chúc đầu -0.12
    mockAnimApi.getMotionWeight.mockReturnValue(0);
    await dispatchWorkerMessage({ type: 'SET_DANGLE', active: true, velocityX: 0 });
    mockAnimApi.getState.mockReturnValue('dangle');
    stepFrame(0.016, 50);
    expect(spine.rotation.x).toBeCloseTo(0.16 + Math.sin(0.132 * Math.PI * 0.5) * 0.008, 6);
    expect(head.rotation.x).toBeCloseTo(-0.12, 6);

    await dispatchWorkerMessage({ type: 'DISPOSE' });
  });

  it('U33: chạy locomotion bước cố định 120 Hz trong worker, tiết lưu SCREEN_POSITION khi di chuyển và 0 msg/s khi đứng yên', async () => {
    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 1920,
      height: 1080,
      dpr: 1,
      modelPath: '/models/lyra.vrm',
    });

    mockAnimApi.update.mockReset();
    mockAnimApi.getState.mockReturnValue('idle');
    mockAnimApi.getMotionWeight.mockReturnValue(0);
    mockAnimApi.getThinkingWeight.mockReturnValue(0);
    mockAnimApi.isUpperBodyDrivenByClip.mockReturnValue(false);
    mockAnimApi.updateLocomotionStep.mockClear();

    // Đặt vị trí ban đầu và ra lệnh đi tới x = 0.25 (mặc định wander = false)
    await dispatchWorkerMessage({ type: 'LOCOMOTION_TELEPORT', x: 0.1, y: 1.0 });
    mockPostMessage.mockClear();

    await dispatchWorkerMessage({ type: 'LOCOMOTION_MOVE_TO', x: 0.25, y: 1.0, run: false });

    const stepFrame = (dtSec: number, stepMs: number) => {
      mockDeltaQueue = [dtSec];
      const cb = rafQueue.shift();
      if (!cb) throw new Error('Thiếu frame RAF');
      nowMs += stepMs;
      cb(nowMs);
    };

    // Chạy 60 khung @ 60 Hz (1 giây): worker phải gọi updateLocomotionStep đúng 120 lần (2 bước/khung)
    // và không bị bóp 30fps khi đang đi dù mockAnimApi.getState trả 'idle'
    const rendersStart = mockRendererRender.mock.calls.length;
    for (let i = 0; i < 60; i++) {
      stepFrame(1 / 60, 16);
    }
    expect(mockRendererRender.mock.calls.length).toBe(rendersStart + 60);
    expect(mockAnimApi.updateLocomotionStep).toHaveBeenCalledTimes(120);

    // SCREEN_POSITION được tiết lưu (<= 28 tin/giây ở 40 ms throttle, không phải 60 hay 180 tin/giây)
    const movingPosMsgs = mockPostMessage.mock.calls
      .map(([m]) => m)
      .filter((m) => m.type === 'SCREEN_POSITION');
    expect(movingPosMsgs.length).toBeGreaterThan(5);
    expect(movingPosMsgs.length).toBeLessThanOrEqual(30);
    const lastMoving = movingPosMsgs.at(-1)!;
    if (lastMoving.type === 'SCREEN_POSITION') {
      expect(lastMoving.x).toBeGreaterThan(0.15);
    }

    // Dừng hẳn bằng LOCOMOTION_STOP, sau đó chạy thêm 30 khung -> phải phát 0 tin SCREEN_POSITION khi đứng yên
    await dispatchWorkerMessage({ type: 'LOCOMOTION_STOP' });
    mockPostMessage.mockClear();
    for (let i = 0; i < 30; i++) {
      stepFrame(1 / 60, 40);
    }
    const idlePosMsgs = mockPostMessage.mock.calls
      .map(([m]) => m)
      .filter((m) => m.type === 'SCREEN_POSITION');
    expect(idlePosMsgs).toHaveLength(0);

    // Kiểm tra LOCOMOTION_JUMP và LOCOMOTION_SET_WANDER xử lý sạch
    await dispatchWorkerMessage({ type: 'LOCOMOTION_JUMP' });
    stepFrame(1 / 60, 16);
    expect(mockAnimApi.updateLocomotionStep).toHaveBeenLastCalledWith(
      expect.any(Number),
      expect.any(Number),
      true,
      expect.closeTo(1 / 120, 6)
    );
    await dispatchWorkerMessage({ type: 'LOCOMOTION_SET_WANDER', enabled: false });

    await dispatchWorkerMessage({ type: 'DISPOSE' });
  });

  it('D44: hồ sơ pi kẹp ≤ 60 FPS ngay cả khi đang nói, tắt antialias/boundsPolling và giới hạn 1 bước vật lý; mặc định desktop giữ nguyên', async () => {
    const { PI_AVATAR_RENDER_PROFILE } = await import('../../cup/cupRenderProfile');

    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 1080,
      height: 2400,
      dpr: 0.75,
      modelPath: '/models/lyra.vrm',
      renderProfile: PI_AVATAR_RENDER_PROFILE,
    });

    expect(lastWebGLRendererParams?.antialias).toBe(false);
    expect(mockRendererSetPixelRatio).toHaveBeenCalledWith(0.75);

    // Kích hoạt trạng thái đang nói (lip-sync + AUDIO_RMS) → isAvatarIdle = false
    await dispatchWorkerMessage({ type: 'START_LIP_SYNC' });
    await dispatchWorkerMessage({
      type: 'AUDIO_RMS',
      bands: new Float32Array([0.5, 0.3, 0.2, 0.1, 0.1]),
    });

    const stepFrame = (dtSec: number, stepMs: number) => {
      mockDeltaQueue = [dtSec];
      const cb = rafQueue.shift();
      if (!cb) throw new Error('Thiếu frame RAF');
      nowMs += stepMs;
      cb(nowMs);
    };

    // Bước mồi để cố định mốc lastFrameTime, rồi mô phỏng 1 giây ở 120 Hz (120 khung × 8.333 ms)
    latestVrm?.update.mockClear();
    stepFrame(0.04, 40);
    expect(latestVrm?.update).toHaveBeenCalledTimes(1); // maxPhysicsSubsteps = 1 dù delta = 0.04s (> 1/60s)

    const rendersBefore = mockRendererRender.mock.calls.length;
    for (let i = 0; i < 120; i++) {
      stepFrame(1 / 120, 1000 / 120);
    }
    const piRendersIn1Sec = mockRendererRender.mock.calls.length - rendersBefore;
    // rAF 120 Hz, khoảng tối thiểu 16 ms → vẽ cách một khung, ~60 lần trong 1 giây
    expect(piRendersIn1Sec).toBeGreaterThanOrEqual(55);
    expect(piRendersIn1Sec).toBeLessThanOrEqual(60);

    // boundsPolling = false → không phát BOUNDS_UPDATED suốt toàn bộ vòng đời pi
    const piBoundsMsgs = mockPostMessage.mock.calls
      .map(([m]) => m)
      .filter((m) => m.type === 'BOUNDS_UPDATED');
    expect(piBoundsMsgs).toHaveLength(0);

    await dispatchWorkerMessage({ type: 'DISPOSE' });

    // Mặc định desktop (không truyền renderProfile): antialias = true, đang nói chạy đủ 120 FPS, 2 bước vật lý, có BOUNDS_UPDATED
    rafQueue = [];
    nowMs = 5000;
    mockRendererRender.mockClear();
    mockPostMessage.mockClear();
    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 1080,
      height: 2400,
      dpr: 0.894,
      modelPath: '/models/lyra.vrm',
    });

    expect(lastWebGLRendererParams?.antialias).toBe(true);
    await dispatchWorkerMessage({ type: 'START_LIP_SYNC' });
    await dispatchWorkerMessage({
      type: 'AUDIO_RMS',
      bands: new Float32Array([0.5, 0.3, 0.2, 0.1, 0.1]),
    });

    latestVrm?.update.mockClear();
    stepFrame(0.04, 40);
    expect(latestVrm?.update).toHaveBeenCalledTimes(2); // mặc định desktop vẫn 2 bước phụ khi delta = 0.04s

    const desktopRendersBefore = mockRendererRender.mock.calls.length;
    for (let i = 0; i < 120; i++) {
      stepFrame(1 / 120, 1000 / 120);
    }
    const desktopRendersIn1Sec = mockRendererRender.mock.calls.length - desktopRendersBefore;
    expect(desktopRendersIn1Sec).toBe(120);

    const desktopBoundsMsgs = mockPostMessage.mock.calls
      .map(([m]) => m)
      .filter((m) => m.type === 'BOUNDS_UPDATED');
    expect(desktopBoundsMsgs.length).toBeGreaterThanOrEqual(1);

    await dispatchWorkerMessage({ type: 'DISPOSE' });
  });

  it('keeps contact shadow horizontal in scene and attenuates size/opacity on jump', async () => {
    const THREEActual = await vi.importActual<typeof import('three')>('three');
    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 640,
      height: 640,
      dpr: 1,
      modelPath: '/models/lyra.vrm',
    });

    mockAnimApi.getState.mockReturnValue('idle');
    mockDeltaQueue = [0.016];
    await dispatchWorkerMessage({ type: 'SET_SCREEN_POS', nx: 0.5, ny: 0.88 });
    await dispatchWorkerMessage({ type: 'SET_FACING', direction: 1, turned: true });

    const stepFrame = (dtMs: number) => {
      const cb = rafQueue.shift();
      if (cb) {
        nowMs += dtMs;
        cb(nowMs);
      }
    };
    stepFrame(50);

    const lastRenderArgs = mockRendererRender.mock.calls.at(-1) as unknown[] | undefined;
    const scene = lastRenderArgs?.[0] as {
      children: unknown[];
    };
    const shadowMesh = scene.children.find(
      (child): child is InstanceType<typeof THREEActual.Mesh> =>
        child instanceof THREEActual.Mesh && child.name === 'contactShadow',
    );
    expect(shadowMesh).toBeDefined();
    expect(shadowMesh!.rotation.x).toBeCloseTo(-Math.PI / 2, 6);
    expect(shadowMesh!.rotation.y).toBe(0);
    expect(shadowMesh!.rotation.z).toBe(0);
    expect(shadowMesh!.scale.x).toBeGreaterThan(shadowMesh!.scale.y);
    const mat = shadowMesh!.material as unknown as { opacity: number };
    expect(mat.opacity).toBeGreaterThanOrEqual(0.35);

    const groundY = shadowMesh!.position.y;
    const standingWidth = shadowMesh!.scale.x;
    const standingOpacity = mat.opacity;

    mockAnimApi.getState.mockReturnValue('jump');
    await dispatchWorkerMessage({ type: 'SET_SCREEN_POS', nx: 0.5, ny: 0.72 });
    stepFrame(50);

    expect(shadowMesh!.position.y).toBeCloseTo(groundY, 5);
    expect(shadowMesh!.rotation.z).toBe(0);
    expect(shadowMesh!.scale.x).toBeLessThan(standingWidth);
    expect(mat.opacity).toBeLessThan(standingOpacity);

    mockAnimApi.getState.mockReturnValue('idle');
    await dispatchWorkerMessage({ type: 'SET_SCREEN_POS', nx: 0.5, ny: 0.88 });
    stepFrame(50);
    expect(shadowMesh!.scale.x).toBeCloseTo(standingWidth, 5);
    expect(mat.opacity).toBeCloseTo(standingOpacity, 5);

    await dispatchWorkerMessage({ type: 'DISPOSE' });
  });

  it('resets groundedAnkleOffsetY when swapping models via LOAD_MODEL without DISPOSE', async () => {
    const THREEActual = await vi.importActual<typeof import('three')>('three');
    mockFootWorldY = 0.05;
    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 640,
      height: 640,
      dpr: 1,
      modelPath: '/models/model-a.vrm',
    });

    mockAnimApi.getState.mockReturnValue('idle');
    mockDeltaQueue = [0.016];
    await dispatchWorkerMessage({ type: 'SET_SCREEN_POS', nx: 0.5, ny: 0.88 });
    const stepFrame = (dtMs: number) => {
      const cb = rafQueue.shift();
      if (cb) {
        nowMs += dtMs;
        cb(nowMs);
      }
    };
    stepFrame(50);

    const sceneA = (mockRendererRender.mock.calls.at(-1) as unknown[] | undefined)?.[0] as {
      children: unknown[];
    };
    const shadowMesh = sceneA.children.find(
      (child): child is InstanceType<typeof THREEActual.Mesh> =>
        child instanceof THREEActual.Mesh && child.name === 'contactShadow',
    );
    expect(shadowMesh).toBeDefined();
    const mat = shadowMesh!.material as unknown as { opacity: number };
    const standingOpacity = mat.opacity;
    expect(standingOpacity).toBeGreaterThanOrEqual(0.45);

    // Swap to Model B with higher rest ankle offset (0.25 vs 0.05) without DISPOSE
    mockFootWorldY = 0.25;
    await dispatchWorkerMessage({ type: 'LOAD_MODEL', modelPath: '/models/model-b.vrm' });
    stepFrame(50);

    expect(mat.opacity).toBeCloseTo(standingOpacity, 5);
    mockFootWorldY = null;
    await dispatchWorkerMessage({ type: 'DISPOSE' });
  });

  it('D56 H1: SET_SCALE và RESIZE cập nhật setStrideScale với đúng avatarScale và bề rộng khung nhìn world', async () => {
    mockAnimApi.setStrideScale.mockClear();
    await dispatchWorkerMessage({
      type: 'INIT',
      canvas: {} as OffscreenCanvas,
      width: 960,
      height: 540,
      dpr: 1,
      modelPath: '/models/lyra.vrm',
    });

    await dispatchWorkerMessage({ type: 'SET_SCALE', scale: 0.6 });
    expect(mockAnimApi.setStrideScale).toHaveBeenLastCalledWith(0.6, expect.closeTo(5.5257, 3));

    await dispatchWorkerMessage({ type: 'RESIZE', width: 1080, height: 1080, dpr: 1 });
    expect(mockAnimApi.setStrideScale).toHaveBeenLastCalledWith(0.6, expect.closeTo(3.1082, 3));

    await dispatchWorkerMessage({ type: 'DISPOSE' });
  });
});
