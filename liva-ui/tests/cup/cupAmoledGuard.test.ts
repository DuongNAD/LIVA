import { defineComponent, h, nextTick } from 'vue';
import { mount } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockCupTransport } from '../../src/cup/CupTransport';
import {
  AMOLED_PIXEL_SHIFT_CYCLE_LENGTH,
  AMOLED_PIXEL_SHIFT_DEFAULT_RADIUS_PX,
  AMOLED_PIXEL_SHIFT_INTERVAL_MS,
  AMOLED_PIXEL_SHIFT_MAX_PX,
  AMOLED_PIXEL_SHIFT_ORBIT_POINTS,
  AMOLED_STATIC_BRIGHT_OPACITY,
  AMOLED_STATIC_FADE_IDLE_MS,
  AMOLED_STATIC_FADED_OPACITY,
  AMOLED_TRUE_BLACK_HEX,
  clampPixelShiftOffset,
  computeCircularPixelShift,
  CupAmoledGuardController,
  type CupAmoledGuardSnapshot,
} from '../../src/cup/cupAmoledGuard';
import CupApp from '../../src/cup/CupApp.vue';

const speakerMock = {
  flush: vi.fn(),
  stop: vi.fn(),
  close: vi.fn(),
  enqueueSpeakerPayload: vi.fn().mockResolvedValue(undefined),
  getContext: vi.fn(() => ({ currentTime: 1.0 } as unknown as AudioContext)),
  getAnalyser: vi.fn(() => ({ fftSize: 256 } as unknown as AnalyserNode)),
};

vi.mock('../../src/composables/useSpeakerPlayback', () => ({
  useSpeakerPlayback: () => speakerMock,
}));

