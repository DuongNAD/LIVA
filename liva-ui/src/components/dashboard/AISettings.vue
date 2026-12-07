<script setup lang="ts">
/**
 * AISettings.vue — AI Provider & Model Configuration
 * =====================================================
 * Switch between Local (GGUF) and Cloud (API) providers.
 * Configure model parameters, API keys, temperatures.
 * Dynamic UI: disables VRM-only features when FBX model is active.
 */
import { ref, computed, onMounted, watch } from "vue";
import type { ModelFormat } from "../../composables/use3DModel";
import type { AIProvider, LivaConfig } from "liva-common";
import { useGateway } from "../../composables/useGateway";
import { useI18n } from "../../composables/useI18n";
import { useToast } from "../../composables/useToast";
import { logger } from "../../utils/logger";

// Props from parent (DashboardApp passes currentModelFormat)
const props = defineProps<{
  currentModelFormat?: ModelFormat;
}>();

// Computed: is current model FBX? (disables VRM-only features)
const isFBX = computed(() => props.currentModelFormat === 'fbx');

// AI Provider — Cloud API is disabled until core supports a cloud chat client (K34 / BL-17)
const provider = ref<AIProvider>('local');
const legacyCloudConfigured = ref(false);

// Local Settings
const localModelsDir = ref('E:\\AI_Models');
const routerModel = ref('gemma-4-E4B-it-qat-UD-Q4_K_XL.gguf');
const expertModel = ref('gemma-4-12B-it-qat-UD-Q4_K_XL.gguf');
const mmprojModel = ref('');

// Parameters (displayed read-only — not yet read from liva-config.json by core)
const temperature = ref(0.3);
const maxTokens = ref(2048);
const topP = ref(0.9);

// State
const isSaving = ref(false);
const saveMessage = ref('');

// Toggle provider (Cloud API disabled in K34 / BL-17)
const toggleProvider = (p: AIProvider) => {
  if (p !== 'local') return;
  provider.value = 'local';
};

// Open file picker for local models
type PickerTarget = 'router' | 'expert' | 'mmproj';
let currentPickerTarget: PickerTarget = 'router';
const fileInputRef = ref<HTMLInputElement | null>(null);

const resolveRelativeToModelsDir = (fullPath: string, modelsDir: string): string | null => {
  const normDir = modelsDir.trim().replace(/\\/g, '/').replace(/\/+$/, '');
  if (!normDir) return null;
  const normPath = fullPath.replace(/\\/g, '/');
  const isWinDrive = /^[a-zA-Z]:\//.test(normDir);
  const cmpDir = isWinDrive ? normDir.toLowerCase() : normDir;
  const cmpPath = isWinDrive ? normPath.toLowerCase() : normPath;
  if (cmpPath.startsWith(`${cmpDir}/`)) {
    const rel = normPath.slice(normDir.length + 1);
    return rel || null;
  }
  return null;
};

const applyPickedModelPath = (target: PickerTarget, fullPath: string) => {
  if (target === 'mmproj') {
    const rel = resolveRelativeToModelsDir(fullPath, localModelsDir.value);
    if (rel) {
      mmprojModel.value = rel;
      return;
    }
  }
  const lastSlash = Math.max(fullPath.lastIndexOf('\\'), fullPath.lastIndexOf('/'));
  if (lastSlash !== -1) {
    localModelsDir.value = fullPath.substring(0, lastSlash);
    const filename = fullPath.substring(lastSlash + 1);
    if (target === 'router') {
      routerModel.value = filename;
    } else if (target === 'expert') {
      expertModel.value = filename;
    } else {
      mmprojModel.value = filename;
    }
  } else if (target === 'router') {
    routerModel.value = fullPath;
  } else if (target === 'expert') {
    expertModel.value = fullPath;
  } else {
    mmprojModel.value = fullPath;
  }
};

const openModelPicker = async (target: PickerTarget) => {
  currentPickerTarget = target;
  try {
    const { open } = await import('@tauri-apps/plugin-dialog');
    const selected = await open({
      multiple: false,
      directory: false,
      filters: [{ name: 'GGUF Models', extensions: ['gguf'] }],
      title: t('ai_pick_gguf_dialog_title')
    });
    if (!selected) return;

    const fullPath = Array.isArray(selected) ? selected[0] : selected;
    if (typeof fullPath === 'string' && fullPath) {
      applyPickedModelPath(target, fullPath);
    }
  } catch (e) {
    logger.debug('[AISettings]', 'Native dialog unavailable, falling back to file input', e);
    if (fileInputRef.value) {
      fileInputRef.value.click();
    }
  }
};

