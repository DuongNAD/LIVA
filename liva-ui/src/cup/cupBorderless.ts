/**
 * cupBorderless.ts — Chế độ "không viền" của trang Cốc Lyra
 * ==========================================================
 * Trong cốc, màn AMOLED DFR1262 nằm sau ống acrylic dán phim khói (vỏ Rev 6.2.1). Điểm ảnh đen
 * tắt hẳn nên quanh Lyra không có gì phát sáng, và người xem chỉ thấy Lyra đứng trong cốc.
 * Thứ gì sáng mà chạy dọc mép màn hoặc đóng thành hộp chữ nhật đều vẽ lại hình tấm màn,
 * làm mất ảo giác đó.
 *
 * Chế độ `borderless` (mặc định với hồ sơ `pi`, tức là trên cốc thật):
 * 1. Bỏ khung viền xanh chạy sát bốn mép màn mỗi khi đang nghe. Đèn báo "Đang nghe" (D27)
 *    vẫn hiện, chỉ bỏ hộp nền, viền và quầng sáng quanh nó.
 * 2. Ẩn thanh trạng thái khi đã nối và đã ghép đôi; hiện lại ngay khi mất nối hoặc chưa ghép đôi.
 * 3. Ẩn cụm nút đáy và dòng trạng thái cầu nối: màn DFR1262 không có cảm ứng, còn tắt mic
 *    dùng nút cứng PBS-11B trên đế.
 * 4. Ẩn biểu ngữ "Đang nói": Lyra đã nhép miệng và có tiếng.
 * Biểu ngữ riêng tư camera, hẹn giờ, mic đang tắt, lớp ngủ, lớp tối dần và trang thông tin
 * giữ nguyên chức năng.
 *
 * `?ui=full` hiện đủ giao diện (gỡ lỗi trên cốc); `?ui=borderless` bật chế độ này ở hồ sơ desktop.
 */

import type { CupUiConnectionState } from './cupConnectionState';
import type { CupRenderProfileName } from './cupRenderProfile';

export type CupUiMode = 'full' | 'borderless';

/** Tham số URL chọn chế độ giao diện: `?ui=full` hoặc `?ui=borderless`. */
export const CUP_UI_MODE_QUERY_PARAM = 'ui';

export interface ResolveCupUiModeOptions {
  /** Hồ sơ hiển thị đã chốt (`pi` trên cốc thật). */
  profile: CupRenderProfileName;
  /** Chuỗi query URL; bỏ trống thì đọc `window.location.search`. */
  search?: string | null;
}

function readSearch(search: string | null | undefined): string {
  if (search !== undefined) return search ?? '';
  if (typeof window === 'undefined') return '';
  return window.location.search;
}

/** Chọn chế độ giao diện: URL thắng, nếu không thì `pi` → `borderless`, còn lại → `full`. */
export function resolveCupUiMode(options: ResolveCupUiModeOptions): CupUiMode {
  const raw = new URLSearchParams(readSearch(options.search))
    .get(CUP_UI_MODE_QUERY_PARAM)
    ?.trim()
    .toLowerCase();
  if (raw === 'full' || raw === 'borderless') return raw;
  return options.profile === 'pi' ? 'borderless' : 'full';
}

export interface CupStatusBarVisibilityInput {
  uiMode: CupUiMode;
  connectionState: CupUiConnectionState;
  paired: boolean;
}

/**
 * Thanh trạng thái có hiện không. Ở `full` luôn hiện như cũ. Ở `borderless` chỉ hiện khi có
 * chuyện cần người dùng biết: chưa nối xong, đang nối lại, hoặc chưa ghép đôi.
 */
export function isCupStatusBarVisible(input: CupStatusBarVisibilityInput): boolean {
  if (input.uiMode === 'full') return true;
  return input.connectionState !== 'connected' || !input.paired;
}
