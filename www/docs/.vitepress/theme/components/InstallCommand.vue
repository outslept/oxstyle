<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref } from 'vue'
import ManagerIcon from './ManagerIcon.vue'

interface Manager {
  id: string
  label: string
  parts: string[]
}

const managers: Manager[] = [
  { id: 'npm', label: 'npm', parts: ['npm', 'install', '-D', 'oxstyle'] },
  { id: 'pnpm', label: 'pnpm', parts: ['pnpm', 'add', '-D', 'oxstyle'] },
  { id: 'yarn', label: 'yarn', parts: ['yarn', 'add', '-D', 'oxstyle'] },
  { id: 'bun', label: 'bun', parts: ['bun', 'add', '-d', 'oxstyle'] },
  { id: 'deno', label: 'deno', parts: ['deno', 'add', '-D', 'npm:oxstyle'] },
  { id: 'vlt', label: 'vlt', parts: ['vlt', 'install', '-D', 'oxstyle'] },
  { id: 'vp', label: 'vp', parts: ['vp', 'add', '-D', 'oxstyle'] },
  { id: 'nub', label: 'nub', parts: ['nub', 'add', '-D', 'oxstyle'] },
  { id: 'ni', label: 'ni', parts: ['ni', '-D', 'oxstyle'] },
  { id: 'upm', label: 'upm', parts: ['upm', 'add', '-D', 'oxstyle'] },
]

const active = ref('pnpm')
const open = ref(false)
const highlighted = ref(-1)
const copied = ref(false)

const root = ref<HTMLElement | null>(null)
const trigger = ref<HTMLButtonElement | null>(null)

let copiedTimer: ReturnType<typeof setTimeout> | undefined

const current = computed(() => managers.find((manager) => manager.id === active.value) ?? managers[0])
const command = computed(() => current.value.parts.join(' '))

function openMenu() {
  open.value = true
  highlighted.value = managers.findIndex((manager) => manager.id === active.value)
}

function closeMenu(refocus = false) {
  open.value = false
  highlighted.value = -1
  if (refocus) nextTick(() => trigger.value?.focus())
}

function toggleMenu() {
  if (open.value) closeMenu()
  else openMenu()
}

function selectManager(id: string) {
  active.value = id
  copied.value = false
  closeMenu(true)
}

function onKeydown(event: KeyboardEvent) {
  if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
    event.preventDefault()
    if (!open.value) {
      openMenu()
      return
    }
    const delta = event.key === 'ArrowDown' ? 1 : -1
    const length = managers.length
    highlighted.value =
      highlighted.value < 0
        ? delta === 1
          ? 0
          : length - 1
        : (highlighted.value + delta + length) % length
    return
  }
  if (!open.value) return
  if (event.key === 'Enter') {
    event.preventDefault()
    const manager = managers[highlighted.value]
    if (manager) selectManager(manager.id)
  } else if (event.key === 'Escape') {
    event.preventDefault()
    closeMenu(true)
  } else if (event.key === 'Tab') {
    closeMenu()
  }
}

function onPointerDown(event: PointerEvent) {
  if (!open.value) return
  if (root.value && event.target instanceof Node && !root.value.contains(event.target)) {
    closeMenu()
  }
}

function fallbackCopy(text: string) {
  try {
    const field = document.createElement('textarea')
    field.value = text
    field.setAttribute('readonly', '')
    field.style.position = 'fixed'
    field.style.opacity = '0'
    document.body.appendChild(field)
    field.select()
    const ok = document.execCommand('copy')
    field.remove()
    return ok
  } catch {
    return false
  }
}

async function copyCommand() {
  const text = command.value
  let ok = false
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text)
      ok = true
    }
  } catch {
    ok = false
  }
  if (!ok) ok = fallbackCopy(text)
  copied.value = ok
  if (!ok) return
  if (copiedTimer) clearTimeout(copiedTimer)
  copiedTimer = setTimeout(() => {
    copied.value = false
  }, 1600)
}

onMounted(() => document.addEventListener('pointerdown', onPointerDown))

onUnmounted(() => {
  document.removeEventListener('pointerdown', onPointerDown)
  if (copiedTimer) clearTimeout(copiedTimer)
})
</script>

