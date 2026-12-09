import { defineComponent, h, KeepAlive, nextTick, ref } from "vue";
import { flushPromises, mount } from "@vue/test-utils";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const currentModelFormatRef = ref<"vrm" | "fbx" | null>("vrm");
const isWorkerActiveRef = ref(false);
const bridgeMocks = {
  isWorkerActive: isWorkerActiveRef,
  currentModelFormat: currentModelFormatRef,
  initRenderer: vi.fn(),
  resize: vi.fn(),
  setScreenPosition: vi.fn(),
  setScale: vi.fn(),
  setFacing: vi.fn(),
  lookAtScreenPoint: vi.fn(),
  setInspecting: vi.fn(),
  setThinking: vi.fn(),
  setLocomotionState: vi.fn(),
  stepLocomotion: vi.fn(),
  locomotionMoveTo: vi.fn(),
  locomotionTeleport: vi.fn(),
  locomotionJump: vi.fn(),
  locomotionStop: vi.fn(),
  locomotionSetWander: vi.fn(),
  onLocomotionSnapshot: vi.fn(() => () => {}),
  getLocomotionSnapshot: vi.fn(() => null),
  setDangleState: vi.fn(),
  playGesture: vi.fn(),
  getScreenBounds: vi.fn(() => ({ x: 10, y: 20, width: 100, height: 200 })),
  loadModel: vi.fn().mockResolvedValue(undefined),
  loadAnimationClips: vi.fn().mockResolvedValue({ loaded: ["idle", "walk"], failures: {} }),
  setFrameUpdate: vi.fn(),
  startRenderLoop: vi.fn(),
  stopRenderLoop: vi.fn(),
  setVisibility: vi.fn(),
  setRimState: vi.fn(),
  setEcoMode: vi.fn(),
  startAutoBlink: vi.fn(),
  startLipSync: vi.fn(),
  stopLipSync: vi.fn(),
  startAudioDrivenLipSync: vi.fn(),
  stopAudioDrivenLipSync: vi.fn(),
  onBargeIn: vi.fn(),
  triggerMotion: vi.fn(),
  setExpression: vi.fn(),
  updateLookAt: vi.fn(),
  updateExpressions: vi.fn(),
  setFaceTrackingActive: vi.fn(),
  syncClock: vi.fn(),
  scheduleChunk: vi.fn(),
  setVisemeTimeline: vi.fn(),
  flush: vi.fn(),
  resetVisemes: vi.fn(),
  dispose: vi.fn(),
};

vi.mock("../../src/composables/useAvatarWorkerBridge", () => ({
  useAvatarWorkerBridge: () => bridgeMocks,
}));

const faceDataRef = ref({
  isDetected: false,
  head: { yaw: 12, pitch: -5, roll: 0 },
  expressions: { happy: 0.8 },
});
const isTrackingRef = ref(false);
const startTrackingMock = vi.fn(async () => {
  isTrackingRef.value = true;
});
const stopTrackingMock = vi.fn(() => {
  isTrackingRef.value = false;
});
const captureFrameMock = vi.fn(() => "data:image/jpeg;base64,ABC");

vi.mock("../../src/composables/useFaceTracking", () => ({
  useFaceTracking: () => ({
    faceData: faceDataRef,
    isTracking: isTrackingRef,
    startTracking: startTrackingMock,
    stopTracking: stopTrackingMock,
    captureFrame: captureFrameMock,
  }),
}));

import VRMEngine from "../../src/components/VRMEngine.vue";

function dispatchPointer(el: EventTarget, type: string, init: MouseEventInit = {}) {
  const Ctor = typeof PointerEvent !== "undefined" ? PointerEvent : MouseEvent;
  el.dispatchEvent(new Ctor(type, { bubbles: true, cancelable: true, button: 0, ...init }));
}

