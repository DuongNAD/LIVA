<script setup lang="ts">
/**
 * ObservationConsentPanel.vue — bảng điều khiển quyền riêng tư cho bộ nhớ thị giác chỉ-chữ U20.
 *
 * - Mặc định fail-closed (`granted = false`, `active = false`): không có dòng dữ liệu nào được thu
 *   cho tới khi người dùng bấm cho phép tường minh.
 * - Tách bạch 3 trạng thái thực tế: Đang ghi (`active = true`), Tạm dừng vì game/máy bận
 *   (`granted = true`, `pausedReason = "game_mode"`), và Đang tắt (`active = false`).
 * - Thu hồi (`consent:revoke`) đồng thời tắt ngay lập tức và xoá sạch bảng `visual_observations`
 *   ở mức byte (`PRAGMA secure_delete = ON` + `wal_checkpoint(TRUNCATE)`).
 * - Cho phép xem dung lượng đang dùng (`consent:stats`) và xoá sạch lịch sử trong 1 cú nhấp (`consent:purge`).
 */
import { computed } from "vue";
import { useGateway } from "../../composables/useGateway";
import { useI18n } from "../../composables/useI18n";

const MAX_ROWS_QUOTA = 20_000;
const MAX_BYTES_QUOTA = 50 * 1024 * 1024;

const gateway = useGateway();
const { currentLang } = useI18n();
const vi = computed(() => currentLang.value === "vi-VN");

const consent = computed(() => gateway.observationConsent.value);

const taiThongKe = () => gateway.sendMsg("consent:stats");
const bat = () => gateway.sendMsg("consent:grant");
const tat = () => gateway.sendMsg("consent:revoke");
const xoaLichSu = () => gateway.sendMsg("consent:purge");

// Đọc trạng thái đồng ý + thống kê dung lượng thật ngay khi panel mở.
taiThongKe();

const thoiDiem = computed(() => {
  const t = consent.value.updatedAt;
  if (!t) return "";
  return new Date(t * 1000).toLocaleString(vi.value ? "vi-VN" : "en-US");
});

const dangTamDungGame = computed(
  () => consent.value.granted && !consent.value.active && consent.value.pausedReason === "game_mode",
);

const formatBytes = (bytes: number | null | undefined): string => {
  if (typeof bytes !== "number" || !Number.isFinite(bytes)) return "—";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
};

const dungLuongHienTai = computed(() => formatBytes(consent.value.totalBytes));
const tiLeDungLuong = computed(() => {
  const b = consent.value.totalBytes ?? 0;
  return Math.min(100, Math.round((b / MAX_BYTES_QUOTA) * 100));
});
const coDuLieuDeXoa = computed(() => (consent.value.rows ?? 0) > 0);
</script>

<template>
  <div class="consent-panel card" data-testid="u20-consent-panel">
    <div class="tieu-de">
      <span class="icon">🔒</span>
      <h3>{{ vi ? "Quan sát thụ động (chỉ chữ UIA)" : "Passive observation (text-only UIA)" }}</h3>
      <span class="trang-thai" :class="consent.granted ? 'bat' : 'tat'" data-testid="u20-consent-status">
        {{ consent.granted ? (vi ? "ĐÃ CHO PHÉP" : "ALLOWED") : (vi ? "ĐANG TẮT" : "OFF") }}
      </span>
    </div>

    <p class="mo-ta">
      {{
        vi
          ? "Cho phép Lyra đọc cấu trúc chữ UI cục bộ qua Windows UIAutomation (tên cửa sổ, tiến trình, văn bản hiển thị) để ghi nhớ ngữ cảnh làm việc. Tuyệt đối KHÔNG chụp ảnh màn hình, KHÔNG móc bàn phím, và dữ liệu không rời khỏi máy bạn."
          : "Let Lyra read local UI text via Windows UIAutomation (window title, process name, visible text) to recall work context. Never captures screenshots, never installs keyboard hooks, and never leaves your machine."
      }}
    </p>

    <!-- Hàng rào riêng tư 4 lớp & hạn mức lưu trữ -->
    <div class="chua-co-note">
      <strong>{{ vi ? "Bảo vệ 4 lớp & hạn mức lưu trữ:" : "4-layer privacy & storage quotas:" }}</strong>
      {{
        vi
          ? "Tự chặn trình quản lý mật khẩu, cửa sổ ẩn danh/ngân hàng, ô mật khẩu, và tẩy bí mật/PII trước khi mã hoá AES-256-GCM (không tạo FTS5 chữ rõ). Tự tạm dừng khi chơi game; giữ tối đa 7 ngày hoặc 20 000 bản ghi / 50 MB. Bấm Thu hồi sẽ dừng ngay và xoá sạch dữ liệu ở mức byte."
          : "Blocks password managers, private/banking windows, password fields, and scrubs secrets/PII before AES-256-GCM encryption (no plaintext FTS5). Auto-pauses in game mode; keeps up to 7 days or 20,000 rows / 50 MB. Revoking immediately stops capture and byte-level purges all stored records."
      }}
    </div>

    <!-- Thống kê dung lượng đang dùng -->
    <div class="thong-ke" data-testid="u20-storage-stats">
      <div class="thong-ke-hang">
        <span>
          {{ vi ? "Bản ghi đã mã hoá:" : "Encrypted records:" }}
          <strong>{{ typeof consent.rows === "number" ? consent.rows.toLocaleString() : "—" }}</strong>
          / {{ MAX_ROWS_QUOTA.toLocaleString() }}
        </span>
        <span>
          {{ vi ? "Dung lượng:" : "Storage:" }}
          <strong>{{ dungLuongHienTai }}</strong> / 50 MB
        </span>
      </div>
      <div class="thanh-han-muc" aria-hidden="true">
        <div class="thanh-han-muc-fill" :style="{ width: tiLeDungLuong + '%' }" />
      </div>
      <div v-if="typeof consent.lastPurgedRows === 'number'" class="da-xoa-note" data-testid="u20-purged-notice">
        {{
          vi
            ? `Đã xoá sạch ${consent.lastPurgedRows} bản ghi ở mức byte.`
            : `Byte-level purged ${consent.lastPurgedRows} record(s).`
        }}
      </div>
      <div v-if="consent.diskWarning" class="canh-bao-dia" role="alert" data-testid="u20-disk-warning">
        ⚠️
        {{
          vi
            ? `Cảnh báo ghi đĩa: ${consent.diskWarning}`
            : `Disk write warning: ${consent.diskWarning}`
        }}
      </div>
    </div>

    <div class="hang-nut">
      <button v-if="!consent.granted" class="btn btn-primary" data-testid="u20-grant-btn" @click="bat">
        ✅ {{ vi ? "Cho phép quan sát" : "Allow observation" }}
      </button>
      <button v-else class="btn btn-danger" data-testid="u20-revoke-btn" @click="tat">
        ⛔ {{ vi ? "Thu hồi & xoá sạch ngay" : "Revoke & purge now" }}
      </button>
      <button
        class="btn btn-secondary"
        data-testid="u20-purge-btn"
        :disabled="!coDuLieuDeXoa"
        @click="xoaLichSu"
      >
        🧹 {{ vi ? "Xoá toàn bộ lịch sử quan sát ngay" : "Purge all observation history now" }}
      </button>
      <span v-if="thoiDiem" class="thoi-diem">
        {{ vi ? "Cập nhật:" : "Updated:" }} {{ thoiDiem }}
      </span>
    </div>

    <!-- Chỉ báo trạng thái chạy thực tế (trung thực 100% theo lõi) -->
    <div
      class="dang-ghi"
      :class="{ on: consent.active, paused: dangTamDungGame }"
      data-testid="u20-live-indicator"
    >
      <span class="cham" />
      <template v-if="consent.active">
        {{ vi ? "Đang ghi (chỉ chữ UIA cục bộ)" : "Recording (local text-only UIA)" }}
      </template>
      <template v-else-if="dangTamDungGame">
        {{
          vi
            ? "Đang tạm dừng (chế độ game / máy bận — 0 lời gọi UIA)"
            : "Paused (game mode / busy — 0 UIA calls)"
        }}
      </template>
      <template v-else>
        {{ vi ? "Không có gì đang được ghi" : "Nothing is being recorded" }}
      </template>
    </div>
  </div>
