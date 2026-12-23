<script setup lang="ts">
import { onMounted, onUnmounted, ref } from 'vue'
import rulesData from '../../rules.generated.json'

interface Rule {
  name: string
  summary: string
  category: string
  fix: 'none' | 'fix' | 'conditional'
  recommended: boolean
  link: string
}

interface RuleGroup {
  id: string
  label: string
  rules: Rule[]
}

const groups = (rulesData.groups as RuleGroup[]).filter((group) => group.rules.length > 0)

const total =
  (rulesData as { total?: number }).total ??
  groups.reduce((sum, group) => sum + group.rules.length, 0)

const allRules = groups.flatMap((group) => group.rules)

const featuredRuleNames = [
  'block-no-empty',
  'color-hex-length',
  'color-no-hex',
  'color-no-invalid-hex',
  'selector-class-pattern',
  'value-keyword-case',
  'comment-no-empty',
  'selector-pseudo-class-no-unknown',
  'media-feature-name-no-unknown',
]

const featuredRules = featuredRuleNames
  .map((name) => allRules.find((rule) => rule.name === name))
  .filter((rule): rule is Rule => Boolean(rule))

const features = [
  {
    id: 'speed',
    tab: 'speed',
    title: 'It\'s fast!',
    body: 'Native Rust speed, with the same Stylelint config and matching diagnostics.',
    label: 'Benchmarks',
    link: 'https://github.com/outslept/oxstyle/blob/main/tasks/benchmark/README.md',
  },

  {
    id: 'rules',
    tab: 'rules',
    title: 'Every rule, documented.',
    body: `All ${total} rules have generated pages with options, defaults and fixability.`,
    label: 'Explore rules',
    link: '/rules/',
  },

  {
    id: 'fixes',
    tab: 'fixes',
    title: 'Fixes that match Stylelint.',
    body: 'Run --fix in strict or lax mode. Conditional fixes are marked in the explorer.',
    label: 'Command line reference',
    link: '/guide/cli',
  },

  {
    id: 'integrations',
    tab: 'integrations',
    title: 'Works where you do.',
    body: 'Use Oxstyle in your editor, CI, or existing toolchain.',
    label: 'Integration guide',
    link: '/guide/editors',
  },
]

const activeFeature = ref(0)

let frame = 0

function updateActive() {
  frame = 0
  const bar = document.querySelector<HTMLElement>('.ox-feature-tabs')
  const offset = Math.max(bar?.getBoundingClientRect().bottom ?? 0, 0) + 48
  let next = 0
  for (let index = 0; index < features.length; index += 1) {
    const element = document.getElementById(features[index].id)
    if (element && element.getBoundingClientRect().top <= offset) next = index
  }
  activeFeature.value = next
}

function onScroll() {
  if (frame) return
  frame = requestAnimationFrame(updateActive)
}

onMounted(() => {
  updateActive()
  window.addEventListener('scroll', onScroll, { passive: true })
})

onUnmounted(() => {
  window.removeEventListener('scroll', onScroll)
  if (frame) cancelAnimationFrame(frame)
})
</script>

