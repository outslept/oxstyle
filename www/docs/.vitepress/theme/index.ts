// Custom VitePress theme: wrap the default layout with the landing sections and
// register components used by generated rule pages.

import type { Theme } from 'vitepress'
import { h } from 'vue'
import DefaultTheme from 'vitepress/theme'

import BrandMark from './components/BrandMark.vue'
import HeroSection from './components/HeroSection.vue'
import HomeSections from './components/HomeSections.vue'
import RuleExplorer from './components/RuleExplorer.vue'
import RuleHeader from './components/RuleHeader.vue'
import RuleOptions from './components/RuleOptions.vue'

import './tokens.css'
import './base.css'
import './layout.css'

export default {
  Layout() {
    return h(DefaultTheme.Layout, null, {
      'home-hero-before': () => h(HeroSection),
      'home-hero-after': () => h(HomeSections),
      'nav-bar-title-after': () => h(BrandMark),
    })
  },

  enhanceApp(ctx) {
    DefaultTheme.enhanceApp(ctx)

    const { app } = ctx

    // Register globally so generated markdown pages need no imports.
    app.component('RuleExplorer', RuleExplorer)
    app.component('RuleHeader', RuleHeader)
    app.component('RuleOptions', RuleOptions)
  },
} satisfies Theme
