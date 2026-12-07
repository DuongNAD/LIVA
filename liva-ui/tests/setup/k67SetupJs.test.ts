/**
 * k67SetupJs.test.ts — K67 (TEST-UI-CUP-SETUPJS)
 * ==============================================
 * Test DOM cho `liva-ui/public/setup.js` (màn tải model lần đầu, K36) với đủ 5 nhánh bắt buộc:
 *   1. Chọn profile (`minimal`, `full`, profile lạ, khoá radio khi đang tải);
 *   2. Lỗi mạng (`setup:status` reject, `setup:fetch` reject, `kq.failed` có file lỗi, `setup:paths` reject);
 *   3. Thiếu chỗ trống ổ (`st.disk.enough === false`, cảnh báo tuỳ chỉnh & mặc định, khoá nút Tải);
 *   4. Nút huỷ (`huyTai` gửi `setup:fetch { cancel: true }`, lỗi khi huỷ, kết quả `kq.cancelled`);
 *   5. Tiến độ (`ipc-stream:<reqId>` cập nhật `#thanh` & `#tiendo`, định dạng KB/MB/GB, đóng cửa sổ `#bo`).
 *
 * Không sửa mã nguồn `public/setup.js`.
 */
import fs from 'node:fs';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const SETUP_HTML_PATH = path.resolve(__dirname, '../../public/setup.html');
const SETUP_HTML_RAW = fs.readFileSync(SETUP_HTML_PATH, 'utf-8');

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
  chonProfile: (p: string) => void;
  getProfile: () => string;
}

interface MockTauriEnv {
  invoke: ReturnType<typeof vi.fn>;
  listen: ReturnType<typeof vi.fn>;
  unlisten: ReturnType<typeof vi.fn>;
  closeWindow: ReturnType<typeof vi.fn>;
  emitStream: (channel: string, payload: unknown) => void;
}

function makeStatusPayload(overrides: Record<string, unknown> = {}) {
  return {
    profile: 'minimal',
    blocking: true,
    profiles: [
      {
        id: 'minimal',
        totalBytes: 2 * 1024 ** 3,
        missingBytes: 512 * 1024 ** 2,
        downloadableFiles: 4,
        missingDownloadableFiles: 2,
        manualFiles: 0,
      },
      {
        id: 'full',
        totalBytes: 6 * 1024 ** 3,
        missingBytes: 3 * 1024 ** 3,
        downloadableFiles: 8,
        missingDownloadableFiles: 5,
        manualFiles: 1,
      },
    ],
    groups: [
      { name: 'LLM lõi', ready: false, required: true, broken: 'checksum mismatch' },
      { name: 'STT tiếng Việt', ready: true, required: true },
      { name: 'Thị giác', ready: false, required: false },
    ],
    missing: [
      { name: 'router.gguf', downloadable: true, bytes: 500 * 1024 ** 2 },
      { name: 'vad.onnx', downloadable: true, bytes: 12 * 1024 ** 2 },
    ],
    disk: {
      enough: true,
      resourceFreeBytes: 42 * 1024 ** 3,
      warning: '',
    },
    ...overrides,
  };
}

function createMockTauri(
  invokeImpl?: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>,
): MockTauriEnv {
  const listeners = new Map<string, (ev: { payload: unknown }) => void>();
  const unlisten = vi.fn();
  const closeWindow = vi.fn();
  const invoke = vi.fn(
    invokeImpl ??
      (async (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === 'native_ipc_call' && args?.command === 'setup:status') {
          return makeStatusPayload({ profile: (args.payload as { profile?: string })?.profile ?? 'minimal' });
        }
        if (cmd === 'native_ipc_call' && args?.command === 'setup:paths') {
          return {
            resourceRoot: 'E:\\LIVA\\models',
            llmDir: 'E:\\LIVA\\models\\llm',
            dataDir: 'E:\\LIVA\\data',
            configFile: 'E:\\LIVA\\config.json',
          };
        }
        return {};
      }),
  );

  const listen = vi.fn(async (channel: string, cb: (ev: { payload: unknown }) => void) => {
    listeners.set(channel, cb);
    return unlisten;
  });

  (window as unknown as Record<string, unknown>).__TAURI__ = {
    core: { invoke },
    event: { listen },
    window: { getCurrentWindow: () => ({ close: closeWindow }) },
  };

  return {
    invoke,
    listen,
    unlisten,
    closeWindow,
    emitStream: (channel: string, payload: unknown) => {
      const cb = listeners.get(channel);
      if (!cb) {
        throw new Error(`Chưa đăng ký listener cho kênh ${channel}`);
      }
      cb({ payload });
    },
  };
}