<template>
  <div>
    <section class="ox-band" aria-labelledby="features-title">
      <div class="ox-band-head">
        <h2 id="features-title" class="ox-section-title">
          A CSS linter built for real projects.
        </h2>
      </div>

      <nav class="ox-feature-tabs" aria-label="Features">
        <a
          v-for="(feature, index) in features"
          :key="feature.id"
          class="ox-feature-tab"
          :class="{ 'is-active': activeFeature === index }"
          :href="`#${feature.id}`"
          @click="activeFeature = index"
        >
          {{ feature.tab }}
        </a>
        <span
          class="ox-feature-tab-indicator"
          aria-hidden="true"
          :style="{
            width: `${100 / features.length}%`,
            transform: `translateX(${activeFeature * 100}%)`,
          }"
        />
      </nav>

      <div>
        <section
          v-for="feature in features"
          :id="feature.id"
          :key="feature.id"
          class="ox-feature-panel"
          :aria-labelledby="`feature-title-${feature.id}`"
        >
          <div class="ox-feature-panel-copy">
            <h3 :id="`feature-title-${feature.id}`">{{ feature.title }}</h3>
            <p>{{ feature.body }}</p>
            <a class="ox-feature-link" :href="feature.link">
              {{ feature.label }}
              <span aria-hidden="true">→</span>
            </a>
          </div>

          <div v-if="feature.id === 'speed'" class="ox-visual ox-speed">
            <div class="ox-visual-bar">
              <span class="ox-speed-files">carbon-svelte / 289 files</span>
              <span class="ox-speed-summary"><strong>~65×</strong> faster</span>
            </div>
            <div class="ox-speed-rows">
              <div class="ox-speed-row ox-speed-row--oxstyle">
                <span class="ox-speed-name">Oxstyle</span>
                <span class="ox-speed-track">
                  <i class="ox-speed-bar ox-speed-bar--oxstyle"></i>
                </span>
                <span class="ox-speed-time">~95 ms</span>
              </div>

              <div class="ox-speed-row">
                <span class="ox-speed-name">stylelint</span>
                <span class="ox-speed-track">
                  <i class="ox-speed-bar ox-speed-bar--stylelint"></i>
                </span>
                <span class="ox-speed-time">~6 s</span>
              </div>
            </div>
            <p class="ox-speed-note">
              Ran on Windows 10, i3-1115G4, 8 GB RAM, Node 26.13.
            </p>
          </div>

          <ul v-else-if="feature.id === 'rules'" class="ox-rules-list" aria-hidden="true">
            <li v-for="rule in featuredRules" :key="rule.name" class="ox-rule-preview">
              <code class="ox-rule-preview-name">{{ rule.name }}</code>
              <p class="ox-rule-preview-summary">{{ rule.summary }}</p>
            </li>
          </ul>

          <a
            v-else-if="feature.id === 'fixes'"
            class="ox-conformance"
            href="https://github.com/outslept/oxstyle/blob/main/tasks/conformance/snapshots/summary.snap"
            target="_blank"
            rel="noopener noreferrer"
          >
            <span class="ox-conformance-grid" aria-hidden="true">
              <i v-for="caseIndex in 80" :key="caseIndex"></i>
            </span>
            <span class="ox-conformance-note">
              <strong>21,932</strong> upstream Stylelint test cases pass in strict mode.
            </span>
          </a>

          <div v-else class="ox-integrations-wrap">
            <div class="ox-integrations">
              <article class="ox-integration">
                <img
                  class="ox-integration-icon"
                  src="/icons/integrations/vscode.svg"
                  alt=""
                  width="100"
                  height="100"
                  loading="lazy"
                  decoding="async"
                />
                <h4>VS Code</h4>
                <p>Official extension with instant diagnostics.</p>
              </article>

              <article class="ox-integration">
                <img
                  class="ox-integration-icon"
                  src="/icons/integrations/zed.webp"
                  alt=""
                  width="102"
                  height="102"
                  loading="lazy"
                  decoding="async"
                />
                <h4>Zed</h4>
                <p>Diagnostics, quick fixes and formatting.</p>
              </article>

              <article class="ox-integration">
                <img
                  class="ox-integration-icon"
                  src="/icons/integrations/neovim.svg"
                  alt=""
                  width="601"
                  height="736"
                  loading="lazy"
                  decoding="async"
                />
                <h4>Neovim</h4>
                <p>LSP support with commands and code actions.</p>
              </article>

              <article class="ox-integration">
                <svg
                  class="ox-integration-icon"
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  stroke-width="1.7"
                  stroke-linecap="round"
                  stroke-linejoin="round"
                  aria-hidden="true"
                >
                  <path d="M13 2 4 14h6l-1 8 9-12h-6l1-8Z" />
                </svg>
                <h4>CI</h4>
                <p>Fast CI runs with your existing config.</p>
              </article>

              <article class="ox-integration">
                <svg
                  class="ox-integration-icon"
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  stroke-width="1.7"
                  stroke-linecap="round"
                  stroke-linejoin="round"
                  aria-hidden="true"
                >
                  <path d="M10 13a5 5 0 0 0 7.07 0l2.12-2.12a5 5 0 0 0-7.07-7.07L11 4.93" />
                  <path d="M14 11a5 5 0 0 0-7.07 0L4.81 13.12a5 5 0 0 0 7.07 7.07L13 19.07" />
                </svg>
                <h4>Pre-commit</h4>
                <p>Use with Husky, Lefthook or any git hook.</p>
              </article>

              <article class="ox-integration">
                <svg
                  class="ox-integration-icon"
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  stroke-width="1.7"
                  stroke-linecap="round"
                  stroke-linejoin="round"
                  aria-hidden="true"
                >
                  <path d="M12 3 4 7.5v9L12 21l8-4.5v-9L12 3Z" />
                  <path d="m4 7.5 8 4.5 8-4.5M12 12v9" />
                </svg>
                <h4>Any project</h4>
                <p>Works with React, Astro, Svelte and more.</p>
              </article>
            </div>
          </div>
        </section>
      </div>
    </section>

    <section class="ox-band ox-band--ticks ox-spacer" aria-hidden="true"></section>

    <section class="ox-band ox-band--ticks ox-band--cta" aria-labelledby="cta-title">
      <h2 id="cta-title" class="ox-section-title">
        Start linting with Oxstyle
      </h2>
      <p class="ox-section-lead">

        Run it on a file or a whole project. Bring your Stylelint config, disable comments and
        editor workflow.
      </p>
      <div class="ox-actions">
        <a class="ox-button ox-button--primary" href="/guide/">Get started</a>
      </div>
    </section>
  </div>