const VRMEngineStub = defineComponent({
  name: 'VRMEngine',
  props: ['modelConfig', 'fullScreen', 'screenPos', 'avatarScale', 'renderProfile'],
  setup(_, { expose }) {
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

describe('D49 — cupAmoledGuard (dịch điểm ảnh vòng tròn có trần & mờ phần tử tĩnh)', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('dịch điểm ảnh đúng chu kỳ, đi đủ các góc phần tư trong vòng tròn nhỏ, không vượt trần và quay về gốc (0, 0)', () => {
    const snapshots: CupAmoledGuardSnapshot[] = [];
    const guard = new CupAmoledGuardController({
      onChange: (snap) => snapshots.push(snap),
    });

    // Bắt đầu tại gốc (0, 0)
    expect(guard.getSnapshot()).toEqual({
      shiftX: 0,
      shiftY: 0,
      shiftStep: 0,
      completedCycles: 0,
      staticElementsFaded: false,
      staticElementsOpacity: AMOLED_STATIC_BRIGHT_OPACITY,
    });

    // Chưa tới chu kỳ dịch điểm ảnh -> vẫn ở gốc
    vi.advanceTimersByTime(AMOLED_PIXEL_SHIFT_INTERVAL_MS - 1);
    expect(guard.getSnapshot().shiftX).toBe(0);
    expect(guard.getSnapshot().shiftY).toBe(0);
    expect(guard.getSnapshot().shiftStep).toBe(0);

    // Đúng chu kỳ -> bước 1 trên vòng tròn (x = +radius, y = 0)
    vi.advanceTimersByTime(1);
    const step1 = guard.getSnapshot();
    expect(step1.shiftStep).toBe(1);
    expect(step1.shiftX).toBe(AMOLED_PIXEL_SHIFT_DEFAULT_RADIUS_PX);
    expect(step1.shiftY).toBe(0);

    const visited: Array<{ x: number; y: number }> = [{ x: step1.shiftX, y: step1.shiftY }];

    // Đi tiếp các bước 2..8 quanh vòng tròn
    for (let s = 2; s <= AMOLED_PIXEL_SHIFT_ORBIT_POINTS; s++) {
      vi.advanceTimersByTime(AMOLED_PIXEL_SHIFT_INTERVAL_MS);
      const snap = guard.getSnapshot();
      expect(snap.shiftStep).toBe(s);
      expect(Math.abs(snap.shiftX)).toBeLessThanOrEqual(AMOLED_PIXEL_SHIFT_MAX_PX);
      expect(Math.abs(snap.shiftY)).toBeLessThanOrEqual(AMOLED_PIXEL_SHIFT_MAX_PX);
      expect(Math.hypot(snap.shiftX, snap.shiftY)).toBeLessThanOrEqual(AMOLED_PIXEL_SHIFT_MAX_PX);
      visited.push({ x: snap.shiftX, y: snap.shiftY });
    }

    // Xác nhận quỹ đạo thực sự đi qua đủ 4 phía (+x, -x, +y, -y) quanh gốc
    expect(visited.some((p) => p.x > 0)).toBe(true);
    expect(visited.some((p) => p.x < 0)).toBe(true);
    expect(visited.some((p) => p.y > 0)).toBe(true);
    expect(visited.some((p) => p.y < 0)).toBe(true);

    // Bước thứ 9 (= AMOLED_PIXEL_SHIFT_CYCLE_LENGTH): quay về đúng gốc (0, 0), hoàn tất chu kỳ 1
    vi.advanceTimersByTime(AMOLED_PIXEL_SHIFT_INTERVAL_MS);
    const backToOrigin = guard.getSnapshot();
    expect(backToOrigin.shiftStep).toBe(0);
    expect(backToOrigin.shiftX).toBe(0);
    expect(backToOrigin.shiftY).toBe(0);
    expect(backToOrigin.completedCycles).toBe(1);

    // Chạy thêm trọn 1 chu kỳ nữa -> tiếp tục quay về gốc (completedCycles === 2)
    vi.advanceTimersByTime(AMOLED_PIXEL_SHIFT_INTERVAL_MS * AMOLED_PIXEL_SHIFT_CYCLE_LENGTH);
    const cycle2 = guard.getSnapshot();
    expect(cycle2.shiftStep).toBe(0);
    expect(cycle2.shiftX).toBe(0);
    expect(cycle2.shiftY).toBe(0);
    expect(cycle2.completedCycles).toBe(2);
    expect(snapshots.length).toBeGreaterThanOrEqual(AMOLED_PIXEL_SHIFT_CYCLE_LENGTH * 2);

    guard.dispose();
  });

  it('kẹp cứng trần AMOLED_PIXEL_SHIFT_MAX_PX cho cả hàm thuần lẫn controller khi truyền bán kính/trần quá lớn', () => {
    // 1. Hàm thuần clampPixelShiftOffset không bao giờ vượt AMOLED_PIXEL_SHIFT_MAX_PX
    const huge = clampPixelShiftOffset(24, -18, 50);
    expect(Math.abs(huge.x)).toBeLessThanOrEqual(AMOLED_PIXEL_SHIFT_MAX_PX);
    expect(Math.abs(huge.y)).toBeLessThanOrEqual(AMOLED_PIXEL_SHIFT_MAX_PX);
    expect(Math.hypot(huge.x, huge.y)).toBeLessThanOrEqual(AMOLED_PIXEL_SHIFT_MAX_PX);

    // Trường hợp biên: giá trị không hữu hạn, trần = 0, -0
    expect(clampPixelShiftOffset(Number.NaN, Number.POSITIVE_INFINITY)).toEqual({ x: 0, y: 0 });
    expect(clampPixelShiftOffset(3, 3, 0)).toEqual({ x: 0, y: 0 });
    expect(Object.is(clampPixelShiftOffset(-0, -0).x, 0)).toBe(true);
    expect(clampPixelShiftOffset(2, -2, -5)).toEqual({ x: 2, y: -2 });

    // 2. computeCircularPixelShift với bán kính 24 px và maxPx 24 px vẫn phải kẹp <= AMOLED_PIXEL_SHIFT_MAX_PX
    for (let step = 0; step < AMOLED_PIXEL_SHIFT_CYCLE_LENGTH; step++) {
      const pt = computeCircularPixelShift(step, 24, 24);
      expect(Math.abs(pt.x)).toBeLessThanOrEqual(AMOLED_PIXEL_SHIFT_MAX_PX);
      expect(Math.abs(pt.y)).toBeLessThanOrEqual(AMOLED_PIXEL_SHIFT_MAX_PX);
      expect(Math.hypot(pt.x, pt.y)).toBeLessThanOrEqual(AMOLED_PIXEL_SHIFT_MAX_PX);
    }
    expect(computeCircularPixelShift(Number.NaN, -10)).toEqual({ x: 0, y: 0 });
    expect(computeCircularPixelShift(-AMOLED_PIXEL_SHIFT_CYCLE_LENGTH)).toEqual({ x: 0, y: 0 });

    // 3. Controller khi truyền shiftRadiusPx=24, maxShiftPx=24 vẫn luôn kẹp <= AMOLED_PIXEL_SHIFT_MAX_PX
    const guard = new CupAmoledGuardController({
      shiftIntervalMs: 1_000,
      shiftRadiusPx: 24,
      maxShiftPx: 24,
    });
    for (let i = 0; i < AMOLED_PIXEL_SHIFT_CYCLE_LENGTH; i++) {
      vi.advanceTimersByTime(1_000);
      const snap = guard.getSnapshot();
      expect(Math.abs(snap.shiftX)).toBeLessThanOrEqual(AMOLED_PIXEL_SHIFT_MAX_PX);
      expect(Math.abs(snap.shiftY)).toBeLessThanOrEqual(AMOLED_PIXEL_SHIFT_MAX_PX);
      expect(Math.hypot(snap.shiftX, snap.shiftY)).toBeLessThanOrEqual(AMOLED_PIXEL_SHIFT_MAX_PX);
    }
    guard.dispose();
  });

  it('làm mờ phần tử tĩnh sau N phút không đổi và sáng lại ngay khi có tương tác hoặc đổi trạng thái', () => {
    const guard = new CupAmoledGuardController({
      shiftIntervalMs: 60_000,
      staticFadeIdleMs: AMOLED_STATIC_FADE_IDLE_MS,
    });

    // Chưa tới mốc N phút -> vẫn sáng đầy đủ
    vi.advanceTimersByTime(AMOLED_STATIC_FADE_IDLE_MS - 1);
    expect(guard.getSnapshot().staticElementsFaded).toBe(false);
    expect(guard.getSnapshot().staticElementsOpacity).toBe(AMOLED_STATIC_BRIGHT_OPACITY);

    // Đúng mốc N phút -> mờ phần tử tĩnh
    vi.advanceTimersByTime(1);
    expect(guard.getSnapshot().staticElementsFaded).toBe(true);
    expect(guard.getSnapshot().staticElementsOpacity).toBe(AMOLED_STATIC_FADED_OPACITY);

    // Tương tác người dùng -> sáng lại tức thì và đặt lại đồng hồ N phút (không làm mất bước dịch pixel)
    const stepBeforeInteract = guard.getSnapshot().shiftStep;
    guard.notifyInteraction();
    expect(guard.getSnapshot().staticElementsFaded).toBe(false);
    expect(guard.getSnapshot().staticElementsOpacity).toBe(AMOLED_STATIC_BRIGHT_OPACITY);
    expect(guard.getSnapshot().shiftStep).toBe(stepBeforeInteract);

    // Gọi notifyStateChange giữa chừng -> gia hạn thêm N phút sáng
    vi.advanceTimersByTime(AMOLED_STATIC_FADE_IDLE_MS - 10_000);
    guard.notifyStateChange();
    vi.advanceTimersByTime(20_000);
    expect(guard.getSnapshot().staticElementsFaded).toBe(false);

    // Chờ đủ N phút kể từ lần đổi trạng thái cuối -> mờ trở lại
    vi.advanceTimersByTime(AMOLED_STATIC_FADE_IDLE_MS - 20_000);
    expect(guard.getSnapshot().staticElementsFaded).toBe(true);

    // stop() và dispose() dừng sạch timer
    guard.stop();
    const stepAtStop = guard.getSnapshot().shiftStep;
    vi.advanceTimersByTime(AMOLED_PIXEL_SHIFT_INTERVAL_MS * 5);
    expect(guard.getSnapshot().shiftStep).toBe(stepAtStop);

    guard.dispose();
    guard.start();
    guard.notifyInteraction();
    expect(guard.getSnapshot().staticElementsFaded).toBe(true);
  });

  it('hỗ trợ autoStart: false, gọi start() lặp idempotent và kẹp tuỳ chọn không hợp lệ', () => {
    const guard = new CupAmoledGuardController({
      autoStart: false,
      shiftIntervalMs: -100,
      shiftRadiusPx: Number.NaN,
      staticFadeIdleMs: 0,
      fadedOpacity: 0.01,
    });

    vi.advanceTimersByTime(AMOLED_STATIC_FADE_IDLE_MS * 2);
    expect(guard.getSnapshot().shiftStep).toBe(0);
    expect(guard.getSnapshot().staticElementsFaded).toBe(false);

    guard.start();
    guard.start(); // idempotent
    vi.advanceTimersByTime(AMOLED_STATIC_FADE_IDLE_MS);
    expect(guard.getSnapshot().staticElementsFaded).toBe(true);
    // fadedOpacity bị kẹp dưới 0.15 để chữ không biến mất hẳn
    expect(guard.getSnapshot().staticElementsOpacity).toBe(0.15);
    guard.dispose();
  });
});

describe('D49 — Tích hợp CupApp.vue (dịch khung, mờ phần tử tĩnh và nền #000 hồ sơ pi)', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    window.history.replaceState({}, '', '/cup.html');
    document.documentElement.style.backgroundColor = '';
    document.body.style.backgroundColor = '';
  });

  afterEach(() => {
    vi.useRealTimers();
    window.history.replaceState({}, '', '/cup.html');
    document.documentElement.style.backgroundColor = '';
    document.body.style.backgroundColor = '';
  });

  it('áp dịch điểm ảnh vòng tròn có trần lên .cup-frame, mờ phần tử tĩnh sau N phút và sáng lại khi chạm', async () => {
    const transport = new MockCupTransport();
    const wrapper = mount(CupApp, {
      props: {
        transport,
        amoledShiftIntervalMs: 60_000,
        amoledShiftRadiusPx: 20, // vượt trần -> phải bị kẹp về <= AMOLED_PIXEL_SHIFT_MAX_PX
        amoledStaticFadeIdleMs: 120_000,
      },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });
    await nextTick();

    const frame = wrapper.find('[data-testid="cup-frame"]');
    expect(frame.attributes('data-amoled-shift')).toBe('0,0');
    expect(frame.attributes('data-amoled-static-faded')).toBe('false');
    expect(frame.classes()).not.toContain('cup-frame--static-faded');

    // Sau 1 chu kỳ dịch điểm ảnh (60s): khung dịch trong trần <= 4 px
    vi.advanceTimersByTime(60_000);
    await nextTick();
    const [sx, sy] = (frame.attributes('data-amoled-shift') ?? '0,0').split(',').map(Number);
    expect(Math.abs(sx)).toBeLessThanOrEqual(AMOLED_PIXEL_SHIFT_MAX_PX);
    expect(Math.abs(sy)).toBeLessThanOrEqual(AMOLED_PIXEL_SHIFT_MAX_PX);
    expect(Math.hypot(sx, sy)).toBeGreaterThan(0);
    expect(Math.hypot(sx, sy)).toBeLessThanOrEqual(AMOLED_PIXEL_SHIFT_MAX_PX);
    expect(frame.attributes('style')).toContain(`translate3d(${sx}px, ${sy}px, 0)`);

    // Sau thêm 60s (tổng 120s = amoledStaticFadeIdleMs): phần tử tĩnh mờ đi
    vi.advanceTimersByTime(60_000);
    await nextTick();
    expect(frame.attributes('data-amoled-static-faded')).toBe('true');
    expect(frame.classes()).toContain('cup-frame--static-faded');
    expect(frame.attributes('style')).toContain(`--cup-amoled-static-opacity: ${AMOLED_STATIC_FADED_OPACITY}`);

    // Người dùng chạm khung -> phần tử tĩnh sáng lại ngay lập tức
    await frame.trigger('pointerdown');
    await nextTick();
    expect(frame.attributes('data-amoled-static-faded')).toBe('false');
    expect(frame.classes()).not.toContain('cup-frame--static-faded');
    expect(frame.attributes('style')).toContain(`--cup-amoled-static-opacity: ${AMOLED_STATIC_BRIGHT_OPACITY}`);

    // Chạy hết 7 bước còn lại để hoàn thành đúng 1 vòng tròn -> quay về gốc (0, 0)
    vi.advanceTimersByTime(60_000 * (AMOLED_PIXEL_SHIFT_CYCLE_LENGTH - 2));
    await nextTick();
    expect(frame.attributes('data-amoled-shift')).toBe('0,0');

    wrapper.unmount();
  });

  it('hồ sơ ?profile=pi bật nền đen thật #000000 cho document/body/stage và hoàn nguyên khi unmount; hồ sơ default không đụng body', async () => {
    window.history.replaceState({}, '', '/cup.html?profile=pi');
    const transportPi = new MockCupTransport();
    const wrapperPi = mount(CupApp, {
      props: { transport: transportPi },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });
    await nextTick();

    const stagePi = wrapperPi.find('[data-testid="cup-stage"]');
    expect(stagePi.attributes('data-render-profile')).toBe('pi');
    expect(stagePi.attributes('data-true-black')).toBe('true');
    expect(AMOLED_TRUE_BLACK_HEX).toBe('#000000');
    expect(document.documentElement.style.backgroundColor).toBe('rgb(0, 0, 0)');
    expect(document.body.style.backgroundColor).toBe('rgb(0, 0, 0)');

    wrapperPi.unmount();
    expect(document.documentElement.style.backgroundColor).toBe('');
    expect(document.body.style.backgroundColor).toBe('');

    // Hồ sơ mặc định: data-true-black="false" và không ghi đè màu nền document
    window.history.replaceState({}, '', '/cup.html');
    const transportDefault = new MockCupTransport();
    const wrapperDefault = mount(CupApp, {
      props: { transport: transportDefault },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });
    await nextTick();

    const stageDefault = wrapperDefault.find('[data-testid="cup-stage"]');
    expect(stageDefault.attributes('data-render-profile')).toBe('default');
    expect(stageDefault.attributes('data-true-black')).toBe('false');
    expect(document.documentElement.style.backgroundColor).toBe('');
    expect(document.body.style.backgroundColor).toBe('');

    wrapperDefault.unmount();
  });
});
