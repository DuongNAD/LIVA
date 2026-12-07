/**
 * voiceLanguage.ts — Ánh xạ mã ngôn ngữ giao diện sang mã `voice:set_language` của lõi Rust (K47 / BL-28).
 *
 * Đối chiếu mã nguồn lõi:
 * - `liva-native-core/src/commands/voice.rs:76-89`: nhận `{ "language": "<mã>" }`, gọi STT rồi TTS.
 * - `liva-native-core/src/stt/lang.rs:20-48`: `VERIFIED_LANG_IDS = [("vi-VN", 33), ("en-US", 0)]`,
 *   chuẩn hoá `trim().to_lowercase().replace('_', "-")` và so khớp cả locale đầy đủ lẫn tiền tố 2 ký tự.
 * - `liva-native-core/src/stt/mod.rs:190-195`: `should_use_parakeet()` kiểm `vi` / `vi-` / `vi_`.
 * - `liva-native-core/src/tts/mod.rs:612-635` & `tts/normalizer.rs:653-659`:
 *   lưu `trim().to_lowercase()`, chọn Piper/normalizer theo tiền tố `vi` / `en`.
 */

export type VoiceCoreLanguageCode = 'vi-VN' | 'en-US';

export const DEFAULT_VOICE_CORE_LANGUAGE: VoiceCoreLanguageCode = 'vi-VN';

/**
 * Chuyển mã ngôn ngữ giao diện (vd `'vi-VN'`, `'vi'`, `'en-US'`, `'en-GB'`)
 * sang mã chuẩn được cả STT và TTS của lõi Rust chấp nhận.
 * Trả `null` với mã rỗng hoặc chưa được lõi xác minh (`stt/lang.rs#VERIFIED_LANG_IDS`).
 */
export function mapUiLanguageToVoiceCore(uiLang: unknown): VoiceCoreLanguageCode | null {
  if (typeof uiLang !== 'string') return null;
  const norm = uiLang.trim().toLowerCase().replace(/_/g, '-');
  if (!norm) return null;
  if (norm === 'vi' || norm.startsWith('vi-')) return 'vi-VN';
  if (norm === 'en' || norm.startsWith('en-')) return 'en-US';
  return null;
}

/**
 * Thông báo lỗi toast khi đồng bộ ngôn ngữ giọng nói lúc khởi động (tránh import vòng với `useI18n`).
 */
export function formatVoiceLanguageSyncError(uiLang: unknown, detail: string): string {
  const mapped = mapUiLanguageToVoiceCore(uiLang);
  if (mapped === 'en-US') {
    return `Failed to sync voice language (STT/TTS) with core: ${detail}`;
  }
  return `Không thể đồng bộ ngôn ngữ nghe/nói (STT/TTS) với lõi: ${detail}`;
}
