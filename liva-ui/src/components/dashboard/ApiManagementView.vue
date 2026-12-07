<script setup lang="ts">
/**
 * ApiManagementView.vue — honest status of external integrations (K34 / BL-16).
 * Core does not yet read integration config keys or Stronghold secrets from this view,
 * so inputs and saving are disabled until wired to core readers.
 */
import { computed, onActivated, onMounted, ref } from "vue";
import { useGateway } from "../../composables/useGateway";
import { useI18n } from "../../composables/useI18n";
import { detectPlatform } from "../../platform";

const gateway = useGateway();
const { t } = useI18n();
const platform = detectPlatform();

const secretPresence = ref<Record<string, boolean>>({});
const configuredSecretCount = computed(
  () => Object.values(secretPresence.value).filter(Boolean).length,
);

const SECRET_KEYS = [
  "ai/cloud_api_key",
  "search/tavily_api_key",
  "weather/api_key",
  "telegram/bot_token",
  "zalo/access_token",
  "zalo/app_secret",
  "email/password",
  "google/client_secret",
] as const;

interface IntegrationSlot {
  id: string;
  titleKey: string;
  descKey: string;
}

const coreIntegrations: readonly IntegrationSlot[] = [
  { id: "cloud-ai", titleKey: "api_cloud_ai_title", descKey: "api_cloud_ai_desc" },
  { id: "whisper-cloud", titleKey: "api_whisper_title", descKey: "api_whisper_desc" },
  { id: "tavily", titleKey: "api_tavily_title", descKey: "api_tavily_desc" },
  { id: "weather", titleKey: "api_weather_title", descKey: "api_weather_desc" },
];

const accountIntegrations: readonly IntegrationSlot[] = [
  { id: "telegram", titleKey: "api_telegram_title", descKey: "api_telegram_desc" },
  { id: "zalo", titleKey: "api_zalo_title", descKey: "api_zalo_desc" },
  { id: "email", titleKey: "api_email_title", descKey: "api_email_desc" },
  { id: "google", titleKey: "api_google_title", descKey: "api_google_desc" },
];

const loadSecretPresence = async () => {
  const pairs = await Promise.all(
    SECRET_KEYS.map(async (key) => [key, await platform.hasVaultSecret(key)] as const),
  );
  secretPresence.value = Object.fromEntries(pairs);
};

onMounted(() => {
  if (!gateway.isConnected.value) gateway.init();
  void loadSecretPresence();
});

onActivated(() => {
  void loadSecretPresence();
});
</script>