</template>

<style scoped>
.ox-band {
  position: relative;
  inline-size: calc(100% - 2rem);
  max-inline-size: var(--ox-layout-max-width);
  margin-inline: auto;
  border-block-start: 1px solid var(--ox-border);
  border-inline-end: 1px solid var(--ox-border);
  border-inline-start: 1px solid var(--ox-border);
  background-color: var(--ox-bg);
}

.ox-band--ticks::before,
.ox-band--ticks::after {
  position: absolute;
  inset-block-start: -3px;
  z-index: var(--ox-z-ticks);
  box-sizing: border-box;
  inline-size: 7px;
  block-size: 7px;
  border: 1px solid var(--ox-divider);
  border-radius: 1px;
  background-color: var(--ox-bg);
  content: '';
  pointer-events: none;
}

.ox-band--ticks::before {
  inset-inline-start: -3px;
}

.ox-band--ticks::after {
  inset-inline-end: -3px;
}

.ox-section-title {
  margin-block: 0;
  margin-inline: 0;
  color: var(--ox-text);
  font-size: clamp(1.9rem, 3.2vw, var(--ox-text-heading));
  font-weight: var(--ox-weight-semibold);
  letter-spacing: var(--ox-tracking-tight);
  line-height: var(--ox-leading-tight);
  text-wrap: balance;
}

.ox-section-lead {
  margin-block: 0;
  margin-inline: 0;
  max-inline-size: 36rem;
  color: var(--ox-text-2);
  font-size: var(--ox-text-body);
  line-height: var(--ox-leading-body);
  text-wrap: pretty;
}

.ox-band-head {
  display: block flex;
  align-items: center;
  justify-content: center;
  padding-block: var(--ox-space-10);
  padding-inline: var(--ox-space-6);
  border-block-end: 1px solid var(--ox-border);
  text-align: center;
}

.ox-band-head .ox-section-title {
  max-inline-size: 24ch;
}

.ox-feature-tabs {
  position: sticky;
  inset-block-start: 0;
  z-index: 5;
  display: block grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  border-block-end: 1px solid var(--ox-border);
  background-color: var(--ox-bg);
}

@media (width >= 960px) {
  .ox-feature-tabs {
    inset-block-start: var(--vp-nav-height);
  }
}

.ox-feature-tab {
  position: relative;
  display: block flex;
  align-items: center;
  justify-content: center;
  padding-block: 0.875rem;
  padding-inline: 0.5rem;
  border-inline-start: 1px solid var(--ox-border);
  color: var(--ox-text-2);
  font-family: var(--ox-font-mono);
  font-size: var(--ox-text-sm);
  font-weight: var(--ox-weight-medium);
  line-height: 1.4;
  text-decoration: none;
  transition:
    background-color var(--ox-duration-base) var(--ox-ease-out),
    color var(--ox-duration-base) var(--ox-ease-out);
}

.ox-feature-tab:first-child {
  border-inline-start: 0;
}

.ox-feature-tab.is-active {
  color: var(--ox-text);
}

.ox-feature-tab:focus-visible {
  outline: 2px solid var(--ox-focus-ring);
  outline-offset: -2px;
}

.ox-feature-tab-indicator {
  position: absolute;
  inset-block-end: -1px;
  inset-inline-start: 0;
  block-size: 2px;
  background-color: var(--ox-accent);
  pointer-events: none;
}

