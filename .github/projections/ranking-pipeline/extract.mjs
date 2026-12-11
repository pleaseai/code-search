import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import process from 'node:process'
import { request, result } from '@githubnext/projections-sdk/extractor'
import { identifiers, lineOf, matchBracket, modulePath, parseItems, squash } from '../lib/rust-source.mjs'

const inputs = request.inputs ?? {}
const entryFile = inputs.entryFile ?? 'crates/csp/src/search.rs'
const entryFn = inputs.entryFn ?? 'search'
const modulePrefixes = inputs.modules ?? ['crates/csp/src/search.rs', 'crates/csp/src/ranking/']
const inputParams = inputs.inputParams ?? ['query', 'options']

if (!request.subjectExists(entryFile)) {
  result({ schema: 'dag/v0', entities: {}, relationships: [], missingInputs: [entryFile] })
  process.exit(0)
}

const files = request.files().filter(f => f.endsWith('.rs') && modulePrefixes.some(p => f === p || f.startsWith(p)) && !/(?:^|\/)tests?(?:\.rs|\/)/.test(f)).sort()
const fns = new Map()
const values = new Map()
for (const file of files) {
  const { fns: fileFns, values: fileValues } = parseItems(readFileSync(join(request.root, file), 'utf8'), file)
  for (const fn of fileFns) {
    if (!fns.has(fn.name)) {
      fns.set(fn.name, fn)
    }
  }
  for (const v of fileValues) {
    if (/RefCell|Cell<|Mutex/.test(v.type)) {
      continue
    }
    values.set(v.name, v)
  }
}
const entry = fns.get(entryFn)
if (!entry || entry.file !== entryFile) {
  throw new Error(`fn ${entryFn} not found in ${entryFile}`)
}

const entities = {}
const edges = new Map()
const order = new Map()
function addNode(id, entity) {
  entities[id] = entity
  order.set(id, order.size)
}
function addEdge(from, to) {
  if (from === to || !order.has(from) || order.get(from) >= order.get(to)) {
    return
  }
  edges.set(`${from}->${to}`, { from, to })
}

