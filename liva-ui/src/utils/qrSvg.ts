/**
 * qrSvg.ts — Bộ sinh mã QR chuẩn ISO/IEC 18004 (Byte mode, ECC M, V1–V10) thuần TypeScript
 * =========================================================================================
 * Không phụ thuộc gói bên ngoài và chạy 100% ngoại tuyến trong WebView để hiển thị
 * `qrUri` ghép đôi Cốc (`liva-pair://v1?...`) mà không gửi bí mật ra bất kỳ dịch vụ nào.
 */

export interface QrMatrix {
  version: number;
  size: number;
  /** Mảng phẳng size × size, `true` = module tối. */
  modules: boolean[];
}

export interface QrSvgRender {
  version: number;
  size: number;
  viewBox: string;
  path: string;
}

interface VersionSpec {
  version: number;
  totalCodewords: number;
  ecPerBlock: number;
  blocks: ReadonlyArray<readonly [count: number, dataCodewords: number]>;
  alignment: readonly number[];
}

// ISO/IEC 18004 Table 9 (Error Correction Level M) + Annex E (Alignment centers)
const VERSION_SPECS: readonly VersionSpec[] = [
  { version: 1, totalCodewords: 26, ecPerBlock: 10, blocks: [[1, 16]], alignment: [] },
  { version: 2, totalCodewords: 44, ecPerBlock: 16, blocks: [[1, 28]], alignment: [6, 18] },
  { version: 3, totalCodewords: 70, ecPerBlock: 26, blocks: [[1, 44]], alignment: [6, 22] },
  { version: 4, totalCodewords: 100, ecPerBlock: 18, blocks: [[2, 32]], alignment: [6, 26] },
  { version: 5, totalCodewords: 134, ecPerBlock: 24, blocks: [[2, 43]], alignment: [6, 30] },
  { version: 6, totalCodewords: 172, ecPerBlock: 16, blocks: [[4, 27]], alignment: [6, 34] },
  { version: 7, totalCodewords: 196, ecPerBlock: 18, blocks: [[4, 31]], alignment: [6, 22, 38] },
  { version: 8, totalCodewords: 242, ecPerBlock: 22, blocks: [[2, 38], [2, 39]], alignment: [6, 24, 42] },
  { version: 9, totalCodewords: 292, ecPerBlock: 22, blocks: [[3, 36], [2, 37]], alignment: [6, 26, 46] },
  { version: 10, totalCodewords: 346, ecPerBlock: 26, blocks: [[4, 43], [1, 44]], alignment: [6, 28, 50] },
];

const GF_EXP = new Uint8Array(512);
const GF_LOG = new Uint8Array(256);
(() => {
  let x = 1;
  for (let i = 0; i < 255; i += 1) {
    GF_EXP[i] = x;
    GF_LOG[x] = i;
    x <<= 1;
    if (x & 0x100) x ^= 0x11d;
  }
  for (let i = 255; i < 512; i += 1) {
    GF_EXP[i] = GF_EXP[i - 255];
  }
})();

const gfMul = (a: number, b: number): number => (a === 0 || b === 0 ? 0 : GF_EXP[GF_LOG[a] + GF_LOG[b]]);

function rsGenerator(degree: number): Uint8Array {
  let poly = new Uint8Array([1]);
  for (let i = 0; i < degree; i += 1) {
    const next = new Uint8Array(poly.length + 1);
    const root = GF_EXP[i];
    for (let j = 0; j < poly.length; j += 1) {
      next[j] ^= poly[j];
      next[j + 1] ^= gfMul(poly[j], root);
    }
    poly = next;
  }
  return poly;
}

function rsRemainder(data: Uint8Array, ecCount: number): Uint8Array {
  const gen = rsGenerator(ecCount);
  const rem = new Uint8Array(ecCount);
  for (let i = 0; i < data.length; i += 1) {
    const factor = data[i] ^ rem[0];
    rem.copyWithin(0, 1);
    rem[ecCount - 1] = 0;
    if (factor !== 0) {
      for (let j = 0; j < ecCount; j += 1) {
        rem[j] ^= gfMul(gen[j + 1], factor);
      }
    }
  }
  return rem;
}

function dataCapacityBytes(spec: VersionSpec): number {
  return spec.blocks.reduce((sum, [count, cw]) => sum + count * cw, 0);
}

