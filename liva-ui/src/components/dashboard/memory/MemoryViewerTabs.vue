<script setup lang="ts">
import { useI18n } from "../../../composables/useI18n";
import type { MemoryTab } from "./memoryTypes";

const props = defineProps<{ activeTab: MemoryTab; currentLang: string }>();
defineEmits<{ "update:activeTab": [value: MemoryTab] }>();

const { t } = useI18n(() => props.currentLang);
</script>

<template>
  <div class="tab-nav">
    <button class="tab-btn" :class="{ active: activeTab === 'l0' }" @click="$emit('update:activeTab', 'l0')">🧠 {{ t("mem_tab_l0") }}</button>
    <button class="tab-btn" :class="{ active: activeTab === 'l0_5' }" @click="$emit('update:activeTab', 'l0_5')">📑 {{ t("mem_tab_l05") }}</button>
    <button class="tab-btn" :class="{ active: activeTab === 'vectors' }" @click="$emit('update:activeTab', 'vectors')">🌐 {{ t("mem_tab_l1") }}</button>
    <button class="tab-btn" :class="{ active: activeTab === 'events' }" @click="$emit('update:activeTab', 'events')">🕰️ {{ t("mem_tab_l2") }}</button>
    <button class="tab-btn" :class="{ active: activeTab === 'facts' }" @click="$emit('update:activeTab', 'facts')">💾 {{ t("mem_tab_l3") }}</button>
  </div>
</template>

<style scoped>
.tab-nav { display: flex; gap: 0.5rem; border-bottom: 1px solid var(--border-default); overflow-x: auto; }
.tab-btn { padding: 0.75rem 1rem; border: none; border-bottom: 2px solid transparent; background: transparent; color: var(--text-secondary); cursor: pointer; white-space: nowrap; transition: color var(--transition-fast), border-color var(--transition-fast); }
.tab-btn:hover { color: var(--text-primary); }
.tab-btn.active { color: var(--accent-start); border-bottom-color: var(--accent-start); }
</style>
