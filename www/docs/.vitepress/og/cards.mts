import { readFileSync } from 'node:fs'
import { createRequire } from 'node:module'

import { measure, render } from 'takumi-js'

import type { Annotation, Mark } from './annotation.mts'

export const CARD_WIDTH = 1200
export const CARD_HEIGHT = 630

const CORAL = '#fd4659'
const INK = '#2a0b14'
const CREAM = '#fff1ea'
const PINK = '#ff9a9c'
const NIGHT = '#0e0a14'
const MUTED = '#a89fae'

const MARGIN = 72
const CONTENT_WIDTH = CARD_WIDTH - MARGIN * 2
const MONO_ADVANCE = 0.6
const EYES = [
  { x: 191, y: 271 },
  { x: 321, y: 271 },
]

const require = createRequire(import.meta.url)
const FONTS = [
  {
    data: readFileSync(
      require.resolve('@fontsource-variable/hanken-grotesk/files/hanken-grotesk-latin-wght-normal.woff2'),
    ),
    name: 'Sans',
  },
  {
    data: readFileSync(
      require.resolve('@fontsource-variable/jetbrains-mono/files/jetbrains-mono-latin-wght-normal.woff2'),
    ),
    name: 'Mono',
  },
]
const LOGO = readFileSync(new URL('../../public/logo-dark.svg', import.meta.url), 'utf8')
const [OX_CURLS = '', ...OX_FACE] = LOGO.match(/<(?:path|g|ellipse|\/g)[^>]*>/g)?.slice(0, -1) ?? []
const WORDMARK = LOGO.match(/<path fill="#fff"[^>]*>/)?.[0] ?? ''

export async function renderHomeCard({ description, diagnostic, headline }: HomeCard) {
  const panelTop = 400
  const size = 68
  const ox = { size: 560, x: 684, y: 44 }

  return renderCard(CORAL, [
    getRails(panelTop, '#e23a4d', '#c42f42', CORAL),
    getOx({ ...ox, curls: INK, gaze: getGaze(diagnostic, panelTop, size) }),
    getWordmark(MARGIN, 50, INK),
    text(headline.join('<br>'), {
      color: INK,
      font: '700 94px/1 Sans',
      left: MARGIN,
      spacing: -0.04,
      top: 118,
    }),
    text(description, { color: INK, font: '500 34px/1.25 Sans', left: MARGIN, top: 326 }),
    getPanel(panelTop, INK),
    getDiagnostic(diagnostic, panelTop, size),
  ])
}

export async function renderRuleCard({ annotation, config, details, name, summary }: RuleCard) {
  const panelTop = 400
  const ox = { size: 380, x: 792, y: 158 }
  const title = await fitTitle(name.split(/(?<=[-/])/), summary, {
    height: 266,
    max: 112,
    width: 710,
  })
  const size = annotation ? fitCode(annotation) : fitText(config[0], 52)

  return renderCard(CORAL, [
    getRails(panelTop, '#e23a4d', '#c42f42', CORAL),
    getOx({ ...ox, curls: INK, gaze: getGaze(annotation, panelTop, size) }),
    getWordmark(MARGIN, 50, INK),
    getDetails(details, INK),
    getTitle(title, summary, INK, INK),
    getPanel(panelTop, INK),
    annotation ? getDiagnostic(annotation, panelTop, size) : getConfig(config, panelTop, size),
  ])
}

export async function renderGuideCard({ description, section, title: name }: GuideCard) {
  const panelTop = 556
  const title = await fitTitle(name.split(/(?<= )/), description, { height: 400, max: 136, width: 650 })

  return renderCard(NIGHT, [
    getRails(panelTop, '#241d2d', '#4a3f56', NIGHT),
    getOx({ curls: CORAL, gaze: { x: 300, y: 250 }, size: 520, x: 740, y: 118 }),
    getWordmark(MARGIN, 50, CREAM),
    getDetails([section], MUTED),
    getTitle({ ...title, top: 124 }, description, '#fff', MUTED),
    getPanel(panelTop, CORAL),
  ])
}

async function renderCard(background: string, layers: string[]) {
  const html = `<div style="position:relative;width:100%;height:100%;overflow:hidden;background:${background}">${layers.join('')}</div>`
  return render(html, { fonts: FONTS, height: CARD_HEIGHT, width: CARD_WIDTH })
}

function getRails(panelTop: number, line: string, border: string, background: string) {
  const inset = MARGIN / 2
  const xs = [inset, CARD_WIDTH - inset]

  return [
    ...xs.map((x) => box(x, 0, 2, CARD_HEIGHT, `background:${line}`)),
    box(0, 24, CARD_WIDTH, 2, `background:${line}`),
    ...xs.map((x) => box(x - 6, 18, 14, 14, `background:${background};border:2px solid ${border};border-radius:2px`)),
    ...xs.map((x) =>
      box(x - 6, panelTop - 13, 14, 14, `background:${background};border:2px solid ${border};border-radius:2px`),
    ),
  ].join('')
}