</template>

<style scoped>
.consent-panel {
  padding: var(--space-lg, 20px);
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.tieu-de {
  display: flex;
  align-items: center;
  gap: 10px;
}
.tieu-de h3 {
  margin: 0;
  font-size: 15px;
}
.trang-thai {
  margin-left: auto;
  padding: 2px 10px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 700;
  letter-spacing: 0.04em;
  border: 1px solid var(--border-default);
}
.trang-thai.bat {
  color: var(--accent, #6ea8fe);
  border-color: var(--accent, #6ea8fe);
}
.trang-thai.tat {
  color: var(--text-secondary);
}
.mo-ta {
  margin: 0;
  color: var(--text-secondary);
  font-size: 13px;
  line-height: 1.6;
}
.chua-co-note {
  padding: 12px 14px;
  border-radius: 10px;
  border: 1px solid var(--border-default);
  background: var(--bg-tertiary);
  color: var(--text-secondary);
  font-size: 12.5px;
  line-height: 1.6;
}
.chua-co-note strong {
  color: var(--text-primary);
}
.thong-ke {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 10px 12px;
  border-radius: 8px;
  border: 1px solid var(--border-default);
  background: var(--bg-secondary, rgba(255, 255, 255, 0.02));
  font-size: 12px;
  color: var(--text-secondary);
}
.thong-ke-hang {
  display: flex;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}
.thong-ke strong {
  color: var(--text-primary);
}
.thanh-han-muc {
  height: 5px;
  border-radius: 999px;
  background: rgba(148, 163, 184, 0.2);
  overflow: hidden;
}
.thanh-han-muc-fill {
  height: 100%;
  background: var(--accent, #6ea8fe);
  transition: width 0.2s ease;
}
.da-xoa-note {
  font-size: 11.5px;
  color: #4ade80;
}
.canh-bao-dia {
  font-size: 11.5px;
  color: #fbbf24;
  padding: 8px 10px;
  border-radius: 6px;
  border: 1px solid rgba(251, 191, 36, 0.4);
  background: rgba(251, 191, 36, 0.1);
  line-height: 1.5;
}
.hang-nut {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}
.thoi-diem {
  color: var(--text-secondary);
  font-size: 11px;
}
.dang-ghi {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  font-size: 12px;
  color: var(--text-secondary);
}
.dang-ghi .cham {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--text-secondary);
  opacity: 0.5;
}
.dang-ghi.on {
  color: #fca5a5;
  font-weight: 600;
}
.dang-ghi.on .cham {
  background: #ef4444;
  opacity: 1;
  box-shadow: 0 0 6px #ef4444;
}
.dang-ghi.paused {
  color: #fcd34d;
}
.dang-ghi.paused .cham {
  background: #f59e0b;
  opacity: 1;
}
</style>
