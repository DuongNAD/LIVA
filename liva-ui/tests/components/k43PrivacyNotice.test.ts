import { describe, it, expect, vi, beforeEach } from "vitest";
import { mount } from "@vue/test-utils";
import { ref } from "vue";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const mockLang = ref("vi-VN");

vi.mock("../../src/composables/useGateway", () => ({
  useGateway: () => ({
    configData: ref({}),
    userProfile: ref({ language: mockLang.value }),
    observationConsent: ref({ granted: false, active: false, updatedAt: null }),
    sendMsg: vi.fn(),
    updateConfig: vi.fn(),
    onMemoryResetResult: vi.fn(),
    offMemoryResetResult: vi.fn(),
  }),
}));

vi.mock("../../src/composables/useToast", () => ({
  useToast: () => ({
    success: vi.fn(),
    error: vi.fn(),
    info: vi.fn(),
  }),
}));

vi.mock("../../src/utils/logger", () => ({
  logger: { info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() },
}));

import PrivacyNoticePanel, {
  PRIVACY_NETWORK_ITEMS,
  PRIVACY_STORAGE_KEYS,
  PRIVACY_DELETE_KEYS,
} from "../../src/components/PrivacyNoticePanel.vue";
import SettingsView from "../../src/components/dashboard/SettingsView.vue";
import { useI18n } from "../../src/composables/useI18n";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const REPO_ROOT = path.resolve(__dirname, "../../..");

