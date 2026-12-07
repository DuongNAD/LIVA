<script setup lang="ts">
import { useI18n } from "../../../composables/useI18n";

const props = defineProps<{
  currentLang: string;
  totalMemories: number;
  isConsolidating: boolean;
  isRefreshing: boolean;
  isRestarting: boolean;
  isRestartArmed: boolean;
  recentMemories: number;
  restartError: string;
}>();

defineEmits<{
  consolidate: [];
  refresh: [];
  restart: [];
}>();

const { t } = useI18n(() => props.currentLang);
</script>

<template>
  <div class="memory-header">
    <div class="page-header">
      <div class="header-row">
        <div>
          <h1 class="section-title">🧠 {{ t("mem_hdr_title") }}</h1>
          <p class="page-desc">
            {{ t("mem_hdr_desc", { count: totalMemories }) }}
          </p>
        </div>
        <div class="header-actions">
          <button class="btn btn-secondary btn-sm" :disabled="isConsolidating" @click="$emit('consolidate')">
            <span v-if="isConsolidating" class="spinner"></span>
            <span v-else>⚡ {{ t("mem_hdr_validate_projections") }}</span>
          </button>
          <button class="btn btn-secondary btn-sm" :disabled="isRefreshing" @click="$emit('refresh')">
            <span v-if="isRefreshing" class="spinner"></span>
            <span v-else>🔄 {{ t("mem_hdr_refresh") }}</span>
          </button>
          <button
            class="btn btn-secondary restart-btn"
            :class="{ arming: isRestartArmed }"
            :disabled="isRestarting"
            @click="$emit('restart')"
          >
            <span v-if="isRestarting">⏳ {{ t("mem_hdr_restarting") }}</span>
            <span v-else-if="isRestartArmed">⚠️ {{ t("mem_hdr_restart_confirm") }}</span>
            <span v-else>♻️ {{ t("mem_hdr_restart_btn") }}</span>
          </button>
        </div>
      </div>
    </div>

    <div v-if="recentMemories > 0" class="vua-nho-banner">
      🧠
      <strong>{{ t("mem_hdr_recent_banner", { count: recentMemories }) }}</strong>
      <span class="vua-nho-hint">
        {{ t("mem_hdr_recent_hint") }}
      </span>
    </div>
    <div v-if="restartError" class="vua-nho-banner loi">⚠️ {{ restartError }}</div>
  </div>
</template>

<style scoped>
.memory-header { display: flex; flex-direction: column; gap: 1rem; }
.page-header { border-bottom: 1px solid var(--border-default); padding-bottom: 1rem; }
.header-row { display: flex; justify-content: space-between; align-items: center; gap: 1rem; }
.header-actions { display: flex; gap: 0.5rem; align-items: center; flex-wrap: wrap; justify-content: flex-end; }
.section-title { font-size: 1.75rem; font-weight: 700; background: linear-gradient(135deg, #a855f7 0%, #3b82f6 100%); -webkit-background-clip: text; background-clip: text; -webkit-text-fill-color: transparent; margin-bottom: 0.25rem; }
.page-desc { font-size: 0.875rem; color: var(--text-secondary); }
.spinner { display: inline-block; width: 1rem; height: 1rem; border: 2px solid rgba(255, 255, 255, 0.3); border-radius: 50%; border-top-color: #fff; animation: spin 1s ease-in-out infinite; }
@keyframes spin { to { transform: rotate(360deg); } }
.btn { display: inline-flex; align-items: center; justify-content: center; gap: 0.5rem; padding: 0.5rem 1rem; border-radius: var(--radius-md); font-weight: 600; font-size: 0.875rem; cursor: pointer; transition: all var(--transition-fast); border: 1px solid transparent; }
.btn:disabled { opacity: 0.5; cursor: not-allowed; }
.btn-secondary { background: var(--bg-tertiary); color: var(--text-primary); border-color: var(--border-default); }
.btn-secondary:hover:not(:disabled) { background: var(--bg-hover); border-color: var(--text-muted); }
.btn-sm { padding: 0.4rem 0.75rem; font-size: 0.75rem; }
.restart-btn.arming { border-color: #f59e0b; color: #f59e0b; background: rgba(245, 158, 11, 0.09); }
.vua-nho-banner { display: flex; align-items: center; gap: 0.65rem; padding: 0.75rem 1rem; border: 1px solid rgba(16, 185, 129, 0.35); border-radius: var(--radius-md); background: rgba(16, 185, 129, 0.08); color: var(--text-primary); }
.vua-nho-banner.loi { border-color: rgba(239, 68, 68, 0.4); background: rgba(239, 68, 68, 0.08); }
.vua-nho-hint { color: var(--text-secondary); font-size: 0.8rem; }
</style>
