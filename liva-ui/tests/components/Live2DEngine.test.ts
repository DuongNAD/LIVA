import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";

const { startRandomMotionMock } = vi.hoisted(() => ({
  startRandomMotionMock: vi.fn(),
}));

vi.mock("pixi.js", () => {
  class Application {
    stage = {
      addChild: vi.fn(),
    };
    destroy = vi.fn();
  }
  return {
    Application,
  };
});

vi.mock("pixi-live2d-display/cubism2", () => {
  const Live2DModel = {
    from: vi.fn().mockResolvedValue({
      scale: { set: vi.fn() },
      x: 0,
      y: 0,
      on: vi.fn(),
      internalModel: {
        motionManager: {
          startRandomMotion: startRandomMotionMock,
        },
      },
    }),
  };
  return {
    Live2DModel,
  };
});

import Live2DEngine from "../../src/components/Live2DEngine.vue";

describe("Live2DEngine.vue", () => {
  let rafCallback: FrameRequestCallback | null = null;
  let nextRafId = 0;

  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers();
    rafCallback = null;
    nextRafId = 0;
    vi.spyOn(window, "requestAnimationFrame").mockImplementation((cb: FrameRequestCallback) => {
      rafCallback = cb;
      nextRafId += 1;
      return nextRafId;
    });
    vi.spyOn(window, "cancelAnimationFrame").mockImplementation(() => {});
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("should mount, initialize Live2D engine, and trigger random lip-sync branch when Math.random > 0.95", async () => {
    vi.spyOn(Math, "random").mockReturnValue(0.99);

    const wrapper = mount(Live2DEngine, {
      props: {
        modelConfig: { filename: "pio.json" },
      },
    });

    expect(wrapper.exists()).toBe(true);

    await vi.advanceTimersByTimeAsync(150);
    await flushPromises();

    // Call public methods exposed
    wrapper.vm.triggerMotion();
    wrapper.vm.startLipSync();
    wrapper.vm.stopLipSync();
    expect(startRandomMotionMock).toHaveBeenCalledTimes(2);
    startRandomMotionMock.mockClear();

    const dummyData = new Float32Array([0.1, 0.2]);
    const mockAudioContext = { currentTime: 0 } as { currentTime: number };
    wrapper.vm.playPrecalculatedLipSync(dummyData, 0, mockAudioContext as unknown as AudioContext);

    // Math.random() === 0.99 (> 0.95) triggers startRandomMotion inside lipSyncLoop
    expect(startRandomMotionMock).toHaveBeenCalledTimes(1);
    expect(rafCallback).not.toBeNull();

    // Advance past dummyData.length / 60s to hit auto-cancel branch in lipSyncLoop
    mockAudioContext.currentTime = 1.0;
    rafCallback!(1000);
    expect(window.cancelAnimationFrame).toHaveBeenCalled();

    wrapper.vm.stopAudioLipSync();
    wrapper.unmount();
  });

  it("handles elapsed < 0 early return and skips motion when Math.random <= 0.95", async () => {
    vi.spyOn(Math, "random").mockReturnValue(0.5);

    const wrapper = mount(Live2DEngine, {
      props: {
        modelConfig: { filename: "pio.json" },
      },
    });

    await vi.advanceTimersByTimeAsync(150);
    await flushPromises();
    startRandomMotionMock.mockClear();

    const dummyData = new Float32Array([0.1, 0.2, 0.3, 0.4]);
    const mockAudioContext = { currentTime: -0.1 } as { currentTime: number };
    wrapper.vm.playPrecalculatedLipSync(dummyData, 0, mockAudioContext as unknown as AudioContext);

    // elapsed < 0 returns early without calling startRandomMotion
    expect(startRandomMotionMock).not.toHaveBeenCalled();
    expect(rafCallback).not.toBeNull();

    // Next frame inside valid audio window with Math.random() === 0.5 (<= 0.95) skips startRandomMotion
    mockAudioContext.currentTime = 0;
    rafCallback!(16.7);
    expect(startRandomMotionMock).not.toHaveBeenCalled();

    wrapper.vm.stopAudioLipSync();
    wrapper.unmount();
  });
});
