<script setup lang="ts">
import { ref, shallowRef, triggerRef, onMounted, onUnmounted, nextTick, watch, inject } from "vue";
import { logger } from "./utils/logger";
import { useSpeakerPlayback } from "./composables/useSpeakerPlayback";
import type { Application } from "pixi.js";
import type { Live2DModel } from "pixi-live2d-display/cubism2";
import CoTAccordion from "./components/CoTAccordion.vue";
import { renderSafeRichText } from "./utils/richText";
import type { IPlatformAdapter } from "./platform/IPlatformAdapter";
import { useI18n } from "./composables/useI18n";

export interface AppMessage {
  id?: string;
  role: "user" | "assistant";
  text: string;
  thinking?: string;
  thinkingStartTime?: number;
  thinkingEndTime?: number;
  isThinkingActive?: boolean;
}

// Khởi tạo cầu nối IPC qua PlatformBridge (chỉ dùng Tauri IPC sau N4 / QD-N4; không mở WebSocket)
const platform = inject<IPlatformAdapter>('platform');

const handleMouseEnter = () => {
  if (platform) platform.toggleGhostMode(false);
};

const handleMouseLeave = () => {
  if (platform) platform.toggleGhostMode(true);
};

const isSensing = ref(false);
let sensingTimer: ReturnType<typeof setTimeout> | null = null;
const isThinking = ref(false);
const inputText = ref("");

const { t } = useI18n();

const messages = shallowRef<AppMessage[]>([
  {
    role: "assistant",
    text: t('welcome_liva_turbo'),
  },
]);
const chatContainer = ref<HTMLElement | null>(null);

const sendMsg = (event: string, payload: unknown = {}) => {
  if (!platform?.invokeBackend) {
    logger.warn('[App]', `Native IPC unavailable for command ${event} (N4 / QD-N4)`);
    return;
  }
  platform.invokeBackend('native_ipc_call', { command: event, payload }).catch((err) => {
    logger.warn('[App]', `Failed to send IPC message ${event}:`, err);
  });
};

const l2dCanvas = ref<HTMLCanvasElement | null>(null);
// Ép kiểu không-null: model chỉ được chạm tới sau khi Live2DModel.from() xong,
// và closure "pointertap" của PIXI không giữ được thu hẹp kiểu của biến ngoài.
let avatarModel = null as unknown as Live2DModel;
let pixiApp: Application | null = null; // 🔒 [Memory Fix #4] Lưu handle PIXI App để destroy() khi unmount

const speaker = useSpeakerPlayback({
  channel: '[App]',
  onPlaybackStarted: () => sendMsg("audio_play_started"),
  onPlaybackFinished: () => sendMsg("audio_play_finished"),
  onSourceStarted: () => {
    if (avatarModel) {
      avatarModel.internalModel.motionManager.startRandomMotion("tap_body");
    }
  },
});

watch(isThinking, (val) => {
  if (avatarModel && val) {
    avatarModel.internalModel.motionManager.startRandomMotion("tap_body");
  }
});

const scrollToBottom = async () => {
  await nextTick();
  if (chatContainer.value) {
    chatContainer.value.scrollTop = chatContainer.value.scrollHeight;
  }
};

const handleKeydown = async (e: KeyboardEvent) => {
  if (e.ctrlKey && e.shiftKey && e.key.toLowerCase() === "s") {
    isSensing.value = true;
    if (sensingTimer) clearTimeout(sensingTimer);
    sensingTimer = setTimeout(() => { isSensing.value = false; sensingTimer = null; }, 30000);
    sendMsg("vision:capture");
  }
};

const sendMessage = () => {
  if (!inputText.value.trim() || !platform?.invokeBackend)
    return;

  speaker.stop();

  const text = inputText.value.trim();
  messages.value.push({ role: "user", text });
  triggerRef(messages);

  sendMsg("user_voice_command", { text });

  inputText.value = "";
  scrollToBottom();
};

onMounted(() => {
  globalThis.addEventListener("keydown", handleKeydown);

  if (platform) {
    // N4 / QD-N4: vỏ Tauri dùng native IPC trong tiến trình, không mở WebSocket kể cả khi callback báo port > 0.
    platform.onGatewayReady(() => {
      logger.info('[App]', 'Native in-process IPC mode active (WebSocket listener removed in N4)');
    });
  }

  // Tái sinh Bể nuôi PIXI chứa Búp Bê
  setTimeout(async () => {
    try {
      const PIXI = await import("pixi.js");
      (globalThis as unknown as { PIXI: unknown }).PIXI = PIXI;
      const { Live2DModel } = await import("pixi-live2d-display/cubism2");

      const app = new PIXI.Application({
        view: l2dCanvas.value!,
        backgroundAlpha: 0,
        width: 500,
        height: 700,
        autoStart: true,
      });

      avatarModel = await Live2DModel.from(
        "/assets/models/pio/index.json",
      );
      app.stage.addChild(avatarModel);
      pixiApp = app;

      avatarModel.scale.set(0.35);
      avatarModel.x = 100;
      avatarModel.y = 320;

      avatarModel.on("pointertap", () => {
        avatarModel.internalModel.motionManager.startRandomMotion("tap_body");
      });
    } catch (e: unknown) {
      logger.error('[App]', 'PIXI Model Injection failed:', e instanceof Error ? e.message : String(e));
    }
  }, 100);
});

