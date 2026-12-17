// `definitions` / `neighbors` / `impact` (#272). Needs the addon: `bun run build:debug` first.
import assert from 'node:assert/strict'
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { after, before, test } from 'node:test'

const { CspIndex, ContentType } = createRequire(import.meta.url)('../index.js')

const root = realpathSync(mkdtempSync(join(tmpdir(), 'csp-sdk-graph-')))

// main -> loadConfig -> parseConfig, plus a test file calling parseConfig.
const files = {
  'src/config.ts': [
    'export function parseConfig(text: string) {',
    '  return JSON.parse(text)',
    '}',
    '',
    'export function loadConfig(path: string) {',
    '  const text = path.trim()',
    '  return parseConfig(text)',
    '}',
    '',
  ].join('\n'),
  'src/main.ts': [
    'import { loadConfig } from \'./config\'',
    '',
    'export function main() {',
    '  return loadConfig(\'app.json\')',
    '}',
    '',
  ].join('\n'),
  'test/config.test.ts': [
    'import { parseConfig } from \'../src/config\'',
    '',
    'export function testParse() {',
    '  return parseConfig(\'{}\')',
    '}',
    '',
  ].join('\n'),
}

const parseConfigDef = {
  name: 'parseConfig',
  kind: 'function',
  filePath: 'src/config.ts',
  line: 1,
  startLine: 1,
  endLine: 3,
}

let index
before(async () => {
  for (const [path, body] of Object.entries(files)) {
    mkdirSync(dirname(join(root, path)), { recursive: true })
    writeFileSync(join(root, path), body)
  }
  index = await CspIndex.fromPath(root, { content: [ContentType.Code] })
})
after(() => rmSync(root, { recursive: true, force: true }))

test('definitions reports where a symbol is defined', () => {
  assert.deepEqual(index.definitions('parseConfig'), {
    name: 'parseConfig',
    definitions: [parseConfigDef],
  })
})

test('neighbors by name lists direct callers and tests with their call lines', () => {
  const result = index.neighbors({ name: 'parseConfig' })
  assert.deepEqual(result.target, { name: 'parseConfig' })
  assert.equal(result.groups.length, 1)
  const [group] = result.groups
  assert.deepEqual(group.definition, parseConfigDef)
  assert.deepEqual(group.callers, [{
    name: 'loadConfig',
    kind: 'function',
    filePath: 'src/config.ts',
    line: 5,
    startLine: 5,
    endLine: 8,
    callLine: 7,
    callLines: [7],
    confidence: 1,
  }])
  assert.deepEqual(group.tests.map(t => [t.name, t.filePath, t.callLine, t.confidence]), [
    ['testParse', 'test/config.test.ts', 4, 1],
  ])
  assert.deepEqual(group.callees, [])
  assert.deepEqual(group.importedBy, ['src/main.ts', 'test/config.test.ts'])
  assert.deepEqual(group.omitted, {})
  assert.equal(result.file, undefined)
  assert.equal(result.message, undefined)
})

test('neighbors by file path and line resolves the symbol at that line', () => {
  const result = index.neighbors({ filePath: 'src/config.ts', line: 2 })
  assert.deepEqual(result.target, { filePath: 'src/config.ts', line: 2 })
  assert.deepEqual(result.groups.map(g => g.definition), [parseConfigDef])
  assert.deepEqual(result.groups[0].callers.map(c => c.name), ['loadConfig'])
})

test('neighbors limit reports the cut entries under their JS key names', () => {
  const [group] = index.neighbors({ name: 'parseConfig' }, { limit: 1 }).groups
  assert.equal(group.importedBy.length, 1)
  assert.deepEqual(group.omitted, { importedBy: 1 })
})

test('impact walks transitive callers with distance and via', () => {
  const result = index.impact({ name: 'parseConfig' }, { depth: 2 })
  assert.deepEqual(result.target, { name: 'parseConfig' })
  assert.equal(result.depth, 2)
  assert.equal(result.minConfidence, 0.8)
  assert.equal(result.limit, 50)
  assert.equal(result.message, undefined)
  const [group] = result.groups
  assert.deepEqual(group.definition, parseConfigDef)
  assert.equal(group.omitted, 0)
  const via = { name: 'parseConfig', filePath: 'src/config.ts', line: 1 }
  assert.deepEqual(
    group.callers.map(c => [c.name, c.distance, c.test, c.callLine]),
    [['loadConfig', 1, false, 7], ['testParse', 1, true, 4], ['main', 2, false, 4]],
  )
  assert.deepEqual(group.callers.map(c => c.callLines), [[7], [4], [4]])
  assert.deepEqual(group.callers[0].via, via)
  assert.deepEqual(group.callers[2].via, { name: 'loadConfig', filePath: 'src/config.ts', line: 5 })
  assert.equal(group.callers[2].filePath, 'src/main.ts')
  assert.equal(group.callers[2].confidence, 1)
})

