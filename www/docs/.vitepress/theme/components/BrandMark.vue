<template>
  <span class="ox-brand-lockup">
    <img
      class="ox-brand-logo ox-brand-logo--light"
      src="/logo-light.svg"
      alt="Oxstyle"
      width="132"
      height="38"
    />

    <img
      class="ox-brand-logo ox-brand-logo--dark"
      src="/logo-dark.svg"
      alt="Oxstyle"
      width="132"
      height="38"
    />
  </span>
</template>

<style scoped>
.ox-brand-lockup {
  display: block flex;
  flex: none;
  align-items: center;
}

.ox-brand-logo {
  display: block flow;
  aspect-ratio: 1780 / 512;
  inline-size: auto;
  block-size: 38px;
}

@media (width < 768px) {
  .ox-brand-logo {
    block-size: 32px;
  }
}

.ox-brand-logo--dark {
  display: none;
}

.dark .ox-brand-logo--light {
  display: none;
}

.dark .ox-brand-logo--dark {
  display: block flow;
}
</style>
