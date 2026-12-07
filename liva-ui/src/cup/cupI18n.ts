import { computed } from 'vue';
import { a11yEnUS, a11yViVN, previewLang } from '../composables/a11yLabels';

/**
 * Lean, zero-dependency i18n module for standalone Cup web UI (`cup.html`).
 *
 * Intentionally avoids importing `useGateway` or `platform` (`@tauri-apps/*`)
 * so `dist/cup.html` stays strictly isolated per K17 (`cupBundleSplit.test.ts`)
 * while sharing `previewLang` with desktop/tests via `a11yLabels.ts`.
 */
export const cupEnUS = {
  // CupInfoOverlay (K80 PR B / N62)
  cup_info_eyebrow: 'LYRA IN A CUP',
  cup_info_title: 'Device Information',
  cup_info_server_ip: 'LIVA Server IP',
  cup_info_cup_address: 'Cup Address',
  cup_info_pairing: 'Pairing',
  cup_info_connection: 'Connection',
  cup_info_fingerprint: 'Server Fingerprint',
  cup_info_version: 'Version',
  cup_info_hint: 'Swipe down from the top edge, tap the top bar 3 times, or press I / F1 to toggle · Esc to close',
  // CupApp banners, overlays & controls (K80 PR B / N62)
  cup_mic_muted_label: 'Mic muted',
  cup_mic_muted_hw: 'Locked by hardware button on base',
  cup_mic_muted_ui: 'Hold or tap to unmute',
  cup_speaking_label: 'Speaking',
  cup_speaking_detail: 'Lyra is replying',
  cup_timer_alarm: '⏰ Alarm',
  cup_timer_fired: '⏰ Time is up',
  cup_timer_countdown: '⏳ Countdown',
  cup_sleep_text: 'Lyra is resting — waiting to reconnect to LIVA',
  cup_presence_dim_hint: 'Away · tap screen or move closer to wake',
  cup_talk_muted: 'Mic muted',
  cup_talk_talking: 'Speaking…',
  cup_talk_idle: 'Tap to talk',
  cup_talk_hint_hw_muted: 'Locked by base button · press base button to unlock',
  cup_talk_hint_muted: 'Tap to talk · Hold to unmute (Space)',
  cup_talk_hint_talking: 'Tap to stop · Hold to mute (Space)',
  cup_talk_hint_idle: 'Tap to talk · Hold to mute (Space)',
  cup_presence_off: 'Presence: off',
  cup_presence_present: 'Present',
  cup_presence_away: 'Away',
  cup_presence_watching: 'Observing…',
  ...a11yEnUS,
} as const;

export const cupViVN: Record<keyof typeof cupEnUS, string> = {
  // CupInfoOverlay (K80 PR B / N62)
  cup_info_eyebrow: 'LYRA IN A CUP',
  cup_info_title: 'Thông tin thiết bị',
  cup_info_server_ip: 'IP máy chủ LIVA',
  cup_info_cup_address: 'Địa chỉ Cốc',
  cup_info_pairing: 'Ghép đôi',
  cup_info_connection: 'Kết nối',
  cup_info_fingerprint: 'Vân tay máy chủ',
  cup_info_version: 'Phiên bản',
  cup_info_hint: 'Vuốt xuống từ mép trên, chạm 3 lần thanh trên hoặc nhấn phím I / F1 để bật tắt · Esc để đóng',
  // CupApp banners, overlays & controls (K80 PR B / N62)
  cup_mic_muted_label: 'Mic đang tắt',
  cup_mic_muted_hw: 'Đã khoá bằng nút trên đế',
  cup_mic_muted_ui: 'Nhấn giữ hoặc bấm để mở lại',
  cup_speaking_label: 'Đang nói',
  cup_speaking_detail: 'Lyra đang trả lời',
  cup_timer_alarm: '⏰ Báo thức',
  cup_timer_fired: '⏰ Hết giờ',
  cup_timer_countdown: '⏳ Đếm ngược',
  cup_sleep_text: 'Lyra đang nghỉ — chờ nối lại với LIVA',
  cup_presence_dim_hint: 'Vắng người · chạm màn hình hoặc tiến lại gần để sáng lại',
  cup_talk_muted: 'Mic đang tắt',
  cup_talk_talking: 'Đang nói…',
  cup_talk_idle: 'Bấm để nói',
  cup_talk_hint_hw_muted: 'Đã khoá bằng nút trên đế · bấm nút đế để mở',
  cup_talk_hint_muted: 'Bấm nói · Giữ mở mic (Space)',
  cup_talk_hint_talking: 'Bấm dừng · Giữ tắt mic (Space)',
  cup_talk_hint_idle: 'Bấm nói · Giữ tắt mic (Space)',
  cup_presence_off: 'Hiện diện: tắt',
  cup_presence_present: 'Có người',
  cup_presence_away: 'Vắng mặt',
  cup_presence_watching: 'Đang quan sát…',
  ...a11yViVN,
};

export type CupI18nKey = keyof typeof cupEnUS;

const cupDictionaries: Record<string, Record<string, string>> = {
  'en-US': cupEnUS,
  'vi-VN': cupViVN,
};

function normalizeCupLang(raw: string | null | undefined): 'en-US' | 'vi-VN' | null {
  if (!raw) return null;
  const trimmed = raw.trim().toLowerCase();
  if (trimmed.startsWith('en')) return 'en-US';
  if (trimmed.startsWith('vi')) return 'vi-VN';
  return null;
}

export function resolveCupLanguage(): 'en-US' | 'vi-VN' {
  const fromPreview = normalizeCupLang(previewLang.value);
  if (fromPreview) return fromPreview;

  if (typeof window !== 'undefined' && window.location?.search) {
    const queryLang = normalizeCupLang(new URLSearchParams(window.location.search).get('lang'));
    if (queryLang) return queryLang;
  }

  if (typeof document !== 'undefined') {
    const docLang = normalizeCupLang(document.documentElement?.lang);
    if (docLang) return docLang;
  }

  return 'vi-VN';
}

export function useI18n() {
  const setPreviewLanguage = (lang: string | null) => {
    previewLang.value = lang;
  };

  const currentLang = computed<'en-US' | 'vi-VN'>(() => resolveCupLanguage());

  const t = (key: CupI18nKey | string, params?: Record<string, string | number>): string => {
    const dict = cupDictionaries[currentLang.value] || cupDictionaries['vi-VN'];
    let text = dict[key] || key;
    if (params) {
      for (const [k, v] of Object.entries(params)) {
        text = text.replace(`{${k}}`, String(v));
      }
    }
    return text;
  };

  return { t, currentLang, setPreviewLanguage };
}

export const useCupI18n = useI18n;