const onFileSelected = (e: Event) => {
  const target = e.target as HTMLInputElement;
  const file = target.files?.[0];
  if (file) {
    // In Electron, file has a 'path' property
    const fullPath = (file as File & { path?: string }).path;
    if (fullPath) {
      applyPickedModelPath(currentPickerTarget, fullPath);
    } else {
      // Fallback if path is blocked by web security
      if (currentPickerTarget === 'router') {
        routerModel.value = file.name;
      } else if (currentPickerTarget === 'expert') {
        expertModel.value = file.name;
      } else {
        mmprojModel.value = file.name;
      }
    }
  }
  // Reset input so the same file can be selected again
  target.value = '';
};

const gateway = useGateway();
const { t } = useI18n();
const toast = useToast();

// Watch for external config updates (e.g. from backend on initial load)
watch(() => gateway.configData.value, (newVal) => {
  if (newVal && newVal.ai) {
    const aiCfg = newVal.ai as typeof newVal.ai & { mmprojModel?: string };
    legacyCloudConfigured.value = aiCfg.provider === 'cloud';
    provider.value = 'local';
    localModelsDir.value = aiCfg.localModelsDir || 'E:\\AI_Models';
    routerModel.value = aiCfg.routerModel || 'gemma-4-E4B-it-qat-UD-Q4_K_XL.gguf';
    expertModel.value = aiCfg.expertModel || 'gemma-4-12B-it-qat-UD-Q4_K_XL.gguf';
    mmprojModel.value = aiCfg.mmprojModel ?? '';
    temperature.value = aiCfg.temperature ?? 0.3;
    maxTokens.value = aiCfg.maxTokens ?? 2048;
    topP.value = aiCfg.topP ?? 0.9;
  }
}, { immediate: true, deep: true });

// Save config — only persists active local GGUF fields read by core
const saveConfig = async () => {
  isSaving.value = true;
  saveMessage.value = '';

  try {
    await gateway.updateConfig({
      ai: {
        provider: 'local',
        localModelsDir: localModelsDir.value,
        routerModel: routerModel.value,
        expertModel: expertModel.value,
        mmprojModel: mmprojModel.value.trim(),
      }
    } as unknown as Partial<LivaConfig>);

    legacyCloudConfigured.value = false;
    const msg = t('ai_saved');
    saveMessage.value = msg;
    toast.success(msg);
    setTimeout(() => { saveMessage.value = ''; }, 3000);
  } catch (error) {
    const detail = error instanceof Error ? error.message : String(error);
    const errMsg = t('ai_save_err', { error: detail });
    saveMessage.value = errMsg;
    toast.error(errMsg);
  } finally {
    isSaving.value = false;
  }
};

onMounted(() => {
  // If config isn't loaded yet, request it
  if (!gateway.configData.value || Object.keys(gateway.configData.value).length === 0) {
    gateway.sendMsg('get_config');
  }
});
</script>

