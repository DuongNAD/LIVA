<script setup lang="ts">
import { ref, computed, watch, onActivated, onMounted, onDeactivated, onUnmounted } from 'vue';
import type { LivaConfig, ProfileMemoryMode } from 'liva-common';
import { useGateway } from '../../composables/useGateway';
import { useI18n } from '../../composables/useI18n';
import { useFontSize, type FontSizeLevel } from '../../composables/useFontSize';
import { useToast } from '../../composables/useToast';
import { logger } from '../../utils/logger';
// U20 bước 1 — công tắc đồng ý quan sát thụ động. Đặt ở Cài đặt vì đây là quyết
// định quyền riêng tư, không phải một tuỳ chọn tính năng.
import ObservationConsentPanel from './ObservationConsentPanel.vue';
import PrivacyNoticePanel from '../PrivacyNoticePanel.vue';

// Track pending reset timeout for cleanup
let resetTimeout: ReturnType<typeof setTimeout> | null = null;

const gateway = useGateway();
const { t, currentLang } = useI18n();
const { fontSize, options: fontSizeOptions, initFontSize, setFontSize } = useFontSize();
const toast = useToast();

const selectFontSize = (level: FontSizeLevel) => {
    const applied = setFontSize(level);
    toast.success(t('set_font_size_toast', { size: t(applied.labelKey) }));
};
const isOpeningSetup = ref(false);
const isDesktopTauri = () => typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

const openModelSetup = async () => {
    if (!isDesktopTauri() || isOpeningSetup.value) return;
    isOpeningSetup.value = true;
    try {
        const { invoke } = await import('@tauri-apps/api/core');
        await invoke('open_setup');
    } catch (error) {
        const detail = error instanceof Error ? error.message : String(error);
        logger.error('[SettingsView]', 'Không mở được màn tải mô hình', detail);
        toast.error(
            currentLang.value === 'vi-VN'
                ? `Không mở được màn tải mô hình: ${detail}`
                : `Could not open model downloader: ${detail}`,
        );
    } finally {
        isOpeningSetup.value = false;
    }
};
const isGeoEnabled = ref(false);
const digestInterestsEnabled = ref(false);
const digestInterestsHour = ref(7);
const digestInterestsMinute = ref(0);
const digestInterestsDeliverUI = ref(true);
const digestInterestsDeliverTelegram = ref(true);
const digestInterestsDeliverZalo = ref(false);
const digestInterestsDeliverEmail = ref(false);

const digestFocusEnabled = ref(false);
const digestFocusHour = ref(8);
const digestFocusMinute = ref(0);
const digestFocusDeliverUI = ref(true);
const digestFocusDeliverTelegram = ref(true);
const digestFocusDeliverZalo = ref(false);
const digestFocusDeliverEmail = ref(false);
const digestFocusTopics = ref("");

const isSaving = ref(false);
let lastConfirmedGeo = false;

// K57 PR 4 / QD-MEMORY-0712: chế độ tự rút hồ sơ từ trò chuyện (mặc định `auto`)
const profileMemoryMode = ref<ProfileMemoryMode>('auto');
const autoExtractNoticeShown = ref(false);
const isSavingProfileMemory = ref(false);
let lastConfirmedProfileMode: ProfileMemoryMode = 'auto';
let lastConfirmedNoticeShown = false;

const showAutoExtractNotice = computed(
    () => profileMemoryMode.value === 'auto' && !autoExtractNoticeShown.value,
);

const normalizeProfileMode = (raw: unknown): ProfileMemoryMode => {
    if (raw === 'explicit_only' || raw === 'off' || raw === 'auto') {
        return raw;
    }
    return 'auto';
};

// K49 (BL-26 phần 1): Khởi động cùng Windows (mặc định tắt) & trạng thái phím tắt toàn cục Ctrl+Shift+S
interface GlobalShortcutStatus {
    shortcut: string;
    registered: boolean;
    error: string | null;
}

const isTauriDesktop = (): boolean =>
    typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

const desktopRuntime = ref(isTauriDesktop());
const autostartEnabled = ref(false);
const autostartBusy = ref(false);
const globalShortcutStatus = ref<GlobalShortcutStatus | null>(null);
// K64 (N60): Thông báo hệ thống khi hẹn giờ/báo thức đổ chuông (mặc định bật)
const timerNotifyEnabled = ref(true);
const timerNotifyBusy = ref(false);
let shortcutStatusUnlisten: (() => void) | null = null;
let settingsUnmounted = false;

const syncDesktopStartupAndHotkey = async () => {
    desktopRuntime.value = isTauriDesktop();
    if (!desktopRuntime.value) {
        autostartEnabled.value = false;
        globalShortcutStatus.value = null;
        timerNotifyEnabled.value = true;
        return;
    }

    try {
        const { isEnabled } = await import('@tauri-apps/plugin-autostart');
        const enabled = await isEnabled();
        if (!settingsUnmounted) {
            autostartEnabled.value = Boolean(enabled);
        }
    } catch (error) {
        logger.warn('[SettingsView]', 'Không đọc được trạng thái autostart:', error);
        if (!settingsUnmounted) {
            autostartEnabled.value = false;
        }
    }

    try {
        const { invoke } = await import('@tauri-apps/api/core');
        const status = await invoke<GlobalShortcutStatus>('get_global_shortcut_status');
        if (!settingsUnmounted && status) {
            globalShortcutStatus.value = status;
        }
    } catch (error) {
        logger.warn('[SettingsView]', 'Không đọc được trạng thái phím tắt toàn cục:', error);
    }

    try {
        const { invoke } = await import('@tauri-apps/api/core');
        const enabled = await invoke<boolean>('get_timer_notification_enabled');
        if (!settingsUnmounted && typeof enabled === 'boolean') {
            timerNotifyEnabled.value = enabled;
        }
    } catch (error) {
        logger.warn('[SettingsView]', 'Không đọc được trạng thái thông báo hẹn giờ:', error);
    }
};

