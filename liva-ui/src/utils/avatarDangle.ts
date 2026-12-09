/**
 * Thông số trạng thái "bị nhấc gáy" (dangle), dùng chung cho worker vẽ avatar
 * (`workers/avatarWorker.ts`) và đường vẽ trên luồng chính (`composables/use3DModel.ts`).
 * Trước đây mỗi nơi giữ một bản số riêng, giống hệt nhau.
 *
 * Các giá trị cũ là surprised 0,85 + oh 0,4 + aa 0,15 và nghiêng tối đa ±0,35 rad.
 * Trên Pi 5 (09/12/2026), chủ dự án thấy lúc bị nhấc lên lắc Lyra trông hoảng hốt và méo mặt.
 * Phần méo mặt chủ yếu do tóc mái bị hất qua mắt (đã sửa ở `vrmHairAnchor.ts`); ở đây
 * biểu cảm và độ nghiêng được hạ xuống cho dịu hơn.
 */

/** Trọng số biểu cảm khi đang bị nhấc: ngạc nhiên nhẹ, miệng chúm khẽ. */
export const DANGLE_EXPRESSION_WEIGHTS: Readonly<Record<'surprised' | 'oh' | 'aa', number>> =
  Object.freeze({ surprised: 0.3, oh: 0.15, aa: 0 });

/** Góc nghiêng thân tối đa (rad) khi bị kéo qua lại. */
export const DANGLE_MAX_BANK_RAD = 0.2;

/** Độ nghiêng (rad) trên mỗi px/s vận tốc ngang của con trỏ. */
export const DANGLE_BANK_RAD_PER_PX_S = 0.0004;

/** Góc nghiêng thân đích theo vận tốc ngang của con trỏ (px/s); kéo sang phải thì thân nghiêng ngược lại. */
export function computeDangleBank(pointerVelocityX: number): number {
  if (!Number.isFinite(pointerVelocityX)) return 0;
  const bank = -pointerVelocityX * DANGLE_BANK_RAD_PER_PX_S;
  return Math.max(-DANGLE_MAX_BANK_RAD, Math.min(DANGLE_MAX_BANK_RAD, bank));
}

/** Phần tối thiểu cần từ `VRMExpressionManager`. */
export interface DangleExpressionTarget {
  setValue(name: string, weight: number): void;
}

/** Bật (đặt trọng số dangle) hoặc tắt (về 0) các biểu cảm của trạng thái bị nhấc. */
export function applyDangleExpressions(
  target: DangleExpressionTarget | null | undefined,
  active: boolean
): void {
  if (!target) return;
  for (const [name, weight] of Object.entries(DANGLE_EXPRESSION_WEIGHTS)) {
    target.setValue(name, active ? weight : 0);
  }
}
