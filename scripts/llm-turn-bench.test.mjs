import test from 'node:test'
import assert from 'node:assert/strict'
import { parseLlmTurnLine } from './llm-turn-bench.mjs'

const THUONG =
  '2026-11-30T10:00:00.123456Z  INFO liva_native_core::llm::engine: llm turn prompt_tokens=120 reused_prefix_tokens=100 prefill_tokens=20 prefill_ms=Some(123) completion_tokens=7 stop_reason=Eos'

test('đọc dòng thường có prefill_ms=Some(..)', () => {
  assert.deepEqual(parseLlmTurnLine(THUONG), {
    prompt_tokens: 120,
    reused_prefix_tokens: 100,
    prefill_tokens: 20,
    prefill_ms: 123,
    completion_tokens: 7,
    stop_reason: 'Eos',
  })
})

test('prefill_ms=None cho null', () => {
  const r = parseLlmTurnLine(THUONG.replace('Some(123)', 'None'))
  assert.equal(r.prefill_ms, null)
  assert.equal(r.prompt_tokens, 120)
})

test('chịu được mã màu ANSI của tracing', () => {
  const m = (k, v) => `\x1b[3m${k}\x1b[0m\x1b[2m=\x1b[0m${v}`
  const dong =
    '\x1b[2m2026-11-30T10:00:00Z\x1b[0m \x1b[32m INFO\x1b[0m \x1b[2mliva::llm::engine\x1b[0m\x1b[2m:\x1b[0m llm turn ' +
    [
      m('prompt_tokens', 50),
      m('reused_prefix_tokens', 0),
      m('prefill_tokens', 50),
      m('prefill_ms', 'Some(9)'),
      m('completion_tokens', 3),
      m('stop_reason', 'Length'),
    ].join(' ')
  const r = parseLlmTurnLine(dong)
  assert.equal(r.prompt_tokens, 50)
  assert.equal(r.reused_prefix_tokens, 0)
  assert.equal(r.prefill_ms, 9)
  assert.equal(r.stop_reason, 'Length')
})

test('dòng không liên quan trả null', () => {
  assert.equal(parseLlmTurnLine('2026-11-30T10:00:00Z  INFO liva: Router model loaded'), null)
  assert.equal(parseLlmTurnLine(''), null)
  assert.equal(parseLlmTurnLine(undefined), null)
  assert.equal(parseLlmTurnLine('llm turn nhưng thiếu trường'), null)
})
