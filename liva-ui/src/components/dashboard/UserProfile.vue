<script setup lang="ts">
import { ref, computed, watch, onMounted, onUnmounted, nextTick } from 'vue';
import { useGateway } from '../../composables/useGateway';
import type { MemoryFactItem } from '../../composables/useGateway';
import { useI18n } from '../../composables/useI18n';
import { useToast } from '../../composables/useToast';
import { mapUiLanguageToVoiceCore } from '../../utils/voiceLanguage';

const emit = defineEmits<{
  (e: 'navigate', page: string): void;
}>();

const gateway = useGateway();
const { t } = useI18n();
const toast = useToast();

const rememberedFacts = computed<MemoryFactItem[]>(() => {
  const list = Array.isArray(gateway.memoryData?.value?.facts)
    ? gateway.memoryData.value.facts
    : [];
  return list
    .filter((f: MemoryFactItem) => f && !f.locked && f.value && f.inPromptProfile !== false)
    .slice(0, 5);
});

const originLabelKey = (origin: string | undefined): string => {
  switch (origin) {
    case 'user_edited':
      return 'mem_origin_user_edited';
    case 'inferred':
      return 'mem_origin_inferred';
    case 'imported':
      return 'mem_origin_imported';
    default:
      return 'mem_origin_explicit';
  }
};

const openMemoryManager = () => {
  emit('navigate', 'memory');
};

const form = ref({
  name: '',
  birthYear: '',
  nationality: '',
  language: '',
  hobbies: '',
  preferences: 'Friendly'
});

const isSaving = ref(false);
const saveMessage = ref('');
const saveIsError = ref(false);
let isSyncingFromGateway = false;
let lastSyncedVoiceLang: string | null = null;
let saveTimer: ReturnType<typeof setTimeout> | null = null;

const applyProfileToForm = (profile: Record<string, unknown>) => {
  isSyncingFromGateway = true;
  try {
    if (profile.name !== undefined && form.value.name !== String(profile.name ?? '')) {
      form.value.name = String(profile.name ?? '');
    }
    if (profile.birthYear !== undefined && form.value.birthYear !== String(profile.birthYear ?? '')) {
      form.value.birthYear = String(profile.birthYear ?? '');
    }
    if (profile.nationality !== undefined && form.value.nationality !== String(profile.nationality ?? '')) {
      form.value.nationality = String(profile.nationality ?? '');
    }
    if (profile.language !== undefined && form.value.language !== String(profile.language ?? '')) {
      form.value.language = String(profile.language ?? '');
    }
    if (profile.hobbies !== undefined && form.value.hobbies !== String(profile.hobbies ?? '')) {
      form.value.hobbies = String(profile.hobbies ?? '');
    }
    if (profile.preferences !== undefined && form.value.preferences !== String(profile.preferences ?? 'Friendly')) {
      form.value.preferences = String(profile.preferences ?? 'Friendly');
    }
  } finally {
    nextTick(() => {
      isSyncingFromGateway = false;
    });
  }
};

onMounted(() => {
  if (gateway.userProfile.value) {
    applyProfileToForm(gateway.userProfile.value);
  } else {
    gateway.sendMsg('get_user_profile');
  }
});

onUnmounted(() => {
  if (saveTimer) {
    clearTimeout(saveTimer);
    saveTimer = null;
  }
});

watch(() => gateway.userProfile.value, (newVal) => {
  if (newVal && !isSaving.value) {
    applyProfileToForm(newVal);
  }
}, { deep: true });

const saveProfile = async () => {
  isSaving.value = true;
  saveMessage.value = '';
  saveIsError.value = false;

  try {
    await gateway.saveUserProfile({ ...form.value });
  } catch (err) {
    const detail = err instanceof Error ? err.message : String(err);
    const errMsg = t('pr_save_err', { error: detail });
    saveIsError.value = true;
    saveMessage.value = errMsg;
    toast.error(errMsg);
    isSaving.value = false;
    return;
  }

  try {
    const targetCore = mapUiLanguageToVoiceCore(form.value.language);
    const alreadySynced =
      lastSyncedVoiceLang === form.value.language ||
      (targetCore !== null && gateway.lastSyncedVoiceLanguage?.value === targetCore);
    if (
      form.value.language &&
      typeof gateway.setVoiceLanguage === 'function' &&
      !alreadySynced
    ) {
      await gateway.setVoiceLanguage(form.value.language);
      lastSyncedVoiceLang = form.value.language;
    }

    const msg = t('pr_saved');
    saveMessage.value = msg;
    toast.success(msg);
    if (saveTimer) clearTimeout(saveTimer);
    saveTimer = setTimeout(() => {
      saveMessage.value = '';
      saveTimer = null;
    }, 3000);
  } catch (err) {
    const detail = err instanceof Error ? err.message : String(err);
    const errMsg = t('pr_voice_lang_err', { error: detail });
    saveIsError.value = true;
    saveMessage.value = errMsg;
    toast.error(errMsg);
  } finally {
    isSaving.value = false;
  }
};

