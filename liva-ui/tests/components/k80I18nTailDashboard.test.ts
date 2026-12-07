/**
 * k80I18nTailDashboard.test.ts — K80 PR A (I18N-TAIL / N62: 5 tệp Dashboard & Widget)
 * ====================================================================================
 * Kiểm chứng:
 * 1. Cả 5 tệp PR A (`ToolPanel.vue`, `CupOnboardingWizard.vue`, `MemoryViewerHeader.vue`,
 *    `MemoryViewerStats.vue`, `MemoryViewerTabs.vue`) đều dùng `useI18n`.
 * 2. Mọi khoá dịch trong 5 tệp đều có bản dịch khác rỗng ở cả `vi-VN` và `en-US`
 *    (không rơi về tên khoá, không còn chỗ giữ `{...}` chưa điền khi truyền tham số).
 * 3. Cả 5 thành phần chuyển ngôn ngữ đầy đủ giữa `vi-VN` và `en-US` trên DOM thật,
 *    đồng thời giữ nguyên bất biến K35 (không nhắc `LIVA_CUP_ENABLE` / `LIVA_CUP_BIND`).
 * 4. Đếm toàn `liva-ui/src/*.vue`: số tệp thiếu `useI18n` giảm từ 10 xuống còn đúng 5
 *    (3 tệp miễn `HelloWorld.vue`, `Live2DEngine.vue`, `VRMEngine.vue` + 2 tệp Cốc PR B).
 */
import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount } from "@vue/test-utils";
import { nextTick, ref } from "vue";
import { readdirSync, readFileSync } from "node:fs";
import { resolve, relative } from "node:path";

const userProfileRef = ref<{ name?: string; language?: string } | null>({
  name: "LyraUser",
  language: "vi-VN",
});

vi.mock("../../src/composables/useGateway", () => ({
  useGateway: () => ({
    userProfile: userProfileRef,
  }),
}));

import { useI18n } from "../../src/composables/useI18n";
import ToolPanel from "../../src/components/ToolPanel.vue";
import CupOnboardingWizard from "../../src/components/dashboard/cup/CupOnboardingWizard.vue";
import MemoryViewerHeader from "../../src/components/dashboard/memory/MemoryViewerHeader.vue";
import MemoryViewerStats from "../../src/components/dashboard/memory/MemoryViewerStats.vue";
import MemoryViewerTabs from "../../src/components/dashboard/memory/MemoryViewerTabs.vue";

const K80_PR_A_FILES = [
  "src/components/ToolPanel.vue",
  "src/components/dashboard/cup/CupOnboardingWizard.vue",
  "src/components/dashboard/memory/MemoryViewerHeader.vue",
  "src/components/dashboard/memory/MemoryViewerStats.vue",
  "src/components/dashboard/memory/MemoryViewerTabs.vue",
];

function collectVueFiles(dir: string): string[] {
  const out: string[] = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = resolve(dir, entry.name);
    if (entry.isDirectory()) {
      out.push(...collectVueFiles(full));
    } else if (entry.name.endsWith(".vue")) {
      out.push(full);
    }
  }
  return out;
}

