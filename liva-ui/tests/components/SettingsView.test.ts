import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { mount } from "@vue/test-utils";
import { defineComponent, h, KeepAlive, nextTick, ref } from "vue";

const configDataRef = ref<Record<string, unknown>>({});
const sendMsgMock = vi.fn();
const updateConfigMock = vi.fn();

let memoryResetCb: ((payload: unknown) => void) | null = null;
const onMemoryResetResultMock = vi.fn((cb: (payload: unknown) => void) => {
  memoryResetCb = cb;
});
const offMemoryResetResultMock = vi.fn(() => {
  memoryResetCb = null;
});

vi.mock("../../src/composables/useGateway", () => ({
  useGateway: () => ({
    configData: configDataRef,
    observationConsent: ref({ granted: false, active: false, updatedAt: null }),
    sendMsg: sendMsgMock,
    updateConfig: updateConfigMock,
    onMemoryResetResult: onMemoryResetResultMock,
    offMemoryResetResult: offMemoryResetResultMock,
  }),
}));

vi.mock("../../src/composables/useI18n", () => ({
  useI18n: () => ({
    t: (key: string, params?: Record<string, string>) =>
      params?.error ? `${key}:${params.error}` : key,
    currentLang: ref("vi-VN"),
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

describe("SettingsView.vue — proactive digests, config sync, error rollback & memory reset modal", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers();
    memoryResetCb = null;
    configDataRef.value = {};
  });

  afterEach(() => {
    vi.useRealTimers();
    document.body.innerHTML = "";
  });

  it("requests get_config when configData is empty on mount and syncs all system fields when configData updates", async () => {
    const wrapper = mount(SettingsView, {
      global: { stubs: { ObservationConsentPanel: true } },
    });

    expect(sendMsgMock).toHaveBeenCalledWith("get_config");
    expect(wrapper.find("#digestFocusHour").exists()).toBe(false);
    expect(wrapper.find("#digestInterestsHour").exists()).toBe(false);

    // Backend pushes full system config asynchronously
    configDataRef.value = {
      system: {
        geolocationEnabled: true,
        digestInterestsEnabled: true,
        digestInterestsHour: 9,
        digestInterestsMinute: 15,
        digestInterestsDeliverUI: false,
        digestInterestsDeliverTelegram: true,
        digestInterestsDeliverZalo: true,
        digestInterestsDeliverEmail: true,
        digestFocusEnabled: true,
        digestFocusHour: 19,
        digestFocusMinute: 45,
        digestFocusDeliverUI: true,
        digestFocusDeliverTelegram: false,
        digestFocusDeliverZalo: true,
        digestFocusDeliverEmail: true,
        digestFocusTopics: "Rust, Vue 3",
      },
    };
    await nextTick();

    expect((wrapper.get("#isGeoEnabled").element as HTMLInputElement).checked).toBe(true);
    expect((wrapper.get("#digestFocusHour").element as HTMLInputElement).value).toBe("19");
    expect((wrapper.get("#digestFocusMinute").element as HTMLInputElement).value).toBe("45");
    expect((wrapper.get("#digestFocusTopics").element as HTMLTextAreaElement).value).toBe("Rust, Vue 3");
    expect((wrapper.get("#digestInterestsHour").element as HTMLInputElement).value).toBe("9");
    expect((wrapper.get("#digestInterestsMinute").element as HTMLInputElement).value).toBe("15");
    expect((wrapper.get("#digestInterestsDeliverZalo").element as HTMLInputElement).checked).toBe(true);
    expect((wrapper.get("#digestInterestsDeliverEmail").element as HTMLInputElement).checked).toBe(true);

    wrapper.unmount();
  });

  it("saves updated focus & interests digest schedules, delivery channels, topics, and rolls back geolocation on error", async () => {
    configDataRef.value = {
      system: {
        geolocationEnabled: false,
        digestFocusEnabled: true,
        digestInterestsEnabled: true,
      },
    };
    const wrapper = mount(SettingsView, {
      global: { stubs: { ObservationConsentPanel: true } },
    });
    await nextTick();
    expect(sendMsgMock).not.toHaveBeenCalledWith("get_config");

    // Edit Focus Digest schedule, delivery channels, and topics
    await wrapper.get("#digestFocusHour").setValue(21);
    await vi.advanceTimersByTimeAsync(600);
    await wrapper.get("#digestFocusMinute").setValue(30);
    await vi.advanceTimersByTimeAsync(600);
    await wrapper.get("#digestFocusDeliverUI").setValue(false);
    await vi.advanceTimersByTimeAsync(600);
    await wrapper.get("#digestFocusDeliverTelegram").setValue(false);
    await vi.advanceTimersByTimeAsync(600);
    await wrapper.get("#digestFocusDeliverZalo").setValue(true);
    await vi.advanceTimersByTimeAsync(600);
    await wrapper.get("#digestFocusDeliverEmail").setValue(true);
    await vi.advanceTimersByTimeAsync(600);
    await wrapper.get("#digestFocusTopics").setValue("AI Safety");
    await wrapper.get("#digestFocusTopics").trigger("blur");
    await vi.advanceTimersByTimeAsync(600);

    // Edit Interests Digest schedule & all 4 delivery channels
    await wrapper.get("#digestInterestsHour").setValue(6);
    await vi.advanceTimersByTimeAsync(600);
    await wrapper.get("#digestInterestsMinute").setValue(10);
    await vi.advanceTimersByTimeAsync(600);
    await wrapper.get("#digestInterestsDeliverUI").setValue(false);
    await vi.advanceTimersByTimeAsync(600);
    await wrapper.get("#digestInterestsDeliverTelegram").setValue(false);
    await vi.advanceTimersByTimeAsync(600);
    await wrapper.get("#digestInterestsDeliverZalo").setValue(true);
    await vi.advanceTimersByTimeAsync(600);
    await wrapper.get("#digestInterestsDeliverEmail").setValue(true);
    await vi.advanceTimersByTimeAsync(600);

    expect(updateConfigMock).toHaveBeenLastCalledWith({
      system: expect.objectContaining({
        digestFocusEnabled: true,
        digestFocusHour: 21,
        digestFocusMinute: 30,
        digestFocusDeliverUI: false,
        digestFocusDeliverTelegram: false,
        digestFocusDeliverZalo: true,
        digestFocusDeliverEmail: true,
        digestFocusTopics: "AI Safety",
        digestInterestsEnabled: true,
        digestInterestsHour: 6,
        digestInterestsMinute: 10,
        digestInterestsDeliverUI: false,
        digestInterestsDeliverTelegram: false,
        digestInterestsDeliverZalo: true,
        digestInterestsDeliverEmail: true,
      }),
    });

    // Toggle Focus & Interests master checkboxes off and back on to exercise their v-model handlers
    await wrapper.get("#digestFocusEnabled").setValue(false);
    await vi.advanceTimersByTimeAsync(600);
    await wrapper.get("#digestFocusEnabled").setValue(true);
    await vi.advanceTimersByTimeAsync(600);
    await wrapper.get("#digestInterestsEnabled").setValue(false);
    await vi.advanceTimersByTimeAsync(600);
    await wrapper.get("#digestInterestsEnabled").setValue(true);
    await vi.advanceTimersByTimeAsync(600);
    await nextTick();

    // Error on updateConfig -> rolls back isGeoEnabled reactive state (verified via next save payload)
    updateConfigMock.mockImplementationOnce(() => {
      throw new Error("IPC write rejected");
    });
    await wrapper.get("#isGeoEnabled").setValue(true);
    await vi.advanceTimersByTimeAsync(600);
    await nextTick();
    // Subsequent save sends rolled-back geolocationEnabled: false
    await wrapper.get("#digestFocusTopics").trigger("blur");
    await vi.advanceTimersByTimeAsync(600);
    expect(updateConfigMock).toHaveBeenLastCalledWith({
      system: expect.objectContaining({
        geolocationEnabled: false,
      }),
    });

    wrapper.unmount();
  });

  it("handles memory reset modal cancel, error response, success auto-close, timeout, and KeepAlive deactivation cleanup", async () => {
    const show = ref(true);
    const Host = defineComponent({
      setup() {
        return () =>
          h(KeepAlive, null, {
            default: () =>
              show.value
                ? h(SettingsView)
                : null,
          });
      },
    });
    const wrapper = mount(Host, {
      global: { stubs: { ObservationConsentPanel: true } },
    });

    // 1. Open modal and cancel via overlay click
    await wrapper.get(".btn-danger").trigger("click");
    expect(document.body.querySelector(".modal-overlay")).not.toBeNull();
    (document.body.querySelector(".btn-cancel") as HTMLButtonElement).click();
    await nextTick();
    expect(document.body.querySelector(".modal-overlay")).toBeNull();

    // 2. Open modal, confirm, receive error response
    await wrapper.get(".btn-danger").trigger("click");
    (document.body.querySelector(".btn-confirm-danger") as HTMLButtonElement).click();
    await nextTick();
    expect(sendMsgMock).toHaveBeenCalledWith("memory:delete_subject", { dryRun: false });

    memoryResetCb?.({ success: false, error: "database locked" });
    await nextTick();
    expect(toastErrorMock).toHaveBeenCalledWith("set_wipe_error:database locked");
    expect(document.body.querySelector(".result-error")?.textContent).toContain("database locked");
    // Close error modal
    (document.body.querySelector(".btn-cancel") as HTMLButtonElement).click();
    await nextTick();
    expect(document.body.querySelector(".modal-overlay")).toBeNull();

    // 3. Open modal, confirm, receive success -> toast + auto-close after 2000ms
    await wrapper.get(".btn-danger").trigger("click");
    (document.body.querySelector(".btn-confirm-danger") as HTMLButtonElement).click();
    await nextTick();
    memoryResetCb?.({ success: true });
    await nextTick();
    expect(toastSuccessMock).toHaveBeenCalledWith("set_wipe_success");
    expect(document.body.querySelector(".result-success")).not.toBeNull();
    await vi.advanceTimersByTimeAsync(2000);
    await nextTick();
    expect(document.body.querySelector(".modal-overlay")).toBeNull();

    // 4. Open modal, confirm, and let 15s gateway timeout fire
    toastErrorMock.mockClear();
    await wrapper.get(".btn-danger").trigger("click");
    (document.body.querySelector(".btn-confirm-danger") as HTMLButtonElement).click();
    await nextTick();
    await vi.advanceTimersByTimeAsync(15000);
    await nextTick();
    expect(offMemoryResetResultMock).toHaveBeenCalled();
    expect(toastErrorMock).toHaveBeenCalledWith(expect.stringContaining("Timeout"));
    (document.body.querySelector(".btn-cancel") as HTMLButtonElement).click();
    await nextTick();

    // 5. Open modal, confirm, deactivate under KeepAlive BEFORE 15s timeout -> timeout is cancelled
    toastErrorMock.mockClear();
    await wrapper.get(".btn-danger").trigger("click");
    (document.body.querySelector(".btn-confirm-danger") as HTMLButtonElement).click();
    await nextTick();
    show.value = false;
    await nextTick();
    await vi.advanceTimersByTimeAsync(16000);
    expect(toastErrorMock).not.toHaveBeenCalled();

    wrapper.unmount();
  });
});