function* knownCalls(text) {
  for (const m of text.matchAll(/(?<=^|[^.:\w]|\w::)(\w+)(?=\s*\()/g)) {
    if (fns.has(m[1]) && m[1] !== entryFn) {
      yield m
    }
  }
}

function calledKnown(text) {
  const hits = []
  for (const m of knownCalls(text)) {
    if (!hits.includes(m[1])) {
      hits.push(m[1])
    }
  }
  return hits
}

function knownCallArgSpans(text) {
  const spans = []
  for (const m of knownCalls(text)) {
    const open = text.indexOf('(', m.index + m[1].length)
    let close
    try {
      close = matchBracket(text, open)
    }
    catch {
      close = text.length
    }
    spans.push([open, close])
  }
  return spans
}

const bodyLine = lineOf(readFileSync(join(request.root, entryFile), 'utf8'), entry.bodyOffset)
function lineIn(offset, text = '') {
  const at = offset + text.length - text.trimStart().length
  return bodyLine + (entry.body.slice(0, at).match(/\n/g)?.length ?? 0)
}

const segments = []
{
  let depth = 0
  let start = 0
  const body = entry.body
  for (let i = 0; i < body.length; i++) {
    const c = body[i]
    if (c === ';' || c === '{' || c === '}') {
      segments.push({ text: body.slice(start, i), start, end: c, depth })
      if (c === '{') {
        depth++
      }
      if (c === '}') {
        depth--
      }
      start = i + 1
    }
  }
  segments.push({ text: body.slice(start), start, end: 'eof', depth: 0 })
}

const callCounts = new Map()
for (const seg of segments) {
  for (const name of calledKnown(seg.text)) {
    callCounts.set(name, (callCounts.get(name) ?? 0) + 1)
  }
}

const varMap = new Map()
for (const p of inputParams) {
  addNode(`input:${p}`, { kind: 'input', label: p, data: { role: 'parameter' }, evidence: [{ kind: 'file', source: entryFile, location: { line: entry.line } }] })
  varMap.set(p, new Set([`input:${p}`]))
}

const pending = new Map()
const inlineNames = new Map()
const mutators = /\b([a-z_]\w*)\s*\.\s*(insert|retain|push|pop|remove|extend|truncate|sort|sort_by|sort_unstable|sort_unstable_by|clear|dedup|dedup_by|reverse)\b/g

const closureParams = /((?:^|[(,=;{[!&]|=>|\bmove|\breturn)\s*)\|([^|;{}]*)\|/g
function closureBound(text) {
  const bound = new Set()
  for (const m of text.matchAll(closureParams)) {
    for (const id of identifiers(m[2])) {
      if (id !== 'mut' && id !== '_') {
        bound.add(id)
      }
    }
  }
  return bound
}
const withoutClosureParams = text => text.replace(closureParams, '$1 ')

function usesOf(text, exclude) {
  const used = new Set()
  exclude = new Set([...exclude, ...closureBound(text)])
  const masked = text.replace(/\.\s*[A-Z_]\w*/gi, ' ')
  for (const id of identifiers(masked)) {
    if (exclude.has(id) || !varMap.has(id)) {
      continue
    }
    for (const p of varMap.get(id)) {
      used.add(p)
    }
  }
  return used
}

function defsOf(text) {
  const defs = new Set()
  let m = /\blet\s+(?:mut\s+)?([a-z_]\w*)/.exec(text)
  if (m) {
    defs.add(m[1])
  }
  m = /\blet\s*\(([^)]*)\)/.exec(text)
  if (m) {
    for (const id of identifiers(m[1])) {
      if (id !== 'mut') {
        defs.add(id)
      }
    }
  }
  m = /\bfor\s+(?:\(([^)]*)\)|&?(?:mut\s+)?([a-z_]\w*))\s+in\b/.exec(text)
  if (m) {
    for (const id of identifiers(m[1] ?? m[2])) {
      if (id !== 'mut') {
        defs.add(id)
      }
    }
  }
  return defs
}

let lastStage = null
const cloneVars = () => new Map([...varMap].map(([k, v]) => [k, new Set(v)]))
const branches = new Map()
function mergeBranches(depth) {
  const b = branches.get(depth)
  if (!b) {
    return
  }
  for (const m of b.done) {
    for (const [k, v] of m) {
      varMap.set(k, new Set([...(varMap.get(k) ?? []), ...v]))
    }
  }
  branches.delete(depth)
}
for (const seg of segments) {
  const text = seg.text
  if (seg.end === ';' && pending.has(seg.depth + 1)) {
    pending.delete(seg.depth + 1)
  }
  if (seg.end === '{' && /^\s*else\b/.test(text) && branches.has(seg.depth)) {
    const b = branches.get(seg.depth)
    b.done.push(cloneVars())
    varMap.clear()
    for (const [k, v] of b.before) {
      varMap.set(k, new Set(v))
    }
  }
  else if (branches.has(seg.depth) && text.trim() && !/^\s*else\b/.test(text)) {
    mergeBranches(seg.depth)
  }
  if (seg.end === ';' && !text.trim()) {
    mergeBranches(seg.depth)
  }
  if (seg.end === '{' && /\bif\b/.test(text) && !/^\s*else\b/.test(text)) {
    branches.set(seg.depth, { before: cloneVars(), done: [] })
  }
  if (!text.trim()) {
    continue
  }
  const defs = defsOf(text)
  const writes = new Set()
  const bound = closureBound(text)
  const plain = withoutClosureParams(text)
  const argSpans = knownCallArgSpans(plain)
  for (const m of plain.matchAll(mutators)) {
    const inArgs = argSpans.some(([open, close]) => m.index > open && m.index < close)
    if (!bound.has(m[1]) && !inArgs) {
      writes.add(m[1])
    }
  }
  for (const m of withoutClosureParams(text).matchAll(/&mut\s+([a-z_]\w*)/g)) {
    if (!bound.has(m[1])) {
      writes.add(m[1])
    }
  }
  const used = usesOf(text, defs)
  const calls = calledKnown(text)
  const blockLet = seg.end === '{' ? /^\s*let\s+(?:mut\s+)?([a-z_]\w*)\s*(?::[^=]*)?=\s*(?:if|match)\b/.exec(text) : null
  let produced = null

  if (calls.length > 0) {
    let prev = used
    for (const name of calls) {
      const fn = fns.get(name)
      const out = /^\s*let\s+(?:mut\s+)?([a-z_]\w*)/.exec(text)?.[1] ?? [...writes][0] ?? null
      const id = callCounts.get(name) > 1 && out ? `stage:${name}:${out}` : `stage:${name}`
      addNode(id, {
        kind: 'stage',
        label: callCounts.get(name) > 1 && out ? `${name} → ${out}` : name,
        data: { module: modulePath(fn.file), function: name },
        evidence: [{ kind: 'file', source: fn.file, location: { line: fn.line } }],
      })
      for (const p of prev) {
        addEdge(p, id)
      }
      prev = new Set([id])
      lastStage = id
    }
    produced = prev
    for (const v of [...defs, ...writes]) {
      varMap.set(v, new Set(produced))
    }
  }
  else {
    for (const v of defs) {
      varMap.set(v, new Set(used))
    }
    for (const w of writes) {
      const current = varMap.get(w) ?? new Set()
      const prod = new Set([...current, ...used])
      const stagesIn = [...prod].filter(p => !p.startsWith('input:'))
      const grows = [...prod].some(p => !current.has(p))
      if (stagesIn.length >= 2 && grows) {
        const n = (inlineNames.get(w) ?? 0) + 1
        inlineNames.set(w, n)
        const id = n === 1 ? `step:${w}` : `step:${w}:${n}`
        addNode(id, {
          kind: 'step',
          label: w,
          data: { code: squash(text.trim()) },
          evidence: [{ kind: 'file', source: entryFile, location: { line: lineIn(seg.start, text) } }],
        })
        for (const p of prod) {
          addEdge(p, id)
        }
        varMap.set(w, new Set([id]))
      }
      else {
        varMap.set(w, prod)
      }
    }
    produced = used
  }

  if (blockLet) {
    pending.set(seg.depth + 1, blockLet[1])
    varMap.set(blockLet[1], new Set())
  }
  if (seg.end === '}' && pending.has(seg.depth) && !/^\s*(?:let|for|if|while)\b/.test(text)) {
    const v = pending.get(seg.depth)
    const tail = calls.length > 0 ? new Set([lastStage]) : produced
    varMap.set(v, new Set([...(varMap.get(v) ?? []), ...tail]))
  }
}
mergeBranches(0)

{
  const body = entry.body
  let depth = 0
  let lastTop = -1
  for (let i = 0; i < body.length; i++) {
    if (body[i] === '{') {
      depth++
    }
    else if (body[i] === '}') {
      depth--
    }
    else if (body[i] === ';' && depth === 0) {
      lastTop = i
    }
  }
  const tail = body.slice(lastTop + 1)
  addNode('output:results', { kind: 'output', label: 'ranked results', data: { role: 'return value' }, evidence: [{ kind: 'file', source: entryFile, location: { line: lineIn(lastTop + 1, tail) } }] })
  for (const p of usesOf(tail, new Set())) {
    addEdge(p, 'output:results')
  }
}

for (let changed = true; changed;) {
  changed = false
  for (const id of Object.keys(entities)) {
    if (!id.startsWith('step:')) {
      continue
    }
    if (![...edges.values()].some(e => e.from === id)) {
      delete entities[id]
      for (const [k, e] of edges) {
        if (e.from === id || e.to === id) {
          edges.delete(k)
        }
      }
      changed = true
    }
  }
}
function reaches(from, to, skip) {
  const stack = [from]
  const seen = new Set()
  while (stack.length) {
    const n = stack.pop()
    for (const e of edges.values()) {
      if (e.from !== n || `${e.from}->${e.to}` === skip || seen.has(e.to)) {
        continue
      }
      if (e.to === to) {
        return true
      }
      seen.add(e.to)
      stack.push(e.to)
    }
  }
  return false
}
for (const [k, e] of [...edges]) {
  if (e.to.startsWith('step:') && reaches(e.from, e.to, k)) {
    edges.delete(k)
  }
}

function knobsOf(name, seen = new Set()) {
  if (seen.has(name)) {
    return new Set()
  }
  seen.add(name)
  const fn = fns.get(name)
  const found = new Set()
  if (!fn) {
    return found
  }
  const ids = new Set(identifiers(fn.body))
  for (const id of ids) {
    if (values.has(id)) {
      found.add(id)
    }
    else if (fns.has(id) && id !== entryFn) {
      for (const k of knobsOf(id, seen)) {
        found.add(k)
      }
    }
  }
  for (const k of [...found]) {
    for (const id of identifiers(values.get(k).value)) {
      if (values.has(id)) {
        found.add(id)
      }
    }
  }
  return found
}

const knobKind = v => (/Regex/.test(v.type) || /^r#*"/.test(v.value) || /\bcompile\(/.test(v.value) ? 'pattern' : /^\[|HashSet|&\[/.test(v.type) ? 'list' : 'constant')
const relationships = [...edges.values()].map(e => ({ id: `feeds:${e.from}->${e.to}`, kind: 'feeds', from: e.from, to: e.to }))
for (const [id, entity] of Object.entries(entities)) {
  if (entity.kind !== 'stage') {
    continue
  }
  for (const name of [...knobsOf(entity.data.function)].sort()) {
    const v = values.get(name)
    const kind = knobKind(v)
    const knobId = `${kind}:${name}`
    if (!entities[knobId]) {
      const short = squash(v.value)
      entities[knobId] = {
        kind,
        label: kind === 'constant' && short.length <= 24 ? `${name} = ${short}` : name,
        data: { value: short, type: v.type, module: modulePath(v.file) },
        evidence: [{ kind: 'file', source: v.file, location: { line: v.line } }],
      }
    }
    relationships.push({ id: `tunes:${name}->${id}`, kind: 'tunes', from: knobId, to: id })
  }
}

result({ schema: 'dag/v0', entities, relationships })