describe("K80 PR A — I18N-TAIL (Dashboard & Widget 5 tệp)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    userProfileRef.value = { name: "LyraUser", language: "vi-VN" };
    useI18n().setPreviewLanguage(null);
  });

  it("mọi khoá i18n trong 5 tệp PR A đều có bản dịch khác rỗng ở cả vi-VN và en-US", () => {
    const uiRoot = resolve(__dirname, "../..");
    const extracted = new Set<string>();
    const keyRegex = /\bt\(\s*['"]([a-z0-9_]+)['"]/g;
    const titleKeyRegex = /\btitleKey:\s*['"]([a-z0-9_]+)['"]/g;

    for (const relPath of K80_PR_A_FILES) {
      const content = readFileSync(resolve(uiRoot, relPath), "utf-8");
      expect(content, `${relPath} phải dùng useI18n`).toContain("useI18n");
      for (const m of content.matchAll(keyRegex)) extracted.add(m[1]);
      for (const m of content.matchAll(titleKeyRegex)) extracted.add(m[1]);
    }

    expect(extracted.size).toBeGreaterThanOrEqual(80);

    const { t } = useI18n();
    for (const lang of ["vi-VN", "en-US"] as const) {
      userProfileRef.value = { name: "LyraUser", language: lang };
      for (const key of extracted) {
        const val = t(key, { tool: "get_weather", count: 7, countdown: "01:59" });
        expect(val, `thiếu bản dịch ${lang} cho khoá ${key}`).not.toBe(key);
        expect(val.trim().length, `bản dịch rỗng ${lang} cho khoá ${key}`).toBeGreaterThan(0);
        expect(val, `còn placeholder chưa điền ở ${lang} cho khoá ${key}`).not.toMatch(/\{[a-z]+\}/);
      }
    }
  });

  it("ToolPanel.vue chuyển đầy đủ nhãn loading, error, fallback weather & no-data giữa vi-VN và en-US", async () => {
    const loadingW = mount(ToolPanel, {
      props: { tool: "get_weather", state: "loading", payload: null },
    });
    expect(loadingW.get(".tool-panel__loading").text()).toContain("Đang xử lý get_weather…");
    expect(loadingW.get(".tool-panel__close").attributes("aria-label")).toBe("Đóng bảng công cụ");

    userProfileRef.value = { name: "LyraUser", language: "en-US" };
    await nextTick();
    expect(loadingW.get(".tool-panel__loading").text()).toContain("Processing get_weather…");
    expect(loadingW.get(".tool-panel__close").attributes("aria-label")).toBe("Close tool panel");
    loadingW.unmount();

    const errW = mount(ToolPanel, {
      props: { tool: "search_web", state: "error", payload: null },
    });
    expect(errW.get(".tool-panel__error").text()).toContain("Could not complete");
    expect(errW.get(".tool-panel__error").text()).toContain("Tool did not complete");
    userProfileRef.value = { name: "LyraUser", language: "vi-VN" };
    await nextTick();
    expect(errW.get(".tool-panel__error").text()).toContain("Không thể hoàn tất");
    expect(errW.get(".tool-panel__error").text()).toContain("Công cụ không hoàn tất");
    errW.unmount();

    const emptyW = mount(ToolPanel, {
      props: { tool: "custom_tool", state: "done", payload: null },
    });
    expect(emptyW.get(".tool-panel__default pre").text()).toBe("Không có dữ liệu trả về.");
    userProfileRef.value = { name: "LyraUser", language: "en-US" };
    await nextTick();
    expect(emptyW.get(".tool-panel__default pre").text()).toBe("No data returned.");
    emptyW.unmount();
  });

  it("MemoryViewerHeader, MemoryViewerStats và MemoryViewerTabs dùng useI18n và tôn trọng currentLang vi-VN/en-US", async () => {
    const hdr = mount(MemoryViewerHeader, {
      props: {
        currentLang: "vi-VN",
        totalMemories: 15,
        isConsolidating: false,
        isRefreshing: false,
        isRestarting: false,
        isRestartArmed: false,
        recentMemories: 3,
        restartError: "",
      },
    });
    expect(hdr.get("h1").text()).toContain("Không gian Trí nhớ");
    expect(hdr.text()).toContain("Lyra vừa nhớ thêm 3 điều");

    await hdr.setProps({ currentLang: "en-US", isRestartArmed: true });
    expect(hdr.get("h1").text()).toContain("Memory Space");
    expect(hdr.text()).toContain("Lyra just remembered 3 more");
    expect(hdr.text()).toContain("Click again to restart");
    hdr.unmount();

    const stats = mount(MemoryViewerStats, {
      props: {
        activeTab: "l0",
        currentLang: "vi-VN",
        l0Count: 1,
        l05Size: "--",
        l05NotWired: true,
        factsCount: 2,
        eventsCount: 3,
        vectorsCount: 4,
      },
    });
    expect(stats.text()).toContain("Trí nhớ RAM L0");
    expect(stats.text()).toContain("chưa có");
    await stats.setProps({ currentLang: "en-US" });
    expect(stats.text()).toContain("L0 RAM Cache");
    expect(stats.text()).toContain("not wired");
    stats.unmount();

    const tabs = mount(MemoryViewerTabs, {
      props: { activeTab: "facts", currentLang: "vi-VN" },
    });
    expect(tabs.text()).toContain("L3 Sự thật");
    await tabs.setProps({ currentLang: "en-US" });
    expect(tabs.text()).toContain("L3 Facts");
    tabs.unmount();
  });

  it("CupOnboardingWizard.vue chuyển đủ các bước sang en-US và giữ bất biến K35 (không nhắc env lập trình viên)", async () => {
    const wrapper = mount(CupOnboardingWizard, {
      props: {
        status: {
          enabled: false,
          running: false,
          bindAddr: null,
          serverFingerprint: null,
          connected: false,
          activeDeviceId: null,
          activeDeviceName: null,
          pairingOpen: false,
          pairedDevices: [],
          lastPresence: null,
          startupError: null,
        },
        loading: false,
        loadError: null,
        actionError: null,
        busyAction: null,
        ticket: null,
        remainingSecs: 0,
      },
    });

    expect(wrapper.get(".section-subtitle").text()).toContain("Thiết lập Cốc Lyra lần đầu");
    expect(wrapper.get('[data-test="wizard-step1-error"]').text()).toContain("cần bản cài mới");

    userProfileRef.value = { name: "LyraUser", language: "en-US" };
    await nextTick();

    expect(wrapper.get(".section-subtitle").text()).toContain("First-Time Lyra Cup Setup");
    const enErr = wrapper.get('[data-test="wizard-step1-error"]').text();
    expect(enErr).toContain("newer installer");
    expect(enErr).not.toContain("LIVA_CUP_ENABLE");
    expect(enErr).not.toContain("LIVA_CUP_BIND");

    await wrapper.get('[data-test="wizard-step-tab-5"]').trigger("click");
    expect(wrapper.get('[data-test="wizard-panel-5"]').text()).toContain("Lyra Cup Setup Complete");
    expect(wrapper.get('[data-test="wizard-finish"]').text()).toBe("Finish & close guide");
    wrapper.unmount();
  });

  it("sau PR A chỉ còn đúng 5 tệp .vue thiếu useI18n (3 tệp miễn + 2 tệp Cốc PR B)", () => {
    const srcRoot = resolve(__dirname, "../../src");
    const missing = collectVueFiles(srcRoot)
      .filter((abs) => !readFileSync(abs, "utf-8").includes("useI18n"))
      .map((abs) => relative(srcRoot, abs).replace(/\\/g, "/"))
      .sort();

    expect(missing).toEqual([
      "components/HelloWorld.vue",
      "components/Live2DEngine.vue",
      "components/VRMEngine.vue",
      "cup/CupApp.vue",
      "cup/CupInfoOverlay.vue",
    ]);
  });
});