@media (prefers-reduced-motion: no-preference) {
  .ox-feature-tab-indicator {
    transition: transform var(--ox-duration-slow) var(--ox-ease-out);
  }
}

.ox-feature-panel {
  display: block grid;
  grid-template-columns: minmax(0, 1fr);
  gap: var(--ox-space-6);
  padding-block: var(--ox-space-10);
  padding-inline: var(--ox-space-6);
  scroll-margin-block-start: 49px;
}

@media (width >= 960px) {
  .ox-feature-panel {
    scroll-margin-block-start: calc(var(--vp-nav-height) + 49px);
  }
}

.ox-feature-panel + .ox-feature-panel {
  border-block-start: 1px solid var(--ox-border);
}

.ox-feature-panel-copy {
  display: block flex;
  flex-direction: column;
  align-items: flex-start;
  gap: var(--ox-space-4);
  min-inline-size: 0;
  max-inline-size: 34rem;
}

.ox-feature-panel-copy h3 {
  margin-block: 0;
  margin-inline: 0;
  color: var(--ox-text);
  font-size: var(--ox-text-title);
  font-weight: var(--ox-weight-semibold);
  letter-spacing: -0.01em;
  line-height: var(--ox-leading-snug);
}

.ox-feature-panel-copy p {
  margin-block: 0;
  margin-inline: 0;
  color: var(--ox-text-2);
  font-size: var(--ox-text-body);
  line-height: var(--ox-leading-body);
}

.ox-visual {
  display: block flex;
  flex-direction: column;
  gap: var(--ox-space-3);
  min-inline-size: 0;
  padding-block: var(--ox-space-5);
  padding-inline: var(--ox-space-5);
  border: 1px solid var(--ox-border);
  border-radius: var(--ox-radius-xl);
  background-color: var(--ox-bg-soft);
}

.ox-speed {
  background-color: transparent;
}

.ox-visual-bar {
  display: block flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: var(--ox-space-2) var(--ox-space-3);
}

.ox-speed-files {
  min-inline-size: 0;
  color: var(--ox-text-2);
  font-family: var(--ox-font-mono);
  font-size: 12px;
  line-height: 1.4;
}

.ox-speed-rows {
  display: block flex;
  flex-direction: column;
  gap: var(--ox-space-3);
  padding-block: var(--ox-space-1);
  container-type: inline-size;
}

.ox-speed-row {
  display: block grid;
  grid-template-areas: 'name track time';
  grid-template-columns: minmax(0, max-content) minmax(2.5rem, 1fr) auto;
  align-items: center;
  gap: var(--ox-space-3);
}

.ox-speed-name {
  grid-area: name;
  min-inline-size: 0;
  overflow-wrap: anywhere;
}

.ox-speed-track {
  grid-area: track;
}

.ox-speed-time {
  grid-area: time;
}

.ox-speed-name,
.ox-speed-time {
  font-family: var(--ox-font-mono);
  font-size: 13px;
  line-height: 1.4;
}

.ox-speed-name {
  color: var(--ox-text-2);
}

.ox-speed-row--oxstyle .ox-speed-name {
  color: var(--ox-accent-strong);
  font-weight: 500;
}

.ox-speed-time {
  color: var(--ox-text-2);
  text-align: end;
  white-space: nowrap;
}

.ox-speed-row--oxstyle .ox-speed-time {
  color: var(--ox-text);
  font-weight: 600;
}

.ox-speed-track {
  display: block flow;
  block-size: 8px;
  overflow: hidden;
  border-radius: var(--ox-radius-pill);
  background-color: var(--ox-bg-soft);
}

@container (inline-size <= 22rem) {
  .ox-speed-row {
    grid-template-areas: 'name time' 'track track';
    grid-template-columns: minmax(0, 1fr) auto;
    row-gap: 0.375rem;
  }
}

.ox-speed-bar {
  display: block flow;
  block-size: 100%;
  border-radius: inherit;
}

.ox-speed-bar--oxstyle {
  inline-size: 1.5%;
  min-inline-size: 6px;
  background-color: var(--ox-accent);
}

.ox-speed-bar--stylelint {
  inline-size: 100%;
  background-color: var(--ox-text-3);
}

.ox-speed-summary {
  display: inline flex;
  flex-shrink: 0;
  align-items: baseline;
  gap: 0.3rem;
  color: var(--ox-text-2);
  font-size: 12px;
  line-height: 1.4;
}

