import { defineComponent, h, nextTick } from 'vue';
import { mount } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  computeP95Ms,
  CupFpsMonitor,
  formatCupFpsHudLine,
  getCupFpsMonitor,
  installCupFpsMonitorIfEnabled,
  isCupFpsHudEnabled,
  parseWorkerFpsMetricsMessage,
  type CupFpsSnapshot,
} from '../cupFpsMonitor';
import { computeMinFrameIntervalMs, CUP_PI_MAX_FPS } from '../cupRenderProfile';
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

describe('M47 PI-PERF-CHECKLIST — cupFpsMonitor & ngưỡng 50 Hz', () => {
  beforeEach(() => {
    getCupFpsMonitor().reset();
  });

  afterEach(() => {
    getCupFpsMonitor().reset();
  });

  it('giữ nguyên CUP_PI_MAX_FPS = 30 (khoảng 33 ms → 25 FPS ổn định trên màn 50 Hz, không hạ xuống 25)', () => {
    expect(CUP_PI_MAX_FPS).toBe(30);
    expect(computeMinFrameIntervalMs(CUP_PI_MAX_FPS)).toBe(33);
  });

  it('isCupFpsHudEnabled mặc định TẮT và chỉ bật khi query có ?fps=1/true/on', () => {
    expect(isCupFpsHudEnabled('')).toBe(false);
    expect(isCupFpsHudEnabled('?profile=pi')).toBe(false);
    expect(isCupFpsHudEnabled('?profile=pi&fps=0')).toBe(false);
    expect(isCupFpsHudEnabled('?fps=false')).toBe(false);
    expect(isCupFpsHudEnabled('?fps=1')).toBe(true);
    expect(isCupFpsHudEnabled('?profile=pi&fps=1')).toBe(true);
    expect(isCupFpsHudEnabled('?fps=TRUE')).toBe(true);
    expect(isCupFpsHudEnabled('?fps=on')).toBe(true);
  });

  it('parseWorkerFpsMetricsMessage chỉ chấp nhận thông điệp FPS_METRICS hợp lệ', () => {
    expect(parseWorkerFpsMetricsMessage(null)).toBeNull();
    expect(parseWorkerFpsMetricsMessage({ type: 'READY' })).toBeNull();
    expect(
      parseWorkerFpsMetricsMessage({
        type: 'FPS_METRICS',
        currentFps: -1,
        frameTimeMs: 12,
        drawCalls: 8,
      }),
    ).toBeNull();

    const parsed = parseWorkerFpsMetricsMessage(
      { type: 'FPS_METRICS', currentFps: 25, frameTimeMs: 11.4, drawCalls: 8 },
      1234,
    );
    expect(parsed).toEqual({
      currentFps: 25,
      frameTimeMs: 11.4,
      drawCalls: 8,
      frameIntervalMs: 40,
      receivedAtMs: 1234,
    });
  });

  it('computeP95Ms và CupFpsMonitor tính đúng p95 thời gian khung trong cửa sổ trượt', () => {
    expect(computeP95Ms([])).toBe(0);
    const monitor = new CupFpsMonitor(20);
    // 19 mẫu 25 FPS (40.0 ms/khung) + 1 mẫu 24 FPS (41.7 ms/khung) -> p95 = 40.0 hoặc 41.7
    for (let i = 0; i < 19; i++) {
      monitor.recordSample({
        currentFps: 25,
        frameTimeMs: 10.5,
        drawCalls: 8,
        frameIntervalMs: 40,
        receivedAtMs: 1000 + i * 1000,
      });
    }
    const snap = monitor.recordSample({
      currentFps: 24,
      frameTimeMs: 14.2,
      drawCalls: 8,
      frameIntervalMs: 41.7,
      receivedAtMs: 20000,
    });

    expect(snap.sampleCount).toBe(20);
    expect(snap.currentFps).toBe(24);
    expect(snap.minFps).toBe(24);
    expect(snap.p95FrameIntervalMs).toBe(40);
    expect(snap.p95RenderMs).toBe(10.5);
    expect(formatCupFpsHudLine(snap)).toBe('24 FPS · p95 40.0ms/khung · vẽ 14.2ms · dc 8');
    expect(formatCupFpsHudLine(null)).toBe('FPS: chờ worker…');
  });

  it('installCupFpsMonitorIfEnabled KHÔNG bọc Worker khi tắt và chỉ nghe thụ động FPS_METRICS khi ?fps=1', () => {
    const listeners: Array<(ev: MessageEvent) => void> = [];
    class FakeWorker {
      scriptURL: string | URL;
      constructor(url: string | URL) {
        this.scriptURL = url;
      }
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
    } = {
      Worker: FakeWorker as unknown as new (u: string | URL, o?: WorkerOptions) => Worker,
    };
    const monitor = new CupFpsMonitor();
    const logs: string[] = [];

    // 1. Mặc định tắt -> KHÔNG bọc Worker
    const noop = installCupFpsMonitorIfEnabled({
      search: '?profile=pi',
      target: fakeGlobal,
      monitor,
      log: (line) => logs.push(line),
    });
    expect(noop).toBeNull();
    expect(fakeGlobal.Worker).toBe(FakeWorker);
    expect(fakeGlobal.__LIVA_CUP_FPS__).toBeUndefined();

    // 2. Bật ?fps=1 -> nghe thụ động FPS_METRICS, bỏ qua thông điệp khác, không đụng rAF
    const uninstall = installCupFpsMonitorIfEnabled({
      search: '?profile=pi&fps=1',
      target: fakeGlobal,
      monitor,
      log: (line) => logs.push(line),
    });
    expect(typeof uninstall).toBe('function');
    expect(fakeGlobal.Worker).not.toBe(FakeWorker);

    const w = new fakeGlobal.Worker!('avatarWorker.ts') as unknown as FakeWorker;
    w.emitMessage({ type: 'READY', format: 'vrm' });
    expect(monitor.getSnapshot()).toBeNull();

    w.emitMessage({ type: 'FPS_METRICS', currentFps: 25, frameTimeMs: 11.4, drawCalls: 8 });
    expect(monitor.getSnapshot()?.currentFps).toBe(25);
    expect(monitor.getSnapshot()?.frameIntervalMs).toBe(40);
    expect((fakeGlobal.__LIVA_CUP_FPS__ as { currentFps: number }).currentFps).toBe(25);
    expect(logs.length).toBe(1);
    expect(logs[0]).toContain('[CupFPS] #1 25 FPS');

    // Gỡ bọc sạch sẽ
    uninstall!();
    expect(fakeGlobal.Worker).toBe(FakeWorker);
    expect(fakeGlobal.__LIVA_CUP_FPS__).toBeUndefined();
  });

  it('CupApp.vue ẩn cup-fps-hud theo mặc định và hiển thị số liệu worker thật khi bật fpsHud', async () => {
    const transportOff = new MockCupTransport();
    const wrapperOff = mount(CupApp, {
      props: { transport: transportOff, renderProfile: 'pi' },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });
    await nextTick();
    expect(wrapperOff.find('[data-testid="cup-fps-hud"]').exists()).toBe(false);
    wrapperOff.unmount();

    const transportOn = new MockCupTransport();
    const wrapperOn = mount(CupApp, {
      props: { transport: transportOn, renderProfile: 'pi', fpsHud: true },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });
    await nextTick();
    const hud = wrapperOn.find('[data-testid="cup-fps-hud"]');
    expect(hud.exists()).toBe(true);
    expect(hud.text()).toContain('FPS: chờ worker');

    getCupFpsMonitor().recordSample({
      currentFps: 25,
      frameTimeMs: 11.4,
      drawCalls: 8,
      frameIntervalMs: 40,
      receivedAtMs: 5000,
    });
    await nextTick();
    expect(wrapperOn.find('[data-testid="cup-fps-hud"]').text()).toBe(
      '25 FPS · p95 40.0ms/khung · vẽ 11.4ms · dc 8',
    );
    wrapperOn.unmount();
  });

  it('CupApp.vue mount không truyền fpsHud (như cup-main.ts) vẫn bật dòng FPS theo ?fps=1 trên URL', async () => {
    const originalUrl = window.location.href;
    try {
      window.history.replaceState({}, '', '/cup.html?profile=pi');
      const wrapperNoFlag = mount(CupApp, {
        props: { transport: new MockCupTransport(), renderProfile: 'pi' },
        global: { stubs: { VRMEngine: VRMEngineStub } },
      });
      await nextTick();
      expect(wrapperNoFlag.find('[data-testid="cup-fps-hud"]').exists()).toBe(false);
      wrapperNoFlag.unmount();

      window.history.replaceState({}, '', '/cup.html?profile=pi&fps=1');
      const wrapperFlag = mount(CupApp, {
        props: { transport: new MockCupTransport(), renderProfile: 'pi' },
        global: { stubs: { VRMEngine: VRMEngineStub } },
      });
      await nextTick();
      expect(wrapperFlag.find('[data-testid="cup-fps-hud"]').exists()).toBe(true);
      wrapperFlag.unmount();
    } finally {
      window.history.replaceState({}, '', originalUrl);
    }
  });
});
