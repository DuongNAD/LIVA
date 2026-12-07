/**
 * liva-common — Shared Types & Contracts for LIVA System
 * =======================================================
 * Single Source of Truth (SSOT) for data structures exchanged
 * between liva-gateway (Backend) and liva-ui (Frontend).
 */

// Config types (liva-config.json shape)
export type {
    LivaConfig,
    AvatarConfig,
    AvatarModelInfo,
    AIConfig,
    AIProvider,
    VoiceConfig,
    VoiceProvider,
    VoiceProfile,
    UIConfig,
    SystemConfig,
    MemoryProfileConfig,
    ProfileMemoryMode,
    SystemStatus,
    SkillInfo,
    TaskItem,
    EngineMode,
    AvatarFormat,
} from './types/config.js';

// Native IPC command contract (legacy WS* aliases kept deprecated for compatibility — N4)
export type {
    IpcClientCommand,
    WSClientEvent,
    WSServerEvent,
    WSMessage,
    TaskPlanReplyPayload,
    GPUSetupPayload,
    AvatarModelsPayload,
    EnvConfigPayload,
} from './types/websocket.js';
