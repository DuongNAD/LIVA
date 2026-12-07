import { describe, it, expect, vi, beforeEach } from "vitest";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { mount, flushPromises } from "@vue/test-utils";
import { ref } from "vue";
import type { IPlatformAdapter } from "../../src/platform/IPlatformAdapter";
import type { GatewayMessage } from "../../src/types/gateway";

const { invokeMock, listenMock, gatewayMock, toastMock } = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  listenMock: vi.fn(),
  toastMock: {
    success: vi.fn(),
    error: vi.fn(),
    info: vi.fn(),
  },
  gatewayMock: {
    isConnected: null as unknown,
    userProfile: null as unknown,
    configData: null as unknown,
    voiceStatus: null as unknown,
    voiceProfiles: null as unknown,
    vieneuVoices: null as unknown,
    vieneuCurrent: null as unknown,
    vieneuEnabled: null as unknown,
    vieneuNotice: null as unknown,
    visionAnswer: null as unknown,
    visionBusy: null as unknown,
    visionError: null as unknown,
    watchActive: null as unknown,
    watchStarting: null as unknown,
    watchError: null as unknown,
    watchLastDiff: null as unknown,
    watchEvents: null as unknown,
    init: vi.fn(),
    sendMsg: vi.fn(),
    askVision: vi.fn(),
    startScreenWatch: vi.fn(),
    stopScreenWatch: vi.fn(),
    refreshVieneu: vi.fn(),
    setVieneuEnabled: vi.fn(),
    selectVieneuVoice: vi.fn(),
    previewVieneuVoice: vi.fn(),
    cloneVieneuVoice: vi.fn(),
    deleteVieneuCustomVoice: vi.fn(),
  },
}));

const isConnectedRef = ref(true);
const userProfileRef = ref<{ language?: string } | null>({ language: "vi-VN" });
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
const visionAnswerRef = ref("");
const visionBusyRef = ref(false);
const visionErrorRef = ref("");
const watchActiveRef = ref(false);
const watchStartingRef = ref(false);
const watchErrorRef = ref("");
const watchLastDiffRef = ref(0);
const watchEventsRef = ref([]);

gatewayMock.isConnected = isConnectedRef;
gatewayMock.userProfile = userProfileRef;
gatewayMock.configData = configDataRef;
gatewayMock.voiceStatus = voiceStatusRef;
gatewayMock.voiceProfiles = voiceProfilesRef;
gatewayMock.vieneuVoices = vieneuVoicesRef;
gatewayMock.vieneuCurrent = vieneuCurrentRef;
gatewayMock.vieneuEnabled = vieneuEnabledRef;
gatewayMock.vieneuNotice = vieneuNoticeRef;
gatewayMock.visionAnswer = visionAnswerRef;
gatewayMock.visionBusy = visionBusyRef;
gatewayMock.visionError = visionErrorRef;
gatewayMock.watchActive = watchActiveRef;
gatewayMock.watchStarting = watchStartingRef;
gatewayMock.watchError = watchErrorRef;
gatewayMock.watchLastDiff = watchLastDiffRef;
gatewayMock.watchEvents = watchEventsRef;

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
  Channel: class {
    onmessage: ((event: unknown) => void) | null = null;
  },
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => listenMock(...args),
}));

vi.mock("../../src/composables/useGateway", () => ({
  useGateway: () => gatewayMock,
}));

vi.mock("../../src/composables/useToast", () => ({
  useToast: () => toastMock,
}));

vi.mock("../../src/utils/logger", () => ({
  logger: { info: vi.fn(), warn: vi.fn(), debug: vi.fn(), error: vi.fn() },
}));

import {
  isNoModelLoadedError,
  NO_MODEL_LOADED_FRIENDLY_VI,
  useWidgetTransport,
} from "../../src/composables/useWidgetTransport";
import { useI18n } from "../../src/composables/useI18n";
import VisionView from "../../src/components/dashboard/VisionView.vue";
import VoiceManagementView from "../../src/components/dashboard/VoiceManagementView.vue";
import CupOnboardingWizard from "../../src/components/dashboard/cup/CupOnboardingWizard.vue";

