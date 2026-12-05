import assert from 'node:assert/strict';
import path from 'node:path';
import test from 'node:test';
import {
  encodeMicInFrame,
  extractSessionToken,
  makeTestSpeechSamples,
  parseArgs,
  parseSimOutput,
  resolveChromiumExecutable,
  stripAnsi,
} from './cup-e2e-playwright.mjs';

test('parseArgs áp giá trị mặc định và đọc đúng các cờ tuỳ chọn', () => {
  const def = parseArgs([], '/repo');
  assert.equal(def.bridgePort, 9444);
  assert.equal(def.simPort, 0);
  assert.equal(def.skipBuild, false);
  assert.equal(def.rebuild, false);
  assert.equal(def.webDir, path.join('/repo', 'liva-ui', 'dist'));

  const custom = parseArgs(
    [
      '--bridge-port',
      '9555',
      '--sim-port=19443',
      '--skip-build',
      '--timeout-ms=45000',
      '--screenshot-dir',
      './shots',
    ],
    '/repo',
  );
  assert.equal(custom.bridgePort, 9555);
  assert.equal(custom.simPort, 19443);
  assert.equal(custom.skipBuild, true);
  assert.equal(custom.timeoutMs, 45000);
  assert.equal(custom.screenshotDir, path.resolve('./shots'));
});

test('parseArgs từ chối cổng không hợp lệ và cờ lạ', () => {
  assert.throws(() => parseArgs(['--bridge-port', '0']), /1\.\.65535/);
  assert.throws(() => parseArgs(['--bridge-port', 'abc']), /số cổng hợp lệ/);
  assert.throws(() => parseArgs(['--timeout-ms', '500']), /3000\.\.180000/);
  assert.throws(() => parseArgs(['--unknown-flag']), /không hỗ trợ/);
});

test('encodeMicInFrame tạo đúng header 12 byte LE + payload u64 timestamp + PCM16 LE', () => {
  const samples = [0, 1000, -1000, 40000, -40000];
  const frame = encodeMicInFrame(7, samples, 1_700_000_000_123n);
  assert.equal(frame.length, 12 + 8 + samples.length * 2);
  assert.equal(frame[0], 1); // PROTOCOL_VERSION_MAJOR
  assert.equal(frame[1], 0x01); // FrameType.MIC_IN
  assert.equal(frame.readUInt16LE(2), 0); // flags = 0
  assert.equal(frame.readUInt32LE(4), 7); // seq_id
  assert.equal(frame.readUInt32LE(8), 8 + samples.length * 2); // payload_len
  assert.equal(frame.readBigUInt64LE(12), 1_700_000_000_123n);
  assert.equal(frame.readInt16LE(20), 0);
  assert.equal(frame.readInt16LE(22), 1000);
  assert.equal(frame.readInt16LE(24), -1000);
  assert.equal(frame.readInt16LE(26), 32767); // clamped
  assert.equal(frame.readInt16LE(28), -32768); // clamped

  assert.throws(() => encodeMicInFrame(1, []), /ít nhất 1 mẫu/);
  const wave = makeTestSpeechSamples(320);
  assert.equal(wave.length, 320);
});

test('extractSessionToken đọc đúng token meta dù thứ tự thuộc tính đổi', () => {
  assert.equal(
    extractSessionToken('<head><meta name="liva-cup-token" content="abc123._-XYZ" /></head>'),
    'abc123._-XYZ',
  );
  assert.equal(
    extractSessionToken('<meta content="tok999" name="liva-cup-token">'),
    'tok999',
  );
  assert.throws(() => extractSessionToken('<meta name="liva-cup-token" content="" />'), /Không tìm thấy token/);
});

test('parseSimOutput lọc ANSI và trích đúng addr cùng mã PIN 6 số', () => {
  const raw = '\u001b[32mINFO\u001b[0m liva-sim sẵn sàng addr=127.0.0.1:54321 pairing_code=482-910';
  assert.equal(stripAnsi(raw), 'INFO liva-sim sẵn sàng addr=127.0.0.1:54321 pairing_code=482-910');
  const parsed = parseSimOutput(raw);
  assert.deepEqual(parsed, { addr: '127.0.0.1:54321', pin: '482910' });

  const qrLog = parseSimOutput(
    'INFO liva_sim: qr_uri=liva-pair://v1?host=127.0.0.1&port=58675&fp=abc&code=312500\naddr=127.0.0.1:58675',
  );
  assert.deepEqual(qrLog, { addr: '127.0.0.1:58675', pin: '312500' });

  const pinText = parseSimOutput('liva-sim listening on 127.0.0.1:49000\nPIN ghép đôi: 019-283\n');
  assert.deepEqual(pinText, { addr: '127.0.0.1:49000', pin: '019283' });
});

test('resolveChromiumExecutable ưu tiên ENV rồi Playwright mặc định rồi cache ms-playwright', () => {
  const fromEnv = resolveChromiumExecutable({
    env: { PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH: '/custom/chrome' },
    existsSync: (p) => p === '/custom/chrome',
  });
  assert.equal(fromEnv, '/custom/chrome');

  assert.throws(
    () =>
      resolveChromiumExecutable({
        env: { PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH: '/missing/chrome' },
        existsSync: () => false,
      }),
    /không tồn tại/,
  );

  const fromDefault = resolveChromiumExecutable({
    env: {},
    playwrightExecutablePath: '/pw/default/chrome',
    existsSync: (p) => p === '/pw/default/chrome',
  });
  assert.equal(fromDefault, '/pw/default/chrome');

  const cachedMac =
    '/Users/demo/Library/Caches/ms-playwright/chromium-1234/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing';
  const fromCacheMac = resolveChromiumExecutable({
    env: {},
    platform: 'darwin',
    homeDir: '/Users/demo',
    playwrightExecutablePath: '/pw/missing',
    existsSync: (p) => p === '/Users/demo/Library/Caches/ms-playwright' || p === cachedMac,
    readdirSync: () => ['chromium-1234'],
  });
  assert.equal(fromCacheMac, cachedMac);

  const cachedWin = 'C:\\Users\\demo\\AppData\\Local\\ms-playwright\\chromium-1223\\chrome-win64\\chrome.exe';
  const fromCacheWin = resolveChromiumExecutable({
    env: { LOCALAPPDATA: 'C:\\Users\\demo\\AppData\\Local' },
    platform: 'win32',
    homeDir: 'C:\\Users\\demo',
    playwrightExecutablePath: 'C:\\pw\\missing\\chrome.exe',
    existsSync: (p) => p === 'C:\\Users\\demo\\AppData\\Local\\ms-playwright' || p === cachedWin,
    readdirSync: () => ['chromium-1223'],
  });
  assert.equal(fromCacheWin, cachedWin);

  const cachedLinux = '/home/demo/.cache/ms-playwright/chromium-1223/chrome-linux64/chrome';
  const fromCacheLinux = resolveChromiumExecutable({
    env: {},
    platform: 'linux',
    homeDir: '/home/demo',
    playwrightExecutablePath: '/pw/missing',
    existsSync: (p) => p === '/home/demo/.cache/ms-playwright' || p === cachedLinux,
    readdirSync: () => ['chromium-1223'],
  });
  assert.equal(fromCacheLinux, cachedLinux);
});
