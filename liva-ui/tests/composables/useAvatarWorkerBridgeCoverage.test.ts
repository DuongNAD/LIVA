import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { computed, defineComponent, h, ref } from "vue";
import { mount } from "@vue/test-utils";

const { fallbackMock, loggerErrorMock } = vi.hoisted(() => ({
  fallbackMock: {
    currentModelFormat: { value: null as string | null },
    vrm: { value: null },
    scene: {},
    camera: {},
    renderer: null,
    initRenderer: vi.fn(),
    loadModel: vi.fn().mockResolvedValue(undefined),
    loadAnimationClips: vi.fn().mockResolvedValue({ loaded: ["idle"], failures: {} }),
    hasAnimationClip: vi.fn(() => true),
    resize: vi.fn(),
    setScreenPosition: vi.fn(),
    setScale: vi.fn(),
    setFacing: vi.fn(),
    setLocomotionState: vi.fn(),
    setDangleState: vi.fn(),
    playGesture: vi.fn(),
    setInspecting: vi.fn(),
    setThinking: vi.fn(),
    lookAtScreenPoint: vi.fn(() => ({ direction: 1 as const, yaw: 5, pitch: -2 })),
    getScreenPosition: vi.fn(() => ({ x: 0.25, y: 0.75 })),
    getScreenBounds: vi.fn(() => ({ x: 10, y: 20, width: 100, height: 200 })),
    setFrameUpdate: vi.fn(),
    startRenderLoop: vi.fn(),
    stopRenderLoop: vi.fn(),
    startAutoBlink: vi.fn(),
    startLipSync: vi.fn(),
    stopLipSync: vi.fn(),
    startAudioDrivenLipSync: vi.fn(),
    stopAudioDrivenLipSync: vi.fn(),
    onBargeIn: vi.fn(),
    triggerMotion: vi.fn(),
    updateLookAt: vi.fn(),
    updateExpressions: vi.fn(),
    setFaceTrackingActive: vi.fn(),
    getSaccadeOffset: vi.fn(() => ({ yaw: 0.3, pitch: -0.2 })),
    setSaccadesEnabled: vi.fn(),
    triggerSaccade: vi.fn(),
    dispose: vi.fn(),
  },
  loggerErrorMock: vi.fn(),
}));

vi.mock("../../src/composables/use3DModel", () => ({
  use3DModel: () => fallbackMock,
}));

vi.mock("../../src/utils/logger", () => ({
  logger: {
    info: vi.fn(),
    warn: vi.fn(),
    debug: vi.fn(),
    error: loggerErrorMock,
  },
}));

import {
  calculateClockOffset,
  wireAudioClockToBridge,
  WorkerTimelineQueue,
  WorkerVisemeEvaluator,
  useAvatarWorkerBridge,
} from "../../src/composables/useAvatarWorkerBridge";

function createFakeWorker() {
  return {
    postMessage: vi.fn(),
    terminate: vi.fn(),
    onmessage: null as ((e: MessageEvent) => void) | null,
    onerror: null as ((e: ErrorEvent) => void) | null,
  };
}

function setupOffscreenSupport() {
  const g = globalThis as Record<string, unknown>;
  const origWorker = g.Worker;
  const origOffscreen = g.OffscreenCanvas;
  const origTransfer = HTMLCanvasElement.prototype.transferControlToOffscreen;

  class StubOffscreenCanvas {}
  g.Worker = vi.fn();
  g.OffscreenCanvas = StubOffscreenCanvas;
  HTMLCanvasElement.prototype.transferControlToOffscreen = vi.fn(
    () => new StubOffscreenCanvas() as unknown as OffscreenCanvas,
  );

  return () => {
    g.Worker = origWorker;
    g.OffscreenCanvas = origOffscreen;
    HTMLCanvasElement.prototype.transferControlToOffscreen = origTransfer;
  };
}

