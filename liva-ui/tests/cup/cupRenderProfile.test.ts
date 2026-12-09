import { defineComponent, h } from 'vue';
import { mount } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  computeMinFrameIntervalMs,
  CUP_PI_MAX_FPS,
  CUP_PI_MAX_RENDER_SCALE,
  CUP_RENDER_PROFILE_META_NAME,
  DEFAULT_AVATAR_RENDER_PROFILE,
  getAvatarRenderProfile,
  parseCupRenderProfileName,
  PI_AVATAR_RENDER_PROFILE,
  resolveCupRenderProfile,
  type AvatarRenderProfileConfig,
} from '../../src/cup/cupRenderProfile';
import {
  getRenderPixelRatio,
  MAX_RENDER_PIXELS,
  useAvatarWorkerBridge,
} from '../../src/composables/useAvatarWorkerBridge';
import { MockCupTransport } from '../../src/cup/CupTransport';
import CupApp from '../../src/cup/CupApp.vue';

// ═════════════════════════════════════════════════════════════════════════════
// 1. Phân tích tham số hồ sơ & bất biến mặc định desktop vs `pi`
// ═════════════════════════════════════════════════════════════════════════════

describe('cupRenderProfile — phân tích tham số & cấu hình hồ sơ (D44)', () => {
  it('parseCupRenderProfileName chuẩn hoá pi không phân biệt hoa thường và rơi về default với giá trị lạ', () => {
    expect(parseCupRenderProfileName('pi')).toBe('pi');
    expect(parseCupRenderProfileName('  PI  ')).toBe('pi');
    expect(parseCupRenderProfileName('default')).toBe('default');
    expect(parseCupRenderProfileName('')).toBe('default');
    expect(parseCupRenderProfileName('desktop')).toBe('default');
    expect(parseCupRenderProfileName('unknown')).toBe('default');
    expect(parseCupRenderProfileName(null)).toBe('default');
    expect(parseCupRenderProfileName(undefined)).toBe('default');
  });

  it('hồ sơ pi áp đúng toàn bộ trần (scale 1.0, 30 FPS, bật antialias, tắt contactShadow/boundsPolling/blur, 1 bước vật lý)', () => {
    const pi = getAvatarRenderProfile('pi');
    expect(pi).toEqual(PI_AVATAR_RENDER_PROFILE);
    expect(pi.profile).toBe('pi');
    expect(pi.maxRenderScale).toBe(CUP_PI_MAX_RENDER_SCALE);
    expect(pi.maxRenderScale).toBe(1);
    expect(pi.maxFps).toBe(CUP_PI_MAX_FPS);
    expect(pi.maxFps).toBe(30);
    expect(pi.antialias).toBe(true);
    expect(pi.contactShadow).toBe(false);
    expect(pi.maxPhysicsSubsteps).toBe(1);
    expect(pi.boundsPolling).toBe(false);
    expect(pi.disableBackdropBlur).toBe(true);
    expect(computeMinFrameIntervalMs(pi.maxFps)).toBe(33);
  });

  it('hồ sơ mặc định desktop giữ nguyên mọi thiết lập cũ (không ép trần FPS/scale, giữ antialias/contactShadow/2 substeps)', () => {
    const def = getAvatarRenderProfile('default');
    expect(def).toEqual(DEFAULT_AVATAR_RENDER_PROFILE);
    expect(def.profile).toBe('default');
    expect(def.maxRenderScale).toBeNull();
    expect(def.maxFps).toBeNull();
    expect(def.antialias).toBe(true);
    expect(def.contactShadow).toBe(true);
    expect(def.maxPhysicsSubsteps).toBe(2);
    expect(def.boundsPolling).toBe(true);
    expect(def.disableBackdropBlur).toBe(false);
    expect(computeMinFrameIntervalMs(def.maxFps)).toBe(0);
    expect(computeMinFrameIntervalMs(0)).toBe(0);
    expect(computeMinFrameIntervalMs(-10)).toBe(0);
    expect(computeMinFrameIntervalMs(Number.NaN)).toBe(0);
  });

  it('resolveCupRenderProfile ưu tiên profileProp > ?profile= > meta liva-cup-profile > default', () => {
    // 1. Đọc từ URL query ?profile=pi
    expect(resolveCupRenderProfile({ search: '?profile=pi', metaContent: '' })).toEqual(
      PI_AVATAR_RENDER_PROFILE
    );
    expect(resolveCupRenderProfile({ search: '?mock=1&profile=PI&demoState=connected', metaContent: '' })).toEqual(
      PI_AVATAR_RENDER_PROFILE
    );
    // 2. Đọc từ meta khi URL không truyền
    expect(resolveCupRenderProfile({ search: '', metaContent: 'pi' })).toEqual(
      PI_AVATAR_RENDER_PROFILE
    );
    // 3. Đọc trực tiếp thẻ <meta name="liva-cup-profile"> trong DOM
    const doc = document.implementation.createHTMLDocument('cup');
    const meta = doc.createElement('meta');
    meta.setAttribute('name', CUP_RENDER_PROFILE_META_NAME);
    meta.setAttribute('content', 'pi');
    doc.head.appendChild(meta);
    expect(resolveCupRenderProfile({ search: '', doc })).toEqual(PI_AVATAR_RENDER_PROFILE);
    // 4. Prop tường minh thắng query và meta
    expect(
      resolveCupRenderProfile({ profileProp: 'default', search: '?profile=pi', metaContent: 'pi' })
    ).toEqual(DEFAULT_AVATAR_RENDER_PROFILE);
    expect(
      resolveCupRenderProfile({ profileProp: 'pi', search: '?profile=default', metaContent: 'default' })
    ).toEqual(PI_AVATAR_RENDER_PROFILE);
    // 5. Không có gì -> default
    expect(resolveCupRenderProfile({ search: '', metaContent: '' })).toEqual(
      DEFAULT_AVATAR_RENDER_PROFILE
    );
  });
});