.ox-speed-summary strong {
  color: var(--ox-accent-strong);
  font-size: var(--ox-text-base);
  font-weight: 600;
}

.ox-speed-note {
  margin-block: 0;
  margin-inline: 0;
  padding-block-start: var(--ox-space-3);
  border-block-start: 1px solid var(--ox-border);
  color: var(--ox-text-3);
  font-size: 12px;
  line-height: 1.5;
}

.ox-rules-list {
  display: block flex;
  flex-direction: column;
  gap: 6px;
  inline-size: 100%;
  max-inline-size: 36rem;
  max-block-size: 20rem;
  margin-block: 0;
  margin-inline: 0;
  padding-block: 0;
  padding-inline: 0;
  overflow: hidden;
  list-style: none;
  container-type: inline-size;
  mask-image: linear-gradient(to bottom, oklch(0.0% 0.000 0.0deg) 0%, oklch(0.0% 0.000 0.0deg) 68%, transparent 100%);
}

.ox-rule-preview {
  display: block grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 0.2rem var(--ox-space-3);
  align-items: baseline;
  padding-block: 0.45rem;
  padding-inline: 0.75rem;
  border: 1px solid var(--ox-border);
  border-radius: var(--ox-radius-md);
}

.ox-rule-preview-name {
  color: var(--ox-text);
  font-family: var(--ox-font-mono);
  font-size: 12px;
  font-weight: 600;
  line-height: 1.4;
  overflow-wrap: anywhere;
}

.ox-rule-preview-summary {
  margin-block: 0;
  margin-inline: 0;
  color: var(--ox-text-2);
  font-size: 12px;
  line-height: 1.45;
}

@container (inline-size <= 30rem) {
  .ox-rule-preview {
    grid-template-columns: minmax(0, 1fr);
  }
}

.ox-integrations-wrap {
  inline-size: 100%;
  min-inline-size: 0;
  container-type: inline-size;
}

.ox-integrations {
  display: block grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: var(--ox-space-3);
  inline-size: 100%;
  min-inline-size: 0;
}