<template>
  <div ref="root" class="ox-install" @keydown="onKeydown">
    <div class="ox-install-bar">
      <button
        type="button"
        class="ox-install-copy"
        :class="{ 'is-copied': copied }"
        :aria-label="copied ? 'Copied' : 'Copy install command'"
        @click="copyCommand"
      >
        <span class="ox-install-copy-icons" aria-hidden="true">
          <svg
            class="ox-install-copy-icon ox-install-copy-icon--copy"
            width="16"
            height="16"
            viewBox="0 0 24 24"
          >
            <rect x="9" y="9" width="11" height="11" rx="2" />
            <path d="M5 15H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h10a1 1 0 0 1 1 1v1" />
          </svg>
          <svg
            class="ox-install-copy-icon ox-install-copy-icon--check"
            width="16"
            height="16"
            viewBox="0 0 24 24"
          >
            <path d="m4 12 5 5L20 6" />
          </svg>
        </span>
      </button>

      <div class="ox-install-command-wrap">
        <span class="ox-install-prompt" aria-hidden="true">$</span>
        <code class="ox-install-command">
          <template v-for="(part, index) in current.parts" :key="index">
            <span
              class="ox-install-part"
              :class="{ 'is-value': index === current.parts.length - 1 }"
            >{{ part }}</span>
            <span v-if="index < current.parts.length - 1" class="ox-install-space">&nbsp;</span>
          </template>
        </code>
      </div>

      <div class="ox-install-select">
        <button
          ref="trigger"
          type="button"
          class="ox-install-select-button"
          aria-haspopup="listbox"
          :aria-expanded="open"
          :aria-controls="open ? 'install-pm-listbox' : undefined"
          :aria-label="`Package manager: ${current.label}`"
          @click="toggleMenu"
        >
          <ManagerIcon :name="current.id" />
          <span class="ox-install-select-label">{{ current.label }}</span>
          <svg
            class="ox-install-chevron"
            :class="{ 'is-open': open }"
            width="12"
            height="12"
            viewBox="0 0 24 24"
            aria-hidden="true"
          >
            <path d="m6 9 6 6 6-6" />
          </svg>
        </button>

        <Transition name="ox-install-menu">
          <ul
            v-if="open"
            id="install-pm-listbox"
            class="ox-install-menu"
            role="listbox"
            aria-label="Package manager"
            :aria-activedescendant="
              highlighted >= 0 ? `install-pm-${managers[highlighted].id}` : undefined
            "
          >
            <li
              v-for="(manager, index) in managers"
              :id="`install-pm-${manager.id}`"
              :key="manager.id"
              role="option"
              class="ox-install-option"
              :class="{
                'is-selected': manager.id === active,
                'is-highlighted': index === highlighted,
              }"
              :aria-selected="manager.id === active"
              @mouseenter="highlighted = index"
              @click="selectManager(manager.id)"
            >
              <ManagerIcon :name="manager.id" />
              <span>{{ manager.label }}</span>
              <svg
                v-if="manager.id === active"
                class="ox-install-option-check"
                width="12"
                height="12"
                viewBox="0 0 24 24"
                aria-hidden="true"
              >
                <path d="m5 12 4.5 4.5L19 7" />
              </svg>
            </li>
          </ul>
        </Transition>
      </div>
    </div>

    <span class="visually-hidden" role="status" aria-live="polite">
      {{ copied ? 'Install command copied' : '' }}
    </span>
  </div>
</template>

<style scoped>
.ox-install {
  position: relative;
}

.ox-install-bar {
  display: block flex;
  align-items: stretch;
  min-block-size: 46px;
  border: 1px solid var(--ox-border);
  border-radius: var(--ox-radius-lg);
  background-color: var(--ox-bg);
}

.ox-install-copy {
  position: relative;
  display: inline flex;
  flex: none;
  align-items: center;
  justify-content: center;
  inline-size: 44px;
  padding-block: 0;
  padding-inline: 0;
  border: 0;
  border-inline-end: 1px solid var(--ox-border);
  border-start-start-radius: calc(var(--ox-radius-lg) - 1px);
  border-end-start-radius: calc(var(--ox-radius-lg) - 1px);
  background-color: transparent;
  cursor: pointer;
  transition: background-color 150ms var(--ox-ease-out);
}

.ox-install-copy.is-copied {
  background-color: var(--ox-success-soft);
}

.ox-install-copy:focus-visible {
  outline: 2px solid var(--ox-focus-ring);
  outline-offset: -2px;
}

.ox-install-copy-icons {
  position: relative;
  display: block flow;
  inline-size: 16px;
  block-size: 16px;
}

.ox-install-copy-icon {
  position: absolute;
  inset-block: 0;
  inset-inline: 0;
  inline-size: 16px;
  block-size: 16px;
  fill: none;
  stroke-width: 1.8;
  stroke-linecap: round;
  stroke-linejoin: round;
  transition: opacity 160ms var(--ox-ease-out);
}

.ox-install-copy-icon--copy {
  opacity: 1;
  stroke: var(--ox-text-2);
  transform: scale(1) rotate(0deg);
}

.ox-install-copy-icon--check {
  opacity: 0;
  stroke: var(--ox-success);
  transform: scale(0.55) rotate(-25deg);
}

.ox-install-copy.is-copied .ox-install-copy-icon--copy {
  opacity: 0;
  transform: scale(0.55) rotate(25deg);
}

.ox-install-copy.is-copied .ox-install-copy-icon--check {
  opacity: 1;
  transform: scale(1) rotate(0deg);
}

.ox-install-command-wrap {
  display: block flex;
  flex: 1;
  align-items: center;
  gap: 0.45rem;
  min-inline-size: 0;
  padding-block: 0 0;
  padding-inline: 0.5rem 0.75rem;
}

.ox-install-prompt {
  flex: none;
  color: var(--ox-accent-strong);
  font-family: var(--ox-font-mono);
  font-size: 14px;
  line-height: 1;
  user-select: none;
}

