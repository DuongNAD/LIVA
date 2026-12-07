<script lang="ts">
export interface PrivacyNetworkItem {
  id: string;
  nameKey: string;
  targetKey: string;
  defaultStatus: 'off' | 'on_demand' | 'local_only';
  statusKey: string;
  dataKey: string;
  /** Các tên miền ngoài đã được đối chiếu trong mã nguồn / manifest (phục vụ kiểm tự động R6-9). */
  coveredHosts: readonly string[];
}

export const PRIVACY_NETWORK_ITEMS: readonly PrivacyNetworkItem[] = [
  {
    id: 'model-download',
    nameKey: 'priv_net_models_name',
    targetKey: 'priv_net_models_target',
    defaultStatus: 'on_demand',
    statusKey: 'priv_status_on_demand',
    dataKey: 'priv_net_models_data',
    coveredHosts: ['huggingface.co', 'github.com', 'raw.githubusercontent.com'],
  },
  {
    id: 'weather',
    nameKey: 'priv_net_weather_name',
    targetKey: 'priv_net_weather_target',
    defaultStatus: 'on_demand',
    statusKey: 'priv_status_on_demand',
    dataKey: 'priv_net_weather_data',
    coveredHosts: ['geocoding-api.open-meteo.com', 'api.open-meteo.com'],
  },
  {
    id: 'ip-geolocation',
    nameKey: 'priv_net_geo_name',
    targetKey: 'priv_net_geo_target',
    defaultStatus: 'off',
    statusKey: 'priv_status_off',
    dataKey: 'priv_net_geo_data',
    coveredHosts: ['ipwho.is'],
  },
  {
    id: 'telegram',
    nameKey: 'priv_net_telegram_name',
    targetKey: 'priv_net_telegram_target',
    defaultStatus: 'off',
    statusKey: 'priv_status_off',
    dataKey: 'priv_net_telegram_data',
    coveredHosts: ['api.telegram.org'],
  },
  {
    id: 'external-mcp',
    nameKey: 'priv_net_mcp_name',
    targetKey: 'priv_net_mcp_target',
    defaultStatus: 'off',
    statusKey: 'priv_status_off',
    dataKey: 'priv_net_mcp_data',
    coveredHosts: [],
  },
  {
    id: 'openai-api',
    nameKey: 'priv_net_openai_name',
    targetKey: 'priv_net_openai_target',
    defaultStatus: 'off',
    statusKey: 'priv_status_off',
    dataKey: 'priv_net_openai_data',
    coveredHosts: [],
  },
  {
    id: 'body-link-cup',
    nameKey: 'priv_net_cup_name',
    targetKey: 'priv_net_cup_target',
    defaultStatus: 'off',
    statusKey: 'priv_status_off',
    dataKey: 'priv_net_cup_data',
    coveredHosts: [],
  },
  {
    id: 'messenger-cdp',
    nameKey: 'priv_net_messenger_name',
    targetKey: 'priv_net_messenger_target',
    defaultStatus: 'off',
    statusKey: 'priv_status_off',
    dataKey: 'priv_net_messenger_data',
    coveredHosts: ['www.messenger.com'],
  },
  {
    id: 'cloud-api-vault',
    nameKey: 'priv_net_cloud_name',
    targetKey: 'priv_net_cloud_target',
    defaultStatus: 'local_only',
    statusKey: 'priv_status_local_only',
    dataKey: 'priv_net_cloud_data',
    coveredHosts: [],
  },
];

export const PRIVACY_STORAGE_KEYS = [
  { id: 'sqlite-db', titleKey: 'priv_store_db_title', pathKey: 'priv_store_db_path', descKey: 'priv_store_db_desc' },
  { id: 'stronghold-vault', titleKey: 'priv_store_vault_title', pathKey: 'priv_store_vault_path', descKey: 'priv_store_vault_desc' },
  { id: 'obsidian-vault', titleKey: 'priv_store_obsidian_title', pathKey: 'priv_store_obsidian_path', descKey: 'priv_store_obsidian_desc' },
  { id: 'config-consent-models', titleKey: 'priv_store_cfg_title', pathKey: 'priv_store_cfg_path', descKey: 'priv_store_cfg_desc' },
] as const;

