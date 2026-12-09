import { describe, expect, it, vi } from 'vitest';
import {
  applyDangleExpressions,
  computeDangleBank,
  DANGLE_EXPRESSION_WEIGHTS,
  DANGLE_MAX_BANK_RAD,
} from '../../src/utils/avatarDangle';

describe('avatarDangle', () => {
  it('nghiêng ngược chiều kéo, tỉ lệ theo vận tốc và bị kẹp ở ±DANGLE_MAX_BANK_RAD', () => {
    expect(computeDangleBank(0)).toBeCloseTo(0, 10);
    expect(computeDangleBank(250)).toBeCloseTo(-0.1, 6);
    expect(computeDangleBank(-250)).toBeCloseTo(0.1, 6);
    expect(computeDangleBank(10_000)).toBe(-DANGLE_MAX_BANK_RAD);
    expect(computeDangleBank(-10_000)).toBe(DANGLE_MAX_BANK_RAD);
    expect(DANGLE_MAX_BANK_RAD).toBeLessThan(0.35);
  });

  it('vận tốc không hữu hạn thì không nghiêng', () => {
    expect(computeDangleBank(Number.NaN)).toBe(0);
    expect(computeDangleBank(Number.POSITIVE_INFINITY)).toBe(0);
  });

  it('bật thì đặt đúng trọng số dịu (ngạc nhiên nhẹ), tắt thì về 0, bỏ qua khi chưa có expression manager', () => {
    const setValue = vi.fn();
    applyDangleExpressions({ setValue }, true);
    expect(setValue).toHaveBeenCalledWith('surprised', DANGLE_EXPRESSION_WEIGHTS.surprised);
    expect(setValue).toHaveBeenCalledWith('oh', DANGLE_EXPRESSION_WEIGHTS.oh);
    expect(setValue).toHaveBeenCalledWith('aa', DANGLE_EXPRESSION_WEIGHTS.aa);
    expect(DANGLE_EXPRESSION_WEIGHTS.surprised).toBeLessThan(0.5);
    expect(DANGLE_EXPRESSION_WEIGHTS.oh).toBeLessThan(0.3);

    setValue.mockClear();
    applyDangleExpressions({ setValue }, false);
    expect(setValue.mock.calls.map(([, w]) => w)).toEqual([0, 0, 0]);

    expect(() => applyDangleExpressions(null, true)).not.toThrow();
    expect(() => applyDangleExpressions(undefined, false)).not.toThrow();
  });
});
