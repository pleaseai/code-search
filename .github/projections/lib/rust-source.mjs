/**
 * Return `src` with comment bodies and string/char literal contents replaced by
 * spaces (same length, newlines kept), so braces, `;` and identifiers can be
 * searched without false hits.
 */
export function mask(src, { literals = true } = {}) {
  const out = src.split('')
  const n = src.length
  const blank = (from, to) => {
    for (let k = from; k < Math.min(to, n); k++) {
      if (out[k] !== '\n') {
        out[k] = ' '
      }
    }
  }
  let i = 0
  while (i < n) {
    const c = src[i]
    const next = src[i + 1]
    if (c === '/' && next === '/') {
      const end = src.indexOf('\n', i)
      const stop = end === -1 ? n : end
      blank(i, stop)
      i = stop
    }
    else if (c === '/' && next === '*') {
      let depth = 1
      let j = i + 2
      while (j < n && depth > 0) {
        if (src[j] === '/' && src[j + 1] === '*') {
          depth++
          j += 2
        }
        else if (src[j] === '*' && src[j + 1] === '/') {
          depth--
          j += 2
        }
        else {
          j++
        }
      }
      blank(i, j)
      i = j
    }
    else if ((c === 'r' || (c === 'b' && next === 'r')) && /^b?r#*"/.test(src.slice(i, i + 40)) && !/\w/.test(src[i - 1] ?? '')) {
      const m = /^b?r(#*)"/.exec(src.slice(i, i + 40))
      const close = `"${m[1]}`
      const start = i + m[0].length
      const end = src.indexOf(close, start)
      const stop = end === -1 ? n : end
      if (literals) {
        blank(start, stop)
      }
      i = stop + close.length
    }
    else if (c === '"') {
      let j = i + 1
      while (j < n && src[j] !== '"') {
        j += src[j] === '\\' ? 2 : 1
      }
      if (literals) {
        blank(i + 1, j)
      }
      i = j + 1
    }
    else if (c === '\'') {
      const m = /^'(?:\\(?:u\{[0-9a-fA-F]+\}|x[0-9a-fA-F]{2}|.)|[^\\'])'/.exec(src.slice(i, i + 16))
      if (m) {
        if (literals) {
          blank(i + 1, i + m[0].length - 1)
        }
        i += m[0].length
      }
      else {
        i++
      }
    }
    else {
      i++
    }
  }
  return out.join('')
}

export function matchBracket(masked, open) {
  const pairs = { '{': '}', '(': ')', '[': ']' }
  const opener = masked[open]
  const closer = pairs[opener]
  let depth = 0
  for (let i = open; i < masked.length; i++) {
    if (masked[i] === opener) {
      depth++
    }
    else if (masked[i] === closer && --depth === 0) {
      return i
    }
  }
  throw new Error(`unbalanced ${opener} at offset ${open}`)
}

export function stripTestModules(src, masked) {
  const re = /#\[cfg\(test\)\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{/g
  let s = src
  let m = masked
  for (let hit = re.exec(masked); hit; hit = re.exec(masked)) {
    const open = hit.index + hit[0].length - 1
    const close = matchBracket(masked, open)
    const blankRange = str => str.slice(0, hit.index) + str.slice(hit.index, close + 1).replace(/[^\n]/g, ' ') + str.slice(close + 1)
    s = blankRange(s)
    m = blankRange(m)
    re.lastIndex = close + 1
  }
  return { src: s, masked: m }
}

/** 1-based line of an offset. */
export function lineOf(src, offset) {
  let line = 1
  for (let i = 0; i < offset; i++) {
    if (src[i] === '\n') {
      line++
    }
  }
  return line
}

export function docAbove(src, offset) {
  const lines = src.slice(0, offset).split('\n')
  lines.pop()
  const doc = []
  while (lines.length > 0) {
    const line = lines.at(-1).trim()
    if (line.startsWith('///')) {
      doc.unshift(line.replace(/^\/\/\/\s?/, ''))
    }
    else if (line.startsWith('#[') || line.startsWith('//')) {
      if (line.startsWith('//') && !line.startsWith('///')) {
        if (doc.length > 0) {
          break
        }
      }
    }
    else {
      break
    }
    lines.pop()
  }
  return doc.join(' ').trim()
}