export const PRIVACY_DELETE_KEYS = [
  { id: 'wipe-memory', titleKey: 'priv_del_subject_title', descKey: 'priv_del_subject_desc' },
  { id: 'delete-fact', titleKey: 'priv_del_fact_title', descKey: 'priv_del_fact_desc' },
  { id: 'revoke-consent', titleKey: 'priv_del_consent_title', descKey: 'priv_del_consent_desc' },
  { id: 'delete-vault', titleKey: 'priv_del_vault_title', descKey: 'priv_del_vault_desc' },
  { id: 'manual-uninstall', titleKey: 'priv_del_manual_title', descKey: 'priv_del_manual_desc' },
] as const;
</script>

<script setup lang="ts">
import { useI18n } from '../composables/useI18n';

const { t } = useI18n();

const badgeClassFor = (status: PrivacyNetworkItem['defaultStatus']): string => {
  if (status === 'off') return 'priv-badge priv-badge-off';
  if (status === 'on_demand') return 'priv-badge priv-badge-demand';
  return 'priv-badge priv-badge-local';
};
</script>

<template>
  <section
    class="card settings-section privacy-notice-panel animate-fadeIn"
    data-testid="privacy-notice-panel"
    aria-labelledby="privacy-notice-heading"
  >
    <div class="priv-header">
      <h2 id="privacy-notice-heading" class="section-subtitle mb-1">
        {{ t('priv_title') }}
      </h2>
      <p class="priv-subtitle">{{ t('priv_subtitle') }}</p>
    </div>

    <div class="priv-highlight-box" data-testid="privacy-no-telemetry">
      <p class="priv-highlight-text">{{ t('priv_no_telemetry_updater') }}</p>
      <p class="priv-disclaimer">{{ t('priv_disclaimer') }}</p>
    </div>

    <!-- 1. Mọi đường ra mạng & cổng mạng -->
    <div class="priv-block" data-testid="privacy-network-section">
      <h3 class="priv-block-title">{{ t('priv_net_heading') }}</h3>
      <p class="priv-block-desc">{{ t('priv_net_intro') }}</p>

      <div class="priv-table-wrap">
        <table class="priv-table">
          <thead>
            <tr>
              <th scope="col">{{ t('priv_col_feature') }}</th>
              <th scope="col">{{ t('priv_col_target') }}</th>
              <th scope="col">{{ t('priv_col_default') }}</th>
              <th scope="col">{{ t('priv_col_data') }}</th>
            </tr>
          </thead>
          <tbody>
            <tr
              v-for="item in PRIVACY_NETWORK_ITEMS"
              :key="item.id"
              :data-testid="`privacy-net-${item.id}`"
            >
              <td class="priv-cell-name">{{ t(item.nameKey) }}</td>
              <td class="priv-cell-target"><code>{{ t(item.targetKey) }}</code></td>
              <td>
                <span :class="badgeClassFor(item.defaultStatus)">
                  {{ t(item.statusKey) }}
                </span>
              </td>
              <td class="priv-cell-data">{{ t(item.dataKey) }}</td>
            </tr>
          </tbody>
        </table>
      </div>
      <p class="priv-footnote">{{ t('priv_net_loopback_note') }}</p>
    </div>

    <!-- 2. Dữ liệu được lưu ở đâu -->
    <div class="priv-block" data-testid="privacy-storage-section">
      <h3 class="priv-block-title">{{ t('priv_store_heading') }}</h3>
      <ul class="priv-list">
        <li
          v-for="item in PRIVACY_STORAGE_KEYS"
          :key="item.id"
          class="priv-list-item"
          :data-testid="`privacy-store-${item.id}`"
        >
          <div class="priv-item-head">
            <strong class="priv-item-title">{{ t(item.titleKey) }}</strong>
            <code class="priv-item-path">{{ t(item.pathKey) }}</code>
          </div>
          <p class="priv-item-desc">{{ t(item.descKey) }}</p>
        </li>
      </ul>
    </div>

    <!-- 3. Cách xoá dữ liệu -->
    <div class="priv-block" data-testid="privacy-delete-section">
      <h3 class="priv-block-title">{{ t('priv_del_heading') }}</h3>
      <ul class="priv-list">
        <li
          v-for="item in PRIVACY_DELETE_KEYS"
          :key="item.id"
          class="priv-list-item"
          :data-testid="`privacy-del-${item.id}`"
        >
          <strong class="priv-item-title">{{ t(item.titleKey) }}</strong>
          <p class="priv-item-desc">{{ t(item.descKey) }}</p>
        </li>
      </ul>
    </div>
  </section>