onUnmounted(() => {
  globalThis.removeEventListener("keydown", handleKeydown);
  if (sensingTimer) { clearTimeout(sensingTimer); sensingTimer = null; }
  // 🔒 [Memory Fix #4] Hủy tài nguyên WebGL và Texture của PIXI
  if (pixiApp) {
    pixiApp.destroy(true, { children: true, texture: true, baseTexture: true });
    pixiApp = null;
    avatarModel = null as unknown as Live2DModel;
  }
  // 🔒 [Memory Fix #5] Đóng AudioContext để giải phóng WebAudio resources
  speaker.close();
});
</script>

<template>
  <div
    class="h-screen w-screen flex flex-col items-end justify-end bg-transparent font-sans relative overflow-hidden pr-4 pb-4"
  >
    <!-- Canvas Live2D: render trực tiếp để không bị trong suốt hoàn toàn trên nền transparent -->
    <canvas
      ref="l2dCanvas"
      @mouseenter="handleMouseEnter"
      @mouseleave="handleMouseLeave"
      width="500"
      height="800"
      style="mix-blend-mode: normal; position: fixed; right: 0; bottom: -20px; z-index: 0; cursor: pointer; pointer-events: auto; opacity: 1;"
    ></canvas>

    <!-- Removed Background Blobs for Full Desktop Window Transparency -->

    <div
      @mouseenter="handleMouseEnter"
      @mouseleave="handleMouseLeave"
      class="glass w-full max-w-[400px] rounded-[24px] p-3 flex flex-col relative z-10 animate-fade-in-up mb-[60px] shadow-2xl"
    >
      <!-- Message Stream & CoT Accordion Container -->
      <div
        ref="chatContainer"
        v-if="messages.length > 1 || isThinking"
        class="w-full max-h-[300px] overflow-y-auto flex flex-col gap-2 mb-2 scrollbar-hide px-1"
      >
        <template v-for="(msg, idx) in messages.slice(-15)" :key="idx">
          <div
            v-if="msg.text?.trim() || msg.thinking?.trim()"
            :class="[
              'px-3.5 py-2 rounded-[18px] text-xs max-w-[90%] leading-relaxed flex flex-col gap-1',
              msg.role === 'user'
                ? 'self-end bg-gradient-to-r from-purple-600 to-blue-500 text-white rounded-br-[4px]'
                : 'self-start bg-white/10 text-white rounded-bl-[4px] backdrop-blur-md border border-white/10',
            ]"
          >
            <CoTAccordion
              v-if="msg.thinking"
              :thinking="msg.thinking"
              :is-streaming="!!msg.isThinkingActive"
              :start-time="msg.thinkingStartTime"
              :end-time="msg.thinkingEndTime"
            />
            <div v-if="msg.text" v-html="renderSafeRichText(msg.text)" class="w-full"></div>
          </div>
        </template>
        <div v-if="isThinking" class="self-start text-xs text-purple-300 px-3 py-1 animate-pulse">
          Lyra đang suy nghĩ...
        </div>
      </div>

      <div class="relative w-full">
        <input
          v-model="inputText"
          @keyup.enter="sendMessage"
          type="text"
          placeholder="Nhờ Lyra quét ổ đĩa, check email, tìm Google..."
          class="w-full bg-white bg-opacity-10 border border-white border-opacity-20 text-white placeholder-white/50 px-5 py-3 pr-12 rounded-[18px] focus:outline-none focus:ring-2 focus:ring-white/40 transition-all font-medium"
        />
        <button
          @click="sendMessage"
          :disabled="!inputText.trim()"
          :title="t('wg_send')"
          :aria-label="t('wg_send')"
          class="absolute right-2 top-1/2 transform -translate-y-1/2 w-8 h-8 rounded-full bg-white text-purple-600 hover:bg-purple-100 disabled:opacity-30 disabled:bg-white/20 flex justify-center items-center font-bold transition-all disabled:cursor-not-allowed"
        >
          ↑
        </button>
      </div>
    </div>
  </div>
</template>

<style>
@keyframes blob {
  0% {
    transform: translate(0px, 0px) scale(1);
  }
  33% {
    transform: translate(30px, -50px) scale(1.1);
  }
  66% {
    transform: translate(-20px, 20px) scale(0.9);
  }
  100% {
    transform: translate(0px, 0px) scale(1);
  }
}
.animate-blob {
  animation: blob 7s infinite;
}
.animation-delay-2000 {
  animation-delay: 2s;
}
@keyframes fadeInUp {
  from {
    opacity: 0;
    transform: translateY(20px);
  }
  to {
    opacity: 1;
    transform: translateY(0);
  }
}
.animate-fade-in-up {
  animation: fadeInUp 0.6s ease-out forwards;
}

.scrollbar-hide::-webkit-scrollbar {
  display: none;
}
.scrollbar-hide {
  -ms-overflow-style: none;
  scrollbar-width: none;
}
</style>
