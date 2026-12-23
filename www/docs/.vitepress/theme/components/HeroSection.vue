<script setup lang="ts">
import HeroEditor from './HeroEditor.vue'
import InstallCommand from './InstallCommand.vue'
</script>

<template>
  <section class="ox-hero" aria-labelledby="hero-title">
    <div class="ox-hero-copy">
      <div class="ox-hero-inner">
        <h1 id="hero-title" class="ox-hero-title">The CSS linter written in Rust</h1>
        <p class="ox-hero-lead">
          A drop-in replacement for Stylelint, written in Rust and built to grow beyond it.
        </p>
        <div class="ox-hero-actions">
          <a class="ox-button ox-button--primary" href="/guide/">
            Get started
          </a>
          <a
            class="ox-button ox-button--secondary"
            href="https://github.com/outslept/oxstyle"
            target="_blank"
            rel="noopener noreferrer"
          >
            View on GitHub
          </a>
        </div>
        <InstallCommand />
      </div>
    </div>

    <div class="ox-hero-visual">
      <HeroEditor />
    </div>
  </section>
</template>

<style scoped>
.ox-hero {
  position: relative;
  display: block grid;
  grid-template-columns: minmax(0, 1fr);
  inline-size: 100%;
  margin-inline: auto;
  border-block-start: 1px solid var(--ox-border);
  background-color: var(--ox-bg);
}

.ox-hero::before,
.ox-hero::after {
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

.ox-hero::before {
  inset-inline-start: -3px;
}

.ox-hero::after {
  inset-inline-end: -3px;
}

.ox-hero-copy {
  display: block flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  padding-block: var(--ox-space-10);
  padding-inline: var(--ox-space-6);
}

.ox-hero-inner {
  display: block flex;
  flex-direction: column;
  align-items: center;
  gap: 1.25rem;
  max-inline-size: 30rem;
  text-align: center;
}

.ox-hero-title {
  margin-block: 0;
  margin-inline: 0;
  color: var(--ox-text);
  font-size: 2.25rem;
  font-weight: var(--ox-weight-semibold);
  letter-spacing: var(--ox-tracking-tight);
  line-height: var(--ox-leading-tight);
  text-wrap: balance;
}

.ox-hero-lead {
  margin-block: 0;
  margin-inline: 0;
  max-inline-size: 25rem;
  color: var(--ox-text-2);
  font-size: var(--ox-text-body);
  line-height: var(--ox-leading-body);
  text-wrap: pretty;
}

.ox-hero-actions {
  display: block flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: center;
  gap: 0.75rem 1rem;
  margin-block-start: 0.75rem;
}

.ox-hero-inner .ox-install {
  inline-size: 100%;
  max-inline-size: 25rem;
  margin-block-start: 0.25rem;
}

.ox-hero-visual {
  display: block flex;
  align-items: center;
  justify-content: center;
  min-block-size: 11rem;
  padding-block: 2rem;
  padding-inline: 1.5rem;
  border-block-start: 1px solid var(--ox-border);
  background-color: oklch(14.9% 0.020 299.4deg);
  background-image: url('/hero.avif');
  background-position: center;
  background-repeat: no-repeat;
  background-size: cover;
}

@media (width >= 640px) {
  .ox-hero-title {
    font-size: 3rem;
  }
}

@media (width >= 768px) {
  .ox-hero {
    grid-template-columns: repeat(2, minmax(0, 1fr));
    inline-size: calc(100% - 2rem);
    max-inline-size: var(--ox-layout-max-width);
    border-inline-end: 1px solid var(--ox-border);
    border-inline-start: 1px solid var(--ox-border);
  }

  .ox-hero-copy {
    align-items: flex-start;
    padding-block: var(--ox-space-10);
    padding-inline: var(--ox-space-10);
  }

  .ox-hero-inner {
    align-items: flex-start;
    text-align: start;
  }

  .ox-hero-title {
    font-size: var(--ox-text-display);
  }

  .ox-hero-actions {
    justify-content: flex-start;
  }

  .ox-hero-visual {
    min-block-size: 32rem;
    padding-block: 2.5rem;
    padding-inline: 2.5rem;
    border-block-start: 0;
    border-inline-start: 1px solid var(--ox-border);
  }
}
</style>
