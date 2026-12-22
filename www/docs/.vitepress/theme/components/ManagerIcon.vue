<script setup lang="ts">
import { computed } from 'vue'

const props = defineProps<{ name: string }>()

const themed = new Set(['pnpm', 'deno', 'vlt', 'upm'])

const base = computed(() => (props.name === 'vp' ? 'vite' : props.name))

const images = computed(() =>
  themed.has(base.value)
    ? [`/icons/${base.value}-light.svg`, `/icons/${base.value}-dark.svg`]
    : [`/icons/${base.value}.svg`],
)
</script>

<template>
  <span class="ox-pm-icon" aria-hidden="true">
    <img
      v-for="(src, index) in images"
      :key="src"
      class="ox-pm-icon-img"
      :class="{
        'ox-pm-icon-img--light': images.length === 2 && index === 0,
        'ox-pm-icon-img--dark': images.length === 2 && index === 1,
      }"
      :src="src"
      alt=""
      width="16"
      height="16"
    />
  </span>
</template>

<style scoped>
.ox-pm-icon {
  position: relative;
  display: inline flex;
  flex: none;
  align-items: center;
  justify-content: center;
  inline-size: 16px;
  block-size: 16px;
}

.ox-pm-icon-img {
  display: block flow;
  inline-size: 16px;
  block-size: 16px;
  object-fit: contain;
}

.ox-pm-icon-img--dark {
  display: none;
}

.dark .ox-pm-icon-img--light {
  display: none;
}

.dark .ox-pm-icon-img--dark {
  display: block flow;
}
</style>
