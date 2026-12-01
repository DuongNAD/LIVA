/**
 * useAvatarRimState.ts — Điều khiển biểu cảm viền sáng VRM theo trạng thái giọng nói
 * ===================================================================================
 * Nếu model VRM có một hoặc nhiều biểu cảm tuỳ chỉnh `rimListen`, `rimThink`,
 * `rimSpeak`, chuyển trọng số mượt (mặc định 200 ms, trong khoảng 150–300 ms) về 1
 * cho trạng thái hiện tại và 0 cho hai trạng thái còn lại. Model mặc định không có
 * các biểu cảm này sẽ không bị gọi `setValue` và không phát sinh lỗi.
 */
import { ref } from 'vue';

export type AvatarRimState = 'idle' | 'listen' | 'think' | 'speak';

export const RIM_EXPRESSION_NAMES = ['rimListen', 'rimThink', 'rimSpeak'] as const;
export type RimExpressionName = (typeof RIM_EXPRESSION_NAMES)[number];

export const RIM_STATE_TO_EXPRESSION: Readonly<
  Record<Exclude<AvatarRimState, 'idle'>, RimExpressionName>
> = {
  listen: 'rimListen',
  think: 'rimThink',
  speak: 'rimSpeak',
};

/** Thời gian chuyển mượt mặc định giữa các trạng thái viền sáng (200 ms). */
export const DEFAULT_RIM_TRANSITION_S = 0.2;

export interface RimExpressionManager {
  getExpression?: (name: string) => unknown | null | undefined;
  expressionMap?: Record<string, unknown>;
  customExpressionMap?: Record<string, unknown>;
  getValue?: (name: string) => number | null | undefined;
  setValue: (name: string, weight: number) => void;
}

export interface RimStateSources {
  isListening: boolean;
  isThinking: boolean;
  isSpeaking: boolean;
}

function clamp01(value: number): number {
  if (!Number.isFinite(value)) return 0;
  return Math.max(0, Math.min(1, value));
}

/**
 * Kiểm tra an toàn xem VRM `expressionManager` có khai báo biểu cảm `rim*` hay không.
 */
export function hasRimExpression(
  em: RimExpressionManager | null | undefined,
  name: RimExpressionName
): boolean {
  if (!em || typeof em.setValue !== 'function') return false;
  if (typeof em.getExpression === 'function') {
    return em.getExpression(name) != null;
  }
  if (em.customExpressionMap && Object.prototype.hasOwnProperty.call(em.customExpressionMap, name)) {
    return em.customExpressionMap[name] != null;
  }
  if (em.expressionMap && Object.prototype.hasOwnProperty.call(em.expressionMap, name)) {
    return em.expressionMap[name] != null;
  }
  return false;
}

/**
 * Suy ra trạng thái viền sáng từ ba nguồn tín hiệu UI (ưu tiên: nói > nghĩ > nghe > rảnh).
 */
export function deriveAvatarRimState(sources: RimStateSources): AvatarRimState {
  if (sources.isSpeaking) return 'speak';
  if (sources.isThinking) return 'think';
  if (sources.isListening) return 'listen';
  return 'idle';
}

const sharedAvatarRimState = ref<AvatarRimState>('idle');

export const avatarRimState = sharedAvatarRimState;

export function setAvatarRimState(state: AvatarRimState): void {
  sharedAvatarRimState.value = state;
}

export function getAvatarRimState(): AvatarRimState {
  return sharedAvatarRimState.value;
}

export interface UseAvatarRimStateApi {
  setState: (next: AvatarRimState) => void;
  getState: () => AvatarRimState;
  getWeights: () => Record<RimExpressionName, number>;
  isTransitioning: () => boolean;
  update: (em: RimExpressionManager | null | undefined, deltaSec: number) => void;
  reset: () => void;
}

export function useAvatarRimState(options?: {
  transitionDurationS?: number;
}): UseAvatarRimStateApi {
  const rawDuration = options?.transitionDurationS;
  const durationS =
    typeof rawDuration === 'number' && Number.isFinite(rawDuration) && rawDuration > 0
      ? rawDuration
      : DEFAULT_RIM_TRANSITION_S;

  let targetState: AvatarRimState = 'idle';
  const weights: Record<RimExpressionName, number> = {
    rimListen: 0,
    rimThink: 0,
    rimSpeak: 0,
  };
  let lastEm: RimExpressionManager | null = null;
  let lastApplied: Partial<Record<RimExpressionName, number>> = {};

  function targetWeightFor(name: RimExpressionName): number {
    if (targetState === 'idle') return 0;
    return RIM_STATE_TO_EXPRESSION[targetState] === name ? 1 : 0;
  }

  function setState(next: AvatarRimState): void {
    targetState = next;
  }

  function getState(): AvatarRimState {
    return targetState;
  }

  function getWeights(): Record<RimExpressionName, number> {
    return { ...weights };
  }

  function isTransitioning(): boolean {
    for (const name of RIM_EXPRESSION_NAMES) {
      if (weights[name] !== targetWeightFor(name)) return true;
    }
    return false;
  }

  function update(em: RimExpressionManager | null | undefined, deltaSec: number): void {
    const safeDelta = Number.isFinite(deltaSec) && deltaSec > 0 ? deltaSec : 0;
    const step = safeDelta / durationS;

    for (const name of RIM_EXPRESSION_NAMES) {
      const target = targetWeightFor(name);
      const current = weights[name];
      if (current === target) continue;
      if (step <= 0) continue;
      const diff = target - current;
      const next = Math.abs(diff) <= step ? target : current + Math.sign(diff) * step;
      weights[name] = clamp01(next);
    }

    if (!em || typeof em.setValue !== 'function') return;

    if (em !== lastEm) {
      lastEm = em;
      lastApplied = {};
    }

    for (const name of RIM_EXPRESSION_NAMES) {
      if (!hasRimExpression(em, name)) continue;
      const w = weights[name];
      if (lastApplied[name] !== w) {
        em.setValue(name, w);
        lastApplied[name] = w;
      }
    }
  }

  function reset(): void {
    targetState = 'idle';
    for (const name of RIM_EXPRESSION_NAMES) {
      weights[name] = 0;
    }
    lastEm = null;
    lastApplied = {};
  }

  return {
    setState,
    getState,
    getWeights,
    isTransitioning,
    update,
    reset,
  };
}