<template>
  <div class="ai-settings animate-fadeIn">
    <div class="page-header">
      <h1 class="section-title">🤖 {{ t('ai_title') }}</h1>
      <p class="page-desc">{{ t('ai_desc') }}</p>
    </div>

    <!-- Provider Toggle -->
    <div class="card provider-card">
      <span class="section-subtitle">{{ t('ai_provider') }}</span>
      <div class="provider-toggle">
        <button
          type="button"
          data-testid="provider-local-btn"
          :class="['provider-btn', { active: provider === 'local' }]"
          @click="toggleProvider('local')"
        >
          <span class="provider-icon">💻</span>
          <span class="provider-name">{{ t('ai_local_title') }}</span>
          <span class="provider-desc">{{ t('ai_local_desc') }}</span>
        </button>
        <button
          type="button"
          data-testid="provider-cloud-btn"
          class="provider-btn provider-btn-disabled"
          disabled
          aria-disabled="true"
        >
          <span class="provider-icon">☁️</span>
          <span class="provider-name">
            {{ t('ai_cloud_title') }}
            <span class="badge badge-muted">{{ t('not_active_badge') }}</span>
          </span>
          <span class="provider-desc">{{ t('ai_cloud_desc') }}</span>
        </button>
      </div>
      <p class="provider-hint" data-testid="ai-cloud-unsupported-hint">
        {{ t('ai_cloud_unsupported_hint') }}
      </p>
      <p v-if="legacyCloudConfigured" class="legacy-cloud-warning" data-testid="ai-legacy-cloud-warning" role="alert">
        {{ t('ai_legacy_cloud_warning') }}
      </p>
    </div>

    <!-- Local Settings -->
    <div class="card settings-section animate-fadeIn">
      <span class="section-subtitle">{{ t('ai_local_config') }}</span>

      <div class="form-group">
        <label class="form-label" for="local-models-dir">{{ t('ai_models_dir') }}</label>
        <input id="local-models-dir" v-model="localModelsDir" class="input" placeholder="E:\AI_Models" />
      </div>

      <div class="grid-2">
        <div class="form-group">
          <label class="form-label" for="router-model">Router Model (Light)</label>
          <div class="input-with-btn">
            <input id="router-model" v-model="routerModel" class="input" placeholder="gemma-4..." />
            <button class="btn btn-secondary" @click="openModelPicker('router')" :title="t('ai_pick_gguf')" :aria-label="t('a11y_pick_router_model')">📂</button>
          </div>
          <span class="form-help">{{ t('ai_router_label') }}</span>
        </div>

        <div class="form-group">
          <label class="form-label" for="expert-model">Expert Model (Heavy)</label>
          <div class="input-with-btn">
            <input id="expert-model" v-model="expertModel" class="input" placeholder="(optional)" />
            <button class="btn btn-secondary" @click="openModelPicker('expert')" :title="t('ai_pick_gguf')" :aria-label="t('a11y_pick_expert_model')">📂</button>
          </div>
          <span class="form-help">{{ t('ai_deep_label') }}</span>
        </div>
      </div>

      <div class="form-group">
        <label class="form-label" for="mmproj-model">{{ t('ai_mmproj_title') }}</label>
        <div class="input-with-btn">
          <input
            id="mmproj-model"
            v-model="mmprojModel"
            class="input"
            data-testid="mmproj-model-input"
            :placeholder="t('ai_mmproj_ph')"
          />
          <button
            type="button"
            class="btn btn-secondary"
            data-testid="mmproj-picker-btn"
            @click="openModelPicker('mmproj')"
            :title="t('ai_pick_gguf')"
            :aria-label="t('a11y_pick_mmproj_model')"
          >📂</button>
        </div>
        <span class="form-help" data-testid="mmproj-model-help">{{ t('ai_mmproj_label') }}</span>
      </div>
    </div>

    <!-- Hidden File Input for Model Selection -->
    <input 
      type="file" 
      ref="fileInputRef" 
      accept=".gguf" 
      style="display: none" 
      @change="onFileSelected" 
    />

    <!-- Parameters (not yet read from liva-config.json by core) -->
    <div class="card settings-section settings-section-inactive" data-testid="ai-inference-section">
      <div class="section-header-row">
        <span class="section-subtitle">{{ t('ai_inference') }}</span>
        <span class="badge badge-muted" data-testid="ai-inference-not-active-badge">{{ t('not_active_badge') }}</span>
      </div>
      <p class="not-active-hint" data-testid="ai-inference-not-active-hint">{{ t('ai_inference_not_active_hint') }}</p>

      <div class="grid-3">
        <div class="form-group">
          <label class="form-label" for="temp-slider">{{ t('ai_temperature') }}</label>
          <div class="slider-group">
            <input
              id="temp-slider"
              type="range"
              :value="temperature"
              min="0"
              max="1.5"
              step="0.1"
              class="slider"
              disabled
              aria-disabled="true"
            />
            <span class="slider-value">{{ temperature }}</span>
          </div>
          <span class="form-help">{{ t('ai_temp_hint') }}</span>
        </div>

        <div class="form-group">
          <label class="form-label" for="max-tokens">{{ t('ai_max_tokens') }}</label>
          <input id="max-tokens" :value="maxTokens" type="number" class="input" min="256" max="32768" disabled aria-disabled="true" />
        </div>

        <div class="form-group">
          <label class="form-label" for="top-p-slider">{{ t('ai_top_p') }}</label>
          <div class="slider-group">
            <input
              id="top-p-slider"
              type="range"
              :value="topP"
              min="0"
              max="1"
              step="0.05"
              class="slider"
              disabled
              aria-disabled="true"
            />
            <span class="slider-value">{{ topP }}</span>
          </div>
        </div>
      </div>
    </div>

    <!-- VRM-Only Features (disabled when FBX is active) -->
    <div class="card settings-section">
      <div class="vrm-features-header">
        <span class="section-subtitle">{{ t('ai_avatar_features') }}</span>
        <span v-if="isFBX" class="badge badge-fbx-disabled">{{ t('ai_fbx_lim') }}</span>
        <span v-else class="badge badge-success">{{ t('ai_vrm_full') }}</span>
      </div>

      <div :class="['feature-grid', { 'features-disabled': isFBX }]">
        <div class="feature-item">
          <div class="feature-info">
            <span class="feature-icon">👄</span>
            <div>
              <span class="feature-name">{{ t('ai_lipsync') }}</span>
              <span class="feature-desc">{{ t('ai_lipsync_desc') }}</span>
            </div>
          </div>
          <div class="feature-status">
            <span v-if="isFBX" class="badge badge-muted">{{ t('ai_na') }}</span>
            <span v-else class="badge badge-success">{{ t('ai_active') }}</span>
          </div>
        </div>

        <div class="feature-item">
          <div class="feature-info">
            <span class="feature-icon">👁️</span>
            <div>
              <span class="feature-name">{{ t('ai_blink') }}</span>
              <span class="feature-desc">{{ t('ai_blink_desc') }}</span>
            </div>
          </div>
          <div class="feature-status">
            <span v-if="isFBX" class="badge badge-muted">{{ t('ai_na') }}</span>
            <span v-else class="badge badge-success">{{ t('ai_active') }}</span>
          </div>
        </div>

        <div class="feature-item">
          <div class="feature-info">
            <span class="feature-icon">📸</span>
            <div>
              <span class="feature-name">{{ t('ai_track') }}</span>
              <span class="feature-desc">{{ t('ai_track_desc') }}</span>
            </div>
          </div>
          <div class="feature-status">
            <span v-if="isFBX" class="badge badge-muted">{{ t('ai_na') }}</span>
            <span v-else class="badge badge-success">{{ t('ai_active') }}</span>
          </div>
        </div>

        <div class="feature-item">
          <div class="feature-info">
            <span class="feature-icon">🫁</span>
            <div>
              <span class="feature-name">{{ t('ai_idle') }}</span>
              <span class="feature-desc">{{ t('ai_idle_desc') }}</span>
            </div>
          </div>
          <div class="feature-status">
            <span v-if="isFBX" class="badge badge-info">FBX Mixer</span>
            <span v-else class="badge badge-success">✓ Procedural</span>
          </div>
        </div>
      </div>

      <p v-if="isFBX" class="fbx-hint">
        {{ t('ai_fbx_hint') }}
      </p>
    </div>

    <!-- Save Button -->
    <div class="save-bar">
      <button class="btn btn-primary" @click="saveConfig" :disabled="isSaving">
        {{ isSaving ? t('ai_saving') : t('ai_save') }}
      </button>
      <span v-if="saveMessage" class="save-message animate-fadeIn">{{ saveMessage }}</span>
    </div>
  </div>
