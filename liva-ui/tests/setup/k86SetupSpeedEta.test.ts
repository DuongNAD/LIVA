/**
 * k86SetupSpeedEta.test.ts — K86 (SETUP-SPEED-ETA / N65 đuôi)
 * ===========================================================
 * Test DOM cho hiển thị tốc độ tải trung bình trượt & thời gian còn lại (ETA)
 * trên `liva-ui/public/setup.js` + kiểm tuân thủ CSP (`setup.html`, `setup.css`).
 */
import fs from 'node:fs';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const PUBLIC_DIR = path.resolve(__dirname, '../../public');
const SETUP_HTML_RAW = fs.readFileSync(path.join(PUBLIC_DIR, 'setup.html'), 'utf-8');
const SETUP_CSS_RAW = fs.readFileSync(path.join(PUBLIC_DIR, 'setup.css'), 'utf-8');

function extractBodyHtml(html: string): string {
  const match = html.match(/<body[^>]*>([\s\S]*?)<\/body>/i);
  if (!match) {
    throw new Error('Không đọc được nội dung <body> từ public/setup.html');
  }
  return match[1].replace(/<script[\s\S]*?<\/script>/gi, '');
}

interface SetupWindowApi {
  veTrangThai: () => Promise<void>;
  tai: () => Promise<void>;
  huyTai: () => Promise<void>;
  coTocDo: (bps: number) => string | null;
  dinhDangEta: (secs: number | null | undefined) => string | null;
  chuoiTocDoVaEta: (p: Record<string, unknown>) => string;
  chonProfile: (p: string) => void;
  getProfile: () => string;
}

function makeStatusPayload() {
  return {
    profile: 'minimal',
    blocking: true,
    profiles: [
      {
        id: 'minimal',
        totalBytes: 100 * 1024 ** 2,
        missingBytes: 100 * 1024 ** 2,
        downloadableFiles: 2,
        missingDownloadableFiles: 2,
        manualFiles: 0,
      },
    ],
    groups: [{ name: 'VAD', ready: false, required: true }],
    missing: [{ name: 'models/silero_vad_v6.onnx', downloadable: true, bytes: 100 * 1024 ** 2 }],
    disk: { enough: true, resourceFreeBytes: 40 * 1024 ** 3, warning: '' },
  };
}

async function flushMicrotasks(ticks = 6): Promise<void> {
  for (let i = 0; i < ticks; i += 1) {
    await Promise.resolve();
  }
}

async function setupDomWithStream() {
  const listeners = new Map<string, (ev: { payload: unknown }) => void>();
  let resolveStream!: (val: unknown) => void;
  let streamReqId = '';

  const invoke = vi.fn(async (cmd: string, args?: Record<string, unknown>) => {
    if (cmd === 'native_ipc_call' && args?.command === 'setup:status') {
      return makeStatusPayload();
    }
    if (cmd === 'native_ipc_call' && args?.command === 'setup:paths') {
      return { resourceRoot: 'E:\\m', llmDir: 'E:\\l', dataDir: 'E:\\d', configFile: 'E:\\c' };
    }
    if (cmd === 'native_ipc_call_stream' && args?.command === 'setup:fetch') {
      streamReqId = String(args.reqId);
      return new Promise((res) => {
        resolveStream = res;
      });
    }
    return {};
  });

  const listen = vi.fn(async (channel: string, cb: (ev: { payload: unknown }) => void) => {
    listeners.set(channel, cb);
    return vi.fn();
  });

  (window as unknown as Record<string, unknown>).__TAURI__ = {
    core: { invoke },
    event: { listen },
    window: { getCurrentWindow: () => ({ close: vi.fn() }) },
  };

  document.body.innerHTML = extractBodyHtml(SETUP_HTML_RAW);
  vi.resetModules();
  // @ts-expect-error — script tĩnh JS thuần không có .d.ts
  await import('../../public/setup.js');
  await flushMicrotasks();

  const api = (window as unknown as { __LIVA_SETUP__: SetupWindowApi }).__LIVA_SETUP__;
  return {
    api,
    emitProgress: (progress: Record<string, unknown>) => {
      const cb = listeners.get('ipc-stream:' + streamReqId);
      if (!cb) throw new Error(`Chưa đăng ký listener cho ipc-stream:${streamReqId}`);
      cb({ payload: { data: { progress, done: false } } });
    },
    finishStream: (res: unknown) => resolveStream(res),
  };
}