// ═════════════════════════════════════════════════════════════════════════════
// 2. Trần DPR / renderScale & tiết lưu AUDIO_RMS trên useAvatarWorkerBridge
// ═════════════════════════════════════════════════════════════════════════════

describe('useAvatarWorkerBridge — áp hồ sơ pi và giữ nguyên mặc định desktop', () => {
  let origOffscreen: unknown;
  let origTransfer: typeof HTMLCanvasElement.prototype.transferControlToOffscreen;
  let origWorker: unknown;
  let postedMessages: Array<Record<string, unknown>>;
  let rafQueue: Array<(now: number) => void>;

  class MockOffscreenCanvas {
    width: number;
    height: number;
    constructor(w: number, h: number) {
      this.width = w;
      this.height = h;
    }
  }

  class MockWorker {
    onmessage: ((ev: MessageEvent) => void) | null = null;
    onerror: ((ev: ErrorEvent) => void) | null = null;
    postMessage = vi.fn((msg: Record<string, unknown>) => {
      postedMessages.push(msg);
    });
    terminate = vi.fn();
  }

  beforeEach(() => {
    postedMessages = [];
    rafQueue = [];
    origOffscreen = (globalThis as Record<string, unknown>).OffscreenCanvas;
    origTransfer = HTMLCanvasElement.prototype.transferControlToOffscreen;
    origWorker = (globalThis as Record<string, unknown>).Worker;

    (globalThis as Record<string, unknown>).OffscreenCanvas = MockOffscreenCanvas;
    HTMLCanvasElement.prototype.transferControlToOffscreen = function () {
      return new MockOffscreenCanvas(this.width, this.height) as unknown as OffscreenCanvas;
    };
    (globalThis as Record<string, unknown>).Worker = MockWorker;
  });

  afterEach(() => {
    (globalThis as Record<string, unknown>).OffscreenCanvas = origOffscreen;
    HTMLCanvasElement.prototype.transferControlToOffscreen = origTransfer;
    (globalThis as Record<string, unknown>).Worker = origWorker;
    vi.restoreAllMocks();
  });

  it('getRenderPixelRatio: hồ sơ pi không vẽ to hơn màn (trần 1.0); trên màn 1080×2400 trần chung MAX_RENDER_PIXELS vẫn quyết định', () => {
    const desktopExpected = Math.sqrt(MAX_RENDER_PIXELS / (1080 * 2400));
    expect(getRenderPixelRatio(1080, 2400, 1)).toBeCloseTo(desktopExpected, 6);
    expect(getRenderPixelRatio(1080, 2400, 1, null)).toBeCloseTo(desktopExpected, 6);
    expect(getRenderPixelRatio(1080, 2400, 1, PI_AVATAR_RENDER_PROFILE.maxRenderScale)).toBeCloseTo(desktopExpected, 6);
    expect(getRenderPixelRatio(1080, 2400, 2, PI_AVATAR_RENDER_PROFILE.maxRenderScale)).toBeCloseTo(desktopExpected, 6);
    // Màn nhỏ DPR 2: hồ sơ mặc định vẽ gấp đôi, hồ sơ pi kẹp về đúng độ phân giải màn.
    expect(getRenderPixelRatio(800, 600, 2)).toBe(2);
    expect(getRenderPixelRatio(800, 600, 2, PI_AVATAR_RENDER_PROFILE.maxRenderScale)).toBe(1);
  });

  it('truyền renderProfile và dpr đã kẹp vào INIT/RESIZE ở hồ sơ pi, không thay đổi gói INIT của desktop', () => {
    const canvas = document.createElement('canvas');

    const piBridge = useAvatarWorkerBridge({ renderProfile: PI_AVATAR_RENDER_PROFILE });
    expect(piBridge.initBridge(canvas, 1080, 2400)).toBe(true);
    const piInit = postedMessages.find((m) => m.type === 'INIT');
    expect(piInit).toBeDefined();
    expect(piInit?.dpr).toBeCloseTo(Math.sqrt(MAX_RENDER_PIXELS / (1080 * 2400)), 6);
    expect(piInit?.renderProfile).toEqual(PI_AVATAR_RENDER_PROFILE);

    piBridge.resize(1080, 2400, 1);
    const piResize = postedMessages.find((m) => m.type === 'RESIZE');
    expect(piResize?.dpr).toBeCloseTo(Math.sqrt(MAX_RENDER_PIXELS / (1080 * 2400)), 6);
    piBridge.dispose();

    // Hồ sơ mặc định desktop: không đính kèm renderProfile, giữ đúng dpr theo MAX_RENDER_PIXELS
    postedMessages = [];
    const desktopBridge = useAvatarWorkerBridge();
    expect(desktopBridge.initBridge(canvas, 1080, 2400)).toBe(true);
    const desktopInit = postedMessages.find((m) => m.type === 'INIT');
    expect(desktopInit).toBeDefined();
    expect(desktopInit?.dpr).toBeCloseTo(Math.sqrt(MAX_RENDER_PIXELS / (1080 * 2400)), 6);
    expect('renderProfile' in (desktopInit ?? {})).toBe(false);
    desktopBridge.dispose();
  });

  it('tiết lưu vòng AUDIO_RMS về ≤ 30 Hz khi ở hồ sơ pi và giữ nguyên mọi khung ở mặc định desktop', () => {
    vi.spyOn(globalThis, 'requestAnimationFrame').mockImplementation((cb) => {
      rafQueue.push(cb);
      return rafQueue.length;
    });
    vi.spyOn(globalThis, 'cancelAnimationFrame').mockImplementation(() => {});

    const analyser = {
      fftSize: 256,
      smoothingTimeConstant: 0.4,
      frequencyBinCount: 128,
      getByteFrequencyData: vi.fn((arr: Uint8Array) => {
        arr.fill(180);
      }),
    } as unknown as AnalyserNode;

    const canvas = document.createElement('canvas');
    const piBridge = useAvatarWorkerBridge({ renderProfile: PI_AVATAR_RENDER_PROFILE });
    piBridge.initBridge(canvas, 1080, 2400);
    postedMessages = [];
    rafQueue = [];

    piBridge.startAudioDrivenLipSync(analyser);
    // 100 khung rAF cách nhau 10 ms (= 100 Hz trong 1 giây) sau mốc hiện tại
    const baseNow = performance.now();
    for (let step = 1; step <= 100; step++) {
      const cb = rafQueue.shift();
      cb?.(baseNow + step * 10);
    }
    const piRmsCount = postedMessages.filter((m) => m.type === 'AUDIO_RMS').length;
    expect(piRmsCount).toBeGreaterThanOrEqual(20);
    expect(piRmsCount).toBeLessThanOrEqual(31);
    piBridge.dispose();

    // Mặc định desktop: 100 khung rAF → phát đủ mọi khung (không bị kẹp 30 Hz)
    postedMessages = [];
    rafQueue = [];
    const desktopBridge = useAvatarWorkerBridge();
    desktopBridge.initBridge(canvas, 1080, 2400);
    postedMessages = [];
    rafQueue = [];

    desktopBridge.startAudioDrivenLipSync(analyser);
    const desktopBase = performance.now();
    for (let step = 1; step <= 100; step++) {
      const cb = rafQueue.shift();
      cb?.(desktopBase + step * 10);
    }
    const desktopRmsCount = postedMessages.filter((m) => m.type === 'AUDIO_RMS').length;
    expect(desktopRmsCount).toBeGreaterThanOrEqual(100);
    desktopBridge.dispose();
  });
});