</template>

<style scoped>
.ai-settings {
  padding: var(--space-lg);
  overflow-y: auto;
  height: 100%;
}

.page-header { margin-bottom: var(--space-lg); }
.page-desc { color: var(--text-secondary); font-size: 13px; margin-top: 4px; }

.settings-section { margin-bottom: var(--space-md); }

/* Provider Toggle */
.provider-card { margin-bottom: var(--space-md); }

.provider-toggle {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: var(--space-sm);
  margin-top: var(--space-sm);
}

.provider-btn {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 4px;
  padding: var(--space-md);
  background: var(--bg-tertiary);
  border: 2px solid var(--border-default);
  border-radius: var(--radius-md);
  cursor: pointer;
  transition: all var(--transition-fast);
  color: var(--text-secondary);
}

.provider-btn:hover {
  border-color: var(--text-muted);
}

.provider-btn.active {
  border-color: var(--accent-start);
  background: rgba(124, 58, 237, 0.08);
  color: var(--text-primary);
}

.provider-btn-disabled,
.provider-btn:disabled {
  opacity: 0.6;
  cursor: not-allowed;
}
.provider-btn:disabled:hover {
  border-color: var(--border-default);
}

.provider-hint,
.not-active-hint {
  margin-top: 8px;
  font-size: 12px;
  color: var(--text-secondary);
  line-height: 1.45;
}

