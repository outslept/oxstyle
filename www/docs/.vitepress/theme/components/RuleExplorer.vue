<script setup lang="ts">
import { computed, ref } from 'vue'
import rulesData from '../../rules.generated.json'

type RuleFix = 'none' | 'fix' | 'conditional'

interface Rule {
  name: string
  link: string
  summary: string
  category: string
  fix: RuleFix
  recommended: boolean
}

interface Group {
  id: string
  label: string
  description: string
  rules: Rule[]
}

interface RuleRow extends Rule {
  groupId: string
  groupLabel: string
  shortName: string
}

const groups = rulesData.groups as Group[]

const visibleGroups = groups.filter((group) => group.rules.length > 0)

function shortRuleName(name: string) {
  const slash = name.lastIndexOf('/')
  return slash === -1 ? name : name.slice(slash + 1)
}

const allRules: RuleRow[] = visibleGroups.flatMap((group) =>
  group.rules.map((rule) => ({
    ...rule,
    groupId: group.id,
    groupLabel: group.label,
    shortName: shortRuleName(rule.name),
  })),
)

const categoryLabels: Record<string, string> = {
  correctness: 'Correctness',
  suspicious: 'Suspicious',
  style: 'Style',
  restriction: 'Restriction',
}

const categories = Object.keys(categoryLabels).filter((category) =>
  allRules.some((rule) => rule.category === category),
)

const query = ref('')
const groupFilter = ref('all')
const categoryFilter = ref('all')
const fixableOnly = ref(false)
const recommendedOnly = ref(false)

const sortDirection = ref<'asc' | 'desc'>('asc')

const hasActiveFilters = computed(() => {
  return (
    query.value.trim() !== '' ||
    groupFilter.value !== 'all' ||
    categoryFilter.value !== 'all' ||
    fixableOnly.value ||
    recommendedOnly.value
  )
})

const filteredRules = computed(() => {
  const search = query.value.trim().toLowerCase()
  const direction = sortDirection.value === 'asc' ? 1 : -1

  return allRules
    .filter((rule) => {
      if (groupFilter.value !== 'all' && rule.groupId !== groupFilter.value) return false
      if (categoryFilter.value !== 'all' && rule.category !== categoryFilter.value) return false
      if (fixableOnly.value && rule.fix === 'none') return false
      if (recommendedOnly.value && !rule.recommended) return false
      if (search) {
        const haystack = `${rule.name}\n${rule.summary}`.toLowerCase()
        if (!haystack.includes(search)) return false
      }
      return true
    })
    .sort((a, b) => {
      const byName = a.shortName.localeCompare(b.shortName)
      if (byName !== 0) return byName * direction
      const byGroup = a.groupLabel.localeCompare(b.groupLabel)
      if (byGroup !== 0) return byGroup
      return a.name.localeCompare(b.name)
    })
})

function toggleSort() {
  sortDirection.value = sortDirection.value === 'asc' ? 'desc' : 'asc'
}

function resetFilters() {
  query.value = ''
  groupFilter.value = 'all'
  categoryFilter.value = 'all'
  fixableOnly.value = false
  recommendedOnly.value = false
}
</script>

