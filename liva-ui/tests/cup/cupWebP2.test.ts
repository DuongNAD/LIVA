import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PresenceData } from '../../src/cup/bodyLinkCodec';
import { deriveCupUiState } from '../../src/cup/cupConnectionState';
import {
  CupPresenceTracker,
  PRESENCE_AWAY_DEBOUNCE_MS,
  PRESENCE_ENTER_DEBOUNCE_MS,
} from '../../src/cup/cupPresence';
import { CupTalkButtonController, HOLD_TO_MUTE_MS, type CupMicMode } from '../../src/cup/cupTalkButton';

describe('D20 — CupPresenceTracker (debounce 500 ms có mặt / 15 000 ms vắng mặt)', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('không phát sự kiện khi chỉ loé mặt < 500 ms, phát present đúng mốc 500 ms và away đúng mốc 15 000 ms', () => {
    const emitted: PresenceData[] = [];
    let fakeNow = 1_764_660_000_000;
    const tracker = new CupPresenceTracker({
      now: () => fakeNow,
      onEmit: (p) => emitted.push(p),
    });

    // Ban đầu không thấy mặt -> im lặng
    tracker.feed({ isDetected: false });
    vi.advanceTimersByTime(30_000);
    expect(emitted).toHaveLength(0);

    // Loé mặt 400 ms rồi mất -> bị khử rung
    tracker.feed({ isDetected: true, confidence: 0.88 });
    vi.advanceTimersByTime(400);
    tracker.feed({ isDetected: false });
    vi.advanceTimersByTime(500);
    expect(emitted).toHaveLength(0);

    // Thấy mặt ổn định 500 ms -> phát `present`
    tracker.feed({ isDetected: true, confidence: 0.93 });
    vi.advanceTimersByTime(PRESENCE_ENTER_DEBOUNCE_MS - 1);
    expect(emitted).toHaveLength(0);

    fakeNow += 500;
    vi.advanceTimersByTime(1);
    expect(emitted).toEqual([
      {
        state: 'present',
        source: 'vision',
        confidence: 0.93,
        timestamp_ms: fakeNow,
      },
    ]);
    expect(tracker.getEmittedState()).toBe('present');

    // Rời khỏi khung hình 10 s rồi quay lại (< 15 s) -> huỷ đếm away, không phát
    tracker.feed({ isDetected: false });
    vi.advanceTimersByTime(10_000);
    tracker.feed({ isDetected: true, confidence: 0.9 });
    vi.advanceTimersByTime(10_000);
    expect(emitted).toHaveLength(1);

    // Vắng mặt liên tục đủ 15 000 ms -> phát `away`
    tracker.feed({ isDetected: false });
    vi.advanceTimersByTime(PRESENCE_AWAY_DEBOUNCE_MS - 1);
    expect(emitted).toHaveLength(1);

    fakeNow += 15_000;
    vi.advanceTimersByTime(1);
    expect(emitted).toHaveLength(2);
    expect(emitted[1]).toEqual({
      state: 'away',
      source: 'vision',
      timestamp_ms: fakeNow,
    });
    expect(Object.keys(emitted[1]).sort()).toEqual(['source', 'state', 'timestamp_ms']);

    tracker.dispose();
  });
});

describe('D20 — CupTalkButtonController (bấm để nói, giữ >= 650 ms để tắt/mở mic)', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('bấm nhanh bật/tắt nói, giữ >= 650 ms tắt mic rồi giữ lại mở mic và nhả phím không kích bấm nhanh', () => {
    const history: CupMicMode[] = [];
    const ctrl = new CupTalkButtonController({
      onModeChange: (m) => history.push(m),
    });

    // Bấm nhanh 120 ms -> talking
    ctrl.pressStart();
    vi.advanceTimersByTime(120);
    ctrl.pressEnd();
    expect(ctrl.getMode()).toBe('talking');

    // Bấm nhanh lần 2 -> idle
    ctrl.pressStart();
    vi.advanceTimersByTime(80);
    ctrl.pressEnd();
    expect(ctrl.getMode()).toBe('idle');

    // Giữ đủ 650 ms -> muted ngay trước khi nhả; nhả ra không chuyển sang talking
    ctrl.pressStart();
    vi.advanceTimersByTime(HOLD_TO_MUTE_MS);
    expect(ctrl.getMode()).toBe('muted');
    ctrl.pressEnd();
    expect(ctrl.getMode()).toBe('muted');

    // Giữ lại 650 ms -> unmute về idle
    ctrl.pressStart();
    vi.advanceTimersByTime(HOLD_TO_MUTE_MS);
    expect(ctrl.getMode()).toBe('idle');
    ctrl.pressEnd();
    expect(ctrl.getMode()).toBe('idle');

    // Giữ tắt mic, rồi bấm nhanh -> mở mic và nói ngay
    ctrl.pressStart();
    vi.advanceTimersByTime(HOLD_TO_MUTE_MS);
    ctrl.pressEnd();
    expect(ctrl.getMode()).toBe('muted');
    ctrl.pressStart();
    vi.advanceTimersByTime(100);
    ctrl.pressEnd();
    expect(ctrl.getMode()).toBe('talking');

    // Ngủ / mất kết nối dừng nói nhưng giữ muted nếu đang muted
    ctrl.forceIdleIfTalking();
    expect(ctrl.getMode()).toBe('idle');

    ctrl.pressStart();
    vi.advanceTimersByTime(HOLD_TO_MUTE_MS);
    ctrl.pressEnd();
    ctrl.forceIdleIfTalking();
    expect(ctrl.getMode()).toBe('muted');

    expect(history).toEqual(['talking', 'idle', 'muted', 'idle', 'muted', 'talking', 'idle', 'muted']);
    ctrl.dispose();
  });
});

describe('D20 — deriveCupUiState (4 trạng thái nối & quy tắc ngủ/tỉnh)', () => {
  it('suy diễn đúng connecting, unpaired, connected và reconnecting/ngủ', () => {
    expect(deriveCupUiState('disconnected', null, false, false)).toMatchObject({
      connectionState: 'connecting',
      paired: false,
      isSleeping: false,
    });

    expect(deriveCupUiState('connected', { type: 'status', connection: 'unpaired', paired: false }, true)).toMatchObject({
      connectionState: 'unpaired',
      paired: false,
      isSleeping: false,
    });

    expect(deriveCupUiState('connected', { type: 'status', connection: 'connected', paired: true }, true)).toMatchObject({
      connectionState: 'connected',
      paired: true,
      isSleeping: false,
    });

    expect(
      deriveCupUiState('connected', { type: 'status', connection: 'reconnecting', paired: true, attempt: 4 }, true),
    ).toMatchObject({
      connectionState: 'reconnecting',
      paired: true,
      isSleeping: true,
      reconnectDetail: 'Lần thử #4',
    });

    expect(deriveCupUiState('disconnected', { type: 'status', connection: 'connected', paired: true }, true)).toMatchObject({
      connectionState: 'reconnecting',
      paired: true,
      isSleeping: true,
    });
  });
});
