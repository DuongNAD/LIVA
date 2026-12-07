<script setup lang="ts">
import { ref, watch, onMounted, nextTick } from 'vue';
import { useGateway } from '../../composables/useGateway';
import { useI18n } from '../../composables/useI18n';
import { useToast } from '../../composables/useToast';

const emit = defineEmits<{
  (e: 'complete'): void;
  (e: 'skip'): void;
}>();

const gateway = useGateway();
const i18n = useI18n();
const { t } = i18n;
const toast = useToast();
const setPreviewLanguage = (lang: string | null) => {
  if (typeof i18n.setPreviewLanguage === 'function') {
    i18n.setPreviewLanguage(lang);
  }
};
let isInitializingLanguage = false;
let lastSyncedVoiceLang: string | null = null;

const syncOnboardingVoiceLanguage = async (lang: string): Promise<void> => {
  if (typeof gateway.setVoiceLanguage !== 'function') return;
  try {
    await gateway.setVoiceLanguage(lang);
    lastSyncedVoiceLang = lang;
  } catch (err) {
    const detail = err instanceof Error ? err.message : String(err);
    toast.error(t('pr_voice_lang_err', { error: detail }));
  }
};

const form = ref({
  name: '',
  birthYear: '',
  nationality: 'Việt Nam',
  language: 'vi-VN',
  hobbies: '',
  preferences: 'Friendly' // Maps to AI Tone
});

const isSubmitting = ref(false);
const errorMsg = ref('');

/**
 * Normalize browser locale to supported i18n codes.
 * e.g. 'vi' | 'vi-VN' → 'vi-VN', 'en' | 'en-US' | 'en-GB' → 'en-US'
 */
function normalizeLocale(raw: string): 'vi-VN' | 'en-US' {
  const lower = raw.toLowerCase();
  if (lower.startsWith('vi')) return 'vi-VN';
  return 'en-US';
}

onMounted(() => {
  // Auto-detect language from browser locale (preview only — never persist empty profile)
  isInitializingLanguage = true;
  if (navigator.language) {
    form.value.language = normalizeLocale(navigator.language);
  }
  setPreviewLanguage(form.value.language);
  // Also default nationality based on language
  if (form.value.language === 'en-US') {
    form.value.nationality = '';
  }
  void nextTick(() => {
    isInitializingLanguage = false;
  });
});

// Live-preview + K47 voice language sync: update UI preview and notify core STT/TTS
watch(() => form.value.language, (newLang, oldLang) => {
  if (isInitializingLanguage) return;
  if (newLang && oldLang && newLang !== oldLang) {
    setPreviewLanguage(newLang);
    void syncOnboardingVoiceLanguage(newLang);
  }
});

const skipOnboarding = () => {
  setPreviewLanguage(null);
  emit('skip');
};

const submitForm = async () => {
  errorMsg.value = '';
  
  if (!form.value.name.trim()) {
    errorMsg.value = t('ob_name_err');
    return;
  }
  if (!String(form.value.birthYear).trim()) {
    errorMsg.value = t('ob_year_err');
    return;
  }
  if (!form.value.nationality.trim()) {
    errorMsg.value = t('ob_nat_err');
    return;
  }

  isSubmitting.value = true;
  try {
    await gateway.saveUserProfile({ ...form.value });
  } catch (err) {
    const detail = err instanceof Error ? err.message : String(err);
    errorMsg.value = t('ob_save_err', { error: detail });
    isSubmitting.value = false;
    return;
  }

  try {
    if (
      typeof gateway.setVoiceLanguage === 'function' &&
      lastSyncedVoiceLang !== form.value.language
    ) {
      await gateway.setVoiceLanguage(form.value.language);
      lastSyncedVoiceLang = form.value.language;
    }
    setPreviewLanguage(null);
    emit('complete');
  } catch (err) {
    const detail = err instanceof Error ? err.message : String(err);
    const msg = t('pr_voice_lang_err', { error: detail });
    errorMsg.value = msg;
    toast.error(msg);
  } finally {
    isSubmitting.value = false;
  }
};
</script>

<template>
  <div class="onboarding-container animate-fadeIn">
    <div class="onboarding-card">
      <div class="onboarding-header">
        <div class="logo-icon">✨</div>
        <h2 class="onboarding-title">{{ t('ob_title') }}</h2>
        <p class="onboarding-subtitle">{{ t('ob_subtitle') }}</p>
      </div>
      
      <form @submit.prevent="submitForm" class="onboarding-form">
        <div class="form-group">
          <label for="name">{{ t('pr_name') }} <span class="required">*</span></label>
          <input 
            id="name"
            name="name"
            v-model="form.name" 
            type="text" 
            :placeholder="t('pr_name_ph')" 
            :disabled="isSubmitting"
          />
        </div>

        <div class="form-row">
          <div class="form-group half">
            <label for="birthYear">{{ t('pr_year') }} <span class="required">*</span></label>
            <input 
              id="birthYear"
              name="birthYear"
              v-model="form.birthYear" 
              type="number" 
              :placeholder="t('pr_year_ph')" 
              :disabled="isSubmitting"
            />
          </div>

          <div class="form-group half">
            <label for="nationality">{{ t('pr_nat') }} <span class="required">*</span></label>
            <input 
              id="nationality"
              name="nationality"
              v-model="form.nationality" 
              type="text" 
              :placeholder="t('pr_nat_ph')" 
              :disabled="isSubmitting"
            />
          </div>
        </div>

        <div class="form-row">
          <div class="form-group half">
            <label for="language">{{ t('pr_language') }}</label>
            <select id="language" name="language" v-model="form.language" :disabled="isSubmitting">
              <option value="vi-VN">{{ t('pr_lang_vi') }}</option>
              <option value="en-US">{{ t('pr_lang_en') }}</option>
            </select>
            <span class="hint">🌐 {{ t('ob_lang_hint') }}</span>
          </div>

          <div class="form-group half">
            <label for="preferences">{{ t('pr_tone') }}</label>
            <select id="preferences" name="preferences" v-model="form.preferences" :disabled="isSubmitting">
              <option value="Friendly">{{ t('pr_tone_friendly') }}</option>
              <option value="Concise">{{ t('pr_tone_concise') }}</option>
              <option value="Professional">{{ t('pr_tone_prof') }}</option>
            </select>
          </div>
        </div>

        <div class="form-group">
          <label for="hobbies">{{ t('pr_hobbies') }}</label>
          <textarea 
            id="hobbies"
            name="hobbies"
            v-model="form.hobbies" 
            rows="3"
            :placeholder="t('pr_hobbies_ph')" 
            :disabled="isSubmitting"
          ></textarea>
        </div>

        <div v-if="errorMsg" class="error-msg">
          {{ errorMsg }}
        </div>

        <button type="submit" class="submit-btn" :disabled="isSubmitting">
          <span v-if="isSubmitting" class="spinner"></span>
          <span v-else>{{ t('ob_submit') }}</span>
        </button>

        <button
          type="button"
          class="skip-btn"
          data-testid="onboarding-skip-btn"
          :disabled="isSubmitting"
          @click="skipOnboarding"
        >
          {{ t('ob_skip') }}
        </button>
      </form>
    </div>
  </div>
