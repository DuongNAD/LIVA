<script setup lang="ts">
/**
 * UnderDevelopmentView.vue — Màn giữ chỗ "Đang phát triển"
 * ==========================================================
 * Thay cho các màn dashboard chưa có lệnh lõi (BI, Obsidian). Không có số
 * liệu mẫu: chỉ tên màn và một dòng báo rõ là chưa nối.
 */
import { useI18n } from '../../composables/useI18n';

defineProps<{ titleKey: string }>();

const { t } = useI18n();
</script>

<template>
  <div class="page-content" data-testid="under-development">
    <div class="page-header">
      <h1 class="section-title">{{ t(titleKey) }}</h1>
      <p class="page-desc"><strong>{{ t('dev_title') }}</strong> — {{ t('dev_desc') }}</p>
    </div>
  </div>
</template>
