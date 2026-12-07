import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { mount } from "@vue/test-utils";
import { nextTick, ref } from "vue";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const tauriInvokeMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => tauriInvokeMock(...args),
}));

vi.mock("../../src/composables/useGateway", () => ({
  useGateway: () => ({
    configData: ref({}),
    observationConsent: ref({ granted: false, active: false, updatedAt: null }),
    sendMsg: vi.fn(),
    updateConfig: vi.fn(),
    onMemoryResetResult: vi.fn(),
    offMemoryResetResult: vi.fn(),
  }),
}));

vi.mock("../../src/composables/useI18n", () => ({
  useI18n: () => ({
    t: (key: string) => key,
    currentLang: ref("vi-VN"),
  }),
}));

const toastErrorMock = vi.fn();
vi.mock("../../src/composables/useToast", () => ({
  useToast: () => ({
    success: vi.fn(),
    error: toastErrorMock,
    info: vi.fn(),
  }),
}));

vi.mock("../../src/utils/logger", () => ({
  logger: { info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() },
}));

import SettingsView from "../../src/components/dashboard/SettingsView.vue";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const PUBLIC_DIR = path.resolve(__dirname, "../../public");

interface SetupWindowApi {
  veTrangThai: () => Promise<void>;
  tai: () => Promise<void>;
  huyTai: () => Promise<void>;
  chonProfile: (p: string) => void;
  getProfile: () => string;
}

function loadSetupPage(mockTauri: Record<string, unknown>): SetupWindowApi {
  const html = fs.readFileSync(path.join(PUBLIC_DIR, "setup.html"), "utf-8");
  const bodyMatch = html.match(/<body>([\s\S]*)<script src="\.\/setup\.js"><\/script>/);
  document.body.innerHTML = bodyMatch ? bodyMatch[1] : "";
  (window as unknown as Record<string, unknown>).__TAURI__ = mockTauri;

  const js = fs.readFileSync(path.join(PUBLIC_DIR, "setup.js"), "utf-8");
  const runner = new Function(js);
  runner();
  return (window as unknown as Record<string, SetupWindowApi>).__LIVA_SETUP__;
}