const onTimerNotifyChange = async (event: Event) => {
    const input = event.target as HTMLInputElement | null;
    if (!input || !desktopRuntime.value || timerNotifyBusy.value) return;

    const targetEnabled = input.checked;
    const prevEnabled = timerNotifyEnabled.value;
    timerNotifyBusy.value = true;
    try {
        const { invoke } = await import('@tauri-apps/api/core');
        const saved = await invoke<boolean>('set_timer_notification_enabled', {
            enabled: targetEnabled,
        });
        timerNotifyEnabled.value = typeof saved === 'boolean' ? saved : targetEnabled;
        toast.success(
            t(
                timerNotifyEnabled.value
                    ? 'set_timer_notify_enabled_toast'
                    : 'set_timer_notify_disabled_toast',
            ),
        );
    } catch (error) {
        const detail = error instanceof Error ? error.message : String(error);
        logger.error('[SettingsView]', 'Cập nhật thông báo hẹn giờ thất bại:', detail);
        timerNotifyEnabled.value = prevEnabled;
        input.checked = prevEnabled;
        toast.error(t('set_timer_notify_err', { error: detail }));
    } finally {
        timerNotifyBusy.value = false;
    }
};

const onAutostartChange = async (event: Event) => {
    const input = event.target as HTMLInputElement | null;
    if (!input || !desktopRuntime.value || autostartBusy.value) return;

    const targetEnabled = input.checked;
    const prevEnabled = autostartEnabled.value;
    autostartBusy.value = true;
    try {
        const { enable, disable } = await import('@tauri-apps/plugin-autostart');
        if (targetEnabled) {
            await enable();
        } else {
            await disable();
        }
        autostartEnabled.value = targetEnabled;
        toast.success(
            t(targetEnabled ? 'set_autostart_enabled_toast' : 'set_autostart_disabled_toast'),
        );
    } catch (error) {
        const detail = error instanceof Error ? error.message : String(error);
        logger.error('[SettingsView]', 'Cập nhật autostart thất bại:', detail);
        autostartEnabled.value = prevEnabled;
        input.checked = prevEnabled;
        toast.error(t('set_autostart_err', { error: detail }));
    } finally {
        autostartBusy.value = false;
    }
};

// [P5] Memory Reset State
const showResetConfirm = ref(false);
const isResetting = ref(false);
interface MemoryResetResult { success: boolean; error?: string }
const resetResult = ref<MemoryResetResult | null>(null);

const syncConfig = () => {
    const sys = gateway.configData.value?.system;
    isGeoEnabled.value = sys?.geolocationEnabled ?? false;
    lastConfirmedGeo = isGeoEnabled.value;
    digestInterestsEnabled.value = sys?.digestInterestsEnabled ?? false;
    digestInterestsHour.value = sys?.digestInterestsHour ?? 7;
    digestInterestsMinute.value = sys?.digestInterestsMinute ?? 0;
    digestInterestsDeliverUI.value = sys?.digestInterestsDeliverUI ?? true;
    digestInterestsDeliverTelegram.value = sys?.digestInterestsDeliverTelegram ?? true;
    digestInterestsDeliverZalo.value = sys?.digestInterestsDeliverZalo ?? false;
    digestInterestsDeliverEmail.value = sys?.digestInterestsDeliverEmail ?? false;

    digestFocusEnabled.value = sys?.digestFocusEnabled ?? false;
    digestFocusHour.value = sys?.digestFocusHour ?? 8;
    digestFocusMinute.value = sys?.digestFocusMinute ?? 0;
    digestFocusDeliverUI.value = sys?.digestFocusDeliverUI ?? true;
    digestFocusDeliverTelegram.value = sys?.digestFocusDeliverTelegram ?? true;
    digestFocusDeliverZalo.value = sys?.digestFocusDeliverZalo ?? false;
    digestFocusDeliverEmail.value = sys?.digestFocusDeliverEmail ?? false;
    digestFocusTopics.value = sys?.digestFocusTopics ?? "";

    const mem = gateway.configData.value?.memory;
    profileMemoryMode.value = normalizeProfileMode(mem?.profileMode);
    autoExtractNoticeShown.value = Boolean(mem?.autoExtractNoticeShown ?? false);
    lastConfirmedProfileMode = profileMemoryMode.value;
    lastConfirmedNoticeShown = autoExtractNoticeShown.value;
};

// ANTI-ZOMBIE RAM (Rule 4.8): Component trong <KeepAlive> phải sync dữ liệu khi quay lại tab
onMounted(() => {
    settingsUnmounted = false;
    initFontSize();
    // If config isn't loaded yet, request it
    if (!gateway.configData.value || Object.keys(gateway.configData.value).length === 0) {
        gateway.sendMsg('get_config');
    } else {
        syncConfig();
    }
    void syncDesktopStartupAndHotkey();

    if (isTauriDesktop()) {
        import('@tauri-apps/api/event')
            .then(({ listen }) =>
                listen<GlobalShortcutStatus>('liva:global-shortcut-status', (ev) => {
                    if (!settingsUnmounted && ev.payload) {
                        globalShortcutStatus.value = ev.payload;
                    }
                }),
            )
            .then((unlisten) => {
                if (settingsUnmounted) {
                    Promise.resolve()
                        .then(() => unlisten())
                        .catch((err) => {
                            logger.warn('[SettingsView] Failed to unlisten shortcut status:', err);
                        });
                    return;
                }
                shortcutStatusUnlisten = unlisten;
            })
            .catch((err) => {
                logger.warn('[SettingsView] Failed to listen liva:global-shortcut-status:', err);
            });
    }
});
onActivated(() => {
    syncConfig();
    void syncDesktopStartupAndHotkey();
});
onDeactivated(() => {
    // Cancel any pending reset timeout when tab is deactivated
    if (resetTimeout) {
        clearTimeout(resetTimeout);
        resetTimeout = null;
    }
});
onUnmounted(() => {
    settingsUnmounted = true;
    if (shortcutStatusUnlisten) {
        const unlisten = shortcutStatusUnlisten;
        shortcutStatusUnlisten = null;
        Promise.resolve()
            .then(() => unlisten())
            .catch((err) => {
                logger.warn('[SettingsView] Failed to unlisten shortcut status:', err);
            });
    }
});