<template>
  <div class="rule-explorer">
    <div class="rule-toolbar">
      <div class="rule-toolbar-row">
        <label class="rule-field rule-field--search" for="rule-search-input">
          <span class="rule-label">Search</span>
          <input
            id="rule-search-input"
            v-model="query"
            class="rule-input"
            type="search"
            placeholder="Filter by rule name or description"
            autocomplete="off"
          />
        </label>

        <label class="rule-field rule-field--group" for="rule-group-select">
          <span class="rule-label">Group</span>
          <select id="rule-group-select" v-model="groupFilter" class="rule-select">
            <option value="all">All groups</option>
            <option v-for="group in visibleGroups" :key="group.id" :value="group.id">
              {{ group.label }}
            </option>
          </select>
        </label>
      </div>

      <fieldset class="rule-filter-group">
        <legend class="rule-label">Category</legend>
        <div class="rule-chips">
          <button
            type="button"
            class="rule-chip"
            :class="{ 'is-active': categoryFilter === 'all' }"
            :aria-pressed="categoryFilter === 'all'"
            @click="categoryFilter = 'all'"
          >
            All
          </button>
          <button
            v-for="category in categories"
            :key="category"
            type="button"
            class="rule-chip"
            :class="{ 'is-active': categoryFilter === category }"
            :aria-pressed="categoryFilter === category"
            @click="categoryFilter = category"
          >
            {{ categoryLabels[category] }}
          </button>
        </div>
      </fieldset>

      <div class="rule-toolbar-row rule-toolbar-row--footer">
        <div class="rule-toggles">
          <label class="rule-checkbox">
            <input v-model="fixableOnly" type="checkbox" />
            <span>Fixable only</span>
          </label>
          <label class="rule-checkbox">
            <input v-model="recommendedOnly" type="checkbox" />
            <span>Recommended only</span>
          </label>
        </div>

        <div class="rule-toolbar-actions">
          <p class="rule-results" role="status" aria-live="polite">
            Showing {{ filteredRules.length }} of {{ allRules.length }} rules
          </p>
          <button
            type="button"
            class="rule-reset"
            :disabled="!hasActiveFilters"
            @click="resetFilters"
          >
            Reset filters
          </button>
        </div>
      </div>
    </div>

    <div v-if="filteredRules.length === 0" class="rule-empty">
      <p>No rules match these filters.</p>
      <button type="button" class="rule-reset" @click="resetFilters">Reset filters</button>
    </div>

    <div v-else class="rule-table-wrap">
      <table class="rule-table">
        <thead>
          <tr>
            <th
              scope="col"
              :aria-sort="sortDirection === 'asc' ? 'ascending' : 'descending'"
            >
              <button type="button" class="rule-sort" @click="toggleSort">
                Rule name
                <span aria-hidden="true">{{ sortDirection === 'asc' ? '▲' : '▼' }}</span>
              </button>
            </th>
            <th scope="col">Group</th>
            <th scope="col">Category</th>
            <th scope="col" class="rule-col-flag">Recommended</th>
            <th scope="col" class="rule-col-flag">Fixable</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="rule in filteredRules" :key="`${rule.groupId}:${rule.name}`">
            <th scope="row" class="rule-name-cell">
              <a class="rule-link" :href="rule.link" :title="rule.summary">
                {{ rule.shortName }}
              </a>
            </th>
            <td>{{ rule.groupLabel }}</td>
            <td>{{ categoryLabels[rule.category] }}</td>
            <td class="rule-col-flag">
              <span v-if="rule.recommended" class="rule-flag rule-flag--yes">✓</span>
              <span v-else class="rule-flag rule-flag--none" aria-label="No">—</span>
            </td>
            <td class="rule-col-flag">
              <span v-if="rule.fix === 'fix'" class="rule-flag rule-flag--yes">Fixable</span>
              <span v-else-if="rule.fix === 'conditional'" class="rule-flag rule-flag--conditional">
                Conditional
              </span>
              <span v-else class="rule-flag rule-flag--none" aria-label="Not fixable">—</span>
            </td>
          </tr>
        </tbody>
      </table>
    </div>
  </div>
</template>

<style scoped>
.vp-doc .rule-explorer {
  margin-block: 20px 0;
  margin-inline: 0;
}

.vp-doc .rule-toolbar {
  display: block flex;
  flex-direction: column;
  gap: 14px;
  margin-block: 0;
  margin-inline: 0;
  padding-block-end: 18px;
  border-block-end: 1px solid var(--ox-divider);
}

.vp-doc .rule-toolbar-row {
  display: block flex;
  flex-wrap: wrap;
  align-items: flex-end;
  gap: 12px;
  min-inline-size: 0;
}

.vp-doc .rule-toolbar-row--footer {
  align-items: center;
  justify-content: space-between;
}

.vp-doc .rule-field {
  display: block flex;
  flex-direction: column;
  gap: 6px;
  min-inline-size: 0;
}

.vp-doc .rule-field--search {
  flex: 1 1 16rem;
}

.vp-doc .rule-field--group {
  flex: 0 1 12rem;
}

.vp-doc .rule-label,
.vp-doc .rule-filter-group legend {
  display: block flow;
  margin-block: 0;
  margin-inline: 0;
  padding-block: 0;
  padding-inline: 0;
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.06em;
  line-height: 1.5;
  text-transform: uppercase;
  color: var(--ox-text-2);
}

.vp-doc .rule-filter-group {
  min-inline-size: 0;
  margin-block: 0;
  margin-inline: 0;
  padding-block: 0;
  padding-inline: 0;
  border: 0;
}