describe("K36 SETUP-PROFILES (BL-32 / BL-33)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    document.body.innerHTML = "";
    delete (window as unknown as Record<string, unknown>).__TAURI__;
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
    delete (window as unknown as Record<string, unknown>).__LIVA_SETUP__;
  });

  afterEach(() => {
    document.body.innerHTML = "";
    delete (window as unknown as Record<string, unknown>).__TAURI__;
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  });

  it("renders profiles from manifest sizes, switches profile on setup:status, sends profile on setup:fetch, and supports cancel", async () => {
    const calls: Array<{ fn: string; args: Record<string, unknown> }> = [];
    let resolveStreamFetch: ((v: unknown) => void) | null = null;

    const profiles = [
      {
        id: "minimal",
        totalBytes: 5_560_144_233,
        missingBytes: 5_560_144_233,
        downloadableFiles: 13,
        missingDownloadableFiles: 13,
        manualFiles: 0,
        blocking: true,
      },
      {
        id: "full",
        totalBytes: 9_788_888_547,
        missingBytes: 4_228_744_314,
        downloadableFiles: 34,
        missingDownloadableFiles: 21,
        manualFiles: 4,
        blocking: false,
      },
    ];

    const invoke = vi.fn((fn: string, args: Record<string, unknown>) => {
      calls.push({ fn, args });
      if (fn === "native_ipc_call" && args.command === "setup:status") {
        const profile = (args.payload as { profile?: string } | undefined)?.profile ?? "minimal";
        const isFull = profile === "full";
        return Promise.resolve({
          profile,
          groups: [
            { key: "chat", name: "Chat (LLM router)", required: true, ready: isFull, broken: "" },
            { key: "stt-vi-hq", name: "STT Parakeet", required: false, ready: false, broken: "" },
          ],
          missing: isFull
            ? [
                { group: "stt-vi-hq", dest: "models/parakeet_vi.onnx", bytes: 953_822, downloadable: true },
                { group: "wake", dest: "models/wake_liva_en_v3.onnx", bytes: 956_143, downloadable: false },
              ]
            : [{ group: "chat", dest: "gemma.gguf", bytes: 4_215_695_776, downloadable: true }],
          missing_bytes: isFull ? 953_822 : 4_215_695_776,
          blocking: !isFull,
          profiles,
          disk: {
            neededLlmBytes: isFull ? 0 : 4_215_695_776,
            neededResourceBytes: isFull ? 953_822 : 0,
            llmFreeBytes: 50 * 1024 ** 3,
            resourceFreeBytes: 50 * 1024 ** 3,
            enough: true,
            warning: null,
          },
        });
      }
      if (fn === "native_ipc_call" && args.command === "setup:paths") {
        return Promise.resolve({
          resourceRoot: "/tmp/res",
          llmDir: "/tmp/llm",
          dataDir: "/tmp/data",
          configFile: "/tmp/data/liva-config.json",
        });
      }
      if (fn === "native_ipc_call" && args.command === "setup:fetch") {
        // Lệnh huỷ: kết thúc stream fetch giả với cancelled: true
        resolveStreamFetch?.({ cancelled: true, downloaded: [], failed: [], done: true });
        return Promise.resolve({ cancelled: true, done: true });
      }
      if (fn === "native_ipc_call_stream" && args.command === "setup:fetch") {
        return new Promise((res) => {
          resolveStreamFetch = res;
        });
      }
      return Promise.resolve({});
    });

    const api = loadSetupPage({
      core: { invoke },
      event: { listen: vi.fn().mockResolvedValue(() => {}) },
      window: { getCurrentWindow: () => ({ close: vi.fn() }) },
    });

    await vi.waitFor(() => {
      expect(document.querySelectorAll('input[name="setup-profile"]').length).toBe(2);
    });

    // Hiển thị đúng dung lượng từ manifest (5.18 GB cho minimal, 9.12 GB cho full)
    const profileListText = document.getElementById("profile-list")?.textContent ?? "";
    expect(profileListText).toContain("5.18 GB");
    expect(profileListText).toContain("9.12 GB");

    // Chuyển sang gói `full` -> gọi lại setup:status với { profile: "full" }
    const fullRadio = document.querySelector(
      'input[name="setup-profile"][value="full"]',
    ) as HTMLInputElement;
    fullRadio.checked = true;
    fullRadio.dispatchEvent(new Event("change"));

    await vi.waitFor(() => {
      expect(calls).toContainEqual({
        fn: "native_ipc_call",
        args: { command: "setup:status", payload: { profile: "full" } },
      });
    });
    expect(api.getProfile()).toBe("full");

    // Bấm Tải -> gửi đúng payload { profile: "full" } qua native_ipc_call_stream
    const btnTai = document.getElementById("tai") as HTMLButtonElement;
    expect(btnTai.disabled).toBe(false);
    btnTai.click();

    await vi.waitFor(() => {
      const fetchCall = calls.find(
        (c) => c.fn === "native_ipc_call_stream" && c.args.command === "setup:fetch",
      );
      expect(fetchCall).toBeDefined();
      expect(fetchCall?.args.payload).toEqual({ profile: "full" });
    });

    // Nút Huỷ hiện ra khi đang tải và gửi { cancel: true }
    const btnHuy = document.getElementById("huy") as HTMLButtonElement;
    expect(btnHuy.hidden).toBe(false);
    btnHuy.click();

    await vi.waitFor(() => {
      expect(calls).toContainEqual({
        fn: "native_ipc_call",
        args: { command: "setup:fetch", payload: { cancel: true } },
      });
    });
    await vi.waitFor(() => {
      expect(btnHuy.hidden).toBe(true);
    });
  });

  it("warns and disables download button when disk space is insufficient", async () => {
    const invoke = vi.fn((fn: string, args: Record<string, unknown>) => {
      if (fn === "native_ipc_call" && args.command === "setup:status") {
        return Promise.resolve({
          profile: "full",
          groups: [{ key: "chat", name: "Chat", required: true, ready: false, broken: "" }],
          missing: [{ group: "chat", dest: "gemma.gguf", bytes: 9_000_000_000, downloadable: true }],
          missing_bytes: 9_000_000_000,
          blocking: true,
          profiles: [
            {
              id: "full",
              totalBytes: 9_000_000_000,
              missingBytes: 9_000_000_000,
              downloadableFiles: 1,
              missingDownloadableFiles: 1,
              manualFiles: 0,
              blocking: true,
            },
          ],
          disk: {
            neededLlmBytes: 9_000_000_000,
            neededResourceBytes: 0,
            llmFreeBytes: 1_000_000_000,
            resourceFreeBytes: 1_000_000_000,
            enough: false,
            warning: "Không đủ chỗ trống trên ổ đĩa: cần khoảng 8.38 GB, hiện chỉ còn 0.93 GB trống.",
          },
        });
      }
      return Promise.resolve({});
    });

    loadSetupPage({
      core: { invoke },
      event: { listen: vi.fn().mockResolvedValue(() => {}) },
      window: { getCurrentWindow: () => ({ close: vi.fn() }) },
    });

    await vi.waitFor(() => {
      const warn = document.getElementById("canhbao-dia") as HTMLElement;
      expect(warn.hidden).toBe(false);
      expect(warn.textContent).toContain("Không đủ chỗ trống trên ổ đĩa");
      expect((document.getElementById("tai") as HTMLButtonElement).disabled).toBe(true);
    });
  });

  it("reopens setup window from SettingsView via open_setup Tauri command and reports errors", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    tauriInvokeMock.mockResolvedValueOnce(undefined);

    const wrapper = mount(SettingsView, {
      global: { stubs: { ObservationConsentPanel: true } },
    });

    const btn = wrapper.get('[data-testid="open-setup-btn"]');
    expect((btn.element as HTMLButtonElement).disabled).toBe(false);
    await btn.trigger("click");
    await vi.waitFor(() => {
      expect(tauriInvokeMock).toHaveBeenCalledWith("open_setup");
    });
    await vi.waitFor(() => {
      expect((btn.element as HTMLButtonElement).disabled).toBe(false);
    });

    tauriInvokeMock.mockRejectedValueOnce(new Error("window failed"));
    await btn.trigger("click");
    await vi.waitFor(() => {
      expect(toastErrorMock).toHaveBeenCalledWith(expect.stringContaining("window failed"));
    });

    wrapper.unmount();
  });
});
