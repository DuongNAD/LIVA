import { describe, it, expect, vi, beforeEach } from 'vitest';
import {
  DEFAULT_RIM_TRANSITION_S,
  RIM_EXPRESSION_NAMES,
  deriveAvatarRimState,
  getAvatarRimState,
  hasRimExpression,
  setAvatarRimState,
  useAvatarRimState,
  type RimExpressionManager,
  type RimExpressionName,
} from '../../src/composables/useAvatarRimState';

function createFakeExpressionManager(
  supported: readonly string[] = RIM_EXPRESSION_NAMES,
  mode: 'getExpression' | 'customExpressionMap' | 'expressionMap' = 'getExpression'
): RimExpressionManager & {
  values: Record<string, number>;
  setValueCalls: Array<[string, number]>;
} {
  const values: Record<string, number> = {};
  const setValueCalls: Array<[string, number]> = [];
  const supportedSet = new Set(supported);
  const mapObj: Record<string, unknown> = {};
  for (const name of supported) {
    mapObj[name] = { name };
  }

  const em: RimExpressionManager & {
    values: Record<string, number>;
    setValueCalls: Array<[string, number]>;
  } = {
    values,
    setValueCalls,
    getValue: vi.fn((name: string) => (name in values ? values[name] : null)),
    setValue: vi.fn((name: string, weight: number) => {
      setValueCalls.push([name, weight]);
      values[name] = weight;
    }),
  };

  if (mode === 'getExpression') {
    em.getExpression = vi.fn((name: string) => (supportedSet.has(name) ? { name } : null));
  } else if (mode === 'customExpressionMap') {
    em.customExpressionMap = mapObj;
  } else {
    em.expressionMap = mapObj;
  }

  return em;
}

function advanceFrames(
  rim: ReturnType<typeof useAvatarRimState>,
  em: RimExpressionManager | null | undefined,
  totalSec: number,
  stepSec = 0.016
) {
  let elapsed = 0;
  while (elapsed < totalSec) {
    const dt = Math.min(stepSec, totalSec - elapsed);
    rim.update(em, dt);
    elapsed += dt;
  }
}

