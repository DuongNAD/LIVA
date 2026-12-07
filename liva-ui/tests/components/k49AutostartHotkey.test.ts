/**
 * k49AutostartHotkey.test.ts — K49 (AUTOSTART-HOTKEY, BL-26 phần 1)
 * ==================================================================
 * Kiểm chứng:
 * 1. Tuỳ chọn "Khởi động cùng Windows" mặc định TẮT và không tự gọi `enable()` lúc mount.
 * 2. Bật gọi `@tauri-apps/plugin-autostart#enable()`, tắt gọi `disable()`;
 *    lỗi plugin sẽ rollback checkbox và báo toast lỗi.
 * 3. Trạng thái phím tắt toàn cục `Ctrl+Shift+S`: hiện badge đang hoạt động khi đăng ký thành công,
 *    và hiện cảnh báo `role="alert"` (không làm chết app) khi xung đột phím.
 * 4. Mọi khoá i18n mới K49 có đủ bản dịch vi-VN và en-US.
 * 5. `WidgetApp.vue` nối sự kiện `liva:global-sensory-capture` tới cùng hàm `triggerSensoryCapture()`
 *    như `handleKeydown` (Ctrl+Shift+S), gọi `sendMsg('vision:capture')`.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { ref } from "vue";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

const isEnabledMock = vi.fn<() => Promise<boolean>>();
const enableMock = vi.fn<() => Promise<void>>();
const disableMock = vi.fn<() => Promise<void>>();

vi.mock("@tauri-apps/plugin-autostart", () => ({
  isEnabled: () => isEnabledMock(),
  enable: () => enableMock(),
  disable: () => disableMock(),
}));

const invokeMock = vi.fn<(cmd: string, args?: unknown) => Promise<unknown>>();
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (cmd: string, args?: unknown) => invokeMock(cmd, args),
}));

const listenHandlers = new Map<string, (ev: { payload: unknown }) => void>();
const unlistenMock = vi.fn();
const listenMock = vi.fn(async (event: string, cb: (ev: { payload: unknown }) => void) => {
  listenHandlers.set(event, cb);
  return unlistenMock;
});

vi.mock("@tauri-apps/api/event", () => ({
  listen: (event: string, cb: (ev: { payload: unknown }) => void) => listenMock(event, cb),
}));

const userProfileRef = ref<{ name?: string; language?: string } | null>({
  name: "LyraUser",
  language: "vi-VN",
});
const configDataRef = ref<Record<string, unknown>>({ system: { geolocationEnabled: false } });
const sendMsgMock = vi.fn();
const updateConfigMock = vi.fn();

vi.mock("../../src/composables/useGateway", () => ({
  useGateway: () => ({
    userProfile: userProfileRef,
    configData: configDataRef,
    observationConsent: ref({ granted: false, active: false, updatedAt: null }),
    sendMsg: sendMsgMock,
    updateConfig: updateConfigMock,
    onMemoryResetResult: vi.fn(),
    offMemoryResetResult: vi.fn(),
  }),
}));

const toastSuccessMock = vi.fn();
const toastErrorMock = vi.fn();
vi.mock("../../src/composables/useToast", () => ({
  useToast: () => ({
    success: toastSuccessMock,
    error: toastErrorMock,
    info: vi.fn(),
  }),
}));

vi.mock("../../src/utils/logger", () => ({
  logger: { info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() },
}));

import SettingsView from "../../src/components/dashboard/SettingsView.vue";
import { useI18n } from "../../src/composables/useI18n";

const K49_I18N_KEYS = [
  "set_desktop_section",
  "set_autostart_label",
  "set_autostart_desc",
  "set_autostart_desktop_only",
  "set_autostart_enabled_toast",
  "set_autostart_disabled_toast",
  "set_autostart_err",
  "set_hotkey_title",
  "set_hotkey_desc",
  "set_hotkey_active",
  "set_hotkey_conflict",
] as const;

describe("K49 — Autostart (default OFF) & Global Shortcut Ctrl+Shift+S", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    listenHandlers.clear();
    userProfileRef.value = { name: "LyraUser", language: "vi-VN" };
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    isEnabledMock.mockResolvedValue(false);
    enableMock.mockResolvedValue(undefined);
    disableMock.mockResolvedValue(undefined);
    invokeMock.mockResolvedValue({
      shortcut: "Ctrl+Shift+S",
      registered: true,
      error: null,
    });
  });

  afterEach(() => {
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  });

  it("mặc định tắt lúc mở Cài đặt và không tự gọi enable()", async () => {
    const wrapper = mount(SettingsView, {
      global: { stubs: { ObservationConsentPanel: true } },
    });
    await flushPromises();

    const toggle = wrapper.get('[data-testid="autostart-toggle"]').element as HTMLInputElement;
    expect(toggle.checked).toBe(false);
    expect(toggle.disabled).toBe(false);
    expect(isEnabledMock).toHaveBeenCalledTimes(1);
    expect(enableMock).not.toHaveBeenCalled();
    expect(disableMock).not.toHaveBeenCalled();
    expect(wrapper.find('[data-testid="global-shortcut-active-badge"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="global-shortcut-conflict-warning"]').exists()).toBe(false);

    wrapper.unmount();
    await flushPromises();
    expect(unlistenMock).toHaveBeenCalled();
  });

  it("bật rồi tắt tuỳ chọn Khởi động cùng Windows gọi đúng enable() và disable() của plugin", async () => {
    const wrapper = mount(SettingsView, {
      global: { stubs: { ObservationConsentPanel: true } },
    });
    await flushPromises();

    const checkbox = wrapper.get('[data-testid="autostart-toggle"]');

    // Bật
    await checkbox.setValue(true);
    await flushPromises();
    expect(enableMock).toHaveBeenCalledTimes(1);
    expect(disableMock).not.toHaveBeenCalled();
    expect((checkbox.element as HTMLInputElement).checked).toBe(true);
    expect(toastSuccessMock).toHaveBeenCalledWith("✓ Đã bật khởi động cùng Windows");

    // Tắt lại
    await checkbox.setValue(false);
    await flushPromises();
    expect(disableMock).toHaveBeenCalledTimes(1);
    expect((checkbox.element as HTMLInputElement).checked).toBe(false);
    expect(toastSuccessMock).toHaveBeenCalledWith("✓ Đã tắt khởi động cùng Windows");

    wrapper.unmount();
  });

  it("khi plugin autostart trả lỗi thì rollback checkbox và báo toast lỗi", async () => {
    enableMock.mockRejectedValueOnce(new Error("Access denied to HKCU Run"));
    const wrapper = mount(SettingsView, {
      global: { stubs: { ObservationConsentPanel: true } },
    });
    await flushPromises();

    const checkbox = wrapper.get('[data-testid="autostart-toggle"]');
    await checkbox.setValue(true);
    await flushPromises();

    expect(enableMock).toHaveBeenCalledTimes(1);
    expect((checkbox.element as HTMLInputElement).checked).toBe(false);
    expect(toastErrorMock).toHaveBeenCalledWith(
      expect.stringContaining("Access denied to HKCU Run"),
    );

    wrapper.unmount();
  });

  it("khi phím tắt Ctrl+Shift+S bị ứng dụng khác giữ thì hiển thị cảnh báo trong Cài đặt và app vẫn sống", async () => {
    invokeMock.mockResolvedValueOnce({
      shortcut: "Ctrl+Shift+S",
      registered: false,
      error: "HotKey already registered",
    });

    const wrapper = mount(SettingsView, {
      global: { stubs: { ObservationConsentPanel: true } },
    });
    await flushPromises();

    expect(wrapper.find('[data-testid="global-shortcut-active-badge"]').exists()).toBe(false);
    const warn = wrapper.get('[data-testid="global-shortcut-conflict-warning"]');
    expect(warn.attributes("role")).toBe("alert");
    expect(warn.text()).toContain("HotKey already registered");

    // Cập nhật động qua sự kiện `liva:global-shortcut-status`
    const cb = listenHandlers.get("liva:global-shortcut-status");
    expect(cb).toBeDefined();
    cb?.({
      payload: { shortcut: "Ctrl+Shift+S", registered: true, error: null },
    });
    await flushPromises();
    expect(wrapper.find('[data-testid="global-shortcut-active-badge"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="global-shortcut-conflict-warning"]').exists()).toBe(false);

    wrapper.unmount();
  });

  it("mọi khoá i18n K49 có đủ bản dịch vi-VN và en-US và WidgetApp nối liva:global-sensory-capture tới triggerSensoryCapture", () => {
    const { t } = useI18n();
    for (const lang of ["vi-VN", "en-US"] as const) {
      userProfileRef.value = { name: "LyraUser", language: lang };
      for (const key of K49_I18N_KEYS) {
        const val = t(key);
        expect(val, `thiếu bản dịch ${lang} cho ${key}`).not.toBe(key);
        expect(val.trim().length).toBeGreaterThan(0);
      }
    }

    const widgetSrc = readFileSync(
      resolve(__dirname, "../../src/WidgetApp.vue"),
      "utf-8",
    );
    expect(widgetSrc).toContain("listen('liva:global-sensory-capture'");
    expect(widgetSrc).toContain("triggerSensoryCapture()");
    // Cả handleKeydown lẫn listener toàn cục đều gọi cùng hàm triggerSensoryCapture
    const calls = widgetSrc.match(/triggerSensoryCapture\(\)/g) ?? [];
    expect(calls.length).toBeGreaterThanOrEqual(2);
  });
});
