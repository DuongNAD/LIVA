import type { IPlatformAdapter } from "./IPlatformAdapter";
import { logger } from "../utils/logger";

export class MockWebAdapter implements IPlatformAdapter {
  platformName = 'web' as const;
  private readonly vaultSecretKeys = new Set<string>();
  private mockCupPairingOpen = false;
  private mockCupDevices = [
    {
      deviceId: 'cup-pi-desk-01',
      deviceName: 'Lyra Cup (Desk Pi)',
      clientCertFingerprint: '1'.repeat(64),
      pairedAtMs: 1764650000000,
    },
  ];

  constructor() {
    if (typeof document !== 'undefined') {
      document.body.classList.add('web-mock-mode');
    }
  }

  async getWindowSize() {
    return { width: window.innerWidth, height: window.innerHeight };
  }

  async toggleGhostMode(enabled: boolean) {
    logger.debug('[MockWebAdapter]', `Toggle Ghost Mode: ${enabled}`);
  }

  async minimizeToTray() {
    logger.debug('[MockWebAdapter]', 'Minimize to tray requested.');
  }

  async quitApp() {
    logger.debug('[MockWebAdapter]', 'Quit app requested. Closing window.');
    window.close();
  }

  async hasVaultSecret(key: string) {
    return this.vaultSecretKeys.has(key);
  }

  async storeVaultSecret(key: string, value: string) {
    if (!value) throw new Error("vault secret must not be empty");
    this.vaultSecretKeys.add(key);
    logger.debug('[MockWebAdapter]', `Stored mock vault presence: ${key}`);
  }

  async deleteVaultSecret(key: string) {
    this.vaultSecretKeys.delete(key);
  }

  onGatewayReady(callback: (port: number, token: string | null) => void) {
    logger.info('[MockWebAdapter]', 'Emulating in-process Tauri IPC readiness (port 0)');
    // Simulate slight delay for boot
    setTimeout(() => {
      callback(0, null);
    }, 1000);
  }

  async invokeBackend(command: string, args?: Record<string, unknown>) {
    logger.debug('[MockWebAdapter]', `Invoked command: ${command}`, args);
    if (command === 'voice_subscribe') {
      return { success: true };
    }
    if (command === 'native_ipc_call') {
      const ipcCommand = typeof args?.command === 'string' ? args.command : '';
      const payload = (args?.payload && typeof args.payload === 'object'
        ? args.payload
        : {}) as Record<string, unknown>;
      if (ipcCommand === 'cup:status') {
        const active = this.mockCupDevices[0] ?? null;
        return {
          enabled: true,
          running: true,
          bindAddr: '127.0.0.1:9443',
          serverFingerprint: '0'.repeat(64),
          connected: Boolean(active),
          activeDeviceId: active?.deviceId ?? null,
          activeDeviceName: active?.deviceName ?? null,
          pairingOpen: this.mockCupPairingOpen,
          pairedDevices: [...this.mockCupDevices],
          lastPresence: active
            ? { state: 'present', source: 'camera', confidence: 0.94, timestampMs: Date.now() }
            : null,
          micMuted: null,
          micMuteSeq: null,
          statusSeq: 1,
          startupError: null,
        };
      }
      if (ipcCommand === 'cup:pair_start') {
        const host = typeof payload.host === 'string' && payload.host.trim() ? payload.host.trim() : '127.0.0.1';
        const fp = '0'.repeat(64);
        const code = '482-915';
        this.mockCupPairingOpen = true;
        // Không ghi log `code` hay `qrUri` (bất biến bảo mật D14 / QD-BODYLINK-B6)
        return {
          code,
          qrUri: `liva-pair://v1?host=${encodeURIComponent(host)}&port=9443&fp=${fp}&code=${code}`,
          expiresInSecs: 120,
          serverFingerprint: fp,
          bindAddr: '127.0.0.1:9443',
        };
      }
      if (ipcCommand === 'cup:pair_cancel') {
        const wasOpen = this.mockCupPairingOpen;
        this.mockCupPairingOpen = false;
        return { cancelled: true, wasOpen };
      }
      if (ipcCommand === 'cup:unpair') {
        if (payload.all === true) {
          const removed = this.mockCupDevices.map((d) => d.deviceId);
          this.mockCupDevices = [];
          return { unpaired: true, removedDeviceIds: removed, disconnectedActive: removed.length > 0 };
        }
        const targetId = typeof payload.deviceId === 'string' ? payload.deviceId : '';
        const before = this.mockCupDevices.length;
        this.mockCupDevices = this.mockCupDevices.filter((d) => d.deviceId !== targetId);
        const removed = this.mockCupDevices.length < before ? [targetId] : [];
        return { unpaired: removed.length > 0, removedDeviceIds: removed, disconnectedActive: removed.length > 0 };
      }
      return { success: true };
    }
    return null;
  }
}
