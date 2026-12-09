// `CspIndex.merge` (#202). Needs the addon: `bun run build:debug` first.
import assert from 'node:assert/strict'
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { after, before, test } from 'node:test'

const { CspIndex, ContentType } = createRequire(import.meta.url)('../index.js')

const root = realpathSync(mkdtempSync(join(tmpdir(), 'csp-sdk-merge-')))
const options = { content: [ContentType.Code] }

// `/b/alpha` and `/a/zeta`: the merge orders by source path, so `zeta` comes
// first even though `alpha` sorts first by label.
function repo(parent, name, body) {
  const dir = join(root, parent, name)
  mkdirSync(dir, { recursive: true })
  writeFileSync(join(dir, `${name}.ts`), body)
  return dir
}
const alphaDir = repo('b', 'alpha', 'export function parseConfig(path: string) { return path }\n')
const zetaDir = repo('a', 'zeta', 'export function renderConfig(config: object) { return config }\n')

let alpha
let zeta
before(async () => {
  [alpha, zeta] = await Promise.all([
    CspIndex.fromPath(alphaDir, options),
    CspIndex.fromPath(zetaDir, options),
  ])
})
after(() => rmSync(root, { recursive: true, force: true }))

test('merge searches both repos under their labels', () => {
  const merged = CspIndex.merge([
    { source: alphaDir, index: alpha },
    { source: zetaDir, index: zeta },
  ])
  assert.deepEqual(merged.sources, { zeta: zetaDir, alpha: alphaDir })
  assert.deepEqual(Object.keys(merged.sources), ['zeta', 'alpha'])

  const files = merged.search('config', { topK: 10 }).map(r => r.chunk.filePath).sort()
  assert.deepEqual(files, ['alpha/alpha.ts', 'zeta/zeta.ts'])

  // The inputs are copied, not consumed.
  assert.deepEqual(alpha.sources, {})
  assert.equal(alpha.search('config')[0].chunk.filePath, 'alpha.ts')
})

test('merge errors surface as thrown Errors', async () => {
  assert.throws(() => CspIndex.merge([]), { name: 'Error', message: /No indexes to merge/ })
  assert.throws(
    () => CspIndex.merge([
      { source: alphaDir, index: alpha },
      { source: `${alphaDir}/`, index: alpha },
    ]),
    { name: 'Error', message: /more than once/ },
  )

  // A model path that does not load falls back to the stub embedder but
  // records that path, so the index counts as built with another model.
  const other = await CspIndex.fromPath(zetaDir, { ...options, modelPath: join(root, 'no-model') })
  assert.throws(
    () => CspIndex.merge([
      { source: alphaDir, index: alpha },
      { source: zetaDir, index: other },
    ]),
    { name: 'Error', message: /same model/ },
  )

  const merged = CspIndex.merge([{ source: alphaDir, index: alpha }, { source: zetaDir, index: zeta }])
  assert.throws(() => merged.save(join(root, 'saved')), { name: 'Error', message: /merged index cannot be saved/ })
})