describe("useAvatarWorkerBridge full coverage", () => {
  let restoreOffscreen: (() => void) | null = null;
  let rafQueue: FrameRequestCallback[] = [];
  let rafIdCounter = 0;

  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers();
    fallbackMock.currentModelFormat.value = null;
    restoreOffscreen = setupOffscreenSupport();
    rafQueue = [];
    rafIdCounter = 0;
    vi.spyOn(window, "requestAnimationFrame").mockImplementation((cb: FrameRequestCallback) => {
      rafQueue.push(cb);
      rafIdCounter += 1;
      return rafIdCounter;
    });
    vi.spyOn(window, "cancelAnimationFrame").mockImplementation(() => {});
  });

  afterEach(() => {
    restoreOffscreen?.();
    restoreOffscreen = null;
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("covers calculateClockOffset, wireAudioClockToBridge, WorkerTimelineQueue, and WorkerVisemeEvaluator", () => {
    const audioCtx = { currentTime: 10.0 } as AudioContext;
    expect(calculateClockOffset(audioCtx, 2000)).toBeCloseTo(8.0);
    expect(calculateClockOffset(audioCtx, 2000, 1000)).toBeCloseTo(7.0);
    vi.spyOn(performance, "now").mockReturnValue(500);
    const dynamicOffset = calculateClockOffset(audioCtx);
    expect(Number.isFinite(dynamicOffset)).toBe(true);

    const bridgeStub = {
      syncClock: vi.fn(),
      scheduleChunk: vi.fn(),
      setVisemeTimeline: vi.fn(),
      flush: vi.fn(),
    };
    const wired = wireAudioClockToBridge(audioCtx, bridgeStub);
    wired.onPlaybackStarted();
    wired.onChunkScheduled({ startTimeSec: 1.0, durationSec: 0.5 });
    wired.onVisemeReceived(2, [{ v: "aa", tMs: 0 }]);
    wired.onFlushReceived(9);
    expect(bridgeStub.syncClock).toHaveBeenCalledTimes(2);
    expect(bridgeStub.scheduleChunk).toHaveBeenCalledWith(1.0, 0.5);
    expect(bridgeStub.setVisemeTimeline).toHaveBeenCalledWith(2, [{ v: "aa", tMs: 0 }]);
    expect(bridgeStub.flush).toHaveBeenCalledWith(9);

    // WorkerTimelineQueue branches
    const tq = new WorkerTimelineQueue();
    expect(tq.currentViseme(0.5)).toBeNull();
    tq.setPending([
      { v: "aa", tMs: 50 },
      { v: "oh", tMs: 200 },
    ]);
    tq.noteChunkScheduled(1.0, 0.4);
    // Extend active chunk within 0.2s gap when pending is null
    tq.noteChunkScheduled(1.5, 0.5);
    expect(tq.currentViseme(1.01)).toBeNull(); // before first cue tMs=50
    expect(tq.currentViseme(1.1)).toBe("aa");
    expect(tq.currentViseme(1.25)).toBe("oh");

    // Push later chunk so first record gets pruned when ctxTimeSec advances > endSec + 1.0
    tq.setPending([{ v: "ee", tMs: 0 }]);
    tq.noteChunkScheduled(5.0, 0.5);
    expect(tq.currentViseme(5.1)).toBe("ee");
    tq.reset();
    expect(tq.currentViseme(5.1)).toBeNull();

    // WorkerVisemeEvaluator branches
    const ev = new WorkerVisemeEvaluator();
    expect(ev.evaluate(1000, 0.016)).toEqual({ aa: 0, oh: 0, ee: 0, ih: 0, ou: 0 });
    ev.syncClock(0);
    expect(ev.getCurrentAudioTime(2000)).toBeCloseTo(2.0);
    ev.setTimeline([
      { v: "aa", tMs: 0 },
      { v: "nil", tMs: 100 },
    ]);
    ev.scheduleChunk(1.0, 0.5);
    const wAa = ev.evaluate(1050, 0.02);
    expect(wAa.aa).toBeGreaterThan(0);
    const wNil = ev.evaluate(1150, 0.02);
    expect(wNil.aa).toBeGreaterThan(0);
    const wSilence = ev.evaluate(3000, 0.02);
    expect(wSilence.aa).toBeLessThan(wAa.aa);
    ev.flush();
    expect(ev.evaluate(1050, 0.02)).toEqual({ aa: 0, oh: 0, ee: 0, ih: 0, ou: 0 });
  });

  it("handles initBridge errors, re-initialization, and fallback delegation when forceFallback=true", async () => {
    const onError = vi.fn();
    const canvas = document.createElement("canvas");

    // 1. forceFallback delegates EVERY method cleanly to lazy-loaded use3DModel fallback:
    // ops called before import('./use3DModel') resolves are queued and replayed in FIFO order.
    const fb = useAvatarWorkerBridge({ forceFallback: true, width: ref(640), height: ref(480) });
    expect(fb.initBridge(canvas)).toBe(false);
    fb.initRenderer(canvas, 640, 480);
    fb.resize(320, 240);
    fb.setScreenPosition(0.3, 0.4);
    fb.setScale(0.9);
    fb.setFacing(-1, true);
    fb.setLocomotionState("walk", 0.6);
    fb.setDangleState(true, 12);
    fb.playGesture("wave");
    fb.setInspecting(true);
    fb.setThinking(true);
    // Settling the lazy dynamic import flushes all queued ops above in FIFO order
    await fb.loadModel("m.vrm");
    expect(fallbackMock.initRenderer).toHaveBeenCalledWith(canvas, 640, 480);
    expect(fallbackMock.resize).toHaveBeenCalledWith(320, 240);
    expect(fallbackMock.setScreenPosition).toHaveBeenCalledWith(0.3, 0.4);
    expect(fallbackMock.setScale).toHaveBeenCalledWith(0.9);
    expect(fallbackMock.setFacing).toHaveBeenCalledWith(-1, true);
    expect(fallbackMock.setLocomotionState).toHaveBeenCalledWith("walk", 0.6);
    expect(fallbackMock.setDangleState).toHaveBeenCalledWith(true, 12);
    expect(fallbackMock.playGesture).toHaveBeenCalledWith("wave");
    expect(fallbackMock.setInspecting).toHaveBeenCalledWith(true);
    expect(fallbackMock.setThinking).toHaveBeenCalledWith(true);
    // Once lazy fallback is loaded, synchronous getters & methods delegate directly
    expect(fb.lookAtScreenPoint(0.2, 0.3)).toEqual({ direction: 1, yaw: 5, pitch: -2 });
    expect(fb.lookAtScreenPoint(0.2, 0.3, { x: 0.1, y: 0.1 })).toEqual({ direction: 1, yaw: 5, pitch: -2 });
    expect(fb.getScreenPosition()).toEqual({ x: 0.25, y: 0.75 });
    expect(fb.getScreenBounds()).toEqual({ x: 10, y: 20, width: 100, height: 200 });
    fb.setFrameUpdate(vi.fn());
    fb.startRenderLoop();
    fb.stopRenderLoop();
    fb.startAutoBlink();
    fb.startLipSync();
    fb.stopLipSync();
    const fakeAnalyser = { fftSize: 256, smoothingTimeConstant: 0.4, frequencyBinCount: 128 } as AnalyserNode;
    fb.startAudioDrivenLipSync(fakeAnalyser);
    fb.stopAudioDrivenLipSync();
    fb.onBargeIn();
    fb.triggerMotion();
    fb.updateLookAt(1, 2);
    fb.updateExpressions({ happy: 0.5, sad: 0, surprised: 0, angry: 0, blink: 0, blinkLeft: 0, blinkRight: 0, mouthOpen: 0, browUpLeft: 0, browUpRight: 0 });
    fb.setFaceTrackingActive(true);
    expect(fb.getSaccadeOffset()).toEqual({ yaw: 0.3, pitch: -0.2 });
    fb.setSaccadesEnabled(false);
    fb.triggerSaccade(0.1, 0.2);
    await fb.loadModel("m.vrm", vi.fn());
    await fb.loadAnimationClips();
    await fb.loadAnimationClips({ walk: "w.fbx" });
    expect(fb.hasAnimationClip("idle")).toBe(true);
    fb.currentModelFormat.value = "vrm";
    expect(fb.currentModelFormat.value).toBe("vrm");
    fb.dispose();

    expect(fallbackMock.initRenderer).toHaveBeenCalledTimes(1);
    expect(fallbackMock.loadModel).toHaveBeenCalledTimes(2);
    expect(fallbackMock.loadAnimationClips).toHaveBeenCalledTimes(2);
    expect(fallbackMock.dispose).toHaveBeenCalledTimes(1);

    // 1b. dispose() while lazy import('./use3DModel') is still pending disposes without replaying stale ops
    fallbackMock.initRenderer.mockClear();
    fallbackMock.dispose.mockClear();
    const fbDisposedEarly = useAvatarWorkerBridge({ forceFallback: true });
    fbDisposedEarly.initRenderer(canvas, 320, 240);
    fbDisposedEarly.dispose();
    await vi.dynamicImportSettled();
    expect(fallbackMock.initRenderer).not.toHaveBeenCalled();
    expect(fallbackMock.dispose).toHaveBeenCalledTimes(1);

    // 2. Null canvas and workerFactory throwing & transferControlToOffscreen throwing
    const badBridge = useAvatarWorkerBridge({
      workerFactory: () => {
        throw new Error("worker spawn failed");
      },
      onError,
    });
    expect(badBridge.initBridge(null)).toBe(false);
    expect(badBridge.error.value).toBe("Target canvas element is null");

    badBridge.initRenderer(canvas, 400, 700);
    expect(badBridge.error.value).toBe("worker spawn failed");
    expect(onError).toHaveBeenCalled();

    // Trigger catch inside initBridge AFTER workerRef.value = worker (via computed modelPath throwing on line 664)
    const lateFailWorker = createFakeWorker();
    const transferFailBridge = useAvatarWorkerBridge({
      workerFactory: () => lateFailWorker as unknown as Worker,
      modelPath: computed<string>(() => {
        throw new Error("late init boom");
      }),
      onError,
    });
    expect(transferFailBridge.initBridge(canvas)).toBe(false);
    expect(lateFailWorker.terminate).toHaveBeenCalledTimes(1);
    expect(transferFailBridge.error.value).toBe("late init boom");
  });

  it("covers full active-worker lifecycle, message handling, RAF/audio loops, and dispose modes", async () => {
    const fakeWorker = createFakeWorker();
    const onReady = vi.fn();
    const onBoundsUpdated = vi.fn();
    const onFpsMetrics = vi.fn();
    const onError = vi.fn();

    const canvas = document.createElement("canvas");
    const bridge = useAvatarWorkerBridge({
      canvas: ref(canvas),
      width: 500,
      height: 800,
      dpr: 1.5,
      modelPath: "hero.vrm",
      workerFactory: () => fakeWorker as unknown as Worker,
      onReady,
      onBoundsUpdated,
      onFpsMetrics,
      onError,
    });

    bridge.initRenderer(canvas, 500, 800);
    expect(bridge.isWorkerActive.value).toBe(true);
    expect(fakeWorker.postMessage).toHaveBeenCalledWith(
      expect.objectContaining({ type: "INIT", width: 500, height: 800, dpr: 1.5, modelPath: "hero.vrm" }),
      expect.any(Array),
    );
    // Second initRenderer when already transferred triggers RESIZE
    bridge.initRenderer(canvas, 600, 900);
    expect(fakeWorker.postMessage).toHaveBeenCalledWith({ type: "RESIZE", width: 600, height: 900, dpr: 1 });

    // Worker messages
    fakeWorker.onmessage!(new MessageEvent("message", { data: null }));
    fakeWorker.onmessage!(new MessageEvent("message", { data: { type: "READY", format: "vrm", hasClips: true } }));
    expect(onReady).toHaveBeenCalledWith({ format: "vrm", hasClips: true });
    expect(bridge.currentModelFormat.value).toBe("vrm");

    const progressCb = vi.fn();
    const loadPromise = bridge.loadModel("next.vrm", progressCb);
    fakeWorker.onmessage!(new MessageEvent("message", { data: { type: "LOAD_PROGRESS", progress: 42 } }));
    expect(progressCb).toHaveBeenCalledWith(42);
    fakeWorker.onmessage!(new MessageEvent("message", { data: { type: "MODEL_LOADED", format: "fbx", hasClips: false } }));
    await loadPromise;
    expect(bridge.modelFormat.value).toBe("fbx");

    const clipsPromise = bridge.loadAnimationClips({ walk: "walk.fbx" });
    fakeWorker.onmessage!(new MessageEvent("message", {
      data: { type: "ANIMATIONS_LOADED", loaded: ["walk"], failures: { jump: "missing" } },
    }));
    const clipsRes = await clipsPromise;
    expect(clipsRes.loaded).toEqual(["walk"]);
    expect(bridge.hasAnimationClip("walk")).toBe(true);

    fakeWorker.onmessage!(new MessageEvent("message", {
      data: { type: "BOUNDS_UPDATED", bounds: { x: 1, y: 2, width: 30, height: 40 } },
    }));
    expect(onBoundsUpdated).toHaveBeenCalledWith({ x: 1, y: 2, width: 30, height: 40 });
    expect(bridge.getScreenBounds()).toEqual({ x: 1, y: 2, width: 30, height: 40 });

    fakeWorker.onmessage!(new MessageEvent("message", {
      data: { type: "FPS_METRICS", currentFps: 59, drawCalls: 18, frameTimeMs: 4.2 },
    }));
    expect(onFpsMetrics).toHaveBeenCalled();

    // Error message rejects pending loadModel promise + onerror handler
    const failLoad = bridge.loadModel("bad.vrm");
    fakeWorker.onmessage!(new MessageEvent("message", {
      data: { type: "ERROR", message: "bad mesh", stack: "trace" },
    }));
    await expect(failLoad).rejects.toThrow("bad mesh");

    fakeWorker.onerror!({ error: new Error("crash"), message: "crash" } as unknown as ErrorEvent);
    fakeWorker.onerror!({ message: "plain error" } as unknown as ErrorEvent);
    expect(onError).toHaveBeenCalled();

    // All outbound command methods
    bridge.setScreenPosition(0.4, 0.6);
    expect(bridge.getScreenPosition()).toEqual({ x: 0.4, y: 0.6 });
    bridge.setScale(1.2);
    bridge.setFacing(1, false);
    bridge.setLocomotionState("idle", 0);
    bridge.setDangleState(false);
    bridge.playGesture("nod");
    bridge.setInspecting(false);
    bridge.setThinking(false);
    expect(bridge.lookAtScreenPoint(0.6, 0.7)).toEqual({ direction: 1, yaw: 18, pitch: 7 });
    expect(bridge.lookAtScreenPoint(0.2, 0.3, { x: 0.1, y: 0.1 })).toEqual({ direction: -1, yaw: -27, pitch: -28 });
    bridge.startAutoBlink();
    bridge.startLipSync();
    bridge.stopLipSync();
    bridge.triggerMotion();
    bridge.lookAt(5, -5);
    bridge.updateExpressions({ happy: 0.2, sad: 0, surprised: 0, angry: 0, blink: 0, blinkLeft: 0, blinkRight: 0, mouthOpen: 0, browUpLeft: 0, browUpRight: 0 });
    bridge.setFaceTrackingActive(false);
    expect(bridge.getSaccadeOffset()).toEqual({ yaw: 0, pitch: 0 });
    bridge.setSaccadesEnabled(false);
    expect(bridge.getSaccadeOffset()).toEqual({ yaw: 0, pitch: 0 });
    bridge.syncClock(1.5);
    bridge.scheduleChunk(0.2, 0.4);
    bridge.setVisemeTimeline(1, [{ v: "aa", tMs: 0 }]);
    bridge.sendAudioRms(new Float32Array(5));
    bridge.resetVisemes();
    bridge.setVisibility(true);
    bridge.onBargeIn();

    // Bridge frame update loop + audio analysis loop
    const frameSpy = vi.fn();
    bridge.setFrameUpdate(frameSpy);
    bridge.startRenderLoop();
    const bridgeLoopFn = rafQueue[rafQueue.length - 1];
    bridgeLoopFn(1016);
    bridge.setFrameUpdate(null);
    bridgeLoopFn(1032);
    expect(frameSpy).toHaveBeenCalledTimes(1);
    bridge.stopRenderLoop();

    let highAmp = 240;
    const analyser = {
      fftSize: 0,
      smoothingTimeConstant: 0,
      frequencyBinCount: 128,
      getByteFrequencyData: vi.fn((arr: Uint8Array) => arr.fill(highAmp)),
    } as unknown as AnalyserNode;
    bridge.startAudioDrivenLipSync(analyser);
    const audioLoopFn = rafQueue[rafQueue.length - 1];
    audioLoopFn(100);
    highAmp = 0; // below dead zone -> decay factor branch
    audioLoopFn(116);
    bridge.stopAudioDrivenLipSync();
    audioLoopFn(132); // early return when analyser cleared

    // postMessage throws branch
    fakeWorker.postMessage.mockImplementationOnce(() => {
      throw new Error("detached");
    });
    bridge.setVisibility(false);
    expect(loggerErrorMock).toHaveBeenCalled();

    // Non-mocked terminate() triggers 200ms setTimeout cleanup & catches terminate throw
    const nonMockTerminate = () => {
      throw new Error("already closed");
    };
    const workerObj = createFakeWorker();
    const rawWorkerBridge = useAvatarWorkerBridge({
      workerFactory: () =>
        Object.assign(workerObj, { terminate: nonMockTerminate }) as unknown as Worker,
    });
    rawWorkerBridge.initBridge(canvas);
    rawWorkerBridge.dispose();
    vi.advanceTimersByTime(200);

    // Re-init existing worker triggers dispose() first, plus onUnmounted(dispose) inside Vue
    const Comp = defineComponent({
      setup() {
        const b = useAvatarWorkerBridge({
          workerFactory: () => createFakeWorker() as unknown as Worker,
        });
        b.initBridge(canvas);
        b.initBridge(canvas); // disposes previous worker
        return () => h("div");
      },
    });
    const mounted = mount(Comp);
    mounted.unmount();
    bridge.dispose();
  });
});
