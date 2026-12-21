import { defineConfig } from 'vitepress'

export default defineConfig({
  title: 'oxstyle',
  description: 'CSS, SCSS, Sass and Less linter written in Rust',
  themeConfig: {
    nav: [{ text: 'Home', link: '/' }],
    socialLinks: [{ icon: 'github', link: 'https://github.com/outslept/oxstyle' }],
  },
})