</template>

<style scoped>
.privacy-notice-panel {
  display: flex;
  flex-direction: column;
  gap: 1.25rem;
}

.priv-header {
  display: flex;
  flex-direction: column;
  gap: 0.25rem;
}

.priv-subtitle {
  margin: 0;
  font-size: 0.85rem;
  color: var(--text-muted, #94a3b8);
  line-height: 1.45;
}

.priv-highlight-box {
  padding: 0.85rem 1rem;
  border-radius: 10px;
  background: rgba(56, 189, 248, 0.08);
  border: 1px solid rgba(56, 189, 248, 0.22);
  display: flex;
  flex-direction: column;
  gap: 0.4rem;
}

.priv-highlight-text {
  margin: 0;
  font-size: 0.85rem;
  font-weight: 500;
  color: var(--text-primary, #f1f5f9);
  line-height: 1.5;
}

.priv-disclaimer {
  margin: 0;
  font-size: 0.78rem;
  color: var(--text-muted, #94a3b8);
  line-height: 1.45;
}

.priv-block {
  display: flex;
  flex-direction: column;
  gap: 0.65rem;
}

.priv-block-title {
  margin: 0;
  font-size: 0.95rem;
  font-weight: 600;
  color: var(--text-primary, #f1f5f9);
}

.priv-block-desc,
.priv-footnote {
  margin: 0;
  font-size: 0.8rem;
  color: var(--text-muted, #94a3b8);
  line-height: 1.45;
}

.priv-table-wrap {
  overflow-x: auto;
  border-radius: 8px;
  border: 1px solid rgba(255, 255, 255, 0.08);
}

.priv-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 0.8rem;
  text-align: left;
}

.priv-table th,
.priv-table td {
  padding: 0.6rem 0.75rem;
  border-bottom: 1px solid rgba(255, 255, 255, 0.06);
  vertical-align: top;
}

.priv-table th {
  font-weight: 600;
  color: var(--text-muted, #cbd5e1);
  background: rgba(15, 23, 42, 0.45);
  white-space: nowrap;
}

.priv-table tbody tr:last-child td {
  border-bottom: none;
}

.priv-cell-name {
  font-weight: 600;
  color: var(--text-primary, #f1f5f9);
  min-width: 135px;
}

.priv-cell-target code,
.priv-item-path {
  font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
  font-size: 0.75rem;
  color: #93c5fd;
  background: rgba(15, 23, 42, 0.55);
  padding: 0.1rem 0.35rem;
  border-radius: 4px;
  word-break: break-word;
}

.priv-cell-data {
  color: var(--text-muted, #cbd5e1);
  line-height: 1.45;
}

.priv-badge {
  display: inline-block;
  padding: 0.15rem 0.5rem;
  border-radius: 999px;
  font-size: 0.72rem;
  font-weight: 600;
  white-space: nowrap;
}

.priv-badge-off {
  background: rgba(34, 197, 94, 0.14);
  color: #86efac;
  border: 1px solid rgba(34, 197, 94, 0.28);
}

.priv-badge-demand {
  background: rgba(250, 204, 21, 0.14);
  color: #fde047;
  border: 1px solid rgba(250, 204, 21, 0.28);
}

.priv-badge-local {
  background: rgba(148, 163, 184, 0.16);
  color: #cbd5e1;
  border: 1px solid rgba(148, 163, 184, 0.28);
}

.priv-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 0.6rem;
}

.priv-list-item {
  padding: 0.7rem 0.85rem;
  border-radius: 8px;
  background: rgba(15, 23, 42, 0.38);
  border: 1px solid rgba(255, 255, 255, 0.06);
  display: flex;
  flex-direction: column;
  gap: 0.3rem;
}

.priv-item-head {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 0.45rem;
}

.priv-item-title {
  font-size: 0.84rem;
  color: var(--text-primary, #f1f5f9);
}

.priv-item-desc {
  margin: 0;
  font-size: 0.8rem;
  color: var(--text-muted, #cbd5e1);
  line-height: 1.45;
}
</style>