// Lắng nghe thay đổi lỡ config bị update ngầm qua WebSocket
watch(() => gateway.configData.value?.system, (newVal) => {
    if (newVal) {
        if (newVal.geolocationEnabled !== undefined) {
            isGeoEnabled.value = newVal.geolocationEnabled;
            lastConfirmedGeo = newVal.geolocationEnabled;
        }
        if (newVal.digestInterestsEnabled !== undefined) digestInterestsEnabled.value = newVal.digestInterestsEnabled;
        if (newVal.digestInterestsHour !== undefined) digestInterestsHour.value = newVal.digestInterestsHour;
        if (newVal.digestInterestsMinute !== undefined) digestInterestsMinute.value = newVal.digestInterestsMinute;
        if (newVal.digestInterestsDeliverUI !== undefined) digestInterestsDeliverUI.value = newVal.digestInterestsDeliverUI;
        if (newVal.digestInterestsDeliverTelegram !== undefined) digestInterestsDeliverTelegram.value = newVal.digestInterestsDeliverTelegram;
        if (newVal.digestInterestsDeliverZalo !== undefined) digestInterestsDeliverZalo.value = newVal.digestInterestsDeliverZalo;
        if (newVal.digestInterestsDeliverEmail !== undefined) digestInterestsDeliverEmail.value = newVal.digestInterestsDeliverEmail;

        if (newVal.digestFocusEnabled !== undefined) digestFocusEnabled.value = newVal.digestFocusEnabled;
        if (newVal.digestFocusHour !== undefined) digestFocusHour.value = newVal.digestFocusHour;
        if (newVal.digestFocusMinute !== undefined) digestFocusMinute.value = newVal.digestFocusMinute;
        if (newVal.digestFocusDeliverUI !== undefined) digestFocusDeliverUI.value = newVal.digestFocusDeliverUI;
        if (newVal.digestFocusDeliverTelegram !== undefined) digestFocusDeliverTelegram.value = newVal.digestFocusDeliverTelegram;
        if (newVal.digestFocusDeliverZalo !== undefined) digestFocusDeliverZalo.value = newVal.digestFocusDeliverZalo;
        if (newVal.digestFocusDeliverEmail !== undefined) digestFocusDeliverEmail.value = newVal.digestFocusDeliverEmail;
        if (newVal.digestFocusTopics !== undefined) digestFocusTopics.value = newVal.digestFocusTopics;
    }
}, { deep: true });

watch(() => gateway.configData.value?.memory, (newMem) => {
    if (newMem) {
        if (newMem.profileMode !== undefined) {
            profileMemoryMode.value = normalizeProfileMode(newMem.profileMode);
            lastConfirmedProfileMode = profileMemoryMode.value;
        }
        if (newMem.autoExtractNoticeShown !== undefined) {
            autoExtractNoticeShown.value = Boolean(newMem.autoExtractNoticeShown);
            lastConfirmedNoticeShown = autoExtractNoticeShown.value;
        }
    }
}, { deep: true });

const saveProfileMemorySettings = async (markNoticeShown = true) => {
    isSavingProfileMemory.value = true;
    const nextNoticeShown = markNoticeShown ? true : autoExtractNoticeShown.value;
    try {
        const payload = {
            memory: {
                profileMode: profileMemoryMode.value,
                autoExtractNoticeShown: nextNoticeShown,
            },
        };
        logger.info('[SettingsView]', 'Saving profile memory settings', payload);
        await gateway.updateConfig(payload as unknown as Partial<LivaConfig>);
        autoExtractNoticeShown.value = nextNoticeShown;
        lastConfirmedProfileMode = profileMemoryMode.value;
        lastConfirmedNoticeShown = nextNoticeShown;
        toast.success(t('set_saved'));
    } catch (error) {
        const detail = error instanceof Error ? error.message : String(error);
        logger.error('[SettingsView]', 'Cập nhật chế độ hồ sơ thất bại', detail);
        profileMemoryMode.value = lastConfirmedProfileMode;
        autoExtractNoticeShown.value = lastConfirmedNoticeShown;
        toast.error(t('set_save_err', { error: detail }));
    } finally {
        isSavingProfileMemory.value = false;
    }
};

const dismissAutoExtractNotice = async () => {
    await saveProfileMemorySettings(true);
};

const saveSettings = async () => {
    isSaving.value = true;
    try {
        const payload = {
            system: {
                geolocationEnabled: isGeoEnabled.value,
            }
        };

        logger.info('[SettingsView]', 'Saving settings', payload);
        await gateway.updateConfig(payload as unknown as Partial<LivaConfig>);
        lastConfirmedGeo = isGeoEnabled.value;
        toast.success(t('set_saved'));
        logger.info('[SettingsView]', 'Settings saved by core');
    } catch (error) {
        const detail = error instanceof Error ? error.message : String(error);
        logger.error('[SettingsView]', 'Cập nhật config thất bại', detail);
        // Rollback state trên UI nếu lỗi
        isGeoEnabled.value = lastConfirmedGeo;
        toast.error(t('set_save_err', { error: detail }));
    } finally {
        isSaving.value = false;
    }
};

// [P5] Memory Reset
const openResetConfirm = () => {
    resetResult.value = null;
    showResetConfirm.value = true;
};

// Gateway trả callback kiểu unknown, nên ép về MemoryResetResult ngay tại điểm dùng
const onMemoryResetResult = (payload: unknown) => {
    const res = payload as MemoryResetResult;
    resetResult.value = res;
    isResetting.value = false;
    gateway.offMemoryResetResult();
    if (resetTimeout) { clearTimeout(resetTimeout); resetTimeout = null; }
    // Auto-close modal after 2s on success
    if (res.success) {
        toast.success(t('set_wipe_success'));
        resetTimeout = setTimeout(() => { showResetConfirm.value = false; resetTimeout = null; }, 2000);
    } else if (res.error) {
        toast.error(t('set_wipe_error', { error: res.error }));
    }
};