export function summary(doc) {
  const text = doc.replace(/\[`([^`]+)`\]\([^)]*\)/g, '`$1`').replace(/\[`([^`]+)`\]/g, '`$1`')
  const m = /^(.+?[.!?])(?:\s|$)/.exec(text)
  return (m ? m[1] : text).trim()
}

export function squash(text) {
  return text.replace(/\s+/g, ' ').replace(/\s*([,()[\]])\s*/g, '$1').replace(/,\]/g, ']').replace(/,\)/g, ')').trim()
}

/**
 * Parse one file's items: functions (with bodies), consts and statics.
 * Test modules are skipped.
 */
export function parseItems(text, file) {
  const stripped = stripTestModules(text, mask(text))
  const src = stripped.src
  const masked = stripped.masked
  const code = mask(src, { literals: false })
  const fns = []
  const fnRe = /\bfn\s+([A-Za-z_]\w*)\s*(?:<[^{;()]*>\s*)?\(/g
  for (let m = fnRe.exec(masked); m; m = fnRe.exec(masked)) {
    const paramsOpen = m.index + m[0].length - 1
    const paramsClose = matchBracket(masked, paramsOpen)
    let j = paramsClose + 1
    while (j < masked.length && masked[j] !== '{' && masked[j] !== ';') {
      if (masked[j] === '(' || masked[j] === '[') {
        j = matchBracket(masked, j)
      }
      j++
    }
    if (masked[j] !== '{') {
      continue
    }
    const close = matchBracket(masked, j)
    const lineStart = masked.lastIndexOf('\n', m.index) + 1
    const header = masked.slice(lineStart, m.index)
    fns.push({
      name: m[1],
      file,
      public: /\bpub\b/.test(header),
      params: masked.slice(paramsOpen + 1, paramsClose),
      body: masked.slice(j + 1, close),
      bodyOffset: j + 1,
      doc: docAbove(src, lineStart),
      line: lineOf(src, m.index),
    })
  }
  const values = []
  const valueRe = /^[ \t]*(pub(?:\([^)]*\))?\s+)?(const|static)\s+([A-Z][A-Z0-9_]*)\s*:\s*/gm
  for (let m = valueRe.exec(masked); m; m = valueRe.exec(masked)) {
    let j = m.index + m[0].length
    const typeStart = j
    while (j < masked.length && masked[j] !== '=' && masked[j] !== ';') {
      if (masked[j] === '(' || masked[j] === '[' || masked[j] === '{') {
        j = matchBracket(masked, j)
      }
      j++
    }
    if (masked[j] !== '=') {
      continue
    }
    const type = squash(src.slice(typeStart, j))
    let k = j + 1
    while (k < masked.length && masked[k] !== ';') {
      if (masked[k] === '(' || masked[k] === '[' || masked[k] === '{') {
        k = matchBracket(masked, k)
      }
      k++
    }
    const lineEnd = src.indexOf('\n', k)
    const trailing = src.slice(k + 1, lineEnd === -1 ? src.length : lineEnd).trim()
    values.push({
      name: m[3],
      kind: m[2],
      file,
      type,
      value: code.slice(j + 1, k).trim(),
      doc: [docAbove(src, m.index), trailing.startsWith('//') ? trailing.replace(/^\/\/\s?/, '') : ''].filter(Boolean).join(' '),
      line: lineOf(src, m.index),
    })
  }
  return { fns, values }
}

/** Rust module path for a file under a crate's `src/` (`ranking::penalties`). */
export function modulePath(file) {
  const rel = file.replace(/^.*?\/src\//, '').replace(/\.rs$/, '')
  return rel.replace(/\/mod$/, '').replace(/^(lib|main)$/, 'crate').split('/').join('::')
}

export function identifiers(code) {
  return code.match(/\b[A-Z_]\w*\b/gi) ?? []
}