.ox-install-command {
  display: block flex;
  flex: 1;
  align-items: center;
  min-inline-size: 0;
  padding-block: 0;
  padding-inline: 0;
  overflow-inline: auto;
  font-family: var(--ox-font-mono);
  font-size: var(--ox-text-sm);
  line-height: 1.5;
  white-space: nowrap;
  scrollbar-width: none;
}

.ox-install-command::-webkit-scrollbar {
  display: none;
}

.ox-install-part {
  color: var(--ox-text-2);
}

.ox-install-part.is-value {
  color: var(--ox-text);
  font-weight: var(--ox-weight-semibold);
}

.ox-install-space {
  white-space: pre;
}

.ox-install-select {
  position: relative;
  display: block flex;
  flex: none;
}

.ox-install-select-button {
  display: inline flex;
  align-items: center;
  gap: 0.35rem;
  padding-block: 0;
  padding-inline: 0.65rem;
  border: 0;
  border-inline-start: 1px solid var(--ox-border);
  border-start-end-radius: calc(var(--ox-radius-lg) - 1px);
  border-end-end-radius: calc(var(--ox-radius-lg) - 1px);
  background-color: var(--ox-bg);
  color: var(--ox-text);
  font-family: var(--ox-font-mono);
  font-size: var(--ox-text-xs);
  font-weight: var(--ox-weight-medium);
  line-height: 1;
  cursor: pointer;
  transition: background-color 150ms var(--ox-ease-out);
}

.ox-install-select-button:focus-visible {
  outline: 2px solid var(--ox-focus-ring);
  outline-offset: -2px;
}

.ox-install-chevron {
  flex: none;
  fill: none;
  stroke: var(--ox-text-2);
  stroke-width: 2;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.ox-install-chevron.is-open {
  transform: rotate(180deg);
}

.ox-install-menu {
  position: absolute;
  inset-block-start: calc(100% + 6px);
  inset-inline-end: 0;
  z-index: var(--ox-z-popover);
  min-inline-size: 10.5rem;
  max-block-size: 17rem;
  margin-block: 0;
  margin-inline: 0;
  padding-block: 4px;
  padding-inline: 4px;
  overflow-block: auto;
  overscroll-behavior: contain;
  border: 1px solid var(--ox-border);
  border-radius: var(--ox-radius-lg);
  background-color: var(--ox-bg-raised);
  box-shadow: var(--ox-popover-shadow);
  list-style: none;
}

.ox-install-option {
  display: block flex;
  align-items: center;
  gap: 0.5rem;
  padding-block: 0.4rem;
  padding-inline: 0.5rem;
  border-radius: var(--ox-radius-sm);
  color: var(--ox-text-2);
  font-family: var(--ox-font-mono);
  font-size: var(--ox-text-xs);
  line-height: 1.4;
  cursor: pointer;
}

.ox-install-option.is-selected {
  color: var(--ox-text);
  font-weight: var(--ox-weight-semibold);
}

.ox-install-option.is-highlighted {
  background-color: var(--ox-surface-hover);
  color: var(--ox-text);
}

.ox-install-option-check {
  flex: none;
  margin-inline-start: auto;
  fill: none;
  stroke: var(--ox-accent-strong);
  stroke-width: 2.2;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.ox-install-menu-enter-active,
.ox-install-menu-leave-active {
  transition: opacity var(--ox-duration-fast) var(--ox-ease-out);
}

.ox-install-menu-enter-from,
.ox-install-menu-leave-to {
  opacity: 0;
}

@media (prefers-reduced-motion: no-preference) {
  .ox-install-copy {
    transition: background-color 150ms var(--ox-ease-out), transform 120ms var(--ox-ease-out);
  }

  .ox-install-copy:active {
    transform: scale(0.94);
  }

  .ox-install-copy-icon {
    transition: opacity 160ms var(--ox-ease-out), transform 220ms var(--ox-ease-out);
  }

  .ox-install-select-button {
    transition: background-color 150ms var(--ox-ease-out), transform 120ms var(--ox-ease-out);
  }

  .ox-install-select-button:active {
    transform: scale(0.97);
  }

  .ox-install-chevron {
    transition: transform var(--ox-duration-base) var(--ox-ease-out);
  }

  .ox-install-menu-enter-active,
  .ox-install-menu-leave-active {
    transition:
      opacity var(--ox-duration-fast) var(--ox-ease-out),
      transform var(--ox-duration-base) var(--ox-ease-out);
  }

  .ox-install-menu-enter-from,
  .ox-install-menu-leave-to {
    transform: translateY(-4px) scale(0.98);
  }
}

@media (hover: hover) and (pointer: fine) {
  .ox-install-copy:hover {
    background-color: var(--ox-surface-hover);
  }

  .ox-install-copy.is-copied:hover {
    background-color: color-mix(in oklab, var(--ox-success) 16%, transparent);
  }

  .ox-install-select-button:hover {
    background-color: var(--ox-surface-hover);
  }
}
</style>