</template>

<style scoped>
.onboarding-container {
  display: flex;
  align-items: center;
  justify-content: center;
  height: 100vh;
  width: 100vw;
  background: var(--bg-primary);
  color: var(--text-primary);
  overflow-y: auto;
  padding: 20px;
}

.onboarding-card {
  background: var(--bg-secondary);
  border: 1px solid var(--border-default);
  border-radius: var(--radius-lg);
  padding: 40px;
  box-shadow: var(--shadow-lg);
  max-width: 500px;
  width: 100%;
}

.onboarding-header {
  text-align: center;
  margin-bottom: 30px;
}

.logo-icon {
  font-size: 40px;
  margin-bottom: 10px;
  animation: float 3s ease-in-out infinite;
}

@keyframes float {
  0% { transform: translateY(0px); }
  50% { transform: translateY(-10px); }
  100% { transform: translateY(0px); }
}

.onboarding-title {
  font-size: 28px;
  font-weight: 800;
  margin-bottom: 5px;
  background: linear-gradient(135deg, var(--accent-start), var(--accent-end));
  -webkit-background-clip: text;
  background-clip: text;
  -webkit-text-fill-color: transparent;
}

.onboarding-subtitle {
  color: var(--text-secondary);
  font-size: 14px;
}

.onboarding-form {
  display: flex;
  flex-direction: column;
  gap: 20px;
}

.form-group {
  display: flex;
  flex-direction: column;
  gap: 8px;
  text-align: left;
}

.form-row {
  display: flex;
  gap: 20px;
}

.half {
  flex: 1;
}

label {
  font-size: 13px;
  font-weight: 600;
  color: var(--text-secondary);
}

.required {
  color: #ef4444;
}

.hint {
  font-size: 12px;
  color: var(--text-muted);
}

input, select, textarea {
  width: 100%;
  background: var(--bg-primary);
  border: 1px solid var(--border-default);
  color: var(--text-primary);
  border-radius: var(--radius-md);
  padding: 12px 15px;
  font-size: 14px;
  transition: all 0.2s;
  font-family: inherit;
}

textarea {
  resize: vertical;
}

input:focus, select:focus, textarea:focus {
  outline: none;
  border-color: var(--accent-start);
  box-shadow: 0 0 0 2px rgba(99, 102, 241, 0.2);
}

input:disabled, select:disabled, textarea:disabled {
  opacity: 0.6;
  cursor: not-allowed;
}

.error-msg {
  color: #ef4444;
  font-size: 13px;
  text-align: center;
  background: rgba(239, 68, 68, 0.1);
  padding: 10px;
  border-radius: var(--radius-sm);
}

.submit-btn {
  background: linear-gradient(135deg, var(--accent-start), var(--accent-end));
  color: white;
  border: none;
  padding: 14px;
  border-radius: var(--radius-md);
  font-size: 16px;
  font-weight: 600;
  cursor: pointer;
  display: flex;
  justify-content: center;
  align-items: center;
  transition: opacity 0.2s, transform 0.1s;
  margin-top: 10px;
}

.submit-btn:hover:not(:disabled) {
  opacity: 0.9;
}

.submit-btn:active:not(:disabled) {
  transform: scale(0.98);
}

.submit-btn:disabled {
  opacity: 0.7;
  cursor: not-allowed;
}

.skip-btn {
  background: transparent;
  color: var(--text-secondary);
  border: 1px solid var(--border-default);
  padding: 10px 14px;
  border-radius: var(--radius-md);
  font-size: 14px;
  cursor: pointer;
  transition: color 0.2s, border-color 0.2s;
}

.skip-btn:hover:not(:disabled) {
  color: var(--text-primary);
  border-color: var(--accent-start);
}

.skip-btn:disabled {
  opacity: 0.6;
  cursor: not-allowed;
}

.spinner {
  width: 20px;
  height: 20px;
  border: 2px solid rgba(255,255,255,0.3);
  border-top-color: white;
  border-radius: 50%;
  animation: spin 0.8s linear infinite;
}

@keyframes spin {
  to { transform: rotate(360deg); }
}
</style>
