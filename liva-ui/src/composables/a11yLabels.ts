import { ref } from 'vue';

/**
 * Shared language override ref used by both `useI18n` and zero-dependency
 * Cup components (`CupInfoOverlay.vue`) so `cup.html` never pulls `useGateway`
 * or Tauri platform runtime into its lean bundle (K17 / K68).
 */
export const previewLang = ref<string | null>(null);

export const a11yEnUS = {
  wg_send: 'Send message',
  a11y_pick_router_model: 'Choose Router GGUF model file',
  a11y_pick_expert_model: 'Choose Expert GGUF model file',
  a11y_pick_mmproj_model: 'Choose mmproj vision projector GGUF file',
  a11y_delete_avatar: 'Delete avatar model',
  a11y_delete_fact: 'Delete this fact',
  a11y_fact_locked_delete: 'Cannot delete a locked memory',
  a11y_close_planning: 'Close AI planning panel',
  a11y_send_plan_msg: 'Send planning message',
  a11y_delete_task: 'Delete task',
  a11y_dismiss_error: 'Dismiss error banner',
  a11y_toggle_diagnostics: 'Toggle diagnostics panel',
  a11y_expand_widget: 'Expand chat panel',
  a11y_close_tool_panel: 'Close tool panel',
  a11y_cup_info_close: 'Close device info panel',
  a11y_cup_info_dialog: 'Lyra Cup device information',
  // Font size preference (K68 / N62 part 2)
  set_font_size_section: 'Display & Accessibility',
  set_font_size_label: 'Interface font size',
  set_font_size_desc: 'Adjust text size across Lyra windows. Saved locally on this device.',
  set_font_size_small: 'Small',
  set_font_size_medium: 'Default',
  set_font_size_large: 'Large',
  set_font_size_toast: '✓ Font size updated to {size}',
} as const;

export const a11yViVN: Record<keyof typeof a11yEnUS, string> = {
  wg_send: 'Gửi tin nhắn',
  a11y_pick_router_model: 'Chọn tệp mô hình Router GGUF',
  a11y_pick_expert_model: 'Chọn tệp mô hình Expert GGUF',
  a11y_pick_mmproj_model: 'Chọn tệp máy chiếu thị giác mmproj GGUF',
  a11y_delete_avatar: 'Xóa mô hình nhân vật',
  a11y_delete_fact: 'Xóa sự thật này',
  a11y_fact_locked_delete: 'Không thể xóa ký ức đang khóa',
  a11y_close_planning: 'Đóng bảng lập kế hoạch AI',
  a11y_send_plan_msg: 'Gửi tin nhắn lập kế hoạch',
  a11y_delete_task: 'Xóa công việc',
  a11y_dismiss_error: 'Đóng thông báo lỗi',
  a11y_toggle_diagnostics: 'Bật hoặc tắt bảng chẩn đoán',
  a11y_expand_widget: 'Mở rộng khung trò chuyện',
  a11y_close_tool_panel: 'Đóng bảng công cụ',
  a11y_cup_info_close: 'Đóng trang thông tin',
  a11y_cup_info_dialog: 'Thông tin Cốc Lyra',
  // Tuỳ chọn cỡ chữ (K68 / N62 phần 2)
  set_font_size_section: 'Hiển thị & Trợ năng',
  set_font_size_label: 'Cỡ chữ giao diện',
  set_font_size_desc: 'Điều chỉnh cỡ chữ trên các màn hình của Lyra. Tự động lưu cục bộ trên máy này.',
  set_font_size_small: 'Nhỏ',
  set_font_size_medium: 'Mặc định',
  set_font_size_large: 'Lớn',
  set_font_size_toast: '✓ Đã đổi cỡ chữ sang {size}',
};

export type A11yLabelKey = keyof typeof a11yEnUS;

/**
 * Resolves an accessibility label without depending on `useGateway`.
 * Respects `previewLang` (shared with `useI18n`), explicit `lang`, or `<html lang>`,
 * defaulting to `'vi-VN'`.
 */
export function translateA11y(key: A11yLabelKey, lang?: string | null): string {
  const effective =
    lang ??
    previewLang.value ??
    (typeof document !== 'undefined' && document.documentElement?.lang?.toLowerCase().startsWith('en')
      ? 'en-US'
      : 'vi-VN');
  const dict = effective === 'en-US' ? a11yEnUS : a11yViVN;
  return dict[key];
}
