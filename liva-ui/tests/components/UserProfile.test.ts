import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import { ref, nextTick } from "vue";

const { toastMock, gatewayMock } = vi.hoisted(() => ({
  toastMock: {
    success: vi.fn(),
    error: vi.fn(),
    info: vi.fn(),
  },
  gatewayMock: {
    userProfile: null as unknown,
    sendMsg: vi.fn(),
    saveUserProfile: vi.fn(),
  },
}));

const userProfileRef = ref<Record<string, unknown> | null>(null);
gatewayMock.userProfile = userProfileRef;

vi.mock("../../src/composables/useGateway", () => ({
  useGateway: () => gatewayMock,
}));

vi.mock("../../src/composables/useToast", () => ({
  useToast: () => toastMock,
}));

vi.mock("../../src/composables/useI18n", () => ({
  useI18n: () => ({
    t: (key: string) => key,
  }),
}));

import UserProfile from "../../src/components/dashboard/UserProfile.vue";

describe("UserProfile.vue", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers();
    userProfileRef.value = null;
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("requests profile on mount when empty, then syncs when gateway updates without echoing language", async () => {
    const wrapper = mount(UserProfile);
    expect(gatewayMock.sendMsg).toHaveBeenCalledWith("get_user_profile");

    userProfileRef.value = {
      name: "Minh",
      birthYear: 1998,
      nationality: "VN",
      language: "vi-VN",
      hobbies: "reading",
      preferences: "Concise",
    };
    await nextTick();
    await nextTick();

    expect((wrapper.find("#profileName").element as HTMLInputElement).value).toBe("Minh");
    expect((wrapper.find("#profileLanguage").element as HTMLSelectElement).value).toBe("vi-VN");
    expect((wrapper.find("#profileTone").element as HTMLSelectElement).value).toBe("Concise");
    expect(gatewayMock.saveUserProfile).not.toHaveBeenCalled();

    // User manually changes language -> triggers live sync
    await wrapper.find("#profileLanguage").setValue("en-US");
    await nextTick();
    expect(gatewayMock.saveUserProfile).toHaveBeenCalledWith(
      expect.objectContaining({ name: "Minh", language: "en-US" }),
    );
    wrapper.unmount();
  });

  it("hydrates immediately on mount when profile exists, saves twice, clears timer on unmount", async () => {
    userProfileRef.value = {
      name: "Linh",
      birthYear: "2000",
      nationality: "VN",
      language: "vi-VN",
      hobbies: "coding",
      preferences: "Friendly",
    };

    const wrapper = mount(UserProfile);
    await nextTick();
    expect(gatewayMock.sendMsg).not.toHaveBeenCalled();

    const saveBtn = wrapper.find(".save-bar .btn-primary");
    expect((saveBtn.element as HTMLButtonElement).disabled).toBe(false);

    // Trigger first save
    await saveBtn.trigger("click");
    expect(gatewayMock.saveUserProfile).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(600);
    await flushPromises();
    expect(toastMock.success).toHaveBeenCalledWith("pr_saved");
    expect(wrapper.find(".save-message").text()).toBe("pr_saved");

    // Trigger second save before 3000ms timer expires (clears existing saveTimer)
    await saveBtn.trigger("click");
    await vi.advanceTimersByTimeAsync(600);
    await flushPromises();
    expect(toastMock.success).toHaveBeenCalledTimes(2);

    // Advance past 3000ms clears saveMessage
    vi.advanceTimersByTime(3000);
    await nextTick();
    expect(wrapper.find(".save-message").exists()).toBe(false);

    // Start another save so onUnmounted exercises clearTimeout(saveTimer)
    await saveBtn.trigger("click");
    await vi.advanceTimersByTimeAsync(600);
    await flushPromises();
    expect(() => wrapper.unmount()).not.toThrow();
  });
});