function getPanel(top: number, color: string) {
  return box(0, top, CARD_WIDTH, CARD_HEIGHT - top, `background:${color}`)
}

function getWordmark(left: number, top: number, color: string) {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="567 100 1190 270">${WORDMARK.replace('#fff', color)}</svg>`
  return image(svg, left, top, 141, 32)
}

function getDetails(details: string[], color: string) {
  const separator = `<span style="width:9px;height:9px;border:2px solid ${color};border-radius:2px"></span>`
  const items = details.map((detail) => `<span>${detail}</span>`).join(separator)
  return box(
    MARGIN,
    46,
    CONTENT_WIDTH,
    40,
    `display:flex;align-items:center;justify-content:flex-end;gap:16px;color:${color};font:500 28px/1 Sans`,
    items,
  )
}

function getTitle(title: Title, summary: string, color: string, summaryColor: string) {
  const lines = title.lines.map(escapeHtml).join('<br>')
  const code = summary
    .split('`')
    .map((part, index) =>
      index % 2 ? `<span style="font-family:Mono;font-size:0.88em;font-variant-ligatures:none">${escapeHtml(part)}</span>` : escapeHtml(part),
    )
    .join('')

  return box(
    MARGIN,
    title.top,
    title.width + 40,
    undefined,
    `color:${color}`,
    `<div style="font:700 ${title.size}px/1 Sans;letter-spacing:-0.035em;white-space:nowrap">${lines}</div>
    <div style="margin-top:22px;width:${title.width}px;color:${summaryColor};font:500 34px/1.25 Sans;text-wrap:balance">${code}</div>`,
  )
}

function getDiagnostic({ code, label, marks }: Annotation, panelTop: number, size: number) {
  const labelSize = fitText(label, 32)
  const top = panelTop + (CARD_HEIGHT - panelTop - size - labelSize - 64) / 2
  const boxes = marks.map((mark) => getMarkBox(mark, size))
  const waveTop = top + size + 10
  const leaderTop = waveTop + 24
  const labelWidth = label.length * labelSize * MONO_ADVANCE
  const [first, last] = [boxes[0], boxes.at(-1)]
  if (!first || !last) return ''

  const start = first.x + first.width / 2
  const end = last.x + last.width / 2
  const labelLeft = Math.min(start, CARD_WIDTH - MARGIN - labelWidth)

  return [
    text(highlightMarks(code, marks), { color: '#c4878d', font: `500 ${size}px/1 Mono`, left: MARGIN, top }),
    ...boxes.map(({ width, x }) => getWave(x, waveTop, width)),
    ...boxes.map(({ width, x }) => box(x + width / 2 - 1.5, leaderTop, 3, 24, `background:${CORAL}`)),
    box(start - 1.5, leaderTop + 22, end - start + 3, 3, `background:${CORAL}`),
    text(escapeHtml(label), { color: PINK, font: `500 ${labelSize}px/1 Mono`, left: labelLeft, top: leaderTop + 34 }),
  ].join('')
}

function getConfig([key, value]: RuleCard['config'], panelTop: number, size: number) {
  return text(`${escapeHtml(key)}<br><span style="color:#fff">  ${escapeHtml(value)}</span>`, {
    color: '#c4878d',
    font: `500 ${size}px/1.5 Mono`,
    left: MARGIN,
    top: panelTop + (CARD_HEIGHT - panelTop - size * 3) / 2,
  })
}

function getWave(left: number, top: number, width: number) {
  const count = Math.max(Math.round(width / 26), 1)
  const step = (width - 6) / count / 2
  const path = Array.from({ length: count * 2 }, (_, index) => `q${step / 2} ${index % 2 ? 14 : -14} ${step} 0`)
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} 22"><path fill="none" stroke="${CORAL}" stroke-width="6" stroke-linecap="round" d="M3 11${path.join('')}"/></svg>`
  return image(svg, left, top, width, 22)
}

function getOx({ curls, gaze, size, x, y }: Ox) {
  const scale = size / 512
  const pupils = EYES.map((eye) => {
    const dx = gaze.x - (x + eye.x * scale)
    const dy = gaze.y - (y + eye.y * scale)
    const distance = Math.hypot(dx, dy) || 1
    return `<ellipse cx="${eye.x + (dx / distance) * 12}" cy="${eye.y + (dy / distance) * 16}" rx="14" ry="17" fill="${INK}"/>`
  })
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512">${OX_CURLS.replace(CORAL, curls)}${OX_FACE.join('')}${pupils.join('')}</svg>`
  return image(svg, x, y, size, size)
}

function getGaze(annotation: Annotation | undefined, panelTop: number, size: number) {
  const { width, x } = getMarkBox(annotation?.marks[0] ?? { end: 6, start: 0 }, size)
  return { x: x + width / 2, y: panelTop + 80 }
}

