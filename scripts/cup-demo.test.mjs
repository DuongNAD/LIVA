import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import path from 'node:path';
import test from 'node:test';

import {
  binarySupportsFlag,
  browserOpenSpec,
  buildDemoUrl,
  buildSimArgs,
  buildWsUpgradeRequest,
  encodeWsClientFrame,
  extractCupSessionToken,
  formatReadyBanner,
  parseArgs,
  parseSimOutputLine,
  resolveBinaryPaths,
  stripAnsi,
  tryDecodeWsFrame,
  verifyWsUpgradeResponse,
} from './cup-demo.mjs';

test('parseArgs: áp dụng mặc định an toàn và đọc đúng các cờ tuỳ chọn', () => {
  const defaults = parseArgs([], '/repo');
  assert.equal(defaults.bridgePort, 9444);
  assert.equal(defaults.simPort, 0);
  assert.equal(defaults.profile, 'default');
  assert.equal(defaults.manualPair, false);
  assert.equal(defaults.noOpen, false);
  assert.equal(defaults.smoke, false);
  assert.equal(defaults.webDir, path.join('/repo', 'liva-ui', 'dist'));

  const custom = parseArgs(
    ['--bridge-port', '9555', '--sim-port=9666', '--profile', 'pi', '--smoke', '--release'],
    '/repo'
  );
  assert.equal(custom.bridgePort, 9555);
  assert.equal(custom.simPort, 9666);
  assert.equal(custom.profile, 'pi');
  assert.equal(custom.smoke, true);
  assert.equal(custom.noOpen, true);
  assert.equal(custom.release, true);
});

test('parseArgs: từ chối cổng sai, profile lạ, hoặc thiếu cặp --wav/--visemes', () => {
  assert.throws(() => parseArgs(['--bridge-port', '0']), /1\.\.65535/);
  assert.throws(() => parseArgs(['--bridge-port', '70000']), /1\.\.65535/);
  assert.throws(() => parseArgs(['--sim-port', 'abc']), /cổng hợp lệ/);
  assert.throws(() => parseArgs(['--profile', 'desktop']), /default.*pi/);
  assert.throws(() => parseArgs(['--wav', 'a.wav']), /--wav và --visemes/);
  assert.throws(() => parseArgs(['--rebuild', '--skip-build']), /đồng thời/);
  assert.throws(() => parseArgs(['--unknown-flag']), /không được hỗ trợ/);
});

test('stripAnsi và parseSimOutputLine: bóc màu ANSI và chỉ nhận loopback 127.0.0.1', () => {
  const fp = 'a1'.repeat(32);
  let state = { serverFp: null, pairingCode: null, simPort: null };
  state = parseSimOutputLine(
    `\x1b[2m2026-12-05T03:00:00Z\x1b[0m \x1b[32mINFO\x1b[0m \x1b[3mserver_fp\x1b[0m=${fp} chứng chỉ sẵn sàng`,
    state
  );
  state = parseSimOutputLine(
    `INFO \x1b[3mpairing_code\x1b[0m=482-915 ttl_secs=120 qr_uri=liva-pair://127.0.0.1:41234`,
    state
  );
  state = parseSimOutputLine(`INFO addr=0.0.0.0:9999 không được phép`, state);
  assert.equal(state.simPort, null);

  state = parseSimOutputLine(`INFO \x1b[3maddr\x1b[0m=127.0.0.1:41234 liva-sim sẵn sàng`, state);
  assert.equal(stripAnsi('\x1b[31mhi\x1b[0m'), 'hi');
  assert.equal(state.serverFp, fp);
  assert.equal(state.pairingCode, '482-915');
  assert.equal(state.simPort, 41234);
});