function maxPayloadBytes(spec: VersionSpec): number {
  const countBits = spec.version >= 10 ? 16 : 8;
  const totalBits = dataCapacityBytes(spec) * 8;
  return Math.floor((totalBits - 4 - countBits) / 8);
}

function selectSpec(byteLength: number): VersionSpec {
  for (const spec of VERSION_SPECS) {
    if (byteLength <= maxPayloadBytes(spec)) return spec;
  }
  throw new Error(`QR payload exceeds maximum supported length (${maxPayloadBytes(VERSION_SPECS[VERSION_SPECS.length - 1])} bytes)`);
}

function encodeDataCodewords(bytes: Uint8Array, spec: VersionSpec): Uint8Array {
  const cap = dataCapacityBytes(spec);
  const bits: number[] = [];
  const pushBits = (val: number, len: number) => {
    for (let i = len - 1; i >= 0; i -= 1) {
      bits.push((val >>> i) & 1);
    }
  };

  // Byte mode indicator (0100) + character count indicator
  pushBits(0b0100, 4);
  pushBits(bytes.length, spec.version >= 10 ? 16 : 8);
  for (let i = 0; i < bytes.length; i += 1) {
    pushBits(bytes[i], 8);
  }

  const maxBits = cap * 8;
  const terminator = Math.min(4, maxBits - bits.length);
  for (let i = 0; i < terminator; i += 1) bits.push(0);
  while (bits.length % 8 !== 0) bits.push(0);

  const out = new Uint8Array(cap);
  const byteCount = bits.length / 8;
  for (let i = 0; i < byteCount; i += 1) {
    let b = 0;
    for (let j = 0; j < 8; j += 1) b = (b << 1) | bits[i * 8 + j];
    out[i] = b;
  }

  let padToggle = 0;
  for (let i = byteCount; i < cap; i += 1) {
    out[i] = padToggle === 0 ? 0xec : 0x11;
    padToggle ^= 1;
  }
  return out;
}

function interleaveBlocks(data: Uint8Array, spec: VersionSpec): Uint8Array {
  const dataBlocks: Uint8Array[] = [];
  const ecBlocks: Uint8Array[] = [];
  let offset = 0;
  for (const [count, cw] of spec.blocks) {
    for (let i = 0; i < count; i += 1) {
      const slice = data.subarray(offset, offset + cw);
      offset += cw;
      dataBlocks.push(slice);
      ecBlocks.push(rsRemainder(slice, spec.ecPerBlock));
    }
  }

  const maxDataLen = Math.max(...dataBlocks.map((b) => b.length));
  const out = new Uint8Array(spec.totalCodewords);
  let pos = 0;
  for (let i = 0; i < maxDataLen; i += 1) {
    for (const block of dataBlocks) {
      if (i < block.length) out[pos++] = block[i];
    }
  }
  for (let i = 0; i < spec.ecPerBlock; i += 1) {
    for (const ec of ecBlocks) {
      out[pos++] = ec[i];
    }
  }
  return out;
}

export function computeFormatBits(mask: number): number {
  // ECC level M = 0b00
  const data = (0b00 << 3) | (mask & 0b111);
  let rem = data << 10;
  for (let i = 14; i >= 10; i -= 1) {
    if ((rem >>> i) & 1) rem ^= 0x537 << (i - 10);
  }
  return ((data << 10) | rem) ^ 0x5412;
}

export function computeVersionBits(version: number): number {
  let rem = version << 12;
  for (let i = 17; i >= 12; i -= 1) {
    if ((rem >>> i) & 1) rem ^= 0x1f25 << (i - 12);
  }
  return (version << 12) | rem;
}