const confirmReset = () => {
    isResetting.value = true;
    resetResult.value = null;

    // Register callback
    gateway.onMemoryResetResult(onMemoryResetResult);

    // Send reset command via WebSocket
    gateway.sendMsg('memory:delete_subject', { dryRun: false });

    // Cleanup after 15s (timeout)
    resetTimeout = setTimeout(() => {
        gateway.offMemoryResetResult();
        if (resetTimeout) { clearTimeout(resetTimeout); resetTimeout = null; }
        if (isResetting.value) {
            isResetting.value = false;
            resetResult.value = { success: false, error: 'Timeout — không nhận được phản hồi từ Gateway.' };
            toast.error('Timeout — không nhận được phản hồi từ Gateway.');
        }
    }, 15000);
};
const cancelReset = () => {
    showResetConfirm.value = false;
    resetResult.value = null;
};
</script>

<template>
  <div class="settings-view animate-fadeIn">
    <div class="page-header">
      <h1 class="section-title">⚙️ {{ t('set_title') }}</h1>
      <p class="page-desc">{{ t('set_desc') }}</p>
    </div>

    <ObservationConsentPanel />

    <!-- K68 (N62 phần 2): Tuỳ chọn cỡ chữ 3 mức (Nhỏ / Mặc định / Lớn) qua biến CSS gốc & localStorage -->
    <div class="card settings-section animate-fadeIn" data-testid="font-size-setting-card">
        <h2 class="section-subtitle mb-2">{{ t('set_font_size_section') }}</h2>
        <div class="font-size-row">
            <div class="flex flex-col gap-1">
                <span id="fontSizeGroupLabel" class="font-medium">{{ t('set_font_size_label') }}</span>
                <p class="form-help text-xs">{{ t('set_font_size_desc') }}</p>
            </div>
            <div
                class="font-size-group"
                role="radiogroup"
                aria-labelledby="fontSizeGroupLabel"
                data-testid="font-size-radiogroup"
            >
                <button
                    v-for="opt in fontSizeOptions"
                    :key="opt.id"
                    type="button"
                    role="radio"
                    :aria-checked="fontSize === opt.id ? 'true' : 'false'"
                    :data-testid="`font-size-btn-${opt.id}`"
                    :class="['font-size-btn', { 'font-size-btn--active': fontSize === opt.id }]"
                    @click="selectFontSize(opt.id)"
                >
                    {{ t(opt.labelKey) }}
                </button>
            </div>
        </div>
    </div>

    <!-- K49 (BL-26 phần 1): Khởi động cùng Windows (mặc định tắt) & Phím tắt toàn cục Ctrl+Shift+S -->
    <div class="card settings-section animate-fadeIn" data-testid="desktop-startup-hotkey-card">
        <h2 class="section-subtitle mb-4">{{ t('set_desktop_section') }}</h2>

        <div class="flex flex-col gap-4">
            <div class="flex flex-col gap-1">
                <label class="toggle-label cursor-pointer" for="autostartEnabled">
                    <input
                        type="checkbox"
                        id="autostartEnabled"
                        name="autostartEnabled"
                        data-testid="autostart-toggle"
                        :checked="autostartEnabled"
                        :disabled="!desktopRuntime || autostartBusy"
                        @change="onAutostartChange"
                        class="form-checkbox h-5 w-5 disabled-opacity"
                    />
                    <span class="font-medium">{{ t('set_autostart_label') }}</span>
                    <span v-if="autostartBusy" class="saving-text">({{ t('set_saving') }})</span>
                </label>
                <p class="form-help text-xs ml-8">
                    {{ desktopRuntime ? t('set_autostart_desc') : t('set_autostart_desktop_only') }}
                </p>
            </div>

            <!-- K64 (N60): Thông báo hệ thống khi hẹn giờ / báo thức đổ chuông (mặc định bật) -->
            <div class="hotkey-status-row flex flex-col gap-1" data-testid="timer-notify-row">
                <label class="toggle-label cursor-pointer" for="timerNotifyEnabled">
                    <input
                        type="checkbox"
                        id="timerNotifyEnabled"
                        name="timerNotifyEnabled"
                        data-testid="timer-notify-toggle"
                        :checked="timerNotifyEnabled"
                        :disabled="!desktopRuntime || timerNotifyBusy"
                        @change="onTimerNotifyChange"
                        class="form-checkbox h-5 w-5 disabled-opacity"
                    />
                    <span class="font-medium">{{ t('set_timer_notify_label') }}</span>
                    <span v-if="timerNotifyBusy" class="saving-text">({{ t('set_saving') }})</span>
                </label>
                <p class="form-help text-xs ml-8">
                    {{ desktopRuntime ? t('set_timer_notify_desc') : t('set_timer_notify_desktop_only') }}
                </p>
            </div>

            <div class="hotkey-status-row" data-testid="global-shortcut-status">
                <div class="flex items-center justify-between gap-2 flex-wrap">
                    <div class="flex items-center gap-2">
                        <span class="font-medium text-sm">{{ t('set_hotkey_title') }}</span>
                        <kbd class="hotkey-kbd">{{ globalShortcutStatus?.shortcut ?? 'Ctrl+Shift+S' }}</kbd>
                    </div>
                    <span
                        v-if="globalShortcutStatus?.registered"
                        class="badge-hotkey-active"
                        data-testid="global-shortcut-active-badge"
                    >
                        {{ t('set_hotkey_active') }}
                    </span>
                </div>
                <p class="form-help text-xs mt-1">{{ t('set_hotkey_desc') }}</p>
                <p
                    v-if="globalShortcutStatus && !globalShortcutStatus.registered && globalShortcutStatus.error"
                    role="alert"
                    class="warning-text mt-2"
                    data-testid="global-shortcut-conflict-warning"
                >
                    ⚠️ {{ t('set_hotkey_conflict', { error: globalShortcutStatus.error }) }}
                </p>
            </div>
        </div>
    </div>

    <div class="grid grid-cols-1 lg:grid-cols-2 gap-4 mb-4">
        <!-- Bản tin Quan tâm (Bên trái — chưa nối lõi, K34 / BL-18) -->
        <div class="card settings-section settings-section-inactive animate-fadeIn h-full mb-0" data-testid="digest-focus-card">
            <div class="section-header-row mb-2">
                <h2 class="section-subtitle mb-0">{{ t('set_digest_focus') }}</h2>
                <span class="badge-not-active" data-testid="digest-focus-not-active-badge">{{ t('not_active_badge') }}</span>
            </div>
            <p class="not-active-hint mb-3" data-testid="digest-focus-not-active-hint">{{ t('set_digest_not_active_hint') }}</p>
            <div class="flex flex-col gap-4">
                <label class="toggle-label toggle-disabled" for="digestFocusEnabled">
                    <input 
                        type="checkbox" 
                        id="digestFocusEnabled"
                        name="digestFocusEnabled"
                        :checked="digestFocusEnabled"
                        disabled
                        aria-disabled="true"
                        class="form-checkbox h-5 w-5 disabled-opacity"
                    />
                    <div class="flex flex-col">
                        <span class="font-medium">{{ t('set_digest_focus_en') }}</span>
                        <span class="text-xs text-gray-400">{{ t('set_digest_focus_desc') }}</span>
                    </div>
                </label>

                <div v-if="digestFocusEnabled" class="proactive-settings-panel animate-fadeIn">
                    <!-- Thời gian -->
                    <div class="flex items-center gap-2 mb-4">
                        <span class="text-sm font-medium">{{ t('set_schedule') }}</span>
                        <input type="number" id="digestFocusHour" name="digestFocusHour" :value="digestFocusHour" min="0" max="23" class="input time-input" disabled aria-disabled="true" />
                        <span class="text-sm">:</span>
                        <input type="number" id="digestFocusMinute" name="digestFocusMinute" :value="digestFocusMinute" min="0" max="59" step="5" class="input time-input" disabled aria-disabled="true" />
                    </div>

                    <!-- Phương thức nhận tin -->
                    <div class="mb-4">
                        <span class="text-sm font-medium block mb-2">{{ t('set_delivery') }}</span>
                        <div class="flex flex-wrap gap-4">
                            <label class="toggle-label toggle-disabled text-sm" for="digestFocusDeliverUI">
                                <input type="checkbox" id="digestFocusDeliverUI" name="digestFocusDeliverUI" :checked="digestFocusDeliverUI" disabled aria-disabled="true" class="form-checkbox h-4 w-4" />
                                Lyra UI
                            </label>
                            <label class="toggle-label toggle-disabled text-sm" for="digestFocusDeliverTelegram">
                                <input type="checkbox" id="digestFocusDeliverTelegram" name="digestFocusDeliverTelegram" :checked="digestFocusDeliverTelegram" disabled aria-disabled="true" class="form-checkbox h-4 w-4" />
                                Telegram
                            </label>
                            <label class="toggle-label toggle-disabled text-sm" for="digestFocusDeliverZalo">
                                <input type="checkbox" id="digestFocusDeliverZalo" name="digestFocusDeliverZalo" :checked="digestFocusDeliverZalo" disabled aria-disabled="true" class="form-checkbox h-4 w-4" />
                                Zalo
                            </label>
                            <label class="toggle-label toggle-disabled text-sm" for="digestFocusDeliverEmail">
                                <input type="checkbox" id="digestFocusDeliverEmail" name="digestFocusDeliverEmail" :checked="digestFocusDeliverEmail" disabled aria-disabled="true" class="form-checkbox h-4 w-4" />
                                Email
                            </label>
                        </div>
                    </div>

                    <!-- Phân tách Nội dung -->
                    <div class="form-group mb-0">
                        <label class="form-label text-sm" for="digestFocusTopics">{{ t('set_topics') }}</label>
                        <textarea 
                            id="digestFocusTopics"
                            name="digestFocusTopics"
                            :value="digestFocusTopics"
                            disabled
                            aria-disabled="true"
                            class="input w-full h-16 text-sm resize-none" 
                            :placeholder="t('set_topics_ph')"></textarea>
                        <span class="form-help text-xs">{{ t('set_topics_desc') }}</span>
                    </div>
                </div>
            </div>
        </div>

        <!-- Bản tin Sở thích (Bên phải — chưa nối lõi, K34 / BL-18) -->
        <div class="card settings-section settings-section-inactive animate-fadeIn h-full mb-0" data-testid="digest-interests-card">
            <div class="section-header-row mb-2">
                <h2 class="section-subtitle mb-0">{{ t('set_digest_interest') }}</h2>
                <span class="badge-not-active" data-testid="digest-interests-not-active-badge">{{ t('not_active_badge') }}</span>
            </div>
            <p class="not-active-hint mb-3" data-testid="digest-interests-not-active-hint">{{ t('set_digest_not_active_hint') }}</p>
            
            <div class="flex flex-col gap-4">
                <label class="toggle-label toggle-disabled" for="digestInterestsEnabled">
                    <input 
                        type="checkbox" 
                        id="digestInterestsEnabled"
                        name="digestInterestsEnabled"
                        :checked="digestInterestsEnabled"
                        disabled
                        aria-disabled="true"
                        class="form-checkbox h-5 w-5 disabled-opacity"
                    />
                    <div class="flex flex-col">
                        <span class="font-medium">{{ t('set_digest_interest_en') }}</span>
                        <span class="text-xs text-gray-400">{{ t('set_digest_interest_desc') }}</span>
                    </div>
                </label>

                <div v-if="digestInterestsEnabled" class="proactive-settings-panel animate-fadeIn">
                    <!-- Thời gian -->
                    <div class="flex items-center gap-2 mb-4">
                        <span class="text-sm font-medium">{{ t('set_schedule') }}</span>
                        <input type="number" id="digestInterestsHour" name="digestInterestsHour" :value="digestInterestsHour" min="0" max="23" class="input time-input" disabled aria-disabled="true" />
                        <span class="text-sm">:</span>
                        <input type="number" id="digestInterestsMinute" name="digestInterestsMinute" :value="digestInterestsMinute" min="0" max="59" step="5" class="input time-input" disabled aria-disabled="true" />
                    </div>

                    <!-- Phương thức nhận tin -->
                    <div class="mb-4">
                        <span class="text-sm font-medium block mb-2">{{ t('set_delivery') }}</span>
                        <div class="flex flex-wrap gap-4">
                            <label class="toggle-label toggle-disabled text-sm" for="digestInterestsDeliverUI">
                                <input type="checkbox" id="digestInterestsDeliverUI" name="digestInterestsDeliverUI" :checked="digestInterestsDeliverUI" disabled aria-disabled="true" class="form-checkbox h-4 w-4" />
                                Lyra UI
                            </label>
                            <label class="toggle-label toggle-disabled text-sm" for="digestInterestsDeliverTelegram">
                                <input type="checkbox" id="digestInterestsDeliverTelegram" name="digestInterestsDeliverTelegram" :checked="digestInterestsDeliverTelegram" disabled aria-disabled="true" class="form-checkbox h-4 w-4" />
                                Telegram
                            </label>
                            <label class="toggle-label toggle-disabled text-sm" for="digestInterestsDeliverZalo">
                                <input type="checkbox" id="digestInterestsDeliverZalo" name="digestInterestsDeliverZalo" :checked="digestInterestsDeliverZalo" disabled aria-disabled="true" class="form-checkbox h-4 w-4" />
                                Zalo
                            </label>
                            <label class="toggle-label toggle-disabled text-sm" for="digestInterestsDeliverEmail">
                                <input type="checkbox" id="digestInterestsDeliverEmail" name="digestInterestsDeliverEmail" :checked="digestInterestsDeliverEmail" disabled aria-disabled="true" class="form-checkbox h-4 w-4" />
                                Email
                            </label>
                        </div>
                    </div>
                </div>
            </div>
        </div>
    </div>

    <!-- K36 (BL-32): Mở lại màn tải mô hình (chọn profile minimal/full) -->
    <div class="card settings-section animate-fadeIn" data-testid="model-setup-card">
        <div class="danger-item">
            <div class="danger-info">
                <h2 class="section-subtitle mb-1">
                    {{ currentLang === 'vi-VN' ? '📦 Gói mô hình AI (Setup)' : '📦 AI Model Packages (Setup)' }}
                </h2>
                <p class="text-xs text-gray-400">
                    {{
                        currentLang === 'vi-VN'
                            ? 'Mở lại màn tải mô hình để đổi gói (minimal / full), kiểm tra file còn thiếu hoặc tải bổ sung.'
                            : 'Reopen the model downloader to switch profiles (minimal / full), check missing files, or download optional packages.'
                    }}
                </p>
            </div>
            <button
                id="openSetupBtn"
                data-testid="open-setup-btn"
                class="btn-primary"
                :disabled="isOpeningSetup || !isDesktopTauri()"
                @click="openModelSetup"
            >
                {{
                    currentLang === 'vi-VN'
                        ? (isOpeningSetup ? 'Đang mở...' : 'Mở màn tải mô hình')
                        : (isOpeningSetup ? 'Opening...' : 'Open model downloader')
                }}
            </button>
        </div>
    </div>

    <!-- K57 PR 4 (QD-MEMORY-0712): Chế độ tự rút hồ sơ từ trò chuyện -->
    <div class="card settings-section animate-fadeIn" data-testid="profile-memory-settings-card">
        <h2 class="section-subtitle mb-2">{{ t('set_profile_mem_title') }}</h2>
        <p class="text-xs text-gray-400 mb-3">{{ t('set_profile_mem_desc') }}</p>

        <div
            v-if="showAutoExtractNotice"
            class="profile-memory-notice mb-3"
            data-testid="profile-memory-first-notice"
        >
            <p class="profile-memory-notice-text">{{ t('set_profile_mem_first_notice') }}</p>
            <button
                type="button"
                class="btn-notice-ack"
                data-testid="btn-dismiss-profile-notice"
                :disabled="isSavingProfileMemory"
                @click="dismissAutoExtractNotice"
            >
                {{ t('set_profile_mem_notice_ack') }}
            </button>
        </div>

        <div class="profile-memory-mode-row">
            <label for="profileMemoryMode" class="font-medium">{{ t('set_profile_mem_mode_label') }}</label>
            <select
                id="profileMemoryMode"
                name="profileMemoryMode"
                data-testid="profile-memory-mode-select"
                v-model="profileMemoryMode"
                class="input profile-mode-select"
                :disabled="isSavingProfileMemory"
                @change="saveProfileMemorySettings(true)"
            >
                <option value="auto">{{ t('set_profile_mem_mode_auto') }}</option>
                <option value="explicit_only">{{ t('set_profile_mem_mode_explicit') }}</option>
                <option value="off">{{ t('set_profile_mem_mode_off') }}</option>
            </select>
            <span v-if="isSavingProfileMemory" class="saving-text">({{ t('set_saving') }})</span>
        </div>
    </div>

    <div class="card settings-section animate-fadeIn">
        <h2 class="section-subtitle mb-4">{{ t('set_privacy') }}</h2>
        
        <div class="flex flex-col gap-2">
            <label class="toggle-label cursor-pointer" for="isGeoEnabled">
                <input 
                    type="checkbox" 
                    id="isGeoEnabled"
                    name="isGeoEnabled"
                    v-model="isGeoEnabled" 
                    @change="saveSettings"
                    :disabled="isSaving"
                    class="form-checkbox h-5 w-5 disabled-opacity"
                />
                <span class="font-medium">{{ t('set_geo') }}</span>
                <span v-if="isSaving" class="saving-text">({{ t('set_saving') }})</span>
            </label>
            
            <p class="warning-text" v-html="t('set_geo_warn')"></p>
        </div>
    </div>

    <!-- K43 / R6-9: Thông báo quyền riêng tư (đường ra mạng, nơi lưu trữ, cách xoá dữ liệu) -->
    <PrivacyNoticePanel />

    <!-- [P5] Danger Zone — Memory Reset -->
    <div class="card danger-section animate-fadeIn">
        <h2 class="section-subtitle danger-title">{{ t('set_danger') }}</h2>

        <div class="danger-item">
            <div class="danger-info">
                <h3 class="danger-label">{{ t('set_wipe') }}</h3>
                <p class="danger-desc" v-html="t('set_wipe_desc')"></p>
            </div>
            <button 
                class="btn-danger" 
                @click="openResetConfirm"
                :disabled="isResetting"
            >
                {{ isResetting ? t('set_wiping') : t('set_btn_wipe') }}
            </button>
        </div>
    </div>

    <!-- Confirmation Modal -->
    <Teleport to="body">
      <div v-if="showResetConfirm" class="modal-overlay" @click.self="cancelReset">
        <div class="modal-card animate-fadeIn">
          <div class="modal-icon">🧠</div>
          <h3 class="modal-title">{{ t('set_wipe_modal') }}</h3>
          <p class="modal-desc">{{ t('set_wipe_modal_desc') }}</p>

          <!-- Result message -->
          <div v-if="resetResult?.success" class="result-success">
            {{ t('set_wipe_success') }}
          </div>
          <div v-else-if="resetResult?.error" class="result-error">
            {{ t('set_wipe_error', { error: resetResult.error }) }}
          </div>

          <div v-if="!resetResult" class="modal-actions">
            <button class="btn-cancel" @click="cancelReset" :disabled="isResetting">{{ t('set_cancel') }}</button>
            <button class="btn-confirm-danger" @click="confirmReset" :disabled="isResetting">
              <span v-if="isResetting" class="loading-dots">{{ t('set_wiping') }}</span>
              <span v-else>{{ t('set_confirm_wipe') }}</span>
            </button>
          </div>
          <div v-else class="modal-actions">
            <button class="btn-cancel" @click="cancelReset">{{ t('set_close') }}</button>
          </div>
        </div>
      </div>
    </Teleport>
  </div>
