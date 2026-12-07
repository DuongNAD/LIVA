/**
 * k64TimerNotify.test.ts — K64 (TIMER-NOTIFY, N60 phần thông báo hệ thống)
 * =========================================================================
 * Kiểm chứng:
 * 1. Tuỳ chọn "Thông báo hệ thống khi hẹn giờ / báo thức đổ chuông" mặc định BẬT
 *    khi mở Cài đặt và đồng bộ từ lệnh `get_timer_notification_enabled`.
 * 2. Tắt rồi bật lại gọi đúng `set_timer_notification_enabled` với `{ enabled: false/true }`
 *    và báo toast tương ứng.
 * 3. Khi lệnh IPC trả lỗi thì rollback checkbox về trạng thái trước đó và báo toast lỗi.
 * 4. Ngoài môi trường Tauri desktop thì ô chọn bị vô hiệu hoá và hiện ghi chú rõ ràng.
 * 5. Mọi khoá i18n mới K64 có đủ bản dịch vi-VN và en-US.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { ref } from "vue";

vi.mock("@tauri-apps/plugin-autostart", () => ({
  isEnabled: vi.fn().mockResolvedValue(false),
  enable: vi.fn().mockResolvedValue(undefined),
  disable: vi.fn().mockResolvedValue(undefined),
}));

const invokeMock = vi.fn<(cmd: string, args?: unknown) => Promise<unknown>>();
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: [string, unknown?]) => invokeMock(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn().mockResolvedValue(vi.fn()),
}));

const userProfileRef = ref<{ name?: string; language?: string } | null>({
  name: "LyraUser",
  language: "vi-VN",
});
const configDataRef = ref<Record<string, unknown>>({ system: { geolocationEnabled: false } });

vi.mock("../../src/composables/useGateway", () => ({
  useGateway: () => ({
    userProfile: userProfileRef,
    configData: configDataRef,
    observationConsent: ref({ granted: false, active: false, updatedAt: null }),
    sendMsg: vi.fn(),
    updateConfig: vi.fn(),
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

const K64_I18N_KEYS = [
  "set_timer_notify_label",
  "set_timer_notify_desc",
  "set_timer_notify_desktop_only",
  "set_timer_notify_enabled_toast",
  "set_timer_notify_disabled_toast",
  "set_timer_notify_err",
] as const;

describe("K64 — System notifications for timers & alarms (default ON)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    userProfileRef.value = { name: "LyraUser", language: "vi-VN" };
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "get_global_shortcut_status") {
        return { shortcut: "Ctrl+Shift+S", registered: true, error: null };
      }
      if (cmd === "get_timer_notification_enabled") {
        return true;
      }
      if (cmd === "set_timer_notification_enabled") {
        const payload = args as { enabled: boolean };
        return payload.enabled;
      }
      return undefined;
    });
  });

  afterEach(() => {
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  });

  it("mặc định bật lúc mở Cài đặt và đọc trạng thái từ get_timer_notification_enabled", async () => {
    const wrapper = mount(SettingsView, {
      global: { stubs: { ObservationConsentPanel: true } },
    });
    await flushPromises();

    const toggle = wrapper.get('[data-testid="timer-notify-toggle"]').element as HTMLInputElement;
    expect(toggle.checked).toBe(true);
    expect(toggle.disabled).toBe(false);
    expect(invokeMock).toHaveBeenCalledWith("get_timer_notification_enabled");
    expect(invokeMock).not.toHaveBeenCalledWith(
      "set_timer_notification_enabled",
      expect.anything(),
    );

    wrapper.unmount();
  });

  it("đồng bộ trạng thái tắt khi backend trả false, rồi cho phép tắt/bật lại qua IPC", async () => {
    invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "get_global_shortcut_status") {
        return { shortcut: "Ctrl+Shift+S", registered: true, error: null };
      }
      if (cmd === "get_timer_notification_enabled") {
        return false;
      }
      if (cmd === "set_timer_notification_enabled") {
        return (args as { enabled: boolean }).enabled;
      }
      return undefined;
    });

    const wrapper = mount(SettingsView, {
      global: { stubs: { ObservationConsentPanel: true } },
    });
    await flushPromises();

    const checkbox = wrapper.get('[data-testid="timer-notify-toggle"]');
    expect((checkbox.element as HTMLInputElement).checked).toBe(false);

    // Bật lại
    await checkbox.setValue(true);
    await flushPromises();
    expect(invokeMock).toHaveBeenCalledWith("set_timer_notification_enabled", { enabled: true });
    expect((checkbox.element as HTMLInputElement).checked).toBe(true);
    expect(toastSuccessMock).toHaveBeenCalledWith(
      "✓ Đã bật thông báo hệ thống cho hẹn giờ và báo thức",
    );

    // Tắt đi
    await checkbox.setValue(false);
    await flushPromises();
    expect(invokeMock).toHaveBeenCalledWith("set_timer_notification_enabled", { enabled: false });
    expect((checkbox.element as HTMLInputElement).checked).toBe(false);
    expect(toastSuccessMock).toHaveBeenCalledWith(
      "✓ Đã tắt thông báo hệ thống cho hẹn giờ và báo thức",
    );

    wrapper.unmount();
  });

  it("khi set_timer_notification_enabled trả lỗi thì rollback checkbox và báo toast lỗi", async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "get_global_shortcut_status") {
        return { shortcut: "Ctrl+Shift+S", registered: true, error: null };
      }
      if (cmd === "get_timer_notification_enabled") {
        return true;
      }
      if (cmd === "set_timer_notification_enabled") {
        throw new Error("Disk read-only");
      }
      return undefined;
    });

    const wrapper = mount(SettingsView, {
      global: { stubs: { ObservationConsentPanel: true } },
    });
    await flushPromises();

    const checkbox = wrapper.get('[data-testid="timer-notify-toggle"]');
    await checkbox.setValue(false);
    await flushPromises();

    expect((checkbox.element as HTMLInputElement).checked).toBe(true);
    expect(toastErrorMock).toHaveBeenCalledWith(expect.stringContaining("Disk read-only"));

    wrapper.unmount();
  });

  it("ngoài môi trường desktop Tauri thì ô chọn bị vô hiệu hoá và không gọi IPC", async () => {
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
    const wrapper = mount(SettingsView, {
      global: { stubs: { ObservationConsentPanel: true } },
    });
    await flushPromises();

    const toggle = wrapper.get('[data-testid="timer-notify-toggle"]').element as HTMLInputElement;
    expect(toggle.disabled).toBe(true);
    expect(toggle.checked).toBe(true);
    expect(invokeMock).not.toHaveBeenCalledWith("get_timer_notification_enabled");
    expect(wrapper.get('[data-testid="timer-notify-row"]').text()).toContain(
      "Chỉ khả dụng khi chạy trong ứng dụng desktop.",
    );

    wrapper.unmount();
  });

  it("mọi khoá i18n K64 có đủ bản dịch vi-VN và en-US", () => {
    const { t } = useI18n();
    for (const lang of ["vi-VN", "en-US"] as const) {
      userProfileRef.value = { name: "LyraUser", language: lang };
      for (const key of K64_I18N_KEYS) {
        const val = t(key);
        expect(val, `thiếu bản dịch ${lang} cho ${key}`).not.toBe(key);
        expect(val.trim().length).toBeGreaterThan(0);
      }
    }
  });
});