function buildFunctionGrid(spec: VersionSpec): { size: number; modules: boolean[]; isFunc: boolean[] } {
  const size = 21 + 4 * (spec.version - 1);
  const modules = new Array<boolean>(size * size).fill(false);
  const isFunc = new Array<boolean>(size * size).fill(false);

  const setFunc = (r: number, c: number, dark: boolean) => {
    if (r < 0 || r >= size || c < 0 || c >= size) return;
    const idx = r * size + c;
    modules[idx] = dark;
    isFunc[idx] = true;
  };

  // Finder patterns + 1-module quiet separator
  const drawFinder = (top: number, left: number) => {
    for (let dr = -1; dr <= 7; dr += 1) {
      for (let dc = -1; dc <= 7; dc += 1) {
        const r = top + dr;
        const c = left + dc;
        if (r < 0 || r >= size || c < 0 || c >= size) continue;
        const dist = Math.max(Math.abs(dr - 3), Math.abs(dc - 3));
        const dark = dist !== 2 && dist !== 4;
        setFunc(r, c, dark);
      }
    }
  };
  drawFinder(0, 0);
  drawFinder(0, size - 7);
  drawFinder(size - 7, 0);

  // Timing patterns
  for (let i = 8; i < size - 8; i += 1) {
    setFunc(6, i, i % 2 === 0);
    setFunc(i, 6, i % 2 === 0);
  }

  // Alignment patterns
  const centers = spec.alignment;
  for (let i = 0; i < centers.length; i += 1) {
    for (let j = 0; j < centers.length; j += 1) {
      const isCorner =
        (i === 0 && j === 0) ||
        (i === 0 && j === centers.length - 1) ||
        (i === centers.length - 1 && j === 0);
      if (isCorner) continue;
      const cr = centers[i];
      const cc = centers[j];
      for (let dr = -2; dr <= 2; dr += 1) {
        for (let dc = -2; dc <= 2; dc += 1) {
          const dist = Math.max(Math.abs(dr), Math.abs(dc));
          setFunc(cr + dr, cc + dc, dist !== 1);
        }
      }
    }
  }

  // Reserve format info strips + fixed dark module
  for (let i = 0; i <= 8; i += 1) {
    if (i !== 6) {
      setFunc(8, i, false);
      setFunc(i, 8, false);
    }
  }
  for (let i = 0; i < 8; i += 1) {
    setFunc(8, size - 1 - i, false);
    if (i < 7) setFunc(size - 1 - i, 8, false);
  }
  setFunc(size - 8, 8, true);

  // Version info blocks (versions >= 7)
  if (spec.version >= 7) {
    const vBits = computeVersionBits(spec.version);
    for (let i = 0; i < 18; i += 1) {
      const dark = ((vBits >>> i) & 1) === 1;
      const a = Math.floor(i / 3);
      const b = size - 11 + (i % 3);
      setFunc(a, b, dark);
      setFunc(b, a, dark);
    }
  }

  return { size, modules, isFunc };
}

function drawFormatInfo(modules: boolean[], size: number, mask: number) {
  const bits = computeFormatBits(mask);
  // Around top-left finder
  for (let i = 0; i <= 5; i += 1) modules[i * size + 8] = ((bits >>> i) & 1) === 1;
  modules[7 * size + 8] = ((bits >>> 6) & 1) === 1;
  modules[8 * size + 8] = ((bits >>> 7) & 1) === 1;
  modules[8 * size + 7] = ((bits >>> 8) & 1) === 1;
  for (let i = 9; i < 15; i += 1) modules[8 * size + (14 - i)] = ((bits >>> i) & 1) === 1;

  // Split across top-right & bottom-left
  for (let i = 0; i < 8; i += 1) modules[8 * size + (size - 1 - i)] = ((bits >>> i) & 1) === 1;
  for (let i = 8; i < 15; i += 1) modules[(size - 15 + i) * size + 8] = ((bits >>> i) & 1) === 1;
}

function maskBit(mask: number, r: number, c: number): boolean {
  switch (mask) {
    case 0: return (r + c) % 2 === 0;
    case 1: return r % 2 === 0;
    case 2: return c % 3 === 0;
    case 3: return (r + c) % 3 === 0;
    case 4: return (Math.floor(r / 2) + Math.floor(c / 3)) % 2 === 0;
    case 5: return ((r * c) % 2) + ((r * c) % 3) === 0;
    case 6: return (((r * c) % 2) + ((r * c) % 3)) % 2 === 0;
    default: return (((r + c) % 2) + ((r * c) % 3)) % 2 === 0;
  }
}

