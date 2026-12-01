import { vi, describe, it, expect, beforeAll, beforeEach, afterEach } from "vitest";

describe("audio-worker", () => {
  let originalSelf: any;
  let originalAtob: any;
  let originalOfflineAudioContext: any;
  let postMessageMock: any;
  let decodeAudioDataMock: any;
  let workerScope: any;
  let onmessage: any;

  beforeAll(async () => {
    const savedSelf = globalThis.self;
    globalThis.self = {
      postMessage: vi.fn(),
    } as any;
    try {
      await import("../../src/workers/audio-worker");
    } finally {
      globalThis.self = savedSelf;
    }
  });

  beforeEach(async () => {
    originalSelf = globalThis.self;
    originalAtob = globalThis.atob;
    originalOfflineAudioContext = globalThis.OfflineAudioContext;

    vi.resetModules();

    postMessageMock = vi.fn();
    decodeAudioDataMock = vi.fn();

    class MockOfflineAudioContext {
      decodeAudioData = decodeAudioDataMock;
    }

    workerScope = {
      postMessage: postMessageMock,
    };
    globalThis.self = workerScope as any;
    
    globalThis.atob = (str: string) => Buffer.from(str, 'base64').toString('binary');
    globalThis.OfflineAudioContext = MockOfflineAudioContext as any;

    await import("../../src/workers/audio-worker");
    onmessage = workerScope.onmessage;
  });

  afterEach(() => {
    globalThis.self = originalSelf;
    globalThis.atob = originalAtob;
    globalThis.OfflineAudioContext = originalOfflineAudioContext;
  });

  it("should decode base64 audio and post message back", async () => {
    decodeAudioDataMock.mockResolvedValue({
      numberOfChannels: 1,
      length: 1000,
      sampleRate: 44100,
      getChannelData: () => new Float32Array(1000),
    });

    expect(onmessage).toBeDefined();

    await onmessage({
      data: {
        type: "DECODE_AUDIO",
        id: "test-id",
        base64: Buffer.from("dummy audio data").toString("base64"),
      },
    });

    expect(postMessageMock).toHaveBeenCalledWith(
      expect.objectContaining({
        type: "AUDIO_READY",
        id: "test-id",
        channels: 1,
        length: 1000,
        sampleRate: 44100,
      }),
      expect.any(Object)
    );
  });

  it("should handle decode errors gracefully", async () => {
    decodeAudioDataMock.mockRejectedValue(new Error("Decode failed"));

    await onmessage({
      data: {
        type: "DECODE_AUDIO",
        id: "test-id-error",
        base64: Buffer.from("dummy").toString("base64"),
      },
    });

    expect(postMessageMock).toHaveBeenCalledWith(
      expect.objectContaining({
        type: "AUDIO_ERROR",
        id: "test-id-error",
        error: "Decode failed",
      })
    );
  });
});