test('extractCupSessionToken: trích đúng token từ meta và chặn token rỗng/lỗi', () => {
  const token = '0123456789abcdef0123456789abcdef';
  const html1 = `<html><head><meta name="liva-cup-token" content="${token}" /></head></html>`;
  const html2 = `<html><head><meta content='${token}' name='liva-cup-token'></head></html>`;
  assert.equal(extractCupSessionToken(html1), token);
  assert.equal(extractCupSessionToken(html2), token);

  assert.throws(() => extractCupSessionToken('<html><head></head></html>'), /Không tìm thấy/);
  assert.throws(
    () => extractCupSessionToken('<meta name="liva-cup-token" content="" />'),
    /rỗng hoặc chứa ký tự không hợp lệ/
  );
  assert.throws(
    () => extractCupSessionToken('<meta name="liva-cup-token" content="bad token with space!" />'),
    /rỗng hoặc chứa ký tự không hợp lệ/
  );
});

test('buildDemoUrl & browserOpenSpec: chỉ tạo và mở URL trang cốc loopback', () => {
  assert.equal(buildDemoUrl(9444, 'default'), 'http://127.0.0.1:9444/cup.html');
  assert.equal(buildDemoUrl(9444, 'pi'), 'http://127.0.0.1:9444/cup.html?profile=pi');
  assert.throws(() => buildDemoUrl(0, 'default'), /không hợp lệ/);

  assert.deepEqual(browserOpenSpec('http://127.0.0.1:9444/cup.html', 'darwin'), {
    command: 'open',
    args: ['http://127.0.0.1:9444/cup.html'],
  });
  assert.deepEqual(browserOpenSpec('http://127.0.0.1:9444/cup.html?profile=pi', 'win32'), {
    command: 'rundll32.exe',
    args: ['url.dll,FileProtocolHandler', 'http://127.0.0.1:9444/cup.html?profile=pi'],
  });
  assert.deepEqual(browserOpenSpec('http://127.0.0.1:9444/cup.html', 'linux'), {
    command: 'xdg-open',
    args: ['http://127.0.0.1:9444/cup.html'],
  });
  assert.throws(() => browserOpenSpec('https://example.com/cup.html', 'darwin'), /Từ chối mở URL/);
  assert.throws(() => browserOpenSpec('http://127.0.0.1:9444/other.html', 'darwin'), /Từ chối mở URL/);
});

test('WebSocket handshake & RFC 6455 frame encode/decode: kiểm soát subprotocol không echo token', () => {
  const token = 'fedcba9876543210fedcba9876543210';
  const wsKey = Buffer.from('0123456789abcdef').toString('base64');
  const req = buildWsUpgradeRequest({ port: 9444, wsKey, token });
  assert.match(req, /^GET \/ws HTTP\/1\.1\r\n/);
  assert.match(req, /\r\nOrigin: http:\/\/127\.0\.0\.1:9444\r\n/);
  assert.match(req, new RegExp(`Sec-WebSocket-Protocol: liva-cup-v1, liva-token\\.${token}\r\n`));

  const accept = crypto
    .createHash('sha1')
    .update(`${wsKey}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`)
    .digest('base64');
  const okHeaders = [
    'HTTP/1.1 101 Switching Protocols',
    'Upgrade: websocket',
    'Connection: Upgrade',
    `Sec-WebSocket-Accept: ${accept}`,
    'Sec-WebSocket-Protocol: liva-cup-v1',
  ].join('\r\n');
  assert.doesNotThrow(() => verifyWsUpgradeResponse(okHeaders, wsKey));

  const leakedTokenHeaders = okHeaders.replace(
    'Sec-WebSocket-Protocol: liva-cup-v1',
    `Sec-WebSocket-Protocol: liva-token.${token}`
  );
  assert.throws(() => verifyWsUpgradeResponse(leakedTokenHeaders, wsKey), /chứa token phiên/);

  const payload = Buffer.from(JSON.stringify({ type: 'get_status', extra: 'x'.repeat(200) }), 'utf8');
  const encoded = encodeWsClientFrame(0x1, payload, Buffer.from([1, 2, 3, 4]));
  assert.equal(tryDecodeWsFrame(encoded.subarray(0, 3)), null);
  const decoded = tryDecodeWsFrame(encoded);
  assert.ok(decoded);
  assert.equal(decoded.frame.fin, true);
  assert.equal(decoded.frame.opcode, 0x1);
  assert.equal(decoded.frame.payload.toString('utf8'), payload.toString('utf8'));
  assert.equal(decoded.rest.length, 0);
});

