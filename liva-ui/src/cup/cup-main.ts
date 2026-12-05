import { createApp } from 'vue';
import CupApp from './CupApp.vue';
import { installCupFpsMonitorIfEnabled } from './cupFpsMonitor';

// Chỉ bật bộ nghe thụ động FPS_METRICS của avatarWorker khi URL có `?fps=1` (mặc định tắt).
installCupFpsMonitorIfEnabled();

createApp(CupApp).mount('#app');
