import { defineComponent, h, nextTick } from 'vue';
import { mount } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  CupFpsMonitor,
  getCupFpsMonitor,
  installCupFpsMonitorIfEnabled,
  type CupFpsSample,
  type CupFpsSnapshot,
} from '../cupFpsMonitor';
import {
  CUP_FPS_WINDOW_MAX_SEC,
  CupFpsWindowRecorder,
  computeCupFpsWindowStats,
  computePercentile,
  formatCupFpsWindowLogLine,
  formatCupFpsWindowProgressLine,
  formatCupFpsWindowSummaryLines,
  parseCupFpsWindowSeconds,
  type CupFpsWindowSnapshot,
} from '../cupFpsWindow';
import { MockCupTransport } from '../CupTransport';
import CupApp from '../CupApp.vue';

vi.mock('../../composables/useSpeakerPlayback', () => ({
  useSpeakerPlayback: () => ({
    flush: vi.fn(),
    stop: vi.fn(),
    close: vi.fn(),
    enqueueSpeakerPayload: vi.fn().mockResolvedValue(undefined),
    getContext: vi.fn(() => null),
    getAnalyser: vi.fn(() => null),
  }),
}));

const VRMEngineStub = defineComponent({
  name: 'VRMEngine',
  props: ['modelConfig', 'fullScreen', 'screenPos', 'avatarScale', 'renderProfile'],
  setup() {
    return () => h('div', { 'data-testid': 'cup-vrm-engine' });
  },
});

function makeSample(
  fps: number,
  frameTimeMs: number,
  receivedAtMs: number,
  drawCalls = 8,
): CupFpsSample {
  const frameIntervalMs = fps > 0 ? Math.round((1000 / fps) * 10) / 10 : 0;
  return {
    currentFps: Math.round(fps * 10) / 10,
    frameTimeMs: Math.round(frameTimeMs * 10) / 10,
    drawCalls,
    frameIntervalMs,
    receivedAtMs,
  };
}

