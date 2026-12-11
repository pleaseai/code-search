import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import process from 'node:process'
import { request, result } from '@githubnext/projections-sdk/extractor'
import { identifiers, mask, matchBracket, stripTestModules } from '../lib/rust-source.mjs'

const inputs = request.inputs ?? {}
const cliDir = inputs.cliDir ?? 'crates/csp/src/bin/csp/'
const sdkTypes = inputs.sdkTypes ?? 'crates/csp-node/index.d.ts'
const sdkPackage = inputs.sdkPackage ?? 'crates/csp-node/package.json'

const files = request.files()
const read = file => readFileSync(join(request.root, file), 'utf8')
const cliFiles = files.filter(f => f.startsWith(cliDir) && f.endsWith('.rs') && !/_tests?\.rs$|\/tests?\.rs$/.test(f)).sort()
if (cliFiles.length === 0 && !request.subjectExists(sdkTypes)) {
  result({ schema: 'dag/v0', entities: {}, relationships: [], missingInputs: [cliDir, sdkTypes] })
  process.exit(0)
}

const entities = {}
const relationships = []
const relate = (kind, from, to) => relationships.push({ id: `${kind}:${from}->${to}`, kind, from, to })
const kebab = name => name.replace(/([a-z0-9])([A-Z])/g, '$1-$2').replace(/_/g, '-').toLowerCase()
const opKey = name => name.replace(/[-_\s]/g, '').toLowerCase()
const operations = new Map()
function offer(item, name) {
  const key = opKey(name)
  if (!operations.has(key)) {
    operations.set(key, { label: kebab(name).replace(/-/g, ' '), items: new Set() })
  }
  operations.get(key).items.add(item)
}

const sources = cliFiles.map((file) => {
  const raw = read(file)
  const { src } = stripTestModules(raw, mask(raw))
  return { file, code: mask(src, { literals: false }), masked: mask(src) }
})
const lineAt = (text, offset) => text.slice(0, offset).split('\n').length

