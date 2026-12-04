import { describe, it, expect, vi, beforeEach } from "vitest";
import { mount } from "@vue/test-utils";
import { defineComponent, h, KeepAlive, nextTick, ref } from "vue";

const isConnectedRef = ref(true);
const skillsListRef = ref<Record<string, unknown>[]>([]);
const sendMsgMock = vi.fn();

let skillCheckCb: ((payload: unknown) => void) | null = null;
let allSkillsCompleteCb: (() => void) | null = null;
const onSkillCheckResultMock = vi.fn((cb: (payload: unknown) => void) => {
  skillCheckCb = cb;
});
const offSkillCheckResultMock = vi.fn(() => {
  skillCheckCb = null;
});
const onAllSkillsCheckCompleteMock = vi.fn((cb: () => void) => {
  allSkillsCompleteCb = cb;
});
const offAllSkillsCheckCompleteMock = vi.fn(() => {
  allSkillsCompleteCb = null;
});

vi.mock("../../src/composables/useGateway", () => ({
  useGateway: () => ({
    isConnected: isConnectedRef,
    skillsList: skillsListRef,
    sendMsg: sendMsgMock,
    onSkillCheckResult: onSkillCheckResultMock,
    offSkillCheckResult: offSkillCheckResultMock,
    onAllSkillsCheckComplete: onAllSkillsCheckCompleteMock,
    offAllSkillsCheckComplete: offAllSkillsCheckCompleteMock,
  }),
}));

vi.mock("../../src/composables/useI18n", () => ({
  useI18n: () => ({
    t: (key: string) => {
      if (key === "sk_desc") return "Total {total} skills";
      if (key === "sk_exceptions") return "{count} exceptions";
      if (key === "sk_exception_one") return "1 exception";
      if (key === "sk_store_error") return "Store error: {error}";
      return key;
    },
    currentLang: ref("en-US"),
  }),
}));

const storeSkillsRef = ref<Array<{ skillId: string; name: string; description: string }>>([]);
const storeLoadingRef = ref(false);
const storeErrorRef = ref<string | null>(null);
const storeLoadMock = vi.fn();

vi.mock("../../src/components/dashboard/skills/useSkillStore", () => ({
  useSkillStore: () => ({
    storeSkills: storeSkillsRef,
    loading: storeLoadingRef,
    error: storeErrorRef,
    load: storeLoadMock,
  }),
}));

import SkillsView from "../../src/components/dashboard/SkillsView.vue";