// ═════════════════════════════════════════════════════════════════════════════
// 3. Tích hợp CupApp.vue — truyền renderProfile xuống VRMEngine & CSS .cup-stage--pi
// ═════════════════════════════════════════════════════════════════════════════

describe('CupApp.vue — áp hồ sơ pi từ ?profile=pi và giữ mặc định khi không truyền', () => {
  let capturedRenderProfile: AvatarRenderProfileConfig | undefined;

  const VRMEngineProbeStub = defineComponent({
    name: 'VRMEngine',
    props: ['modelConfig', 'fullScreen', 'screenPos', 'avatarScale', 'renderProfile'],
    setup(props, { expose }) {
      capturedRenderProfile = props.renderProfile as AvatarRenderProfileConfig | undefined;
      expose({
        startAudioLipSync: vi.fn(),
        stopAudioLipSync: vi.fn(),
        onBargeIn: vi.fn(),
        setThinking: vi.fn(),
        setExpression: vi.fn(),
        setVisemeTimeline: vi.fn(),
        scheduleChunk: vi.fn(),
        syncClock: vi.fn(),
        flush: vi.fn(),
      });
      return () => h('div', { 'data-testid': 'cup-vrm-engine' });
    },
  });

  beforeEach(() => {
    capturedRenderProfile = undefined;
    window.history.replaceState({}, '', '/cup.html');
  });

  afterEach(() => {
    window.history.replaceState({}, '', '/cup.html');
  });

  it('khi mở /cup.html?profile=pi → gắn data-render-profile="pi", class .cup-stage--pi và truyền PI_AVATAR_RENDER_PROFILE', () => {
    window.history.replaceState({}, '', '/cup.html?profile=pi');
    const transport = new MockCupTransport();
    const wrapper = mount(CupApp, {
      props: { transport },
      global: { stubs: { VRMEngine: VRMEngineProbeStub } },
    });

    const stage = wrapper.find('[data-testid="cup-stage"]');
    expect(stage.attributes('data-render-profile')).toBe('pi');
    expect(stage.classes()).toContain('cup-stage--pi');
    expect(capturedRenderProfile).toEqual(PI_AVATAR_RENDER_PROFILE);
    wrapper.unmount();
  });

  it('khi mở /cup.html không có tham số profile → giữ hồ sơ default, không bật .cup-stage--pi', () => {
    const transport = new MockCupTransport();
    const wrapper = mount(CupApp, {
      props: { transport },
      global: { stubs: { VRMEngine: VRMEngineProbeStub } },
    });

    const stage = wrapper.find('[data-testid="cup-stage"]');
    expect(stage.attributes('data-render-profile')).toBe('default');
    expect(stage.classes()).not.toContain('cup-stage--pi');
    expect(capturedRenderProfile).toEqual(DEFAULT_AVATAR_RENDER_PROFILE);
    wrapper.unmount();
  });
});
