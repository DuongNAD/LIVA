import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import { nextTick } from "vue";
import {
  formatVoiceLanguageSyncError,
  mapUiLanguageToVoiceCore,
} from "../../src/utils/voiceLanguage";

const tauriInvokeSpy = vi.fn();
const tauriListenSpy = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => tauriInvokeSpy(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => tauriListenSpy(...args),
}));

function voiceSetLangCalls() {
  return tauriInvokeSpy.mock.calls.filter(
    (c) => c[0] === "native_ipc_call" && c[1]?.command === "voice:set_language",
  );
}

describe("K47 VOICE-LANG-SYNC (BL-28 phần 1)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.resetModules();
    tauriListenSpy.mockResolvedValue(() => {});
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    window.history.pushState({}, "", "/dashboard.html");
  });

  afterEach(() => {
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
    window.history.pushState({}, "", "/");
    vi.restoreAllMocks();
  });

  it("maps UI locales to verified Rust STT/TTS codes and rejects unsupported codes", () => {
    expect(mapUiLanguageToVoiceCore("vi-VN")).toBe("vi-VN");
    expect(mapUiLanguageToVoiceCore("vi")).toBe("vi-VN");
    expect(mapUiLanguageToVoiceCore("VI_vn")).toBe("vi-VN");
    expect(mapUiLanguageToVoiceCore("en-US")).toBe("en-US");
    expect(mapUiLanguageToVoiceCore("en")).toBe("en-US");
    expect(mapUiLanguageToVoiceCore("en-GB")).toBe("en-US");
    expect(mapUiLanguageToVoiceCore("")).toBeNull();
    expect(mapUiLanguageToVoiceCore("ja-JP")).toBeNull();
    expect(mapUiLanguageToVoiceCore(undefined)).toBeNull();

    expect(formatVoiceLanguageSyncError("vi-VN", "err")).toContain("ngôn ngữ nghe/nói");
    expect(formatVoiceLanguageSyncError("en-US", "err")).toContain("voice language");
  });

  it("syncs voice:set_language exactly once after loading profile on Dashboard startup and toasts on error", async () => {
    tauriInvokeSpy.mockImplementation(async (_cmd: string, args?: { command?: string }) => {
      if (args?.command === "get_user_profile") {
        return { name: "Alex", language: "en-US" };
      }
      if (args?.command === "voice:set_language") {
        return { success: true, language: "en-US" };
      }
      return {};
    });

    const { useGateway } = await import("../../src/composables/useGateway");
    const { useToast } = await import("../../src/composables/useToast");
    const toast = useToast();
    toast.clear();

    const gw = useGateway();
    gw.init();
    await flushPromises();
    await flushPromises();

    expect(voiceSetLangCalls()).toHaveLength(1);
    expect(voiceSetLangCalls()[0][1]).toEqual({
      command: "voice:set_language",
      payload: { language: "en-US" },
    });
    expect(gw.lastSyncedVoiceLanguage.value).toBe("en-US");
    expect(toast.toasts.value).toHaveLength(0);

    // Calling get_user_profile again must NOT duplicate the one-time startup sync
    gw.sendMsg("get_user_profile");
    await flushPromises();
    await flushPromises();
    expect(voiceSetLangCalls()).toHaveLength(1);
    gw.destroy();

    // Startup error path: core rejects voice:set_language -> toast error (not silent)
    tauriInvokeSpy.mockClear();
    tauriInvokeSpy.mockImplementation(async (_cmd: string, args?: { command?: string }) => {
      if (args?.command === "get_user_profile") {
        return { name: "An", language: "vi-VN" };
      }
      if (args?.command === "voice:set_language") {
        throw new Error("Unsupported STT language: broken");
      }
      return {};
    });

    gw.init();
    await flushPromises();
    await flushPromises();

    expect(voiceSetLangCalls()).toHaveLength(1);
    expect(toast.toasts.value.some((item) => item.type === "error" && item.message.includes("Unsupported STT language"))).toBe(true);
    toast.clear();
    gw.destroy();
  });

  it("does NOT send voice:set_language on /widget.html startup (respects DASHBOARD_COMMANDS auth)", async () => {
    window.history.pushState({}, "", "/widget.html");
    tauriInvokeSpy.mockImplementation(async (_cmd: string, args?: { command?: string }) => {
      if (args?.command === "get_user_profile") {
        return { name: "An", language: "en-US" };
      }
      return {};
    });

    const { useGateway } = await import("../../src/composables/useGateway");
    const gw = useGateway();
    gw.init();
    await flushPromises();
    await flushPromises();

    expect(voiceSetLangCalls()).toHaveLength(0);
    gw.destroy();
  });

  it("UserProfile (Settings): changing language sends exactly one voice:set_language with exact code, and toasts error without success on failure", async () => {
    tauriInvokeSpy.mockImplementation(async (_cmd: string, args?: { command?: string }) => {
      if (args?.command === "update_user_profile") return { success: true };
      if (args?.command === "voice:set_language") return { success: true, language: "en-US" };
      return {};
    });

    const { useGateway } = await import("../../src/composables/useGateway");
    const { useToast } = await import("../../src/composables/useToast");
    const { default: UserProfile } = await import("../../src/components/dashboard/UserProfile.vue");
    const gw = useGateway();
    const toast = useToast();
    toast.clear();
    gw.userProfile.value = {
      name: "Minh",
      birthYear: "1998",
      nationality: "VN",
      language: "vi-VN",
      hobbies: "",
      preferences: "Friendly",
    };

    const wrapper = mount(UserProfile);
    await nextTick();
    await nextTick();
    expect(voiceSetLangCalls()).toHaveLength(0);

    // 1. User changes language dropdown vi-VN -> en-US
    await wrapper.find("#profileLanguage").setValue("en-US");
    await flushPromises();

    expect(voiceSetLangCalls()).toHaveLength(1);
    expect(voiceSetLangCalls()[0][1]).toEqual({
      command: "voice:set_language",
      payload: { language: "en-US" },
    });
    expect(toast.toasts.value.filter((item) => item.type === "error")).toHaveLength(0);

    // 2. Core rejects voice:set_language when switching back to vi-VN -> toast.error, NO toast.success
    tauriInvokeSpy.mockClear();
    tauriInvokeSpy.mockImplementation(async (_cmd: string, args?: { command?: string }) => {
      if (args?.command === "update_user_profile") return { success: true };
      if (args?.command === "voice:set_language") {
        throw new Error("STT engine busy");
      }
      return {};
    });

    await wrapper.find("#profileLanguage").setValue("vi-VN");
    await flushPromises();

    expect(voiceSetLangCalls()).toHaveLength(1);
    expect(voiceSetLangCalls()[0][1]).toEqual({
      command: "voice:set_language",
      payload: { language: "vi-VN" },
    });
    expect(toast.toasts.value.some((item) => item.type === "error" && item.message.includes("STT engine busy"))).toBe(true);
    expect(toast.toasts.value.some((item) => item.type === "success")).toBe(false);

    // 3. Clicking Save button when voice:set_language still fails -> toast.error, NO toast.success
    toast.clear();
    await wrapper.find(".save-bar .btn-primary").trigger("click");
    await flushPromises();
    expect(toast.toasts.value.some((item) => item.type === "error" && item.message.includes("STT engine busy"))).toBe(true);
    expect(toast.toasts.value.some((item) => item.type === "success")).toBe(false);

    toast.clear();
    wrapper.unmount();
    gw.destroy();
  });

  it("OnboardingForm: changing language sends exactly one voice:set_language, and core error shows toast without silently succeeding", async () => {
    Object.defineProperty(window.navigator, "language", {
      value: "vi-VN",
      configurable: true,
    });
    tauriInvokeSpy.mockImplementation(async (_cmd: string, args?: { command?: string }) => {
      if (args?.command === "voice:set_language") return { success: true, language: "en-US" };
      if (args?.command === "update_user_profile") return { success: true };
      return {};
    });

    const { useGateway } = await import("../../src/composables/useGateway");
    const { useToast } = await import("../../src/composables/useToast");
    const { default: OnboardingForm } = await import("../../src/components/dashboard/OnboardingForm.vue");
    const toast = useToast();
    toast.clear();

    const wrapper = mount(OnboardingForm);
    await nextTick();
    await flushPromises();
    expect(voiceSetLangCalls()).toHaveLength(0);

    // Change dropdown vi-VN -> en-US
    await wrapper.find("#language").setValue("en-US");
    await flushPromises();

    expect(voiceSetLangCalls()).toHaveLength(1);
    expect(voiceSetLangCalls()[0][1]).toEqual({
      command: "voice:set_language",
      payload: { language: "en-US" },
    });
    expect(toast.toasts.value.filter((item) => item.type === "error")).toHaveLength(0);

    // Core rejects voice:set_language -> toast error, and submit must NOT emit complete
    tauriInvokeSpy.mockClear();
    tauriInvokeSpy.mockImplementation(async (_cmd: string, args?: { command?: string }) => {
      if (args?.command === "update_user_profile") return { success: true };
      if (args?.command === "voice:set_language") {
        throw new Error("Voice IPC denied");
      }
      return {};
    });

    await wrapper.find("#language").setValue("vi-VN");
    await flushPromises();

    expect(voiceSetLangCalls()).toHaveLength(1);
    expect(voiceSetLangCalls()[0][1]).toEqual({
      command: "voice:set_language",
      payload: { language: "vi-VN" },
    });
    expect(toast.toasts.value.some((item) => item.type === "error" && item.message.includes("Voice IPC denied"))).toBe(true);

    // Submit form while voice:set_language still rejects -> must block 'complete' & show error toast
    toast.clear();
    await wrapper.find("#name").setValue("An");
    await wrapper.find("#birthYear").setValue("2000");
    await wrapper.find("#nationality").setValue("VN");
    await wrapper.find("form").trigger("submit.prevent");
    await flushPromises();

    expect(wrapper.emitted("complete")).toBeUndefined();
    expect(toast.toasts.value.some((item) => item.type === "error" && item.message.includes("Voice IPC denied"))).toBe(true);

    toast.clear();
    wrapper.unmount();
    useGateway().destroy();
  });
});
