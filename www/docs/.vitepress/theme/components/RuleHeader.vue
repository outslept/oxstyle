<script setup lang="ts">
import { computed } from 'vue'
import rulesData from '../../rules.generated.json'

interface Rule {
  name: string
  summary: string
}

interface Group {
  rules: Rule[]
}

const props = defineProps<{ rule: string }>()

const found = computed<Rule | null>(() => {
  for (const group of rulesData.groups as Group[]) {
    const rule = group.rules.find((candidate) => candidate.name === props.rule)
    if (rule) return rule
  }
  return null
})
</script>

<template>
  <header v-if="found" class="rule-header">
    <a class="rule-header-back" href="/rules/">
      <span aria-hidden="true">←</span>
      <span>Back to rules</span>
    </a>

    <h1 class="rule-header-title">{{ found.name }}</h1>
    <p class="rule-header-description">{{ found.summary }}</p>
  </header>
</template>

<style scoped>
.vp-doc .rule-header {
  margin-block: 0 32px;
  margin-inline: 0;
  padding-block-end: 24px;
  border-block-end: 1px solid var(--ox-divider);
}

.vp-doc .rule-header-back {
  display: inline flex;
  align-items: center;
  gap: 6px;
  margin-block-end: 14px;
  font-family: var(--ox-font-mono);
  font-size: 12px;
  font-weight: 500;
  line-height: 1.5;
  color: var(--ox-text-2);
  text-decoration: none;
  transition: color 150ms var(--ox-ease-out);
}

.vp-doc .rule-header-back:hover {
  color: var(--ox-accent-strong);
}

.vp-doc .rule-header-back:focus-visible {
  border-radius: 4px;
  outline: 2px solid var(--ox-focus-ring);
  outline-offset: 2px;
}

.vp-doc .rule-header-title {
  margin-block: 0 10px;
  margin-inline: 0;
  font-family: var(--ox-font-mono);
  font-size: clamp(22px, 2.4vw, 28px);
  font-weight: 600;
  letter-spacing: -0.02em;
  line-height: 1.3;
  color: var(--ox-text);
  overflow-wrap: anywhere;
  word-break: break-word;
}

.vp-doc .rule-header-description {
  max-inline-size: 68ch;
  margin-block: 0;
  margin-inline: 0;
  font-size: 16px;
  line-height: 1.7;
  color: var(--ox-text-2);
  overflow-wrap: anywhere;
}

@media (width < 640px) {
  .vp-doc .rule-header {
    margin-block-end: 24px;
    padding-block-end: 18px;
  }
}
</style>
