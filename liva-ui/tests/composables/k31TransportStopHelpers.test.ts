import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ref } from 'vue';
import type { IPlatformAdapter } from '../../src/platform/IPlatformAdapter';

const invokeMock = vi.hoisted(() => vi.fn());

vi.mock('@tauri-apps/api/core', () => ({
  invoke: invokeMock,
  Channel: class {
    onmessage: ((message: unknown) => void) | null = null;
  },
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn().mockResolvedValue(() => {}),
}));

import { useWidgetTransport } from '../../src/composables/useWidgetTransport';

describe('K31 transport helpers: cancelLlm & emergencyStopCua', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  afterEach(() => {
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  });

  it('useWidgetTransport.cancelLlm và emergencyStopCua gửi đúng lệnh IPC Tauri với payload {}', async () => {
    const invokeBackend = vi.fn().mockResolvedValue({ ok: true });
    const onJsonMessage = vi.fn();

    const transport = useWidgetTransport({
      platform: { platformName: 'tauri', invokeBackend } as unknown as IPlatformAdapter,
      engineStatus: ref('connected'),
      onConnected: vi.fn(),
      onDisconnected: vi.fn(),
      onJsonMessage,
      onSpeakerBinary: vi.fn(),
      onFlushBinary: vi.fn(),
    });

    transport.cancelLlm();
    transport.emergencyStopCua();
    await Promise.resolve();
    await Promise.resolve();

    expect(invokeBackend).toHaveBeenCalledWith('native_ipc_call', {
      command: 'llm:cancel',
      payload: {},
    });
    expect(invokeBackend).toHaveBeenCalledWith('native_ipc_call', {
      command: 'cua:emergency_stop',
      payload: {},
    });
    expect(onJsonMessage).toHaveBeenCalledWith({
      event: 'llm:cancel_response',
      payload: { ok: true },
    });
    expect(onJsonMessage).toHaveBeenCalledWith({
      event: 'cua:emergency_stop_response',
      payload: { ok: true },
    });

    transport.closeTransport();
  });

  it('useGateway.cancelLlm và emergencyStopCua gửi đúng lệnh IPC trong Tauri và trả false ngoài Tauri', async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = { invoke: invokeMock };
    invokeMock.mockResolvedValue({ ok: true });

    vi.resetModules();
    const { useGateway } = await import('../../src/composables/useGateway');
    const gw = useGateway();

    expect(gw.cancelLlm()).toBe(true);
    expect(gw.emergencyStopCua()).toBe(true);
    await vi.waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('native_ipc_call', {
        command: 'llm:cancel',
        payload: {},
      });
      expect(invokeMock).toHaveBeenCalledWith('native_ipc_call', {
        command: 'cua:emergency_stop',
        payload: {},
      });
    });

    // Ngoài Tauri -> trả về false, không gọi invoke
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
    vi.resetModules();
    const { useGateway: useGatewayWeb } = await import('../../src/composables/useGateway');
    const gwWeb = useGatewayWeb();
    expect(gwWeb.cancelLlm()).toBe(false);
    expect(gwWeb.emergencyStopCua()).toBe(false);
  });
});