describe("K35 FRIENDLY-ERRORS (BL-19, BL-20)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    userProfileRef.value = { language: "vi-VN" };
    visionErrorRef.value = "";
    vieneuVoicesRef.value = [];
    listenMock.mockResolvedValue(() => {});
  });

  it("BL-19: useWidgetTransport converts 'No model loaded' to friendly Vietnamese + open_setup action without changing generic errors", async () => {
    expect(isNoModelLoadedError("No model loaded")).toBe(true);
    expect(isNoModelLoadedError("IPC error: No model loaded")).toBe(true);
    expect(isNoModelLoadedError("Backend timeout")).toBe(false);

    const onJsonMessage = vi.fn<(m: GatewayMessage) => void>();
    const invokeBackend = vi.fn().mockRejectedValueOnce("No model loaded");

    let api!: ReturnType<typeof useWidgetTransport>;
    const host = mount({
      setup() {
        api = useWidgetTransport({
          platform: { platformName: "tauri", invokeBackend } as unknown as IPlatformAdapter,
          engineStatus: ref("idle"),
          onConnected: vi.fn(),
          onDisconnected: vi.fn(),
          onJsonMessage,
          onSpeakerBinary: vi.fn(),
          onFlushBinary: vi.fn(),
        });
        return () => null;
      },
    });

    api.sendMsg("user_voice_command", { text: "Chào Lyra" });
    await flushPromises();

    expect(onJsonMessage).toHaveBeenCalledWith({
      event: "ai_spoken_response",
      payload: {
        text: `⚠️ ${NO_MODEL_LOADED_FRIENDLY_VI}`,
        action: "open_setup",
      },
    });
    const spokenPayload = onJsonMessage.mock.calls.find(
      (c) => c[0].event === "ai_spoken_response",
    )?.[0].payload as { text: string; action?: string };
    expect(spokenPayload.text).not.toContain("No model loaded");
    expect(spokenPayload.action).toBe("open_setup");

    // Verify real vi-VN & en-US i18n strings for No model loaded + open_setup button
    userProfileRef.value = { language: "vi-VN" };
    const { t } = useI18n();
    expect(t("wg_no_model_loaded")).toContain("chưa có mô hình AI");
    expect(t("wg_open_setup_btn")).toBe("Mở màn tải model");
    userProfileRef.value = { language: "en-US" };
    expect(t("wg_no_model_loaded")).toContain("No AI model is ready");
    expect(t("wg_open_setup_btn")).toBe("Open model downloader");

    host.unmount();
  });

  it("BL-20: VisionView shows end-user installer guidance without cargo or liva-config.json", () => {
    visionErrorRef.value = "vision requires a release build";
    const w1 = mount(VisionView);
    const t1 = w1.get(".vision-error").text();
    expect(t1).toContain("bản cài mới");
    expect(t1).not.toContain("cargo");
    w1.unmount();

    visionErrorRef.value = "missing mmproj file";
    const w2 = mount(VisionView);
    const t2 = w2.get(".vision-error").text();
    expect(t2).toContain("màn hình tải model");
    expect(t2).not.toContain("liva-config.json");
    expect(t2).not.toContain("ai.mmprojModel");
    w2.unmount();
  });

  it("BL-20 & BL-21: VoiceManagementView omits npm run doctor and outdated debug RTF ~1,75 (also in models-manifest.json)", async () => {
    vieneuVoicesRef.value = [];
    const wrapper = mount(VoiceManagementView);
    await flushPromises();

    const intro = wrapper.get('[data-testid="vieneu-intro-hint"]').text();
    expect(intro).not.toMatch(/1[,.]75/);

    const hint = wrapper.get('[data-testid="vieneu-missing-hint"]').text();
    expect(hint).toContain("màn hình tải model");
    expect(hint).not.toContain("npm run doctor");
    expect(hint).not.toContain("models/vieneu/");
    wrapper.unmount();

    const manifestPath = resolve(__dirname, "../../../data/models-manifest.json");
    const manifest = JSON.parse(readFileSync(manifestPath, "utf8")) as {
      groups: Record<string, { note?: string }>;
    };
    const note = manifest.groups["tts-premium"]?.note ?? "";
    expect(note.length).toBeGreaterThan(0);
    expect(note).not.toMatch(/1[,.]75/);
  });

  it("BL-20: CupOnboardingWizard Step 1 explains installer path without LIVA_CUP_ENABLE or LIVA_CUP_BIND", () => {
    const disabledWrapper = mount(CupOnboardingWizard, {
      props: {
        status: {
          enabled: false,
          running: false,
          bindAddr: "",
          fingerprint: "",
          connected: false,
          activeDeviceId: null,
          activeDeviceName: null,
          lastPresenceMs: null,
          pairedDevices: [],
          startupError: null,
          micMuted: null,
        },
        loading: false,
        loadError: null,
        actionError: null,
        busyAction: null,
        ticket: null,
        remainingSecs: 0,
      },
    });
    const errText = disabledWrapper.get('[data-test="wizard-step1-error"]').text();
    expect(errText).toContain("cần bản cài mới");
    expect(errText).not.toContain("LIVA_CUP_ENABLE");
    expect(errText).not.toContain("LIVA_CUP_BIND");
    disabledWrapper.unmount();

    const enabledWrapper = mount(CupOnboardingWizard, {
      props: {
        status: {
          enabled: true,
          running: true,
          bindAddr: "192.168.1.5:9443",
          fingerprint: "aa:bb",
          connected: false,
          activeDeviceId: null,
          activeDeviceName: null,
          lastPresenceMs: null,
          pairedDevices: [],
          startupError: null,
          micMuted: null,
        },
        loading: false,
        loadError: null,
        actionError: null,
        busyAction: null,
        ticket: null,
        remainingSecs: 0,
      },
    });
    // Navigate back to step 1 tab to inspect ok banner
    enabledWrapper.get('[data-test="wizard-step-tab-1"]').trigger("click");
    return flushPromises().then(() => {
      const okText = enabledWrapper.get('[data-test="wizard-step1-ok"]').text();
      expect(okText).not.toContain("LIVA_CUP_ENABLE");
      enabledWrapper.unmount();
    });
  });
});