describe('K85 Phần A — cupFpsWindow & HUD tổng kết FPS theo cửa sổ thời gian (K74)', () => {
  beforeEach(() => {
    getCupFpsMonitor().reset();
  });

  afterEach(() => {
    getCupFpsMonitor().reset();
  });

  it('parseCupFpsWindowSeconds mặc định TẮT và chỉ bật khi URL có cả ?fps=1 và &fpswin=<số nguyên dương>', () => {
    expect(parseCupFpsWindowSeconds('')).toBeNull();
    expect(parseCupFpsWindowSeconds('?profile=pi')).toBeNull();
    expect(parseCupFpsWindowSeconds('?fps=1')).toBeNull();
    expect(parseCupFpsWindowSeconds('?fpswin=600')).toBeNull();
    expect(parseCupFpsWindowSeconds('?fps=0&fpswin=600')).toBeNull();
    expect(parseCupFpsWindowSeconds('?fps=false&fpswin=600')).toBeNull();
    expect(parseCupFpsWindowSeconds('?fps=1&fpswin=0')).toBeNull();
    expect(parseCupFpsWindowSeconds('?fps=1&fpswin=-10')).toBeNull();
    expect(parseCupFpsWindowSeconds('?fps=1&fpswin=600s')).toBeNull();
    expect(parseCupFpsWindowSeconds('?fps=1&fpswin=12.5')).toBeNull();

    expect(parseCupFpsWindowSeconds('?fps=1&fpswin=600')).toBe(600);
    expect(parseCupFpsWindowSeconds('?profile=pi&fps=true&fpswin=10')).toBe(10);
    expect(parseCupFpsWindowSeconds('?fps=on&fpswin=1')).toBe(1);
    expect(parseCupFpsWindowSeconds('?fps=1&fpswin=999999')).toBe(CUP_FPS_WINDOW_MAX_SEC);
  });

  it('computePercentile và computeCupFpsWindowStats tính chính xác p50/p95/min/max và lọc giá trị bất thường', () => {
    expect(computePercentile([], 50)).toBe(0);
    expect(computePercentile([Number.NaN, -5, Number.POSITIVE_INFINITY], 95)).toBe(0);
    expect(computePercentile([10, 20, 30, 40, 50], 0)).toBe(10);
    expect(computePercentile([10, 20, 30, 40, 50], 50)).toBe(30);
    expect(computePercentile([10, 20, 30, 40, 50], 95)).toBe(50);

    expect(computeCupFpsWindowStats([]).sampleCount).toBe(0);

    // 20 mẫu: 17 mẫu 25 FPS (40.0ms), 2 mẫu 24 FPS (41.7ms), 1 mẫu 20 FPS (50.0ms)
    const samples: CupFpsSample[] = [];
    for (let i = 0; i < 17; i++) {
      samples.push(makeSample(25, 10.2, 1000 + i * 1000));
    }
    samples.push(makeSample(24, 13.5, 18_000));
    samples.push(makeSample(24, 14.0, 19_000));
    samples.push(makeSample(20, 18.4, 20_000));

    const stats = computeCupFpsWindowStats(samples);
    expect(stats.sampleCount).toBe(20);
    expect(stats.validFrameIntervalCount).toBe(20);
    expect(stats.fpsP50).toBe(25);
    expect(stats.fpsMin).toBe(20);
    expect(stats.frameIntervalP50Ms).toBe(40);
    expect(stats.frameIntervalP95Ms).toBe(41.7);
    expect(stats.frameIntervalMaxMs).toBe(50);
    expect(stats.renderTimeP50Ms).toBe(10.2);
    expect(stats.renderTimeP95Ms).toBe(14);
    expect(stats.renderTimeMaxMs).toBe(18.4);

    // Mẫu FPS = 0 không đưa frameIntervalMs = 0 vào thống kê thời gian khung
    const withZero = computeCupFpsWindowStats([
      makeSample(0, 2.0, 1000),
      makeSample(25, 10.0, 2000),
    ]);
    expect(withZero.sampleCount).toBe(2);
    expect(withZero.validFrameIntervalCount).toBe(1);
    expect(withZero.fpsMin).toBe(0);
    expect(withZero.frameIntervalP50Ms).toBe(40);
  });

  it('CupFpsWindowRecorder đo đủ cửa sổ 600 giây (10 phút) từ mẫu đầu tiên rồi đóng băng bảng tổng kết', () => {
    const recorder = new CupFpsWindowRecorder(600);
    expect(recorder.getSnapshot().status).toBe('waiting');
    expect(formatCupFpsWindowProgressLine(recorder.getSnapshot())).toBe('Đo 600s: chờ mẫu đầu…');

    // Giả lập worker mất 15s đầu để nạp VRM rồi mới gửi mẫu đầu ở t0 = 15_000ms
    const t0 = 15_000;
    for (let sec = 0; sec <= 600; sec++) {
      const fps = sec === 120 ? 22 : sec % 40 === 0 ? 24 : 25;
      const renderMs = sec === 120 ? 16.5 : 10.8;
      const snap = recorder.recordSample(makeSample(fps, renderMs, t0 + sec * 1000));
      if (sec < 600) {
        expect(snap.status).toBe('collecting');
        expect(snap.elapsedSec).toBe(sec);
        expect(snap.remainingSec).toBe(600 - sec);
      } else {
        expect(snap.status).toBe('completed');
        expect(snap.elapsedSec).toBe(600);
        expect(snap.remainingSec).toBe(0);
        expect(snap.startedAtMs).toBe(t0);
        expect(snap.completedAtMs).toBe(t0 + 600_000);
      }
    }

    const doneSnap = recorder.getSnapshot();
    expect(recorder.isCompleted()).toBe(true);
    expect(doneSnap.stats.sampleCount).toBe(601);
    expect(doneSnap.stats.fpsP50).toBe(25);
    expect(doneSnap.stats.fpsMin).toBe(22);
    expect(doneSnap.stats.frameIntervalP50Ms).toBe(40);
    expect(doneSnap.stats.frameIntervalP95Ms).toBe(40);
    expect(doneSnap.stats.frameIntervalMaxMs).toBe(45.5);
    expect(doneSnap.stats.renderTimeMaxMs).toBe(16.5);

    // Mẫu xấu đến SAU khi hoàn tất bị bỏ qua hoàn toàn để bảng tổng kết giữ nguyên khi chụp grim
    const frozen = recorder.recordSample(makeSample(5, 99.9, t0 + 610_000));
    expect(frozen).toEqual(doneSnap);
    expect(recorder.getSnapshot().stats.sampleCount).toBe(601);
    expect(recorder.getSnapshot().stats.fpsMin).toBe(22);
    expect(recorder.getSnapshot().stats.frameIntervalMaxMs).toBe(45.5);

    const lines = formatCupFpsWindowSummaryLines(doneSnap);
    expect(lines).toEqual([
      'TỔNG KẾT FPS (600s · 601 mẫu)',
      'FPS: p50 25.0 · min 22.0',
      'Khung: p50 40.0ms · p95 40.0ms · max 45.5ms',
      'Vẽ: p50 10.8ms · p95 10.8ms · max 16.5ms',
    ]);
    expect(formatCupFpsWindowLogLine(doneSnap)).toContain(
      'WINDOW_DONE dur=600s samples=601 fps_p50=25.0 fps_min=22.0 frame_p50=40.0ms frame_p95=40.0ms frame_max=45.5ms',
    );
  });

  it('CupFpsWindowRecorder chốt an toàn khi chạm trần maxSamples', () => {
    const recorder = new CupFpsWindowRecorder(600, 3);
    recorder.recordSample(makeSample(25, 10, 1000));
    recorder.recordSample(makeSample(25, 10, 2000));
    const third = recorder.recordSample(makeSample(24, 11, 3000));
    expect(third.status).toBe('completed');
    expect(third.stats.sampleCount).toBe(3);
  });

  it('installCupFpsMonitorIfEnabled với ?fps=1&fpswin=5 chỉ log WINDOW_DONE đúng 1 lần và dọn sạch khi uninstall', () => {
    const listeners: Array<(ev: MessageEvent) => void> = [];
    class FakeWorker {
      addEventListener(type: string, cb: (ev: MessageEvent) => void) {
        if (type === 'message') listeners.push(cb);
      }
      emitMessage(data: unknown) {
        for (const cb of listeners) {
          cb({ data } as MessageEvent);
        }
      }
    }

    const fakeGlobal: {
      Worker?: new (u: string | URL, o?: WorkerOptions) => Worker;
      __LIVA_CUP_FPS__?: CupFpsSnapshot | null;
      __LIVA_CUP_FPS_WINDOW__?: CupFpsWindowSnapshot | null;
    } = {
      Worker: FakeWorker as unknown as new (u: string | URL, o?: WorkerOptions) => Worker,
    };

    const monitor = new CupFpsMonitor();
    const logs: string[] = [];
    let clockMs = 10_000;

    // Thiếu fps=1 -> tắt hoàn toàn dù có fpswin=5
    expect(
      installCupFpsMonitorIfEnabled({
        search: '?fpswin=5',
        target: fakeGlobal,
        monitor,
        log: (l) => logs.push(l),
        now: () => clockMs,
      }),
    ).toBeNull();
    expect(fakeGlobal.Worker).toBe(FakeWorker);
    expect(fakeGlobal.__LIVA_CUP_FPS_WINDOW__).toBeUndefined();

    // Bật ?fps=1&fpswin=5
    const uninstall = installCupFpsMonitorIfEnabled({
      search: '?profile=pi&fps=1&fpswin=5',
      target: fakeGlobal,
      monitor,
      log: (l) => logs.push(l),
      now: () => clockMs,
    });
    expect(typeof uninstall).toBe('function');
    expect(fakeGlobal.__LIVA_CUP_FPS_WINDOW__?.status).toBe('waiting');

    const w = new fakeGlobal.Worker!('avatarWorker.ts') as unknown as FakeWorker;
    w.emitMessage({ type: 'FPS_METRICS', currentFps: 25, frameTimeMs: 11.0, drawCalls: 8 });
    expect(fakeGlobal.__LIVA_CUP_FPS_WINDOW__?.status).toBe('collecting');

    clockMs = 15_000;
    w.emitMessage({ type: 'FPS_METRICS', currentFps: 24, frameTimeMs: 13.0, drawCalls: 8 });
    expect(fakeGlobal.__LIVA_CUP_FPS_WINDOW__?.status).toBe('completed');
    expect(fakeGlobal.__LIVA_CUP_FPS_WINDOW__?.stats.sampleCount).toBe(2);

    // Mẫu thêm sau khi hoàn tất không làm tăng log WINDOW_DONE
    clockMs = 18_000;
    w.emitMessage({ type: 'FPS_METRICS', currentFps: 10, frameTimeMs: 50.0, drawCalls: 8 });
    const doneLogs = logs.filter((l) => l.includes('WINDOW_DONE'));
    expect(doneLogs.length).toBe(1);
    expect(doneLogs[0]).toContain('dur=5s samples=2');
    expect(fakeGlobal.__LIVA_CUP_FPS_WINDOW__?.stats.fpsMin).toBe(24);

    uninstall!();
    expect(fakeGlobal.Worker).toBe(FakeWorker);
    expect(fakeGlobal.__LIVA_CUP_FPS_WINDOW__).toBeUndefined();
    expect(monitor.getWindowSnapshot()).toBeNull();
  });

  it('CupApp.vue hiển thị tiến độ cửa sổ đo và chốt bảng tổng kết trên HUD mà không gửi dữ liệu qua transport', async () => {
    const transport = new MockCupTransport();
    const sendFrameSpy = vi.spyOn(transport, 'sendFrame');
    const wrapper = mount(CupApp, {
      props: { transport, renderProfile: 'pi', fpsHud: true, fpsWindowSec: 10 },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });
    await nextTick();

    expect(wrapper.find('[data-testid="cup-fps-window-progress"]').text()).toBe(
      'Đo 10s: chờ mẫu đầu…',
    );
    expect(wrapper.find('[data-testid="cup-fps-window-summary"]').exists()).toBe(false);

    // Giữa cửa sổ
    getCupFpsMonitor().recordSample(makeSample(25, 10.5, 1000));
    getCupFpsMonitor().recordSample(makeSample(24, 12.0, 6000));
    await nextTick();
    expect(wrapper.find('[data-testid="cup-fps-window-progress"]').text()).toBe(
      'Đo 5/10s · 2 mẫu · p50 24.0 FPS',
    );
    expect(wrapper.find('[data-testid="cup-fps-window-summary"]').exists()).toBe(false);

    // Kết thúc cửa sổ 10s
    getCupFpsMonitor().recordSample(makeSample(25, 11.2, 11_000));
    await nextTick();

    const hud = wrapper.find('[data-testid="cup-fps-hud"]');
    expect(hud.classes()).toContain('cup-fps-hud--summary');
    const summary = wrapper.find('[data-testid="cup-fps-window-summary"]');
    expect(summary.exists()).toBe(true);
    expect(summary.text()).toContain('TỔNG KẾT FPS (10s · 3 mẫu)');
    expect(summary.text()).toContain('FPS: p50 25.0 · min 24.0');
    expect(summary.text()).toContain('Khung: p50 40.0ms · p95 41.7ms · max 41.7ms');
    expect(summary.text()).toContain('Vẽ: p50 11.2ms · p95 12.0ms · max 12.0ms');

    // Mẫu xấu sau đó không thay đổi bảng tổng kết và không gửi gì qua transport
    getCupFpsMonitor().recordSample(makeSample(3, 95.0, 20_000));
    await nextTick();
    expect(wrapper.find('[data-testid="cup-fps-window-summary"]').text()).toContain(
      'TỔNG KẾT FPS (10s · 3 mẫu)',
    );
    expect(sendFrameSpy).not.toHaveBeenCalled();

    wrapper.unmount();
  });
});