/** Quét tất cả URL ngoài trong mã nguồn (bỏ comment, test, loopback, XML namespace, template Vite, link tĩnh tài liệu ngoài). */
function collectRuntimeOutboundHosts(repoRoot: string): Map<string, string[]> {
  const scanRoots = [
    path.join(repoRoot, "liva-native-core", "src"),
    path.join(repoRoot, "liva-desktop", "src-tauri", "src"),
    path.join(repoRoot, "liva-ui", "src"),
  ];
  const urlRe = /https?:\/\/[^\s"'`<>\\)]+|wss?:\/\/[^\s"'`<>\\)]+/g;
  const ignoreFiles = new Set([
    "liva-ui/src/components/HelloWorld.vue", // template Vite mặc định chưa nối vào ứng dụng
    "liva-ui/src/components/dashboard/AvatarGallery.vue", // link <a> mở trình duyệt khi người dùng tự bấm (đã ghi chú trong footnote)
    "liva-native-core/src/eval/vietnamese_suite.rs", // chuỗi giả lập prompt-injection (hacker{i}.com)
  ]);
  const ignoreHosts = new Set([
    "www.w3.org",
    "w3.org",
    "127.0.0.1",
    "localhost",
    "example.com",
    "example.test",
    "evil.example",
  ]);
  const found = new Map<string, string[]>();

  function walk(dir: string) {
    if (!fs.existsSync(dir)) return;
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        if (entry.name === "__tests__" || entry.name === "bin") continue;
        walk(full);
        continue;
      }
      if (!/\.(rs|ts|vue|js)$/.test(entry.name)) continue;
      const rel = path.relative(repoRoot, full).replace(/\\/g, "/");
      if (ignoreFiles.has(rel) || rel.includes("_test") || rel.includes(".test.")) continue;

      const lines = fs.readFileSync(full, "utf-8").split(/\r?\n/);
      let inTestModule = false;
      for (let i = 0; i < lines.length; i++) {
        const line = lines[i];
        if (line.includes("#[cfg(test)]")) {
          inTestModule = true;
        }
        if (inTestModule) continue;
        const trimmed = line.trimStart();
        if (
          trimmed.startsWith("//") ||
          trimmed.startsWith("*") ||
          trimmed.startsWith("/*") ||
          trimmed.startsWith("<!--")
        ) {
          continue;
        }
        for (const match of line.matchAll(urlRe)) {
          const rawUrl = match[0];
          const hostMatch = rawUrl.match(/^(?:https?|wss?):\/\/([^/:?#{]+)/i);
          if (!hostMatch) continue;
          const host = hostMatch[1].toLowerCase();
          if (!host || ignoreHosts.has(host) || host.includes("{")) continue;
          const list = found.get(host) ?? [];
          list.push(`${rel}:${i + 1}`);
          found.set(host, list);
        }
      }
    }
  }

  for (const r of scanRoots) walk(r);

  // Thêm mọi tên miền trong data/models-manifest.json
  const manifestPath = path.join(repoRoot, "data", "models-manifest.json");
  if (fs.existsSync(manifestPath)) {
    const manifestRaw = fs.readFileSync(manifestPath, "utf-8");
    for (const match of manifestRaw.matchAll(urlRe)) {
      const hostMatch = match[0].match(/^https?:\/\/([^/:?#{]+)/i);
      if (!hostMatch) continue;
      const host = hostMatch[1].toLowerCase();
      if (!host || ignoreHosts.has(host)) continue;
      const list = found.get(host) ?? [];
      if (!list.includes("data/models-manifest.json")) {
        list.push("data/models-manifest.json");
      }
      found.set(host, list);
    }
  }

  return found;
}

describe("K43 PRIVACY-NOTICE (R6-9 / BL-41)", () => {
  beforeEach(() => {
    mockLang.value = "vi-VN";
    const { setPreviewLanguage } = useI18n();
    setPreviewLanguage(null);
  });

  it("renders all 3 required sections (network paths, local storage, deletion) in vi-VN without legal promises", () => {
    const wrapper = mount(PrivacyNoticePanel);
    const text = wrapper.text();

    expect(wrapper.find('[data-testid="privacy-notice-panel"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="privacy-network-section"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="privacy-storage-section"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="privacy-delete-section"]').exists()).toBe(true);

    // Không telemetry, không auto-updater, không cam kết pháp lý
    expect(text).toContain("không gửi dữ liệu đo đạc sử dụng (telemetry)");
    expect(text).toContain("không phải cam kết pháp lý");

    // Đủ 9 dòng đường ra mạng / cổng mạng
    for (const item of PRIVACY_NETWORK_ITEMS) {
      expect(wrapper.find(`[data-testid="privacy-net-${item.id}"]`).exists()).toBe(true);
    }
    expect(text).toContain("huggingface.co");
    expect(text).toContain("api.open-meteo.com");
    expect(text).toContain("ipwho.is");
    expect(text).toContain("api.telegram.org");
    expect(text).toContain("mcp_config.json");
    expect(text).toContain("LIVA_OPENAI_PORT");
    expect(text).toContain("LIVA_CUP_ENABLE");
    expect(text).toContain("www.messenger.com");

    // Đủ 4 vị trí lưu trữ gồm SQLite DB và Stronghold + Obsidian vault
    for (const item of PRIVACY_STORAGE_KEYS) {
      expect(wrapper.find(`[data-testid="privacy-store-${item.id}"]`).exists()).toBe(true);
    }
    expect(text).toContain("structured_memory.sqlite");
    expect(text).toContain("liva_vault.app");
    expect(text).toContain("LIVA_VAULT_PATH");

    // Đủ 5 cách xoá dữ liệu và câu chữ đã duyệt (QD-K43-0712)
    for (const item of PRIVACY_DELETE_KEYS) {
      expect(wrapper.find(`[data-testid="privacy-del-${item.id}"]`).exists()).toBe(true);
    }
    expect(text).toContain("Bản desktop không mở cổng mạng nào theo mặc định");
    expect(text).toContain("luôn được mã hoá AES-256-GCM");
    expect(text).toContain("DPAPI");
    expect(text).toContain("lưu thường");
    expect(text).toContain("khoá đã sao lưu lúc chạy lần đầu");
    expect(text).toContain("Reset trí nhớ");
    expect(text).toContain("Quyền quan sát thụ động");

    // Không còn chuỗi lỗi thời / tên lệnh nội bộ / tên bảng (QD-K43-0712)
    for (const forbidden of [
      "llama-server",
      "WebSocket",
      "khi có khoá",
      "when a key is configured",
      "memory:delete_subject",
      "delete_memory_fact",
      "consent:revoke",
      "consent:purge",
      "visual_observations",
      "vault_delete_secret",
    ]) {
      expect(text).not.toContain(forbidden);
    }

    wrapper.unmount();
  });

  it("renders full English translations when switching to en-US and keeps set_geo_warn aligned with ipwho.is", () => {
    const { setPreviewLanguage, t } = useI18n();
    setPreviewLanguage("en-US");

    const wrapper = mount(PrivacyNoticePanel);
    const text = wrapper.text();

    expect(text).toContain("Privacy & Data Notice");
    expect(text).toContain("sends no usage telemetry");
    expect(text).toContain("not legal advice or a legal commitment");
    expect(text).toContain("structured_memory.sqlite");
    expect(text).toContain("liva_vault.app");
    expect(text).toContain("opens no network ports by default");
    expect(text).toContain("always encrypted with AES-256-GCM");
    expect(text).toContain("Windows DPAPI");
    expect(text).toContain("stored unencrypted");
    expect(text).toContain("backup key saved on first run");
    expect(text).toContain("Reset Memory");
    // Không rò khoá chưa dịch
    expect(text).not.toContain("priv_");

    // Không còn chuỗi lỗi thời / tên lệnh nội bộ / tên bảng ở cả bản tiếng Anh (QD-K43-0712)
    for (const forbidden of [
      "llama-server",
      "WebSocket",
      "khi có khoá",
      "when a key is configured",
      "memory:delete_subject",
      "delete_memory_fact",
      "consent:revoke",
      "consent:purge",
      "visual_observations",
      "vault_delete_secret",
    ]) {
      expect(text).not.toContain(forbidden);
    }

    // Cảnh báo định vị ở SettingsView phải trỏ đúng ipwho.is (không còn ip-api.com lỗi thời)
    expect(t("set_geo_warn")).toContain("ipwho.is");
    expect(t("set_geo_warn")).not.toContain("ip-api.com");

    setPreviewLanguage("vi-VN");
    expect(t("set_geo_warn")).toContain("ipwho.is");
    expect(t("set_geo_warn")).not.toContain("ip-api.com");

    wrapper.unmount();
  });

  it("mounts PrivacyNoticePanel inside SettingsView", () => {
    const wrapper = mount(SettingsView, {
      global: { stubs: { ObservationConsentPanel: true } },
    });
    expect(wrapper.find('[data-testid="privacy-notice-panel"]').exists()).toBe(true);
    wrapper.unmount();
  });

  it("R6-9 parity check: every external runtime host found in src + models-manifest.json is documented in PrivacyNoticePanel", () => {
    const discovered = collectRuntimeOutboundHosts(REPO_ROOT);
    const documented = new Set<string>(
      PRIVACY_NETWORK_ITEMS.flatMap((item) => [...item.coveredHosts]).map((h) => h.toLowerCase()),
    );

    // Đảm bảo hàm quét thật sự đọc được mã nguồn và manifest (không trả rỗng vô nghĩa)
    expect(discovered.size).toBeGreaterThanOrEqual(7);
    expect(discovered.has("ipwho.is")).toBe(true);
    expect(discovered.has("api.open-meteo.com")).toBe(true);
    expect(discovered.has("api.telegram.org")).toBe(true);
    expect(discovered.has("huggingface.co")).toBe(true);

    const undocumented: string[] = [];
    for (const [host, locations] of discovered.entries()) {
      if (!documented.has(host)) {
        undocumented.push(`${host} (${locations.join(", ")})`);
      }
    }
    expect(
      undocumented,
      `Phát hiện đường ra mạng trong mã nguồn chưa liệt kê trong PrivacyNoticePanel: ${undocumented.join("; ")}`,
    ).toEqual([]);
  });
});