test('resolveBinaryPaths & formatReadyBanner: tôn trọng CARGO_TARGET_DIR và không lộ bí mật', () => {
  const expectedTarget = path.resolve('/repo', '/custom/target');
  const bins = resolveBinaryPaths(
    { release: true, simBin: null, bridgeBin: null },
    { CARGO_TARGET_DIR: '/custom/target' },
    '/repo',
    'win32'
  );
  assert.equal(bins.simBin, path.join(expectedTarget, 'release', 'liva-sim.exe'));
  assert.equal(bins.bridgeBin, path.join(expectedTarget, 'release', 'liva-cup-bridge.exe'));

  const fullFp = 'abcdef0123456789'.repeat(4);
  const banner = formatReadyBanner({
    url: 'http://127.0.0.1:9444/cup.html',
    simPort: 45123,
    bridgePort: 9444,
    paired: true,
    profile: 'default',
    serverFp: fullFp,
  });
  assert.match(
    banner,
    /CUP_DEMO_READY url=http:\/\/127\.0\.0\.1:9444\/cup\.html sim_addr=127\.0\.0\.1:45123 bridge_addr=127\.0\.0\.1:9444 paired=true profile=default fp_prefix=abcdef012345/
  );
  assert.equal(banner.includes(fullFp), false);
});

test('buildSimArgs & binarySupportsFlag: tự thêm --print-pin cho liva-sim hậu SEC-CUP-06 và giữ tương thích bản cũ', () => {
  const withFlag = buildSimArgs({ simPort: 0, wav: null, visemes: null }, { supportsPrintPin: true });
  assert.deepEqual(withFlag, ['--bind', '127.0.0.1:0', '--tls', '--pair', '--print-pin']);

  const withWav = buildSimArgs(
    { simPort: 9443, wav: '/tmp/a.wav', visemes: '/tmp/a.json' },
    { supportsPrintPin: true }
  );
  assert.deepEqual(withWav, [
    '--bind',
    '127.0.0.1:9443',
    '--tls',
    '--pair',
    '--print-pin',
    '--wav',
    '/tmp/a.wav',
    '--visemes',
    '/tmp/a.json',
  ]);

  const legacy = buildSimArgs({ simPort: 0, wav: null, visemes: null }, { supportsPrintPin: false });
  assert.deepEqual(legacy, ['--bind', '127.0.0.1:0', '--tls', '--pair']);
  assert.equal(legacy.includes('--print-pin'), false);

  assert.equal(
    binarySupportsFlag('/bin/liva-sim', '--print-pin', () => 'Usage: liva-sim\n  --print-pin  In mã PIN'),
    true
  );
  assert.equal(
    binarySupportsFlag('/bin/liva-sim', '--print-pin', () => 'Usage: liva-sim\n  --tls\n  --pair'),
    false
  );
  assert.equal(
    binarySupportsFlag('/bin/liva-sim', '--print-pin', () => {
      const err = new Error('exit 2');
      err.stderr = 'options: --print-pin';
      throw err;
    }),
    true
  );
  assert.equal(
    binarySupportsFlag('/bin/missing', '--print-pin', () => {
      throw new Error('ENOENT');
    }),
    false
  );

  // Xác minh parseSimOutputLine đọc đúng dòng stderr SEC-CUP-06 [DEV-SIM-ONLY]
  const parsed = parseSimOutputLine(
    '[DEV-SIM-ONLY] pairing_code=654-321 ttl_secs=120 qr_uri=liva-cup://pair?host=127.0.0.1&port=49123&fp=abc&code=654321'
  );
  assert.equal(parsed.pairingCode, '654-321');
});