describe("SkillsView.vue — governance policies, filters, accordions, store & KeepAlive", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    skillCheckCb = null;
    allSkillsCompleteCb = null;
    isConnectedRef.value = true;
    storeSkillsRef.value = [];
    storeLoadingRef.value = false;
    storeErrorRef.value = null;
    skillsListRef.value = [
      {
        name: "read_markdown",
        category: "docs",
        short_desc: "Read notes from Obsidian",
        enabled: true,
      },
      {
        name: "write_markdown",
        category: "docs",
        summary: "Write notes to Obsidian",
        enabled: true,
        policy: "block",
      },
      {
        name: "control_smarthome",
        isCoreSkill: true,
        enabled: true,
        policy: "ask",
        default_policy: "auto",
      },
      {
        name: "control_volume",
        category: "system",
        description: "Adjust OS audio",
        enabled: true,
        policy: "auto",
        action_kind: "write",
      },
      {
        name: "get_weather",
        category: "web",
        enabled: false,
      },
      {
        name: "custom_plugin",
        category: "zebra_ext",
        enabled: true,
        status: "error",
        errorMsg: "Plugin init failed",
      },
      {
        name: "alpha_plugin",
        category: "alpha_ext",
        enabled: true,
      },
    ];
  });

  it("normalizes raw skills, sorts categories in canonical order, shows exception badges, and hides list when disconnected", async () => {
    const wrapper = mount(SkillsView);

    const catHeaders = wrapper.findAll(".category-name").map((n) => n.text());
    expect(catHeaders[0]).toContain("Obsidian Vault");
    expect(catHeaders[1]).toContain("SmartHome");
    expect(catHeaders[2]).toContain("OS Audio & Media");
    expect(catHeaders[3]).toContain("Open-Meteo");
    expect(catHeaders[4]).toBe("ALPHA_EXT");
    expect(catHeaders[5]).toBe("ZEBRA_EXT");

    // write_markdown (block vs default ask) => 1 exception badge on docs
    const badges = wrapper.findAll("[data-testid='exceptions-badge']").map((b) => b.text());
    expect(badges.some((b) => b.includes("1 exception"))).toBe(true);
    // Error stat chip and error message displayed for custom_plugin
    expect(wrapper.find(".stat-error").exists()).toBe(true);
    expect(wrapper.text()).toContain("Plugin init failed");
    expect(wrapper.text()).toContain("No description");

    // Make 2 exceptions in docs to exercise plural exceptions badge
    skillsListRef.value[0] = {
      ...skillsListRef.value[0],
      policy: "ask",
      default_policy: "auto",
    };
    await nextTick();
    expect(wrapper.text()).toContain("2 exceptions");

    // Disconnected => 0 skills rendered
    isConnectedRef.value = false;
    await nextTick();
    expect(wrapper.findAll(".tool-row")).toHaveLength(0);
    wrapper.unmount();
  });

  it("filters by enabled, auto, ask, disabled stat chips and by search query across name/description/category", async () => {
    const wrapper = mount(SkillsView);
    const totalRows = wrapper.findAll(".tool-row").length;
    expect(totalRows).toBe(7);

    // Filter: enabled
    await wrapper.get(".stat-active").trigger("click");
    expect(wrapper.findAll(".tool-row")).toHaveLength(5);
    // Toggle off back to all
    await wrapper.get(".stat-active").trigger("click");
    expect(wrapper.findAll(".tool-row")).toHaveLength(7);

    // Filter: auto
    await wrapper.get(".stat-auto").trigger("click");
    expect(wrapper.findAll(".tool-row").length).toBeGreaterThan(0);
    expect(wrapper.findAll(".tool-row-blocked")).toHaveLength(0);
    await wrapper.get(".stat-auto").trigger("click");

    // Filter: ask
    await wrapper.get(".stat-ask").trigger("click");
    expect(wrapper.findAll(".tool-row")).toHaveLength(1);
    await wrapper.get(".stat-ask").trigger("click");

    // Filter: disabled / block
    await wrapper.get(".stat-disabled").trigger("click");
    expect(wrapper.findAll(".tool-row")).toHaveLength(2);
    await wrapper.get(".stat-disabled").trigger("click");

    // Search by description / category / name
    const searchInput = wrapper.get(".search-input");
    await searchInput.setValue("obsidian");
    expect(wrapper.findAll(".tool-row")).toHaveLength(2);

    await searchInput.setValue("zebra_ext");
    expect(wrapper.findAll(".tool-row")).toHaveLength(1);

    await searchInput.setValue("");
    expect(wrapper.findAll(".tool-row")).toHaveLength(7);

    // Collapse and expand an integration accordion
    const firstHeader = wrapper.findAll(".accordion-header")[0];
    const firstList = wrapper.findAll(".integration-tools-list")[0];
    expect((firstList.element as HTMLElement).style.display).not.toBe("none");
    await firstHeader.trigger("click");
    expect((firstList.element as HTMLElement).style.display).toBe("none");
    await firstHeader.trigger("click");
    expect((firstList.element as HTMLElement).style.display).not.toBe("none");

    wrapper.unmount();
  });

  it("dispatches 3-tier Auto/Ask/Block commands, bulk enableAll/disableAll, and Agent Profile presets", async () => {
    const wrapper = mount(SkillsView);

    await wrapper.get("[data-testid='policy-auto-write_markdown']").trigger("click");
    expect(sendMsgMock).toHaveBeenCalledWith("toggle_skill", {
      name: "write_markdown",
      policy: "auto",
      enabled: true,
    });

    await wrapper.get("[data-testid='policy-ask-read_markdown']").trigger("click");
    expect(sendMsgMock).toHaveBeenCalledWith("toggle_skill", {
      name: "read_markdown",
      policy: "ask",
      enabled: true,
    });

    await wrapper.get("[data-testid='policy-block-read_markdown']").trigger("click");
    expect(sendMsgMock).toHaveBeenCalledWith("toggle_skill", {
      name: "read_markdown",
      policy: "block",
      enabled: false,
    });

    // Bulk actions in header
    const headerBtns = wrapper.findAll(".header-actions button");
    await headerBtns[0].trigger("click");
    expect(sendMsgMock).toHaveBeenCalledWith("toggle_all_skills", { enabled: true });

    await headerBtns[1].trigger("click");
    expect(sendMsgMock).toHaveBeenCalledWith("toggle_all_skills", { enabled: false });

    // Agent Profile presets
    await wrapper.get("[data-testid='agent-profile-strict_hitl']").trigger("click");
    expect(sendMsgMock).toHaveBeenCalledWith(
      "toggle_all_skills",
      expect.objectContaining({ agentProfile: "strict_hitl" }),
    );
    expect(wrapper.get("[data-testid='agent-profile-strict_hitl']").classes()).toContain("active");

    wrapper.unmount();
  });

  it("renders skill store loading, error+retry, empty, and populated states", async () => {
    storeLoadingRef.value = true;
    const wrapper = mount(SkillsView);
    expect(wrapper.find("[data-test='store-loading']").exists()).toBe(true);

    storeLoadingRef.value = false;
    storeErrorRef.value = "IPC timeout";
    await nextTick();
    expect(wrapper.get("[data-test='store-error']").text()).toContain("IPC timeout");
    await wrapper.get("[data-test='store-error'] button").trigger("click");
    expect(storeLoadMock).toHaveBeenCalledTimes(1);

    storeErrorRef.value = null;
    storeSkillsRef.value = [];
    await nextTick();
    expect(wrapper.find("[data-test='store-empty']").exists()).toBe(true);

    storeSkillsRef.value = [{ skillId: "s1", name: "Web Search", description: "Search docs" }];
    await nextTick();
    expect(wrapper.findAll("[data-test='store-item']")).toHaveLength(1);
    expect(wrapper.text()).toContain("Web Search");

    wrapper.unmount();
  });

  it("registers and cleans up KeepAlive lifecycle callbacks and displays incoming skill check results", async () => {
    const show = ref(true);
    const Host = defineComponent({
      setup() {
        return () => h(KeepAlive, null, { default: () => (show.value ? h(SkillsView) : null) });
      },
    });

    const wrapper = mount(Host);
    await nextTick();
    expect(storeLoadMock).toHaveBeenCalledTimes(1);
    expect(sendMsgMock).toHaveBeenCalledWith("get_skills_list");
    expect(onSkillCheckResultMock).toHaveBeenCalledTimes(1);
    expect(onAllSkillsCheckCompleteMock).toHaveBeenCalledTimes(1);

    // Emit pass and fail check results via registered callback
    skillCheckCb?.({
      name: "read_markdown",
      success: true,
      message: "Healthy",
      details: "Vault readable",
    });
    skillCheckCb?.({
      name: "control_smarthome",
      success: false,
      message: "Unreachable",
      details: "Bridge offline",
    });
    allSkillsCompleteCb?.();
    await nextTick();

    expect(wrapper.find(".skill-test-result.test-ok").text()).toContain("Healthy");
    expect(wrapper.find(".skill-test-result.test-fail").text()).toContain("Unreachable");
    expect(wrapper.text()).toContain("Vault readable");

    // Deactivate under KeepAlive -> unregisters callbacks
    show.value = false;
    await nextTick();
    expect(offSkillCheckResultMock).toHaveBeenCalledTimes(1);
    expect(offAllSkillsCheckCompleteMock).toHaveBeenCalledTimes(1);

    wrapper.unmount();
  });
});
