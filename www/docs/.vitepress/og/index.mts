import { mkdir, readFile, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'

import type { HeadConfig, TransformContext } from 'vitepress'

import rulesData from '../rules.generated.json'
import { parseAnnotation } from './annotation.mts'
import { CARD_HEIGHT, CARD_WIDTH, renderGuideCard, renderHomeCard, renderRuleCard } from './cards.mts'

const SITE_ORIGIN = 'https://oxstyle.vercel.app'
const HOME_HEADLINE = ['The CSS linter', 'written in Rust']
const FIX_LABELS = new Map([
  ['conditional', 'Conditionally fixable'],
  ['fix', 'Fixable'],
])
const RULES = new Map<string, Rule>(
  rulesData.groups.flatMap((group) =>
    group.rules.map((rule) => [`${rule.link.slice(1)}.md`, { ...rule, group: group.label }]),
  ),
)

/** Writes the social card of a page into the build output and returns the tags that point to it. */
export async function createSocialHead(context: TransformContext): Promise<HeadConfig[]> {
  const { page, pageData, siteConfig, siteData } = context
  if (pageData.isNotFound) return []

  const imagePath = `og/${page.replace(/\.md$/, '.png')}`
  const imageFile = join(siteConfig.outDir, imagePath)
  await mkdir(dirname(imageFile), { recursive: true })
  await writeFile(imageFile, await renderCard(context))

  const isHome = page === 'index.md'
  const title = isHome ? `${siteData.title}: ${HOME_HEADLINE.join(' ')}` : pageData.title
  const description = context.description.replaceAll('`', '')
  const baseUrl = `${SITE_ORIGIN}${siteData.base}`
  const path = page.replace(/(^|\/)index\.md$/, '$1').replace(/\.md$/, siteConfig.cleanUrls ? '' : '.html')

  return [
    ['meta', { property: 'og:type', content: isHome ? 'website' : 'article' }],
    ['meta', { property: 'og:site_name', content: siteData.title }],
    ['meta', { property: 'og:title', content: title }],
    ['meta', { property: 'og:description', content: description }],
    ['meta', { property: 'og:url', content: `${baseUrl}${path}` }],
    ['meta', { property: 'og:image', content: `${baseUrl}${imagePath}` }],
    ['meta', { property: 'og:image:type', content: 'image/png' }],
    ['meta', { property: 'og:image:width', content: String(CARD_WIDTH) }],
    ['meta', { property: 'og:image:height', content: String(CARD_HEIGHT) }],
    ['meta', { property: 'og:image:alt', content: `${title}. ${description}` }],
    ['meta', { name: 'twitter:card', content: 'summary_large_image' }],
  ]
}

async function renderCard({ description, page, pageData, siteConfig }: TransformContext) {
  if (page === 'index.md') {
    return renderHomeCard({
      description: 'A drop-in replacement for Stylelint',
      diagnostic: {
        code: 'color: #ffffff;',
        label: 'Expected "#ffffff" to be "#fff"',
        marks: [{ end: 14, start: 7 }],
      },
      headline: HOME_HEADLINE,
    })
  }

  const rule = RULES.get(page)
  if (!rule) {
    return renderGuideCard({
      description,
      section: page.startsWith('guide/') ? 'Guide' : 'Reference',
      title: pageData.title,
    })
  }

  return renderRuleCard({
    annotation: parseAnnotation(await readFile(join(siteConfig.srcDir, page), 'utf8')),
    config: [`"${rule.name}":`, JSON.stringify(rule.configuration.primarySample)],
    details: [
      rule.group,
      `${rule.category.charAt(0).toUpperCase()}${rule.category.slice(1)}`,
      rule.recommended && 'Recommended',
      FIX_LABELS.get(rule.fix),
    ].filter((detail) => typeof detail === 'string'),
    name: rule.name,
    summary: description,
  })
}

type Rule = (typeof rulesData.groups)[number]['rules'][number] & { group: string }