describe('K86 — setup.js hiển thị tốc độ trung bình trượt, ETA và tuân thủ CSP', () => {
  beforeEach(() => {
    document.body.innerHTML = '';
    delete (window as unknown as Record<string, unknown>).__TAURI__;
    delete (window as unknown as Record<string, unknown>).__LIVA_SETUP__;
  });

  afterEach(() => {
    vi.restoreAllMocks();
    document.body.innerHTML = '';
    delete (window as unknown as Record<string, unknown>).__TAURI__;
    delete (window as unknown as Record<string, unknown>).__LIVA_SETUP__;
  });

  it('định dạng đúng tốc độ (B/s, KB/s, MB/s, GB/s, 0 KB/s) và ETA (giây, phút, giờ)', async () => {
    const { api } = await setupDomWithStream();

    expect(api.coTocDo(-1)).toBeNull();
    expect(api.coTocDo(Number.NaN)).toBeNull();
    expect(api.coTocDo(0)).toBe('0 KB/s');
    expect(api.coTocDo(512)).toBe('512 B/s');
    expect(api.coTocDo(48 * 1024)).toBe('48 KB/s');
    expect(api.coTocDo(12.5 * 1024 ** 2)).toBe('12.5 MB/s');
    expect(api.coTocDo(1.25 * 1024 ** 3)).toBe('1.25 GB/s');

    expect(api.dinhDangEta(null)).toBeNull();
    expect(api.dinhDangEta(-5)).toBeNull();
    expect(api.dinhDangEta(0)).toBe('0 giây');
    expect(api.dinhDangEta(42)).toBe('42 giây');
    expect(api.dinhDangEta(120)).toBe('2 phút');
    expect(api.dinhDangEta(135)).toBe('2 phút 15 giây');
    expect(api.dinhDangEta(3600)).toBe('1 giờ');
    expect(api.dinhDangEta(3600 + 5 * 60)).toBe('1 giờ 5 phút');
  });

  it('cập nhật DOM #tiendo và #tiendo-tocdo cho tải bình thường, tốc độ 0, chưa biết tổng và dọn sạch khi kết thúc', async () => {
    const { api, emitProgress, finishStream } = await setupDomWithStream();

    const taiPromise = api.tai();
    await flushMicrotasks();

    const tienDo = document.getElementById('tiendo') as HTMLElement;
    const dongTocDo = document.getElementById('tiendo-tocdo') as HTMLElement;
    const thanh = document.getElementById('thanh') as HTMLProgressElement;

    expect(dongTocDo).not.toBeNull();
    expect(dongTocDo.hidden).toBe(true);

    // 1. Tốc độ 0 (mới khởi động / đang đứng yên) -> không hiện NaN/Infinity
    emitProgress({
      index: 1,
      total_files: 2,
      dest: 'models/silero_vad_v6.onnx',
      overall_downloaded: 64 * 1024,
      overall_total: 100 * 1024 ** 2,
      speed_bytes_per_sec: 0,
      eta_seconds: null,
    });
    expect(dongTocDo.hidden).toBe(false);
    expect(dongTocDo.textContent).toBe('Tốc độ: 0 KB/s · Còn lại: đang tính…');

    // 2. Tải thật có tốc độ 10.0 MB/s và ETA 9 giây (nối tiếp .dangtai 60 MB / 100 MB)
    emitProgress({
      index: 1,
      total_files: 2,
      dest: 'models/silero_vad_v6.onnx',
      overall_downloaded: 60 * 1024 ** 2,
      overall_total: 100 * 1024 ** 2,
      session_downloaded: 10 * 1024 ** 2,
      speed_bytes_per_sec: 10 * 1024 ** 2,
      eta_seconds: 9,
    });
    expect(thanh.value).toBe(60);
    expect(tienDo.textContent).toBe('[1/2] models/silero_vad_v6.onnx — 60.0 MB / 100.0 MB');
    expect(dongTocDo.hidden).toBe(false);
    expect(dongTocDo.textContent).toBe('Tốc độ: 10.0 MB/s · Còn lại: ~9 giây');

    // 3. Chưa biết tổng dung lượng (overall_total = 0, eta_seconds = null)
    emitProgress({
      index: 2,
      total_files: 2,
      dest: 'models/unknown.bin',
      overall_downloaded: 512 * 1024,
      overall_total: 0,
      speed_bytes_per_sec: 256 * 1024,
      eta_seconds: null,
    });
    expect(thanh.value).toBe(0);
    expect(tienDo.textContent).toBe('[2/2] models/unknown.bin — 512 KB');
    expect(dongTocDo.hidden).toBe(false);
    expect(dongTocDo.textContent).toBe('Tốc độ: 256 KB/s · Còn lại: chưa rõ tổng dung lượng');

    // 4. Có tốc độ > 0 nhưng eta_seconds = null dù có overall_total -> hiển thị dự phòng `--`
    emitProgress({
      index: 2,
      total_files: 2,
      dest: 'models/unknown.bin',
      overall_downloaded: 512 * 1024,
      overall_total: 1024 * 1024,
      speed_bytes_per_sec: 256 * 1024,
      eta_seconds: null,
    });
    expect(dongTocDo.textContent).toBe('Tốc độ: 256 KB/s · Còn lại: --');

    // 5. Kết thúc tải -> dọn sạch và ẩn dòng tốc độ/ETA
    finishStream({ cancelled: false, failed: [] });
    await taiPromise;
    expect(dongTocDo.hidden).toBe(true);
    expect(dongTocDo.textContent).toBe('');
  });

  it('giữ nguyên hành vi tương thích ngược khi sự kiện tiến độ cũ không có tốc độ/ETA hoặc thiếu #tiendo-tocdo', async () => {
    const { api, emitProgress, finishStream } = await setupDomWithStream();

    const taiPromise = api.tai();
    await flushMicrotasks();

    const dongTocDo = document.getElementById('tiendo-tocdo') as HTMLElement;
    emitProgress({
      index: 1,
      total_files: 1,
      dest: 'models/legacy.onnx',
      overall_downloaded: 1024 ** 2,
      overall_total: 2 * 1024 ** 2,
    });
    expect(dongTocDo.hidden).toBe(true);
    expect(dongTocDo.textContent).toBe('');

    // Xoá phần tử #tiendo-tocdo khỏi DOM -> không ném ngoại lệ
    dongTocDo.remove();
    emitProgress({
      index: 1,
      total_files: 1,
      dest: 'models/legacy.onnx',
      overall_downloaded: 2 * 1024 ** 2,
      overall_total: 2 * 1024 ** 2,
      speed_bytes_per_sec: 1024 ** 2,
      eta_seconds: 0,
    });
    expect(api.chuoiTocDoVaEta({ eta_seconds: null, overall_total: 100 })).toBe('Còn lại: --');

    finishStream({ cancelled: false, failed: [] });
    await taiPromise;
  });

  it('tuân thủ CSP style-src self: không thêm style/script nội tuyến vào setup.html và khai báo .tiendo-tocdo trong setup.css', () => {
    expect(SETUP_HTML_RAW).not.toMatch(/<style(?:\s|>)/i);
    expect(SETUP_HTML_RAW).not.toMatch(/\sstyle\s*=/i);
    expect(SETUP_HTML_RAW).not.toMatch(/<script(?![^>]*\bsrc\s*=)[^>]*>/i);
    expect(SETUP_HTML_RAW).toContain('id="tiendo-tocdo"');
    expect(SETUP_CSS_RAW).toContain('.tiendo-tocdo');
  });
});