async function loadSetupScript(): Promise<SetupWindowApi> {
  document.body.innerHTML = extractBodyHtml(SETUP_HTML_RAW);
  vi.resetModules();
  // @ts-expect-error — tệp script tĩnh JS thuần trong public/setup.js (không có .d.ts)
  await import('../../public/setup.js');
  return (window as unknown as { __LIVA_SETUP__: SetupWindowApi }).__LIVA_SETUP__;
}

async function flushMicrotasks(ticks = 6): Promise<void> {
  for (let i = 0; i < ticks; i += 1) {
    await Promise.resolve();
  }
}

describe('K67 — public/setup.js DOM tests (đủ 5 nhánh: profile, lỗi mạng, thiếu đĩa, huỷ, tiến độ)', () => {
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

  it('Nhánh 1 (Chọn profile): hiển thị danh sách profile, đổi sang full gọi lại setup:status và xử lý profile tuỳ biến / đủ model', async () => {
    const tauri = createMockTauri(async (cmd, args) => {
      if (cmd === 'native_ipc_call' && args?.command === 'setup:status') {
        const reqProfile = (args.payload as { profile?: string })?.profile ?? 'minimal';
        if (reqProfile === 'full') {
          return makeStatusPayload({
            profile: 'full',
            blocking: false,
            profiles: [
              ...makeStatusPayload().profiles,
              {
                id: 'custom-lab',
                totalBytes: 512 * 1024,
                missingBytes: 0,
                downloadableFiles: 1,
                missingDownloadableFiles: 0,
                manualFiles: 0,
              },
            ],
            missing: [
              { name: 'manual-voice.bin', downloadable: false, bytes: 1024 },
            ],
          });
        }
        return makeStatusPayload({ profile: reqProfile });
      }
      if (cmd === 'native_ipc_call' && args?.command === 'setup:paths') {
        return {
          resourceRoot: 'E:\\LIVA\\models',
          llmDir: 'E:\\LIVA\\models\\llm',
          dataDir: 'E:\\LIVA\\data',
          configFile: 'E:\\LIVA\\config.json',
        };
      }
      return {};
    });

    const api = await loadSetupScript();
    await flushMicrotasks();

    // Khởi tạo mặc định là minimal, render đủ 2 radio và thông tin nhóm/đường dẫn
    expect(api.getProfile()).toBe('minimal');
    const radiosBefore = document.querySelectorAll<HTMLInputElement>('input[name="setup-profile"]');
    expect(radiosBefore).toHaveLength(2);
    expect(radiosBefore[0].checked).toBe(true);
    expect(document.getElementById('danhsach')?.innerHTML).toContain('checksum mismatch');
    expect(document.getElementById('duongdan')?.textContent).toContain('Ổ còn trống: 42.00 GB');
    expect((document.getElementById('tai') as HTMLButtonElement).disabled).toBe(false);
    expect(document.getElementById('tai')?.textContent).toContain('Tải 2 file gói minimal (~512.0 MB)');

    // Chuyển sang gói `full` -> gọi lại `setup:status` với `{ profile: 'full' }`
    radiosBefore[1].checked = true;
    radiosBefore[1].dispatchEvent(new Event('change'));
    await flushMicrotasks();

    expect(api.getProfile()).toBe('full');
    expect(tauri.invoke).toHaveBeenCalledWith('native_ipc_call', {
      command: 'setup:status',
      payload: { profile: 'full' },
    });
    expect(document.getElementById('profile-list')?.textContent).toContain('Gói custom-lab');
    expect(document.getElementById('profile-list')?.textContent).toContain('512 KB');
    expect(document.getElementById('profile-list')?.textContent).toContain('đã đủ toàn bộ file tải được');
    expect(document.getElementById('profile-list')?.textContent).toContain('1 file tự chuẩn bị');
    expect(document.getElementById('mota')?.textContent).toContain('tính năng tuỳ chọn');
    expect(document.getElementById('ghichu')?.textContent).toContain('1 file phải tự chuẩn bị');
    expect((document.getElementById('tai') as HTMLButtonElement).disabled).toBe(true);

    // Chuyển sang profile đã đủ 100% file (missing = []) -> nút Tải thành "Đã đủ model", nút Bỏ qua thành "Đóng"
    tauri.invoke.mockImplementationOnce(async () =>
      makeStatusPayload({
        profile: 'unknown-id',
        blocking: false,
        missing: [],
        disk: { enough: true },
      }),
    );
    api.chonProfile('unknown-id');
    await api.veTrangThai();
    expect(api.getProfile()).toBe('minimal'); // fallback profiles[0].id khi id không có trong danh sách
    expect(document.getElementById('tai')?.textContent).toBe('Đã đủ model');
    expect((document.getElementById('tai') as HTMLButtonElement).disabled).toBe(true);
    expect(document.getElementById('bo')?.textContent).toBe('Đóng');
  });

  it('Nhánh 2 (Lỗi mạng): xử lý lỗi setup:status, lỗi setup:paths, lỗi kq.failed và exception từ native_ipc_call_stream', async () => {
    // 2a. Lỗi mạng khi gọi setup:status
    const tauriFailStatus = createMockTauri(async () => {
      throw new Error('ECONNRESET: mất kết nối mạng');
    });
    await loadSetupScript();
    await flushMicrotasks();
    expect(document.getElementById('mota')?.innerHTML).toContain('Không đọc được danh sách model');
    expect(document.getElementById('mota')?.innerHTML).toContain('ECONNRESET');
    expect(tauriFailStatus.invoke).toHaveBeenCalledTimes(1);

    // 2b. setup:paths lỗi không làm hỏng luồng chính; setup:fetch trả về kq.failed rồi lần sau reject hẳn
    let fetchAttempt = 0;
    const tauri = createMockTauri(async (cmd, args) => {
      if (cmd === 'native_ipc_call' && args?.command === 'setup:status') {
        return makeStatusPayload();
      }
      if (cmd === 'native_ipc_call' && args?.command === 'setup:paths') {
        throw new Error('paths unavailable');
      }
      if (cmd === 'native_ipc_call_stream' && args?.command === 'setup:fetch') {
        fetchAttempt += 1;
        if (fetchAttempt === 1) {
          return { failed: ['router.gguf: HTTP 503', 'vad.onnx: timeout'] };
        }
        throw new Error('socket hang up');
      }
      return {};
    });

    const api = await loadSetupScript();
    await flushMicrotasks();

    // Lần 1: một phần file tải hỏng -> hiển thị số file lỗi & giữ thông báo nối tiếp
    await api.tai();
    expect(tauri.unlisten).toHaveBeenCalledTimes(1);
    expect(document.getElementById('mota')?.textContent).toContain('LIVA còn thiếu model bắt buộc');
    // Kiểm tra thông điệp trước khi veTrangThai() chạy lại bằng cách chắn setup:status thất bại ở finally:
    tauri.invoke.mockImplementation(async (cmd, args) => {
      if (cmd === 'native_ipc_call_stream' && args?.command === 'setup:fetch') {
        return { failed: ['router.gguf: HTTP 503'] };
      }
      if (cmd === 'native_ipc_call' && args?.command === 'setup:status') {
        return makeStatusPayload({ missing: [{ name: 'router.gguf', downloadable: true, bytes: 1024 }] });
      }
      throw new Error('paths unavailable');
    });
    await api.tai();
    expect(document.getElementById('tiendo')?.innerHTML).toContain('router.gguf: HTTP 503');

    // Lần 2: native_ipc_call_stream ném ngoại lệ mạng -> catch ghi "Tải hỏng:" và finally mở khoá nút/radio
    tauri.invoke.mockImplementation(async (cmd, args) => {
      if (cmd === 'native_ipc_call_stream' && args?.command === 'setup:fetch') {
        throw new Error('socket hang up');
      }
      if (cmd === 'native_ipc_call' && args?.command === 'setup:status') {
        throw new Error('offline');
      }
      return {};
    });
    await api.tai();
    expect(document.getElementById('mota')?.innerHTML).toContain('Không đọc được danh sách model');
    expect((document.getElementById('huy') as HTMLButtonElement).hidden).toBe(true);
    const radios = document.querySelectorAll<HTMLInputElement>('input[name="setup-profile"]');
    radios.forEach((r) => expect(r.disabled).toBe(false));
  });

  it('Nhánh 3 (Thiếu chỗ trống ổ): hiển thị cảnh báo đĩa tuỳ chỉnh/mặc định, khoá nút Tải và ẩn cảnh báo khi đủ chỗ', async () => {
    let diskState: Record<string, unknown> = {
      enough: false,
      resourceFreeBytes: 800 * 1024 ** 2,
      warning: 'Ổ E: chỉ còn 800 MB, cần ít nhất 3.5 GB.',
    };
    createMockTauri(async (cmd, args) => {
      if (cmd === 'native_ipc_call' && args?.command === 'setup:status') {
        return makeStatusPayload({ disk: diskState });
      }
      if (cmd === 'native_ipc_call' && args?.command === 'setup:paths') {
        return { resourceRoot: 'E:\\m', llmDir: 'E:\\l', dataDir: 'E:\\d', configFile: 'E:\\c' };
      }
      return {};
    });

    const api = await loadSetupScript();
    await flushMicrotasks();

    const warnEl = document.getElementById('canhbao-dia') as HTMLElement;
    const taiBtn = document.getElementById('tai') as HTMLButtonElement;
    expect(warnEl.hidden).toBe(false);
    expect(warnEl.textContent).toBe('Ổ E: chỉ còn 800 MB, cần ít nhất 3.5 GB.');
    expect(taiBtn.disabled).toBe(true);

    // Không có chuỗi warning riêng -> dùng thông báo mặc định
    diskState = { enough: false, resourceFreeBytes: 100 * 1024 ** 2 };
    await api.veTrangThai();
    expect(warnEl.hidden).toBe(false);
    expect(warnEl.textContent).toContain('Không đủ chỗ trống trên ổ đĩa');
    expect(taiBtn.disabled).toBe(true);

    // Khi đã dọn đủ chỗ (enough: true) -> ẩn cảnh báo và mở lại nút Tải
    diskState = { enough: true, resourceFreeBytes: 25 * 1024 ** 3 };
    await api.veTrangThai();
    expect(warnEl.hidden).toBe(true);
    expect(warnEl.textContent).toBe('');
    expect(taiBtn.disabled).toBe(false);
  });

  it('Nhánh 4 (Nút huỷ) & Nhánh 5 (Tiến độ): cập nhật thanh tiến độ qua ipc-stream, khoá profile khi tải, huỷ tải & xử lý lỗi huỷ', async () => {
    let resolveStream!: (val: unknown) => void;
    let streamReqId = '';
    let cancelShouldFail = false;

    const tauri = createMockTauri(async (cmd, args) => {
      if (cmd === 'native_ipc_call' && args?.command === 'setup:status') {
        return makeStatusPayload();
      }
      if (cmd === 'native_ipc_call' && args?.command === 'setup:paths') {
        return { resourceRoot: 'E:\\m', llmDir: 'E:\\l', dataDir: 'E:\\d', configFile: 'E:\\c' };
      }
      if (cmd === 'native_ipc_call' && args?.command === 'setup:fetch' && (args.payload as { cancel?: boolean })?.cancel) {
        if (cancelShouldFail) {
          throw new Error('cancel channel closed');
        }
        return { cancelling: true };
      }
      if (cmd === 'native_ipc_call_stream' && args?.command === 'setup:fetch') {
        streamReqId = String(args.reqId);
        return new Promise((res) => {
          resolveStream = res;
        });
      }
      return {};
    });

    await loadSetupScript();
    await flushMicrotasks();

    const taiBtn = document.getElementById('tai') as HTMLButtonElement;
    const huyBtn = document.getElementById('huy') as HTMLButtonElement;
    const khoiTai = document.getElementById('khoitai') as HTMLElement;
    const thanh = document.getElementById('thanh') as HTMLProgressElement;
    const tienDo = document.getElementById('tiendo') as HTMLElement;

    // Bấm nút Tải -> bắt đầu tải, hiện nút Huỷ & thanh tiến độ, khoá radio chọn profile
    taiBtn.click();
    await flushMicrotasks();

    expect(streamReqId).toMatch(/^setup-\d+$/);
    expect(khoiTai.hidden).toBe(false);
    expect(huyBtn.hidden).toBe(false);
    expect(huyBtn.disabled).toBe(false);
    expect(taiBtn.disabled).toBe(true);
    const radiosDuring = document.querySelectorAll<HTMLInputElement>('input[name="setup-profile"]');
    radiosDuring.forEach((r) => expect(r.disabled).toBe(true));

    // Đổi radio lúc đang tải bị bỏ qua
    radiosDuring[1].dispatchEvent(new Event('change'));
    expect((window as unknown as { __LIVA_SETUP__: SetupWindowApi }).__LIVA_SETUP__.getProfile()).toBe('minimal');

    // Gửi sự kiện không có progress -> bỏ qua an toàn
    tauri.emitStream('ipc-stream:' + streamReqId, { data: { heartbeat: true } });
    expect(thanh.value).toBe(0);

    // Gửi sự kiện tiến độ overall_total = 0 -> thanh = 0% không chia cho 0 (NaN)
    tauri.emitStream('ipc-stream:' + streamReqId, {
      data: {
        progress: {
          index: 1,
          total_files: 2,
          dest: 'vad.onnx',
          overall_downloaded: 0,
          overall_total: 0,
        },
      },
    });
    expect(thanh.value).toBe(0);
    expect(tienDo.textContent).toContain('[1/2] vad.onnx');

    // Gửi sự kiện tiến độ thật 50% (1.00 GB / 2.00 GB)
    tauri.emitStream('ipc-stream:' + streamReqId, {
      data: {
        progress: {
          index: 1,
          total_files: 2,
          dest: 'router.gguf',
          overall_downloaded: 1024 ** 3,
          overall_total: 2 * 1024 ** 3,
        },
      },
    });
    expect(thanh.value).toBe(50);
    expect(tienDo.textContent).toBe('[1/2] router.gguf — 1.00 GB / 2.00 GB');

    // Bấm nút Huỷ tải -> nút đổi "Đang huỷ…" & gửi `setup:fetch { cancel: true }`
    huyBtn.click();
    await flushMicrotasks();
    expect(huyBtn.disabled).toBe(true);
    expect(huyBtn.textContent).toBe('Đang huỷ…');
    expect(tauri.invoke).toHaveBeenCalledWith('native_ipc_call', {
      command: 'setup:fetch',
      payload: { cancel: true },
    });

    // Luồng tải kết thúc với `{ cancelled: true }` -> gỡ listener, ẩn nút Huỷ, khôi phục radio
    resolveStream({ cancelled: true });
    await flushMicrotasks();
    expect(tauri.unlisten).toHaveBeenCalledTimes(1);
    expect(huyBtn.hidden).toBe(true);
    expect(huyBtn.textContent).toBe('Huỷ tải');
    expect(thanh.value).toBe(100);

    // Kiểm thêm trường hợp lệnh huỷ gặp lỗi mạng -> báo lỗi ngay tại `#tiendo`
    cancelShouldFail = true;
    await (window as unknown as { __LIVA_SETUP__: SetupWindowApi }).__LIVA_SETUP__.huyTai();
    expect(tienDo.textContent).toContain('Không gửi được lệnh huỷ');

    // Kiểm trường hợp tải thành công trọn vẹn (`{ cancelled: false, failed: [] }` -> "Tải xong.")
    const taiOkPromise = (window as unknown as { __LIVA_SETUP__: SetupWindowApi }).__LIVA_SETUP__.tai();
    await flushMicrotasks();
    resolveStream({ cancelled: false, failed: [] });
    await taiOkPromise;
    expect(tauri.unlisten).toHaveBeenCalledTimes(2);

    // Kiểm nút Bỏ qua (`#bo`) -> gọi open_dashboard (bỏ qua lỗi nếu có) và đóng cửa sổ
    const boBtn = document.getElementById('bo') as HTMLButtonElement;
    tauri.invoke.mockImplementationOnce(async () => {
      throw new Error('open_dashboard ignored');
    });
    boBtn.click();
    await flushMicrotasks();
    expect(tauri.invoke).toHaveBeenCalledWith('open_dashboard');
    expect(tauri.closeWindow).toHaveBeenCalledTimes(1);
  });

  it('hoạt động an toàn khi tải ngoài môi trường Tauri (không có window.__TAURI__)', async () => {
    const api = await loadSetupScript();
    expect(api.getProfile()).toBe('minimal');
    expect(document.getElementById('mota')?.textContent).toBe('Đang kiểm tra…');
  });
});
