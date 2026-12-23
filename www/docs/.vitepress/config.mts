// VitePress site config: version, navigation, sidebar, search and footer links.

import { readFileSync } from 'node:fs'
import { defineConfig } from 'vitepress'
import { createSocialHead } from './og/index.mts'

// Cargo.toml is the single source for the documented release version.
const version =
  readFileSync(new URL('../../../Cargo.toml', import.meta.url), 'utf8').match(
    /^version = "([^"]+)"/m,
  )?.[1] ?? ''

const repository = 'https://github.com/outslept/oxstyle'

const guideSidebar = [
  {
    text: 'Overview',
    link: '/guide/',
  },

  {
    text: 'Configure and Integrate',
    items: [
      { text: 'Quickstart', link: '/guide/quickstart' },
      { text: 'Configuration', link: '/guide/configuration' },
      { text: 'Coding agents', link: '/guide/coding-agents' },
      { text: 'Editor setup', link: '/guide/editors' },
      { text: 'CI & other setup', link: '/guide/ci' },
      { text: 'Nested configs', link: '/guide/nested-configs' },
    ],
  },

  {
    text: 'Features',
    items: [
      { text: 'Built-in plugins', link: '/guide/plugins' },
      { text: 'Automatic fixes', link: '/guide/automatic-fixes' },
      { text: 'Ignore files', link: '/guide/ignore-files' },
      { text: 'Inline ignore comments', link: '/guide/ignore-comments' },
      { text: 'Output formats', link: '/guide/output-formats' },
      { text: 'Caching', link: '/guide/caching' },
      { text: 'Syntaxes & embedded styles', link: '/guide/syntaxes' },
    ],
  },

  {
    text: 'Migration',
    items: [{ text: 'From Stylelint', link: '/guide/migration-from-stylelint' }],
  },

  {
    text: 'Reference',
    items: [
      { text: 'Rules reference', link: '/rules/' },
      { text: 'CLI reference', link: '/guide/cli' },
      { text: 'Config file reference', link: '/guide/config-reference' },
      { text: 'LSP config reference', link: '/guide/lsp-config' },
      { text: 'Versioning', link: '/guide/versioning' },
    ],
  },
]

export default defineConfig({
  title: 'Oxstyle',
  description: 'CSS, SCSS, Sass and Less linter written in Rust',
  head: [
    ['link', { rel: 'icon', type: 'image/svg+xml', href: '/favicon.svg' }],
    ['link', { rel: 'icon', type: 'image/x-icon', href: '/favicon.ico' }],
    ['link', { rel: 'apple-touch-icon', sizes: '180x180', href: '/apple-touch-icon.png' }],
  ],
  transformHead: createSocialHead,
  themeConfig: {
    siteTitle: false,

    nav: [
      { text: 'Guide', link: '/guide/', activeMatch: '^/guide/(?!config)' },

      { text: 'Config', link: '/guide/configuration', activeMatch: '^/guide/config' },

      { text: 'Rules', link: '/rules/', activeMatch: '^/rules/' },

      {
        text: version ? `v${version}` : 'Version',
        items: [
          {
            text: version ? `v${version}` : 'Latest',
            link: `${repository}/releases/latest`,
          },
          { text: 'Changelog', link: `${repository}/releases` },
          { text: 'Contributing', link: `${repository}/blob/dev/CONTRIBUTING.md` },
        ],
      },
    ],

    sidebar: {
      '/guide/': guideSidebar,
      '/rules/': guideSidebar,
    },

    search: { provider: 'local' },

    socialLinks: [{ icon: 'github', link: repository }],

    footer: {
      message: 'Released under the MIT License.',
      copyright: 'Copyright © 2026 Oxstyle contributors',
    },
  },
})