function placeCodewords(
  baseModules: boolean[],
  isFunc: boolean[],
  size: number,
  codewords: Uint8Array,
  mask: number,
): boolean[] {
  const modules = baseModules.slice();
  let bitIndex = 0;
  const totalBits = codewords.length * 8;
  let upward = true;

  for (let right = size - 1; right >= 1; right -= 2) {
    if (right === 6) right = 5;
    for (let step = 0; step < size; step += 1) {
      const r = upward ? size - 1 - step : step;
      for (let dc = 0; dc < 2; dc += 1) {
        const c = right - dc;
        const idx = r * size + c;
        if (isFunc[idx]) continue;
        let dark = false;
        if (bitIndex < totalBits) {
          dark = ((codewords[bitIndex >>> 3] >>> (7 - (bitIndex & 7))) & 1) === 1;
          bitIndex += 1;
        }
        modules[idx] = maskBit(mask, r, c) ? !dark : dark;
      }
    }
    upward = !upward;
  }
  drawFormatInfo(modules, size, mask);
  return modules;
}

function penaltyScore(modules: boolean[], size: number): number {
  let score = 0;
  let darkCount = 0;

  // N1 (runs >= 5) + N3 (finder-like 1:1:3:1:1 with 4 light) in rows & cols
  const evalLine = (get: (i: number) => boolean) => {
    let runColor = get(0);
    let runLen = 1;
    let history = runColor ? 1 : 0;
    for (let i = 1; i < size; i += 1) {
      const bit = get(i);
      if (bit === runColor) {
        runLen += 1;
        if (runLen === 5) score += 3;
        else if (runLen > 5) score += 1;
      } else {
        runColor = bit;
        runLen = 1;
      }
      history = ((history << 1) | (bit ? 1 : 0)) & 0x7ff;
      if (i >= 10 && (history === 0b10111010000 || history === 0b00001011101)) {
        score += 40;
      }
    }
  };

  for (let r = 0; r < size; r += 1) {
    evalLine((c) => modules[r * size + c]);
    evalLine((c) => modules[c * size + r]);
    for (let c = 0; c < size; c += 1) {
      const v = modules[r * size + c];
      if (v) darkCount += 1;
      if (
        r + 1 < size &&
        c + 1 < size &&
        v === modules[r * size + c + 1] &&
        v === modules[(r + 1) * size + c] &&
        v === modules[(r + 1) * size + c + 1]
      ) {
        score += 3;
      }
    }
  }

  // N4: dark/light balance
  const ratio = (darkCount * 100) / (size * size);
  const k = Math.floor(Math.abs(ratio - 50) / 5);
  score += k * 10;
  return score;
}

export function encodeQrMatrix(text: string): QrMatrix {
  if (!text) {
    throw new Error('QR payload must not be empty');
  }
  const bytes = new TextEncoder().encode(text);
  const spec = selectSpec(bytes.length);
  const data = encodeDataCodewords(bytes, spec);
  const codewords = interleaveBlocks(data, spec);
  const { size, modules: baseModules, isFunc } = buildFunctionGrid(spec);

  let bestMask = 0;
  let bestModules = placeCodewords(baseModules, isFunc, size, codewords, 0);
  let bestScore = penaltyScore(bestModules, size);
  for (let mask = 1; mask < 8; mask += 1) {
    const candidate = placeCodewords(baseModules, isFunc, size, codewords, mask);
    const score = penaltyScore(candidate, size);
    if (score < bestScore) {
      bestScore = score;
      bestMask = mask;
      bestModules = candidate;
    }
  }

  // Keep bestMask referenced cleanly (format bits already drawn inside placeCodewords)
  void bestMask;
  return { version: spec.version, size, modules: bestModules };
}

export function renderQrSvg(text: string, quietZone = 4): QrSvgRender {
  const { version, size, modules } = encodeQrMatrix(text);
  const margin = Math.max(0, Math.floor(quietZone));
  const fullSize = size + margin * 2;
  const parts: string[] = [];

  for (let r = 0; r < size; r += 1) {
    let c = 0;
    while (c < size) {
      if (!modules[r * size + c]) {
        c += 1;
        continue;
      }
      const start = c;
      while (c < size && modules[r * size + c]) c += 1;
      const runWidth = c - start;
      parts.push(`M${start + margin},${r + margin}h${runWidth}v1h-${runWidth}z`);
    }
  }

  return {
    version,
    size: fullSize,
    viewBox: `0 0 ${fullSize} ${fullSize}`,
    path: parts.join(''),
  };
}