@container (inline-size > 18rem) {
  .ox-integrations {
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
}

.ox-integration {
  display: block flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 0.35rem;
  min-inline-size: 0;
  padding-block: var(--ox-space-4);
  padding-inline: var(--ox-space-4);
  border: 1px solid var(--ox-border);
  border-radius: var(--ox-radius-lg);
}

.ox-integration-icon {
  display: block flow;
  flex: none;
  inline-size: 34px;
  block-size: 34px;
  margin-block-end: 0.35rem;
  object-fit: contain;
  color: var(--ox-text);
}

.ox-integration h4 {
  margin-block: 0;
  margin-inline: 0;
  color: var(--ox-text);
  font-size: 14px;
  font-weight: 600;
  line-height: 1.35;
}

.ox-integration p {
  margin-block: 0;
  margin-inline: 0;
  color: var(--ox-text-2);
  font-size: 12.5px;
  line-height: 1.45;
  overflow-wrap: anywhere;
}

@container (inline-size <= 26rem) {
  .ox-integration {
    gap: 0.2rem;
    padding-block: var(--ox-space-3);
    padding-inline: var(--ox-space-3);
  }

  .ox-integration-icon {
    inline-size: 28px;
    block-size: 28px;
    margin-block-end: 0.2rem;
  }

  .ox-integration h4 {
    font-size: 13px;
  }

  .ox-integration p {
    font-size: 11.5px;
    line-height: 1.4;
  }
}

.ox-conformance {
  display: block flex;
  flex-direction: column;
  align-items: flex-start;
  gap: var(--ox-space-4);
  color: var(--ox-text);
  text-decoration: none;
}

.ox-conformance:focus-visible {
  border-radius: var(--ox-radius-sm);
  outline: 2px solid var(--ox-focus-ring);
  outline-offset: 4px;
}

.ox-conformance-grid {
  display: block grid;
  grid-template-columns: repeat(16, minmax(0, 1fr));
  gap: clamp(5px, 0.75vw, 10px);
  inline-size: min(100%, 600px);
  mask-image: linear-gradient(110deg, oklch(0.0% 0.000 0.0deg) 0%, oklch(0.0% 0.000 0.0deg) 60%, transparent 100%);
  transition: filter var(--ox-duration-base) var(--ox-ease-out);
}

.ox-conformance-grid i {
  display: block flow;
  aspect-ratio: 1;
  border-radius: 6px;
  background-color: var(--ox-success);
}

.ox-conformance-note {
  display: block flow;
  max-inline-size: 28rem;
  margin-block: 0;
  margin-inline: 0;
  color: var(--ox-text-2);
  font-size: var(--ox-text-sm);
  line-height: 1.5;
  transition: color var(--ox-duration-base) var(--ox-ease-out);
}

.ox-conformance-note strong {
  color: var(--ox-text);
  font-weight: 600;
}

.ox-feature-link {
  display: inline flex;
  align-items: center;
  gap: 0.35rem;
  margin-block-start: auto;
  padding-block-start: 0.5rem;
  border-block-end: 1px solid var(--ox-border);
  color: var(--ox-text);
  font-size: var(--ox-text-base);
  font-weight: var(--ox-weight-semibold);
  line-height: 1.5;
  text-decoration: none;
  transition:
    border-color var(--ox-duration-base) var(--ox-ease-out),
    color var(--ox-duration-base) var(--ox-ease-out);
}

.ox-feature-link:focus-visible {
  border-radius: 4px;
  outline: 2px solid var(--ox-focus-ring);
  outline-offset: 2px;
}

.ox-actions {
  display: block flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 0.75rem 1rem;
  margin-block-start: 0.5rem;
}

.ox-spacer {
  block-size: 4rem;
}

@media (width >= 640px) {
  .ox-spacer {
    block-size: 7.5rem;
  }
}

.ox-band--cta {
  display: block flex;
  flex-direction: column;
  align-items: center;
  gap: var(--ox-space-5);
  padding-block: calc(var(--ox-space-14) * 1.5);
  padding-inline: calc(var(--ox-space-6) * 1.5);
  background-color: var(--vp-c-black);
  background-image:
    linear-gradient(180deg, oklch(14.9% 0.020 299.4deg / 28%) 0%, oklch(14.9% 0.020 299.4deg / 46%) 100%),
    url('/bg.avif');
  background-position: center;
  background-size: cover;
  color: var(--vp-c-white);
  text-align: center;
}

.ox-band--cta .ox-section-title {
  max-inline-size: 20ch;
  color: var(--vp-c-white);
  font-size: clamp(2.25rem, 4.8vw, 3.5rem);
}

.ox-band--cta .ox-section-lead {
  max-inline-size: 46ch;
  color: var(--vp-c-white);
}

.ox-band--cta .ox-actions {
  justify-content: center;
}

.ox-band--cta .ox-button--primary {
  border-color: var(--vp-c-white);
  background-color: var(--vp-c-white);
  color: var(--ox-on-accent);
}

.ox-band--cta .ox-button:focus-visible {
  outline-color: var(--vp-c-white);
}

@media (width >= 768px) {
  .ox-band-head {
    padding-block: var(--ox-space-16);
    padding-inline: var(--ox-space-10);
  }

  .ox-feature-panel {
    grid-template-columns: repeat(2, minmax(0, 1fr));
    align-items: center;
    gap: var(--ox-space-10);
    min-block-size: 26rem;
    padding-block: var(--ox-space-12);
    padding-inline: var(--ox-space-10);
  }

  .ox-band--cta {
    padding-block: calc(var(--ox-space-18) * 1.5);
    padding-inline: calc(var(--ox-space-10) * 1.5);
  }
}

@media (width < 768px) {
  .ox-band {
    inline-size: 100%;
    border-inline-end: 0;
    border-inline-start: 0;
  }
}

@media (hover: hover) and (pointer: fine) {
  .ox-band--cta .ox-button--primary:hover {
    border-color: color-mix(in oklab, var(--vp-c-white) 86%, transparent);
    background-color: color-mix(in oklab, var(--vp-c-white) 86%, transparent);
    color: var(--ox-on-accent);
  }

  .ox-feature-tab:hover {
    color: var(--ox-text);
  }

  .ox-conformance:hover .ox-conformance-grid {
    filter: brightness(1.08);
  }

  .ox-conformance:hover .ox-conformance-note {
    color: var(--ox-text);
  }

  .ox-feature-link:hover {
    border-color: var(--ox-accent-strong);
    color: var(--ox-accent-strong);
  }
}
</style>