test('impact depth 1 stops at the direct callers', () => {
  const [group] = index.impact({ name: 'parseConfig' }, { depth: 1 }).groups
  assert.deepEqual(group.callers.map(c => c.name), ['loadConfig', 'testParse'])
})

test('an unknown symbol yields no groups and a message', () => {
  assert.deepEqual(index.definitions('nope').definitions, [])
  const result = index.impact({ name: 'nope' })
  assert.deepEqual(result.groups, [])
  assert.equal(result.message, 'No definition found for `nope`.')
})

test('bad impact options throw the core messages', () => {
  const target = { name: 'parseConfig' }
  assert.throws(() => index.impact(target, { depth: 0 }), { message: 'depth must be between 1 and 10, got 0' })
  assert.throws(() => index.impact(target, { depth: 11 }), { message: 'depth must be between 1 and 10, got 11' })
  assert.throws(() => index.impact(target, { minConfidence: 1.5 }), { message: 'min_confidence must be between 0 and 1, got 1.5' })
  assert.throws(() => index.impact(target, { limit: 0 }), { message: 'limit must be at least 1, got 0' })
  assert.throws(() => index.impact(target, { limit: -1 }), { message: 'limit must be at least 1, got -1' })
  assert.throws(() => index.impact(target, { depth: 10.9 }), { message: 'depth must be an integer, got 10.9' })
  assert.throws(() => index.impact(target, { depth: Infinity }), { message: 'depth must be an integer, got Infinity' })
  assert.throws(() => index.impact(target, { limit: 1e20 }), { message: 'limit must be at most 9007199254740991, got 100000000000000000000' })
  assert.throws(() => index.impact(target, { limit: -1e20 }), { message: 'limit must be at least 1, got -100000000000000000000' })
  assert.throws(() => index.impact(target, { depth: 1e20 }), { message: 'depth must be between 1 and 10, got 100000000000000000000' })
})

test('bad neighbors limits throw', () => {
  const target = { name: 'parseConfig' }
  assert.throws(() => index.neighbors(target, { limit: 0 }), { message: 'limit must be at least 1, got 0' })
  assert.throws(() => index.neighbors(target, { limit: -1 }), { message: 'limit must be at least 1, got -1' })
  assert.throws(() => index.neighbors(target, { limit: NaN }), { message: 'limit must be an integer, got NaN' })
})

test('a fractional target line throws', () => {
  assert.throws(() => index.neighbors({ filePath: 'src/config.ts', line: 2.7 }), { message: 'line must be an integer, got 2.7' })
})

test('a target must be a name, or a file path with a line', () => {
  const message = 'Pass either name, or filePath and line.'
  assert.throws(() => index.neighbors({}), { message })
  assert.throws(() => index.impact({}), { message })
  assert.throws(() => index.neighbors({ name: 'parseConfig', filePath: 'src/config.ts' }), { message })
  assert.throws(() => index.neighbors({ filePath: 'src/config.ts' }), { message })
})

test('a caller that calls the target on several lines lists them all once', async () => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'csp-sdk-lines-')))
  try {
    writeFileSync(join(dir, 'a.ts'), [
      'export function target() {',
      '  return 1',
      '}',
      'export function caller() {',
      '  target()',
      '  const x = 1',
      '  target()',
      '  return target()',
      '}',
      '',
    ].join('\n'))
    const multi = await CspIndex.fromPath(dir, { content: [ContentType.Code] })
    const [group] = multi.neighbors({ name: 'target' }).groups
    assert.equal(group.callers.length, 1)
    assert.equal(group.callers[0].callLine, 5)
    assert.deepEqual(group.callers[0].callLines, [5, 7, 8])
    const [impact] = multi.impact({ name: 'target' }).groups
    assert.equal(impact.callers[0].callLine, 5)
    assert.deepEqual(impact.callers[0].callLines, [5, 7, 8])
  }
  finally {
    rmSync(dir, { recursive: true, force: true })
  }
})