.vp-doc .rule-filter-group legend {
  margin-block-end: 8px;
}

.vp-doc .rule-input,
.vp-doc .rule-select {
  box-sizing: border-box;
  inline-size: 100%;
  min-block-size: 36px;
  margin-block: 0;
  margin-inline: 0;
  padding-block: 6px;
  padding-inline: 10px;
  border: 1px solid var(--ox-border);
  border-radius: 8px;
  background-color: var(--ox-bg);
  color: var(--ox-text);
  font: inherit;
  font-size: 14px;
  line-height: 1.5;
  transition: border-color 150ms var(--ox-ease-out);
}

.vp-doc .rule-select {
  padding-inline-end: 28px;
  cursor: pointer;
}

.vp-doc .rule-input::placeholder {
  color: var(--ox-text-2);
  opacity: 1;
}

.vp-doc .rule-input:hover,
.vp-doc .rule-select:hover {
  border-color: var(--ox-text-2);
}

.vp-doc .rule-input:focus-visible,
.vp-doc .rule-select:focus-visible {
  border-color: var(--ox-accent-strong);
  outline: 2px solid var(--ox-focus-ring);
  outline-offset: 1px;
}

.vp-doc .rule-chips {
  display: block flex;
  flex-wrap: wrap;
  gap: 6px;
}

.vp-doc .rule-chip {
  display: inline flex;
  align-items: center;
  min-block-size: 30px;
  margin-block: 0;
  margin-inline: 0;
  padding-block: 3px;
  padding-inline: 10px;
  border: 1px solid var(--ox-divider);
  border-radius: 999px;
  background-color: var(--ox-bg);
  color: var(--ox-text-2);
  font: inherit;
  font-size: 13px;
  font-weight: 500;
  line-height: 1.5;
  cursor: pointer;
  transition:
    color 150ms var(--ox-ease-out),
    border-color 150ms var(--ox-ease-out),
    background-color 150ms var(--ox-ease-out);
}

.vp-doc .rule-chip:hover {
  border-color: var(--ox-accent-strong);
  color: var(--ox-text);
}

.vp-doc .rule-chip.is-active {
  border-color: var(--ox-accent-strong);
  background-color: var(--ox-accent-soft);
  color: var(--ox-accent-strong);
  font-weight: 600;
}

.vp-doc .rule-chip:focus-visible {
  outline: 2px solid var(--ox-focus-ring);
  outline-offset: 2px;
}

.vp-doc .rule-toggles {
  display: block flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 16px;
}

.vp-doc .rule-checkbox {
  display: inline flex;
  align-items: center;
  gap: 8px;
  min-block-size: 30px;
  font-size: 13px;
  line-height: 1.5;
  color: var(--ox-text);
  cursor: pointer;
}

.vp-doc .rule-checkbox input {
  inline-size: 16px;
  block-size: 16px;
  margin-block: 0;
  margin-inline: 0;
  accent-color: var(--ox-accent-strong);
  cursor: pointer;
}

.vp-doc .rule-checkbox input:focus-visible {
  outline: 2px solid var(--ox-focus-ring);
  outline-offset: 2px;
}

.vp-doc .rule-toolbar-actions {
  display: block flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 12px;
}

.vp-doc .rule-results {
  margin-block: 0;
  margin-inline: 0;
  font-size: 13px;
  font-variant-numeric: tabular-nums;
  line-height: 1.5;
  color: var(--ox-text-2);
}

.vp-doc .rule-reset {
  display: inline flex;
  align-items: center;
  justify-content: center;
  min-block-size: 30px;
  margin-block: 0;
  margin-inline: 0;
  padding-block: 3px;
  padding-inline: 10px;
  border: 1px solid var(--ox-divider);
  border-radius: 8px;
  background-color: var(--ox-bg);
  color: var(--ox-text);
  font: inherit;
  font-size: 13px;
  font-weight: 500;
  line-height: 1.5;
  cursor: pointer;
  transition: border-color 150ms var(--ox-ease-out);
}

.vp-doc .rule-reset:hover:not(:disabled) {
  border-color: var(--ox-accent-strong);
}

.vp-doc .rule-reset:focus-visible {
  outline: 2px solid var(--ox-focus-ring);
  outline-offset: 2px;
}

.vp-doc .rule-reset:disabled {
  opacity: 0.55;
  cursor: not-allowed;
}