</template>

<style scoped>
.settings-view {
  padding: var(--space-lg);
  color: var(--text-primary);
  height: 100%;
  overflow-y: auto;
}
.page-header {
  margin-bottom: var(--space-lg);
}
.section-title {
  font-size: 24px;
  font-weight: 700;
}
.page-desc {
  color: var(--text-secondary);
  font-size: 13px;
  margin-top: 4px;
}
.section-subtitle {
  font-size: 16px;
  font-weight: 600;
  margin-bottom: var(--space-md);
  color: var(--text-primary);
}
.settings-section {
  margin-bottom: var(--space-md);
}
.toggle-label {
    display: flex;
    align-items: center;
    gap: 12px;
}
.form-checkbox {
    width: 20px;
    height: 20px;
    accent-color: var(--accent-start);
}
.font-medium {
    font-weight: 500;
    font-size: 14px;
}
.saving-text {
    font-size: 13px;
    color: var(--text-muted);
    animation: pulse 2s cubic-bezier(0.4, 0, 0.6, 1) infinite;
}
.warning-text {
    font-size: 12.5px;
    color: #d97706;
    margin-top: 8px;
    margin-left: 32px;
    max-width: 600px;
    line-height: 1.5;
    background: rgba(217, 119, 6, 0.05);
    padding: 10px;
    border-radius: var(--radius-sm);
    border-left: 3px solid #d97706;
}
.disabled-opacity {
    opacity: 0.5;
}
.settings-section-inactive {
    opacity: 0.8;
}
.section-header-row {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
}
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
.not-active-hint {
    font-size: 12px;
    color: var(--text-secondary);
    line-height: 1.45;
}
.toggle-disabled {
    cursor: not-allowed;
}
.proactive-settings-panel {
    margin-left: 32px;
    padding: 16px;
    background: var(--bg-inset);
    border: 1px solid var(--border-default);
    border-radius: var(--radius-md);
}
.time-input {
    width: 60px;
    padding: 6px;
    text-align: center;
    border-radius: var(--radius-sm);
    background: var(--bg-tertiary);
    border: 1px solid var(--border-default);
    color: var(--text-primary);
}
.info-text {
    font-size: 12.5px;
    color: #3b82f6;
    margin-top: 4px;
    max-width: 600px;
    line-height: 1.5;
    background: rgba(59, 130, 246, 0.05);
    padding: 10px;
    border-radius: var(--radius-sm);
    border-left: 3px solid #3b82f6;
}
.profile-memory-notice {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 10px 12px;
    border-radius: var(--radius-sm);
    background: rgba(59, 130, 246, 0.08);
    border-left: 3px solid #3b82f6;
    flex-wrap: wrap;
}
.profile-memory-notice-text {
    font-size: 12.5px;
    line-height: 1.5;
    color: var(--text-primary);
    margin: 0;
    flex: 1;
}
.btn-notice-ack {
    padding: 6px 12px;
    border-radius: var(--radius-sm);
    border: 1px solid rgba(59, 130, 246, 0.45);
    background: rgba(59, 130, 246, 0.16);
    color: var(--text-primary);
    font-size: 12px;
    font-weight: 600;
    cursor: pointer;
}
.profile-memory-mode-row {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
}
.profile-mode-select {
    max-width: 380px;
    background: var(--bg-tertiary);
    border: 1px solid var(--border-default);
    color: var(--text-primary);
    border-radius: var(--radius-sm);
    padding: 8px 10px;
    font-size: 13.5px;
}