// Live-sync: When user changes language dropdown, immediately update
// the gateway profile so useI18n re-computes and sync STT/TTS via voice:set_language (K47).
// Guarded with isSyncingFromGateway and strict equality to break circular reactive ping-pong.
watch(() => form.value.language, (newLang, oldLang) => {
  if (isSyncingFromGateway || isSaving.value) return;
  if (newLang && newLang !== oldLang) {
    const currentGatewayLang = gateway.userProfile.value?.language;
    if (currentGatewayLang !== newLang) {
      void (async () => {
        try {
          await gateway.saveUserProfile({ ...form.value, language: newLang });
        } catch (err) {
          const detail = err instanceof Error ? err.message : String(err);
          toast.error(t('pr_save_err', { error: detail }));
          return;
        }
        if (typeof gateway.setVoiceLanguage === 'function') {
          try {
            await gateway.setVoiceLanguage(newLang);
            lastSyncedVoiceLang = newLang;
          } catch (err) {
            const detail = err instanceof Error ? err.message : String(err);
            toast.error(t('pr_voice_lang_err', { error: detail }));
          }
        }
      })();
    }
  }
});
</script>

<template>
  <div class="profile-settings animate-fadeIn">
    <div class="page-header">
      <h1 class="section-title">👤 {{ t('pr_title') }}</h1>
      <p class="page-desc">{{ t('pr_desc') }}</p>
    </div>

    <div class="card settings-section animate-fadeIn">
      <div class="form-group">
        <label for="profileName" class="form-label">{{ t('pr_name') }} <span class="required">*</span></label>
        <input 
          id="profileName"
          name="profileName"
          v-model="form.name" 
          type="text" 
          class="input"
          :placeholder="t('pr_name_ph')" 
          :disabled="isSaving"
        />
      </div>

      <div class="grid-2">
        <div class="form-group">
          <label for="profileBirthYear" class="form-label">{{ t('pr_year') }} <span class="required">*</span></label>
          <input 
            id="profileBirthYear"
            name="profileBirthYear"
            v-model="form.birthYear" 
            type="number" 
            class="input"
            :placeholder="t('pr_year_ph')" 
            :disabled="isSaving"
          />
        </div>

        <div class="form-group">
          <label for="profileNationality" class="form-label">{{ t('pr_nat') }} <span class="required">*</span></label>
          <input 
            id="profileNationality"
            name="profileNationality"
            v-model="form.nationality" 
            type="text" 
            class="input"
            :placeholder="t('pr_nat_ph')" 
            :disabled="isSaving"
          />
        </div>
      </div>

      <div class="grid-2">
        <div class="form-group">
          <label for="profileLanguage" class="form-label">{{ t('pr_language') }}</label>
          <select id="profileLanguage" name="profileLanguage" v-model="form.language" class="input" :disabled="isSaving">
            <option value="vi-VN">{{ t('pr_lang_vi') }}</option>
            <option value="en-US">{{ t('pr_lang_en') }}</option>
          </select>
        </div>

        <div class="form-group">
          <label for="profileTone" class="form-label">{{ t('pr_tone') }}</label>
          <select id="profileTone" name="profileTone" v-model="form.preferences" class="input" :disabled="isSaving">
            <option value="Friendly">{{ t('pr_tone_friendly') }}</option>
            <option value="Concise">{{ t('pr_tone_concise') }}</option>
            <option value="Professional">{{ t('pr_tone_prof') }}</option>
          </select>
        </div>
      </div>

      <div class="form-group">
        <label for="profileHobbies" class="form-label">{{ t('pr_hobbies') }}</label>
        <textarea 
          id="profileHobbies"
          name="profileHobbies"
          v-model="form.hobbies" 
          rows="3"
          class="input textarea"
          :placeholder="t('pr_hobbies_ph')" 
          :disabled="isSaving"
        ></textarea>
      </div>
    </div>

    <!-- Save Button -->
    <div class="save-bar">
      <button class="btn btn-primary" @click="saveProfile" :disabled="isSaving || !form.name || !form.birthYear || !form.nationality">
        {{ isSaving ? t('pr_saving') : t('pr_save') }}
      </button>
      <span v-if="saveMessage" class="save-message animate-fadeIn" :class="{ 'is-error': saveIsError }">{{ saveMessage }}</span>
    </div>

    <!-- K57 PR 4: Xem nhanh top 5 mục hồ sơ active + đường dẫn sang Bộ nhớ -->
    <div class="card settings-section remembered-card animate-fadeIn" data-testid="profile-remembered-card">
      <div class="remembered-header">
        <div>
          <h2 class="remembered-title">🧠 {{ t('pr_remembered_title') }}</h2>
          <p class="remembered-desc">{{ t('pr_remembered_desc') }}</p>
        </div>
        <button
          type="button"
          class="btn btn-secondary btn-manage-memory"
          data-testid="btn-manage-memory-from-profile"
          @click="openMemoryManager"
        >
          {{ t('pr_manage_memory_btn') }}
        </button>
      </div>

      <p v-if="rememberedFacts.length === 0" class="remembered-empty" data-testid="profile-remembered-empty">
        {{ t('pr_remembered_empty') }}
      </p>

      <ul v-else class="remembered-list">
        <li
          v-for="fact in rememberedFacts"
          :key="fact.factId || fact.key"
          class="remembered-item"
          data-testid="profile-remembered-item"
        >
          <div class="remembered-item-main">
            <span class="remembered-key">{{ fact.predicate || fact.key }}</span>
            <span class="remembered-val">{{ fact.value }}</span>
          </div>
          <span
            class="remembered-origin"
            :class="`origin-${fact.origin || 'explicit'}`"
            data-testid="profile-remembered-origin"
          >
            {{ t(originLabelKey(fact.origin)) }}
          </span>
        </li>
      </ul>
    </div>
  </div>