.vp-doc .rule-empty {
  margin-block: 20px 0;
  margin-inline: 0;
  padding-block: 32px;
  padding-inline: 16px;
  border: 1px dashed var(--ox-border);
  border-radius: 10px;
  text-align: center;
  color: var(--ox-text-2);
}

.vp-doc .rule-empty p {
  margin-block: 0 12px;
  margin-inline: 0;
}

.vp-doc .rule-empty .rule-reset {
  margin-block: 0;
  margin-inline: auto;
}

.vp-doc .rule-table-wrap {
  margin-block: 18px 0;
  margin-inline: 0;
  border: 1px solid var(--ox-divider);
  border-radius: 10px;
  overflow-x: auto;
  overflow-y: hidden;
  background-color: var(--ox-bg);
  scrollbar-width: thin;
  scrollbar-color: var(--ox-text-3) transparent;
}

.vp-doc .rule-table {
  display: table;
  inline-size: 100%;
  min-inline-size: 34rem;
  margin-block: 0;
  margin-inline: 0;
  border-collapse: collapse;
  overflow: visible;
  font-size: 14px;
  line-height: 1.5;
}

.vp-doc .rule-table tr,
.vp-doc .rule-table tr:nth-child(2n) {
  border: 0;
  background-color: transparent;
  transition: background-color 150ms var(--ox-ease-out);
}

.vp-doc .rule-table tbody tr:hover {
  background-color: var(--ox-surface-hover);
}

.vp-doc .rule-table th,
.vp-doc .rule-table td {
  padding-block: 9px;
  padding-inline: 12px;
  border: 0;
  border-block-end: 1px solid var(--ox-divider);
  background-color: transparent;
  text-align: start;
  vertical-align: middle;
}

.vp-doc .rule-table thead th {
  padding-block: 10px;
  background-color: var(--ox-bg-soft);
  color: var(--ox-text-2);
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.06em;
  line-height: 1.5;
  text-transform: uppercase;
  white-space: nowrap;
}

.vp-doc .rule-table tbody tr:last-child th,
.vp-doc .rule-table tbody tr:last-child td {
  border-block-end: 0;
}

.vp-doc .rule-sort {
  display: inline flex;
  align-items: center;
  gap: 6px;
  margin-block: 0;
  margin-inline: 0;
  padding-block: 0;
  padding-inline: 0;
  border: 0;
  background: transparent;
  color: inherit;
  font: inherit;
  letter-spacing: inherit;
  text-transform: inherit;
  cursor: pointer;
  transition: color 150ms var(--ox-ease-out);
}

.vp-doc .rule-sort:hover {
  color: var(--ox-text);
}

.vp-doc .rule-sort:focus-visible {
  border-radius: 4px;
  outline: 2px solid var(--ox-focus-ring);
  outline-offset: 2px;
}

.vp-doc .rule-sort span {
  font-size: 9px;
}

.vp-doc .rule-name-cell {
  inline-size: auto;
  font-weight: 400;
}

.vp-doc .rule-link {
  font-family: var(--ox-font-mono);
  font-size: 13px;
  font-weight: 500;
  color: var(--ox-text);
  text-decoration: none;
  overflow-wrap: anywhere;
  transition: color 150ms var(--ox-ease-out);
}

.vp-doc .rule-link:hover {
  color: var(--ox-accent-strong);
}

.vp-doc .rule-link:focus-visible {
  border-radius: 4px;
  outline: 2px solid var(--ox-focus-ring);
  outline-offset: 2px;
}

.vp-doc .rule-col-flag {
  inline-size: 1%;
  text-align: center;
  white-space: nowrap;
}

.vp-doc .rule-flag {
  display: inline flex;
  align-items: center;
  justify-content: center;
  font-size: 12px;
  font-weight: 500;
  line-height: 1.5;
  white-space: nowrap;
}

.vp-doc .rule-flag--yes {
  color: var(--ox-success);
}

.vp-doc .rule-flag--conditional {
  color: var(--vp-c-warning-1);
}

.vp-doc .rule-flag--none {
  color: var(--ox-text-3);
  opacity: 0.6;
}

@media (width < 640px) {
  .vp-doc .rule-toolbar-row--footer {
    align-items: flex-start;
  }

  .vp-doc .rule-toolbar-actions {
    justify-content: space-between;
    inline-size: 100%;
  }
}
</style>