/* ═══ Danger Zone ═══ */
.danger-section {
    border: 1px solid rgba(239, 68, 68, 0.3);
    background: rgba(239, 68, 68, 0.03);
    margin-top: var(--space-md);
}
.danger-title {
    color: #ef4444;
}
.danger-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-md);
}
.danger-info {
    flex: 1;
}
.danger-label {
    font-size: 14px;
    font-weight: 600;
    color: var(--text-primary);
    margin-bottom: 4px;
}
.danger-desc {
    font-size: 12.5px;
    color: var(--text-secondary);
    line-height: 1.5;
    max-width: 500px;
}
.btn-danger {
    padding: 8px 20px;
    background: rgba(239, 68, 68, 0.15);
    color: #ef4444;
    border: 1px solid rgba(239, 68, 68, 0.3);
    border-radius: var(--radius-sm);
    font-size: 13px;
    font-weight: 600;
    cursor: pointer;
    transition: all 0.2s;
    white-space: nowrap;
}
.btn-danger:hover {
    background: rgba(239, 68, 68, 0.25);
    border-color: #ef4444;
}
.btn-danger:disabled {
    opacity: 0.5;
    cursor: not-allowed;
}

/* ═══ Modal ═══ */
.modal-overlay {
    position: fixed;
    top: 0; left: 0; right: 0; bottom: 0;
    background: rgba(0, 0, 0, 0.5);
    backdrop-filter: blur(4px);
    z-index: 10000;
    display: flex;
    align-items: center;
    justify-content: center;
}
.modal-card {
    background: var(--bg-secondary, #1a1a2e);
    border: 1px solid var(--border-default, #333);
    border-radius: 16px;
    padding: 32px;
    max-width: 440px;
    width: 90%;
    text-align: center;
    box-shadow: var(--shadow-lg);
}
.modal-icon {
    font-size: 48px;
    margin-bottom: 16px;
}
.modal-title {
    font-size: 18px;
    font-weight: 700;
    color: var(--text-primary, #fff);
    margin-bottom: 12px;
}
.modal-desc {
    font-size: 13px;
    color: var(--text-secondary, #999);
    line-height: 1.6;
    margin-bottom: 24px;
}
.modal-actions {
    display: flex;
    gap: 12px;
    justify-content: center;
}
.btn-cancel {
    padding: 10px 24px;
    background: var(--bg-tertiary, #2a2a3e);
    color: var(--text-primary, #fff);
    border: 1px solid var(--border-default, #333);
    border-radius: var(--radius-sm, 8px);
    font-size: 13px;
    font-weight: 500;
    cursor: pointer;
    transition: all 0.2s;
}
.btn-cancel:hover {
    background: var(--bg-hover, #333);
}
.btn-confirm-danger {
    padding: 10px 24px;
    background: #ef4444;
    color: #fff;
    border: none;
    border-radius: var(--radius-sm, 8px);
    font-size: 13px;
    font-weight: 600;
    cursor: pointer;
    transition: all 0.2s;
}
.btn-confirm-danger:hover {
    background: #dc2626;
}
.btn-confirm-danger:disabled {
    opacity: 0.6;
    cursor: not-allowed;
}
.result-success {
    padding: 12px;
    background: rgba(34, 197, 94, 0.1);
    border: 1px solid rgba(34, 197, 94, 0.3);
    border-radius: var(--radius-sm, 8px);
    color: #22c55e;
    font-size: 14px;
    font-weight: 600;
    margin-bottom: 16px;
}
.result-error {
    padding: 12px;
    background: rgba(239, 68, 68, 0.1);
    border: 1px solid rgba(239, 68, 68, 0.3);
    border-radius: var(--radius-sm, 8px);
    color: #ef4444;
    font-size: 13px;
    margin-bottom: 16px;
}
.loading-dots::after {
    content: '';
    animation: dots 1.5s infinite;
}
@keyframes dots {
    0% { content: ''; }
    25% { content: '.'; }
    50% { content: '..'; }
    75% { content: '...'; }
}
.hotkey-status-row {
    padding-top: var(--space-sm, 8px);
    border-top: 1px solid rgba(255, 255, 255, 0.08);
}
.hotkey-kbd {
    display: inline-block;
    padding: 2px 8px;
    font-size: 12px;
    font-family: monospace;
    border-radius: 4px;
    background: rgba(255, 255, 255, 0.08);
    border: 1px solid rgba(255, 255, 255, 0.14);
}
.badge-hotkey-active {
    font-size: 11px;
    font-weight: 600;
    padding: 2px 8px;
    border-radius: 999px;
    background: rgba(34, 197, 94, 0.15);
    border: 1px solid rgba(34, 197, 94, 0.35);
    color: #86efac;
}
.font-size-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    flex-wrap: wrap;
}
.font-size-group {
    display: inline-flex;
    gap: 6px;
    padding: 4px;
    border-radius: var(--radius-sm, 8px);
    background: var(--bg-inset, rgba(0, 0, 0, 0.25));
    border: 1px solid var(--border-default, rgba(255, 255, 255, 0.08));
}
.font-size-btn {
    padding: 6px 14px;
    border: 1px solid transparent;
    border-radius: 6px;
    background: transparent;
    color: var(--text-secondary, #94a3b8);
    font-size: 13px;
    font-weight: 600;
    cursor: pointer;
    transition: all 0.16s ease;
}
.font-size-btn:hover {
    color: var(--text-primary, #f1f5f9);
    background: var(--bg-hover, rgba(255, 255, 255, 0.06));
}
.font-size-btn:focus-visible {
    outline: 2px solid var(--accent-start, #a855f7);
    outline-offset: 2px;
}
.font-size-btn--active {
    background: var(--accent-gradient, linear-gradient(135deg, #a855f7, #6366f1));
    color: #ffffff;
    box-shadow: var(--shadow-sm, 0 1px 2px rgba(0, 0, 0, 0.4));
}
</style>