function findEnum(name) {
  for (const s of sources) {
    const m = [...s.masked.matchAll(/\benum\s+(\w+)\s*\{/g)].find(e => e[1] === name)
    if (!m) {
      continue
    }
    const open = m.index + m[0].length - 1
    const close = matchBracket(s.masked, open)
    return { file: s.file, line: lineAt(s.code, m.index), body: s.code.slice(open + 1, close), maskedBody: s.masked.slice(open + 1, close) }
  }
  return null
}

function topLevelItems(body, maskedBody) {
  const items = []
  let depth = 0
  let start = 0
  for (let i = 0; i <= maskedBody.length; i++) {
    const c = maskedBody[i]
    if (c === '{' || c === '(' || c === '[' || c === '<') {
      depth++
    }
    else if (c === '}' || c === ')' || c === ']' || c === '>') {
      depth--
    }
    else if ((c === ',' && depth === 0) || i === maskedBody.length) {
      if (body.slice(start, i).trim()) {
        items.push(body.slice(start, i))
      }
      start = i + 1
    }
    if (c === '}' && depth === 0) {
      items.push(body.slice(start, i + 1))
      start = i + 1
    }
  }
  return items.map(t => t.trim()).filter(t => t && t !== ',').map(t => t.replace(/^,\s*/, ''))
}

function enumValues(name) {
  const e = findEnum(name)
  return e ? topLevelItems(e.body, e.maskedBody).map(v => kebab(v.replace(/#\[[^\]]*\]/g, '').trim())) : null
}

const command = findEnum('Command')
if (command) {
  entities['surface:cli'] = { kind: 'surface', label: 'csp CLI', data: { framework: 'clap' }, evidence: [{ kind: 'file', source: command.file, location: { line: command.line } }] }
  for (const item of topLevelItems(command.body, command.maskedBody)) {
    const attrs = [...item.matchAll(/#\[(\w+)\(([^\]]*)\)\]/g)]
    const head = /(?:^|\])\s*([A-Z]\w*)\s*(?:\{|$)/.exec(item.replace(/#\[[^\]]*\]/g, ''))
    if (!head) {
      continue
    }
    const variant = head[1]
    const nameAttr = attrs.find(a => a[1] === 'command' && /\bname\s*=/.test(a[2]))
    const name = (nameAttr && /\bname\s*=\s*"([^"]+)"/.exec(nameAttr[2])?.[1]) ?? kebab(variant)
    const args = []
    const flags = []
    let shape = mask(item)
    for (let at = shape.indexOf('#['); at !== -1; at = shape.indexOf('#[', at + 1)) {
      const end = matchBracket(shape, at + 1)
      shape = shape.slice(0, at) + ' '.repeat(end + 1 - at) + shape.slice(end + 1)
    }
    const fieldsOpen = shape.indexOf('{')
    if (fieldsOpen !== -1) {
      const fieldsText = item.slice(fieldsOpen + 1, matchBracket(shape, fieldsOpen))
      for (const field of topLevelItems(fieldsText, mask(fieldsText))) {
        const fm = /([a-z_]\w*)\s*:\s*([^,\s][^,]*)$/.exec(field.replace(/#\[[^\]]*\]/g, '').trim())
        if (!fm) {
          continue
        }
        const [, fieldName, type] = fm
        const argAttr = (/#\[arg\(([^\]]*)\)\]/.exec(field) ?? [])[1] ?? ''
        const long = /\blong\s*=\s*"([^"]+)"/.exec(argAttr)?.[1] ?? (/\blong\b/.test(argAttr) ? kebab(fieldName) : null)
        const short = /\bshort\s*=\s*'(.)'/.exec(argAttr)?.[1] ?? (/\bshort\b/.test(argAttr) ? fieldName[0] : null)
        const inner = (/^(?:Option|Vec)<(.+)>$/.exec(type.trim()) ?? [])[1] ?? type.trim()
        const many = type.trim().startsWith('Vec<')
        let value = inner === 'bool' ? '' : (/value_name\s*=\s*"([^"]+)"/.exec(argAttr)?.[1] ?? fieldName.toUpperCase())
        if (/value_enum/.test(argAttr)) {
          value = (enumValues(inner) ?? [inner]).join('|')
        }
        if (long) {
          flags.push(`--${long}${short ? `/-${short}` : ''}${value ? ` <${value}>` : ''}${many && value ? '…' : ''}`)
        }
        else {
          args.push(`${many ? '[' : '<'}${fieldName}${many ? '…]' : (type.trim().startsWith('Option<') ? '?>' : '>')}`)
        }
      }
    }
    const id = `command:${name}`
    entities[id] = { kind: 'command', label: `csp ${name}`, data: { args, flags: flags.sort() }, evidence: [{ kind: 'file', source: command.file, location: { line: command.line } }] }
    relate('exposes', 'surface:cli', id)
    offer(id, name)
  }

  const agents = findEnum('Agent')
  if (agents && entities['command:init']) {
    const templates = new Map()
    for (const s of sources) {
      for (const m of s.code.matchAll(/Agent::(\w+)\s*=>\s*include_str!\("([^"]+)"\)/g)) {
        templates.set(m[1], `${s.file.replace(/[^/]+$/, '')}${m[2]}`)
      }
    }
    for (const variant of topLevelItems(agents.body, agents.maskedBody)) {
      const v = variant.replace(/#\[[^\]]*\]/g, '').trim()
      const id = `agent:${kebab(v)}`
      const template = templates.get(v) ?? null
      entities[id] = { kind: 'agent', label: kebab(v), data: { template }, evidence: [{ kind: 'file', source: template ?? agents.file }] }
      relate('targets', 'command:init', id)
    }
    for (const s of sources) {
      const tpl = /SKILL_TEMPLATE[^=]*=\s*include_str!\("([^"]+)"\)/.exec(s.code)
      if (!tpl) {
        continue
      }
      const writes = [...s.code.matchAll(/const\s+(\w*SKILL_PATH)\s*:\s*&str\s*=\s*"([^"]+)"/g)].map((m) => {
        for (const only of s.masked.matchAll(/if\s+agent\s*==\s*Some\(Agent::(\w+)\)\s*\{/g)) {
          const open = only.index + only[0].length - 1
          if (identifiers(s.masked.slice(open, matchBracket(s.masked, open))).includes(m[1])) {
            return `${m[2]} (--agent ${kebab(only[1])})`
          }
        }
        return m[2]
      }).sort()
      const source = `${s.file.replace(/[^/]+$/, '')}${tpl[1]}`
      entities['skill:csp-search'] = { kind: 'skill', label: 'csp-search skill', data: { template: source, writes }, evidence: [{ kind: 'file', source }] }
      relate('installs', 'command:init', 'skill:csp-search')
    }
  }
}

for (const s of sources) {
  const router = /#\[tool_router\]\s*impl\s+(\w+)\s*\{/.exec(s.masked)
  if (!router) {
    continue
  }
  const open = router.index + router[0].length - 1
  const block = s.code.slice(open + 1, matchBracket(s.masked, open))
  entities['surface:mcp'] = { kind: 'surface', label: 'MCP server', data: { framework: 'rmcp', server: router[1] }, evidence: [{ kind: 'file', source: s.file, location: { line: lineAt(s.code, router.index) } }] }
  for (const m of block.matchAll(/#\[tool\(([\s\S]*?)\)\]\s*(?:pub(?:\([^)]*\))?\s+)?async\s+fn\s+(\w+)\s*\(([\s\S]*?)\)\s*->/g)) {
    const toolName = /\bname\s*=\s*"([^"]+)"/.exec(m[1])?.[1] ?? m[2]
    const description = /description\s*=\s*"((?:[^"\\]|\\.)*)"/.exec(m[1])?.[1] ?? ''
    const paramsType = /Parameters<(\w+)>/.exec(m[3])?.[1]
    const params = []
    if (paramsType) {
      for (const p of sources) {
        const sm = [...p.masked.matchAll(/struct\s+(\w+)\s*\{/g)].find(e => e[1] === paramsType)
        if (!sm) {
          continue
        }
        const so = sm.index + sm[0].length - 1
        const body = p.code.slice(so + 1, matchBracket(p.masked, so))
        for (const f of body.matchAll(/(?:pub\s+)?([a-z_]\w*)\s*:\s*([^,\s][^,\n]*),/g)) {
          const optional = f[2].trim().startsWith('Option<')
          const type = optional ? f[2].trim().slice(7, -1) : f[2].trim()
          params.push(`${f[1]}${optional ? '?' : ''}: ${type}`)
        }
      }
    }
    const id = `tool:${toolName}`
    entities[id] = { kind: 'tool', label: toolName, data: { params, description: description.replace(/\s+/g, ' ').trim() }, evidence: [{ kind: 'file', source: s.file, location: { line: lineAt(s.code, open + 1 + m.index) } }] }
    relate('exposes', 'surface:mcp', id)
    offer(id, toolName)
  }
}

if (request.subjectExists(sdkTypes)) {
  const raw = read(sdkTypes)
  const tsMask = keepStrings => raw.replace(/\/\*[\s\S]*?\*\/|\/\/[^\n]*|'(?:\\.|[^'\\\n])*'|"(?:\\.|[^"\\\n])*"|`(?:\\.|[^`\\])*`/g, t => keepStrings && t[0] !== '/' ? t : t.replace(/[^\n]/g, ' '))
  const dts = tsMask(true)
  const maskedDts = tsMask(false)
  const pkg = request.subjectExists(sdkPackage) ? JSON.parse(read(sdkPackage)).name : 'SDK'
  entities['surface:sdk'] = { kind: 'surface', label: pkg, data: { framework: 'napi-rs' }, evidence: [{ kind: 'file', source: sdkTypes }] }
  const types = new Map()
  for (const t of maskedDts.matchAll(/export\s+(?:declare\s+)?(?:const\s+)?(interface|enum)\s+(\w+)(?:<[^{]*>)?(?:\s+extends\b[^{]*|\s*)\{/g)) {
    const open = t.index + t[0].length - 1
    const fields = dts.slice(open + 1, matchBracket(maskedDts, open)).split('\n').map(l => l.trim().replace(/[,;]$/, '')).filter(Boolean)
    types.set(t[2], `type:${t[2]}`)
    entities[`type:${t[2]}`] = { kind: t[1] === 'enum' ? 'enum' : 'type', label: t[2], data: { fields }, evidence: [{ kind: 'file', source: sdkTypes }] }
  }
  const usesTypes = (from, text) => {
    const ids = new Set(identifiers(text))
    for (const [name, id] of types) {
      if (id !== from && !relationships.some(r => r.kind === 'uses' && r.from === id && r.to === from) && ids.has(name)) {
        relate('uses', from, id)
      }
    }
  }
  for (const id of types.values()) {
    usesTypes(id, entities[id].data.fields.join('\n'))
  }
  for (const cls of maskedDts.matchAll(/export\s+(?:declare\s+)?class\s+(\w+)\s*\{/g)) {
    const open = cls.index + cls[0].length - 1
    const body = dts.slice(open + 1, matchBracket(maskedDts, open))
    for (const line of body.split('\n').map(l => l.trim()).filter(Boolean)) {
      const m = /^(static\s+)?(get\s+)?(\w+)\s*\(/.exec(line)
      if (!m) {
        continue
      }
      const member = m[3]
      const id = `method:${cls[1]}.${member}`
      const signature = line.replace(/;$/, '')
      entities[id] = { kind: m[2] ? 'property' : 'method', label: `${cls[1]}.${member}`, data: { signature, static: Boolean(m[1]) }, evidence: [{ kind: 'file', source: sdkTypes }] }
      relate('exposes', 'surface:sdk', id)
      usesTypes(id, signature)
      offer(id, member)
    }
  }
}

if (entities['command:mcp'] && entities['surface:mcp']) {
  relate('serves', 'command:mcp', 'surface:mcp')
}

for (const [key, op] of operations) {
  const surfaces = new Set([...op.items].map(i => (i.startsWith('command:') ? 'cli' : i.startsWith('tool:') ? 'mcp' : 'sdk')))
  if (surfaces.size < 2) {
    continue
  }
  const id = `operation:${key}`
  entities[id] = { kind: 'operation', label: op.label, data: { surfaces: [...surfaces].sort() } }
  for (const item of op.items) {
    relate('implements', item, id)
  }
}

result({ schema: 'dag/v0', entities, relationships })