function getMarkBox({ end, start }: Mark, size: number) {
  return { width: (end - start) * size * MONO_ADVANCE, x: MARGIN + start * size * MONO_ADVANCE }
}

function highlightMarks(code: string, marks: Annotation['marks']) {
  let html = ''
  let offset = 0
  for (const { end, start } of marks) {
    html += `${escapeHtml(code.slice(offset, start))}<span style="color:#fff">${escapeHtml(code.slice(start, end))}</span>`
    offset = end
  }
  return html + escapeHtml(code.slice(offset))
}

function fitText(value: string, max: number, width = CONTENT_WIDTH) {
  return Math.min(max, width / (value.length * MONO_ADVANCE))
}

const MAX_CODE_FONT_SIZE = 64
const MIN_CODE_SLICE_LENGTH = 40
const MARK_TAIL_LENGTH = 6
const FULL_CODE_LENGTH = 48

function fitCode({ code, marks }: Annotation) {
  const lastMarkEnd = marks.at(-1)?.end ?? 0
  const showFullCode = code.length <= Math.max(lastMarkEnd + MARK_TAIL_LENGTH, FULL_CODE_LENGTH)
  const visibleLength = showFullCode ? code.length : Math.max(lastMarkEnd, MIN_CODE_SLICE_LENGTH)
  return fitText(code.slice(0, visibleLength), MAX_CODE_FONT_SIZE)
}

async function fitTitle(segments: string[], summary: string, { height, max, width }: TitleBounds): Promise<Title> {
  const widths = await Promise.all(segments.map((segment) => measureEmWidth(segment, 700, -0.035)))
  const summaryWidth = await measureEmWidth(summary, 500, 0)
  const summaryHeight = 22 + Math.ceil((summaryWidth * 34 * 1.06) / width) * 34 * 1.25

  for (let size = max; ; size -= 2) {
    const lines = breakLines(segments, widths, width / size)
    if (!lines || lines.length > 3 || lines.length * size + summaryHeight > height) continue
    return { lines: balanceLines(segments, widths, lines), size, top: 106, width }
  }
}

function balanceLines(segments: string[], widths: number[], lines: string[]) {
  const total = widths.reduce((sum, width) => sum + width, 0)

  for (let limit = total / lines.length; ; limit += 0.1) {
    const balanced = breakLines(segments, widths, limit)
    if (balanced && balanced.length <= lines.length) return balanced
  }
}

function breakLines(segments: string[], widths: number[], limit: number) {
  const lines: string[] = []
  let used = Infinity

  for (const [index, segment] of segments.entries()) {
    const width = widths[index] ?? 0
    if (width > limit) return
    if (used + width > limit) {
      lines.push(segment)
      used = width
    } else {
      lines[lines.length - 1] += segment
      used += width
    }
  }

  return lines
}

async function measureEmWidth(value: string, weight: number, spacing: number) {
  const { width } = await measure(
    `<span style="display:inline-block;font:${weight} 100px/1 Sans;letter-spacing:${spacing}em;white-space:pre">${escapeHtml(value)}</span>`,
    { fonts: FONTS },
  )
  return width / 100
}

function text(html: string, { color, font, left, spacing = 0, top, width }: TextOptions) {
  return box(left, top, width, undefined, `color:${color};font:${font};letter-spacing:${spacing}em;white-space:pre;font-variant-ligatures:none`, html)
}

function image(svg: string, left: number, top: number, width: number, height: number) {
  const source = `data:image/svg+xml;base64,${Buffer.from(svg).toString('base64')}`
  return `<img src="${source}" style="position:absolute;left:${left}px;top:${top}px;width:${width}px;height:${height}px">`
}

function box(left: number, top: number, width: number | undefined, height: number | undefined, style: string, html = '') {
  const size = `${width === undefined ? '' : `width:${width}px;`}${height === undefined ? '' : `height:${height}px;`}`
  return `<div style="position:absolute;box-sizing:border-box;left:${left}px;top:${top}px;${size}${style}">${html}</div>`
}

function escapeHtml(value: string) {
  return value.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;')
}

export interface GuideCard {
  description: string
  section: string
  title: string
}

export interface HomeCard {
  description: string
  diagnostic: Annotation
  headline: string[]
}

export interface RuleCard {
  annotation?: Annotation | undefined
  config: [key: string, value: string]
  details: string[]
  name: string
  summary: string
}

interface Ox {
  curls: string
  gaze: { x: number; y: number }
  size: number
  x: number
  y: number
}

interface TextOptions {
  color: string
  font: string
  left: number
  spacing?: number
  top: number
  width?: number
}

interface Title {
  lines: string[]
  size: number
  top: number
  width: number
}

interface TitleBounds {
  height: number
  max: number
  width: number
}
