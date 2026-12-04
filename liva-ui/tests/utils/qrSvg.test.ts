import { describe, it, expect } from 'vitest';
import {
  computeFormatBits,
  computeVersionBits,
  encodeQrMatrix,
  renderQrSvg,
} from '../../src/utils/qrSvg';

describe('qrSvg — ISO/IEC 18004 offline QR generator (ECC M, V1–V10)', () => {
  it('computes exact ISO/IEC 18004 BCH version info constants for V7–V10 and format bits for ECC M', () => {
    // ISO/IEC 18004 Annex D standard constants
    expect(computeVersionBits(7)).toBe(0x07c94);
    expect(computeVersionBits(8)).toBe(0x085bc);
    expect(computeVersionBits(9)).toBe(0x09a99);
    expect(computeVersionBits(10)).toBe(0x0a4d3);

    // ISO/IEC 18004 Annex C format info for ECC M (00) + mask 0 = 101010000010010 (0x5412)
    expect(computeFormatBits(0)).toBe(0x5412);
    // ECC M + mask 1 = 101000100100101 (0x5125)
    expect(computeFormatBits(1)).toBe(0x5125);
  });

  it('encodes short text into V1 (21x21) with valid finder patterns, timing line, and fixed dark module', () => {
    const qr = encodeQrMatrix('LYRA-CUP');
    expect(qr.version).toBe(1);
    expect(qr.size).toBe(21);
    expect(qr.modules).toHaveLength(21 * 21);

    const at = (r: number, c: number) => qr.modules[r * qr.size + c];
    // Top-left 7x7 finder outer ring and 3x3 center
    expect(at(0, 0)).toBe(true);
    expect(at(0, 6)).toBe(true);
    expect(at(6, 0)).toBe(true);
    expect(at(1, 1)).toBe(false);
    expect(at(3, 3)).toBe(true);
    // Top-right & bottom-left finder centers
    expect(at(3, qr.size - 4)).toBe(true);
    expect(at(qr.size - 4, 3)).toBe(true);
    // Fixed dark module (4*v + 9, 8) = (size - 8, 8)
    expect(at(qr.size - 8, 8)).toBe(true);
    // Timing pattern alternates on row 6, cols 8..size-9
    for (let c = 8; c < qr.size - 8; c += 1) {
      expect(at(6, c)).toBe(c % 2 === 0);
    }
  });

  it('encodes realistic liva-pair://v1 pairing URIs (~125 bytes) and max V10 payloads into valid SVG paths', () => {
    const uri =
      'liva-pair://v1?host=192.168.1.25&port=9443&fp=f0e1d2c3b4a5968778695a4b3c2d1e0ff0e1d2c3b4a5968778695a4b3c2d1e0f&code=482-915';
    const svg = renderQrSvg(uri);
    expect(svg.version).toBeGreaterThanOrEqual(7);
    expect(svg.version).toBeLessThanOrEqual(10);
    expect(svg.viewBox).toBe(`0 0 ${svg.size} ${svg.size}`);
    expect(svg.path).toMatch(/^M\d+,\d+h\d+v1h-\d+z/);

    // Max V10-M payload (213 ASCII bytes)
    const maxQr = encodeQrMatrix('a'.repeat(213));
    expect(maxQr.version).toBe(10);
    expect(maxQr.size).toBe(57);
  });

  it('rejects empty or oversized payloads clearly', () => {
    expect(() => encodeQrMatrix('')).toThrow(/empty/i);
    expect(() => encodeQrMatrix('x'.repeat(214))).toThrow(/exceeds maximum/i);
  });
});
