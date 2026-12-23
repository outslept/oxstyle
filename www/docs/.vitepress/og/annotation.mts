const HEADER_EXAMPLE_RE = /<RuleHeader[^>]*\/>\s*```\w+\n([\s\S]*?)```/
const MARKER_LINE_RE = /^\s*(?:\/\*\*?|\/\/)?[\s↑]*↑[\s↑]*$/
const TOKEN_RE =
  /\{\s*\}|[=!<>]=|::|>>>|\/\*.*?\*\/|\/\/.*|"[^"]*"|'[^']*'|[@#.$%!&]?-{0,2}\w[\w-]*(?:\.\d+)?%?|\.\d+\w*|[^\s\w]/g

/** Reads the annotated example that opens most rule pages: a line of code with `↑` markers below it. */
export function parseAnnotation(markdown: string): Annotation | undefined {
  const lines = markdown
    .match(HEADER_EXAMPLE_RE)?.[1]
    ?.split('\n')
    .map((line) => line.replaceAll('\t', '    '))
  if (!lines) return

  const markerIndex = lines.findIndex((line) => MARKER_LINE_RE.test(line))
  const source = lines[markerIndex - 1]
  // Arrows inside the code point at blank lines, and a leading separator means the statement started a line earlier.
  if (!source || /[←↑]|^\s*(?:[,{}+\\]|\/\s)/.test(source)) return

  const label = parseLabel(lines.slice(markerIndex + 1))
  const code = source.trimEnd()
  const columns = [...(lines[markerIndex] ?? '').matchAll(/↑/g)].map((match) => match.index)
  // `/** ↑` cannot point further left than column 4.
  if (columns.length === 1 && columns[0] === 4 && /^\S.{3}[\s\d]/.test(code)) columns[0] = 0
  if (!label || columns.some((column) => column >= code.length)) return

  const indent = code.search(/\S/)
  const marks = mergeMarks(columns.map((column) => getMark(code, column, label))).map((mark) => ({
    end: mark.end - indent,
    start: Math.max(mark.start - indent, 0),
  }))

  return { code: code.slice(indent), label, marks }
}

function parseLabel(lines: string[]) {
  const text: string[] = []

  for (const line of lines) {
    if (!/^\s*(?:\*|\/\/)/.test(line)) break
    text.push(line.replace(/^\s*(?:\*(?!\/)|\/\/)/, '').replace(/\*\/.*$/, '').trim())
    if (line.includes('*/')) break
  }

  const label = text.filter(Boolean).join(' ').replaceAll('`', '').replace(/\.$/, '')
  return label.charAt(0).toUpperCase() + label.slice(1)
}

function getMark(code: string, column: number, label: string): Mark {
  const tokens = [...code.matchAll(TOKEN_RE)].map(({ 0: token, index }) => ({ end: index + token.length, start: index }))
  const token = tokens.find(({ end, start }) => start <= column && column < end)
  if (token) return token

  const previous = tokens.findLast(({ end }) => end <= column)
  if (previous && !/space|combinator/i.test(label)) return previous
  return { end: Math.min(column + 2, code.length), start: Math.max(column - 1, 0) }
}

function mergeMarks(marks: Mark[]) {
  const merged: Mark[] = []

  for (const mark of marks) {
    const last = merged.at(-1)
    if (last && mark.start <= last.end) last.end = Math.max(last.end, mark.end)
    else merged.push({ ...mark })
  }

  return merged
}

export interface Annotation {
  code: string
  label: string
  marks: Mark[]
}

export interface Mark {
  end: number
  start: number
}