<template>
  <div class="api-view animate-fadeIn">
    <div class="page-header">
      <h1 class="section-title">🔌 {{ t("api_title") }}</h1>
      <p class="page-desc">
        {{ t("api_desc", { count: configuredSecretCount, total: SECRET_KEYS.length }) }}
      </p>
    </div>

    <div class="honesty-banner" data-testid="api-not-wired-banner" role="note">
      {{ t("api_not_wired_banner") }}
    </div>

    <div class="tab-content animate-fadeIn">
      <div class="grid-2 mt-4">
        <div class="col-section">
          <h2 class="column-title">🧠 {{ t("api_col_core") }}</h2>
          <div class="flex flex-col gap-4">
            <div
              v-for="item in coreIntegrations"
              :key="item.id"
              class="card section integration-card inactive"
              :data-testid="`integration-card-${item.id}`"
            >
              <label class="toggle-label mb-2" :for="`toggle-${item.id}`">
                <input
                  :id="`toggle-${item.id}`"
                  type="checkbox"
                  class="form-checkbox h-5 w-5"
                  disabled
                  aria-disabled="true"
                />
                <div class="flex flex-col">
                  <div class="card-heading">
                    <span class="section-subtitle mb-0">{{ t(item.titleKey) }}</span>
                    <span class="badge-not-active">{{ t("not_active_badge") }}</span>
                  </div>
                  <span class="card-desc">{{ t(item.descKey) }}</span>
                </div>
              </label>
            </div>
          </div>
        </div>

        <div class="col-section">
          <h2 class="column-title">💬 {{ t("api_col_integrations") }}</h2>
          <div class="flex flex-col gap-4">
            <div
              v-for="item in accountIntegrations"
              :key="item.id"
              class="card section integration-card inactive"
              :data-testid="`integration-card-${item.id}`"
            >
              <label class="toggle-label mb-2" :for="`toggle-${item.id}`">
                <input
                  :id="`toggle-${item.id}`"
                  type="checkbox"
                  class="form-checkbox h-5 w-5"
                  disabled
                  aria-disabled="true"
                />
                <div class="flex flex-col">
                  <div class="card-heading">
                    <span class="section-subtitle mb-0">{{ t(item.titleKey) }}</span>
                    <span class="badge-not-active">{{ t("not_active_badge") }}</span>
                  </div>
                  <span class="card-desc">{{ t(item.descKey) }}</span>
                </div>
              </label>
            </div>
          </div>
        </div>
      </div>

      <div class="actions mt-6">
        <button
          type="button"
          class="btn btn-primary"
          data-testid="api-save-btn"
          disabled
          aria-disabled="true"
        >
          {{ t("api_save_disabled") }}
        </button>
        <span class="hint font-medium" data-testid="api-save-hint">
          {{ t("api_save_not_active_hint") }}
        </span>
      </div>
    </div>
  </div>
</template>

<style scoped>
.api-view { padding: var(--space-lg); height: 100%; overflow-y: auto; }
.page-header { margin-bottom: var(--space-md); }
.page-desc { color: var(--text-secondary); font-size: 13px; margin-top: 4px; }
.honesty-banner {
  padding: 12px 14px;
  border-radius: var(--radius-md);
  background: rgba(217, 119, 6, 0.08);
  border: 1px solid rgba(217, 119, 6, 0.35);
  border-left: 3px solid #d97706;
  color: var(--text-primary);
  font-size: 13px;
  line-height: 1.5;
  margin-bottom: var(--space-md);
}
.section { margin-bottom: var(--space-md); }
.section-subtitle { margin-bottom: 2px; font-weight: 700; color: var(--text-primary); font-size: 13px; }
.card-heading { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
.card-desc { font-size: 12px; color: var(--text-secondary); margin-top: 4px; line-height: 1.45; }
.badge-not-active {
  display: inline-block;
  padding: 2px 8px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 600;
  background: rgba(148, 163, 184, 0.16);
  color: var(--text-secondary);
  border: 1px solid var(--border-default);
}

.col-section {
  display: flex;
  flex-direction: column;
  gap: var(--space-md);
}

.column-title {
  font-size: 13px;
  font-weight: 800;
  text-transform: uppercase;
  color: var(--accent-start);
  letter-spacing: 0.5px;
  margin-bottom: var(--space-sm);
  border-left: 3px solid var(--accent-start);
  padding-left: 8px;
}

.integration-card {
  border: 1px solid var(--border-default);
  background: var(--bg-secondary);
  border-radius: var(--radius-md);
}
.integration-card.inactive {
  opacity: 0.78;
}
.toggle-label { display: flex; align-items: flex-start; gap: 12px; cursor: not-allowed; }
.form-checkbox {
  width: 18px;
  height: 18px;
  margin-top: 2px;
  accent-color: var(--accent-start);
  cursor: not-allowed;
}

.grid-2 { display: grid; grid-template-columns: repeat(2, 1fr); gap: var(--space-md); }
.actions { display: flex; gap: 10px; align-items: center; flex-wrap: wrap; }
.actions button:disabled { opacity: 0.55; cursor: not-allowed; }
.hint { font-size: 13px; color: var(--text-secondary); }

@media (max-width: 1024px) { .grid-2 { grid-template-columns: 1fr; } }
</style>
