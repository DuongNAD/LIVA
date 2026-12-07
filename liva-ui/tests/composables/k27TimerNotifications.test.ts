import { describe, expect, it } from 'vitest';
import {
  MAX_VISIBLE_TIMER_ALERTS,
  formatRemainingMs,
  normalizeTimerFiredPayload,
  parseCupTimerDetail,
  useTimerNotifications,
} from '../../src/composables/useTimerNotifications';

describe('useTimerNotifications (K27 / BL-02)', () => {
  it('định dạng thời gian đếm ngược MM:SS và HH:MM:SS chính xác', () => {
    expect(formatRemainingMs(0)).toBe('00:00');
    expect(formatRemainingMs(-1500)).toBe('00:00');
    expect(formatRemainingMs(Number.NaN)).toBe('00:00');
    expect(formatRemainingMs(5_100)).toBe('00:06');
    expect(formatRemainingMs(65_000)).toBe('01:05');
    expect(formatRemainingMs(3_661_000)).toBe('01:01:01');
  });

  it('chuẩn hoá payload timer:fired an toàn và từ chối payload thiếu id', () => {
    expect(normalizeTimerFiredPayload(null)).toBeNull();
    expect(normalizeTimerFiredPayload({})).toBeNull();
    expect(normalizeTimerFiredPayload({ id: '   ' })).toBeNull();

    const alarm = normalizeTimerFiredPayload({
      id: 'a1',
      kind: 'alarm',
      label: '  Họp sáng\n',
      fire_at_ms: 1_760_000_000_000,
      fired_at_ms: 1_760_000_000_050,
      cup_connected: true,
      cup_device_id: 'cup-pi-1',
    });
    expect(alarm).toEqual({
      id: 'a1',
      kind: 'alarm',
      label: 'Họp sáng',
      fireAtMs: 1_760_000_000_000,
      firedAtMs: 1_760_000_000_050,
      cupConnected: true,
      cupDeviceId: 'cup-pi-1',
    });

    const fallbackTimer = normalizeTimerFiredPayload({
      id: 't1',
      cup_connected: false,
      cup_device_id: 'should-be-ignored',
    });
    expect(fallbackTimer?.kind).toBe('timer');
    expect(fallbackTimer?.label).toBe('Hẹn giờ');
    expect(fallbackTimer?.cupDeviceId).toBeNull();
  });

  it('giải mã STATE.detail của Cốc cho countdown, fired và clear, bỏ qua chuỗi lạ', () => {
    expect(parseCupTimerDetail(undefined)).toBeNull();
    expect(parseCupTimerDetail('')).toBeNull();
    expect(parseCupTimerDetail('unrelated_state_detail')).toBeNull();
    expect(parseCupTimerDetail('timer_clear')).toEqual({ mode: 'clear' });

    expect(parseCupTimerDetail('timer_countdown:t1|65000|Pha trà')).toEqual({
      mode: 'countdown',
      id: 't1',
      kind: 'timer',
      label: 'Pha trà',
      remainingMs: 65000,
    });
    expect(parseCupTimerDetail('timer_countdown:t1|-5|Bad')).toBeNull();
    expect(parseCupTimerDetail('timer_countdown:|1000|NoId')).toBeNull();

    expect(parseCupTimerDetail('timer_fired:a2|alarm|Dậy học')).toEqual({
      mode: 'fired',
      id: 'a2',
      kind: 'alarm',
      label: 'Dậy học',
      remainingMs: 0,
    });
    expect(parseCupTimerDetail('timer_fired:t2|timer|')).toEqual({
      mode: 'fired',
      id: 't2',
      kind: 'timer',
      label: 'Hẹn giờ',
      remainingMs: 0,
    });
    expect(parseCupTimerDetail('timer_fired:|timer|NoId')).toBeNull();
  });

  it('quản lý hàng đợi thông báo: chống trùng id, giới hạn tối đa và đóng được từng mục', () => {
    const { activeAlerts, pushTimerFired, dismissTimerAlert, clearTimerAlerts } =
      useTimerNotifications();

    expect(pushTimerFired({ id: 't1', kind: 'timer', label: 'A' })?.id).toBe('t1');
    expect(pushTimerFired({ id: 't1', kind: 'timer', label: 'A cập nhật' })?.label).toBe(
      'A cập nhật',
    );
    expect(activeAlerts.value).toHaveLength(1);
    expect(activeAlerts.value[0].label).toBe('A cập nhật');

    for (let i = 2; i <= MAX_VISIBLE_TIMER_ALERTS + 3; i += 1) {
      pushTimerFired({ id: `t${i}`, kind: 'timer', label: `Mục ${i}` });
    }
    expect(activeAlerts.value).toHaveLength(MAX_VISIBLE_TIMER_ALERTS);

    const firstId = activeAlerts.value[0].id;
    dismissTimerAlert(firstId);
    expect(activeAlerts.value.some((a) => a.id === firstId)).toBe(false);

    clearTimerAlerts();
    expect(activeAlerts.value).toHaveLength(0);
  });
});
