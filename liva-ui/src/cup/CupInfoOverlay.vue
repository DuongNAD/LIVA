<script setup lang="ts">
/**
 * CupInfoOverlay.vue — Trang thông tin nhỏ cho Cốc Lyra (D27)
 * ============================================================
 * Hiển thị IP máy chủ LIVA, địa chỉ trang Cốc cục bộ, trạng thái ghép đôi,
 * trạng thái kết nối và phiên bản (ứng dụng + Body Link). Tuyệt đối không
 * hiển thị mã ghép đôi hay token phiên.
 */
import type { CupInfoSnapshot } from './cupInfoPanel';
import { useI18n } from './cupI18n';

defineProps<{
  info: CupInfoSnapshot;
}>();

const emit = defineEmits<{
  close: [];
}>();

const { t } = useI18n();
</script>

<template>
  <div
    class="cup-info-backdrop"
    data-testid="cup-info-overlay"
    role="dialog"
    aria-modal="true"
    :aria-label="t('a11y_cup_info_dialog')"
    @click.self="emit('close')"
  >
    <section class="cup-info-card" data-testid="cup-info-card">
      <header class="cup-info-header">
        <div class="cup-info-title-group">
          <span class="cup-info-eyebrow">{{ t('cup_info_eyebrow') }}</span>
          <h2 class="cup-info-title">{{ t('cup_info_title') }}</h2>
        </div>
        <button
          type="button"
          class="cup-info-close"
          data-testid="cup-info-close"
          :aria-label="t('a11y_cup_info_close')"
          @click="emit('close')"
        >
          ✕
        </button>
      </header>

      <dl class="cup-info-list">
        <div class="cup-info-row">
          <dt class="cup-info-label">{{ t('cup_info_server_ip') }}</dt>
          <dd class="cup-info-value cup-info-mono" data-testid="cup-info-server-ip">
            {{ info.serverEndpoint }}
          </dd>
        </div>

        <div class="cup-info-row">
          <dt class="cup-info-label">{{ t('cup_info_cup_address') }}</dt>
          <dd class="cup-info-value cup-info-mono" data-testid="cup-info-cup-address">
            {{ info.cupAddress }}
          </dd>
        </div>

        <div class="cup-info-row">
          <dt class="cup-info-label">{{ t('cup_info_pairing') }}</dt>
          <dd class="cup-info-value" data-testid="cup-info-pairing">
            <span class="cup-info-badge" :class="info.paired ? 'cup-info-badge--ok' : 'cup-info-badge--warn'">
              {{ info.pairingLabel }}
            </span>
          </dd>
        </div>

        <div class="cup-info-row">
          <dt class="cup-info-label">{{ t('cup_info_connection') }}</dt>
          <dd class="cup-info-value" data-testid="cup-info-connection">
            {{ info.connectionLabel }}
          </dd>
        </div>

        <div v-if="info.serverFingerprintShort" class="cup-info-row">
          <dt class="cup-info-label">{{ t('cup_info_fingerprint') }}</dt>
          <dd class="cup-info-value cup-info-mono" data-testid="cup-info-fingerprint">
            {{ info.serverFingerprintShort }}
          </dd>
        </div>

        <div class="cup-info-row">
          <dt class="cup-info-label">{{ t('cup_info_version') }}</dt>
          <dd class="cup-info-value cup-info-mono" data-testid="cup-info-version">
            v{{ info.appVersion }} · {{ info.protocolVersion }}
          </dd>
        </div>
      </dl>

      <p class="cup-info-hint" data-testid="cup-info-hint">
        {{ t('cup_info_hint') }}
      </p>
    </section>
  </div>
</template>

<style scoped>
.cup-info-backdrop {
  position: absolute;
  inset: 0;
  display: flex;
  align-items: flex-start;
  justify-content: center;
  padding: 68px 16px 24px;
  background: rgba(2, 6, 23, 0.72);
  backdrop-filter: blur(8px);
  z-index: 25;
}

.cup-info-card {
  width: min(100%, 340px);
  border-radius: 18px;
  padding: 16px 18px 14px;
  background: rgba(15, 23, 42, 0.94);
  border: 1px solid rgba(148, 163, 184, 0.28);
  box-shadow: 0 18px 42px rgba(0, 0, 0, 0.6);
  color: #f8fafc;
}

.cup-info-header {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
  margin-bottom: 14px;
}

.cup-info-title-group {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.cup-info-eyebrow {
  font-size: 10px;
  font-weight: 600;
  letter-spacing: 0.14em;
  color: #38bdf8;
}

.cup-info-title {
  margin: 0;
  font-size: 16px;
  font-weight: 600;
  color: #f8fafc;
}

.cup-info-close {
  width: 28px;
  height: 28px;
  border-radius: 999px;
  border: 1px solid rgba(148, 163, 184, 0.3);
  background: rgba(30, 41, 59, 0.85);
  color: #e2e8f0;
  font-size: 13px;
  cursor: pointer;
  display: inline-flex;
  align-items: center;
  justify-content: center;
}

.cup-info-list {
  margin: 0;
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.cup-info-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding-bottom: 8px;
  border-bottom: 1px solid rgba(148, 163, 184, 0.12);
}

.cup-info-row:last-child {
  border-bottom: none;
  padding-bottom: 0;
}

.cup-info-label {
  font-size: 12px;
  color: rgba(148, 163, 184, 0.92);
  flex-shrink: 0;
}

.cup-info-value {
  margin: 0;
  font-size: 12.5px;
  font-weight: 500;
  color: #f1f5f9;
  text-align: right;
  word-break: break-word;
}

.cup-info-mono {
  font-family: ui-monospace, 'Cascadia Mono', 'SFMono-Regular', monospace;
  font-size: 12px;
}

.cup-info-badge {
  display: inline-flex;
  align-items: center;
  padding: 2px 9px;
  border-radius: 999px;
  font-size: 11.5px;
  font-weight: 600;
}

.cup-info-badge--ok {
  background: rgba(16, 185, 129, 0.2);
  color: #6ee7b7;
  border: 1px solid rgba(52, 211, 153, 0.45);
}

.cup-info-badge--warn {
  background: rgba(245, 158, 11, 0.18);
  color: #fcd34d;
  border: 1px solid rgba(251, 191, 36, 0.4);
}

.cup-info-hint {
  margin: 12px 0 0;
  padding-top: 10px;
  border-top: 1px solid rgba(148, 163, 184, 0.14);
  font-size: 11px;
  line-height: 1.45;
  color: rgba(148, 163, 184, 0.85);
}
</style>