</template>

<style scoped>
.profile-settings {
  padding: var(--space-lg);
  overflow-y: auto;
  height: 100%;
}

.page-header { margin-bottom: var(--space-lg); }
.page-desc { color: var(--text-secondary); font-size: 13px; margin-top: 4px; }

.settings-section { margin-bottom: var(--space-md); }

.form-group {
  margin-bottom: var(--space-md);
}

.form-label {
  display: block;
  font-size: 13px;
  font-weight: 600;
  color: var(--text-secondary);
  margin-bottom: 6px;
}

.required {
  color: #ef4444;
}

.input {
  width: 100%;
  background: var(--bg-primary);
  border: 1px solid var(--border-default);
  color: var(--text-primary);
  border-radius: var(--radius-md);
  padding: 10px 14px;
  font-size: 14px;
  transition: all 0.2s;
  font-family: inherit;
}

.textarea {
  resize: vertical;
}

.input:focus {
  outline: none;
  border-color: var(--accent-start);
  box-shadow: 0 0 0 2px rgba(99, 102, 241, 0.2);
}

.input:disabled {
  opacity: 0.6;
  cursor: not-allowed;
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

.save-message.is-error {
  color: #ef4444;
}

.remembered-card {
  margin-top: var(--space-lg);
}

.remembered-header {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  gap: var(--space-md);
  margin-bottom: var(--space-md);
  flex-wrap: wrap;
}

.remembered-title {
  font-size: 16px;
  font-weight: 600;
  color: var(--text-primary);
  margin: 0;
}

.remembered-desc {
  font-size: 12.5px;
  color: var(--text-secondary);
  margin: 4px 0 0;
}

.remembered-empty {
  font-size: 13px;
  color: var(--text-secondary);
  margin: 0;
}

.remembered-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.remembered-item {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 12px;
  padding: 10px 12px;
  border-radius: var(--radius-sm);
  background: var(--bg-primary);
  border: 1px solid var(--border-default);
}

.remembered-item-main {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.remembered-key {
  font-size: 12px;
  font-weight: 600;
  color: var(--text-secondary);
}

.remembered-val {
  font-size: 13.5px;
  color: var(--text-primary);
  word-break: break-word;
}

.remembered-origin {
  flex-shrink: 0;
  font-size: 11px;
  font-weight: 600;
  padding: 2px 8px;
  border-radius: 999px;
  border: 1px solid var(--border-default);
}

.remembered-origin.origin-user_edited {
  color: #60a5fa;
  background: rgba(59, 130, 246, 0.14);
}

.remembered-origin.origin-explicit {
  color: #34d399;
  background: rgba(16, 185, 129, 0.14);
}

.remembered-origin.origin-inferred {
  color: #fbbf24;
  background: rgba(245, 158, 11, 0.14);
}

.remembered-origin.origin-imported {
  color: #c084fc;
  background: rgba(168, 85, 247, 0.14);
}
</style>