describe("VRMEngine.vue — D30 branch coverage (paths, camera, drag/fling, resize, KeepAlive)", () => {
  let rafSeq = 0;
  let rafCallbacks = new Map<number, FrameRequestCallback>();

  function runRafFrames(count = 1) {
    for (let i = 0; i < count; i++) {
      const pending = Array.from(rafCallbacks.entries());
      rafCallbacks.clear();
      for (const [, cb] of pending) {
        cb(performance.now());
      }
    }
  }

  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers();
    rafSeq = 0;
    rafCallbacks = new Map();
    vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => {
      const id = ++rafSeq;
      rafCallbacks.set(id, cb);
      return id;
    });
    vi.stubGlobal("cancelAnimationFrame", (id: number) => {
      rafCallbacks.delete(id);
    });
    currentModelFormatRef.value = "vrm";
    isTrackingRef.value = false;
    faceDataRef.value = { isDetected: false, head: { yaw: 12, pitch: -5, roll: 0 }, expressions: { happy: 0.8 } };
    bridgeMocks.loadModel.mockResolvedValue(undefined);
  });

  afterEach(() => {
    vi.clearAllTimers();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("phân giải đúng tất cả dạng đường dẫn model (URL, file://, Windows path, /abs, models/, subfolder, bare, missing) và xử lý lỗi nạp", async () => {
    const cases: Array<{ cfg: Record<string, string>; expected: string }> = [
      { cfg: { filename: "https://cdn.example/a.vrm" }, expected: "https://cdn.example/a.vrm" },
      { cfg: { vrmModel: "file:///tmp/b.vrm" }, expected: "file:///tmp/b.vrm" },
      { cfg: { path: "C:\\models\\hero.vrm" }, expected: "file:///C:/models/hero.vrm" },
      { cfg: { mainModel: "/static/c.vrm" }, expected: "/static/c.vrm" },
      { cfg: { filename: "models/vrm/d.vrm" }, expected: "/models/vrm/d.vrm" },
      { cfg: { filename: "custom/e.vrm" }, expected: "/custom/e.vrm" },
      { cfg: { filename: "Lyra.vrm" }, expected: "/models/vrm/Lyra.vrm" },
    ];

    const wrapper = mount(VRMEngine, {
      props: { modelConfig: cases[0].cfg, fullScreen: false },
    });
    await flushPromises();
    // fullScreen=false -> initRenderer dùng đúng 400x700
    expect(bridgeMocks.initRenderer).toHaveBeenCalledWith(expect.anything(), 400, 700);
    expect(bridgeMocks.loadModel).toHaveBeenLastCalledWith(cases[0].expected);
    expect(bridgeMocks.loadAnimationClips).toHaveBeenCalled();

    for (let i = 1; i < cases.length; i++) {
      await wrapper.setProps({ modelConfig: cases[i].cfg });
      await flushPromises();
      expect(bridgeMocks.loadModel).toHaveBeenLastCalledWith(cases[i].expected);
    }

    // Thiếu đường dẫn model -> hiện lỗi loadError, không gọi loadModel thêm
    bridgeMocks.loadModel.mockClear();
    await wrapper.setProps({ modelConfig: {} });
    await flushPromises();
    expect(bridgeMocks.loadModel).not.toHaveBeenCalled();
    expect(wrapper.text()).toContain("No model path provided");

    // Lỗi không phải Error khi nạp model (format fbx -> không gọi loadAnimationClips)
    currentModelFormatRef.value = "fbx";
    bridgeMocks.loadAnimationClips.mockClear();
    bridgeMocks.loadModel.mockRejectedValueOnce("corrupt fbx");
    await wrapper.setProps({ modelConfig: { filename: "bad.fbx" } });
    await flushPromises();
    expect(wrapper.text()).toContain("corrupt fbx");
    expect(bridgeMocks.loadAnimationClips).not.toHaveBeenCalled();

    wrapper.unmount();
  });

  it("toggleCamera bật/tắt face tracking loop, ưu tiên gaze khi camera bật/inspect/thinking và trả captureFrameForAI", async () => {
    const wrapper = mount(VRMEngine, {
      props: { modelConfig: { filename: "Lyra.vrm" } },
    });
    await flushPromises();

    const vm = wrapper.vm as unknown as {
      toggleCamera: () => Promise<void>;
      captureFrameForAI: () => string | null;
      setThinking: (active: boolean) => void;
      inspectScreenPoint: (x: number, y: number) => void;
      clearInspection: () => void;
      startAudioLipSync: (analyser: AnalyserNode) => void;
      stopAudioLipSync: () => void;
      setExpression: (emotion: string) => void;
    };

    expect(vm.captureFrameForAI()).toBe("data:image/jpeg;base64,ABC");
    vm.startAudioLipSync({} as AnalyserNode);
    vm.stopAudioLipSync();
    vm.setExpression("happy");
    expect(bridgeMocks.startAudioDrivenLipSync).toHaveBeenCalledTimes(1);
    expect(bridgeMocks.stopAudioDrivenLipSync).toHaveBeenCalledTimes(1);
    expect(bridgeMocks.setExpression).toHaveBeenCalledWith("happy");

    const exposed = (wrapper.vm.$ as unknown as { exposed: typeof vm }).exposed;

    // Thinking mode -> pointer gaze nhìn thẳng (0, 4)
    // (dùng exposed giống ref cha ở WidgetApp vì setupState cũng có biến cục bộ setThinking)
    bridgeMocks.updateLookAt.mockClear();
    exposed.setThinking(true);
    runRafFrames(1);
    expect(bridgeMocks.updateLookAt).toHaveBeenCalledWith(0, 4);

    // Inspect screen point -> chặn pointer gaze
    exposed.setThinking(false);
    vm.inspectScreenPoint(0.25, 0.75);
    expect(bridgeMocks.setInspecting).toHaveBeenCalledWith(true);
    expect(bridgeMocks.lookAtScreenPoint).toHaveBeenCalledWith(0.25, 0.75);

    bridgeMocks.updateLookAt.mockClear();
    dispatchPointer(window, "pointermove", { clientX: 200, clientY: 100 });
    runRafFrames(1);
    expect(bridgeMocks.updateLookAt).not.toHaveBeenCalled();

    vm.clearInspection();
    expect(bridgeMocks.setInspecting).toHaveBeenLastCalledWith(false);
    expect(bridgeMocks.updateLookAt).toHaveBeenLastCalledWith(0, 0);

    // Bật camera -> chạy faceTrackingLoop: chưa thấy mặt thì bỏ qua, thấy mặt thì cập nhật lookAt (-yaw, pitch) & expressions
    bridgeMocks.updateLookAt.mockClear();
    await vm.toggleCamera();
    expect(startTrackingMock).toHaveBeenCalledTimes(1);
    expect(bridgeMocks.setFaceTrackingActive).toHaveBeenCalledWith(true);
    expect(bridgeMocks.updateLookAt).not.toHaveBeenCalled();

    faceDataRef.value = { isDetected: true, head: { yaw: 15, pitch: -4, roll: 0 }, expressions: { happy: 0.9 } };
    runRafFrames(1);
    expect(bridgeMocks.updateLookAt).toHaveBeenCalledWith(-15, -4);
    expect(bridgeMocks.updateExpressions).toHaveBeenCalledWith({ happy: 0.9 });

    // Tắt camera -> dừng tracking & huỷ RAF
    await vm.toggleCamera();
    expect(stopTrackingMock).toHaveBeenCalledTimes(1);
    expect(bridgeMocks.setFaceTrackingActive).toHaveBeenLastCalledWith(false);

    wrapper.unmount();
  });

  it("xử lý kéo/ném avatar (trái, phải, chậm), click ngắn, double-click, ResizeObserver và KeepAlive activate/deactivate", async () => {
    let resizeCb: (() => void) | null = null;
    const disconnectSpy = vi.fn();
    class FakeResizeObserver {
      constructor(cb: () => void) {
        resizeCb = cb;
      }
      observe() {}
      disconnect() {
        disconnectSpy();
      }
    }
    vi.stubGlobal("ResizeObserver", FakeResizeObserver);

    const active = ref(true);
    const Host = defineComponent({
      setup() {
        return () =>
          h(KeepAlive, null, {
            default: () =>
              active.value
                ? h(VRMEngine, {
                    modelConfig: { filename: "Lyra.vrm" },
                    screenPos: { x: 0.3, y: 1.0 },
                    avatarScale: 0.75,
                  })
                : null,
          });
      },
    });

    const wrapper = mount(Host);
    await flushPromises();

    // ResizeObserver kích resize
    bridgeMocks.resize.mockClear();
    resizeCb?.();
    expect(bridgeMocks.resize).toHaveBeenCalled();

    // Lấy phần tử canvas (hoặc container bắt pointer trên VRMEngine)
    const hitEl = wrapper.find(".vrm-hit-target").exists()
      ? wrapper.get(".vrm-hit-target").element
      : wrapper.get("canvas").element;

    // Click chuột phải (button !== 0) bị bỏ qua
    dispatchPointer(hitEl, "pointerdown", { button: 2, clientX: 100, clientY: 100 });
    dispatchPointer(window, "pointerup", { button: 2, clientX: 100, clientY: 100 });
    expect(bridgeMocks.triggerMotion).not.toHaveBeenCalled();

    // Click ngắn chuột trái -> triggerMotion
    dispatchPointer(hitEl, "pointerdown", { button: 0, clientX: 100, clientY: 100 });
    dispatchPointer(window, "pointerup", { button: 0, clientX: 101, clientY: 101 });
    expect(bridgeMocks.triggerMotion).toHaveBeenCalledTimes(1);

    // Kéo chuột sang phải nhanh -> setDangleState(true), thả -> setDangleState(false), playGesture('nod')
    dispatchPointer(hitEl, "pointerdown", { button: 0, clientX: 100, clientY: 200 });
    vi.advanceTimersByTime(16);
    dispatchPointer(window, "pointermove", { button: 0, clientX: 220, clientY: 200 });
    expect(bridgeMocks.setDangleState).toHaveBeenCalledWith(true, expect.any(Number));
    dispatchPointer(window, "pointerup", { button: 0, clientX: 220, clientY: 200 });
    expect(bridgeMocks.setDangleState).toHaveBeenLastCalledWith(false, 0);
    expect(bridgeMocks.playGesture).toHaveBeenCalledWith("nod");

    // Double-click trên canvas và dockToCorner('left'|'right'|'auto') -> chạy tới đúng góc đích & gọi triggerMotion
    const vrmExposed = (
      wrapper.findComponent(VRMEngine).vm.$ as unknown as {
        exposed: {
          dockToCorner: (corner?: "left" | "right" | "auto") => void;
          locomotionSnapshot: () => { x: number; y: number; state: string };
        };
      }
    ).exposed;
    const frameLoop = bridgeMocks.setFrameUpdate.mock.calls.at(-1)?.[0] as
      | ((dt: number) => void)
      | undefined;
    expect(typeof frameLoop).toBe("function");
    const stepLocomotion = () => {
      // Sau U33 (#78), fixedLocomotionStep kẹp dt <= MAX_FRAME_DELTA (0.05s) mỗi frame,
      // nên cần 120 bước (~6s mô phỏng) để nhân vật chạy hết quãng 0.08 <-> 0.90.
      for (let i = 0; i < 120; i++) frameLoop?.(0.05);
    };

    bridgeMocks.triggerMotion.mockClear();
    vrmExposed.dockToCorner("left");
    expect(bridgeMocks.triggerMotion).toHaveBeenCalledTimes(1);
    stepLocomotion();
    expect(vrmExposed.locomotionSnapshot().x).toBeCloseTo(0.08, 2);

    // Double-click khi đang ở góc trái (x < 0.5) -> né sang góc phải (0.9)
    await wrapper.get("canvas").trigger("dblclick");
    expect(bridgeMocks.triggerMotion).toHaveBeenCalledTimes(2);
    stepLocomotion();
    expect(vrmExposed.locomotionSnapshot().x).toBeCloseTo(0.9, 2);

    // Double-click khi đang ở góc phải (x >= 0.5) -> né sang góc trái (0.08)
    await wrapper.get("canvas").trigger("dblclick");
    expect(bridgeMocks.triggerMotion).toHaveBeenCalledTimes(3);
    stepLocomotion();
    expect(vrmExposed.locomotionSnapshot().x).toBeCloseTo(0.08, 2);

    // dockToCorner('auto') ở x < 0.5 giữ góc trái (0.08); sang 'right' (0.9) rồi 'auto' giữ góc phải (0.9)
    vrmExposed.dockToCorner("auto");
    stepLocomotion();
    expect(vrmExposed.locomotionSnapshot().x).toBeCloseTo(0.08, 2);
    vrmExposed.dockToCorner("right");
    stepLocomotion();
    expect(vrmExposed.locomotionSnapshot().x).toBeCloseTo(0.9, 2);
    vrmExposed.dockToCorner("auto");
    stepLocomotion();
    expect(vrmExposed.locomotionSnapshot().x).toBeCloseTo(0.9, 2);
    expect(bridgeMocks.triggerMotion).toHaveBeenCalledTimes(6);

    // KeepAlive deactivate -> stopRenderLoop + setVisibility(false)
    active.value = false;
    await nextTick();
    expect(bridgeMocks.stopRenderLoop).toHaveBeenCalled();
    expect(bridgeMocks.setVisibility).toHaveBeenCalledWith(false);

    // KeepAlive re-activate -> startRenderLoop + setVisibility(true)
    active.value = true;
    await nextTick();
    expect(bridgeMocks.startRenderLoop).toHaveBeenCalledTimes(2);
    expect(bridgeMocks.setVisibility).toHaveBeenLastCalledWith(true);

    wrapper.unmount();
    expect(disconnectSpy).toHaveBeenCalled();
    expect(bridgeMocks.dispose).toHaveBeenCalled();
  });

  it("releaseTo='home' (Cốc): thả ra thì đi bộ về lại screenPos, bấm đúp không né ra góc", async () => {
    const wrapper = mount(VRMEngine, {
      props: {
        modelConfig: { filename: "Lyra.vrm" },
        screenPos: { x: 0.5, y: 0.96 },
        avatarScale: 0.72,
        releaseTo: "home",
      },
    });
    await flushPromises();

    const exposed = (
      wrapper.vm.$ as unknown as {
        exposed: { locomotionSnapshot: () => { x: number; y: number; state: string } };
      }
    ).exposed;
    const frameLoop = bridgeMocks.setFrameUpdate.mock.calls.at(-1)?.[0] as
      | ((dt: number) => void)
      | undefined;
    expect(typeof frameLoop).toBe("function");
    const step = () => {
      for (let i = 0; i < 240; i++) frameLoop?.(0.05);
    };

    const hitEl = wrapper.find(".vrm-hit-target").exists()
      ? wrapper.get(".vrm-hit-target").element
      : wrapper.get("canvas").element;

    // Kéo nhanh sang trái tới sát mép rồi thả: bản desktop sẽ ném về góc trái (0.08)
    dispatchPointer(hitEl, "pointerdown", { button: 0, clientX: 500, clientY: 300 });
    vi.advanceTimersByTime(16);
    dispatchPointer(window, "pointermove", { button: 0, clientX: 20, clientY: 300 });
    expect(bridgeMocks.setDangleState).toHaveBeenCalledWith(true, expect.any(Number));
    expect(exposed.locomotionSnapshot().x).toBeLessThan(0.1);
    dispatchPointer(window, "pointerup", { button: 0, clientX: 20, clientY: 300 });
    expect(bridgeMocks.setDangleState).toHaveBeenLastCalledWith(false, 0);
    expect(bridgeMocks.playGesture).toHaveBeenCalledWith("nod");

    step();
    expect(exposed.locomotionSnapshot().x).toBeCloseTo(0.5, 2);

    // Bấm đúp: chỉ là một lần tương tác, vẫn đứng giữa
    bridgeMocks.triggerMotion.mockClear();
    await wrapper.get("canvas").trigger("dblclick");
    expect(bridgeMocks.triggerMotion).toHaveBeenCalledTimes(1);
    step();
    expect(exposed.locomotionSnapshot().x).toBeCloseTo(0.5, 2);

    wrapper.unmount();
  });
});
