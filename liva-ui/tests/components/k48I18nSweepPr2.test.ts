/**
 * k48I18nSweepPr2.test.ts — K48 PR 2 (I18N-SWEEP: VisionView & VoiceManagementView)
 * ==================================================================================
 * Kiểm chứng:
 * 1. Mọi khoá `t('...')` trong `VisionView.vue` và `VoiceManagementView.vue` đều có
 *    bản dịch khác rỗng ở cả `vi-VN` lẫn `en-US` (không rơi về tên khoá).
 * 2. Cả hai view chuyển ngôn ngữ đầy đủ giữa `vi-VN` và `en-US` (tiêu đề, nút, lỗi K35,
 *    khu vực VieNeu, nhân bản giọng, hồ sơ giọng).
 */
import { describe, it, expect, vi, beforeEach } from "vitest";
import { mount } from "@vue/test-utils";
import { nextTick, ref } from "vue";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

const userProfileRef = ref<{ name?: string; language?: string } | null>({
  name: "LyraUser",
  language: "vi-VN",
});
const isConnectedRef = ref(true);
const visionAnswerRef = ref("");
const visionBusyRef = ref(false);
const visionErrorRef = ref("");
const watchActiveRef = ref(false);
const watchStartingRef = ref(false);
const watchErrorRef = ref("");
const watchLastDiffRef = ref(0);
const watchEventsRef = ref<Array<{ time: string; difference: number }>>([]);
const configDataRef = ref<Record<string, unknown>>({ voice: {} });
const voiceStatusRef = ref({
  activeProfile: "vi-VN-HoaiMyNeural",
  provider: "hybrid",
  language: "vi-VN",
  sampleRate: 16000,
  trainingEnabled: false,
});
const voiceProfilesRef = ref([]);
const vieneuVoicesRef = ref([]);
const vieneuCurrentRef = ref<string | null>(null);
const vieneuEnabledRef = ref(false);
const vieneuNoticeRef = ref("");

vi.mock("../../src/composables/useGateway", () => ({
  useGateway: () => ({
    userProfile: userProfileRef,
    isConnected: isConnectedRef,
    visionAnswer: visionAnswerRef,
    visionBusy: visionBusyRef,
    visionError: visionErrorRef,
    watchActive: watchActiveRef,
    watchStarting: watchStartingRef,
    watchError: watchErrorRef,
    watchLastDiff: watchLastDiffRef,
    watchEvents: watchEventsRef,
    configData: configDataRef,
    voiceStatus: voiceStatusRef,
    voiceProfiles: voiceProfilesRef,
    vieneuVoices: vieneuVoicesRef,
    vieneuCurrent: vieneuCurrentRef,
    vieneuEnabled: vieneuEnabledRef,
    vieneuNotice: vieneuNoticeRef,
    init: vi.fn(),
    sendMsg: vi.fn(),
    askVision: vi.fn(),
    startScreenWatch: vi.fn(),
    stopScreenWatch: vi.fn(),
  }),
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn().mockRejectedValue(new Error("non-tauri test")),
}));

import { useI18n } from "../../src/composables/useI18n";
import VisionView from "../../src/components/dashboard/VisionView.vue";
import VoiceManagementView from "../../src/components/dashboard/VoiceManagementView.vue";

const K48_PR2_FILES = [
  "src/components/dashboard/VisionView.vue",
  "src/components/dashboard/VoiceManagementView.vue",
];

describe("K48 PR 2 — I18N-SWEEP (VisionView & VoiceManagementView)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    userProfileRef.value = { name: "LyraUser", language: "vi-VN" };
    visionErrorRef.value = "";
    visionAnswerRef.value = "";
    visionBusyRef.value = false;
    watchActiveRef.value = false;
    watchStartingRef.value = false;
    watchEventsRef.value = [];
    const { setPreviewLanguage } = useI18n();
    setPreviewLanguage(null);
  });

  it("mọi khoá dùng trong VisionView.vue và VoiceManagementView.vue đều có bản dịch khác rỗng ở cả vi-VN và en-US", () => {
    const uiRoot = resolve(__dirname, "../..");
    const extracted = new Set<string>();
    const keyRegex = /\bt\(\s*['"]([a-z0-9_]+)['"]/g;

    for (const relPath of K48_PR2_FILES) {
      const content = readFileSync(resolve(uiRoot, relPath), "utf-8");
      expect(content).toContain("useI18n");
      for (const match of content.matchAll(keyRegex)) {
        extracted.add(match[1]);
      }
    }

    expect(extracted.size).toBeGreaterThanOrEqual(70);

    const { t } = useI18n();
    for (const lang of ["vi-VN", "en-US"] as const) {
      userProfileRef.value = { name: "LyraUser", language: lang };
      for (const key of extracted) {
        const val = t(key, { pct: "12.5", sec: 3, max: 15, name: "Lyra", error: "err" });
        expect(val, `thiếu bản dịch ${lang} cho khoá ${key}`).not.toBe(key);
        expect(val.trim().length, `bản dịch rỗng ${lang} cho khoá ${key}`).toBeGreaterThan(0);
      }
    }
  });

  it("VisionView đổi đầy đủ chữ, nút, placeholder và lỗi K35 giữa vi-VN và en-US", async () => {
    visionErrorRef.value = "cannot load mmproj";
    watchActiveRef.value = true;
    watchLastDiffRef.value = 0.15;
    const wrapper = mount(VisionView);
    await nextTick();

    expect(wrapper.get("h2").text()).toBe("Nhìn màn hình");
    expect(wrapper.get("h3").text()).toBe("Canh chừng màn hình");
    expect(wrapper.get(".vision-error").text()).toContain("Chưa cài đặt mô hình thị giác");
    expect(wrapper.get(".watch-status").text()).toContain("15.0%");

    userProfileRef.value = { name: "LyraUser", language: "en-US" };
    await nextTick();

    expect(wrapper.get("h2").text()).toBe("Screen Vision");
    expect(wrapper.get("h3").text()).toBe("Screen Watch");
    expect(wrapper.get(".vision-error").text()).toContain("vision model is not installed");
    expect(wrapper.get(".watch-status").text()).toContain("Watching — latest frame change: 15.0%");
    wrapper.unmount();
  });

  it("VoiceManagementView đổi đầy đủ tiêu đề, nút, gợi ý VieNeu & nhân bản giọng giữa vi-VN và en-US", async () => {
    const wrapper = mount(VoiceManagementView);
    await nextTick();

    expect(wrapper.get("h1").text()).toContain("Quản lý giọng nói");
    expect(wrapper.get('[data-testid="vieneu-missing-hint"]').text()).toContain("màn hình tải model");
    expect(wrapper.get('[data-testid="clone-submit-btn"]').text()).toContain("Nhân bản giọng & Lưu");

    userProfileRef.value = { name: "LyraUser", language: "en-US" };
    await nextTick();

    expect(wrapper.get("h1").text()).toContain("Voice Management");
    expect(wrapper.get('[data-testid="vieneu-missing-hint"]').text()).toContain("model downloader");
    expect(wrapper.get('[data-testid="clone-submit-btn"]').text()).toContain("Clone & Save voice");
    wrapper.unmount();
  });
});
