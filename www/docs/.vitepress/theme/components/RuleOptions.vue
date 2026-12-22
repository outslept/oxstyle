<script setup lang="ts">
import { computed } from 'vue'
import rulesData from '../../rules.generated.json'

interface SecondaryProperty {
  name: string
  type: string
}

interface RuleConfiguration {
  primaryType: string
  primarySample: unknown
  secondaryProps: SecondaryProperty[]
  secondaryNames: string[]
  exactSecondarySchema: boolean
}

interface Rule {
  name: string
  configuration: RuleConfiguration
}

interface Group {
  rules: Rule[]
}

const props = defineProps<{ rule: string }>()

const configuration = computed<RuleConfiguration | null>(() => {
  for (const group of rulesData.groups as Group[]) {
    const rule = group.rules.find((candidate) => candidate.name === props.rule)
    if (rule) return rule.configuration
  }
  return null
})

const primaryType = computed(() => configuration.value?.primaryType ?? '')

const primaryValues = computed<string[] | null>(() => {
  const parts = primaryType.value.split(' | ').map((part) => part.trim())
  const isSimpleValue = (part: string) =>
    /^"[^"]*"$/.test(part) || /^(?:true|false|-?\d+(?:\.\d+)?)$/.test(part)
  return parts.length > 0 && parts.every(isSimpleValue) ? parts : null
})

const secondaryProps = computed(() => configuration.value?.secondaryProps ?? [])

const secondaryNames = computed(() => configuration.value?.secondaryNames ?? [])

const hasSecondary = computed(
  () => secondaryProps.value.length > 0 || secondaryNames.value.length > 0,
)

const emptyHint = computed(() => {
  if (!configuration.value || hasSecondary.value) return null
  return configuration.value.exactSecondarySchema
    ? 'No rule-specific secondary options.'
    : 'See the reference link above for rule-specific secondary options.'
})
</script>

<template>
  <div v-if="configuration" class="rule-schema">
    <dl class="rule-schema-fields">
      <div class="rule-schema-field">
        <dt>Primary option</dt>
        <dd>
          <span v-if="primaryValues" class="rule-schema-values">
            <code v-for="value in primaryValues" :key="value" class="rule-schema-value">
              {{ value }}
            </code>
          </span>
          <code v-else class="rule-schema-type">{{ primaryType }}</code>
        </dd>
      </div>

      <div v-if="hasSecondary" class="rule-schema-field">
        <dt>Secondary options</dt>
        <dd>
          <ul v-if="secondaryProps.length" class="rule-schema-options">
            <li
              v-for="property in secondaryProps"
              :key="property.name"
              class="rule-schema-option"
            >
              <code class="rule-schema-name">{{ property.name }}</code>
              <code class="rule-schema-option-type">{{ property.type }}</code>
            </li>
          </ul>
          <span v-else class="rule-schema-values">
            <code v-for="name in secondaryNames" :key="name" class="rule-schema-value">
              {{ name }}
            </code>
          </span>
        </dd>
      </div>
    </dl>

    <p v-if="emptyHint" class="rule-schema-hint">{{ emptyHint }}</p>

    <p class="rule-schema-universal">
      Also accepts
      <code>severity</code>, <code>message</code>, <code>url</code>,
      <code>reportDisables</code>, and <code>disableFix</code>.
    </p>
  </div>
</template>

<style scoped>
.vp-doc .rule-schema {
  margin-block: 16px 0;
  margin-inline: 0;
  padding-block: 16px;
  padding-inline: 18px;
  border: 1px solid var(--ox-divider);
  border-radius: 12px;
  background-color: var(--ox-bg-soft);
}

.vp-doc .rule-schema-fields {
  display: block flex;
  flex-direction: column;
  gap: 14px;
  margin-block: 0;
  margin-inline: 0;
}

.vp-doc .rule-schema-field + .rule-schema-field {
  padding-block-start: 14px;
  border-block-start: 1px solid var(--ox-divider);
}

.vp-doc .rule-schema-field dt {
  margin-block: 0 6px;
  margin-inline: 0;
  font-size: 12px;
  font-weight: 600;
  letter-spacing: 0.04em;
  line-height: 1.5;
  text-transform: uppercase;
  color: var(--ox-text-2);
}

.vp-doc .rule-schema-field dd {
  min-inline-size: 0;
  margin-block: 0;
  margin-inline: 0;
}

.vp-doc .rule-schema-values {
  display: block flex;
  flex-wrap: wrap;
  gap: 6px;
}

.vp-doc .rule-schema-value,
.vp-doc .rule-schema-name {
  padding-block: 2px;
  padding-inline: 8px;
  border-radius: 6px;
  background-color: var(--ox-bg);
  color: var(--ox-text);
  font-size: 13px;
  font-weight: 600;
  line-height: 1.6;
  overflow-wrap: anywhere;
}

.vp-doc .rule-schema-type,
.vp-doc .rule-schema-option-type {
  padding-block: 2px;
  padding-inline: 6px;
  border-radius: 4px;
  background-color: var(--vp-code-bg);
  color: var(--vp-code-color);
  font-family: var(--ox-font-mono);
  font-size: 12.5px;
  line-height: 1.6;
  overflow-wrap: anywhere;
  word-break: break-word;
  box-decoration-break: clone;
  -webkit-box-decoration-break: clone;
}

.vp-doc .rule-schema-options {
  display: block flex;
  flex-direction: column;
  gap: 8px;
  margin-block: 0;
  margin-inline: 0;
  padding-block: 0;
  padding-inline: 0;
  list-style: none;
}

.vp-doc .rule-schema-option {
  display: block flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 4px 12px;
  margin-block: 0;
  margin-inline: 0;
}

.vp-doc .rule-schema-hint {
  margin-block: 12px 0;
  margin-inline: 0;
  font-size: 12px;
  line-height: 1.6;
  color: var(--ox-text-2);
}

.vp-doc .rule-schema-universal {
  margin-block: 14px 0;
  margin-inline: 0;
  padding-block-start: 12px;
  border-block-start: 1px solid var(--ox-divider);
  font-size: 12px;
  line-height: 1.6;
  color: var(--ox-text-2);
}

.vp-doc .rule-schema-universal code {
  padding-block: 0;
  padding-inline: 0;
  background-color: transparent;
  color: var(--ox-text);
  font-size: 12px;
  line-height: inherit;
  overflow-wrap: anywhere;
}
</style>