.legacy-cloud-warning {
  margin-top: 8px;
  padding: 8px 10px;
  border-radius: var(--radius-sm);
  background: rgba(217, 119, 6, 0.08);
  border-left: 3px solid #d97706;
  font-size: 12px;
  color: #d97706;
}

.section-header-row {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 4px;
}

.settings-section-inactive {
  opacity: 0.78;
}

.provider-icon { font-size: 24px; }
.provider-name { font-size: 14px; font-weight: 600; }
.provider-desc { font-size: 11px; color: var(--text-muted); }

/* Input with toggle */
.input-with-toggle {
  position: relative;
  display: flex;
}

.input-with-toggle .input {
  padding-right: 48px;
}

.toggle-visibility {
  position: absolute;
  right: 4px;
  top: 50%;
  transform: translateY(-50%);
  padding: 4px 8px;
  font-size: 16px;
}

/* Input with button (File Picker) */
.input-with-btn {
  display: flex;
  gap: 8px;
}
.input-with-btn .input {
  flex: 1;
}
.input-with-btn .btn {
  padding: 0 16px;
  font-size: 16px;
  background: var(--bg-tertiary);
  border: 1px solid var(--border-default);
  color: var(--text-primary);
}
.input-with-btn .btn:hover {
  background: var(--bg-hover);
}

/* Slider */
.slider-group {
  display: flex;
  align-items: center;
  gap: var(--space-sm);
}

.slider {
  flex: 1;
  -webkit-appearance: none;
  height: 4px;
  background: var(--bg-hover);
  border-radius: 2px;
  outline: none;
}

.slider::-webkit-slider-thumb {
  -webkit-appearance: none;
  width: 16px;
  height: 16px;
  background: var(--accent-start);
  border-radius: 50%;
  cursor: pointer;
}

.slider-value {
  font-size: 13px;
  font-weight: 600;
  color: var(--accent-start);
  min-width: 32px;
  text-align: right;
}

/* Save Bar */
.save-bar {
  display: flex;
  align-items: center;
  gap: var(--space-md);
  padding-top: var(--space-md);
  border-top: 1px solid var(--border-default);
  margin-top: var(--space-md);
}

.save-message {
  font-size: 13px;
  color: var(--color-success);
  font-weight: 500;
}

/* VRM-Only Features Section */
.vrm-features-header {
  display: flex;
  align-items: center;
  gap: var(--space-sm);
  margin-bottom: var(--space-md);
}

.feature-grid {
  display: flex;
  flex-direction: column;
  gap: var(--space-sm);
}

.features-disabled {
  opacity: 0.6;
}

.feature-item {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 10px 12px;
  background: var(--bg-tertiary);
  border-radius: var(--radius-sm);
  transition: all var(--transition-fast);
}

.feature-info {
  display: flex;
  align-items: center;
  gap: var(--space-sm);
}

.feature-icon {
  font-size: 18px;
  width: 28px;
  text-align: center;
}

.feature-name {
  font-size: 13px;
  font-weight: 600;
  color: var(--text-primary);
  display: block;
}

.feature-desc {
  font-size: 11px;
  color: var(--text-muted);
}

.badge-fbx-disabled {
  background: rgba(255, 166, 43, 0.12);
  color: #ffa62b;
  border: 1px solid rgba(255, 166, 43, 0.25);
}

.badge-muted {
  background: var(--bg-hover);
  color: var(--text-muted);
}

.fbx-hint {
  margin-top: var(--space-sm);
  font-size: 11px;
  color: var(--text-muted);
  padding: 8px;
  background: rgba(255, 166, 43, 0.06);
  border-radius: var(--radius-sm);
  border-left: 3px solid rgba(255, 166, 43, 0.4);
}
</style>