describe('useAvatarRimState', () => {
  beforeEach(() => {
    setAvatarRimState('idle');
  });

  it('(1) VRM không có biểu cảm rim* thì không gọi setValue cho rim* và không ném lỗi', () => {
    const emNoExpr = createFakeExpressionManager(['happy', 'blink']);
    const emBare: RimExpressionManager = { setValue: vi.fn() };
    const rim = useAvatarRimState();

    expect(() => {
      rim.update(null, 0.016);
      rim.update(undefined, 0.016);
    }).not.toThrow();

    for (const state of ['listen', 'think', 'speak', 'idle'] as const) {
      rim.setState(state);
      expect(() => {
        advanceFrames(rim, emNoExpr, 0.25);
        advanceFrames(rim, emBare, 0.25);
      }).not.toThrow();
    }

    const rimCalls = emNoExpr.setValueCalls.filter(([name]) => name.startsWith('rim'));
    expect(rimCalls).toEqual([]);
    expect(emBare.setValue).not.toHaveBeenCalled();
  });

  it('(2) Đổi trạng thái nghe → nghĩ → nói → rảnh thì đặt đúng biểu cảm và hạ các cái khác về 0 trong ~200 ms', () => {
    const em = createFakeExpressionManager(RIM_EXPRESSION_NAMES, 'getExpression');
    const rim = useAvatarRimState();
    expect(DEFAULT_RIM_TRANSITION_S).toBeGreaterThanOrEqual(0.15);
    expect(DEFAULT_RIM_TRANSITION_S).toBeLessThanOrEqual(0.3);

    // idle → listen (một nửa thời gian = 0.1 s → ~0.5)
    rim.setState('listen');
    expect(rim.isTransitioning()).toBe(true);
    rim.update(em, 0.1);
    expect(em.values.rimListen).toBeCloseTo(0.5, 5);
    expect(em.values.rimThink ?? 0).toBe(0);
    expect(em.values.rimSpeak ?? 0).toBe(0);
    expect(rim.isTransitioning()).toBe(true);

    // hoàn tất listen
    rim.update(em, 0.15);
    expect(em.values.rimListen).toBe(1);
    expect(em.values.rimThink ?? 0).toBe(0);
    expect(em.values.rimSpeak ?? 0).toBe(0);
    expect(rim.isTransitioning()).toBe(false);

    // listen → think
    rim.setState('think');
    rim.update(em, 0.1);
    expect(em.values.rimListen).toBeCloseTo(0.5, 5);
    expect(em.values.rimThink).toBeCloseTo(0.5, 5);
    rim.update(em, 0.1);
    expect(em.values.rimListen).toBe(0);
    expect(em.values.rimThink).toBe(1);
    expect(em.values.rimSpeak ?? 0).toBe(0);
    expect(rim.isTransitioning()).toBe(false);

    // think → speak
    rim.setState('speak');
    advanceFrames(rim, em, 0.22);
    expect(em.values.rimListen).toBe(0);
    expect(em.values.rimThink).toBe(0);
    expect(em.values.rimSpeak).toBe(1);
    expect(rim.isTransitioning()).toBe(false);

    // speak → idle
    rim.setState('idle');
    advanceFrames(rim, em, 0.22);
    expect(em.values.rimListen).toBe(0);
    expect(em.values.rimThink).toBe(0);
    expect(em.values.rimSpeak).toBe(0);
    expect(rim.isTransitioning()).toBe(false);
  });

  it('(3) Trọng số luôn nằm trong khoảng [0, 1] dù delta âm, rất lớn, NaN hay đổi trạng thái liên tục', () => {
    const em = createFakeExpressionManager(RIM_EXPRESSION_NAMES);
    const rim = useAvatarRimState({ transitionDurationS: 0.2 });

    rim.setState('listen');
    rim.update(em, -5);
    rim.update(em, 0);
    rim.update(em, Number.NaN);
    rim.update(em, Number.POSITIVE_INFINITY);
    rim.update(em, 999);

    const sequence = ['think', 'speak', 'listen', 'idle', 'speak', 'think', 'idle'] as const;
    for (const next of sequence) {
      rim.setState(next);
      for (let i = 0; i < 4; i += 1) {
        rim.update(em, 0.032);
      }
    }
    advanceFrames(rim, em, 0.25);

    expect(em.setValueCalls.length).toBeGreaterThan(0);
    for (const [, weight] of em.setValueCalls) {
      expect(Number.isFinite(weight)).toBe(true);
      expect(weight).toBeGreaterThanOrEqual(0);
      expect(weight).toBeLessThanOrEqual(1);
    }
  });

  it('chỉ cập nhật đúng các biểu cảm rim* thực sự có mặt (kể cả khi chỉ có một phần hoặc dùng map)', () => {
    const partial = createFakeExpressionManager(['rimListen', 'rimSpeak'], 'customExpressionMap');
    const fullMap = createFakeExpressionManager(RIM_EXPRESSION_NAMES, 'expressionMap');
    const rim = useAvatarRimState();

    rim.setState('think');
    advanceFrames(rim, partial, 0.25);
    expect(partial.setValueCalls.some(([name]) => name === 'rimThink')).toBe(false);

    rim.setState('speak');
    advanceFrames(rim, partial, 0.25);
    expect(partial.values.rimSpeak).toBe(1);
    expect(partial.values.rimListen ?? 0).toBe(0);

    // Đổi sang instance expressionManager mới (đổi model) sẽ áp lại giá trị hiện tại
    rim.update(fullMap, 0);
    expect(fullMap.values.rimSpeak).toBe(1);
    expect(fullMap.values.rimListen).toBe(0);
    expect(fullMap.values.rimThink).toBe(0);

    expect(hasRimExpression(null, 'rimListen')).toBe(false);
    expect(hasRimExpression(fullMap, 'rimSpeak')).toBe(true);
  });

  it('deriveAvatarRimState áp dụng đúng thứ tự ưu tiên nói > nghĩ > nghe > rảnh và reset() đưa trọng số về 0', () => {
    expect(deriveAvatarRimState({ isListening: false, isThinking: false, isSpeaking: false })).toBe('idle');
    expect(deriveAvatarRimState({ isListening: true, isThinking: false, isSpeaking: false })).toBe('listen');
    expect(deriveAvatarRimState({ isListening: true, isThinking: true, isSpeaking: false })).toBe('think');
    expect(deriveAvatarRimState({ isListening: true, isThinking: true, isSpeaking: true })).toBe('speak');

    setAvatarRimState('speak');
    expect(getAvatarRimState()).toBe('speak');

    const rim = useAvatarRimState();
    const em = createFakeExpressionManager();
    rim.setState('speak');
    rim.update(em, 0.25);
    expect(rim.getWeights().rimSpeak).toBe(1);

    rim.reset();
    expect(rim.getState()).toBe('idle');
    for (const name of RIM_EXPRESSION_NAMES satisfies readonly RimExpressionName[]) {
      expect(rim.getWeights()[name]).toBe(0);
    }
  });
});
