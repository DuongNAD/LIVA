/**
 * cupRenderProfile.ts — Hồ sơ hiển thị nhẹ cho Cốc Lyra trên Raspberry Pi 5 (D44)
 * ===============================================================================
 * `cup.html` chạy trong Chromium kiosk trên Raspberry Pi 5 ở màn hình dọc 1080×2400 (50 Hz).
 * Hồ sơ `pi` (`?profile=pi` hoặc `<meta name="liva-cup-profile" content="pi">`) áp các trần
 * tiết kiệm GPU/CPU mà KHÔNG làm đổi hành vi hồ sơ mặc định của desktop:
 * - Trần tỉ lệ điểm ảnh (`maxRenderScale = 0.75` → 810×1800 thay vì 966×2147, giảm ~29.7% pixel);
 * - Trần 30 FPS (`maxFps = 30`, cả lúc đang nói/khẩu hình lẫn vòng đọc FFT RMS);
 * - Tắt WebGL MSAA (`antialias = false`);
 * - Tắt bóng tiếp xúc dưới chân (`contactShadow = false`, vốn vô hình trên nền #000000 của Cốc);
 * - Giới hạn bước phụ vật lý spring-bone (`maxPhysicsSubsteps = 1`);
 * - Tắt quét hộp bao click-through 10 Hz (`boundsPolling = false`, chỉ cần cho cửa sổ desktop);
 * - Tắt `backdrop-filter: blur(...)` và glow bóng mờ tốn băng thông trên nền WebGL.
 */

export type CupRenderProfileName = 'default' | 'pi';

export const CUP_RENDER_PROFILE_META_NAME = 'liva-cup-profile';
export const CUP_PI_MAX_RENDER_SCALE = 0.75;
export const CUP_PI_MAX_FPS = 30;

export interface AvatarRenderProfileConfig {
  readonly profile: CupRenderProfileName;
  /** Trần tỉ lệ điểm ảnh (render scale / DPR). `null` = dùng mặc định desktop (`MAX_RENDER_PIXELS`). */
  readonly maxRenderScale: number | null;
  /** Trần FPS tối đa (kể cả khi đang nói). `null` = không ép trần khi hoạt động. */
  readonly maxFps: number | null;
  /** Bật/tắt WebGL antialias (MSAA). */
  readonly antialias: boolean;
  /** Bật/tắt mesh bóng tiếp xúc dưới chân avatar. */
  readonly contactShadow: boolean;
  /** Số bước phụ tối đa cho `vrm.update()` mỗi khung hình. */
  readonly maxPhysicsSubsteps: number;
  /** Bật/tắt quét `Box3.setFromObject` 10 Hz phục vụ click-through desktop. */
  readonly boundsPolling: boolean;
  /** Tắt `backdrop-filter: blur(...)` và glow `box-shadow` nặng trên trang Cốc. */
  readonly disableBackdropBlur: boolean;
}

export const DEFAULT_AVATAR_RENDER_PROFILE: Readonly<AvatarRenderProfileConfig> = Object.freeze({
  profile: 'default',
  maxRenderScale: null,
  maxFps: null,
  antialias: true,
  contactShadow: true,
  maxPhysicsSubsteps: 2,
  boundsPolling: true,
  disableBackdropBlur: false,
});

export const PI_AVATAR_RENDER_PROFILE: Readonly<AvatarRenderProfileConfig> = Object.freeze({
  profile: 'pi',
  maxRenderScale: CUP_PI_MAX_RENDER_SCALE,
  maxFps: CUP_PI_MAX_FPS,
  antialias: false,
  contactShadow: false,
  maxPhysicsSubsteps: 1,
  boundsPolling: false,
  disableBackdropBlur: true,
});

export interface ResolveCupRenderProfileOptions {
  /** Giá trị hồ sơ truyền tường minh qua prop hoặc test. */
  profileProp?: string | null;
  /** Chuỗi query URL (mặc định đọc `window.location.search`). */
  search?: string | null;
  /** Giá trị thẻ `<meta name="liva-cup-profile">` (tuỳ chọn cho test hoặc cầu nối). */
  metaContent?: string | null;
  /** Tài liệu DOM dùng để đọc thẻ meta khi `metaContent` không truyền. */
  doc?: Document | null;
}

/** Chuẩn hoá tên hồ sơ về `'pi'` hoặc `'default'`. Mọi giá trị lạ rơi về `'default'`. */
export function parseCupRenderProfileName(raw: string | null | undefined): CupRenderProfileName {
  if (typeof raw !== 'string') return 'default';
  const normalized = raw.trim().toLowerCase();
  if (normalized === 'pi') return 'pi';
  return 'default';
}

/** Trả cấu hình hồ sơ hiển thị bất biến tương ứng với tên hồ sơ. */
export function getAvatarRenderProfile(
  profile: CupRenderProfileName | string | null | undefined
): AvatarRenderProfileConfig {
  return parseCupRenderProfileName(profile) === 'pi'
    ? PI_AVATAR_RENDER_PROFILE
    : DEFAULT_AVATAR_RENDER_PROFILE;
}

/**
 * Phân giải hồ sơ hiển thị cho `cup.html` theo thứ tự ưu tiên:
 * 1. `profileProp` (nếu có giá trị khác rỗng);
 * 2. Tham số query `?profile=<tên>` trên URL;
 * 3. Thẻ `<meta name="liva-cup-profile" content="<tên>">` (nếu cầu nối chèn vào);
 * 4. Mặc định `'default'` (giữ nguyên hành vi desktop).
 */
export function resolveCupRenderProfile(
  options: ResolveCupRenderProfileOptions = {}
): AvatarRenderProfileConfig {
  const propValue = options.profileProp?.trim();
  if (propValue) {
    return getAvatarRenderProfile(propValue);
  }

  const rawSearch =
    options.search !== undefined
      ? options.search
      : typeof window !== 'undefined'
        ? window.location?.search ?? ''
        : '';
  if (rawSearch) {
    const params = new URLSearchParams(rawSearch);
    const queryProfile = params.get('profile')?.trim();
    if (queryProfile) {
      return getAvatarRenderProfile(queryProfile);
    }
  }

  let metaValue = options.metaContent?.trim() ?? '';
  if (!metaValue && options.metaContent === undefined) {
    const doc = options.doc ?? (typeof document !== 'undefined' ? document : null);
    if (doc) {
      const metaEl = doc.querySelector(`meta[name="${CUP_RENDER_PROFILE_META_NAME}"]`);
      metaValue = metaEl?.getAttribute('content')?.trim() ?? '';
    }
  }
  if (metaValue) {
    return getAvatarRenderProfile(metaValue);
  }

  return DEFAULT_AVATAR_RENDER_PROFILE;
}

/**
 * Khoảng cách khung hình tối thiểu (ms) tương ứng với trần `maxFps`.
 * Làm tròn xuống (`Math.floor`) khớp `ECO_FRAME_INTERVAL_MS = 33` cho 30 FPS
 * để dao động vsync nhẹ trên màn 60/120 Hz không làm rớt xuống 20/24 FPS.
 * Trả `0` khi không đặt trần (`null`, `<= 0` hoặc không hữu hạn).
 */
export function computeMinFrameIntervalMs(maxFps: number | null | undefined): number {
  if (typeof maxFps !== 'number' || !Number.isFinite(maxFps) || maxFps <= 0) {
    return 0;
  }
  return Math.floor(1000 / maxFps);
}
